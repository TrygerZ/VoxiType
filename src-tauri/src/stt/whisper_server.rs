//! App-managed loopback `whisper-server` runtime supervisor and STT engine.

use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use serde::Deserialize;

use super::groq_stt::{build_segment, encode_wav_16k_mono, normalize_language};
use super::types::{SttConfig, TranscriptSegment, TranscriptionResult};
use super::{
    duration_ms_from_secs, explicit_language, read_stt_response, wav_multipart_part, SttEngine,
    STT_SAMPLE_RATE_HZ,
};
use crate::error::{AppError, Result};
use crate::util::MutexExt;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

pub const DEFAULT_WHISPER_SERVER_THREADS: u32 = 4;
pub const DEFAULT_IDLE_UNLOAD_MINUTES: u32 = 15;

const DEFAULT_HEALTH_TIMEOUT: Duration = Duration::from_secs(60);
const DEFAULT_HEALTH_POLL_INTERVAL: Duration = Duration::from_millis(100);
const DEFAULT_IDLE_CHECK_INTERVAL: Duration = Duration::from_secs(10);
const LOOPBACK_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const HEALTH_REQUEST_TIMEOUT: Duration = Duration::from_secs(2);
const MIN_INFERENCE_TIMEOUT_SECS: u64 = 300;
const INFERENCE_TIMEOUT_PER_AUDIO_SEC: u64 = 2;
const SECS_PER_MINUTE: u64 = 60;
const LOOPBACK_HOST: &str = "127.0.0.1";
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WhisperServerConfig {
    pub binary_path: String,
    pub model_path: String,
    pub threads: u32,
    pub idle_unload_minutes: u32,
}

