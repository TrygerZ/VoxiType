//! File transcription orchestration: chunked STT, then optional segmented
//! LLM formatting and dictionary replacements.
//!
//! Runs outside the recording state machine so it can proceed in parallel
//! with hotkey dictation. Pure over engine traits for testability.
//!
//! Transcript content is never discarded once produced: an STT failure after
//! some chunks keeps the finished part, and LLM failures or a user stop during
//! cleanup keep raw text for the affected segments. Each case is reported as a
//! [`StageIssue`] so the user knows the result is partial.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;
use tokio::sync::mpsc;

use crate::audio::file_decode::AudioChunk;
use crate::audio::TARGET_SAMPLE_RATE;
use crate::error::{AppError, ErrorCode, Result};
use crate::llm::prompts::numbered_segments_mode;
use crate::llm::{LlmFormatter, LlmMode};
use crate::stt::{SttConfig, SttEngine, TranscriptSegment, TranscriptionResult};

/// Words per LLM call. Groq caps completions at 500 tokens and Indonesian
/// runs about 2 tokens per word, so 180 words keeps the formatted output
/// under the cap with headroom.
pub const LLM_SEGMENT_MAX_WORDS: usize = 180;
/// Prefer ending a segment at a sentence boundary once it holds this many words.
const LLM_SEGMENT_MIN_WORDS: usize = 120;
const CANCEL_POLL_INTERVAL: Duration = Duration::from_millis(200);
const SENTENCE_TERMINATORS: [char; 3] = ['.', '?', '!'];
const HTTP_TOO_MANY_REQUESTS: u16 = 429;
/// Per-minute token quotas reset within a minute; the engine's own short
/// backoff has already been exhausted when a 429 reaches this layer.
const RATE_LIMIT_WAIT: Duration = Duration::from_secs(20);
const RATE_LIMIT_RETRIES: u32 = 3;
const STOPPED_BY_USER: &str = "Stopped by user";
const ALIGNMENT_MISMATCH_REASON: &str = "LLM altered segment alignment; kept raw segments";
const RULE_BASED_FORMATTER_NAME: &str = "rule_based";
const MS_PER_SECOND: u64 = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "stage", rename_all = "snake_case")]
pub enum Progress {
    Transcribing { done: u32, total: u32 },
    Formatting { done: u32, total: u32 },
}

/// A stage that finished only partially. For STT, `count` is the number of
/// chunks transcribed before the failure; for LLM cleanup, `count` is the
/// number of segments left as raw text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StageIssue {
    pub count: u32,
    pub total: u32,
    pub reason: String,
}

#[derive(Debug)]
pub struct RawTranscript {
    pub text: String,
    pub language: String,
    pub duration_ms: u64,
    /// Chunks transcribed before an STT or decode failure stopped the job.
    pub chunks_done: u32,
    pub stt_issue: Option<StageIssue>,
    pub segments: Vec<TranscriptSegment>,
}

/// Optional post-processing chosen per job.
pub struct PostOptions {
    pub formatter: Option<Arc<dyn LlmFormatter>>,
    pub replacements: Option<Vec<(String, String)>>,
    pub mode: LlmMode,
}

pub struct Processed {
    pub text: String,
    pub segments: Vec<TranscriptSegment>,
    pub llm_issue: Option<StageIssue>,
}

struct TranscribeState {
    parts: Vec<String>,
    segments: Vec<TranscriptSegment>,
    language: String,
    duration_ms: u64,
    done: u32,
    stt_issue: Option<StageIssue>,
}

impl TranscribeState {
    fn new(language: &str) -> Self {
        Self {
            parts: Vec::new(),
            segments: Vec::new(),
            language: language.to_string(),
            duration_ms: 0,
            done: 0,
            stt_issue: None,
        }
    }

