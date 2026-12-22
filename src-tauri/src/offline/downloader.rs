//! Resumable, checksum-verified downloader and safe archive extractor for
//! managed offline GGML models and `whisper-server` runtimes.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use reqwest::StatusCode;
use sha2::{Digest, Sha256};

use crate::error::{AppError, ErrorCode, Result};
use crate::events::OfflineDownloadProgress;
use crate::offline::manifest::{
    is_allowlisted_download_url, ArchiveKind, OfflineModelManifest, OfflineRuntimeManifest,
};
use crate::offline::{downloads_dir, model_file_path, models_dir, part_file_path, runtime_dir};

/// Extra free-space safety buffer required in addition to the download size.
pub const DISK_SPACE_BUFFER_BYTES: u64 = 128 * 1024 * 1024;

const DOWNLOAD_CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const DOWNLOAD_READ_TIMEOUT: Duration = Duration::from_secs(60);
const DOWNLOAD_MAX_REDIRECTS: usize = 10;
const DOWNLOAD_USER_AGENT: &str = concat!("VoxiType/", env!("CARGO_PKG_VERSION"));
const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);
const IO_BUFFER_BYTES: usize = 64 * 1024;
const EXTRACT_CAP_MULTIPLIER: u64 = 4;
const MIN_EXTRACT_CAP_BYTES: u64 = 512 * 1024 * 1024;
const MAX_EXTRACT_CAP_BYTES: u64 = 3 * 1024 * 1024 * 1024;
const MAX_ARCHIVE_ENTRIES: usize = 2048;
const SHA256_HEX_LEN: usize = 64;
const UNIX_FILE_TYPE_MASK: u32 = 0o170000;
const UNIX_SYMLINK_TYPE: u32 = 0o120000;
#[cfg(unix)]
const UNIX_BINARY_MODE: u32 = 0o755;
const VERBATIM_PREFIX: &str = r"\\?\";

const STATUS_DOWNLOADING: &str = "downloading";
const STATUS_VERIFYING: &str = "verifying";
const STATUS_EXTRACTING: &str = "extracting";
const STATUS_DONE: &str = "done";
const STATUS_CANCELLED: &str = "cancelled";
const STATUS_ERROR: &str = "error";
const KIND_MODEL: &str = "model";
const KIND_RUNTIME: &str = "runtime";

/// Coordinates single active download exclusion and cooperative cancellation.
#[derive(Debug, Default)]
pub struct OfflineDownloadState {
    active: Arc<AtomicBool>,
    cancel: Arc<AtomicBool>,
}

/// RAII guard holding the single-download slot until dropped.
pub struct DownloadGuard {
    active: Arc<AtomicBool>,
    cancel: Arc<AtomicBool>,
}

impl OfflineDownloadState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn try_acquire(&self) -> Result<DownloadGuard> {
        if self
            .active
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err(AppError::work_in_progress(
                "Another offline download is already in progress",
            ));
        }
        self.cancel.store(false, Ordering::Release);
        Ok(DownloadGuard {
            active: self.active.clone(),
            cancel: self.cancel.clone(),
        })
    }

    pub fn request_cancel(&self) {
        self.cancel.store(true, Ordering::Release);
    }

    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::Acquire)
    }
}

impl DownloadGuard {
    pub fn cancel_flag(&self) -> Arc<AtomicBool> {
        self.cancel.clone()
    }
}

impl Drop for DownloadGuard {
    fn drop(&mut self) {
        self.active.store(false, Ordering::Release);
    }
}

/// Generic download specification for a single model file or runtime archive.
#[derive(Debug, Clone)]
pub struct DownloadSpec {
    pub item_id: String,
    pub kind: String,
    pub url: String,
    pub expected_sha256: String,
    pub expected_size_bytes: u64,
}

/// Result of extracting and sealing a managed runtime binary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledRuntime {
    pub runtime_dir: PathBuf,
    pub binary_path: PathBuf,
    pub binary_token: String,
}

/// RAII wrapper that deletes an uncommitted staging directory on drop.
struct StagingDir {
    path: PathBuf,
    armed: bool,
}

