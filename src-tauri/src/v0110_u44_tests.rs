//! Mandor-owned contract tests for v0.11.0 U4.4:
//! - Offline catalog inspection (installed, partial_bytes, active, platform availability)
//! - Activate / delete offline items with sealed binary tokens, mode switch, and download guard
//! - Settings validation for whisper_cpp_mode & whisper_server_idle_unload_minutes + secret masking
//! - Runtime STT builder routing managed_server (token-verified) vs byo_cli fallback
//! - Data-directory migration copying offline/runtimes+models (skipping downloads/*.part) + token re-anchor
//! - Restart guard blocking active offline download unless forced

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::json;

use crate::audio::MicMeterState;
use crate::commands::misc::ensure_restartable;
use crate::commands::offline::{
    activate_offline_item_inner, delete_offline_item_inner, get_offline_catalog_inner,
    reanchor_migrated_offline_paths,
};
use crate::commands::runtime::{
    build_stt_for_kind, build_stt_from_settings, validate_stt_setup_for_kind, SettingsSnapshot,
};
use crate::commands::settings::{
    is_settable_key, sanitize_settings_for_frontend, validate_setting_value,
};
use crate::commands::FileJobState;
use crate::data_dir;
use crate::error::ErrorCode;
use crate::offline::{
    current_platform_tag, model_file_path, part_file_path, runtime_dir, seal_runtime_binary,
    verify_runtime_binary_token, OfflineDownloadState, OFFLINE_MODELS, OFFLINE_RUNTIMES,
};
use crate::overlay::WidgetTimerState;
use crate::pipeline::PipelineOrchestrator;
use crate::storage::{Database, SettingsManager};
use crate::stt::{SttEngineKind, WhisperServerManager};
use crate::AppStateInner;

fn unique_temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let dir = std::env::temp_dir().join(format!(
        "voxitype_u44_{label}_{}_{nanos}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn make_test_state(app_data_dir: PathBuf, master_key: [u8; 32]) -> AppStateInner {
    let db = Database::open_in_memory().expect("open in-memory db");
    AppStateInner {
        db,
        pipeline: PipelineOrchestrator::new(),
        app_data_dir: app_data_dir.clone(),
        default_app_data_dir: app_data_dir,
        master_key,
        _log_guard: None,
        stt_engine: Mutex::new(None),
        last_picker_dirs: Mutex::new(HashMap::new()),
        authorized_drop_paths: Mutex::new(Vec::new()),
        widget_timer: WidgetTimerState::new(),
        mic_meter: MicMeterState::new(),
        whisper_server: Arc::new(WhisperServerManager::new()),
        offline_downloads: OfflineDownloadState::new(),
    }
}

fn current_platform_runtime() -> Option<&'static crate::offline::OfflineRuntimeManifest> {
    let tag = current_platform_tag();
    OFFLINE_RUNTIMES.iter().find(|rt| rt.platform == tag)
}

fn sample_runtime() -> &'static crate::offline::OfflineRuntimeManifest {
    current_platform_runtime().unwrap_or(&OFFLINE_RUNTIMES[0])
}

fn seed_runtime_binary(app_data_dir: &Path, runtime_id: &str, binary_name: &str) -> PathBuf {
    let dir = runtime_dir(app_data_dir, runtime_id).join("Release");
    fs::create_dir_all(&dir).unwrap();
    let bin = dir.join(binary_name);
    fs::write(&bin, b"FAKE-SERVER-BIN").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
    }
    bin
}

fn seed_model_file(app_data_dir: &Path, filename: &str) -> PathBuf {
    let path = model_file_path(app_data_dir, filename);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, b"FAKE-GGML-MODEL").unwrap();
    path
}

