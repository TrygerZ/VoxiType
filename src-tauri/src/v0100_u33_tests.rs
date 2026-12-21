//! Mandor-owned contract tests for v0.10.0 U3.3:
//! - Sample-counted `ChunkSplitter` offsets across multi-chunk streams (AC-4.1)
//! - Segment shifting in `transcribe_audio_chunks`
//! - Dual-track numbered-segment LLM formatting & strict malformed-index fallback (AC-4.3)
//! - Custom `LlmMode` propagation and local `RuleBasedFormatter` segment cleaning

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use tokio::sync::mpsc;

use crate::audio::file_decode::{AudioChunk, ChunkSplitter};
use crate::error::Result;
use crate::llm::prompts::numbered_segments_mode;
use crate::llm::rule_based::RuleBasedFormatter;
use crate::llm::{LlmFormatter, LlmMode, RuleBasedConfig};
use crate::pipeline::file_job::{
    parse_numbered_segments, post_process, transcribe_audio_chunks, PostOptions, RawTranscript,
};
use crate::stt::{SttConfig, SttEngine, TranscriptSegment, TranscriptionResult};

struct ChunkSegmentStt;

#[async_trait]
impl SttEngine for ChunkSegmentStt {
    async fn transcribe(&self, audio: &[f32], _config: &SttConfig) -> Result<TranscriptionResult> {
        let tag = audio.len();
        Ok(TranscriptionResult {
            text: format!("part {tag}"),
            confidence: Some(0.95),
            language: "en".to_string(),
            duration_ms: 4000,
            segments: vec![
                TranscriptSegment {
                    start_ms: 0,
                    end_ms: 1500,
                    text: format!("alpha {tag}"),
                    raw_text: None,
                    speaker: Some("S1".to_string()),
                },
                TranscriptSegment {
                    start_ms: 2000,
                    end_ms: 4000,
                    text: format!("beta {tag}"),
                    raw_text: None,
                    speaker: None,
                },
            ],
        })
    }

    fn name(&self) -> &'static str {
        "chunk_seg_stt"
    }
}

struct ScriptedLlm {
    responses: Mutex<Vec<String>>,
    seen_modes: Mutex<Vec<LlmMode>>,
}

impl ScriptedLlm {
    fn new(responses: Vec<&str>) -> Self {
        Self {
            responses: Mutex::new(responses.into_iter().map(str::to_string).collect()),
            seen_modes: Mutex::new(Vec::new()),
        }
    }
}

#[async_trait]
impl LlmFormatter for ScriptedLlm {
    async fn format(&self, _text: &str, mode: &LlmMode, _lang: &str) -> Result<String> {
        self.seen_modes.lock().unwrap().push(mode.clone());
        let mut q = self.responses.lock().unwrap();
        Ok(if q.is_empty() {
            String::new()
        } else {
            q.remove(0)
        })
    }

    async fn translate(&self, text: &str, _src: &str, _tgt: &str) -> Result<String> {
        Ok(text.to_string())
    }

    fn name(&self) -> &'static str {
        "openai_compat_cloud"
    }
}

#[test]
fn chunk_splitter_tracks_exact_sample_counted_offsets_across_chunks() {
    // 16 kHz: 16_000 samples = 1000 ms. Build 2.5 seconds of audio with quiet windows.
    let mut splitter = ChunkSplitter::new(16_000, 3_200, 3_200);
    let mut audio = vec![0.4_f32; 40_000];
    // Insert silence near the 1s and 2s cut boundaries.
    for s in &mut audio[14_400..15_200] {
        *s = 0.0;
    }
    for s in &mut audio[30_400..31_200] {
        *s = 0.0;
    }

    let mut chunks = splitter.push_with_offsets(&audio);
    if let Some(tail) = splitter.finish_with_offset() {
        chunks.push(tail);
    }

    assert!(
        chunks.len() >= 3,
        "expected >= 3 chunks, got {}",
        chunks.len()
    );
    let mut expected_samples: u64 = 0;
    for chunk in &chunks {
        assert_eq!(
            chunk.start_offset_ms,
            expected_samples * 1000 / 16_000,
            "chunk start_offset_ms must match exact cumulative emitted samples"
        );
        expected_samples += chunk.samples.len() as u64;
    }
    assert_eq!(expected_samples as usize, audio.len());
}

