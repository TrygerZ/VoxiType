//! Mandor-owned contract tests for v0.11.0 U4.3:
//! - Loopback whisper-server /health polling (503 -> 200) and /inference verbose_json
//! - include_timestamps gating (segments returned only when requested)
//! - Warm process reuse across consecutive calls and restart on config change
//! - Fast failure when child crashes before /health succeeds
//! - Idle auto-unload (and idle_unload_minutes == 0 disabling unload)
//! - Cancellation aborting in-flight transcription and releasing in_flight guard
//! - Real OS child process spawning and shutdown reaping (zero orphan)

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::error::{ErrorCode, Result};
use crate::stt::{
    OsWhisperServerSpawner, ServerProcess, ServerSpawner, SttConfig, SttEngine, SttFactory,
    WhisperServerConfig, WhisperServerManager,
};

#[derive(Debug, Clone)]
struct CapturedInference {
    method: String,
    target: String,
    body_text: String,
}

struct MockServerBehavior {
    health_503_count: usize,
    inference_delay: Duration,
    inference_body: String,
    crash_immediately: bool,
}

impl Default for MockServerBehavior {
    fn default() -> Self {
        Self {
            health_503_count: 0,
            inference_delay: Duration::ZERO,
            inference_body: r#"{"text":"halo dunia","language":"indonesian","duration":3.0,"segments":[{"start":0.0,"end":1.5,"text":"halo"},{"start":1.5,"end":3.0,"text":"dunia"}]}"#.to_string(),
            crash_immediately: false,
        }
    }
}

struct MockProcessHandle {
    port: u16,
    alive: Arc<AtomicBool>,
    terminated: Arc<AtomicUsize>,
    stop_flag: Arc<AtomicBool>,
    join: Option<thread::JoinHandle<()>>,
}

impl ServerProcess for MockProcessHandle {
    fn port(&self) -> u16 {
        self.port
    }

    fn is_alive(&mut self) -> bool {
        self.alive.load(Ordering::Acquire)
    }

    fn terminate(&mut self) {
        if self.alive.swap(false, Ordering::AcqRel) {
            self.terminated.fetch_add(1, Ordering::AcqRel);
        }
        self.stop_flag.store(true, Ordering::Release);
        if let Some(handle) = self.join.take() {
            let _ = std::net::TcpStream::connect(("127.0.0.1", self.port));
            let _ = handle.join();
        }
    }
}

impl Drop for MockProcessHandle {
    fn drop(&mut self) {
        self.terminate();
    }
}

struct MockServerSpawner {
    behavior: MockServerBehavior,
    spawn_count: Arc<AtomicUsize>,
    terminated_count: Arc<AtomicUsize>,
    health_calls: Arc<AtomicUsize>,
    inferences: Arc<Mutex<Vec<CapturedInference>>>,
}

impl MockServerSpawner {
    fn new(behavior: MockServerBehavior) -> Arc<Self> {
        Arc::new(Self {
            behavior,
            spawn_count: Arc::new(AtomicUsize::new(0)),
            terminated_count: Arc::new(AtomicUsize::new(0)),
            health_calls: Arc::new(AtomicUsize::new(0)),
            inferences: Arc::new(Mutex::new(Vec::new())),
        })
    }
}

fn read_http_request(stream: &mut std::net::TcpStream) -> Option<(String, String, Vec<u8>)> {
    let mut buf = Vec::new();
    let mut header_end = None;
    let mut tmp = [0u8; 4096];
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));

    while header_end.is_none() {
        let n = stream.read(&mut tmp).ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
        header_end = buf.windows(4).position(|w| w == b"\r\n\r\n");
    }

    let split = header_end? + 4;
    let header_str = String::from_utf8_lossy(&buf[..split]).into_owned();
    let mut lines = header_str.split("\r\n");
    let first = lines.next().unwrap_or("");
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let target = parts.next().unwrap_or("").to_string();

    let mut content_length = 0usize;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("content-length") {
                content_length = v.trim().parse().unwrap_or(0);
            }
        }
    }

    let mut body = buf[split..].to_vec();
    while body.len() < content_length {
        let n = stream.read(&mut tmp).unwrap_or(0);
        if n == 0 {
            break;
        }
        body.extend_from_slice(&tmp[..n]);
    }
    body.truncate(content_length);
    Some((method, target, body))
}

