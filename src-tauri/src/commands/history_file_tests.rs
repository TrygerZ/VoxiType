use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

use super::file_transcription::{
    record_native_audio_drop, register_dropped_paths_inner, validate_dropped_audio_paths,
};
use super::history::search_history_inner;
use crate::error::ErrorCode;
use crate::storage::{Database, HistoryFilter, HistoryRepository};
use crate::AppStateInner;

fn temp_test_dir(prefix: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("{prefix}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn test_state(dir: PathBuf) -> AppStateInner {
    AppStateInner {
        db: Database::open_in_memory().unwrap(),
        pipeline: crate::pipeline::PipelineOrchestrator::new(),
        app_data_dir: dir.clone(),
        default_app_data_dir: dir,
        master_key: [11u8; 32],
        _log_guard: None,
        stt_engine: Mutex::new(None),
        last_picker_dirs: Mutex::new(HashMap::new()),
        authorized_drop_paths: Mutex::new(Vec::new()),
        widget_timer: crate::overlay::WidgetTimerState::new(),
        mic_meter: crate::audio::MicMeterState::new(),
        whisper_server: std::sync::Arc::new(crate::stt::WhisperServerManager::new()),
        offline_downloads: crate::offline::OfflineDownloadState::new(),
    }
}

fn insert_row(
    db: &Database,
    id: &str,
    created_at: &str,
    text: &str,
    source_lang: &str,
    mode: &str,
    is_pinned: bool,
) {
    db.with_conn(|c| {
        c.execute(
            "INSERT INTO transcriptions
             (id, created_at, text_raw, text_formatted, source_lang, mode, is_pinned)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            rusqlite::params![
                id,
                created_at,
                text,
                text,
                source_lang,
                mode,
                is_pinned as i32
            ],
        )?;
        Ok(())
    })
    .unwrap();
}

#[test]
fn b7_validate_dropped_audio_paths_rejects_unsupported_extensions() {
    let dir = temp_test_dir("voxitype-b7-reject");
    for name in [
        "clip.opus",
        "clip.OPUS",
        "clip.webm",
        "clip.WebM",
        "clip.wma",
        "clip.WMA",
    ] {
        let path = dir.join(name);
        std::fs::write(&path, b"dummy").unwrap();
        let err = validate_dropped_audio_paths(&[path.to_string_lossy().into_owned()])
            .expect_err(&format!("{name} must be rejected"));
        assert_eq!(
            err.code,
            ErrorCode::InvalidInput,
            "expected InvalidInput for {name}, got {:?}",
            err.code
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn b7_validate_dropped_audio_paths_accepts_all_six_supported_extensions() {
    let dir = temp_test_dir("voxitype-b7-accept");
    let mut paths = Vec::new();
    for name in ["a.mp3", "b.wav", "c.m4a", "d.aac", "e.flac", "f.ogg"] {
        let path = dir.join(name);
        std::fs::write(&path, b"dummy").unwrap();
        paths.push(path.to_string_lossy().into_owned());
    }
    let validated = validate_dropped_audio_paths(&paths).unwrap();
    assert_eq!(validated.len(), 6);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn b7_record_native_audio_drop_ignores_unsupported_extensions() {
    let dir = temp_test_dir("voxitype-b7-drop");
    let state = test_state(dir.clone());
    let webm = dir.join("meeting.webm");
    let wav = dir.join("meeting.wav");
    std::fs::write(&webm, b"a").unwrap();
    std::fs::write(&wav, b"b").unwrap();

    record_native_audio_drop(&state, &[webm.clone(), wav.clone()]);

    let err = register_dropped_paths_inner(&state, vec![webm.to_string_lossy().into_owned()])
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::InvalidInput);

    let registered =
        register_dropped_paths_inner(&state, vec![wav.to_string_lossy().into_owned()]).unwrap();
    assert_eq!(registered.len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn b9_b15_search_respects_mode_and_pinned_only_across_over_100_rows() {
    let db = Database::open_in_memory().unwrap();
    let repo = HistoryRepository::new(&db);

    for i in 0..10 {
        insert_row(
            &db,
            &format!("email-{i:02}"),
            &format!("2026-05-01T00:{i:02}:00Z"),
            "quarterly roadmap review",
            "en",
            "email",
            i < 5,
        );
    }
    for i in 0..110 {
        let mins = i / 60;
        let secs = i % 60;
        insert_row(
            &db,
            &format!("dict-{i:03}"),
            &format!("2026-06-01T00:{mins:02}:{secs:02}Z"),
            "quarterly standup notes",
            "en",
            "dictation",
            false,
        );
    }

    let email_only = repo
        .search(
            "quarterly",
            &HistoryFilter {
                mode: Some("email".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(email_only.len(), 10);
    assert!(email_only.iter().all(|e| e.mode == "email"));

    let pinned_only = repo
        .search(
            "quarterly",
            &HistoryFilter {
                pinned_only: Some(true),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(pinned_only.len(), 5);
    assert!(pinned_only.iter().all(|e| e.is_pinned));

    let pinned_emails = repo
        .search(
            "quarterly",
            &HistoryFilter {
                mode: Some("email".to_string()),
                pinned_only: Some(true),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(pinned_emails.len(), 5);
    assert!(pinned_emails
        .iter()
        .all(|e| e.mode == "email" && e.is_pinned));
}

#[test]
fn b15_search_filters_source_lang_and_orders_deterministically_on_ties() {
    let db = Database::open_in_memory().unwrap();
    db.with_conn(|c| {
        c.execute("DROP INDEX IF EXISTS idx_transcriptions_created_at", [])?;
        Ok(())
    })
    .unwrap();
    let repo = HistoryRepository::new(&db);

    for i in 0..4 {
        insert_row(
            &db,
            &format!("en-{i}"),
            "2026-01-01T00:00:00Z",
            "voxitype release checklist",
            "en",
            "dictation",
            false,
        );
    }
    for i in 0..2 {
        insert_row(
            &db,
            &format!("id-{i}"),
            "2026-01-01T00:00:00Z",
            "voxitype release checklist",
            "id",
            "dictation",
            false,
        );
    }

    let page1 = repo
        .search(
            "voxitype",
            &HistoryFilter {
                source_lang: Some("en".to_string()),
                limit: Some(2),
                offset: Some(0),
                ..Default::default()
            },
        )
        .unwrap();
    let page2 = repo
        .search(
            "voxitype",
            &HistoryFilter {
                source_lang: Some("en".to_string()),
                limit: Some(2),
                offset: Some(2),
                ..Default::default()
            },
        )
        .unwrap();

    let ids: Vec<String> = page1
        .into_iter()
        .chain(page2)
        .map(|entry| entry.id)
        .collect();
    assert_eq!(ids, vec!["en-3", "en-2", "en-1", "en-0"]);
}

#[test]
fn b15_search_history_command_applies_filter_and_enforces_query_length() {
    let db = Database::open_in_memory().unwrap();
    insert_row(
        &db,
        "file-1",
        "2026-06-01T00:00:00Z",
        "architecture specification",
        "en",
        "file",
        false,
    );
    insert_row(
        &db,
        "msg-1",
        "2026-06-01T00:01:00Z",
        "architecture specification",
        "en",
        "message",
        false,
    );

    let filtered = search_history_inner(
        &db,
        "architecture",
        Some(HistoryFilter {
            mode: Some("file".to_string()),
            ..Default::default()
        }),
    )
    .unwrap();
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].id, "file-1");

    let too_long = "a".repeat(1025);
    let err = search_history_inner(&db, &too_long, None).unwrap_err();
    assert_eq!(err.code, ErrorCode::InvalidInput);
}
