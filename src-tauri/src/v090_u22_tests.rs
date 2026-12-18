//! Mandor-owned contract tests for v0.9.0 U2.2:
//! - Hybrid hotwords (`language = "all"` Universal + opt-in `include_all_on_auto`)
//! - Non-EN/ID language normalization and EN/ID heuristic bypass in Groq STT and batch pipeline

use std::sync::{Arc, Mutex};

use async_trait::async_trait;

use crate::error::Result;
use crate::injection::{InjectResult, InjectStrategy, TextInjector};
use crate::llm::{LlmFormatter, LlmMode};
use crate::pipeline::batch::{run_batch_with_transcription, PostProcess, TranslateOpts};
use crate::storage::dictionary::UNIVERSAL_LANGUAGE;
use crate::storage::{Database, DictionaryEntry, DictionaryRepository};
use crate::stt::groq_stt::{normalize_language, resolve_detected_language};
use crate::stt::TranscriptionResult;

fn make_entry(id: &str, word: &str, language: &str, is_active: bool) -> DictionaryEntry {
    DictionaryEntry {
        id: id.to_string(),
        word: word.to_string(),
        pronunciation: None,
        category: "custom".to_string(),
        replacement: None,
        language: language.to_string(),
        usage_count: 0,
        is_active,
    }
}

#[test]
fn hotwords_for_stt_always_includes_universal_and_gates_specific_on_auto() {
    let db = Database::open_in_memory().unwrap();
    let repo = DictionaryRepository::new(&db);

    repo.upsert(&make_entry("1", "VoxiType", UNIVERSAL_LANGUAGE, true))
        .unwrap();
    repo.upsert(&make_entry("2", "Tauri", UNIVERSAL_LANGUAGE, true))
        .unwrap();
    repo.upsert(&make_entry(
        "3",
        "InactiveUniversal",
        UNIVERSAL_LANGUAGE,
        false,
    ))
    .unwrap();
    repo.upsert(&make_entry("4", "Kubernetes", "en", true))
        .unwrap();
    repo.upsert(&make_entry("5", "Pancasila", "id", true))
        .unwrap();
    repo.upsert(&make_entry("6", "Shinkansen", "ja", true))
        .unwrap();

    // Auto with opt-in disabled: ONLY Universal active words.
    let auto_default = repo.get_hotwords_for_stt("auto", false).unwrap();
    assert_eq!(auto_default.len(), 2);
    assert!(auto_default.contains(&"VoxiType".to_string()));
    assert!(auto_default.contains(&"Tauri".to_string()));
    assert!(!auto_default.contains(&"InactiveUniversal".to_string()));
    assert!(!auto_default.contains(&"Kubernetes".to_string()));

    // Auto with opt-in enabled: ALL active words across every language.
    let auto_all = repo.get_hotwords_for_stt("auto", true).unwrap();
    assert_eq!(auto_all.len(), 5);
    assert!(auto_all.contains(&"VoxiType".to_string()));
    assert!(auto_all.contains(&"Kubernetes".to_string()));
    assert!(auto_all.contains(&"Pancasila".to_string()));
    assert!(auto_all.contains(&"Shinkansen".to_string()));

    // Explicit language: that language's active words PLUS Universal active words.
    let en_words = repo.get_hotwords_for_stt("en", false).unwrap();
    assert_eq!(en_words.len(), 3);
    assert!(en_words.contains(&"VoxiType".to_string()));
    assert!(en_words.contains(&"Tauri".to_string()));
    assert!(en_words.contains(&"Kubernetes".to_string()));
    assert!(!en_words.contains(&"Pancasila".to_string()));

    let ja_words = repo.get_hotwords_for_stt("ja", false).unwrap();
    assert_eq!(ja_words.len(), 3);
    assert!(ja_words.contains(&"VoxiType".to_string()));
    assert!(ja_words.contains(&"Tauri".to_string()));
    assert!(ja_words.contains(&"Shinkansen".to_string()));
}

#[test]
fn groq_normalize_language_maps_verbose_whisper_names_to_iso_codes() {
    let cases = [
        (Some("indonesian"), "id"),
        (Some("english"), "en"),
        (Some("malay"), "ms"),
        (Some("chinese"), "zh"),
        (Some("japanese"), "ja"),
        (Some("korean"), "ko"),
        (Some("spanish"), "es"),
        (Some("french"), "fr"),
        (Some("german"), "de"),
        (Some("portuguese"), "pt"),
        (Some("italian"), "it"),
        (Some("dutch"), "nl"),
        (Some("russian"), "ru"),
        (Some("arabic"), "ar"),
        (Some("hindi"), "hi"),
        (Some("thai"), "th"),
        (Some("vietnamese"), "vi"),
        (Some("tagalog"), "tl"),
        (Some("turkish"), "tr"),
        (Some("polish"), "pl"),
        (Some("ukrainian"), "uk"),
        (Some("swedish"), "sv"),
        (Some("danish"), "da"),
        (Some("norwegian"), "no"),
        (Some("finnish"), "fi"),
        (Some("czech"), "cs"),
        (Some("greek"), "el"),
        (Some("hebrew"), "he"),
        (Some("romanian"), "ro"),
        (Some("hungarian"), "hu"),
        (Some("JA"), "ja"),
        (Some(""), "unknown"),
        (None, "unknown"),
    ];
    for (input, expected) in cases {
        assert_eq!(
            normalize_language(input),
            expected,
            "normalize_language({input:?}) should return '{expected}'"
        );
    }
}

