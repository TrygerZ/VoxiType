//! Mandor-owned contract tests for v0.10.0 U3.1:
//! - SQLite schema v4 migration, WAL-safe `.bak-v3` pre-migration backup, and idempotency
//! - `transcriptions.segments_json` round-trip in `HistoryRepository` (`insert`, `get`, `list`, `search`)
//! - `CustomModeRepository` CRUD, validation bounds, and atomic cascade delete
//! - `TranscriptSegment`, `TranscriptionResult.segments`, and `SttConfig.include_timestamps` contracts

use rusqlite::Connection;

use crate::error::ErrorCode;
use crate::storage::db::CURRENT_SCHEMA_VERSION;
use crate::storage::{
    format_custom_mode_id, parse_custom_mode_id, CustomModeInput, CustomModeRepository, Database,
    HistoryFilter, HistoryRepository, PerAppMode, PerAppModeRepository, SettingsManager,
    TranscriptionEntry, DEFAULT_CUSTOM_MODE_ICON, MAX_CUSTOM_MODE_NAME_LEN,
    MAX_CUSTOM_MODE_PROMPT_LEN,
};
use crate::stt::{SttConfig, TranscriptSegment, TranscriptionResult};

const SCHEMA_V1_SEED: &str = include_str!("storage/schema.sql");

fn sample_entry(
    id: &str,
    text: &str,
    segments: Option<Vec<TranscriptSegment>>,
) -> TranscriptionEntry {
    TranscriptionEntry {
        id: id.to_string(),
        created_at: String::new(),
        text_raw: text.to_string(),
        text_formatted: text.to_string(),
        source_lang: "en".to_string(),
        target_lang: None,
        mode: "dictation".to_string(),
        stt_engine: "groq".to_string(),
        stt_confidence: Some(0.92),
        llm_engine: Some("off".to_string()),
        duration_ms: Some(3000),
        word_count: text.split_whitespace().count() as i64,
        character_count: text.chars().count() as i64,
        is_pinned: false,
        app_context: Some("code".to_string()),
        segments,
    }
}