impl StagingDir {
    fn create_for(dest_dir: &Path) -> Result<Self> {
        let parent = parent_or_dot(dest_dir);
        std::fs::create_dir_all(parent).map_err(|e| {
            AppError::offline_runtime(format!(
                "Failed to create runtime parent directory '{}': {e}",
                parent.display()
            ))
        })?;
        let path = unique_sibling_path(parent, dest_dir, "staging");
        if path.exists() {
            let _ = std::fs::remove_dir_all(&path);
        }
        std::fs::create_dir_all(&path).map_err(|e| {
            AppError::offline_runtime(format!(
                "Failed to create staging directory '{}': {e}",
                path.display()
            ))
        })?;
        Ok(Self { path, armed: true })
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for StagingDir {
    fn drop(&mut self) {
        if self.armed {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }
}

/// Groups response handling outcome for a single download request attempt.
enum ResponseStart {
    Stream {
        file: File,
        offset: u64,
        total_bytes: u64,
    },
    AlreadyComplete,
    RetryFromZero,
}

fn parent_or_dot(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

fn unique_sibling_path(parent: &Path, target: &Path, tag: &str) -> PathBuf {
    let name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("offline");
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    parent.join(format!(".{name}.{tag}-{}-{nonce}", std::process::id()))
}

fn existing_ancestor(dir: &Path) -> Result<PathBuf> {
    let owned = if dir.is_relative() {
        std::env::current_dir()
            .map(|cwd| cwd.join(dir))
            .unwrap_or_else(|_| dir.to_path_buf())
    } else {
        dir.to_path_buf()
    };
    let mut current = owned.as_path();
    loop {
        if current.exists() {
            return Ok(current.to_path_buf());
        }
        match current.parent() {
            Some(parent) if !parent.as_os_str().is_empty() && parent != current => {
                current = parent;
            }
            _ => {
                return Err(AppError::disk_space_low(format!(
                    "Cannot determine free disk space for '{}'",
                    dir.display()
                )));
            }
        }
    }
}

#[cfg(windows)]
pub fn available_disk_space_bytes(dir: &Path) -> Result<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

    let target = existing_ancestor(dir)?;
    let mut wide: Vec<u16> = target.as_os_str().encode_wide().collect();
    wide.push(0);
    let mut free_available = 0u64;
    // SAFETY: `wide` is NUL-terminated UTF-16 and `free_available` is valid writable storage.
    let res = unsafe {
        GetDiskFreeSpaceExW(PCWSTR(wide.as_ptr()), Some(&mut free_available), None, None)
    };
    res.map_err(|e| {
        AppError::internal(format!(
            "Failed to query free disk space for '{}': {e}",
            target.display()
        ))
    })?;
    Ok(free_available)
}

#[cfg(unix)]
pub fn available_disk_space_bytes(dir: &Path) -> Result<u64> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    let target = existing_ancestor(dir)?;
    let c_path = CString::new(target.as_os_str().as_bytes())
        .map_err(|_| AppError::invalid_input("Directory path contains an interior NUL byte"))?;
    let mut stat = std::mem::MaybeUninit::<libc::statvfs>::zeroed();
    // SAFETY: `c_path` is NUL-terminated and `stat` points to valid zeroed writable memory.
    let rc = unsafe { libc::statvfs(c_path.as_ptr(), stat.as_mut_ptr()) };
    if rc != 0 {
        let err = std::io::Error::last_os_error();
        return Err(AppError::internal(format!(
            "Failed to query free disk space for '{}': {err}",
            target.display()
        )));
    }
    // SAFETY: `statvfs` returned 0, so `stat` is fully initialized.
    let stat = unsafe { stat.assume_init() };
    #[allow(clippy::unnecessary_cast)]
    Ok((stat.f_bavail as u64).saturating_mul(stat.f_frsize as u64))
}

pub fn ensure_disk_space(dir: &Path, required_bytes: u64) -> Result<()> {
    let available = available_disk_space_bytes(dir)?;
    let needed = required_bytes.saturating_add(DISK_SPACE_BUFFER_BYTES);
    if available < needed {
        return Err(AppError::disk_space_low(format!(
            "Insufficient disk space at '{}': need {needed} bytes, have {available} bytes",
            dir.display()
        )));
    }
    Ok(())
}

fn sha256_file_hex(path: &Path) -> Result<String> {
    let mut file = File::open(path).map_err(|e| {
        AppError::internal(format!(
            "Failed to open '{}' for SHA-256 verification: {e}",
            path.display()
        ))
    })?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; IO_BUFFER_BYTES];
    loop {
        let n = file.read(&mut buf).map_err(|e| {
            AppError::internal(format!(
                "Failed to read '{}' for SHA-256 verification: {e}",
                path.display()
            ))
        })?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    Ok(digest.iter().map(|b| format!("{b:02x}")).collect())
}

pub fn verify_file_sha256(path: &Path, expected_hex: &str) -> Result<()> {
    let expected = expected_hex.trim().to_ascii_lowercase();
    if expected.len() != SHA256_HEX_LEN || !expected.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(AppError::invalid_input(
            "Expected SHA-256 digest must be 64 hexadecimal characters",
        ));
    }
    let actual = sha256_file_hex(path)?;
    if actual != expected {
        return Err(AppError::checksum_mismatch(format!(
            "SHA-256 mismatch for '{}': expected {expected}, got {actual}",
            path.display()
        )));
    }
    Ok(())
}

fn clean_canonical_path(path: &Path) -> Result<(PathBuf, String)> {
    let canonical = std::fs::canonicalize(path).map_err(|e| {
        AppError::offline_runtime(format!(
            "Failed to canonicalize runtime binary '{}': {e}",
            path.display()
        ))
    })?;
    let raw = canonical.to_string_lossy();
    let clean = match raw.strip_prefix(VERBATIM_PREFIX) {
        Some(stripped) => stripped.to_string(),
        None => raw.into_owned(),
    };
    Ok((PathBuf::from(&clean), clean))
}

pub fn seal_runtime_binary(binary_path: &Path, master_key: &[u8; 32]) -> Result<(String, String)> {
    let (_, clean) = clean_canonical_path(binary_path)?;
    let token = crate::crypto::seal_token(&clean, master_key)?;
    Ok((clean, token))
}

pub fn verify_runtime_binary_token(
    binary_path: &Path,
    token: &str,
    master_key: &[u8; 32],
) -> Result<PathBuf> {
    let expected = crate::crypto::open_token(token, master_key)
        .map_err(|_| AppError::offline_runtime("Runtime binary token failed verification"))?;
    let (clean_path, clean_str) = clean_canonical_path(binary_path)?;
    if clean_str != expected {
        return Err(AppError::offline_runtime(
            "Runtime binary path does not match sealed token",
        ));
    }
    Ok(clean_path)
}

pub fn find_installed_runtime_binary(runtime_dir: &Path, binary_name: &str) -> Option<PathBuf> {
    let entries = std::fs::read_dir(runtime_dir).ok()?;
    let mut subdirs = Vec::new();
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }
        let path = entry.path();
        if file_type.is_file() {
            if path.file_name().and_then(|n| n.to_str()) == Some(binary_name) {
                return Some(path);
            }
        } else if file_type.is_dir() {
            subdirs.push(path);
        }
    }
    subdirs.sort();
    subdirs
        .into_iter()
        .find_map(|sub| find_installed_runtime_binary(&sub, binary_name))
}

