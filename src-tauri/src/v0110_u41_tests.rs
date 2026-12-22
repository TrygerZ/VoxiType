//! Mandor-owned contract tests for v0.11.0 U4.1:
//! - Offline error codes (DiskSpaceLow, ChecksumMismatch, OfflineRuntimeError)
//! - OfflineDownloadProgress event serialization
//! - Offline directory layout helpers
//! - Pinned GGML model & whisper-server runtime manifest invariants (64-hex SHA-256,
//!   allowlisted HTTPS URLs, unique IDs, platform/accelerator coverage)

use std::collections::HashSet;
use std::path::Path;

use crate::error::{AppError, ErrorCode};
use crate::events::OfflineDownloadProgress;
use crate::offline::manifest::{
    current_platform_tag, find_model, find_runtime, is_allowlisted_download_url, ArchiveKind,
    OfflineAccelerator, OfflineCatalogStatus, OfflineModelInfo, OfflineRuntimeInfo, OFFLINE_MODELS,
    OFFLINE_RUNTIMES,
};
use crate::offline::{
    downloads_dir, model_file_path, models_dir, offline_root, part_file_path, runtime_dir,
    runtimes_dir,
};

fn is_valid_sha256_hex(digest: &str) -> bool {
    digest.len() == 64
        && digest
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

#[test]
fn u41_error_codes_and_constructors_serialize_expected_codes() {
    let disk = AppError::disk_space_low("need 700 MB");
    assert_eq!(disk.code, ErrorCode::DiskSpaceLow);
    assert_eq!(
        serde_json::to_value(&disk).unwrap()["code"],
        serde_json::json!("DiskSpaceLow")
    );

    let checksum = AppError::checksum_mismatch("sha256 mismatch");
    assert_eq!(checksum.code, ErrorCode::ChecksumMismatch);
    assert_eq!(
        serde_json::to_value(&checksum).unwrap()["code"],
        serde_json::json!("ChecksumMismatch")
    );

    let runtime = AppError::offline_runtime("server crashed");
    assert_eq!(runtime.code, ErrorCode::OfflineRuntimeError);
    assert_eq!(
        serde_json::to_value(&runtime).unwrap()["code"],
        serde_json::json!("OfflineRuntimeError")
    );
}

#[test]
fn u41_offline_download_progress_serializes_frozen_contract() {
    let downloading = OfflineDownloadProgress {
        item_id: "base".to_string(),
        kind: "model".to_string(),
        downloaded_bytes: 1024,
        total_bytes: 4096,
        speed_bps: 512,
        status: "downloading".to_string(),
        error: None,
    };
    let val = serde_json::to_value(&downloading).unwrap();
    assert_eq!(val["item_id"], "base");
    assert_eq!(val["kind"], "model");
    assert_eq!(val["downloaded_bytes"], 1024);
    assert_eq!(val["total_bytes"], 4096);
    assert_eq!(val["speed_bps"], 512);
    assert_eq!(val["status"], "downloading");
    assert!(val.get("error").is_none(), "None error should be omitted");

    let errored = OfflineDownloadProgress {
        error: Some("Checksum mismatch".to_string()),
        status: "error".to_string(),
        ..downloading
    };
    let err_val = serde_json::to_value(&errored).unwrap();
    assert_eq!(err_val["error"], "Checksum mismatch");
}

#[test]
fn u41_offline_directory_layout_stays_under_app_data_dir() {
    let base = Path::new("/tmp/voxitype-data");
    assert_eq!(offline_root(base), base.join("offline"));
    assert_eq!(runtimes_dir(base), base.join("offline").join("runtimes"));
    assert_eq!(models_dir(base), base.join("offline").join("models"));
    assert_eq!(downloads_dir(base), base.join("offline").join("downloads"));
    assert_eq!(
        runtime_dir(base, "whisper-server-win-x64-cpu"),
        base.join("offline")
            .join("runtimes")
            .join("whisper-server-win-x64-cpu")
    );
    assert_eq!(
        model_file_path(base, "ggml-base.bin"),
        base.join("offline").join("models").join("ggml-base.bin")
    );
    let model_part = part_file_path(base, "model", "base");
    let runtime_part = part_file_path(base, "runtime", "base");
    assert_ne!(
        model_part, runtime_part,
        "part paths must namespace runtime vs model"
    );
    assert!(model_part.starts_with(downloads_dir(base)));
    assert!(model_part.to_string_lossy().ends_with(".part"));
}

#[test]
fn u41_model_manifest_has_pinned_sha256_and_allowlisted_https_urls() {
    assert!(
        OFFLINE_MODELS.len() >= 5,
        "expected curated GGML model catalog (tiny, base, small, medium, large-v3-turbo)"
    );
    let mut ids = HashSet::new();
    let mut filenames = HashSet::new();
    let mut recommended_count = 0usize;

    for model in OFFLINE_MODELS {
        assert!(ids.insert(model.id), "duplicate model id '{}'", model.id);
        assert!(
            filenames.insert(model.filename),
            "duplicate model filename '{}'",
            model.filename
        );
        assert!(
            model.filename.starts_with("ggml-") && model.filename.ends_with(".bin"),
            "unexpected model filename '{}'",
            model.filename
        );
        assert!(
            model.size_bytes > 10_000_000,
            "model size must be realistic"
        );
        assert!(model.ram_mb >= 100, "ram_mb must be realistic");
        assert!(
            is_valid_sha256_hex(model.sha256),
            "model '{}' has invalid sha256 '{}'",
            model.id,
            model.sha256
        );
        assert!(
            is_allowlisted_download_url(model.url),
            "model '{}' URL '{}' failed allowlist",
            model.id,
            model.url
        );
        if model.recommended {
            recommended_count += 1;
        }
    }

    assert_eq!(
        recommended_count, 1,
        "exactly one model should be recommended"
    );
    let base = find_model("base").expect("base model must exist");
    assert!(base.recommended);
    assert_eq!(
        base.sha256,
        "60ed5bc3dd14eea856493d334349b405782ddcaf0028d4b5df4088345fba2efe"
    );
    let turbo = find_model("large-v3-turbo-q5_0").expect("large-v3-turbo-q5_0 must exist");
    assert_eq!(
        turbo.sha256,
        "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2"
    );
    assert!(find_model("tiny").is_some());
    assert!(find_model("nonexistent-model").is_none());
}

#[test]
fn u41_runtime_manifest_pins_b5907_windows_and_linux_archives() {
    assert!(
        OFFLINE_RUNTIMES.len() >= 4,
        "expected pinned Windows CPU/CUDA and Linux CPU runtimes"
    );
    let mut ids = HashSet::new();
    for rt in OFFLINE_RUNTIMES {
        assert!(ids.insert(rt.id), "duplicate runtime id '{}'", rt.id);
        assert!(!rt.version.is_empty());
        assert!(rt.size_bytes > 1_000_000);
        assert!(
            is_valid_sha256_hex(rt.sha256),
            "runtime '{}' has invalid sha256 '{}'",
            rt.id,
            rt.sha256
        );
        assert!(
            is_allowlisted_download_url(rt.url),
            "runtime '{}' URL '{}' failed allowlist",
            rt.id,
            rt.url
        );
        if rt.platform.starts_with("windows-") {
            assert_eq!(rt.archive_kind, ArchiveKind::Zip);
            assert_eq!(rt.binary_name, "whisper-server.exe");
        } else if rt.platform.starts_with("linux-") {
            assert_eq!(rt.archive_kind, ArchiveKind::TarGz);
            assert_eq!(rt.binary_name, "whisper-server");
        }
    }

    let win_cpu = find_runtime("whisper-server-win-x64-cpu").expect("win x64 cpu runtime");
    assert_eq!(win_cpu.accelerator, OfflineAccelerator::Cpu);
    assert_eq!(
        win_cpu.sha256,
        "ecca07b277d943e9b9f4712856a144b857271a6b333104e511e1988e80db582b"
    );

    let win_cuda = find_runtime("whisper-server-win-x64-cuda").expect("win x64 cuda runtime");
    assert_eq!(win_cuda.accelerator, OfflineAccelerator::Cuda);
    assert_eq!(
        win_cuda.sha256,
        "34f872ce724ca1ff0a4afca481853e5ee74250f8cb22153e499f953562846039"
    );

    let linux_cpu = find_runtime("whisper-server-linux-x64-cpu").expect("linux x64 cpu runtime");
    assert_eq!(linux_cpu.accelerator, OfflineAccelerator::Cpu);
    assert_eq!(
        linux_cpu.sha256,
        "a6199027fe5b4239c84171d2bca4c0ff44ec86a515494d5a39b237b212d429bd"
    );
    assert!(find_runtime("unknown-runtime").is_none());
}

#[test]
fn u41_download_url_allowlist_rejects_untrusted_origins_and_http() {
    assert!(is_allowlisted_download_url(
        "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.bin"
    ));
    assert!(is_allowlisted_download_url(
        "https://github.com/ggml-org/whisper.cpp/releases/download/b5907/whisper-bin-x64.zip"
    ));

    // Reject HTTP, untrusted hosts, other repos, userinfo, and traversal.
    assert!(!is_allowlisted_download_url(
        "http://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.bin"
    ));
    assert!(!is_allowlisted_download_url(
        "https://evil.example/ggerganov/whisper.cpp/resolve/main/ggml-base.bin"
    ));
    assert!(!is_allowlisted_download_url(
        "https://github.com/attacker/whisper.cpp/releases/download/b5907/whisper-bin-x64.zip"
    ));
    assert!(!is_allowlisted_download_url(
        "https://user:pass@github.com/ggml-org/whisper.cpp/releases/download/b5907/whisper-bin-x64.zip"
    ));
    assert!(!is_allowlisted_download_url(
        "https://huggingface.co/other-org/whisper.cpp/resolve/main/ggml-base.bin"
    ));
}

#[test]
fn u41_catalog_types_serialize_to_frozen_typescript_shape() {
    assert!(!current_platform_tag().is_empty());

    let catalog = OfflineCatalogStatus {
        mode: "managed_server".to_string(),
        server_running: true,
        server_port: Some(54120),
        active_runtime_id: Some("whisper-server-win-x64-cpu".to_string()),
        active_model_id: Some("base".to_string()),
        runtimes: vec![OfflineRuntimeInfo {
            id: "whisper-server-win-x64-cpu".to_string(),
            name: "whisper-server (CPU)".to_string(),
            platform: "windows-x86_64".to_string(),
            accelerator: OfflineAccelerator::Cpu,
            version: "b5907".to_string(),
            size_bytes: 9_168_428,
            installed: true,
            partial_bytes: 0,
            active: true,
            available_for_platform: true,
        }],
        models: vec![OfflineModelInfo {
            id: "base".to_string(),
            name: "Base".to_string(),
            filename: "ggml-base.bin".to_string(),
            size_bytes: 147_951_465,
            ram_mb: 388,
            quantization: "F16".to_string(),
            recommended: true,
            installed: true,
            partial_bytes: 0,
            active: true,
        }],
    };
    let json = serde_json::to_value(&catalog).unwrap();
    assert_eq!(json["mode"], "managed_server");
    assert_eq!(json["server_running"], true);
    assert_eq!(json["server_port"], 54120);
    assert_eq!(json["runtimes"][0]["accelerator"], "cpu");
    assert_eq!(json["models"][0]["recommended"], true);
}