    fn record(&mut self, result: TranscriptionResult, offset_ms: u64, include_timestamps: bool) {
        if !is_resolved_language(&self.language) && is_resolved_language(&result.language) {
            self.language = result.language;
        }
        self.duration_ms += result.duration_ms;
        let text = result.text.trim();
        if !text.is_empty() {
            self.parts.push(text.to_string());
        }
        if include_timestamps {
            for mut seg in result.segments {
                seg.start_ms = seg.start_ms.saturating_add(offset_ms);
                seg.end_ms = seg.end_ms.saturating_add(offset_ms);
                self.segments.push(seg);
            }
        }
        self.done += 1;
    }

    fn finish(self, cancel: &AtomicBool) -> Result<RawTranscript> {
        if cancel.load(Ordering::Relaxed) {
            return Err(cancelled());
        }
        Ok(RawTranscript {
            text: self.parts.join(" "),
            language: self.language,
            duration_ms: self.duration_ms,
            chunks_done: self.done,
            stt_issue: self.stt_issue,
            segments: self.segments,
        })
    }
}

async fn run_chunk(
    chunk: AudioChunk,
    stt: &dyn SttEngine,
    config: &SttConfig,
    cancel: &Arc<AtomicBool>,
    total: u32,
    state: &mut TranscribeState,
    on_progress: &impl Fn(Progress),
) -> Result<bool> {
    match stt
        .transcribe_cancellable(&chunk.samples, config, cancel)
        .await
    {
        Ok(result) => {
            state.record(result, chunk.start_offset_ms, config.include_timestamps);
            on_progress(Progress::Transcribing {
                done: state.done,
                total: total.max(state.done),
            });
            Ok(true)
        }
        Err(e) if e.code == ErrorCode::Cancelled => Err(e),
        Err(e) if state.done == 0 => Err(e),
        Err(e) => {
            state.stt_issue = Some(StageIssue {
                count: state.done,
                total: total.max(state.done + 1),
                reason: e.message,
            });
            Ok(false)
        }
    }
}

/// Transcribe sample-offset-tagged chunks as the decoder produces them, shifting
/// each chunk's returned segments by its exact `start_offset_ms`.
pub async fn transcribe_audio_chunks(
    mut chunks: mpsc::Receiver<AudioChunk>,
    stt: Arc<dyn SttEngine>,
    config: &SttConfig,
    cancel: &Arc<AtomicBool>,
    total: u32,
    on_progress: impl Fn(Progress),
) -> Result<RawTranscript> {
    let mut state = TranscribeState::new(&config.language);
    on_progress(Progress::Transcribing { done: 0, total });
    while let Some(chunk) = chunks.recv().await {
        if !run_chunk(
            chunk,
            stt.as_ref(),
            config,
            cancel,
            total,
            &mut state,
            &on_progress,
        )
        .await?
        {
            break;
        }
    }
    state.finish(cancel)
}

/// Parse strict numbered segment output (`[0] text\n[1] text\n...`).
/// Returns `None` if any index in `0..expected` is missing, duplicated,
/// out of order, extra, or empty.
pub fn parse_numbered_segments(output: &str, expected: usize) -> Option<Vec<String>> {
    let mut parsed = Vec::with_capacity(expected);
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let (idx_str, body) = parse_numbered_line(trimmed)?;
        if parsed.len() >= expected || idx_str != parsed.len().to_string() {
            return None;
        }
        parsed.push(body.to_string());
    }
    (parsed.len() == expected).then_some(parsed)
}

fn parse_numbered_line(line: &str) -> Option<(&str, &str)> {
    let rest = line.strip_prefix('[')?;
    let (idx_str, after) = rest.split_once(']')?;
    if !after.starts_with(char::is_whitespace) {
        return None;
    }
    let body = after.trim();
    (!body.is_empty()).then_some((idx_str, body))
}

fn cancelled() -> AppError {
    AppError::cancelled("File transcription cancelled")
}

async fn until_cancelled(cancel: &AtomicBool) {
    while !cancel.load(Ordering::Relaxed) {
        tokio::time::sleep(CANCEL_POLL_INTERVAL).await;
    }
}

fn is_resolved_language(language: &str) -> bool {
    !matches!(language, "" | "auto" | "unknown")
}