fn extraction_byte_cap(expected_compressed_bytes: u64) -> u64 {
    expected_compressed_bytes
        .saturating_mul(EXTRACT_CAP_MULTIPLIER)
        .clamp(MIN_EXTRACT_CAP_BYTES, MAX_EXTRACT_CAP_BYTES)
}

fn copy_with_cap(
    reader: &mut impl Read,
    writer: &mut impl Write,
    total_written: &mut u64,
    max_bytes: u64,
) -> Result<()> {
    let mut buf = vec![0u8; IO_BUFFER_BYTES];
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| AppError::offline_runtime(format!("Archive read failed: {e}")))?;
        if n == 0 {
            return Ok(());
        }
        *total_written = total_written.saturating_add(n as u64);
        if *total_written > max_bytes {
            return Err(AppError::offline_runtime(
                "Archive exceeds maximum allowed extracted size",
            ));
        }
        writer
            .write_all(&buf[..n])
            .map_err(|e| AppError::offline_runtime(format!("Archive write failed: {e}")))?;
    }
}

fn apply_unix_mode(path: &Path, mode: u32) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode & 0o777));
    }
    #[cfg(not(unix))]
    {
        let _ = (path, mode);
    }
}

#[cfg(unix)]
fn ensure_unix_executable(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(UNIX_BINARY_MODE)).map_err(|e| {
        AppError::offline_runtime(format!(
            "Failed to set executable permissions on '{}': {e}",
            path.display()
        ))
    })
}

#[cfg(not(unix))]
fn ensure_unix_executable(_path: &Path) -> Result<()> {
    Ok(())
}

fn extract_zip_entry(
    entry: &mut zip::read::ZipFile<'_, File>,
    staging: &Path,
    total_written: &mut u64,
    max_bytes: u64,
) -> Result<()> {
    if entry
        .unix_mode()
        .is_some_and(|mode| (mode & UNIX_FILE_TYPE_MASK) == UNIX_SYMLINK_TYPE)
    {
        return Err(AppError::offline_runtime(
            "Archive contains forbidden symlink entry",
        ));
    }
    let Some(rel) = entry.enclosed_name() else {
        return Err(AppError::offline_runtime(
            "Archive contains unsafe path entry",
        ));
    };
    let out_path = staging.join(rel);
    if entry.is_dir() {
        return std::fs::create_dir_all(&out_path).map_err(|e| {
            AppError::offline_runtime(format!("Failed to create directory in archive: {e}"))
        });
    }
    write_archive_file(
        &out_path,
        entry,
        total_written,
        max_bytes,
        entry.unix_mode(),
    )
}

fn write_archive_file(
    out_path: &Path,
    reader: &mut impl Read,
    total_written: &mut u64,
    max_bytes: u64,
    unix_mode: Option<u32>,
) -> Result<()> {
    let parent = parent_or_dot(out_path);
    std::fs::create_dir_all(parent).map_err(|e| {
        AppError::offline_runtime(format!(
            "Failed to create archive parent directory '{}': {e}",
            parent.display()
        ))
    })?;
    let mut out = File::create(out_path).map_err(|e| {
        AppError::offline_runtime(format!(
            "Failed to create extracted file '{}': {e}",
            out_path.display()
        ))
    })?;
    copy_with_cap(reader, &mut out, total_written, max_bytes)?;
    out.flush()
        .map_err(|e| AppError::offline_runtime(format!("Failed to flush extracted file: {e}")))?;
    if let Some(mode) = unix_mode {
        apply_unix_mode(out_path, mode);
    }
    Ok(())
}

fn extract_zip(archive_path: &Path, staging: &Path, max_bytes: u64) -> Result<()> {
    let file = File::open(archive_path).map_err(|e| {
        AppError::offline_runtime(format!(
            "Failed to open zip archive '{}': {e}",
            archive_path.display()
        ))
    })?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|e| AppError::offline_runtime(format!("Invalid zip archive: {e}")))?;
    if archive.len() > MAX_ARCHIVE_ENTRIES {
        return Err(AppError::offline_runtime(
            "Archive exceeds maximum allowed entry count",
        ));
    }
    let mut total_written = 0u64;
    for idx in 0..archive.len() {
        let mut entry = archive
            .by_index(idx)
            .map_err(|e| AppError::offline_runtime(format!("Failed to read zip entry: {e}")))?;
        extract_zip_entry(&mut entry, staging, &mut total_written, max_bytes)?;
    }
    Ok(())
}

fn validate_relative_path(path: &Path, reject_empty: bool) -> Result<Option<PathBuf>> {
    let mut clean = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => clean.push(part),
            Component::CurDir => {}
            Component::Prefix(_) | Component::RootDir | Component::ParentDir => {
                return Err(AppError::offline_runtime(format!(
                    "Archive contains unsafe path entry '{}'",
                    path.display()
                )));
            }
        }
    }
    if clean.as_os_str().is_empty() {
        if reject_empty {
            return Err(AppError::offline_runtime(
                "Archive contains empty path entry",
            ));
        }
        return Ok(None);
    }
    Ok(Some(clean))
}

