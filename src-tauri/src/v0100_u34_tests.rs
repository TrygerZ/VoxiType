//! Mandor-owned contract tests for v0.10.0 U3.4:
//! - Multi-format export writers (`SRT`, `VTT`, `MD`, `JSON`)
//! - Empty-segments fallback and cue arrow escaping
//! - Timestamped `TXT`, `DOCX`, and `PDF` rendering via `write_transcript_rich`

use std::io::Read;
use std::path::PathBuf;

use crate::export::{write_transcript_rich, ExportFormat, RichTranscript};
use crate::stt::TranscriptSegment;

fn scratch_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("voxitype_u34_{label}_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn sample_segments() -> Vec<TranscriptSegment> {
    vec![
        TranscriptSegment {
            start_ms: 0,
            end_ms: 2500,
            text: "Welcome everyone to the review.".to_string(),
            raw_text: Some("welcome everyone to the review".to_string()),
            speaker: Some("Speaker 1".to_string()),
        },
        TranscriptSegment {
            start_ms: 65_250,
            end_ms: 70_000,
            text: "Arrow check --> safe.".to_string(),
            raw_text: None,
            speaker: None,
        },
        TranscriptSegment {
            start_ms: 3_661_000,
            end_ms: 3_661_000,
            text: "Past one hour mark.".to_string(),
            raw_text: None,
            speaker: None,
        },
    ]
}

