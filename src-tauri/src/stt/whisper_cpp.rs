//! Local whisper.cpp CLI STT engine.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use serde::Deserialize;
use uuid::Uuid;

use super::groq_stt::encode_wav_16k_mono;
use super::types::{TranscriptSegment, WhisperCppConfig};
use super::{SttConfig, SttEngine, TranscriptionResult};
use crate::error::{AppError, Result};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

const SAMPLE_RATE: u64 = 16_000;
const MIN_PROCESS_TIMEOUT_SECS: u64 = 300;
/// Large models on weak CPUs can run slower than real time; allow twice the
/// audio length so long file-transcription chunks are not killed mid-run.
const PROCESS_TIMEOUT_PER_AUDIO_SEC: u64 = 2;
const POLL_INTERVAL: Duration = Duration::from_millis(50);
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

pub struct WhisperCppEngine {
    config: WhisperCppConfig,
}

impl WhisperCppEngine {
    pub fn new(config: WhisperCppConfig) -> Self {
        Self { config }
    }

    fn build_run(&self, audio: &[f32], config: &SttConfig) -> WhisperRun {
        WhisperRun {
            binary_path: self.config.binary_path.clone(),
            model_path: self.config.model_path.clone(),
            threads: self.config.threads.max(1),
            language: config.language.clone(),
            prompt: config.initial_prompt.clone(),
            temperature: config.temperature,
            include_timestamps: config.include_timestamps,
            audio: audio.to_vec(),
        }
    }

    async fn transcribe_inner(
        &self,
        audio: &[f32],
        config: &SttConfig,
        cancel: Option<Arc<AtomicBool>>,
    ) -> Result<TranscriptionResult> {
        if is_cancelled(cancel.as_deref()) {
            return Err(whisper_cancelled());
        }
        validate_config(&self.config)?;

        let run = self.build_run(audio, config);
        let duration_ms = audio.len() as u64 * 1000 / SAMPLE_RATE;
        let output = tokio::task::spawn_blocking(move || run_whisper(run, cancel.as_deref()))
            .await
            .map_err(|e| AppError::stt(format!("whisper.cpp task failed: {e}")))??;

        Ok(TranscriptionResult {
            text: output.text,
            // whisper.cpp CLI does not expose a confidence signal.
            confidence: None,
            language: normalize_language(&config.language),
            duration_ms,
            segments: output.segments,
        })
    }
}

#[async_trait]
impl SttEngine for WhisperCppEngine {
    async fn transcribe(&self, audio: &[f32], config: &SttConfig) -> Result<TranscriptionResult> {
        self.transcribe_inner(audio, config, None).await
    }

    async fn transcribe_cancellable(
        &self,
        audio: &[f32],
        config: &SttConfig,
        cancel: &Arc<AtomicBool>,
    ) -> Result<TranscriptionResult> {
        self.transcribe_inner(audio, config, Some(Arc::clone(cancel)))
            .await
    }

    fn name(&self) -> &'static str {
        "whisper_cpp"
    }
}

fn whisper_cancelled() -> AppError {
    AppError::cancelled("whisper.cpp transcription cancelled")
}

fn is_cancelled(cancel: Option<&AtomicBool>) -> bool {
    cancel.is_some_and(|flag| flag.load(Ordering::Relaxed))
}

struct WhisperRun {
    binary_path: String,
    model_path: String,
    threads: u32,
    language: String,
    prompt: Option<String>,
    temperature: f32,
    include_timestamps: bool,
    audio: Vec<f32>,
}

struct WhisperOutput {
    text: String,
    segments: Vec<TranscriptSegment>,
}

#[derive(Debug, Deserialize)]
struct WhisperJsonOutput {
    #[serde(default)]
    transcription: Vec<WhisperJsonSegment>,
}

#[derive(Debug, Deserialize)]
struct WhisperJsonSegment {
    #[serde(default)]
    offsets: Option<WhisperOffsets>,
    #[serde(default)]
    timestamps: Option<WhisperTimestamps>,
    #[serde(default)]
    text: String,
}