#[tokio::test]
async fn transcribe_audio_chunks_shifts_segments_by_exact_chunk_offset() {
    let (tx, rx) = mpsc::channel(4);
    tx.send(AudioChunk {
        samples: vec![0.0; 100],
        start_offset_ms: 0,
    })
    .await
    .unwrap();
    tx.send(AudioChunk {
        samples: vec![0.0; 200],
        start_offset_ms: 600_000,
    })
    .await
    .unwrap();
    drop(tx);

    let cancel = Arc::new(AtomicBool::new(false));
    let raw = transcribe_audio_chunks(
        rx,
        Arc::new(ChunkSegmentStt),
        &SttConfig {
            language: "en".to_string(),
            include_timestamps: true,
            ..Default::default()
        },
        &cancel,
        2,
        |_| {},
    )
    .await
    .unwrap();

    assert_eq!(raw.segments.len(), 4);
    assert_eq!(
        (raw.segments[0].start_ms, raw.segments[0].end_ms),
        (0, 1500)
    );
    assert_eq!(raw.segments[0].text, "alpha 100");
    assert_eq!(raw.segments[0].speaker.as_deref(), Some("S1"));

    assert_eq!(
        (raw.segments[1].start_ms, raw.segments[1].end_ms),
        (2000, 4000)
    );
    assert_eq!(
        (raw.segments[2].start_ms, raw.segments[2].end_ms),
        (600_000, 601_500)
    );
    assert_eq!(raw.segments[2].text, "alpha 200");
    assert_eq!(
        (raw.segments[3].start_ms, raw.segments[3].end_ms),
        (602_000, 604_000)
    );
    assert_eq!(raw.segments[3].text, "beta 200");
}

#[tokio::test]
async fn transcribe_audio_chunks_drops_segments_when_include_timestamps_is_false() {
    let (tx, rx) = mpsc::channel(2);
    tx.send(AudioChunk {
        samples: vec![0.0; 100],
        start_offset_ms: 0,
    })
    .await
    .unwrap();
    drop(tx);

    let cancel = Arc::new(AtomicBool::new(false));
    let raw = transcribe_audio_chunks(
        rx,
        Arc::new(ChunkSegmentStt),
        &SttConfig {
            language: "en".to_string(),
            include_timestamps: false,
            ..Default::default()
        },
        &cancel,
        1,
        |_| {},
    )
    .await
    .unwrap();

    assert!(
        raw.segments.is_empty(),
        "segments returned unconditionally by Groq/OpenAI must be dropped when include_timestamps is false"
    );

    let llm = Arc::new(ScriptedLlm::new(vec![
        "Subject: Update\n\nHi team,\n\nDone.",
    ]));
    let out = post_process(
        &raw,
        &PostOptions {
            formatter: Some(llm.clone()),
            replacements: None,
            mode: LlmMode::Email,
        },
        &AtomicBool::new(false),
        |_| {},
    )
    .await;

    assert!(out.segments.is_empty());
    assert!(out.llm_issue.is_none());
    assert_eq!(out.text, "Subject: Update\n\nHi team,\n\nDone.");
    assert_eq!(*llm.seen_modes.lock().unwrap(), vec![LlmMode::Email]);
}

#[test]
fn parse_numbered_segments_enforces_exact_sequence_and_rejects_malformed() {
    let valid = parse_numbered_segments("[0] Hello world.\n[1] Second line.", 2).unwrap();
    assert_eq!(valid, vec!["Hello world.", "Second line."]);

    // Missing index [1]
    assert!(parse_numbered_segments("[0] Only one.", 2).is_none());
    // Duplicate index [0]
    assert!(parse_numbered_segments("[0] First.\n[0] Duplicate.", 2).is_none());
    // Reordered indices
    assert!(parse_numbered_segments("[1] Second.\n[0] First.", 2).is_none());
    // Extra index
    assert!(parse_numbered_segments("[0] A.\n[1] B.\n[2] C.", 2).is_none());
    // Empty text after tag
    assert!(parse_numbered_segments("[0] A.\n[1]   ", 2).is_none());
    // Stray unnumbered commentary line
    assert!(parse_numbered_segments("Here is the result:\n[0] A.\n[1] B.", 2).is_none());
}

#[tokio::test]
async fn post_process_formats_numbered_segments_preserving_raw_text_and_mode() {
    let llm = Arc::new(ScriptedLlm::new(vec!["[0] Hello world.\n[1] Next topic."]));
    let raw = RawTranscript {
        text: "um hello world uh next topic".to_string(),
        language: "en".to_string(),
        duration_ms: 5000,
        chunks_done: 1,
        stt_issue: None,
        segments: vec![
            TranscriptSegment {
                start_ms: 1000,
                end_ms: 3000,
                text: "um hello world".to_string(),
                raw_text: None,
                speaker: Some("Speaker 1".to_string()),
            },
            TranscriptSegment {
                start_ms: 3200,
                end_ms: 5000,
                text: "uh next topic".to_string(),
                raw_text: None,
                speaker: None,
            },
        ],
    };

    let mode = LlmMode::Custom("Use concise bullet style.".to_string());
    let numbered = numbered_segments_mode(&mode);
    match &numbered {
        LlmMode::Custom(prompt) => {
            assert!(prompt.contains("Use concise bullet style."));
            assert!(prompt.contains("[0]"));
        }
        other => panic!("expected Custom mode wrapper, got {other:?}"),
    }

    let out = post_process(
        &raw,
        &PostOptions {
            formatter: Some(llm.clone()),
            replacements: Some(vec![("world".to_string(), "VoxiType".to_string())]),
            mode,
        },
        &AtomicBool::new(false),
        |_| {},
    )
    .await;

    assert!(out.llm_issue.is_none());
    assert_eq!(out.segments.len(), 2);
    assert_eq!(
        (out.segments[0].start_ms, out.segments[0].end_ms),
        (1000, 3000)
    );
    assert_eq!(out.segments[0].text, "Hello VoxiType.");
    assert_eq!(out.segments[0].raw_text.as_deref(), Some("um hello world"));
    assert_eq!(out.segments[0].speaker.as_deref(), Some("Speaker 1"));

    assert_eq!(
        (out.segments[1].start_ms, out.segments[1].end_ms),
        (3200, 5000)
    );
    assert_eq!(out.segments[1].text, "Next topic.");
    assert_eq!(out.segments[1].raw_text.as_deref(), Some("uh next topic"));
    assert_eq!(out.text, "Hello VoxiType. Next topic.");

    let seen = llm.seen_modes.lock().unwrap();
    assert_eq!(seen.len(), 1);
    match &seen[0] {
        LlmMode::Custom(p) => assert!(p.contains("Use concise bullet style.")),
        other => panic!("expected numbered custom mode, got {other:?}"),
    }
}