#[test]
fn srt_export_formats_cues_escapes_arrows_and_handles_empty_fallback() {
    let dir = scratch_dir("srt");
    let segments = sample_segments();
    let item = RichTranscript {
        source_path: r"C:\audio\sync.wav",
        text: "Full transcript text.",
        segments: Some(&segments),
        duration_ms: Some(3_665_000),
        language: Some("en"),
        include_timestamps: true,
    };

    let path = write_transcript_rich(&dir, ExportFormat::Srt, &item).unwrap();
    assert_eq!(path.file_name().unwrap(), "sync.srt");
    let content = std::fs::read_to_string(&path).unwrap();
    assert!(content
        .contains("1\n00:00:00,000 --> 00:00:02,500\nSpeaker 1: Welcome everyone to the review."));
    assert!(content.contains("2\n00:01:05,250 --> 00:01:10,000\nArrow check -> safe."));
    assert!(!content.contains("Arrow check --> safe."));
    // Zero-duration cue must get a positive end timestamp (> start).
    assert!(content.contains("3\n01:01:01,000 --> 01:01:02,000\nPast one hour mark."));

    // Empty segments fallback emits a single valid cue covering duration_ms.
    let fallback_item = RichTranscript {
        source_path: r"C:\audio\noseg.wav",
        text: "Fallback text only.",
        segments: None,
        duration_ms: Some(4200),
        language: None,
        include_timestamps: false,
    };
    let fb_path = write_transcript_rich(&dir, ExportFormat::Srt, &fallback_item).unwrap();
    let fb_content = std::fs::read_to_string(&fb_path).unwrap();
    assert!(fb_content.contains("1\n00:00:00,000 --> 00:00:04,200\nFallback text only."));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn vtt_export_has_webvtt_header_dot_millis_and_fallback() {
    let dir = scratch_dir("vtt");
    let segments = sample_segments();
    let item = RichTranscript {
        source_path: "/tmp/talk.mp3",
        text: "Full text",
        segments: Some(&segments),
        duration_ms: Some(3_665_000),
        language: Some("en"),
        include_timestamps: true,
    };

    let path = write_transcript_rich(&dir, ExportFormat::Vtt, &item).unwrap();
    assert_eq!(path.file_name().unwrap(), "talk.vtt");
    let content = std::fs::read_to_string(&path).unwrap();
    assert!(content.starts_with("WEBVTT\n\n"));
    assert!(content
        .contains("00:00:00.000 --> 00:00:02.500\nSpeaker 1: Welcome everyone to the review."));
    assert!(content.contains("00:01:05.250 --> 00:01:10.000\nArrow check -> safe."));

    let fallback_item = RichTranscript {
        source_path: "/tmp/plain.mp3",
        text: "Plain line",
        segments: Some(&[]),
        duration_ms: None,
        language: None,
        include_timestamps: false,
    };
    let fb_path = write_transcript_rich(&dir, ExportFormat::Vtt, &fallback_item).unwrap();
    let fb = std::fs::read_to_string(&fb_path).unwrap();
    assert!(fb.starts_with("WEBVTT\n\n"));
    assert!(fb.contains("00:00:00.000 --> "));
    assert!(fb.contains("Plain line"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn markdown_and_json_exports_include_structured_blocks_and_metadata() {
    let dir = scratch_dir("md_json");
    let segments = sample_segments();
    let item = RichTranscript {
        source_path: r"C:\audio\standup.m4a",
        text: "Welcome everyone to the review. Arrow check --> safe. Past one hour mark.",
        segments: Some(&segments),
        duration_ms: Some(3_665_000),
        language: Some("en"),
        include_timestamps: true,
    };

    let md_path = write_transcript_rich(&dir, ExportFormat::Md, &item).unwrap();
    assert_eq!(md_path.file_name().unwrap(), "standup.md");
    let md = std::fs::read_to_string(&md_path).unwrap();
    assert!(md.starts_with("# standup.m4a"));
    assert!(md.contains("**[00:00]**"));
    assert!(md.contains("**[01:05]**"));
    assert!(md.contains("**[1:01:01]**"));

    let json_path = write_transcript_rich(&dir, ExportFormat::Json, &item).unwrap();
    assert_eq!(json_path.file_name().unwrap(), "standup.json");
    let json_raw = std::fs::read_to_string(&json_path).unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&json_raw).unwrap();
    assert_eq!(parsed["source"], "standup.m4a");
    assert_eq!(parsed["language"], "en");
    assert_eq!(parsed["duration_ms"], 3_665_000);
    assert_eq!(parsed["text"], item.text);
    assert_eq!(parsed["segments"].as_array().unwrap().len(), 3);
    assert_eq!(parsed["segments"][0]["start_ms"], 0);
    assert_eq!(
        parsed["segments"][0]["raw_text"],
        "welcome everyone to the review"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn document_formats_support_optional_timestamped_rendering() {
    let dir = scratch_dir("doc_ts");
    let segments = sample_segments();

    let with_ts = RichTranscript {
        source_path: r"C:\audio\notes.wav",
        text: "Plain paragraph.",
        segments: Some(&segments),
        duration_ms: Some(70_000),
        language: Some("en"),
        include_timestamps: true,
    };
    let txt_ts = write_transcript_rich(&dir, ExportFormat::Txt, &with_ts).unwrap();
    let txt_body = std::fs::read_to_string(&txt_ts).unwrap();
    assert!(txt_body.contains("[00:00] Speaker 1: Welcome everyone to the review."));
    assert!(txt_body.contains("[01:05] Arrow check --> safe."));

    let docx_ts = write_transcript_rich(&dir, ExportFormat::Docx, &with_ts).unwrap();
    let docx_bytes = std::fs::read(&docx_ts).unwrap();
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(docx_bytes)).unwrap();
    let mut xml = String::new();
    zip.by_name("word/document.xml")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    assert!(xml.contains("[00:00] Speaker 1: Welcome everyone to the review."));
    assert!(xml.contains("[01:05] Arrow check --&gt; safe."));

    let pdf_ts = write_transcript_rich(&dir, ExportFormat::Pdf, &with_ts).unwrap();
    let pdf_bytes = std::fs::read(&pdf_ts).unwrap();
    let pdf_text = String::from_utf8_lossy(&pdf_bytes);
    assert!(pdf_text.contains("[00:00]"));

    let without_ts = RichTranscript {
        include_timestamps: false,
        ..with_ts
    };
    let txt_plain = write_transcript_rich(&dir, ExportFormat::Txt, &without_ts).unwrap();
    assert_eq!(
        std::fs::read_to_string(&txt_plain).unwrap(),
        "Plain paragraph."
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn srt_and_vtt_strip_blank_lines_inside_multi_paragraph_cues() {
    let dir = scratch_dir("cue_blank_lines");
    let multi_para = "Paragraph one.\n\nParagraph two.\r\n\r\n   \nParagraph three.";

    let fallback = RichTranscript {
        source_path: r"C:\audio\email.wav",
        text: multi_para,
        segments: None,
        duration_ms: Some(9_000),
        language: Some("en"),
        include_timestamps: false,
    };
    let srt_fb =
        std::fs::read_to_string(write_transcript_rich(&dir, ExportFormat::Srt, &fallback).unwrap())
            .unwrap();
    assert_eq!(
        srt_fb,
        "1\n00:00:00,000 --> 00:00:09,000\nParagraph one.\nParagraph two.\nParagraph three.\n"
    );
    assert!(!srt_fb.contains("\n\n"));

    let vtt_fb =
        std::fs::read_to_string(write_transcript_rich(&dir, ExportFormat::Vtt, &fallback).unwrap())
            .unwrap();
    assert_eq!(
        vtt_fb,
        "WEBVTT\n\n00:00:00.000 --> 00:00:09.000\nParagraph one.\nParagraph two.\nParagraph three.\n"
    );

    let segs = vec![TranscriptSegment {
        start_ms: 0,
        end_ms: 5_000,
        text: "Line A\n\nLine B --> C".to_string(),
        raw_text: None,
        speaker: Some("Host".to_string()),
    }];
    let with_segs = RichTranscript {
        source_path: r"C:\audio\seg_para.wav",
        text: "Line A Line B",
        segments: Some(&segs),
        duration_ms: Some(5_000),
        language: Some("en"),
        include_timestamps: true,
    };
    let srt_seg = std::fs::read_to_string(
        write_transcript_rich(&dir, ExportFormat::Srt, &with_segs).unwrap(),
    )
    .unwrap();
    assert_eq!(
        srt_seg,
        "1\n00:00:00,000 --> 00:00:05,000\nHost: Line A\nLine B -> C\n"
    );
    let vtt_seg = std::fs::read_to_string(
        write_transcript_rich(&dir, ExportFormat::Vtt, &with_segs).unwrap(),
    )
    .unwrap();
    assert_eq!(
        vtt_seg,
        "WEBVTT\n\n00:00:00.000 --> 00:00:05.000\nHost: Line A\nLine B -> C\n"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