#[test]
fn schema_v4_fresh_db_has_segments_column_and_empty_custom_modes() {
    assert_eq!(CURRENT_SCHEMA_VERSION, 4);
    let db = Database::open_in_memory().unwrap();
    assert_eq!(db.schema_version().unwrap(), 4);

    let has_segments_col: i64 = db
        .with_conn(|c| {
            Ok(c.query_row(
                "SELECT COUNT(*) FROM pragma_table_info('transcriptions') WHERE name = 'segments_json'",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(
        has_segments_col, 1,
        "transcriptions table must have nullable segments_json column in v4"
    );

    let custom_modes_table: i64 = db
        .with_conn(|c| {
            Ok(c.query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'custom_modes'",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(custom_modes_table, 1);

    let custom_modes_index: i64 = db
        .with_conn(|c| {
            Ok(c.query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = 'idx_custom_modes_sort'",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(custom_modes_index, 1);

    // AC-5.1: Starter templates are NOT pre-seeded into custom_modes.
    let modes = CustomModeRepository::new(&db).get_all().unwrap();
    assert!(modes.is_empty(), "fresh DB must start with 0 custom modes");
}

#[test]
fn v3_to_v4_migration_creates_wal_verified_bak_v3_and_preserves_data() {
    let temp_dir = std::env::temp_dir().join(format!("voxitype_v4_mig_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&temp_dir).unwrap();
    let db_path = temp_dir.join("voxitype.db");
    let backup_path = temp_dir.join("voxitype.db.bak-v3");

    // Seed a v3 WAL-mode DB with a row living only in an uncheckpointed WAL.
    let prior = Connection::open(&db_path).unwrap();
    prior.execute_batch("PRAGMA journal_mode=WAL;").unwrap();
    prior.execute_batch(SCHEMA_V1_SEED).unwrap();
    prior
        .execute(
            "INSERT INTO transcriptions (id, text_raw, text_formatted) VALUES ('v3-row', 'raw v3', 'Formatted v3')",
            [],
        )
        .unwrap();
    prior.pragma_update(None, "user_version", 3).unwrap();

    {
        let db = Database::open(&db_path).unwrap();
        assert_eq!(db.schema_version().unwrap(), 4);
        let entry = HistoryRepository::new(&db)
            .get("v3-row")
            .unwrap()
            .expect("v3 row must survive v4 migration");
        assert_eq!(entry.text_formatted, "Formatted v3");
        assert_eq!(entry.segments, None);
    }
    drop(prior);

    assert!(backup_path.is_file(), "v3->v4 must create .bak-v3 backup");
    let backup_conn = Connection::open(&backup_path).unwrap();
    let backup_version: u32 = backup_conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        backup_version, 3,
        ".bak-v3 must capture pre-migration v3 state"
    );
    let backup_row_count: i64 = backup_conn
        .query_row(
            "SELECT COUNT(*) FROM transcriptions WHERE id = 'v3-row'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        backup_row_count, 1,
        ".bak-v3 must capture WAL-resident committed rows"
    );
    drop(backup_conn);

    // Reopening must never overwrite an existing .bak-v3 backup and must stay idempotent.
    std::fs::write(&backup_path, b"keep-existing-v3-backup").unwrap();
    {
        let db = Database::open(&db_path).unwrap();
        assert_eq!(db.schema_version().unwrap(), 4);
    }
    assert_eq!(
        std::fs::read(&backup_path).unwrap(),
        b"keep-existing-v3-backup"
    );

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn history_repository_round_trips_segments_json_across_get_list_and_search() {
    let db = Database::open_in_memory().unwrap();
    let repo = HistoryRepository::new(&db);

    let segments = vec![
        TranscriptSegment {
            start_ms: 0,
            end_ms: 1400,
            text: "Welcome everyone to the quarterly roadmap.".to_string(),
            raw_text: Some("welcome everyone to the quarterly roadmap".to_string()),
            speaker: Some("Speaker 1".to_string()),
        },
        TranscriptSegment {
            start_ms: 1500,
            end_ms: 3200,
            text: "Let us review latency.".to_string(),
            raw_text: None,
            speaker: None,
        },
    ];

    repo.insert(&sample_entry(
        "seg-1",
        "Welcome everyone to the quarterly roadmap. Let us review latency.",
        Some(segments.clone()),
    ))
    .unwrap();
    repo.insert(&sample_entry("plain-1", "Plain text without timing", None))
        .unwrap();

    let fetched = repo.get("seg-1").unwrap().unwrap();
    assert_eq!(fetched.segments, Some(segments.clone()));

    let plain = repo.get("plain-1").unwrap().unwrap();
    assert_eq!(plain.segments, None);

    let listed = repo.list(&HistoryFilter::default()).unwrap();
    let listed_seg = listed.iter().find(|e| e.id == "seg-1").unwrap();
    assert_eq!(listed_seg.segments, Some(segments.clone()));

    let searched = repo.search("quarterly", &HistoryFilter::default()).unwrap();
    assert_eq!(searched.len(), 1);
    assert_eq!(searched[0].id, "seg-1");
    assert_eq!(searched[0].segments, Some(segments));

    // Corrupt segments_json in DB must degrade gracefully to None rather than failing reads.
    db.with_conn(|c| {
        c.execute(
            "UPDATE transcriptions SET segments_json = '{not valid json' WHERE id = 'plain-1'",
            [],
        )?;
        Ok(())
    })
    .unwrap();
    let degraded = repo.get("plain-1").unwrap().unwrap();
    assert_eq!(degraded.segments, None);
}

#[test]
fn custom_modes_crud_ordering_and_validation_bounds() {
    let db = Database::open_in_memory().unwrap();
    let repo = CustomModeRepository::new(&db);

    let created1 = repo
        .create(&CustomModeInput {
            name: "  Meeting Notes  ".to_string(),
            prompt: "  Summarize decisions and action items.  ".to_string(),
            icon: "".to_string(),
            default_language: Some("  ".to_string()),
        })
        .unwrap();
    assert!(!created1.id.is_empty());
    assert_eq!(created1.name, "Meeting Notes");
    assert_eq!(created1.prompt, "Summarize decisions and action items.");
    assert_eq!(created1.icon, DEFAULT_CUSTOM_MODE_ICON);
    assert_eq!(created1.default_language, None);
    assert!(!created1.created_at.is_empty());
    assert!(!created1.updated_at.is_empty());

    let created2 = repo
        .create(&CustomModeInput {
            name: "Coding Prompt".to_string(),
            prompt: "Rewrite into a concise engineering prompt.".to_string(),
            icon: "code".to_string(),
            default_language: Some("en".to_string()),
        })
        .unwrap();
    assert!(created2.sort_order > created1.sort_order);

    let all = repo.get_all().unwrap();
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].id, created1.id);
    assert_eq!(all[1].id, created2.id);

    let updated = repo
        .update(
            &created1.id,
            &CustomModeInput {
                name: "Exec Summary".to_string(),
                prompt: "Write a 3-bullet executive summary.".to_string(),
                icon: "file-text".to_string(),
                default_language: Some("id".to_string()),
            },
        )
        .unwrap();
    assert_eq!(updated.id, created1.id);
    assert_eq!(updated.name, "Exec Summary");
    assert_eq!(updated.icon, "file-text");
    assert_eq!(updated.default_language.as_deref(), Some("id"));
    assert_eq!(repo.get(&created1.id).unwrap(), Some(updated));

    // Missing ID on update returns InvalidInput.
    let err = repo
        .update(
            "nonexistent-mode-id",
            &CustomModeInput {
                name: "Test".to_string(),
                prompt: "Prompt".to_string(),
                icon: "sparkles".to_string(),
                default_language: None,
            },
        )
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::InvalidInput);

    // Validation bounds: empty/too-long name & prompt, invalid icon.
    let invalid_cases = [
        CustomModeInput {
            name: "   ".to_string(),
            prompt: "Valid prompt".to_string(),
            icon: "sparkles".to_string(),
            default_language: None,
        },
        CustomModeInput {
            name: "a".repeat(MAX_CUSTOM_MODE_NAME_LEN + 1),
            prompt: "Valid prompt".to_string(),
            icon: "sparkles".to_string(),
            default_language: None,
        },
        CustomModeInput {
            name: "Valid".to_string(),
            prompt: "   ".to_string(),
            icon: "sparkles".to_string(),
            default_language: None,
        },
        CustomModeInput {
            name: "Valid".to_string(),
            prompt: "p".repeat(MAX_CUSTOM_MODE_PROMPT_LEN + 1),
            icon: "sparkles".to_string(),
            default_language: None,
        },
        CustomModeInput {
            name: "Valid".to_string(),
            prompt: "Valid prompt".to_string(),
            icon: "bad icon!\n".to_string(),
            default_language: None,
        },
    ];
    for case in &invalid_cases {
        let err = repo.create(case).unwrap_err();
        assert_eq!(
            err.code,
            ErrorCode::InvalidInput,
            "expected InvalidInput for {case:?}"
        );
    }
}

#[test]
fn custom_mode_delete_cascades_per_app_and_resets_active_mode_atomically() {
    let db = Database::open_in_memory().unwrap();
    let mode_repo = CustomModeRepository::new(&db);
    let app_repo = PerAppModeRepository::new(&db);
    let settings = SettingsManager::new(&db);

    let m1 = mode_repo
        .create(&CustomModeInput {
            name: "Mode One".to_string(),
            prompt: "Format one.".to_string(),
            icon: "sparkles".to_string(),
            default_language: None,
        })
        .unwrap();
    let m2 = mode_repo
        .create(&CustomModeInput {
            name: "Mode Two".to_string(),
            prompt: "Format two.".to_string(),
            icon: "list".to_string(),
            default_language: None,
        })
        .unwrap();

    let m1_ref = format_custom_mode_id(&m1.id);
    let m2_ref = format_custom_mode_id(&m2.id);
    assert_eq!(parse_custom_mode_id(&m1_ref), Some(m1.id.as_str()));
    assert_eq!(parse_custom_mode_id("dictation"), None);

    settings.set("active_mode", &m1_ref).unwrap();
    app_repo
        .upsert(&PerAppMode {
            id: 0,
            app_process_name: "code".to_string(),
            app_display_name: Some("VS Code".to_string()),
            mode_id: m1_ref.clone(),
        })
        .unwrap();
    app_repo
        .upsert(&PerAppMode {
            id: 0,
            app_process_name: "slack".to_string(),
            app_display_name: Some("Slack".to_string()),
            mode_id: m2_ref.clone(),
        })
        .unwrap();

    // AC-5.3: deleting m1 removes m1, removes its per-app rule, and resets active_mode to "dictation".
    mode_repo.delete(&m1.id).unwrap();

    assert_eq!(mode_repo.get(&m1.id).unwrap(), None);
    assert!(mode_repo.get(&m2.id).unwrap().is_some());
    assert_eq!(app_repo.mode_for("code").unwrap(), None);
    assert_eq!(app_repo.mode_for("slack").unwrap(), Some(m2_ref.clone()));
    assert_eq!(
        settings.get::<String>("active_mode").unwrap().as_deref(),
        Some("dictation")
    );

    // Deleting a non-existent custom mode returns InvalidInput and leaves m2 intact.
    settings.set("active_mode", &m2_ref).unwrap();
    let err = mode_repo.delete("does-not-exist").unwrap_err();
    assert_eq!(err.code, ErrorCode::InvalidInput);
    assert_eq!(
        settings.get::<String>("active_mode").unwrap().as_deref(),
        Some(m2_ref.as_str())
    );
}

#[test]
fn stt_segment_and_config_defaults_match_frozen_contract() {
    let seg = TranscriptSegment {
        start_ms: 1200,
        end_ms: 3400,
        text: "Hello".to_string(),
        raw_text: None,
        speaker: None,
    };
    let json = serde_json::to_string(&seg).unwrap();
    assert!(!json.contains("raw_text"));
    assert!(!json.contains("speaker"));
    let roundtrip: TranscriptSegment = serde_json::from_str(&json).unwrap();
    assert_eq!(roundtrip, seg);

    let result = TranscriptionResult::text_only("hi", "en");
    assert!(result.segments.is_empty());

    let cfg = SttConfig::default();
    assert!(!cfg.include_timestamps);
}