#[tokio::test]
async fn post_process_falls_back_to_raw_segments_when_llm_breaks_alignment() {
    let raw = RawTranscript {
        text: "hello voxitype second line".to_string(),
        language: "en".to_string(),
        duration_ms: 4000,
        chunks_done: 1,
        stt_issue: None,
        segments: vec![
            TranscriptSegment {
                start_ms: 0,
                end_ms: 1800,
                text: "hello voxitype".to_string(),
                raw_text: None,
                speaker: None,
            },
            TranscriptSegment {
                start_ms: 2000,
                end_ms: 4000,
                text: "second line".to_string(),
                raw_text: None,
                speaker: None,
            },
        ],
    };

    for bad_reply in [
        "[0] Merged both lines into one.",
        "[1] Reordered.\n[0] Backwards.",
        "[0] First.\n[0] Duplicate.",
    ] {
        let llm = Arc::new(ScriptedLlm::new(vec![bad_reply]));
        let out = post_process(
            &raw,
            &PostOptions {
                formatter: Some(llm),
                replacements: Some(vec![("voxitype".to_string(), "VoxiType".to_string())]),
                mode: LlmMode::Dictation,
            },
            &AtomicBool::new(false),
            |_| {},
        )
        .await;

        assert!(
            out.llm_issue.is_some(),
            "malformed LLM reply must report llm_issue: {bad_reply}"
        );
        assert_eq!(out.segments.len(), 2);
        assert_eq!(
            (out.segments[0].start_ms, out.segments[0].end_ms),
            (0, 1800)
        );
        assert_eq!(out.segments[0].text, "hello VoxiType");
        assert_eq!(out.segments[0].raw_text, None);
        assert_eq!(
            (out.segments[1].start_ms, out.segments[1].end_ms),
            (2000, 4000)
        );
        assert_eq!(out.segments[1].text, "second line");
        assert_eq!(out.segments[1].raw_text, None);
    }
}

#[tokio::test]
async fn post_process_non_segmented_propagates_mode_and_rule_based_handles_segments() {
    // Non-segmented path must forward options.mode to formatter instead of hardcoded Dictation.
    let llm = Arc::new(ScriptedLlm::new(vec!["Formatted email body."]));
    let plain_raw = RawTranscript {
        text: "send update to team".to_string(),
        language: "en".to_string(),
        duration_ms: 2000,
        chunks_done: 1,
        stt_issue: None,
        segments: Vec::new(),
    };
    let out = post_process(
        &plain_raw,
        &PostOptions {
            formatter: Some(llm.clone()),
            replacements: None,
            mode: LlmMode::Email,
        },
        &AtomicBool::new(false),
        |_| {},
    )
    .await;
    assert_eq!(out.text, "Formatted email body.");
    assert_eq!(*llm.seen_modes.lock().unwrap(), vec![LlmMode::Email]);

    // RuleBasedFormatter cleans each timed segment individually without failing index parsing.
    let rb = Arc::new(RuleBasedFormatter::new(RuleBasedConfig::default()));
    let seg_raw = RawTranscript {
        text: "um hello uh world".to_string(),
        language: "en".to_string(),
        duration_ms: 3000,
        chunks_done: 1,
        stt_issue: None,
        segments: vec![
            TranscriptSegment {
                start_ms: 0,
                end_ms: 1500,
                text: "um hello".to_string(),
                raw_text: None,
                speaker: None,
            },
            TranscriptSegment {
                start_ms: 1500,
                end_ms: 3000,
                text: "uh world".to_string(),
                raw_text: None,
                speaker: None,
            },
        ],
    };
    let rb_out = post_process(
        &seg_raw,
        &PostOptions {
            formatter: Some(rb),
            replacements: None,
            mode: LlmMode::Dictation,
        },
        &AtomicBool::new(false),
        |_| {},
    )
    .await;
    assert!(rb_out.llm_issue.is_none());
    assert_eq!(rb_out.segments.len(), 2);
    assert_eq!(rb_out.segments[0].text, "Hello.");
    assert_eq!(rb_out.segments[0].raw_text.as_deref(), Some("um hello"));
    assert_eq!(rb_out.segments[1].text, "World.");
    assert_eq!(rb_out.segments[1].raw_text.as_deref(), Some("uh world"));
}