#[derive(Debug, Deserialize)]
struct WhisperOffsets {
    from: u64,
    to: u64,
}

#[derive(Debug, Deserialize)]
struct WhisperTimestamps {
    from: String,
    to: String,
}

struct TempRunDir {
    path: PathBuf,
}

impl TempRunDir {
    fn new() -> Result<Self> {
        let path = std::env::temp_dir().join(format!("voxitype-whisper-{}", Uuid::new_v4()));
        fs::create_dir_all(&path)?;
        Ok(Self { path })
    }
}

impl Drop for TempRunDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

pub(crate) fn validate_config(config: &WhisperCppConfig) -> Result<()> {
    if config.binary_path.trim().is_empty() {
        return Err(AppError::stt("Set the whisper.cpp binary path"));
    }
    if config.model_path.trim().is_empty() {
        return Err(AppError::model_not_found("Set the whisper.cpp model path"));
    }
    let model_path = Path::new(&config.model_path);
    if !model_path.is_file() {
        return Err(AppError::model_not_found(format!(
            "whisper.cpp model not found: {}",
            config.model_path
        )));
    }
    let binary_path = Path::new(&config.binary_path);
    if is_path_like(&config.binary_path) && !binary_path.is_file() {
        return Err(AppError::stt(format!(
            "whisper.cpp binary not found: {}",
            config.binary_path
        )));
    }
    Ok(())
}

fn is_path_like(value: &str) -> bool {
    value.contains('/') || value.contains('\\') || Path::new(value).is_absolute()
}

fn process_timeout(sample_count: usize) -> Duration {
    let audio_secs = sample_count as u64 / SAMPLE_RATE;
    Duration::from_secs((audio_secs * PROCESS_TIMEOUT_PER_AUDIO_SEC).max(MIN_PROCESS_TIMEOUT_SECS))
}

fn run_whisper(run: WhisperRun, cancel: Option<&AtomicBool>) -> Result<WhisperOutput> {
    let dir = TempRunDir::new()?;
    let wav_path = dir.path.join("audio.wav");
    let output_prefix = dir.path.join("transcript");
    fs::write(&wav_path, encode_wav_16k_mono(&run.audio))?;

    if is_cancelled(cancel) {
        return Err(whisper_cancelled());
    }

    let stdout_path = dir.path.join("stdout.log");
    let stderr_path = dir.path.join("stderr.log");
    let child = spawn_whisper_child(&run, &wav_path, &output_prefix, &stdout_path, &stderr_path)?;

    let status = wait_child_bounded(child, process_timeout(run.audio.len()), cancel)?;
    if !status.success() {
        let err_msg =
            crate::util::sanitize_error_body(&read_command_error(&stderr_path, &stdout_path));
        return Err(AppError::stt(format!("whisper.cpp failed: {err_msg}")));
    }

    let segments = if run.include_timestamps {
        read_json_segments(&output_prefix)
    } else {
        Vec::new()
    };
    let text = read_transcription_output(&output_prefix, &stdout_path, &segments)?;
    Ok(WhisperOutput { text, segments })
}

fn spawn_whisper_child(
    run: &WhisperRun,
    wav_path: &Path,
    output_prefix: &Path,
    stdout_path: &Path,
    stderr_path: &Path,
) -> Result<std::process::Child> {
    let stdout_file = fs::File::create(stdout_path)?;
    let stderr_file = fs::File::create(stderr_path)?;

    let binary = if is_path_like(&run.binary_path) {
        let canonical = Path::new(&run.binary_path)
            .canonicalize()
            .map_err(|e| AppError::stt(format!("Failed to resolve whisper binary path: {e}")))?;
        if !canonical.is_file() {
            return Err(AppError::stt(format!(
                "whisper.cpp binary is not a file: {}",
                canonical.display()
            )));
        }
        canonical_to_exec_path(&canonical)
    } else {
        PathBuf::from(&run.binary_path)
    };

    let mut command = Command::new(&binary);
    command.args(build_args(run, wav_path, output_prefix));
    command.stdout(stdout_file);
    command.stderr(stderr_file);
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);

    command
        .spawn()
        .map_err(|e| AppError::stt(format!("Failed to run whisper.cpp: {e}")))
}