#[test]
fn groq_resolve_detected_language_bypasses_en_id_override_for_non_en_id() {
    // Spanish/French contain short words like "a", "on", "no", "in" that overlap English markers.
    assert_eq!(
        resolve_detected_language("Voy a ir a la playa hoy", "es", "auto"),
        "es"
    );
    assert_eq!(
        resolve_detected_language("Il a dit on va partir", "fr", "auto"),
        "fr"
    );
    // Malay overlaps Indonesian markers ("yang", "dan", "di", "saya").
    assert_eq!(
        resolve_detected_language("Saya dan dia di rumah yang besar", "ms", "auto"),
        "ms"
    );
    // Explicit non-EN/ID requested language with unknown response keeps requested language.
    assert_eq!(
        resolve_detected_language("Voy a ir a la tienda", "unknown", "es"),
        "es"
    );
    // Japanese stays "ja".
    assert_eq!(
        resolve_detected_language("今日はいい天気です", "ja", "auto"),
        "ja"
    );
    // EN/ID reconciliation still works for auto-detected English/Indonesian.
    assert_eq!(
        resolve_detected_language("This is the best app for me", "id", "auto"),
        "en"
    );
    assert_eq!(
        resolve_detected_language("Saya pergi ke pasar dengan mereka", "en", "auto"),
        "id"
    );
}

struct SpyTranslator {
    calls: Mutex<Vec<(String, String)>>,
}

impl SpyTranslator {
    fn new() -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
        }
    }

    fn calls(&self) -> Vec<(String, String)> {
        self.calls.lock().unwrap().clone()
    }
}

#[async_trait]
impl LlmFormatter for SpyTranslator {
    async fn format(&self, text: &str, _mode: &LlmMode, _language: &str) -> Result<String> {
        Ok(text.to_string())
    }

    async fn translate(&self, text: &str, source: &str, target: &str) -> Result<String> {
        self.calls
            .lock()
            .unwrap()
            .push((source.to_string(), target.to_string()));
        Ok(format!("[{source}->{target}] {text}"))
    }

    fn name(&self) -> &'static str {
        "spy"
    }
}

struct NoopInjector;

impl TextInjector for NoopInjector {
    fn inject(&self, text: &str) -> Result<InjectResult> {
        Ok(InjectResult {
            success: true,
            strategy: InjectStrategy::Clipboard,
            chars_injected: text.chars().count() as u32,
            duration_ms: 1,
        })
    }
    fn inject_keystroke(&self, text: &str) -> Result<InjectResult> {
        self.inject(text)
    }
    fn inject_clipboard(&self, text: &str) -> Result<InjectResult> {
        self.inject(text)
    }
}

#[tokio::test]
async fn batch_translation_does_not_skip_non_en_id_due_to_en_id_marker_overlap() {
    // Spanish sentence contains " a " which overlaps EN_MARKERS, and Malay contains
    // " yang ", " dan ", " di " which overlap ID_MARKERS. Neither should skip translation!
    let cases = [
        ("Voy a ir a la playa hoy", "es", "en"),
        ("Il a dit on va voir", "fr", "en"),
        ("Saya dan dia di rumah yang besar", "ms", "id"),
        ("今日は a の日です", "ja", "en"),
    ];

    for (text, src, tgt) in cases {
        let llm = Arc::new(SpyTranslator::new());
        let outcome = run_batch_with_transcription(
            TranscriptionResult::text_only(text, src),
            llm.clone(),
            &LlmMode::Dictation,
            &PostProcess::default(),
            Some(&TranslateOpts {
                target: tgt.to_string(),
            }),
            Arc::new(NoopInjector),
            || Ok(()),
        )
        .await
        .unwrap();

        assert_eq!(
            llm.calls(),
            vec![(src.to_string(), tgt.to_string())],
            "expected translation {src}->{tgt} to run for '{text}', not be skipped by EN/ID heuristic"
        );
        assert!(outcome
            .formatted_text
            .starts_with(&format!("[{src}->{tgt}]")));
    }
}