impl ServerSpawner for MockServerSpawner {
    fn spawn(&self, _config: &WhisperServerConfig, _port: u16) -> Result<Box<dyn ServerProcess>> {
        self.spawn_count.fetch_add(1, Ordering::AcqRel);
        if self.behavior.crash_immediately {
            return Ok(Box::new(MockProcessHandle {
                port: 1,
                alive: Arc::new(AtomicBool::new(false)),
                terminated: self.terminated_count.clone(),
                stop_flag: Arc::new(AtomicBool::new(true)),
                join: None,
            }));
        }

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock whisper-server");
        let port = listener.local_addr().unwrap().port();
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_bg = stop_flag.clone();
        let health_calls = self.health_calls.clone();
        let health_503_count = self.behavior.health_503_count;
        let inference_delay = self.behavior.inference_delay;
        let inference_body = self.behavior.inference_body.clone();
        let inferences = self.inferences.clone();

        let join = thread::spawn(move || {
            for incoming in listener.incoming() {
                if stop_bg.load(Ordering::Acquire) {
                    break;
                }
                let Ok(mut stream) = incoming else {
                    break;
                };
                if stop_bg.load(Ordering::Acquire) {
                    break;
                }
                let Some((method, target, body)) = read_http_request(&mut stream) else {
                    continue;
                };
                if target == "/health" {
                    let count = health_calls.fetch_add(1, Ordering::AcqRel);
                    let (status, resp_body) = if count < health_503_count {
                        ("503 Service Unavailable", r#"{"status":"loading model"}"#)
                    } else {
                        ("200 OK", r#"{"status":"ok"}"#)
                    };
                    let resp = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                        resp_body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes());
                    let _ = stream.flush();
                } else if target == "/inference" {
                    inferences.lock().unwrap().push(CapturedInference {
                        method,
                        target,
                        body_text: String::from_utf8_lossy(&body).into_owned(),
                    });
                    if !inference_delay.is_zero() {
                        let deadline = Instant::now() + inference_delay;
                        while Instant::now() < deadline && !stop_bg.load(Ordering::Acquire) {
                            thread::sleep(Duration::from_millis(20));
                        }
                    }
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{inference_body}",
                        inference_body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes());
                    let _ = stream.flush();
                }
            }
        });

        Ok(Box::new(MockProcessHandle {
            port,
            alive: Arc::new(AtomicBool::new(true)),
            terminated: self.terminated_count.clone(),
            stop_flag,
            join: Some(join),
        }))
    }
}

fn sample_server_config(model_name: &str, idle_minutes: u32) -> WhisperServerConfig {
    WhisperServerConfig {
        binary_path: "/fake/whisper-server".to_string(),
        model_path: format!("/fake/{model_name}"),
        threads: 4,
        idle_unload_minutes: idle_minutes,
    }
}

