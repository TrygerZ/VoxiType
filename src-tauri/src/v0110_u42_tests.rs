//! Mandor-owned contract tests for v0.11.0 U4.2:
//! - Free disk space check & DiskSpaceLow guard
//! - Streaming download + progress callbacks + atomic install into models/
//! - HTTP 206 Range resume from existing .part file
//! - SHA-256 verification deleting corrupt .part on ChecksumMismatch
//! - Cooperative cancellation preserving .part for later resume
//! - Single concurrent download guard returning WorkInProgress
//! - Safe .zip and .tar.gz extraction (nested binary discovery, zip-slip / tar-slip rejection, seal_token)
//! - Allowlist rejection of non-allowlisted remote URLs

use std::io::{Cursor, Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use flate2::write::GzEncoder;
use flate2::Compression;
use sha2::{Digest, Sha256};
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

use crate::error::ErrorCode;
use crate::events::OfflineDownloadProgress;
use crate::offline::{
    available_disk_space_bytes, ensure_disk_space, extract_runtime_archive,
    find_installed_runtime_binary, install_model_from_spec, install_runtime_from_spec,
    model_file_path, part_file_path, verify_runtime_binary_token, ArchiveKind, DownloadSpec,
    OfflineDownloadState,
};

fn unique_temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let dir = std::env::temp_dir().join(format!(
        "voxitype_u42_{label}_{}_{nanos}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

fn read_http_headers(stream: &mut std::net::TcpStream) -> Vec<(String, String)> {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 1024];
    loop {
        let n = stream.read(&mut tmp).unwrap_or(0);
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
        if buf.windows(4).any(|w| w == b"\r\n\r\n") {
            break;
        }
    }
    let text = String::from_utf8_lossy(&buf);
    text.lines()
        .skip(1)
        .filter_map(|line| {
            let (k, v) = line.split_once(':')?;
            Some((k.trim().to_ascii_lowercase(), v.trim().to_string()))
        })
        .collect()
}

fn spawn_range_file_server(
    payload: Vec<u8>,
    chunk_delay: Option<Duration>,
) -> (
    String,
    Arc<Mutex<Vec<Vec<(String, String)>>>>,
    thread::JoinHandle<()>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock download server");
    let addr = listener.local_addr().unwrap();
    let seen_headers = Arc::new(Mutex::new(Vec::new()));
    let seen_bg = seen_headers.clone();

    let handle = thread::spawn(move || {
        let Ok((mut stream, _)) = listener.accept() else {
            return;
        };
        let headers = read_http_headers(&mut stream);
        let range_offset = headers
            .iter()
            .find(|(k, _)| k == "range")
            .and_then(|(_, v)| v.strip_prefix("bytes="))
            .and_then(|v| v.split('-').next())
            .and_then(|s| s.parse::<usize>().ok());
        seen_bg.lock().unwrap().push(headers);

        let total = payload.len();
        let (status_line, extra_headers, slice) = match range_offset {
            Some(offset) if offset < total => (
                "HTTP/1.1 206 Partial Content",
                format!(
                    "Content-Range: bytes {offset}-{}/{total}\r\n",
                    total.saturating_sub(1)
                ),
                &payload[offset..],
            ),
            Some(offset) if offset >= total => {
                let resp = format!(
                    "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{total}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.flush();
                return;
            }
            _ => ("HTTP/1.1 200 OK", String::new(), payload.as_slice()),
        };

        let header = format!(
            "{status_line}\r\nContent-Type: application/octet-stream\r\n{extra_headers}Content-Length: {}\r\nConnection: close\r\n\r\n",
            slice.len()
        );
        if stream.write_all(header.as_bytes()).is_err() {
            return;
        }
        if let Some(delay) = chunk_delay {
            for chunk in slice.chunks(4096) {
                if stream.write_all(chunk).is_err() {
                    break;
                }
                let _ = stream.flush();
                thread::sleep(delay);
            }
        } else {
            let _ = stream.write_all(slice);
            let _ = stream.flush();
        }
    });

    (
        format!("http://127.0.0.1:{}/asset.bin", addr.port()),
        seen_headers,
        handle,
    )
}

fn build_zip_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut writer = ZipWriter::new(&mut cursor);
        let opts = SimpleFileOptions::default();
        for (name, data) in entries {
            writer.start_file(*name, opts).expect("start zip entry");
            writer.write_all(data).expect("write zip entry");
        }
        writer.finish().expect("finish zip");
    }
    cursor.into_inner()
}

fn build_tar_gz_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut gz = GzEncoder::new(Vec::new(), Compression::default());
    {
        let mut builder = tar::Builder::new(&mut gz);
        for (name, data) in entries {
            let mut header = tar::Header::new_gnu();
            header.set_size(data.len() as u64);
            header.set_mode(0o755);
            header.set_cksum();
            builder
                .append_data(&mut header, name, *data)
                .expect("append tar entry");
        }
        builder.finish().expect("finish tar");
    }
    gz.finish().expect("finish gzip")
}