fn extract_tar_symlink(out_path: &Path, link_name: Option<PathBuf>, staging: &Path) -> Result<()> {
    let target = link_name.ok_or_else(|| {
        AppError::offline_runtime("Archive symlink entry is missing a link target")
    })?;
    if target.is_absolute() {
        return Err(AppError::offline_runtime(
            "Archive contains absolute symlink target",
        ));
    }
    let validated = validate_relative_path(&target, true)?
        .ok_or_else(|| AppError::offline_runtime("Archive symlink target is empty"))?;
    let resolved = parent_or_dot(out_path).join(&validated);
    if !resolved.starts_with(staging) {
        return Err(AppError::offline_runtime(
            "Archive symlink target escapes staging directory",
        ));
    }
    create_unix_symlink(&validated, out_path)
}

#[cfg(unix)]
fn create_unix_symlink(target: &Path, out_path: &Path) -> Result<()> {
    std::fs::create_dir_all(parent_or_dot(out_path)).map_err(|e| {
        AppError::offline_runtime(format!("Failed to create symlink parent directory: {e}"))
    })?;
    std::os::unix::fs::symlink(target, out_path).map_err(|e| {
        AppError::offline_runtime(format!(
            "Failed to create symlink '{}': {e}",
            out_path.display()
        ))
    })
}

#[cfg(not(unix))]
fn create_unix_symlink(_target: &Path, _out_path: &Path) -> Result<()> {
    Err(AppError::offline_runtime(
        "Archive symlinks are not allowed on this platform",
    ))
}

fn extract_tar_entry<R: Read>(
    entry: &mut tar::Entry<'_, R>,
    staging: &Path,
    total_written: &mut u64,
    max_bytes: u64,
) -> Result<()> {
    let entry_type = entry.header().entry_type();
    let raw_path = entry
        .path()
        .map_err(|e| AppError::offline_runtime(format!("Invalid tar entry path: {e}")))?
        .into_owned();
    let Some(rel) = validate_relative_path(&raw_path, !entry_type.is_dir())? else {
        return Ok(());
    };
    let out_path = staging.join(rel);
    match entry_type {
        tar::EntryType::Directory => std::fs::create_dir_all(&out_path).map_err(|e| {
            AppError::offline_runtime(format!("Failed to create directory in archive: {e}"))
        }),
        tar::EntryType::Regular | tar::EntryType::Continuous => {
            let mode = entry.header().mode().ok();
            write_archive_file(&out_path, entry, total_written, max_bytes, mode)
        }
        tar::EntryType::Symlink => {
            let link_name = entry
                .link_name()
                .map_err(|e| AppError::offline_runtime(format!("Invalid tar symlink target: {e}")))?
                .map(|p| p.into_owned());
            extract_tar_symlink(&out_path, link_name, staging)
        }
        other => Err(AppError::offline_runtime(format!(
            "Archive contains unsupported entry type: {other:?}"
        ))),
    }
}

fn extract_tar_gz(archive_path: &Path, staging: &Path, max_bytes: u64) -> Result<()> {
    let file = File::open(archive_path).map_err(|e| {
        AppError::offline_runtime(format!(
            "Failed to open tar.gz archive '{}': {e}",
            archive_path.display()
        ))
    })?;
    let gz = flate2::read::GzDecoder::new(file);
    let mut archive = tar::Archive::new(gz);
    let entries = archive
        .entries()
        .map_err(|e| AppError::offline_runtime(format!("Invalid tar.gz archive: {e}")))?;
    let mut total_written = 0u64;
    for (count, entry_result) in entries.enumerate() {
        if count >= MAX_ARCHIVE_ENTRIES {
            return Err(AppError::offline_runtime(
                "Archive exceeds maximum allowed entry count",
            ));
        }
        let mut entry = entry_result
            .map_err(|e| AppError::offline_runtime(format!("Failed to read tar entry: {e}")))?;
        extract_tar_entry(&mut entry, staging, &mut total_written, max_bytes)?;
    }
    Ok(())
}

fn swap_staging_dir(staging: &Path, dest_dir: &Path) -> Result<()> {
    let backup = if dest_dir.exists() {
        let bak = unique_sibling_path(parent_or_dot(dest_dir), dest_dir, "old");
        std::fs::rename(dest_dir, &bak).map_err(|e| {
            AppError::offline_runtime(format!(
                "Failed to rotate existing runtime directory '{}': {e}",
                dest_dir.display()
            ))
        })?;
        Some(bak)
    } else {
        None
    };
    if let Err(e) = std::fs::rename(staging, dest_dir) {
        if let Some(bak) = backup {
            let _ = std::fs::rename(&bak, dest_dir);
        }
        return Err(AppError::offline_runtime(format!(
            "Failed to activate extracted runtime '{}': {e}",
            dest_dir.display()
        )));
    }
    if let Some(bak) = backup {
        let _ = std::fs::remove_dir_all(&bak);
    }
    Ok(())
}

pub fn extract_runtime_archive(
    archive_path: &Path,
    archive_kind: ArchiveKind,
    dest_dir: &Path,
    binary_name: &str,
    expected_compressed_bytes: u64,
) -> Result<PathBuf> {
    let mut staging = StagingDir::create_for(dest_dir)?;
    let max_bytes = extraction_byte_cap(expected_compressed_bytes);
    match archive_kind {
        ArchiveKind::Zip => extract_zip(archive_path, staging.path(), max_bytes)?,
        ArchiveKind::TarGz => extract_tar_gz(archive_path, staging.path(), max_bytes)?,
    }
    let staged_binary =
        find_installed_runtime_binary(staging.path(), binary_name).ok_or_else(|| {
            AppError::offline_runtime(format!(
                "Runtime binary '{binary_name}' not found in archive"
            ))
        })?;
    let rel_binary = staged_binary
        .strip_prefix(staging.path())
        .map(Path::to_path_buf)
        .map_err(|_| AppError::offline_runtime("Extracted binary escaped staging directory"))?;
    ensure_unix_executable(&staged_binary)?;
    swap_staging_dir(staging.path(), dest_dir)?;
    staging.disarm();
    Ok(dest_dir.join(rel_binary))
}