#[cfg(windows)]
fn canonical_to_exec_path(path: &Path) -> PathBuf {
    let s = path.to_string_lossy();
    if let Some(stripped) = s.strip_prefix(r"\\?\") {
        PathBuf::from(stripped)
    } else {
        path.to_path_buf()
    }
}

#[cfg(not(windows))]
fn canonical_to_exec_path(path: &Path) -> PathBuf {
    path.to_path_buf()
}

fn kill_and_reap(child: &mut std::process::Child) {
    let _ = child.kill();
    let _ = child.wait();
}

fn wait_child_bounded(
    mut child: std::process::Child,
    timeout: Duration,
    cancel: Option<&AtomicBool>,
) -> Result<std::process::ExitStatus> {
    let start = std::time::Instant::now();
    loop {
        if is_cancelled(cancel) {
            kill_and_reap(&mut child);
            return Err(whisper_cancelled());
        }
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) if start.elapsed() >= timeout => {
                kill_and_reap(&mut child);
                return Err(AppError::timeout(format!(
                    "whisper.cpp process timed out after {}s",
                    timeout.as_secs()
                )));
            }
            Ok(None) => std::thread::sleep(POLL_INTERVAL),
            Err(e) => {
                kill_and_reap(&mut child);
                return Err(AppError::stt(format!(
                    "Failed to check whisper.cpp process: {e}"
                )));
            }
        }
    }
}

fn build_args(run: &WhisperRun, wav_path: &Path, output_prefix: &Path) -> Vec<String> {
    let mut args = vec![
        "-m".to_string(),
        run.model_path.clone(),
        "-f".to_string(),
        wav_path.to_string_lossy().into_owned(),
        "-l".to_string(),
        normalize_language_arg(&run.language),
        "-t".to_string(),
        run.threads.to_string(),
        "-tp".to_string(),
        run.temperature.to_string(),
        "-otxt".to_string(),
        "-of".to_string(),
        output_prefix.to_string_lossy().into_owned(),
        "-nt".to_string(),
        "-np".to_string(),
    ];

    if run.include_timestamps {
        args.push("-oj".to_string());
    }

    if let Some(prompt) = run
        .prompt
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty())
    {
        args.push("--prompt".to_string());
        args.push(prompt.to_string());
    }

    args
}

fn read_command_error(stderr_path: &Path, stdout_path: &Path) -> String {
    let stderr_bytes = fs::read(stderr_path).unwrap_or_default();
    let stderr = String::from_utf8_lossy(&stderr_bytes).trim().to_string();
    if !stderr.is_empty() {
        return stderr;
    }
    let stdout_bytes = fs::read(stdout_path).unwrap_or_default();
    String::from_utf8_lossy(&stdout_bytes).trim().to_string()
}

fn read_transcription_output(
    output_prefix: &Path,
    stdout_path: &Path,
    segments: &[TranscriptSegment],
) -> Result<String> {
    let txt_path = output_prefix.with_extension("txt");
    let txt = fs::read_to_string(&txt_path)
        .map(|text| clean_text(&text))
        .unwrap_or_default();
    let text = if !txt.is_empty() {
        txt
    } else if !segments.is_empty() {
        segments
            .iter()
            .map(|s| s.text.as_str())
            .collect::<Vec<_>>()
            .join(" ")
    } else {
        clean_text(&String::from_utf8_lossy(&read_stdout(stdout_path)))
    };
    if text.is_empty() {
        return Err(AppError::stt(
            "whisper.cpp produced no transcription output",
        ));
    }
    Ok(text)
}

