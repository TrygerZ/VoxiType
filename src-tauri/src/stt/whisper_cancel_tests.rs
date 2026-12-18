use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use tokio::sync::mpsc;
use uuid::Uuid;

use super::whisper_cpp::WhisperCppEngine;
use super::{SttConfig, SttEngine, TranscriptionResult, WhisperCppConfig};
use crate::error::{ErrorCode, Result};
use crate::pipeline::file_job;

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let path = std::env::temp_dir().join(format!("{prefix}-{}", Uuid::new_v4()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(windows)]
fn write_cancel_probe_cli(dir: &Path, started_path: &Path, probe_path: &Path) -> PathBuf {
    let script_path = dir.join("fake-cancel-probe.cmd");
    let script = format!(
        "@echo off\r\ncall :hold >> \"{}\"\r\nexit /b 0\r\n:hold\r\necho started > \"{}\"\r\n:loop\r\ngoto loop\r\n",
        probe_path.display(),
        started_path.display(),
    );
    fs::write(&script_path, script).unwrap();
    script_path
}

#[cfg(unix)]
fn write_cancel_probe_cli(dir: &Path, started_path: &Path, probe_path: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;

    let script_path = dir.join("fake-cancel-probe");
    let script = format!(
        "#!/bin/sh\necho $$ > \"{}\"\necho started > \"{}\"\nexec sleep 30\n",
        probe_path.display(),
        started_path.display(),
    );
    fs::write(&script_path, script).unwrap();
    let mut perms = fs::metadata(&script_path).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&script_path, perms).unwrap();
    script_path
}

#[cfg(windows)]
fn assert_probe_process_dead(probe_path: &Path) {
    // Windows holds a non-delete share lock on cmd.exe's redirected output file
    // while the child is alive; removing it succeeds immediately only after the
    // child has been killed and reaped.
    assert!(
        probe_path.exists(),
        "probe file should have been created by the spawned child"
    );
    fs::remove_file(probe_path)
        .expect("child process is still alive (still holding open handle on probe file)");
}

#[cfg(unix)]
fn assert_probe_process_dead(probe_path: &Path) {
    let pid = fs::read_to_string(probe_path)
        .expect("probe pid file should have been written")
        .trim()
        .to_string();
    let alive = std::process::Command::new("kill")
        .args(["-0", &pid])
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    assert!(!alive, "child process {pid} is still alive after cancel");
}

struct PendingAsyncStt;

#[async_trait]
impl SttEngine for PendingAsyncStt {
    async fn transcribe(&self, _audio: &[f32], _config: &SttConfig) -> Result<TranscriptionResult> {
        std::future::pending().await
    }

    fn name(&self) -> &'static str {
        "pending_async"
    }
}

struct CountingCancelStt {
    cancellable_calls: Arc<AtomicUsize>,
    fail_second_with_cancel: bool,
}

#[async_trait]
impl SttEngine for CountingCancelStt {
    async fn transcribe(&self, _audio: &[f32], _config: &SttConfig) -> Result<TranscriptionResult> {
        Ok(TranscriptionResult::text_only("raw-transcribe", "en"))
    }

    async fn transcribe_cancellable(
        &self,
        _audio: &[f32],
        _config: &SttConfig,
        cancel: &Arc<AtomicBool>,
    ) -> Result<TranscriptionResult> {
        let call = self.cancellable_calls.fetch_add(1, Ordering::SeqCst) + 1;
        if self.fail_second_with_cancel && call == 2 {
            cancel.store(true, Ordering::SeqCst);
            return Err(crate::error::AppError::cancelled("chunk 2 cancelled"));
        }
        Ok(TranscriptionResult::text_only(
            format!("chunk-{call}"),
            "en",
        ))
    }

    fn name(&self) -> &'static str {
        "counting_cancel"
    }
}

#[tokio::test]
async fn b14_default_transcribe_cancellable_aborts_pending_engine_promptly() {
    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_trigger = Arc::clone(&cancel);
    let handle = tokio::spawn(async move {
        let engine = PendingAsyncStt;
        engine
            .transcribe_cancellable(&[0.0; 160], &SttConfig::default(), &cancel)
            .await
    });

    tokio::time::sleep(Duration::from_millis(60)).await;
    let started = Instant::now();
    cancel_trigger.store(true, Ordering::SeqCst);

    let result = tokio::time::timeout(Duration::from_secs(2), handle)
        .await
        .expect("transcribe_cancellable timed out")
        .unwrap();
    let elapsed = started.elapsed();
    let err = result.unwrap_err();
    assert_eq!(err.code, ErrorCode::Cancelled);
    assert!(
        elapsed < Duration::from_millis(500),
        "expected cancel in <500ms, took {elapsed:?}"
    );
}