/// Transcribe chunks as the decoder produces them. `total` is an estimate
/// (0 when the file reports no duration). Cancelling discards the job; an STT
/// failure after at least one chunk keeps what was transcribed.
pub async fn transcribe_chunks(
    mut chunks: mpsc::Receiver<Vec<f32>>,
    stt: Arc<dyn SttEngine>,
    config: &SttConfig,
    cancel: &Arc<AtomicBool>,
    total: u32,
    on_progress: impl Fn(Progress),
) -> Result<RawTranscript> {
    let mut state = TranscribeState::new(&config.language);
    let mut emitted_samples: u64 = 0;
    on_progress(Progress::Transcribing { done: 0, total });
    while let Some(samples) = chunks.recv().await {
        let start_offset_ms =
            emitted_samples.saturating_mul(MS_PER_SECOND) / TARGET_SAMPLE_RATE as u64;
        emitted_samples = emitted_samples.saturating_add(samples.len() as u64);
        let chunk = AudioChunk {
            samples,
            start_offset_ms,
        };
        if !run_chunk(
            chunk,
            stt.as_ref(),
            config,
            cancel,
            total,
            &mut state,
            &on_progress,
        )
        .await?
        {
            break;
        }
    }
    state.finish(cancel)
}

fn apply_optional_replacements(text: &str, replacements: &Option<Vec<(String, String)>>) -> String {
    match replacements {
        Some(pairs) => crate::storage::apply_replacements(text, pairs),
        None => text.to_string(),
    }
}

fn raw_segment_with_replacements(
    seg: TranscriptSegment,
    replacements: &Option<Vec<(String, String)>>,
) -> TranscriptSegment {
    TranscriptSegment {
        start_ms: seg.start_ms,
        end_ms: seg.end_ms,
        text: apply_optional_replacements(&seg.text, replacements),
        raw_text: None,
        speaker: seg.speaker,
    }
}