impl Default for WhisperServerConfig {
    fn default() -> Self {
        Self {
            binary_path: String::new(),
            model_path: String::new(),
            threads: DEFAULT_WHISPER_SERVER_THREADS,
            idle_unload_minutes: DEFAULT_IDLE_UNLOAD_MINUTES,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WhisperServerStatus {
    pub running: bool,
    pub port: Option<u16>,
}

/// Handle to a running loopback `whisper-server` process.
pub trait ServerProcess: Send {
    fn port(&self) -> u16;
    fn is_alive(&mut self) -> bool;
    fn terminate(&mut self);
}

/// Spawns a loopback `whisper-server` instance bound to `127.0.0.1:<port>`.
pub trait ServerSpawner: Send + Sync {
    fn spawn(&self, config: &WhisperServerConfig, port: u16) -> Result<Box<dyn ServerProcess>>;
}

/// Default OS child-process spawner for `whisper-server`.
#[derive(Debug, Default)]
pub struct OsWhisperServerSpawner;

struct OsWhisperServerProcess {
    port: u16,
    child: Child,
}

impl ServerProcess for OsWhisperServerProcess {
    fn port(&self) -> u16 {
        self.port
    }

    fn is_alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    fn terminate(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for OsWhisperServerProcess {
    fn drop(&mut self) {
        self.terminate();
    }
}

fn non_empty_parent(path: &Path) -> Option<&Path> {
    path.parent().filter(|p| !p.as_os_str().is_empty())
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn prepend_env_path(cmd: &mut Command, var_name: &str, dir: &Path) {
    let dir_str = dir.as_os_str();
    let updated = match std::env::var_os(var_name) {
        Some(existing) if !existing.is_empty() => {
            let mut merged = dir_str.to_os_string();
            merged.push(":");
            merged.push(existing);
            merged
        }
        _ => dir_str.to_os_string(),
    };
    cmd.env(var_name, updated);
}

fn configure_platform_command(cmd: &mut Command, binary_parent: Option<&Path>) {
    #[cfg(windows)]
    {
        let _ = binary_parent;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(target_os = "linux")]
    if let Some(parent) = binary_parent {
        prepend_env_path(cmd, "LD_LIBRARY_PATH", parent);
    }
    #[cfg(target_os = "macos")]
    if let Some(parent) = binary_parent {
        prepend_env_path(cmd, "DYLD_LIBRARY_PATH", parent);
    }
}

impl ServerSpawner for OsWhisperServerSpawner {
    fn spawn(&self, config: &WhisperServerConfig, port: u16) -> Result<Box<dyn ServerProcess>> {
        let binary_path = Path::new(&config.binary_path);
        if !binary_path.is_file() {
            return Err(AppError::offline_runtime(format!(
                "whisper-server binary not found: '{}'",
                config.binary_path
            )));
        }
        if !Path::new(&config.model_path).is_file() {
            return Err(AppError::model_not_found(format!(
                "whisper-server model not found: '{}'",
                config.model_path
            )));
        }
        let mut cmd = Command::new(binary_path);
        let threads = config.threads.max(1).to_string();
        cmd.args([
            "--host",
            LOOPBACK_HOST,
            "--port",
            &port.to_string(),
            "-m",
            &config.model_path,
            "-t",
            &threads,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
        let parent = non_empty_parent(binary_path);
        if let Some(dir) = parent {
            cmd.current_dir(dir);
        }
        configure_platform_command(&mut cmd, parent);
        let child = cmd.spawn().map_err(|e| {
            AppError::offline_runtime(format!("Failed to spawn whisper-server: {e}"))
        })?;
        Ok(Box::new(OsWhisperServerProcess { port, child }))
    }
}

type ServerConfigKey = (String, String, u32);

struct RunningServer {
    process: Box<dyn ServerProcess>,
    config_key: ServerConfigKey,
    port: u16,
    ready: bool,
}

struct StoppedProcesses {
    running: Option<Box<dyn ServerProcess>>,
    starting: Option<Box<dyn ServerProcess>>,
}

struct ServerState {
    running: Option<RunningServer>,
    starting: Option<Box<dyn ServerProcess>>,
    stop_epoch: u64,
    generation: u64,
    in_flight: usize,
    last_used: Instant,
    idle_unload_minutes: u32,
    idle_timeout_override: Option<Duration>,
}

impl ServerState {
    fn new() -> Self {
        Self {
            running: None,
            starting: None,
            stop_epoch: 0,
            generation: 0,
            in_flight: 0,
            last_used: Instant::now(),
            idle_unload_minutes: DEFAULT_IDLE_UNLOAD_MINUTES,
            idle_timeout_override: None,
        }
    }

    fn effective_idle_timeout(&self) -> Option<Duration> {
        self.idle_timeout_override.or_else(|| {
            (self.idle_unload_minutes > 0)
                .then(|| Duration::from_secs(u64::from(self.idle_unload_minutes) * SECS_PER_MINUTE))
        })
    }

    fn take_running(&mut self) -> Option<Box<dyn ServerProcess>> {
        let process = self.running.take().map(|r| r.process);
        if process.is_some() {
            self.generation = self.generation.wrapping_add(1);
        }
        process
    }

    fn take_all_for_stop(&mut self) -> StoppedProcesses {
        self.stop_epoch = self.stop_epoch.wrapping_add(1);
        let running = self.take_running();
        let starting = self.starting.take();
        StoppedProcesses { running, starting }
    }
}

enum IdleCheck {
    KeepWaiting,
    StopWatcher,
    Terminate(Box<dyn ServerProcess>),
}

/// Ensures a starting child process tracked in `ServerState` is reaped if `ensure_ready`
/// fails or its future is cancelled/dropped before promotion to `running`.
struct StartingStateGuard {
    state: Arc<std::sync::Mutex<ServerState>>,
}

impl Drop for StartingStateGuard {
    fn drop(&mut self) {
        let starting = {
            let mut guard = self.state.lock_recover();
            guard.starting.take()
        };
        if let Some(mut process) = starting {
            process.terminate();
        }
    }
}

/// Keeps `in_flight` elevated across async work and updates `last_used` on drop.
struct InFlightGuard {
    state: Arc<std::sync::Mutex<ServerState>>,
}

impl InFlightGuard {
    fn acquire(state: &Arc<std::sync::Mutex<ServerState>>) -> Self {
        let mut guard = state.lock_recover();
        guard.in_flight = guard.in_flight.saturating_add(1);
        drop(guard);
        Self {
            state: Arc::clone(state),
        }
    }
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        let mut guard = self.state.lock_recover();
        guard.in_flight = guard.in_flight.saturating_sub(1);
        guard.last_used = Instant::now();
    }
}

fn config_key(config: &WhisperServerConfig) -> ServerConfigKey {
    (
        config.binary_path.clone(),
        config.model_path.clone(),
        config.threads.max(1),
    )
}

fn loopback_base_url(port: u16) -> String {
    format!("http://{LOOPBACK_HOST}:{port}")
}

fn loopback_http_client() -> Result<reqwest::Client> {
    static CLIENT: OnceLock<std::result::Result<reqwest::Client, String>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .no_proxy()
                .connect_timeout(LOOPBACK_CONNECT_TIMEOUT)
                .build()
                .map_err(|e| e.to_string())
        })
        .clone()
        .map_err(|e| AppError::internal(format!("Failed to build loopback HTTP client: {e}")))
}

fn bind_ephemeral_port() -> Result<u16> {
    let listener = std::net::TcpListener::bind((LOOPBACK_HOST, 0)).map_err(|e| {
        AppError::offline_runtime(format!("Failed to allocate ephemeral loopback port: {e}"))
    })?;
    let port = listener
        .local_addr()
        .map_err(|e| {
            AppError::offline_runtime(format!("Failed to read ephemeral loopback port: {e}"))
        })?
        .port();
    Ok(port)
}

fn take_if_idle_expired(
    state_arc: &Arc<std::sync::Mutex<ServerState>>,
    generation: u64,
) -> IdleCheck {
    let mut guard = state_arc.lock_recover();
    if guard.generation != generation || guard.running.is_none() {
        return IdleCheck::StopWatcher;
    }
    let expired = guard
        .effective_idle_timeout()
        .is_some_and(|t| guard.in_flight == 0 && guard.last_used.elapsed() >= t);
    if !expired {
        return IdleCheck::KeepWaiting;
    }
    match guard.take_running() {
        Some(process) => IdleCheck::Terminate(process),
        None => IdleCheck::StopWatcher,
    }
}

async fn check_health(client: &reqwest::Client, url: &str) -> bool {
    let Ok(resp) = client.get(url).timeout(HEALTH_REQUEST_TIMEOUT).send().await else {
        return false;
    };
    resp.status() == reqwest::StatusCode::OK
}

/// Supervises a single warm loopback `whisper-server` process across requests.
pub struct WhisperServerManager {
    spawner: Arc<dyn ServerSpawner>,
    lifecycle: tokio::sync::Mutex<()>,
    state: Arc<std::sync::Mutex<ServerState>>,
    stop_notify: Arc<tokio::sync::Notify>,
    health_timeout: Duration,
    health_poll_interval: Duration,
    idle_check_interval: Duration,
}

impl Default for WhisperServerManager {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for WhisperServerManager {
    fn drop(&mut self) {
        self.stop();
    }
}

impl WhisperServerManager {
    pub fn new() -> Self {
        Self::with_spawner(Arc::new(OsWhisperServerSpawner))
    }

    pub fn with_spawner(spawner: Arc<dyn ServerSpawner>) -> Self {
        Self::with_spawner_and_timing(
            spawner,
            DEFAULT_HEALTH_TIMEOUT,
            DEFAULT_HEALTH_POLL_INTERVAL,
            DEFAULT_IDLE_CHECK_INTERVAL,
        )
    }

    pub fn with_spawner_and_timing(
        spawner: Arc<dyn ServerSpawner>,
        health_timeout: Duration,
        health_poll_interval: Duration,
        idle_check_interval: Duration,
    ) -> Self {
        Self {
            spawner,
            lifecycle: tokio::sync::Mutex::new(()),
            state: Arc::new(std::sync::Mutex::new(ServerState::new())),
            stop_notify: Arc::new(tokio::sync::Notify::new()),
            health_timeout,
            health_poll_interval,
            idle_check_interval,
        }
    }

    pub fn set_idle_timeout_override(&self, timeout: Option<Duration>) {
        let mut guard = self.state.lock_recover();
        guard.idle_timeout_override = timeout;
    }

    pub fn set_idle_unload_minutes(&self, minutes: u32) {
        let mut guard = self.state.lock_recover();
        guard.idle_unload_minutes = minutes;
    }

    pub fn status(&self) -> WhisperServerStatus {
        let stale = {
            let mut guard = self.state.lock_recover();
            if let Some(running) = guard.running.as_mut() {
                if running.ready && running.process.is_alive() {
                    return WhisperServerStatus {
                        running: true,
                        port: Some(running.port),
                    };
                }
            }
            guard.take_running()
        };
        if let Some(mut process) = stale {
            process.terminate();
        }
        WhisperServerStatus {
            running: false,
            port: None,
        }
    }

    fn try_reuse_or_take_stale(
        &self,
        config: &WhisperServerConfig,
    ) -> (Option<String>, Option<Box<dyn ServerProcess>>, u64) {
        let key = config_key(config);
        let mut guard = self.state.lock_recover();
        let reused_port = guard.running.as_mut().and_then(|running| {
            (running.ready && running.config_key == key && running.process.is_alive())
                .then_some(running.port)
        });
        if let Some(port) = reused_port {
            guard.idle_unload_minutes = config.idle_unload_minutes;
            guard.last_used = Instant::now();
            return (Some(loopback_base_url(port)), None, guard.stop_epoch);
        }
        let stale = guard.take_running();
        let epoch = guard.stop_epoch;
        (None, stale, epoch)
    }

    fn register_starting(
        &self,
        mut process: Box<dyn ServerProcess>,
        start_epoch: u64,
    ) -> Result<u16> {
        let actual_port = process.port();
        let mut guard = self.state.lock_recover();
        if guard.stop_epoch != start_epoch {
            drop(guard);
            process.terminate();
            return Err(AppError::offline_runtime(
                "whisper-server startup aborted by stop request",
            ));
        }
        let prior = guard.starting.replace(process);
        drop(guard);
        if let Some(mut old) = prior {
            old.terminate();
        }
        Ok(actual_port)
    }

    async fn poll_until_ready(
        &self,
        client: &reqwest::Client,
        port: u16,
        start_epoch: u64,
    ) -> Result<u16> {
        let url = format!("{}/health", loopback_base_url(port));
        let deadline = Instant::now() + self.health_timeout;
        loop {
            // Register wakeups before checking stop_epoch so a concurrent stop()
            // cannot fire between the epoch check and the select! await.
            let stopped = self.stop_notify.notified();
            tokio::pin!(stopped);
            stopped.as_mut().enable();

            {
                let mut guard = self.state.lock_recover();
                if guard.stop_epoch != start_epoch {
                    return Err(AppError::offline_runtime(
                        "whisper-server startup aborted by stop request",
                    ));
                }
                if !guard.starting.as_mut().is_some_and(|p| p.is_alive()) {
                    return Err(AppError::offline_runtime(
                        "whisper-server exited before becoming ready",
                    ));
                }
            }

            let healthy = tokio::select! {
                biased;
                _ = &mut stopped => {
                    return Err(AppError::offline_runtime(
                        "whisper-server startup aborted by stop request",
                    ));
                }
                ok = check_health(client, &url) => ok,
            };
            if healthy {
                return Ok(port);
            }
            if Instant::now() >= deadline {
                return Err(AppError::offline_runtime(
                    "Timed out waiting for whisper-server /health",
                ));
            }
            tokio::select! {
                biased;
                _ = &mut stopped => {
                    return Err(AppError::offline_runtime(
                        "whisper-server startup aborted by stop request",
                    ));
                }
                _ = tokio::time::sleep(self.health_poll_interval) => {}
            }
        }
    }

    fn promote_starting_to_ready(
        &self,
        config: &WhisperServerConfig,
        port: u16,
        start_epoch: u64,
    ) -> Result<u64> {
        let mut guard = self.state.lock_recover();
        if guard.stop_epoch != start_epoch {
            let abandoned = guard.starting.take();
            drop(guard);
            if let Some(mut process) = abandoned {
                process.terminate();
            }
            return Err(AppError::offline_runtime(
                "whisper-server startup aborted by stop request",
            ));
        }
        let process = guard.starting.take().ok_or_else(|| {
            AppError::offline_runtime("whisper-server handle missing during startup")
        })?;
        guard.generation = guard.generation.wrapping_add(1);
        let generation = guard.generation;
        guard.idle_unload_minutes = config.idle_unload_minutes;
        guard.last_used = Instant::now();
        guard.running = Some(RunningServer {
            process,
            config_key: config_key(config),
            port,
            ready: true,
        });
        Ok(generation)
    }

    fn spawn_idle_watcher(&self, generation: u64) {
        let state_weak = Arc::downgrade(&self.state);
        let interval = self.idle_check_interval;
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(interval).await;
                let Some(state_arc) = state_weak.upgrade() else {
                    return;
                };
                match take_if_idle_expired(&state_arc, generation) {
                    IdleCheck::KeepWaiting => {}
                    IdleCheck::StopWatcher => return,
                    IdleCheck::Terminate(mut process) => {
                        process.terminate();
                        return;
                    }
                }
            }
        });
    }

    pub async fn ensure_ready(&self, config: &WhisperServerConfig) -> Result<String> {
        let _lifecycle = self.lifecycle.lock().await;
        let (reused, stale, start_epoch) = self.try_reuse_or_take_stale(config);
        if let Some(url) = reused {
            return Ok(url);
        }
        if let Some(mut process) = stale {
            process.terminate();
        }
        let client = loopback_http_client()?;
        let port = bind_ephemeral_port()?;
        let process = self.spawner.spawn(config, port)?;
        let actual_port = self.register_starting(process, start_epoch)?;
        let _starting_guard = StartingStateGuard {
            state: Arc::clone(&self.state),
        };
        let ready_port = self
            .poll_until_ready(&client, actual_port, start_epoch)
            .await?;
        let generation = self.promote_starting_to_ready(config, ready_port, start_epoch)?;
        self.spawn_idle_watcher(generation);
        Ok(loopback_base_url(ready_port))
    }

    pub fn stop(&self) {
        let stopped = {
            let mut guard = self.state.lock_recover();
            guard.take_all_for_stop()
        };
        self.stop_notify.notify_waiters();
        if let Some(mut proc_handle) = stopped.running {
            proc_handle.terminate();
        }
        if let Some(mut proc_handle) = stopped.starting {
            proc_handle.terminate();
        }
    }

    pub fn shutdown(&self) {
        self.stop();
    }
}

#[derive(Debug, Deserialize)]
struct ServerSegment {
    #[serde(default)]
    start: Option<f64>,
    #[serde(default)]
    end: Option<f64>,
    #[serde(default)]
    text: String,
}

#[derive(Debug, Deserialize)]
struct ServerInferenceResponse {
    text: String,
    #[serde(default)]
    language: Option<String>,
    #[serde(default)]
    duration: Option<f64>,
    #[serde(default)]
    segments: Vec<ServerSegment>,
}

fn inference_timeout(sample_count: usize) -> Duration {
    let audio_secs = (sample_count as u64) / STT_SAMPLE_RATE_HZ;
    let scaled = audio_secs.saturating_mul(INFERENCE_TIMEOUT_PER_AUDIO_SEC);
    Duration::from_secs(MIN_INFERENCE_TIMEOUT_SECS.max(scaled))
}

fn build_inference_form(wav: Vec<u8>, config: &SttConfig) -> Result<reqwest::multipart::Form> {
    let language = explicit_language(&config.language).unwrap_or("auto");
    let mut form = reqwest::multipart::Form::new()
        .part("file", wav_multipart_part(wav)?)
        .text("response_format", "verbose_json")
        .text("temperature", config.temperature.to_string())
        .text("language", language.to_string());
    if let Some(prompt) = config
        .initial_prompt
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        form = form.text("prompt", prompt.to_string());
    }
    Ok(form)
}

fn parse_inference_response(
    body: &str,
    config: &SttConfig,
    sample_count: usize,
) -> Result<TranscriptionResult> {
    let parsed: ServerInferenceResponse = serde_json::from_str(body)?;
    let lang_raw = parsed
        .language
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| explicit_language(&config.language));
    let segments: Vec<TranscriptSegment> = if config.include_timestamps {
        parsed
            .segments
            .iter()
            .filter_map(|seg| build_segment(seg.start, seg.end, &seg.text, None))
            .collect()
    } else {
        Vec::new()
    };
    Ok(TranscriptionResult {
        text: parsed.text.trim().to_string(),
        confidence: None,
        language: normalize_language(lang_raw),
        duration_ms: duration_ms_from_secs(parsed.duration, sample_count),
        segments,
    })
}

/// Speech-to-text engine backed by a warm app-managed `whisper-server`.
pub struct WhisperServerEngine {
    manager: Arc<WhisperServerManager>,
    config: WhisperServerConfig,
}

impl WhisperServerEngine {
    pub fn new(manager: Arc<WhisperServerManager>, config: WhisperServerConfig) -> Self {
        Self { manager, config }
    }
}

#[async_trait]
impl SttEngine for WhisperServerEngine {
    async fn transcribe(&self, audio: &[f32], config: &SttConfig) -> Result<TranscriptionResult> {
        let _in_flight = InFlightGuard::acquire(&self.manager.state);
        let base_url = self.manager.ensure_ready(&self.config).await?;
        let wav = encode_wav_16k_mono(audio);
        let form = build_inference_form(wav, config)?;
        let url = format!("{base_url}/inference");
        let resp = loopback_http_client()?
            .post(&url)
            .multipart(form)
            .timeout(inference_timeout(audio.len()))
            .send()
            .await?;
        let body = read_stt_response(resp, "whisper-server").await?;
        parse_inference_response(&body, config, audio.len())
    }

    async fn transcribe_cancellable(
        &self,
        audio: &[f32],
        config: &SttConfig,
        cancel: &Arc<AtomicBool>,
    ) -> Result<TranscriptionResult> {
        if cancel.load(Ordering::Acquire) {
            return Err(AppError::cancelled("Transcription cancelled"));
        }
        tokio::select! {
            result = self.transcribe(audio, config) => result,
            _ = super::wait_for_cancel(cancel) => Err(AppError::cancelled("Transcription cancelled")),
        }
    }

    fn name(&self) -> &'static str {
        "whisper_server"
    }
}