fn download_redirect_policy() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() > DOWNLOAD_MAX_REDIRECTS {
            return attempt.error("too many redirects");
        }
        let target = attempt.url();
        let prev_was_https = attempt.previous().iter().any(|u| u.scheme() == "https");
        let target_is_https = target.scheme() == "https";
        let target_is_test_loopback_http = cfg!(test)
            && !prev_was_https
            && target.scheme() == "http"
            && crate::util::is_loopback_url(target.as_str());
        if !target_is_https && !target_is_test_loopback_http {
            return attempt.error("blocked insecure redirect");
        }
        attempt.follow()
    })
}

fn download_http_client() -> Result<reqwest::Client> {
    static CLIENT: OnceLock<std::result::Result<reqwest::Client, String>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .connect_timeout(DOWNLOAD_CONNECT_TIMEOUT)
                .read_timeout(DOWNLOAD_READ_TIMEOUT)
                .user_agent(DOWNLOAD_USER_AGENT)
                .redirect(download_redirect_policy())
                .build()
                .map_err(|e| e.to_string())
        })
        .clone()
        .map_err(|e| AppError::internal(format!("Failed to build download HTTP client: {e}")))
}

fn validate_spec_url(raw: &str) -> Result<()> {
    if is_allowlisted_download_url(raw) {
        return Ok(());
    }
    #[cfg(test)]
    if crate::util::is_loopback_url(raw) {
        return Ok(());
    }
    Err(AppError::invalid_input(format!(
        "Download URL is not in the allowlist: '{raw}'"
    )))
}

fn validate_manifest_url(raw: &str) -> Result<()> {
    if !is_allowlisted_download_url(raw) {
        return Err(AppError::invalid_input(format!(
            "Manifest URL is not in the allowlist: '{raw}'"
        )));
    }
    Ok(())
}

fn ensure_single_filename(filename: &str) -> Result<()> {
    let mut parts = Path::new(filename).components();
    let valid = matches!(
        (parts.next(), parts.next()),
        (Some(Component::Normal(_)), None)
    );
    if !valid {
        return Err(AppError::invalid_input(format!(
            "Invalid model filename: '{filename}'"
        )));
    }
    Ok(())
}

fn emit_progress<F>(
    on_progress: &F,
    spec: &DownloadSpec,
    downloaded_bytes: u64,
    total_bytes: u64,
    speed_bps: u64,
    status: &str,
    error: Option<String>,
) where
    F: Fn(OfflineDownloadProgress),
{
    on_progress(OfflineDownloadProgress {
        item_id: spec.item_id.clone(),
        kind: spec.kind.clone(),
        downloaded_bytes,
        total_bytes,
        speed_bps,
        status: status.to_string(),
        error,
    });
}

fn existing_file_len(path: &Path) -> u64 {
    std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)
}

fn parse_content_range_total(headers: &reqwest::header::HeaderMap) -> Option<u64> {
    let value = headers.get(reqwest::header::CONTENT_RANGE)?.to_str().ok()?;
    let total = value.rsplit('/').next()?.trim();
    if total == "*" {
        return None;
    }
    total.parse::<u64>().ok()
}

fn verify_content_range_offset(headers: &reqwest::header::HeaderMap, offset: u64) -> Result<()> {
    let Some(value) = headers
        .get(reqwest::header::CONTENT_RANGE)
        .and_then(|v| v.to_str().ok())
    else {
        return Ok(());
    };
    let expected_prefix = format!("bytes {offset}-");
    if !value.trim().starts_with(&expected_prefix) {
        return Err(AppError::network(format!(
            "Server returned unexpected Content-Range '{value}' for offset {offset}"
        )));
    }
    Ok(())
}

fn open_part_file(part_path: &Path, append: bool) -> Result<File> {
    let mut options = OpenOptions::new();
    options.create(true).write(true);
    if append {
        options.append(true);
    } else {
        options.truncate(true);
    }
    options.open(part_path).map_err(|e| {
        AppError::internal(format!(
            "Failed to open partial download '{}': {e}",
            part_path.display()
        ))
    })
}

fn remove_file_if_exists(path: &Path) {
    let _ = std::fs::remove_file(path);
}

fn resolve_partial_total(expected_size: u64, resp: &reqwest::Response, offset: u64) -> u64 {
    if expected_size > 0 {
        return expected_size;
    }
    parse_content_range_total(resp.headers())
        .unwrap_or_else(|| offset.saturating_add(resp.content_length().unwrap_or(0)))
}