fn unique_temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let dir = std::env::temp_dir().join(format!(
        "voxitype_u43_{label}_{}_{nanos}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[cfg(windows)]
fn write_probe_server_script(dir: &Path, started_path: &Path, probe_path: &Path) -> PathBuf {
    let script_path = dir.join("fake-whisper-server.cmd");
    let script = format!(
        "@echo off\r\ncall :hold >> \"{}\"\r\nexit /b 0\r\n:hold\r\necho started > \"{}\"\r\n:loop\r\ngoto loop\r\n",
        probe_path.display(),
        started_path.display(),
    );
    fs::write(&script_path, script).unwrap();
    script_path
}

#[cfg(unix)]
fn write_probe_server_script(dir: &Path, started_path: &Path, probe_path: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;

    let script_path = dir.join("fake-whisper-server");
    let script = format!(
        "#!/bin/sh\necho $$ > \"{}\"\necho started > \"{}\"\nexec sleep 30\n",
        probe_path.display(),
        started_path.display(),
    );
    fs::write(&script_path, script).unwrap();
    fs::set_permissions(&script_path, fs::Permissions::from_mode(0o755)).unwrap();
    script_path
}

#[cfg(windows)]
fn assert_probe_dead(probe_path: &Path) {
    assert!(probe_path.exists(), "probe file should exist");
    fs::remove_file(probe_path).expect("child process is still holding lock on probe file");
}

#[cfg(unix)]
fn assert_probe_dead(probe_path: &Path) {
    let pid = fs::read_to_string(probe_path)
        .expect("probe pid file should exist")
        .trim()
        .to_string();
    let alive = std::process::Command::new("kill")
        .args(["-0", &pid])
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    assert!(!alive, "child process {pid} is still alive after shutdown");
}

#[tokio::test]
async fn health_polls_past_503_transcribes_verbose_json_gates_timestamps_and_reuses_warm_server() {
    let spawner = MockServerSpawner::new(MockServerBehavior {
        health_503_count: 2,
        ..Default::default()
    });
    let manager = Arc::new(WhisperServerManager::with_spawner_and_timing(
        spawner.clone(),
        Duration::from_secs(5),
        Duration::from_millis(20),
        Duration::from_secs(60),
    ));
    let engine = SttFactory::whisper_server(manager.clone(), sample_server_config("base.bin", 15));
    assert_eq!(engine.name(), "whisper_server");

    let cfg_with_ts = SttConfig {
        language: "id".to_string(),
        initial_prompt: Some("VoxiType".to_string()),
        hotwords: Vec::new(),
        temperature: 0.0,
        include_timestamps: true,
    };
    let res1 = engine
        .transcribe(&[0.0; 16_000], &cfg_with_ts)
        .await
        .expect("first transcription should succeed after 503->200 health");

    assert_eq!(res1.text, "halo dunia");
    assert_eq!(res1.language, "id");
    assert_eq!(res1.duration_ms, 3000);
    assert_eq!(res1.segments.len(), 2);
    assert_eq!(res1.segments[0].start_ms, 0);
    assert_eq!(res1.segments[0].end_ms, 1500);
    assert_eq!(res1.segments[0].text, "halo");
    assert_eq!(res1.segments[1].start_ms, 1500);
    assert_eq!(res1.segments[1].end_ms, 3000);
    assert_eq!(res1.segments[1].text, "dunia");
    assert!(spawner.health_calls.load(Ordering::Acquire) >= 3);

    let status = manager.status();
    assert!(status.running);
    assert!(status.port.is_some());

    // Second call with include_timestamps=false MUST reuse warm server and omit segments
    let cfg_no_ts = SttConfig {
        language: "auto".to_string(),
        initial_prompt: None,
        hotwords: Vec::new(),
        temperature: 0.0,
        include_timestamps: false,
    };
    let res2 = engine
        .transcribe(&[0.0; 16_000], &cfg_no_ts)
        .await
        .expect("second transcription should reuse warm server");

    assert_eq!(res2.text, "halo dunia");
    assert!(
        res2.segments.is_empty(),
        "segments must be omitted when include_timestamps is false"
    );
    assert_eq!(
        spawner.spawn_count.load(Ordering::Acquire),
        1,
        "warm server must be reused without respawning"
    );

    let reqs = spawner.inferences.lock().unwrap();
    assert_eq!(reqs.len(), 2);
    assert_eq!(reqs[0].method, "POST");
    assert_eq!(reqs[0].target, "/inference");
    assert!(reqs[0].body_text.contains("verbose_json"));
    assert!(reqs[0].body_text.contains("name=\"language\""));
    assert!(reqs[0].body_text.contains("VoxiType"));
    assert!(reqs[1].body_text.contains("auto"));

    manager.shutdown();
    assert!(!manager.status().running);
    assert_eq!(spawner.terminated_count.load(Ordering::Acquire), 1);
}

#[tokio::test]
async fn config_change_terminates_old_server_and_spawns_new_one() {
    let spawner = MockServerSpawner::new(MockServerBehavior::default());
    let manager = Arc::new(WhisperServerManager::with_spawner_and_timing(
        spawner.clone(),
        Duration::from_secs(5),
        Duration::from_millis(20),
        Duration::from_secs(60),
    ));

    let engine_a =
        SttFactory::whisper_server(manager.clone(), sample_server_config("tiny.bin", 15));
    engine_a
        .transcribe(&[0.0; 16_000], &SttConfig::default())
        .await
        .unwrap();
    assert_eq!(spawner.spawn_count.load(Ordering::Acquire), 1);
    assert_eq!(spawner.terminated_count.load(Ordering::Acquire), 0);

    let engine_b =
        SttFactory::whisper_server(manager.clone(), sample_server_config("base.bin", 15));
    engine_b
        .transcribe(&[0.0; 16_000], &SttConfig::default())
        .await
        .unwrap();
    assert_eq!(spawner.spawn_count.load(Ordering::Acquire), 2);
    assert_eq!(
        spawner.terminated_count.load(Ordering::Acquire),
        1,
        "old server must be terminated before spawning replacement"
    );

    manager.shutdown();
    assert_eq!(spawner.terminated_count.load(Ordering::Acquire), 2);
}

#[tokio::test]
async fn early_process_crash_during_health_poll_fails_fast() {
    let spawner = MockServerSpawner::new(MockServerBehavior {
        crash_immediately: true,
        ..Default::default()
    });
    let manager = Arc::new(WhisperServerManager::with_spawner_and_timing(
        spawner,
        Duration::from_secs(5),
        Duration::from_millis(20),
        Duration::from_secs(60),
    ));

    let started = Instant::now();
    let err = manager
        .ensure_ready(&sample_server_config("base.bin", 15))
        .await
        .expect_err("crashed server must fail ensure_ready");
    assert_eq!(err.code, ErrorCode::OfflineRuntimeError);
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "crashed process must fail fast instead of waiting full health timeout"
    );
    assert!(!manager.status().running);
}

#[tokio::test]
async fn idle_auto_unload_stops_server_and_zero_minutes_disables_unload() {
    let spawner = MockServerSpawner::new(MockServerBehavior::default());
    let manager = Arc::new(WhisperServerManager::with_spawner_and_timing(
        spawner.clone(),
        Duration::from_secs(5),
        Duration::from_millis(15),
        Duration::from_millis(25),
    ));
    manager.set_idle_timeout_override(Some(Duration::from_millis(100)));

    let engine = SttFactory::whisper_server(manager.clone(), sample_server_config("base.bin", 1));
    engine
        .transcribe(&[0.0; 16_000], &SttConfig::default())
        .await
        .unwrap();
    assert!(manager.status().running);

    tokio::time::sleep(Duration::from_millis(320)).await;
    assert!(
        !manager.status().running,
        "idle server should auto-unload after idle timeout"
    );
    assert_eq!(spawner.terminated_count.load(Ordering::Acquire), 1);

    // Setting idle_unload_minutes = 0 (and clearing override) disables unload
    manager.set_idle_timeout_override(None);
    let engine_never =
        SttFactory::whisper_server(manager.clone(), sample_server_config("base.bin", 0));
    engine_never
        .transcribe(&[0.0; 16_000], &SttConfig::default())
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(
        manager.status().running,
        "idle_unload_minutes == 0 must keep server running"
    );

    manager.shutdown();
}

#[tokio::test]
async fn cancellable_transcription_aborts_promptly_and_releases_in_flight_guard() {
    let spawner = MockServerSpawner::new(MockServerBehavior {
        inference_delay: Duration::from_secs(2),
        ..Default::default()
    });
    let manager = Arc::new(WhisperServerManager::with_spawner_and_timing(
        spawner.clone(),
        Duration::from_secs(5),
        Duration::from_millis(15),
        Duration::from_millis(25),
    ));
    let engine = SttFactory::whisper_server(manager.clone(), sample_server_config("base.bin", 15));

    // Pre-cancelled must not even spawn
    let pre_cancel = Arc::new(AtomicBool::new(true));
    let pre_err = engine
        .transcribe_cancellable(&[0.0; 16_000], &SttConfig::default(), &pre_cancel)
        .await
        .expect_err("pre-cancelled call must fail with Cancelled");
    assert_eq!(pre_err.code, ErrorCode::Cancelled);
    assert_eq!(spawner.spawn_count.load(Ordering::Acquire), 0);

    // Mid-flight cancel must abort promptly and release in_flight so idle unload works
    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_trigger = cancel.clone();
    let engine_bg = engine.clone();
    let handle = tokio::spawn(async move {
        engine_bg
            .transcribe_cancellable(&[0.0; 16_000], &SttConfig::default(), &cancel_trigger)
            .await
    });

    tokio::time::sleep(Duration::from_millis(120)).await;
    let cancel_started = Instant::now();
    cancel.store(true, Ordering::Release);

    let err = tokio::time::timeout(Duration::from_secs(2), handle)
        .await
        .expect("cancel task timed out")
        .unwrap()
        .expect_err("mid-flight cancel must return Cancelled");
    assert_eq!(err.code, ErrorCode::Cancelled);
    assert!(
        cancel_started.elapsed() < Duration::from_millis(500),
        "cancellation must abort promptly"
    );

    manager.set_idle_timeout_override(Some(Duration::from_millis(80)));
    tokio::time::sleep(Duration::from_millis(280)).await;
    assert!(
        !manager.status().running,
        "in_flight guard must be released on cancel so idle unload can stop server"
    );
}

#[test]
fn os_spawner_spawns_and_terminates_real_child_leaving_no_orphan() {
    let dir = unique_temp_dir("real_child");
    let started_path = dir.join("started.flag");
    let probe_path = dir.join("probe.lock");
    let binary = write_probe_server_script(&dir, &started_path, &probe_path);
    let model = dir.join("model.bin");
    fs::write(&model, b"dummy-model").unwrap();

    let cfg = WhisperServerConfig {
        binary_path: binary.to_string_lossy().into_owned(),
        model_path: model.to_string_lossy().into_owned(),
        threads: 2,
        idle_unload_minutes: 15,
    };

    let spawner = OsWhisperServerSpawner;
    let mut proc = spawner
        .spawn(&cfg, 18080)
        .expect("OsWhisperServerSpawner should spawn probe script");

    let wait_start = Instant::now();
    while !started_path.exists() {
        assert!(
            wait_start.elapsed() < Duration::from_secs(3),
            "probe child did not start within 3s"
        );
        thread::sleep(Duration::from_millis(15));
    }
    assert!(proc.is_alive(), "spawned child should be alive");

    proc.terminate();
    assert!(!proc.is_alive(), "terminated child must no longer be alive");
    assert_probe_dead(&probe_path);

    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn stop_during_cold_start_health_poll_reaps_child_and_prevents_resurrection() {
    let spawner = MockServerSpawner::new(MockServerBehavior {
        health_503_count: 1000,
        ..Default::default()
    });
    let manager = Arc::new(WhisperServerManager::with_spawner_and_timing(
        spawner.clone(),
        Duration::from_secs(30),
        Duration::from_millis(25),
        Duration::from_secs(60),
    ));

    let mgr_bg = Arc::clone(&manager);
    let handle = tokio::spawn(async move {
        mgr_bg
            .ensure_ready(&sample_server_config("base.bin", 15))
            .await
    });

    // Wait until the child is spawned and polling /health (503).
    let wait_start = Instant::now();
    while spawner.spawn_count.load(Ordering::Acquire) == 0 {
        assert!(
            wait_start.elapsed() < Duration::from_secs(3),
            "mock server did not spawn within 3s"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    tokio::time::sleep(Duration::from_millis(40)).await;
    assert!(!manager.status().running);

    let stop_started = Instant::now();
    manager.shutdown();

    let err = tokio::time::timeout(Duration::from_secs(2), handle)
        .await
        .expect("ensure_ready did not abort promptly after shutdown")
        .unwrap()
        .expect_err("ensure_ready must fail when stopped during cold start");
    assert_eq!(err.code, ErrorCode::OfflineRuntimeError);
    assert!(
        stop_started.elapsed() < Duration::from_secs(1),
        "shutdown during cold start must abort immediately instead of waiting for health timeout"
    );
    assert_eq!(
        spawner.terminated_count.load(Ordering::Acquire),
        1,
        "starting child must be terminated synchronously on shutdown"
    );
    assert!(
        !manager.status().running,
        "stopped cold-starting server must never resurrect into running state"
    );
}