#[tokio::test]
async fn b14_whisper_cpp_transcribe_cancellable_kills_and_reaps_hanging_child() {
    let dir = TempDirGuard::new("voxitype-b14-whisper");
    let started_path = dir.0.join("started.flag");
    let probe_path = dir.0.join("probe.lock");
    let binary_path = write_cancel_probe_cli(&dir.0, &started_path, &probe_path);
    let model_path = dir.0.join("model.bin");
    fs::write(&model_path, b"dummy").unwrap();

    let engine = Arc::new(WhisperCppEngine::new(WhisperCppConfig {
        binary_path: binary_path.to_string_lossy().into_owned(),
        model_path: model_path.to_string_lossy().into_owned(),
        threads: 1,
    }));
    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_for_task = Arc::clone(&cancel);
    let engine_for_task = Arc::clone(&engine);

    let handle = tokio::spawn(async move {
        engine_for_task
            .transcribe_cancellable(&[0.0; 16_000], &SttConfig::default(), &cancel_for_task)
            .await
    });

    let wait_start = Instant::now();
    while !started_path.exists() {
        assert!(
            !handle.is_finished(),
            "whisper task exited before starting child process"
        );
        assert!(
            wait_start.elapsed() < Duration::from_secs(3),
            "probe child did not start within 3s"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    let cancel_at = Instant::now();
    cancel.store(true, Ordering::SeqCst);

    let result = tokio::time::timeout(Duration::from_secs(2), handle)
        .await
        .expect("whisper transcribe_cancellable timed out")
        .unwrap();
    let elapsed = cancel_at.elapsed();
    let err = result.unwrap_err();
    assert_eq!(err.code, ErrorCode::Cancelled);
    assert!(
        elapsed < Duration::from_millis(500),
        "expected whisper cancel in <500ms, took {elapsed:?}"
    );
    assert_probe_process_dead(&probe_path);
}

#[tokio::test]
async fn b14_whisper_cpp_pre_cancelled_does_not_spawn_child() {
    let dir = TempDirGuard::new("voxitype-b14-precancel");
    let started_path = dir.0.join("started.flag");
    let probe_path = dir.0.join("probe.lock");
    let binary_path = write_cancel_probe_cli(&dir.0, &started_path, &probe_path);
    let model_path = dir.0.join("model.bin");
    fs::write(&model_path, b"dummy").unwrap();

    let engine = WhisperCppEngine::new(WhisperCppConfig {
        binary_path: binary_path.to_string_lossy().into_owned(),
        model_path: model_path.to_string_lossy().into_owned(),
        threads: 1,
    });
    let cancel = Arc::new(AtomicBool::new(true));

    let err = engine
        .transcribe_cancellable(&[0.0; 16_000], &SttConfig::default(), &cancel)
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Cancelled);
    assert!(
        !started_path.exists(),
        "pre-cancelled transcription must not spawn child process"
    );
}

#[tokio::test]
async fn b14_file_job_delegates_to_transcribe_cancellable_and_aborts_on_later_chunk_cancel() {
    let calls = Arc::new(AtomicUsize::new(0));
    let stt: Arc<dyn SttEngine> = Arc::new(CountingCancelStt {
        cancellable_calls: Arc::clone(&calls),
        fail_second_with_cancel: true,
    });
    let (tx, rx) = mpsc::channel(2);
    tx.try_send(vec![0.0; 16]).unwrap();
    tx.try_send(vec![0.0; 16]).unwrap();
    drop(tx);

    let cancel = Arc::new(AtomicBool::new(false));
    let err = file_job::transcribe_chunks(rx, stt, &SttConfig::default(), &cancel, 2, |_| {})
        .await
        .expect_err("cancel on chunk 2 must return Cancelled, not partial transcript");
    assert_eq!(err.code, ErrorCode::Cancelled);
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}