fn prepare_response_start(
    part_path: &Path,
    resp: &reqwest::Response,
    offset: u64,
    expected_size: u64,
    retried_from_zero: bool,
) -> Result<ResponseStart> {
    match resp.status() {
        StatusCode::PARTIAL_CONTENT if offset > 0 => {
            verify_content_range_offset(resp.headers(), offset)?;
            let total_bytes = resolve_partial_total(expected_size, resp, offset);
            let file = open_part_file(part_path, true)?;
            Ok(ResponseStart::Stream {
                file,
                offset,
                total_bytes,
            })
        }
        StatusCode::OK => {
            let total_bytes = if expected_size > 0 {
                expected_size
            } else {
                resp.content_length().unwrap_or(0)
            };
            let file = open_part_file(part_path, false)?;
            Ok(ResponseStart::Stream {
                file,
                offset: 0,
                total_bytes,
            })
        }
        StatusCode::RANGE_NOT_SATISFIABLE if offset == expected_size && expected_size > 0 => {
            Ok(ResponseStart::AlreadyComplete)
        }
        StatusCode::RANGE_NOT_SATISFIABLE if !retried_from_zero => {
            remove_file_if_exists(part_path);
            Ok(ResponseStart::RetryFromZero)
        }
        StatusCode::RANGE_NOT_SATISFIABLE => {
            Err(AppError::network("Download server returned HTTP 416"))
        }
        status => Err(
            AppError::network(format!("Download failed with HTTP {status}"))
                .with_http_status(status.as_u16()),
        ),
    }
}

fn compute_speed_bps(session_bytes: u64, started_at: Instant) -> u64 {
    let elapsed_secs = started_at.elapsed().as_secs_f64();
    if elapsed_secs <= 0.0 {
        return 0;
    }
    (session_bytes as f64 / elapsed_secs) as u64
}

fn fail_with_error<F>(
    on_progress: &F,
    spec: &DownloadSpec,
    downloaded: u64,
    total: u64,
    err: AppError,
) -> AppError
where
    F: Fn(OfflineDownloadProgress),
{
    emit_progress(
        on_progress,
        spec,
        downloaded,
        total,
        0,
        STATUS_ERROR,
        Some(err.message.clone()),
    );
    err
}

fn cancel_download<F>(on_progress: &F, spec: &DownloadSpec, downloaded: u64, total: u64) -> AppError
where
    F: Fn(OfflineDownloadProgress),
{
    emit_progress(
        on_progress,
        spec,
        downloaded,
        total,
        0,
        STATUS_CANCELLED,
        None,
    );
    AppError::cancelled("Download cancelled")
}

/// Tracks progress throttling across streamed chunks for a single download.
struct StreamTracker<'a, F> {
    spec: &'a DownloadSpec,
    initial_offset: u64,
    total_bytes: u64,
    downloaded: u64,
    started_at: Instant,
    last_emit: Option<Instant>,
    on_progress: &'a F,
}

impl<'a, F> StreamTracker<'a, F>
where
    F: Fn(OfflineDownloadProgress),
{
    fn new(
        spec: &'a DownloadSpec,
        initial_offset: u64,
        total_bytes: u64,
        on_progress: &'a F,
    ) -> Self {
        Self {
            spec,
            initial_offset,
            total_bytes,
            downloaded: initial_offset,
            started_at: Instant::now(),
            last_emit: None,
            on_progress,
        }
    }

    fn record_chunk(&mut self, len: usize) {
        self.downloaded = self.downloaded.saturating_add(len as u64);
        if self
            .last_emit
            .is_some_and(|t| t.elapsed() < PROGRESS_INTERVAL)
        {
            return;
        }
        let speed = compute_speed_bps(
            self.downloaded.saturating_sub(self.initial_offset),
            self.started_at,
        );
        emit_progress(
            self.on_progress,
            self.spec,
            self.downloaded,
            self.total_bytes,
            speed,
            STATUS_DOWNLOADING,
            None,
        );
        self.last_emit = Some(Instant::now());
    }

    fn cancel(&self, file: &mut File) -> AppError {
        let _ = file.flush();
        cancel_download(
            self.on_progress,
            self.spec,
            self.downloaded,
            self.total_bytes,
        )
    }

    fn fail(&self, file: &mut File, err: AppError) -> AppError {
        let _ = file.flush();
        fail_with_error(
            self.on_progress,
            self.spec,
            self.downloaded,
            self.total_bytes,
            err,
        )
    }
}

async fn stream_response_to_file<F>(
    resp: &mut reqwest::Response,
    file: &mut File,
    tracker: &mut StreamTracker<'_, F>,
    cancel_flag: &AtomicBool,
) -> Result<u64>
where
    F: Fn(OfflineDownloadProgress),
{
    loop {
        if cancel_flag.load(Ordering::Acquire) {
            return Err(tracker.cancel(file));
        }
        let Some(bytes) = resp.chunk().await.map_err(|e| {
            tracker.fail(
                file,
                AppError::network(format!("Download stream error: {e}")),
            )
        })?
        else {
            break;
        };
        if cancel_flag.load(Ordering::Acquire) {
            return Err(tracker.cancel(file));
        }
        file.write_all(&bytes).map_err(|e| {
            tracker.fail(
                file,
                AppError::internal(format!("Failed writing download chunk: {e}")),
            )
        })?;
        tracker.record_chunk(bytes.len());
    }
    file.flush().map_err(|e| {
        tracker.fail(
            file,
            AppError::internal(format!("Failed to flush downloaded file: {e}")),
        )
    })?;
    Ok(tracker.downloaded)
}

async fn send_download_request<F>(
    client: &reqwest::Client,
    dl_dir: &Path,
    spec: &DownloadSpec,
    offset: u64,
    extra_disk_bytes: u64,
    on_progress: &F,
) -> Result<reqwest::Response>
where
    F: Fn(OfflineDownloadProgress),
{
    let remaining = spec.expected_size_bytes.saturating_sub(offset);
    ensure_disk_space(dl_dir, remaining.saturating_add(extra_disk_bytes))?;
    let mut req = client.get(&spec.url);
    if offset > 0 {
        req = req.header(reqwest::header::RANGE, format!("bytes={offset}-"));
    }
    req.send().await.map_err(|e| {
        fail_with_error(
            on_progress,
            spec,
            offset,
            spec.expected_size_bytes,
            AppError::from(e),
        )
    })
}