fn read_json_segments(output_prefix: &Path) -> Vec<TranscriptSegment> {
    let json_path = output_prefix.with_extension("json");
    let Ok(raw) = fs::read_to_string(&json_path) else {
        return Vec::new();
    };
    let Ok(parsed) = serde_json::from_str::<WhisperJsonOutput>(&raw) else {
        tracing::warn!("Failed to parse whisper.cpp JSON segment output");
        return Vec::new();
    };
    parsed
        .transcription
        .into_iter()
        .filter_map(convert_json_segment)
        .collect()
}

fn convert_json_segment(seg: WhisperJsonSegment) -> Option<TranscriptSegment> {
    let text = seg.text.trim();
    if text.is_empty() {
        return None;
    }
    let (start_ms, end_ms) = if let Some(offsets) = seg.offsets {
        (offsets.from, offsets.to)
    } else {
        let ts = seg.timestamps?;
        (
            parse_whisper_timestamp(&ts.from)?,
            parse_whisper_timestamp(&ts.to)?,
        )
    };
    Some(TranscriptSegment {
        start_ms,
        end_ms: end_ms.max(start_ms),
        text: text.to_string(),
        raw_text: None,
        speaker: None,
    })
}

fn parse_whisper_timestamp(raw: &str) -> Option<u64> {
    let (hms, ms_str) = raw.trim().split_once([',', '.'])?;
    if ms_str.len() != 3 {
        return None;
    }
    let mut parts = hms.split(':');
    let hours: u64 = parts.next()?.parse().ok()?;
    let mins: u64 = parts.next()?.parse().ok()?;
    let secs: u64 = parts.next()?.parse().ok()?;
    let ms: u64 = ms_str.parse().ok()?;
    if parts.next().is_some() || mins >= 60 || secs >= 60 || ms >= 1000 {
        return None;
    }
    Some(
        hours
            .saturating_mul(3_600_000)
            .saturating_add(mins.saturating_mul(60_000))
            .saturating_add(secs.saturating_mul(1_000))
            .saturating_add(ms),
    )
}

fn read_stdout(stdout_path: &Path) -> Vec<u8> {
    fs::read(stdout_path).unwrap_or_default()
}