#[test]
fn offline_catalog_reflects_installed_partial_active_and_platform_availability() {
    let dir = unique_temp_dir("catalog");
    let state = make_test_state(dir.clone(), [11u8; 32]);

    let initial = get_offline_catalog_inner(&state).expect("catalog query succeeds");
    assert_eq!(initial.mode, "byo_cli");
    assert!(!initial.server_running);
    assert_eq!(initial.server_port, None);
    assert_eq!(initial.active_runtime_id, None);
    assert_eq!(initial.active_model_id, None);
    assert_eq!(initial.models.len(), OFFLINE_MODELS.len());
    assert_eq!(initial.runtimes.len(), OFFLINE_RUNTIMES.len());

    let tag = current_platform_tag();
    for rt in &initial.runtimes {
        assert_eq!(rt.available_for_platform, rt.platform == tag);
    }

    // Seed partial download for tiny and installed file for base
    let tiny_part = part_file_path(&dir, "model", "tiny");
    fs::create_dir_all(tiny_part.parent().unwrap()).unwrap();
    fs::write(&tiny_part, vec![0u8; 1234]).unwrap();
    seed_model_file(&dir, "ggml-base.bin");

    let updated = get_offline_catalog_inner(&state).expect("catalog refresh succeeds");
    let tiny = updated.models.iter().find(|m| m.id == "tiny").unwrap();
    assert!(!tiny.installed);
    assert_eq!(tiny.partial_bytes, 1234);

    let base = updated.models.iter().find(|m| m.id == "base").unwrap();
    assert!(base.installed);
    assert_eq!(base.partial_bytes, 0);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn activate_and_delete_offline_items_manage_sealed_tokens_mode_and_active_guards() {
    let dir = unique_temp_dir("activate_delete");
    let key = [22u8; 32];
    let state = make_test_state(dir.clone(), key);

    // Missing items fail with exact error codes
    assert_eq!(
        activate_offline_item_inner(&state, "model", "base")
            .unwrap_err()
            .code,
        ErrorCode::SttModelNotFound
    );
    assert_eq!(
        activate_offline_item_inner(&state, "model", "nonexistent")
            .unwrap_err()
            .code,
        ErrorCode::InvalidInput
    );
    assert_eq!(
        activate_offline_item_inner(&state, "bad_kind", "base")
            .unwrap_err()
            .code,
        ErrorCode::InvalidInput
    );

    let model = seed_model_file(&dir, "ggml-base.bin");

    if let Some(rt) = current_platform_runtime() {
        assert_eq!(
            activate_offline_item_inner(&state, "runtime", rt.id)
                .unwrap_err()
                .code,
            ErrorCode::OfflineRuntimeError
        );

        let bin = seed_runtime_binary(&dir, rt.id, rt.binary_name);
        activate_offline_item_inner(&state, "runtime", rt.id).expect("activate runtime");
        activate_offline_item_inner(&state, "model", "base").expect("activate model");

        let catalog = get_offline_catalog_inner(&state).unwrap();
        assert_eq!(catalog.mode, "managed_server");
        assert_eq!(catalog.active_runtime_id.as_deref(), Some(rt.id));
        assert_eq!(catalog.active_model_id.as_deref(), Some("base"));
        assert!(
            catalog
                .runtimes
                .iter()
                .find(|r| r.id == rt.id)
                .unwrap()
                .active
        );
        assert!(
            catalog
                .models
                .iter()
                .find(|m| m.id == "base")
                .unwrap()
                .active
        );

        let settings = SettingsManager::new(&state.db);
        let stored_token = settings
            .get::<String>("whisper_server_binary_token")
            .unwrap()
            .unwrap_or_default();
        assert!(
            verify_runtime_binary_token(&bin, &stored_token, &key).is_ok(),
            "activating runtime must seal a valid binary token"
        );
    } else {
        // Platforms without a pinned prebuilt archive (e.g., macOS) reject foreign runtimes.
        assert_eq!(
            activate_offline_item_inner(&state, "runtime", OFFLINE_RUNTIMES[0].id)
                .unwrap_err()
                .code,
            ErrorCode::InvalidInput
        );
        activate_offline_item_inner(&state, "model", "base").expect("activate model");
        let catalog = get_offline_catalog_inner(&state).unwrap();
        assert_eq!(catalog.mode, "byo_cli");
        assert_eq!(catalog.active_model_id.as_deref(), Some("base"));
    }

    // Deletion is refused while a download is active
    let guard = state.offline_downloads.try_acquire().unwrap();
    let busy_err = delete_offline_item_inner(&state, "model", "base").unwrap_err();
    assert_eq!(busy_err.code, ErrorCode::WorkInProgress);
    drop(guard);

    // Deleting active model removes file and clears active model setting
    delete_offline_item_inner(&state, "model", "base").expect("delete model succeeds");
    assert!(!model.exists());
    let after = get_offline_catalog_inner(&state).unwrap();
    assert_eq!(after.active_model_id, None);
    assert!(
        !after
            .models
            .iter()
            .find(|m| m.id == "base")
            .unwrap()
            .installed
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn settings_validation_gates_offline_keys_and_sanitizes_sealed_tokens() {
    assert!(is_settable_key("whisper_cpp_mode"));
    assert!(is_settable_key("whisper_server_idle_unload_minutes"));

    for forbidden in [
        "whisper_server_binary_path",
        "whisper_server_binary_token",
        "whisper_server_model_path",
        "whisper_server_runtime_id",
        "whisper_server_model_id",
    ] {
        assert!(
            !is_settable_key(forbidden),
            "internal offline key '{forbidden}' must NOT be in SETTABLE_KEYS"
        );
    }

    assert!(validate_setting_value("whisper_cpp_mode", &json!("managed_server")).is_ok());
    assert!(validate_setting_value("whisper_cpp_mode", &json!("byo_cli")).is_ok());
    assert_eq!(
        validate_setting_value("whisper_cpp_mode", &json!("unknown"))
            .unwrap_err()
            .code,
        ErrorCode::InvalidInput
    );

    assert!(validate_setting_value("whisper_server_idle_unload_minutes", &json!(0)).is_ok());
    assert!(validate_setting_value("whisper_server_idle_unload_minutes", &json!(15)).is_ok());
    assert!(validate_setting_value("whisper_server_idle_unload_minutes", &json!(120)).is_ok());
    for bad in [json!(-1), json!(121), json!("15"), json!(true)] {
        assert_eq!(
            validate_setting_value("whisper_server_idle_unload_minutes", &bad)
                .unwrap_err()
                .code,
            ErrorCode::InvalidInput
        );
    }

    let mut payload = json!({
        "groq_api_key": "enc:v1:secret",
        "whisper_cpp_binary_token": "enc:v1:byo-token",
        "whisper_server_binary_token": "enc:v1:managed-token",
        "whisper_cpp_mode": "managed_server"
    });
    sanitize_settings_for_frontend(&mut payload);
    assert_eq!(
        payload
            .get("whisper_server_binary_token")
            .and_then(|v| v.as_str())
            .unwrap_or(""),
        "",
        "whisper_server_binary_token must never leak to frontend"
    );
    assert_eq!(
        payload
            .get("whisper_cpp_binary_token")
            .and_then(|v| v.as_str())
            .unwrap_or(""),
        "",
        "whisper_cpp_binary_token must never leak to frontend"
    );
    assert_eq!(
        payload.get("whisper_cpp_mode").and_then(|v| v.as_str()),
        Some("managed_server")
    );
}

#[test]
fn build_stt_routes_managed_server_with_token_verification_and_preserves_byo_cli() {
    let dir = unique_temp_dir("runtime_routing");
    let key = [33u8; 32];
    let state = make_test_state(dir.clone(), key);
    let settings_mgr = SettingsManager::new(&state.db);
    settings_mgr.set("stt_engine", &"whisper_cpp").unwrap();

    // Seed + configure runtime and model in managed_server mode
    let model = seed_model_file(&dir, "ggml-base.bin");
    if let Some(rt) = current_platform_runtime() {
        seed_runtime_binary(&dir, rt.id, rt.binary_name);
        activate_offline_item_inner(&state, "runtime", rt.id).unwrap();
        activate_offline_item_inner(&state, "model", "base").unwrap();
    } else {
        let rt = sample_runtime();
        let bin = seed_runtime_binary(&dir, rt.id, rt.binary_name);
        let (clean_bin, token) = seal_runtime_binary(&bin, &key).unwrap();
        let clean_model = fs::canonicalize(&model)
            .unwrap()
            .to_string_lossy()
            .trim_start_matches(r"\\?\")
            .to_string();
        settings_mgr
            .set("whisper_cpp_mode", &"managed_server")
            .unwrap();
        settings_mgr
            .set("whisper_server_runtime_id", &rt.id)
            .unwrap();
        settings_mgr
            .set("whisper_server_model_id", &"base")
            .unwrap();
        settings_mgr
            .set("whisper_server_binary_path", &clean_bin)
            .unwrap();
        settings_mgr
            .set("whisper_server_binary_token", &token)
            .unwrap();
        settings_mgr
            .set("whisper_server_model_path", &clean_model)
            .unwrap();
    }

    let snap = SettingsSnapshot::load(&state.db).unwrap();
    let dictation_engine = build_stt_from_settings(&state, &snap).expect("managed build succeeds");
    assert_eq!(dictation_engine.name(), "whisper_server");

    let file_engine =
        build_stt_for_kind(&state, &snap, SttEngineKind::WhisperCpp).expect("file build succeeds");
    assert_eq!(file_engine.name(), "whisper_server");
    assert!(validate_stt_setup_for_kind(&state, &snap, SttEngineKind::WhisperCpp).is_ok());

    // Tampered token MUST fail closed with OfflineRuntimeError
    settings_mgr
        .set("whisper_server_binary_token", &"enc:v1:tampered")
        .unwrap();
    let tampered_snap = SettingsSnapshot::load(&state.db).unwrap();
    assert_eq!(
        build_stt_from_settings(&state, &tampered_snap)
            .err()
            .expect("tampered token must fail")
            .code,
        ErrorCode::OfflineRuntimeError
    );
    assert_eq!(
        build_stt_for_kind(&state, &tampered_snap, SttEngineKind::WhisperCpp)
            .err()
            .expect("tampered token must fail for file kind")
            .code,
        ErrorCode::OfflineRuntimeError
    );

    // Switching back to byo_cli preserves BYO verification (SttEngineError when BYO token absent)
    settings_mgr.set("whisper_cpp_mode", &"byo_cli").unwrap();
    let byo_snap = SettingsSnapshot::load(&state.db).unwrap();
    let byo_err = build_stt_from_settings(&state, &byo_snap)
        .err()
        .expect("byo_cli without picker token must fail closed");
    assert_eq!(byo_err.code, ErrorCode::SttEngineError);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn data_dir_migration_copies_offline_assets_skips_downloads_and_reanchors_sealed_token() {
    let root = unique_temp_dir("migration");
    let source_dir = root.join("source");
    let target_dir = root.join("target");
    fs::create_dir_all(source_dir.join("data")).unwrap();
    fs::create_dir_all(&target_dir).unwrap();

    let rt = sample_runtime();
    let master_key = crate::crypto::get_master_key(&source_dir, &source_dir).unwrap();
    let source_db_path = source_dir.join("data").join("voxitype.db");
    let source_db = Database::open(&source_db_path).unwrap();

    let src_bin = seed_runtime_binary(&source_dir, rt.id, rt.binary_name);
    let src_model = seed_model_file(&source_dir, "ggml-base.bin");
    let src_part = part_file_path(&source_dir, "model", "small");
    fs::create_dir_all(src_part.parent().unwrap()).unwrap();
    fs::write(&src_part, b"TRANSIENT-PARTIAL-BYTES").unwrap();

    let (clean_bin, sealed_token) = seal_runtime_binary(&src_bin, &master_key).unwrap();
    let clean_model = fs::canonicalize(&src_model)
        .unwrap()
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .to_string();

    let sm = SettingsManager::new(&source_db);
    sm.set("whisper_cpp_mode", &"managed_server").unwrap();
    sm.set("whisper_server_runtime_id", &rt.id).unwrap();
    sm.set("whisper_server_model_id", &"base").unwrap();
    sm.set("whisper_server_binary_path", &clean_bin).unwrap();
    sm.set("whisper_server_binary_token", &sealed_token)
        .unwrap();
    sm.set("whisper_server_model_path", &clean_model).unwrap();
    drop(source_db);

    // Run real startup migration from source_dir -> target_dir
    let migrated_dir = data_dir::migrate_data_if_needed(&source_dir, &target_dir);
    assert_eq!(migrated_dir, target_dir);

    let dst_bin = runtime_dir(&target_dir, rt.id)
        .join("Release")
        .join(rt.binary_name);
    let dst_model = model_file_path(&target_dir, "ggml-base.bin");
    let dst_part = part_file_path(&target_dir, "model", "small");

    assert!(
        dst_bin.is_file(),
        "runtime binary must be copied on migration"
    );
    assert_eq!(fs::read(&dst_bin).unwrap(), b"FAKE-SERVER-BIN");
    assert!(
        dst_model.is_file(),
        "model file must be copied on migration"
    );
    assert_eq!(fs::read(&dst_model).unwrap(), b"FAKE-GGML-MODEL");
    assert!(
        !dst_part.exists(),
        "transient downloads/*.part must NOT be copied during migration"
    );

    // Re-anchor sealed paths in the migrated DB
    let migrated_db = Database::open(&target_dir.join("data").join("voxitype.db")).unwrap();
    reanchor_migrated_offline_paths(&migrated_db, &master_key, &source_dir, &target_dir)
        .expect("reanchor succeeds");

    let new_sm = SettingsManager::new(&migrated_db);
    let new_bin_str = new_sm
        .get::<String>("whisper_server_binary_path")
        .unwrap()
        .unwrap();
    let new_token = new_sm
        .get::<String>("whisper_server_binary_token")
        .unwrap()
        .unwrap();
    let new_model_str = new_sm
        .get::<String>("whisper_server_model_path")
        .unwrap()
        .unwrap();

    assert_eq!(
        fs::canonicalize(&new_bin_str).unwrap(),
        fs::canonicalize(&dst_bin).unwrap()
    );
    assert_eq!(
        fs::canonicalize(&new_model_str).unwrap(),
        fs::canonicalize(&dst_model).unwrap()
    );
    assert!(
        verify_runtime_binary_token(Path::new(&new_bin_str), &new_token, &master_key).is_ok(),
        "re-anchored runtime binary token must verify cleanly"
    );

    // Tampered token MUST NOT be re-sealed during migration re-anchoring
    new_sm
        .set("whisper_server_binary_path", &clean_bin)
        .unwrap();
    new_sm
        .set("whisper_server_binary_token", &"enc:v1:forged")
        .unwrap();
    reanchor_migrated_offline_paths(&migrated_db, &master_key, &source_dir, &target_dir)
        .expect("tampered reanchor must not panic");
    let after_tamper_token = new_sm
        .get::<String>("whisper_server_binary_token")
        .unwrap()
        .unwrap();
    assert_eq!(
        after_tamper_token, "enc:v1:forged",
        "invalid token must NEVER be blindly re-sealed"
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn ensure_restartable_blocks_during_active_offline_download_unless_forced() {
    let pipeline = PipelineOrchestrator::new();
    let jobs = FileJobState::default();
    let downloads = OfflineDownloadState::new();

    assert!(ensure_restartable(&pipeline, &jobs, &downloads, false).is_ok());

    let _guard = downloads.try_acquire().unwrap();
    let err = ensure_restartable(&pipeline, &jobs, &downloads, false)
        .expect_err("active offline download must block non-forced restart");
    assert_eq!(err.code, ErrorCode::WorkInProgress);
    assert!(ensure_restartable(&pipeline, &jobs, &downloads, true).is_ok());
}

#[test]
fn failed_offline_migration_rolls_back_db_key_and_staging_for_clean_retry() {
    let root = unique_temp_dir("migration_rollback");
    let source_dir = root.join("source");
    let target_dir = root.join("target");
    fs::create_dir_all(source_dir.join("data")).unwrap();
    fs::create_dir_all(&target_dir).unwrap();

    let rt = sample_runtime();
    let _master_key = crate::crypto::get_master_key(&source_dir, &source_dir).unwrap();
    let source_db_path = source_dir.join("data").join("voxitype.db");
    {
        let source_db = Database::open(&source_db_path).unwrap();
        SettingsManager::new(&source_db)
            .set("stt_language", &"en")
            .unwrap();
    }
    seed_runtime_binary(&source_dir, rt.id, rt.binary_name);
    seed_model_file(&source_dir, "ggml-base.bin");

    // Place a regular file at target_dir/offline so offline promotion fails deterministically.
    let blocker = target_dir.join("offline");
    fs::write(&blocker, b"NOT-A-DIRECTORY").unwrap();

    let fallback_dir = data_dir::migrate_data_if_needed(&source_dir, &target_dir);
    assert_eq!(
        fallback_dir, source_dir,
        "failed offline migration must fall back to source_dir"
    );
    assert!(
        !target_dir.join("data").join("voxitype.db").exists(),
        "target DB must be rolled back on offline migration failure"
    );
    assert!(
        !target_dir.join("master.key").exists(),
        "target master.key must be rolled back on offline migration failure"
    );
    let leftover_staging = fs::read_dir(&target_dir)
        .unwrap()
        .flatten()
        .any(|e| e.file_name().to_string_lossy().starts_with("offline.tmp-"));
    assert!(
        !leftover_staging,
        "temporary offline staging directory must be cleaned up on failure"
    );

    // Update source DB after the failed attempt, remove the blocker, and retry.
    {
        let source_db = Database::open(&source_db_path).unwrap();
        SettingsManager::new(&source_db)
            .set("stt_language", &"ja")
            .unwrap();
    }
    fs::remove_file(&blocker).unwrap();

    let migrated_dir = data_dir::migrate_data_if_needed(&source_dir, &target_dir);
    assert_eq!(migrated_dir, target_dir);

    let target_db = Database::open(&target_dir.join("data").join("voxitype.db")).unwrap();
    let migrated_lang = SettingsManager::new(&target_db)
        .get::<String>("stt_language")
        .unwrap();
    assert_eq!(
        migrated_lang.as_deref(),
        Some("ja"),
        "retry must migrate latest source DB rather than skipping onto a stale rolled-back copy"
    );
    assert!(model_file_path(&target_dir, "ggml-base.bin").is_file());
    assert!(runtime_dir(&target_dir, rt.id)
        .join("Release")
        .join(rt.binary_name)
        .is_file());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn activating_model_without_installed_runtime_preserves_byo_mode() {
    let dir = unique_temp_dir("activate_model_no_runtime");
    let state = make_test_state(dir.clone(), [44u8; 32]);
    seed_model_file(&dir, "ggml-base.bin");

    activate_offline_item_inner(&state, "model", "base").expect("activate model succeeds");
    let catalog = get_offline_catalog_inner(&state).unwrap();
    assert_eq!(
        catalog.mode, "byo_cli",
        "activating a model without an installed runtime must not switch away from byo_cli"
    );
    assert_eq!(catalog.active_model_id.as_deref(), Some("base"));

    let _ = fs::remove_dir_all(&dir);
}