async fn download_part_file<F>(
    dl_dir: &Path,
    part_path: &Path,
    spec: &DownloadSpec,
    extra_disk_bytes: u64,
    cancel_flag: &AtomicBool,
    on_progress: &F,
) -> Result<u64>
where
    F: Fn(OfflineDownloadProgress),
{
    let client = download_http_client()?;
    let mut retried_from_zero = false;
    loop {
        let offset = existing_file_len(part_path);
        if cancel_flag.load(Ordering::Acquire) {
            return Err(cancel_download(
                on_progress,
                spec,
                offset,
                spec.expected_size_bytes,
            ));
        }
        let mut resp =
            send_download_request(&client, dl_dir, spec, offset, extra_disk_bytes, on_progress)
                .await?;
        match prepare_response_start(
            part_path,
            &resp,
            offset,
            spec.expected_size_bytes,
            retried_from_zero,
        ) {
            Ok(ResponseStart::Stream {
                mut file,
                offset: start,
                total_bytes,
            }) => {
                let mut tracker = StreamTracker::new(spec, start, total_bytes, on_progress);
                return stream_response_to_file(&mut resp, &mut file, &mut tracker, cancel_flag)
                    .await;
            }
            Ok(ResponseStart::AlreadyComplete) => return Ok(offset),
            Ok(ResponseStart::RetryFromZero) => retried_from_zero = true,
            Err(err) => {
                return Err(fail_with_error(
                    on_progress,
                    spec,
                    offset,
                    spec.expected_size_bytes,
                    err,
                ));
            }
        }
    }
}

async fn verify_part_file<F>(
    part_path: &Path,
    spec: &DownloadSpec,
    size: u64,
    total: u64,
    on_progress: &F,
) -> Result<()>
where
    F: Fn(OfflineDownloadProgress),
{
    emit_progress(on_progress, spec, size, total, 0, STATUS_VERIFYING, None);
    let verify_path = part_path.to_path_buf();
    let expected_sha = spec.expected_sha256.clone();
    let verify_res =
        tokio::task::spawn_blocking(move || verify_file_sha256(&verify_path, &expected_sha))
            .await
            .map_err(|e| AppError::internal(format!("Verification task failed: {e}")))?;
    if let Err(err) = verify_res {
        if err.code == ErrorCode::ChecksumMismatch {
            remove_file_if_exists(part_path);
        }
        return Err(fail_with_error(on_progress, spec, size, total, err));
    }
    Ok(())
}

async fn download_and_verify<F>(
    app_data_dir: &Path,
    spec: &DownloadSpec,
    extra_disk_bytes: u64,
    cancel_flag: &AtomicBool,
    on_progress: &F,
) -> Result<(PathBuf, u64)>
where
    F: Fn(OfflineDownloadProgress),
{
    let dl_dir = downloads_dir(app_data_dir);
    std::fs::create_dir_all(&dl_dir).map_err(|e| {
        AppError::internal(format!(
            "Failed to create downloads directory '{}': {e}",
            dl_dir.display()
        ))
    })?;
    let part_path = part_file_path(app_data_dir, &spec.kind, &spec.item_id);
    let size = download_part_file(
        &dl_dir,
        &part_path,
        spec,
        extra_disk_bytes,
        cancel_flag,
        on_progress,
    )
    .await?;
    let total = spec.expected_size_bytes.max(size);
    verify_part_file(&part_path, spec, size, total, on_progress).await?;
    Ok((part_path, size))
}

fn is_cross_device_error(err: &std::io::Error) -> bool {
    #[cfg(windows)]
    const CROSS_DEVICE_CODE: i32 = 17;
    #[cfg(unix)]
    const CROSS_DEVICE_CODE: i32 = libc::EXDEV;
    #[cfg(any(windows, unix))]
    {
        err.raw_os_error() == Some(CROSS_DEVICE_CODE)
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = err;
        false
    }
}

fn copy_replace_and_remove(src: &Path, dest: &Path) -> std::io::Result<()> {
    let temp = unique_sibling_path(parent_or_dot(dest), dest, "tmp");
    let copy_res = (|| {
        std::fs::copy(src, &temp)?;
        let file = File::open(&temp)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&temp, dest)?;
        Ok(())
    })();
    if copy_res.is_err() {
        remove_file_if_exists(&temp);
        return copy_res;
    }
    let _ = std::fs::remove_file(src);
    Ok(())
}

fn move_file_replacing(src: &Path, dest: &Path) -> Result<()> {
    if dest.exists() {
        std::fs::remove_file(dest).map_err(|e| {
            AppError::internal(format!(
                "Failed to remove existing file '{}': {e}",
                dest.display()
            ))
        })?;
    }
    match std::fs::rename(src, dest) {
        Ok(()) => Ok(()),
        Err(err) if is_cross_device_error(&err) => {
            copy_replace_and_remove(src, dest).map_err(|e| {
                AppError::internal(format!(
                    "Failed to install file '{}' via copy fallback: {e}",
                    dest.display()
                ))
            })
        }
        Err(err) => Err(AppError::internal(format!(
            "Failed to install file '{}': {err}",
            dest.display()
        ))),
    }
}