fn clean_text(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn normalize_language(language: &str) -> String {
    if language == "auto" {
        "unknown".to_string()
    } else {
        normalize_language_arg(language)
    }
}

fn normalize_language_arg(language: &str) -> String {
    match language.trim() {
        "" => "auto".to_string(),
        lang => lang.to_lowercase(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_run() -> WhisperRun {
        WhisperRun {
            binary_path: "whisper-cli".to_string(),
            model_path: "model.bin".to_string(),
            threads: 2,
            language: "id".to_string(),
            prompt: Some("VoxiType".to_string()),
            temperature: 0.0,
            include_timestamps: false,
            audio: vec![0.0; 16],
        }
    }

    #[test]
    fn builds_cli_args_for_output_file() {
        let run = sample_run();
        let args = build_args(
            &run,
            Path::new("audio.wav"),
            Path::new("voxitype-transcript"),
        );
        assert!(args.windows(2).any(|w| w == ["-m", "model.bin"]));
        assert!(args.windows(2).any(|w| w == ["-l", "id"]));
        assert!(args.contains(&"-otxt".to_string()));
        assert!(args.contains(&"-np".to_string()));
        assert!(args.windows(2).any(|w| w == ["--prompt", "VoxiType"]));
    }

    #[test]
    fn cleans_multiline_text() {
        assert_eq!(clean_text("\n hello \n\n world \n"), "hello world");
    }

    #[test]
    fn auto_language_is_unknown_in_result() {
        assert_eq!(normalize_language("auto"), "unknown");
        assert_eq!(normalize_language_arg("ID"), "id");
    }

    #[tokio::test]
    async fn transcribe_reads_cli_text_output() {
        let dir = TempRunDir::new().unwrap();
        let binary_path = fake_whisper_cli(&dir.path);
        let model_path = dir.path.join("model.bin");
        fs::write(&model_path, "dummy").unwrap();

        let engine = WhisperCppEngine::new(WhisperCppConfig {
            binary_path: binary_path.to_string_lossy().into_owned(),
            model_path: model_path.to_string_lossy().into_owned(),
            threads: 1,
        });
        let result = engine
            .transcribe(
                &[0.0; 16_000],
                &SttConfig {
                    language: "id".to_string(),
                    initial_prompt: None,
                    hotwords: Vec::new(),
                    temperature: 0.0,
                    include_timestamps: false,
                },
            )
            .await
            .unwrap();

        assert_eq!(result.text, "halo offline");
        assert_eq!(result.language, "id");
        assert_eq!(result.duration_ms, 1000);
    }

    #[cfg(windows)]
    fn fake_whisper_cli(dir: &Path) -> PathBuf {
        let path = dir.join("fake-whisper.cmd");
        fs::write(
            &path,
            r#"@echo off
set out=
:loop
if "%~1"=="" goto done
if "%~1"=="-of" (
  set out=%~2
  shift
)
shift
goto loop
:done
echo halo offline > "%out%.txt"
exit /b 0
"#,
        )
        .unwrap();
        path
    }

    #[cfg(unix)]
    fn fake_whisper_cli(dir: &Path) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;

        let path = dir.join("fake-whisper");
        fs::write(
            &path,
            r#"#!/bin/sh
out=""
while [ "$#" -gt 0 ]; do
  if [ "$1" = "-of" ]; then
    out="$2"
    shift
  fi
  shift
done
printf "halo offline\n" > "$out.txt"
"#,
        )
        .unwrap();
        let mut permissions = fs::metadata(&path).unwrap().permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&path, permissions).unwrap();
        path
    }

    #[cfg(windows)]
    fn fake_hanging_cli(dir: &Path) -> PathBuf {
        let path = dir.join("fake-hanging.cmd");
        fs::write(
            &path,
            r#"@echo off
:loop
goto loop
"#,
        )
        .unwrap();
        path
    }

    #[cfg(unix)]
    fn fake_hanging_cli(dir: &Path) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;

        let path = dir.join("fake-hanging");
        fs::write(&path, "#!/bin/sh\nwhile true; do sleep 1; done\n").unwrap();
        let mut permissions = fs::metadata(&path).unwrap().permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&path, permissions).unwrap();
        path
    }

    /// A CLI that writes a long stderr body (with a control character) and
    /// exits non-zero, so the sanitization path is exercised.
    #[cfg(windows)]
    fn fake_failing_cli(dir: &Path) -> PathBuf {
        let path = dir.join("fake-failing.cmd");
        // 400 chars of body plus a control char (\x01) via a raw byte.
        let body = "E".repeat(400);
        fs::write(
            &path,
            format!("@echo off\r\n>&2 echo \x01{body}\r\nexit /b 1\r\n"),
        )
        .unwrap();
        path
    }

    #[cfg(unix)]
    fn fake_failing_cli(dir: &Path) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;

        let path = dir.join("fake-failing");
        let body = "E".repeat(400);
        // Print a control char (\x01) then the long body to stderr, exit 1.
        fs::write(
            &path,
            format!("#!/bin/sh\nprintf '\\001{body}\\n' >&2\nexit 1\n"),
        )
        .unwrap();
        let mut permissions = fs::metadata(&path).unwrap().permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&path, permissions).unwrap();
        path
    }

    /// A CLI that exits 0 and writes an empty txt output file.
    #[cfg(windows)]
    fn fake_empty_cli(dir: &Path) -> PathBuf {
        let path = dir.join("fake-empty.cmd");
        fs::write(
            &path,
            r#"@echo off
set out=
:loop
if "%~1"=="" goto done
if "%~1"=="-of" (
  set out=%~2
  shift
)
shift
goto loop
:done
type nul > "%out%.txt"
exit /b 0
"#,
        )
        .unwrap();
        path
    }

    #[cfg(unix)]
    fn fake_empty_cli(dir: &Path) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;

        let path = dir.join("fake-empty");
        fs::write(
            &path,
            r#"#!/bin/sh
out=""
while [ "$#" -gt 0 ]; do
  if [ "$1" = "-of" ]; then
    out="$2"
    shift
  fi
  shift
done
: > "$out.txt"
"#,
        )
        .unwrap();
        let mut permissions = fs::metadata(&path).unwrap().permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&path, permissions).unwrap();
        path
    }

    fn engine_with_binary(binary_path: &Path, model_path: &Path) -> WhisperCppEngine {
        WhisperCppEngine::new(WhisperCppConfig {
            binary_path: binary_path.to_string_lossy().into_owned(),
            model_path: model_path.to_string_lossy().into_owned(),
            threads: 1,
        })
    }

    fn silence_config() -> SttConfig {
        SttConfig {
            language: "id".to_string(),
            initial_prompt: None,
            hotwords: Vec::new(),
            temperature: 0.0,
            include_timestamps: false,
        }
    }

    #[tokio::test]
    async fn failing_cli_error_body_is_sanitized_and_capped() {
        let dir = TempRunDir::new().unwrap();
        let model_path = dir.path.join("model.bin");
        fs::write(&model_path, "dummy").unwrap();
        let engine = engine_with_binary(&fake_failing_cli(&dir.path), &model_path);

        let err = engine
            .transcribe(&[0.0; 16_000], &silence_config())
            .await
            .unwrap_err();

        assert!(err.message.contains("whisper.cpp failed"));
        // Body longer than the 300-char cap is truncated and marked.
        assert!(err.message.contains("(truncated)"));
        assert!(!err.message.contains('\u{1}'));
    }

    #[tokio::test]
    async fn empty_output_is_an_error() {
        let dir = TempRunDir::new().unwrap();
        let model_path = dir.path.join("model.bin");
        fs::write(&model_path, "dummy").unwrap();
        let engine = engine_with_binary(&fake_empty_cli(&dir.path), &model_path);

        let result = engine.transcribe(&[0.0; 16_000], &silence_config()).await;
        assert!(result.is_err());
        assert!(result
            .unwrap_err()
            .message
            .contains("no transcription output"));
    }

    #[test]
    fn process_timeout_scales_with_audio_length() {
        assert_eq!(process_timeout(16_000 * 5), Duration::from_secs(300));
        assert_eq!(process_timeout(16_000 * 600), Duration::from_secs(1200));
    }

    #[test]
    fn wait_child_bounded_kills_on_timeout() {
        let dir = TempRunDir::new().unwrap();
        let path = fake_hanging_cli(&dir.path);
        let child = Command::new(&path).spawn().unwrap();
        let res = wait_child_bounded(child, Duration::from_millis(150), None);
        assert!(res.is_err());
        let err = res.unwrap_err();
        assert_eq!(err.code, crate::error::ErrorCode::Timeout);
    }

    #[test]
    fn spawn_whisper_child_rejects_directory_binary() {
        let dir = TempRunDir::new().unwrap();
        let run = WhisperRun {
            binary_path: dir.path.to_string_lossy().into_owned(),
            model_path: "dummy".to_string(),
            threads: 1,
            language: "en".to_string(),
            prompt: None,
            temperature: 0.0,
            include_timestamps: false,
            audio: vec![],
        };
        let wav = dir.path.join("a.wav");
        let out = dir.path.join("out");
        let stdout = dir.path.join("out.log");
        let stderr = dir.path.join("err.log");
        assert!(spawn_whisper_child(&run, &wav, &out, &stdout, &stderr).is_err());
    }
}