fn join_segment_texts(segments: &[TranscriptSegment]) -> String {
    segments
        .iter()
        .map(|s| s.text.as_str())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn error_reason(e: &AppError) -> String {
    if e.code == ErrorCode::Cancelled {
        STOPPED_BY_USER.to_string()
    } else {
        e.message.clone()
    }
}

/// Apply the selected post-processing. Never fails: LLM problems degrade to
/// raw text for the affected segments and are reported in `llm_issue`.
pub async fn post_process(
    raw: &RawTranscript,
    options: &PostOptions,
    cancel: &AtomicBool,
    on_progress: impl Fn(Progress),
) -> Processed {
    if !raw.segments.is_empty() {
        return post_process_timed(raw, options, cancel, on_progress).await;
    }
    let (formatted, llm_issue) = match &options.formatter {
        Some(formatter) => {
            format_segments(raw, formatter.as_ref(), &options.mode, cancel, on_progress).await
        }
        None => (raw.text.clone(), None),
    };
    Processed {
        text: apply_optional_replacements(&formatted, &options.replacements),
        segments: Vec::new(),
        llm_issue,
    }
}

async fn post_process_timed(
    raw: &RawTranscript,
    options: &PostOptions,
    cancel: &AtomicBool,
    on_progress: impl Fn(Progress),
) -> Processed {
    let (segments, llm_issue) = match &options.formatter {
        None => (
            raw.segments
                .iter()
                .cloned()
                .map(|seg| raw_segment_with_replacements(seg, &options.replacements))
                .collect(),
            None,
        ),
        Some(formatter) if formatter.name() == RULE_BASED_FORMATTER_NAME => {
            format_timed_rule_based(raw, formatter.as_ref(), options, cancel, on_progress).await
        }
        Some(formatter) => {
            format_timed_batched(raw, formatter.as_ref(), options, cancel, on_progress).await
        }
    };
    Processed {
        text: join_segment_texts(&segments),
        segments,
        llm_issue,
    }
}

struct TimedFormatState {
    out: Vec<TranscriptSegment>,
    skipped: u32,
    total: u32,
    last_reason: Option<String>,
    stopped: bool,
}

impl TimedFormatState {
    fn new(total: usize) -> Self {
        Self {
            out: Vec::with_capacity(total),
            skipped: 0,
            total: total as u32,
            last_reason: None,
            stopped: false,
        }
    }

    fn check_cancel(&mut self, cancel: &AtomicBool) {
        if !self.stopped && cancel.load(Ordering::Relaxed) {
            self.stopped = true;
            self.last_reason = Some(STOPPED_BY_USER.to_string());
        }
    }

    fn push_raw(
        &mut self,
        segments: Vec<TranscriptSegment>,
        replacements: &Option<Vec<(String, String)>>,
    ) {
        self.skipped += segments.len() as u32;
        for seg in segments {
            self.out
                .push(raw_segment_with_replacements(seg, replacements));
        }
    }

    fn report(&self, on_progress: &impl Fn(Progress)) {
        on_progress(Progress::Formatting {
            done: self.out.len() as u32,
            total: self.total,
        });
    }

    fn finish(self) -> (Vec<TranscriptSegment>, Option<StageIssue>) {
        let issue = self.last_reason.map(|reason| StageIssue {
            count: self.skipped,
            total: self.total,
            reason,
        });
        (self.out, issue)
    }
}

async fn format_timed_rule_based(
    raw: &RawTranscript,
    formatter: &dyn LlmFormatter,
    options: &PostOptions,
    cancel: &AtomicBool,
    on_progress: impl Fn(Progress),
) -> (Vec<TranscriptSegment>, Option<StageIssue>) {
    let mut state = TimedFormatState::new(raw.segments.len());
    on_progress(Progress::Formatting {
        done: 0,
        total: state.total,
    });
    for (i, seg) in raw.segments.iter().cloned().enumerate() {
        state.check_cancel(cancel);
        if state.stopped {
            state.push_raw(vec![seg], &options.replacements);
            state.report(&on_progress);
            continue;
        }
        match formatter
            .format(&seg.text, &options.mode, &raw.language)
            .await
        {
            Ok(formatted) => state.out.push(TranscriptSegment {
                start_ms: seg.start_ms,
                end_ms: seg.end_ms,
                text: apply_optional_replacements(&formatted, &options.replacements),
                raw_text: Some(seg.text),
                speaker: seg.speaker,
            }),
            Err(e) => {
                tracing::warn!("File transcription: segment {i} kept raw: {e}");
                state.stopped = stops_remaining_segments(&e);
                state.last_reason = Some(error_reason(&e));
                state.push_raw(vec![seg], &options.replacements);
            }
        }
        state.report(&on_progress);
    }
    state.finish()
}

fn batch_timed_segments(
    segments: &[TranscriptSegment],
    max_words: usize,
) -> Vec<Vec<TranscriptSegment>> {
    let mut batches = Vec::new();
    let mut current = Vec::new();
    let mut current_words = 0usize;
    for seg in segments {
        let seg_words = seg.text.split_whitespace().count();
        if !current.is_empty() && current_words + seg_words > max_words {
            batches.push(std::mem::take(&mut current));
            current_words = 0;
        }
        current_words += seg_words;
        current.push(seg.clone());
    }
    if !current.is_empty() {
        batches.push(current);
    }
    batches
}

fn format_numbered_input(batch: &[TranscriptSegment]) -> String {
    batch
        .iter()
        .enumerate()
        .map(|(i, seg)| format!("[{i}] {}", seg.text))
        .collect::<Vec<_>>()
        .join("\n")
}

async fn format_timed_batched(
    raw: &RawTranscript,
    formatter: &dyn LlmFormatter,
    options: &PostOptions,
    cancel: &AtomicBool,
    on_progress: impl Fn(Progress),
) -> (Vec<TranscriptSegment>, Option<StageIssue>) {
    let batches = batch_timed_segments(&raw.segments, LLM_SEGMENT_MAX_WORDS);
    let numbered_mode = numbered_segments_mode(&options.mode);
    let mut state = TimedFormatState::new(raw.segments.len());
    on_progress(Progress::Formatting {
        done: 0,
        total: state.total,
    });
    for (i, batch) in batches.into_iter().enumerate() {
        state.check_cancel(cancel);
        if state.stopped {
            state.push_raw(batch, &options.replacements);
            state.report(&on_progress);
            continue;
        }
        let payload = format_numbered_input(&batch);
        let reply = format_with_rate_limit_retry(
            formatter,
            &payload,
            &numbered_mode,
            &raw.language,
            cancel,
        )
        .await;
        apply_batch_reply(i, batch, reply, &options.replacements, &mut state);
        state.report(&on_progress);
    }
    state.finish()
}

fn apply_batch_reply(
    batch_idx: usize,
    batch: Vec<TranscriptSegment>,
    reply: Result<String>,
    replacements: &Option<Vec<(String, String)>>,
    state: &mut TimedFormatState,
) {
    match reply {
        Ok(text) => match parse_numbered_segments(&text, batch.len()) {
            Some(lines) => {
                for (seg, formatted) in batch.into_iter().zip(lines) {
                    state.out.push(TranscriptSegment {
                        start_ms: seg.start_ms,
                        end_ms: seg.end_ms,
                        text: apply_optional_replacements(&formatted, replacements),
                        raw_text: Some(seg.text),
                        speaker: seg.speaker,
                    });
                }
            }
            None => {
                tracing::warn!(
                    "File transcription: batch {batch_idx} kept raw: alignment mismatch"
                );
                state.last_reason = Some(ALIGNMENT_MISMATCH_REASON.to_string());
                state.push_raw(batch, replacements);
            }
        },
        Err(e) => {
            tracing::warn!("File transcription: batch {batch_idx} kept raw: {e}");
            state.stopped = stops_remaining_segments(&e);
            state.last_reason = Some(error_reason(&e));
            state.push_raw(batch, replacements);
        }
    }
}

/// Errors that will repeat for every remaining segment, so further calls
/// would only waste time. A per-request timeout (e.g. 120 s on Ollama) is
/// included: it repeats for every segment and would multiply the wait.
fn stops_remaining_segments(e: &AppError) -> bool {
    matches!(
        e.code,
        ErrorCode::LlmConnectionRefused
            | ErrorCode::LlmApiKeyInvalid
            | ErrorCode::Cancelled
            | ErrorCode::Timeout
    )
}

async fn format_segments(
    raw: &RawTranscript,
    formatter: &dyn LlmFormatter,
    mode: &LlmMode,
    cancel: &AtomicBool,
    on_progress: impl Fn(Progress),
) -> (String, Option<StageIssue>) {
    let segments = split_into_segments(&raw.text, LLM_SEGMENT_MAX_WORDS);
    let total = segments.len() as u32;
    let mut out = Vec::with_capacity(segments.len());
    let mut skipped = 0;
    let mut last_reason = None;
    let mut stopped = false;
    on_progress(Progress::Formatting { done: 0, total });
    for (i, segment) in segments.into_iter().enumerate() {
        if !stopped && cancel.load(Ordering::Relaxed) {
            stopped = true;
            last_reason = Some(STOPPED_BY_USER.to_string());
        }
        if stopped {
            out.push(segment);
            skipped += 1;
            // Advance progress for the segment we just kept raw, otherwise the
            // UI bar freezes at the segment that stopped the run.
            on_progress(Progress::Formatting {
                done: i as u32 + 1,
                total,
            });
            continue;
        }
        match format_with_rate_limit_retry(formatter, &segment, mode, &raw.language, cancel).await {
            Ok(text) => out.push(text),
            Err(e) => {
                tracing::warn!("File transcription: segment {i} kept raw: {e}");
                stopped = stops_remaining_segments(&e);
                last_reason = Some(error_reason(&e));
                out.push(segment);
                skipped += 1;
            }
        }
        on_progress(Progress::Formatting {
            done: i as u32 + 1,
            total,
        });
    }
    let issue = last_reason.map(|reason| StageIssue {
        count: skipped,
        total,
        reason,
    });
    (out.join("\n\n"), issue)
}

async fn format_with_rate_limit_retry(
    formatter: &dyn LlmFormatter,
    segment: &str,
    mode: &LlmMode,
    language: &str,
    cancel: &AtomicBool,
) -> Result<String> {
    let mut attempt = 0;
    loop {
        match formatter.format(segment, mode, language).await {
            Err(e)
                if e.http_status == Some(HTTP_TOO_MANY_REQUESTS)
                    && attempt < RATE_LIMIT_RETRIES =>
            {
                attempt += 1;
                tracing::info!("LLM rate limited; waiting {RATE_LIMIT_WAIT:?} (attempt {attempt})");
                tokio::select! {
                    _ = tokio::time::sleep(RATE_LIMIT_WAIT) => {}
                    _ = until_cancelled(cancel) => return Err(cancelled()),
                }
            }
            other => return other,
        }
    }
}

/// Split text into segments of at most `max_words`, preferring to end each
/// at a sentence boundary once it reaches [`LLM_SEGMENT_MIN_WORDS`].
pub fn split_into_segments(text: &str, max_words: usize) -> Vec<String> {
    let min_words = LLM_SEGMENT_MIN_WORDS.min(max_words);
    let mut segments = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    for word in text.split_whitespace() {
        current.push(word);
        let at_sentence_end = word.ends_with(SENTENCE_TERMINATORS);
        if current.len() >= max_words || (at_sentence_end && current.len() >= min_words) {
            segments.push(current.join(" "));
            current.clear();
        }
    }
    if !current.is_empty() {
        segments.push(current.join(" "));
    }
    segments
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stt::TranscriptionResult;
    use async_trait::async_trait;
    use std::sync::atomic::AtomicU32;
    use std::sync::Mutex;

    /// Returns "chunk<len>"; fails on chunks whose length equals `fail_len`.
    struct EchoLenStt {
        fail_len: Option<usize>,
    }
    #[async_trait]
    impl SttEngine for EchoLenStt {
        async fn transcribe(&self, audio: &[f32], _c: &SttConfig) -> Result<TranscriptionResult> {
            if Some(audio.len()) == self.fail_len {
                return Err(AppError::stt_api("Groq STT error 503"));
            }
            let mut r = TranscriptionResult::text_only(format!("chunk{}", audio.len()), "id");
            r.duration_ms = audio.len() as u64;
            Ok(r)
        }
        fn name(&self) -> &'static str {
            "echo"
        }
    }

    struct HangingStt;
    #[async_trait]
    impl SttEngine for HangingStt {
        async fn transcribe(&self, _a: &[f32], _c: &SttConfig) -> Result<TranscriptionResult> {
            std::future::pending().await
        }
        fn name(&self) -> &'static str {
            "hang"
        }
    }

    /// Upper-cases text; fails on segments containing "boom".
    struct UpperFormatter;
    #[async_trait]
    impl LlmFormatter for UpperFormatter {
        async fn format(&self, text: &str, _m: &LlmMode, _l: &str) -> Result<String> {
            if text.contains("boom") {
                return Err(AppError::llm("boom"));
            }
            Ok(text.to_uppercase())
        }
        async fn translate(&self, text: &str, _s: &str, _t: &str) -> Result<String> {
            Ok(text.to_string())
        }
        fn name(&self) -> &'static str {
            "upper"
        }
    }

    /// Always refuses the connection and counts calls.
    struct DownFormatter(AtomicU32);
    #[async_trait]
    impl LlmFormatter for DownFormatter {
        async fn format(&self, _t: &str, _m: &LlmMode, _l: &str) -> Result<String> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Err(AppError::llm_connection_refused(
                "Ollama connection refused",
            ))
        }
        async fn translate(&self, text: &str, _s: &str, _t: &str) -> Result<String> {
            Ok(text.to_string())
        }
        fn name(&self) -> &'static str {
            "down"
        }
    }

    /// Always times out per request and counts calls; like a slow Ollama run
    /// that would repeat the full wait for every remaining segment.
    struct TimeoutFormatter(AtomicU32);
    #[async_trait]
    impl LlmFormatter for TimeoutFormatter {
        async fn format(&self, _t: &str, _m: &LlmMode, _l: &str) -> Result<String> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Err(AppError::timeout("request timed out"))
        }
        async fn translate(&self, text: &str, _s: &str, _t: &str) -> Result<String> {
            Ok(text.to_string())
        }
        fn name(&self) -> &'static str {
            "timeout"
        }
    }

    fn channel_with(chunks: Vec<Vec<f32>>) -> mpsc::Receiver<Vec<f32>> {
        let (tx, rx) = mpsc::channel(chunks.len().max(1));
        for c in chunks {
            tx.try_send(c).unwrap();
        }
        rx
    }

    fn raw(text: &str) -> RawTranscript {
        RawTranscript {
            text: text.to_string(),
            language: "en".to_string(),
            duration_ms: 0,
            chunks_done: 0,
            stt_issue: None,
            segments: Vec::new(),
        }
    }

    fn options(formatter: Option<Arc<dyn LlmFormatter>>) -> PostOptions {
        PostOptions {
            formatter,
            replacements: None,
            mode: LlmMode::Dictation,
        }
    }

    /// Three segments: two plain, one containing "boom" in the middle.
    fn three_segments() -> String {
        let plain = "word ".repeat(LLM_SEGMENT_MAX_WORDS);
        format!("{plain}{} {plain}", "boom ".repeat(LLM_SEGMENT_MAX_WORDS))
    }

    #[tokio::test]
    async fn transcribes_chunks_in_order_and_reports_progress() {
        let progress = Mutex::new(Vec::new());
        let cancel = Arc::new(AtomicBool::new(false));
        let out = transcribe_chunks(
            channel_with(vec![vec![0.0; 3], vec![0.0; 5]]),
            Arc::new(EchoLenStt { fail_len: None }),
            &SttConfig::default(),
            &cancel,
            2,
            |p| progress.lock().unwrap().push(p),
        )
        .await
        .unwrap();
        assert_eq!(out.text, "chunk3 chunk5");
        assert_eq!(out.language, "id");
        assert_eq!(out.duration_ms, 8);
        assert_eq!(out.chunks_done, 2);
        assert!(out.stt_issue.is_none());
        assert_eq!(
            progress.lock().unwrap().last(),
            Some(&Progress::Transcribing { done: 2, total: 2 })
        );
    }

    #[tokio::test]
    async fn stt_failure_after_first_chunk_keeps_partial_transcript() {
        let cancel = Arc::new(AtomicBool::new(false));
        let out = transcribe_chunks(
            channel_with(vec![vec![0.0; 3], vec![0.0; 5], vec![0.0; 7]]),
            Arc::new(EchoLenStt { fail_len: Some(5) }),
            &SttConfig::default(),
            &cancel,
            3,
            |_| {},
        )
        .await
        .unwrap();
        assert_eq!(out.text, "chunk3");
        let issue = out.stt_issue.unwrap();
        assert_eq!((issue.count, issue.total), (1, 3));
    }

    #[tokio::test]
    async fn stt_failure_on_first_chunk_is_an_error() {
        let cancel = Arc::new(AtomicBool::new(false));
        let result = transcribe_chunks(
            channel_with(vec![vec![0.0; 5]]),
            Arc::new(EchoLenStt { fail_len: Some(5) }),
            &SttConfig::default(),
            &cancel,
            1,
            |_| {},
        )
        .await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn cancel_aborts_in_flight_chunk() {
        let cancel = Arc::new(AtomicBool::new(true));
        let err = transcribe_chunks(
            channel_with(vec![vec![0.0; 3]]),
            Arc::new(HangingStt),
            &SttConfig::default(),
            &cancel,
            1,
            |_| {},
        )
        .await
        .err()
        .unwrap();
        assert_eq!(err.code, ErrorCode::Cancelled);
    }

    #[tokio::test]
    async fn failed_segment_keeps_raw_text_and_replacements_apply() {
        let options = PostOptions {
            formatter: Some(Arc::new(UpperFormatter)),
            replacements: Some(vec![("WORLD".to_string(), "Earth".to_string())]),
            mode: LlmMode::Dictation,
        };
        let text = format!(
            "{}hello world. boom.",
            "word ".repeat(LLM_SEGMENT_MAX_WORDS)
        );
        let out = post_process(&raw(&text), &options, &AtomicBool::new(false), |_| {}).await;
        let parts: Vec<&str> = out.text.split("\n\n").collect();
        assert_eq!(parts.len(), 2);
        assert!(parts[0].starts_with("WORD WORD"));
        assert_eq!(parts[1], "hello Earth. boom.");
        let issue = out.llm_issue.unwrap();
        assert_eq!((issue.count, issue.total), (1, 2));
    }

    #[tokio::test]
    async fn unreachable_llm_stops_after_first_segment() {
        let down = Arc::new(DownFormatter(AtomicU32::new(0)));
        let out = post_process(
            &raw(&three_segments()),
            &options(Some(down.clone())),
            &AtomicBool::new(false),
            |_| {},
        )
        .await;
        assert_eq!(down.0.load(Ordering::SeqCst), 1);
        assert_eq!(out.text.split("\n\n").count(), 3);
        assert_eq!(out.llm_issue.unwrap().count, 3);
    }

    #[tokio::test]
    async fn timeout_stops_after_first_segment_and_keeps_raw_text() {
        let timeout = Arc::new(TimeoutFormatter(AtomicU32::new(0)));
        let out = post_process(
            &raw(&three_segments()),
            &options(Some(timeout.clone())),
            &AtomicBool::new(false),
            |_| {},
        )
        .await;
        // A per-request timeout would repeat for every segment, so it stops the
        // run after the first failure instead of waiting once per segment.
        assert_eq!(timeout.0.load(Ordering::SeqCst), 1);
        assert_eq!(out.text.split("\n\n").count(), 3);
        let issue = out.llm_issue.unwrap();
        assert_eq!(issue.count, 3);
        assert_eq!(issue.reason, "request timed out");
    }

    #[tokio::test]
    async fn stopped_segments_still_advance_progress() {
        // A stopping error on segment 1 leaves the rest raw, but the progress
        // bar must still reach `done == total` instead of freezing.
        let timeout = Arc::new(TimeoutFormatter(AtomicU32::new(0)));
        let progress = Mutex::new(Vec::new());
        let out = post_process(
            &raw(&three_segments()),
            &options(Some(timeout)),
            &AtomicBool::new(false),
            |p| progress.lock().unwrap().push(p),
        )
        .await;
        let total = out.text.split("\n\n").count() as u32;
        assert_eq!(
            progress.lock().unwrap().last(),
            Some(&Progress::Formatting { done: total, total })
        );
    }

    #[tokio::test]
    async fn stop_during_cleanup_keeps_full_raw_text() {
        let text = three_segments();
        let out = post_process(
            &raw(&text),
            &options(Some(Arc::new(UpperFormatter))),
            &AtomicBool::new(true),
            |_| {},
        )
        .await;
        assert_eq!(
            out.text.split_whitespace().count(),
            text.split_whitespace().count()
        );
        let issue = out.llm_issue.unwrap();
        assert_eq!(issue.count, 3);
        assert_eq!(issue.reason, STOPPED_BY_USER);
    }

    #[tokio::test]
    async fn no_options_returns_raw_text() {
        let out = post_process(
            &raw("um hi"),
            &options(None),
            &AtomicBool::new(false),
            |_| {},
        )
        .await;
        assert_eq!(out.text, "um hi");
        assert!(out.llm_issue.is_none());
    }

    #[test]
    fn segments_prefer_sentence_boundaries_and_respect_max() {
        let sentence = format!("{}end.", "w ".repeat(LLM_SEGMENT_MIN_WORDS));
        let text = format!("{sentence} {}", "x ".repeat(LLM_SEGMENT_MAX_WORDS + 10));
        let segments = split_into_segments(&text, LLM_SEGMENT_MAX_WORDS);
        assert!(segments[0].ends_with("end."));
        assert!(segments
            .iter()
            .all(|s| s.split_whitespace().count() <= LLM_SEGMENT_MAX_WORDS));
        let words: usize = segments.iter().map(|s| s.split_whitespace().count()).sum();
        assert_eq!(words, text.split_whitespace().count());
    }
}