pub async fn install_model_from_spec<F>(
    app_data_dir: &Path,
    spec: &DownloadSpec,
    filename: &str,
    download_state: &OfflineDownloadState,
    on_progress: F,
) -> Result<PathBuf>
where
    F: Fn(OfflineDownloadProgress) + Send + Sync,
{
    let guard = download_state.try_acquire()?;
    validate_spec_url(&spec.url)?;
    ensure_single_filename(filename)?;
    let cancel_flag = guard.cancel_flag();
    let (part_path, size) =
        download_and_verify(app_data_dir, spec, 0, &cancel_flag, &on_progress).await?;
    let total = spec.expected_size_bytes.max(size);
    let dest_dir = models_dir(app_data_dir);
    let dest_path = model_file_path(app_data_dir, filename);
    let install_res = (|| -> Result<()> {
        std::fs::create_dir_all(&dest_dir).map_err(|e| {
            AppError::internal(format!(
                "Failed to create models directory '{}': {e}",
                dest_dir.display()
            ))
        })?;
        move_file_replacing(&part_path, &dest_path)
    })();
    if let Err(err) = install_res {
        return Err(fail_with_error(&on_progress, spec, size, total, err));
    }
    emit_progress(&on_progress, spec, size, total, 0, STATUS_DONE, None);
    Ok(dest_path)
}

struct RuntimeExtractRequest<'a> {
    part_path: &'a Path,
    dest_dir: PathBuf,
    archive_kind: ArchiveKind,
    binary_name: &'a str,
    master_key: &'a [u8; 32],
    size: u64,
}

async fn extract_and_seal_runtime<F>(
    req: RuntimeExtractRequest<'_>,
    spec: &DownloadSpec,
    on_progress: &F,
) -> Result<InstalledRuntime>
where
    F: Fn(OfflineDownloadProgress),
{
    let total = spec.expected_size_bytes.max(req.size);
    emit_progress(
        on_progress,
        spec,
        req.size,
        total,
        0,
        STATUS_EXTRACTING,
        None,
    );
    let archive_for_task = req.part_path.to_path_buf();
    let dest_for_task = req.dest_dir.clone();
    let binary_for_task = req.binary_name.to_string();
    let archive_kind = req.archive_kind;
    let extracted_bin = tokio::task::spawn_blocking(move || {
        extract_runtime_archive(
            &archive_for_task,
            archive_kind,
            &dest_for_task,
            &binary_for_task,
            total,
        )
    })
    .await
    .map_err(|e| AppError::internal(format!("Extraction task failed: {e}")))
    .and_then(|r| r)
    .map_err(|err| fail_with_error(on_progress, spec, req.size, total, err))?;
    remove_file_if_exists(req.part_path);
    let (clean_path, binary_token) = seal_runtime_binary(&extracted_bin, req.master_key)
        .map_err(|err| fail_with_error(on_progress, spec, req.size, total, err))?;
    emit_progress(on_progress, spec, req.size, total, 0, STATUS_DONE, None);
    Ok(InstalledRuntime {
        runtime_dir: req.dest_dir,
        binary_path: PathBuf::from(clean_path),
        binary_token,
    })
}

pub async fn install_runtime_from_spec<F>(
    app_data_dir: &Path,
    spec: &DownloadSpec,
    archive_kind: ArchiveKind,
    binary_name: &str,
    master_key: &[u8; 32],
    download_state: &OfflineDownloadState,
    on_progress: F,
) -> Result<InstalledRuntime>
where
    F: Fn(OfflineDownloadProgress) + Send + Sync,
{
    let guard = download_state.try_acquire()?;
    validate_spec_url(&spec.url)?;
    let cancel_flag = guard.cancel_flag();
    let extra_disk = spec.expected_size_bytes.saturating_mul(2);
    let (part_path, size) =
        download_and_verify(app_data_dir, spec, extra_disk, &cancel_flag, &on_progress).await?;
    let req = RuntimeExtractRequest {
        part_path: &part_path,
        dest_dir: runtime_dir(app_data_dir, &spec.item_id),
        archive_kind,
        binary_name,
        master_key,
        size,
    };
    extract_and_seal_runtime(req, spec, &on_progress).await
}

pub async fn download_model<F>(
    app_data_dir: &Path,
    manifest: &OfflineModelManifest,
    download_state: &OfflineDownloadState,
    on_progress: F,
) -> Result<PathBuf>
where
    F: Fn(OfflineDownloadProgress) + Send + Sync,
{
    validate_manifest_url(manifest.url)?;
    let spec = DownloadSpec {
        item_id: manifest.id.to_string(),
        kind: KIND_MODEL.to_string(),
        url: manifest.url.to_string(),
        expected_sha256: manifest.sha256.to_string(),
        expected_size_bytes: manifest.size_bytes,
    };
    install_model_from_spec(
        app_data_dir,
        &spec,
        manifest.filename,
        download_state,
        on_progress,
    )
    .await
}

pub async fn download_runtime<F>(
    app_data_dir: &Path,
    manifest: &OfflineRuntimeManifest,
    master_key: &[u8; 32],
    download_state: &OfflineDownloadState,
    on_progress: F,
) -> Result<InstalledRuntime>
where
    F: Fn(OfflineDownloadProgress) + Send + Sync,
{
    validate_manifest_url(manifest.url)?;
    let spec = DownloadSpec {
        item_id: manifest.id.to_string(),
        kind: KIND_RUNTIME.to_string(),
        url: manifest.url.to_string(),
        expected_sha256: manifest.sha256.to_string(),
        expected_size_bytes: manifest.size_bytes,
    };
    install_runtime_from_spec(
        app_data_dir,
        &spec,
        manifest.archive_kind,
        manifest.binary_name,
        master_key,
        download_state,
        on_progress,
    )
    .await
}