fn build_malicious_tar_gz_with_traversal() -> Vec<u8> {
    let mut gz = GzEncoder::new(Vec::new(), Compression::default());
    {
        let mut header = tar::Header::new_gnu();
        let raw_name = b"../evil_tar_escape.txt";
        header.as_gnu_mut().unwrap().name[..raw_name.len()].copy_from_slice(raw_name);
        header.set_entry_type(tar::EntryType::Regular);
        let payload = b"owned";
        header.set_size(payload.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        gz.write_all(header.as_bytes()).unwrap();
        let mut block = [0u8; 512];
        block[..payload.len()].copy_from_slice(payload);
        gz.write_all(&block).unwrap();
        // End-of-archive two zero blocks
        gz.write_all(&[0u8; 1024]).unwrap();
    }
    gz.finish().unwrap()
}

#[test]
fn disk_space_check_reports_free_space_and_rejects_impossible_requirement() {
    let dir = unique_temp_dir("disk_space");
    let free = available_disk_space_bytes(&dir).expect("disk space query succeeds");
    assert!(free > 0, "expected positive free space on temp drive");

    let err = ensure_disk_space(&dir, u64::MAX / 2)
        .expect_err("impossibly large requirement must return DiskSpaceLow");
    assert_eq!(err.code, ErrorCode::DiskSpaceLow);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn model_download_streams_verifies_sha256_emits_progress_and_installs_atomically() {
    let dir = unique_temp_dir("model_fresh");
    let payload: Vec<u8> = (0..65_536).map(|i| (i % 251) as u8).collect();
    let expected_sha = sha256_hex(&payload);
    let (url, _headers, server) = spawn_range_file_server(payload.clone(), None);

    let spec = DownloadSpec {
        item_id: "tiny-test".to_string(),
        kind: "model".to_string(),
        url,
        expected_sha256: expected_sha,
        expected_size_bytes: payload.len() as u64,
    };
    let state = OfflineDownloadState::new();
    let events: Arc<Mutex<Vec<OfflineDownloadProgress>>> = Arc::new(Mutex::new(Vec::new()));
    let events_cb = events.clone();

    let installed = install_model_from_spec(&dir, &spec, "ggml-tiny-test.bin", &state, move |ev| {
        events_cb.lock().unwrap().push(ev);
    })
    .await
    .expect("model download should succeed");
    server.join().unwrap();

    assert_eq!(installed, model_file_path(&dir, "ggml-tiny-test.bin"));
    assert_eq!(std::fs::read(&installed).unwrap(), payload);
    assert!(
        !part_file_path(&dir, "model", "tiny-test").exists(),
        ".part file must be moved/removed after successful install"
    );
    assert!(!state.is_active());

    let recorded = events.lock().unwrap();
    assert!(
        recorded.iter().any(|e| e.status == "verifying"),
        "expected verifying progress status, got: {recorded:?}"
    );
    assert_eq!(
        recorded.last().map(|e| e.status.as_str()),
        Some("done"),
        "final progress status must be done"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn model_download_resumes_with_http_range_206_from_existing_part() {
    let dir = unique_temp_dir("model_resume");
    let payload: Vec<u8> = (0..32_768).map(|i| ((i * 7) % 255) as u8).collect();
    let split = 12_000usize;
    let expected_sha = sha256_hex(&payload);

    let part = part_file_path(&dir, "model", "resume-test");
    std::fs::create_dir_all(part.parent().unwrap()).unwrap();
    std::fs::write(&part, &payload[..split]).unwrap();

    let (url, seen_headers, server) = spawn_range_file_server(payload.clone(), None);
    let spec = DownloadSpec {
        item_id: "resume-test".to_string(),
        kind: "model".to_string(),
        url,
        expected_sha256: expected_sha,
        expected_size_bytes: payload.len() as u64,
    };
    let state = OfflineDownloadState::new();

    let installed = install_model_from_spec(&dir, &spec, "ggml-resume.bin", &state, |_| {})
        .await
        .expect("resumed download should succeed");
    server.join().unwrap();

    let headers = seen_headers.lock().unwrap();
    assert_eq!(headers.len(), 1);
    let range_header = headers[0]
        .iter()
        .find(|(k, _)| k == "range")
        .map(|(_, v)| v.as_str());
    assert_eq!(range_header, Some("bytes=12000-"));
    assert_eq!(std::fs::read(&installed).unwrap(), payload);
    assert!(!part.exists());

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn checksum_mismatch_deletes_part_and_never_creates_final_file() {
    let dir = unique_temp_dir("bad_sha");
    let payload = b"corrupted model bytes".to_vec();
    let (url, _headers, server) = spawn_range_file_server(payload.clone(), None);

    let spec = DownloadSpec {
        item_id: "corrupt-test".to_string(),
        kind: "model".to_string(),
        url,
        expected_sha256: "0".repeat(64),
        expected_size_bytes: payload.len() as u64,
    };
    let state = OfflineDownloadState::new();

    let err = install_model_from_spec(&dir, &spec, "ggml-corrupt.bin", &state, |_| {})
        .await
        .expect_err("mismatched sha256 must fail");
    server.join().unwrap();

    assert_eq!(err.code, ErrorCode::ChecksumMismatch);
    assert!(
        !part_file_path(&dir, "model", "corrupt-test").exists(),
        ".part must be deleted immediately on ChecksumMismatch"
    );
    assert!(
        !model_file_path(&dir, "ggml-corrupt.bin").exists(),
        "final model file must never be created on ChecksumMismatch"
    );
    assert!(!state.is_active());

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn cancellation_preserves_part_file_and_releases_active_guard() {
    let dir = unique_temp_dir("cancel_test");
    let payload: Vec<u8> = vec![0xAB; 64 * 1024];
    let expected_sha = sha256_hex(&payload);
    let (url, _headers, server) =
        spawn_range_file_server(payload.clone(), Some(Duration::from_millis(25)));

    let spec = DownloadSpec {
        item_id: "cancel-model".to_string(),
        kind: "model".to_string(),
        url,
        expected_sha256: expected_sha,
        expected_size_bytes: payload.len() as u64,
    };
    let state = Arc::new(OfflineDownloadState::new());
    let state_cb = state.clone();

    let err = install_model_from_spec(&dir, &spec, "ggml-cancel.bin", &state, move |ev| {
        if ev.status == "downloading" && ev.downloaded_bytes > 0 {
            state_cb.request_cancel();
        }
    })
    .await
    .expect_err("cancelled download must return Cancelled");
    let _ = server.join();

    assert_eq!(err.code, ErrorCode::Cancelled);
    let part = part_file_path(&dir, "model", "cancel-model");
    assert!(part.exists(), "cancelled download must preserve .part file");
    assert!(
        std::fs::metadata(&part).unwrap().len() > 0,
        "preserved .part file must contain received bytes"
    );
    assert!(!model_file_path(&dir, "ggml-cancel.bin").exists());
    assert!(
        !state.is_active(),
        "RAII guard must release active slot on cancellation"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn concurrent_download_rejected_with_work_in_progress() {
    let dir = unique_temp_dir("concurrent");
    let state = OfflineDownloadState::new();
    let guard = state.try_acquire().expect("first acquire succeeds");
    assert!(state.is_active());

    let spec = DownloadSpec {
        item_id: "second".to_string(),
        kind: "model".to_string(),
        url: "http://127.0.0.1:9/unused.bin".to_string(),
        expected_sha256: "a".repeat(64),
        expected_size_bytes: 100,
    };
    let err = install_model_from_spec(&dir, &spec, "ggml-second.bin", &state, |_| {})
        .await
        .expect_err("concurrent download must fail with WorkInProgress");
    assert_eq!(err.code, ErrorCode::WorkInProgress);

    drop(guard);
    assert!(!state.is_active());
    let _second_guard = state
        .try_acquire()
        .expect("acquire must succeed after guard drops");

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn runtime_zip_download_extracts_nested_binary_and_seals_token() {
    let dir = unique_temp_dir("runtime_zip");
    let zip_bytes = build_zip_bytes(&[
        ("Release/whisper-server.exe", b"FAKE-WHISPER-SERVER-BINARY"),
        ("Release/whisper.dll", b"FAKE-SIBLING-DLL"),
    ]);
    let expected_sha = sha256_hex(&zip_bytes);
    let (url, _headers, server) = spawn_range_file_server(zip_bytes.clone(), None);

    let spec = DownloadSpec {
        item_id: "win-x64-cpu".to_string(),
        kind: "runtime".to_string(),
        url,
        expected_sha256: expected_sha,
        expected_size_bytes: zip_bytes.len() as u64,
    };
    let master_key = [42u8; 32];
    let state = OfflineDownloadState::new();
    let events: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let events_cb = events.clone();

    let installed = install_runtime_from_spec(
        &dir,
        &spec,
        ArchiveKind::Zip,
        "whisper-server.exe",
        &master_key,
        &state,
        move |ev| {
            events_cb.lock().unwrap().push(ev.status);
        },
    )
    .await
    .expect("runtime zip install should succeed");
    server.join().unwrap();

    assert!(installed.binary_path.is_file());
    assert_eq!(
        std::fs::read(&installed.binary_path).unwrap(),
        b"FAKE-WHISPER-SERVER-BINARY"
    );
    let sibling_dll = installed.binary_path.parent().unwrap().join("whisper.dll");
    assert!(sibling_dll.is_file(), "sibling DLL must be extracted too");
    assert_eq!(
        find_installed_runtime_binary(&installed.runtime_dir, "whisper-server.exe")
            .and_then(|p| p.canonicalize().ok()),
        installed.binary_path.canonicalize().ok()
    );
    assert!(verify_runtime_binary_token(
        &installed.binary_path,
        &installed.binary_token,
        &master_key
    )
    .is_ok());
    assert!(
        verify_runtime_binary_token(&installed.binary_path, &installed.binary_token, &[7u8; 32])
            .is_err(),
        "wrong master key must fail token verification"
    );
    assert!(!part_file_path(&dir, "runtime", "win-x64-cpu").exists());

    let statuses = events.lock().unwrap();
    assert!(statuses.iter().any(|s| s == "extracting"));
    assert_eq!(statuses.last().map(String::as_str), Some("done"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn runtime_extract_supports_nested_tar_gz_and_rejects_zip_slip_and_tar_slip() {
    let dir = unique_temp_dir("archive_security");

    // 1. Valid nested .tar.gz extracts cleanly and locates binary + sibling .so
    let valid_tar = build_tar_gz_bytes(&[
        ("whisper-bin-ubuntu-x64/whisper-server", b"ELF-FAKE-SERVER"),
        ("whisper-bin-ubuntu-x64/libwhisper.so", b"ELF-FAKE-SO"),
    ]);
    let valid_tar_path = dir.join("valid.tar.gz");
    std::fs::write(&valid_tar_path, &valid_tar).unwrap();
    let dest_ok = dir.join("ok_linux");
    let extracted_bin = extract_runtime_archive(
        &valid_tar_path,
        ArchiveKind::TarGz,
        &dest_ok,
        "whisper-server",
        valid_tar.len() as u64,
    )
    .expect("valid tar.gz should extract");
    assert!(extracted_bin.is_file());
    assert!(extracted_bin
        .parent()
        .unwrap()
        .join("libwhisper.so")
        .is_file());

    // 2. Malicious zip-slip archive MUST be rejected and never write outside dest_dir
    let bad_zip = build_zip_bytes(&[("../evil_zip_escape.txt", b"pwned")]);
    let bad_zip_path = dir.join("bad.zip");
    std::fs::write(&bad_zip_path, &bad_zip).unwrap();
    let dest_zip = dir.join("zip_target");
    let zip_err = extract_runtime_archive(
        &bad_zip_path,
        ArchiveKind::Zip,
        &dest_zip,
        "whisper-server.exe",
        bad_zip.len() as u64,
    )
    .expect_err("zip-slip archive must be rejected");
    assert_eq!(zip_err.code, ErrorCode::OfflineRuntimeError);
    assert!(
        !dir.join("evil_zip_escape.txt").exists(),
        "zip-slip must never create files outside dest_dir"
    );

    // 3. Malicious tar-slip archive MUST be rejected and never write outside dest_dir
    let bad_tar = build_malicious_tar_gz_with_traversal();
    let bad_tar_path = dir.join("bad.tar.gz");
    std::fs::write(&bad_tar_path, &bad_tar).unwrap();
    let dest_tar = dir.join("tar_target");
    let tar_err = extract_runtime_archive(
        &bad_tar_path,
        ArchiveKind::TarGz,
        &dest_tar,
        "whisper-server",
        bad_tar.len() as u64,
    )
    .expect_err("tar-slip archive must be rejected");
    assert_eq!(tar_err.code, ErrorCode::OfflineRuntimeError);
    assert!(
        !dir.join("evil_tar_escape.txt").exists(),
        "tar-slip must never create files outside dest_dir"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn non_allowlisted_remote_url_is_rejected() {
    let dir = unique_temp_dir("bad_url");
    let state = OfflineDownloadState::new();
    let spec = DownloadSpec {
        item_id: "evil".to_string(),
        kind: "model".to_string(),
        url: "https://evil.example.com/ggml-tiny.bin".to_string(),
        expected_sha256: "a".repeat(64),
        expected_size_bytes: 1024,
    };
    let err = install_model_from_spec(&dir, &spec, "ggml-evil.bin", &state, |_| {})
        .await
        .expect_err("non-allowlisted remote URL must be rejected");
    assert_eq!(err.code, ErrorCode::InvalidInput);
    assert!(!state.is_active());

    let _ = std::fs::remove_dir_all(&dir);
}
