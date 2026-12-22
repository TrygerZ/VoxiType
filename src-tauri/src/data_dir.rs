//! Resolves the application data directory from the default-directory marker.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::{AppError, Result};

/// Free space required before a directory may become the data directory.
/// Only the Windows probe enforces it; other platforms skip the check.
#[cfg(windows)]
const MIN_FREE_SPACE_BYTES: u64 = 50 * 1024 * 1024;

/// Marker filename stored in the default application data directory.
pub const DATA_DIR_MARKER_FILE: &str = "data_dir.txt";

/// Failure diagnostic filename stored in the default application data directory.
pub const DATA_DIR_ERROR_FILE: &str = "data_dir_error.txt";

/// Data directory status exposed to IPC clients.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DataDirectoryStatus {
    pub active: String,
    pub default: String,
    pub pending: Option<String>,
    pub last_error: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
struct DataDirMarker {
    current: PathBuf,
    #[serde(default)]
    pending: Option<PathBuf>,
}

/// Reads the last recorded data directory failure diagnostic if present.
pub fn read_error(default_dir: &Path) -> Option<String> {
    let error_path = default_dir.join(DATA_DIR_ERROR_FILE);
    std::fs::read_to_string(error_path)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Records a data directory failure diagnostic message.
pub fn record_error(default_dir: &Path, message: &str) {
    let error_path = default_dir.join(DATA_DIR_ERROR_FILE);
    let _ = crate::util::write_atomic(&error_path, message.as_bytes());
}

/// Clears any recorded data directory failure diagnostic.
pub fn clear_error(default_dir: &Path) {
    let _ = std::fs::remove_file(default_dir.join(DATA_DIR_ERROR_FILE));
}

/// Reads any pending target directory awaiting restart from the marker.
pub fn read_pending(default_dir: &Path) -> Option<String> {
    let marker_path = default_dir.join(DATA_DIR_MARKER_FILE);
    let contents = std::fs::read_to_string(marker_path).ok()?;
    let marker = serde_json::from_str::<DataDirMarker>(&contents).ok()?;
    marker.pending.map(|p| p.to_string_lossy().into_owned())
}

/// Returns the current data directory status for frontend consumption.
pub fn get_status(default_dir: &Path, active_dir: &Path) -> DataDirectoryStatus {
    let pending = read_pending(default_dir).filter(|p| Path::new(p) != active_dir);
    let last_error = read_error(default_dir);
    DataDirectoryStatus {
        active: active_dir.to_string_lossy().into_owned(),
        default: default_dir.to_string_lossy().into_owned(),
        pending,
        last_error,
    }
}

/// Formats an error log message when custom data directory initialization,
/// resolution, or migration fails and falls back to another directory.
///
/// Ensures both the failed path and the fallback path are logged, and explicitly
/// warns that settings and history may appear empty.
pub fn fallback_error_message(
    failed_path: &Path,
    fallback_path: &Path,
    error: &dyn std::fmt::Display,
) -> String {
    format!(
        "Data directory failure for '{}': {error}; falling back to '{}'. Settings and history may appear empty.",
        failed_path.display(),
        fallback_path.display()
    )
}

/// Resolves a valid custom data directory, falling back to `default_dir`.
pub fn resolve_app_data_dir(default_dir: PathBuf) -> PathBuf {
    resolve_app_data_dir_checked(default_dir).0
}

/// Resolves a valid custom data directory, returning whether fallback occurred.
pub fn resolve_app_data_dir_checked(default_dir: PathBuf) -> (PathBuf, bool) {
    match resolve_custom_dir(&default_dir) {
        Ok(Some(custom_dir)) => (custom_dir, false),
        Ok(None) => (default_dir, false),
        Err(error) => {
            let marker_path = default_dir.join(DATA_DIR_MARKER_FILE);
            let failed_target =
                read_marker_target(&marker_path).unwrap_or_else(|| marker_path.clone());
            let message = fallback_error_message(&failed_target, &default_dir, &error);
            tracing::error!("{message}");
            record_error(&default_dir, &message);
            let _ = std::fs::remove_file(&marker_path);
            (default_dir, true)
        }
    }
}

fn read_marker_target(marker_path: &Path) -> Option<PathBuf> {
    let contents = std::fs::read_to_string(marker_path).ok()?;
    if let Ok(marker) = serde_json::from_str::<DataDirMarker>(&contents) {
        return marker.pending.or(Some(marker.current));
    }
    let trimmed = contents.trim();
    if !trimmed.is_empty() {
        return Some(PathBuf::from(trimmed));
    }
    None
}

/// Resolve the directory to copy existing data from when switching to `target_dir`.
///
/// The source is the directory that was active before the switch, recorded as
/// `current` in the marker. For a pending marker `current` is the previous
/// active directory; for a graduated marker (the steady state after a
/// successful switch) `current` is the custom directory itself, so a
/// re-migration is a no-op rather than copying from a bogus path.
pub fn migration_source(default_dir: &Path, target_dir: &Path) -> PathBuf {
    if target_dir == default_dir {
        return default_dir.to_path_buf();
    }
    match std::fs::read_to_string(default_dir.join(DATA_DIR_MARKER_FILE)) {
        Ok(contents) => parse_marker_source(&contents).unwrap_or_else(|| default_dir.to_path_buf()),
        Err(_) => default_dir.to_path_buf(),
    }
}

/// Extract the source directory from marker contents.
///
/// A JSON marker (pending or graduated) yields its `current` path. A plain-text
/// legacy marker yields the trimmed path. Only when JSON parsing fails is the
/// raw text treated as a path, so a JSON marker is never mistaken for one.
fn parse_marker_source(contents: &str) -> Option<PathBuf> {
    if let Ok(marker) = serde_json::from_str::<DataDirMarker>(contents) {
        return Some(marker.current);
    }
    let trimmed = contents.trim();
    (!trimmed.is_empty()).then(|| PathBuf::from(trimmed))
}

/// Completes the first-use copy into a marker-selected directory.
///
/// A failed copy removes the marker and returns the legacy directory. Critical
/// files use temp-file + rename and content verification; logs are best effort.
pub fn migrate_data_if_needed(default_dir: &Path, target_dir: &Path) -> PathBuf {
    if default_dir == target_dir {
        return target_dir.to_path_buf();
    }

    match migrate_data(default_dir, target_dir) {
        Ok(()) => target_dir.to_path_buf(),
        Err(error) => {
            let message = fallback_error_message(target_dir, default_dir, &error);
            tracing::error!("{message}");
            record_error(default_dir, &message);
            let _ = std::fs::remove_file(default_dir.join(DATA_DIR_MARKER_FILE));
            default_dir.to_path_buf()
        }
    }
}

pub(crate) fn graduate_marker(default_dir: &Path, target_dir: &Path) -> Result<()> {
    let marker_path = default_dir.join(DATA_DIR_MARKER_FILE);
    let contents = std::fs::read_to_string(&marker_path).map_err(|error| {
        AppError::data_directory(format!("failed to read data directory marker: {error}"))
    })?;
    serde_json::from_str::<DataDirMarker>(&contents).map_err(|error| {
        AppError::data_directory(format!("failed to parse data directory marker: {error}"))
    })?;
    let marker = DataDirMarker {
        current: target_dir.to_path_buf(),
        pending: None,
    };
    crate::util::write_atomic(&marker_path, &serde_json::to_vec(&marker)?).map_err(|error| {
        AppError::data_directory(format!("failed to graduate data directory marker: {error}"))
    })?;
    Ok(())
}

/// Completes startup data directory processing: graduates marker if needed and
/// clears stale failure diagnostics on healthy startup.
pub fn finish_startup(default_dir: &Path, active_dir: &Path, fallback_occurred: bool) {
    if active_dir != default_dir {
        if let Err(error) = graduate_marker(default_dir, active_dir) {
            tracing::warn!("Failed to graduate data directory marker: {error}");
            return;
        }
    }
    if !fallback_occurred {
        clear_error(default_dir);
    }
}

fn sidecar_path(db_path: &Path, suffix: &str) -> PathBuf {
    let mut file_name = db_path.file_name().unwrap_or_default().to_os_string();
    file_name.push(suffix);
    db_path.with_file_name(file_name)
}

fn remove_target_db_and_sidecars(target_db: &Path) {
    let _ = std::fs::remove_file(target_db);
    let _ = std::fs::remove_file(sidecar_path(target_db, "-wal"));
    let _ = std::fs::remove_file(sidecar_path(target_db, "-shm"));
}

fn checkpoint_source_wal(source_db: &Path) -> Result<()> {
    // Only checkpoint valid SQLite databases (header is at least 100 bytes).
    let Ok(meta) = std::fs::metadata(source_db) else {
        return Ok(());
    };
    if meta.len() < 100 {
        return Ok(());
    }
    let conn = match rusqlite::Connection::open_with_flags(
        source_db,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
    ) {
        Ok(c) => c,
        Err(err) => {
            tracing::warn!("Could not open source DB for WAL checkpoint: {err}");
            return Ok(());
        }
    };
    if let Err(err) = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);") {
        tracing::warn!("Failed to checkpoint source WAL: {err}");
    }
    Ok(())
}

fn copy_database_files(
    source_db: &Path,
    target_db: &Path,
    source_key: &Path,
    target_key: &Path,
) -> Result<()> {
    copy_verified(source_db, target_db)?;
    let copy_sidecars_and_key = || -> Result<()> {
        let source_wal = sidecar_path(source_db, "-wal");
        if source_wal.is_file() {
            copy_verified(&source_wal, &sidecar_path(target_db, "-wal"))?;
        }
        let source_shm = sidecar_path(source_db, "-shm");
        if source_shm.is_file() {
            copy_verified(&source_shm, &sidecar_path(target_db, "-shm"))?;
        }
        // The key is copied only when present: a deleted key file (or a DB
        // restored from backup) must not strand the database in the default
        // directory.
        if source_key.is_file() {
            copy_verified(source_key, target_key)?;
            // A legitimate pre-DPAPI install may still hold a raw key. Re-wrap it
            // at the custom destination so migration keeps working; the load-time
            // gate rejects a raw key left in a custom directory (M-4).
            crate::crypto::rewrap_legacy_key_if_raw(target_key)?;
        }
        Ok(())
    };
    if let Err(error) = copy_sidecars_and_key() {
        remove_target_db_and_sidecars(target_db);
        let _ = std::fs::remove_file(target_key);
        return Err(error);
    }
    Ok(())
}

fn migrate_data(default_dir: &Path, target_dir: &Path) -> Result<()> {
    let source_db = default_dir.join("data").join("voxitype.db");
    let target_db = target_dir.join("data").join("voxitype.db");
    let source_key = default_dir.join("master.key");
    let target_key = target_dir.join("master.key");

    if target_db.exists() {
        if !is_valid_sqlite_file(&target_db) {
            return Err(AppError::data_directory("target database is invalid"));
        }
        // A valid target DB with no key means a prior copy attempt was interrupted
        // before the key (or ran without one). Recover whenever the source still
        // holds a DB to copy; never delete a target that is the only copy.
        if !target_key.is_file() && source_db.is_file() {
            tracing::info!(
                "Recovering interrupted data migration by removing target database without master.key"
            );
            remove_target_db_and_sidecars(&target_db);
        } else {
            tracing::info!("Data migration skipped; target database already exists");
            return Ok(());
        }
    }
    // The DB migrates independently of the key: a deleted key file (or a DB
    // restored from backup) must not strand the database in the default dir.
    if !source_db.is_file() {
        tracing::info!(
            "No existing application data to migrate; target will initialize on first use"
        );
        return Ok(());
    }
    if target_key.exists() {
        // Remove an interrupted prior attempt; the marker still points here.
        std::fs::remove_file(&target_key)?;
    }

    checkpoint_source_wal(&source_db)?;

    // Stage heavy offline assets before committing voxitype.db and master.key so
    // an ENOSPC or I/O error leaves target_dir untouched for a clean retry.
    let staged_offline = stage_offline_assets(default_dir, target_dir)?;

    if let Err(error) = commit_migrated_files(
        &source_db,
        &target_db,
        &source_key,
        &target_key,
        target_dir,
        staged_offline.as_deref(),
    ) {
        if let Some(staging) = staged_offline.as_deref() {
            let _ = std::fs::remove_dir_all(staging);
        }
        return Err(error);
    }
    if !source_key.is_file() {
        tracing::warn!(
            "Migrated database without a master.key; API keys stored in it will not decrypt at {} and must be re-entered",
            target_dir.display()
        );
    }
    copy_logs_best_effort(default_dir, target_dir);
    tracing::info!("Migrated application data to {}", target_dir.display());
    Ok(())
}

fn commit_migrated_files(
    source_db: &Path,
    target_db: &Path,
    source_key: &Path,
    target_key: &Path,
    target_dir: &Path,
    staged_offline: Option<&Path>,
) -> Result<()> {
    std::fs::create_dir_all(
        target_db
            .parent()
            .ok_or_else(|| AppError::data_directory("target database has no parent directory"))?,
    )?;
    copy_database_files(source_db, target_db, source_key, target_key)?;
    if let Some(staging) = staged_offline {
        let had_target_offline = target_dir.join("offline").exists();
        if let Err(error) = promote_staged_offline(staging, target_dir) {
            if !had_target_offline {
                let _ = std::fs::remove_dir_all(target_dir.join("offline"));
            }
            remove_target_db_and_sidecars(target_db);
            let _ = std::fs::remove_file(target_key);
            return Err(error);
        }
    }
    Ok(())
}

fn copy_verified(source: &Path, destination: &Path) -> Result<()> {
    let temporary = destination.with_extension(format!("tmp-{}", std::process::id()));
    let result = (|| {
        std::fs::copy(source, &temporary)?;
        let source_meta = std::fs::metadata(source)?;
        let destination_meta = std::fs::metadata(&temporary)?;
        if source_meta.len() != destination_meta.len()
            || hash_file(source)? != hash_file(&temporary)?
        {
            return Err(AppError::data_directory(format!(
                "copy verification failed for {}",
                source.display()
            )));
        }
        std::fs::rename(&temporary, destination)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result
}

fn hash_file(path: &Path) -> std::io::Result<[u8; 32]> {
    let bytes = std::fs::read(path)?;
    Ok(Sha256::digest(bytes).into())
}

fn is_valid_sqlite_file(path: &Path) -> bool {
    let Ok(bytes) = std::fs::read(path) else {
        return false;
    };
    bytes.len() >= 16 && &bytes[..16] == b"SQLite format 3\0"
}

fn copy_logs_best_effort(source_dir: &Path, target_dir: &Path) {
    let source = source_dir.join("logs");
    let target = target_dir.join("logs");
    let Ok(entries) = std::fs::read_dir(source) else {
        return;
    };
    if let Err(error) = std::fs::create_dir_all(&target) {
        tracing::warn!("Log migration skipped: {error}");
        return;
    }
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() {
            let destination = target.join(entry.file_name());
            if let Err(error) = std::fs::copy(path, destination) {
                tracing::warn!("Log migration failed: {error}");
            }
        }
    }
}

/// Copy `offline/runtimes/` and `offline/models/` into a staging directory inside
/// `target_dir`, skipping transient `offline/downloads/`. Cleaned up on error.
fn stage_offline_assets(source_dir: &Path, target_dir: &Path) -> Result<Option<PathBuf>> {
    let source_offline = source_dir.join("offline");
    let has_assets = source_offline.is_dir()
        && ["runtimes", "models"]
            .iter()
            .any(|subdir| source_offline.join(subdir).is_dir());
    if !has_assets {
        return Ok(None);
    }
    let staging = target_dir.join(format!("offline.tmp-{}", std::process::id()));
    if staging.exists() {
        std::fs::remove_dir_all(&staging)?;
    }
    let copy_result = (|| -> Result<()> {
        for subdir in ["runtimes", "models"] {
            let src = source_offline.join(subdir);
            if src.is_dir() {
                copy_dir_recursive(&src, &staging.join(subdir))?;
            }
        }
        Ok(())
    })();
    if let Err(error) = copy_result {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(error);
    }
    Ok(Some(staging))
}

fn promote_staged_offline(staging: &Path, target_dir: &Path) -> Result<()> {
    let target_offline = target_dir.join("offline");
    if !target_offline.exists() {
        return std::fs::rename(staging, &target_offline).map_err(|e| {
            AppError::data_directory(format!(
                "failed to finalize offline assets at '{}': {e}",
                target_offline.display()
            ))
        });
    }
    if !target_offline.is_dir() {
        return Err(AppError::data_directory(format!(
            "cannot migrate offline assets: '{}' exists and is not a directory",
            target_offline.display()
        )));
    }
    for subdir in ["runtimes", "models"] {
        let staged_sub = staging.join(subdir);
        if !staged_sub.is_dir() {
            continue;
        }
        let target_sub = target_offline.join(subdir);
        if target_sub.exists() {
            std::fs::remove_dir_all(&target_sub)?;
        }
        std::fs::rename(&staged_sub, &target_sub)?;
    }
    let _ = std::fs::remove_dir_all(staging);
    Ok(())
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<()> {
    std::fs::create_dir_all(dst).map_err(|e| {
        AppError::data_directory(format!(
            "failed to create directory '{}' during migration: {e}",
            dst.display()
        ))
    })?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let src_path = entry.path();
        let dst_path = dst.join(entry.file_name());
        if file_type.is_dir() {
            copy_dir_recursive(&src_path, &dst_path)?;
        } else if file_type.is_file() {
            std::fs::copy(&src_path, &dst_path)?;
            let perms = std::fs::metadata(&src_path)?.permissions();
            let _ = std::fs::set_permissions(&dst_path, perms);
        } else if file_type.is_symlink() {
            copy_safe_relative_symlink(&src_path, &dst_path)?;
        }
    }
    Ok(())
}

#[cfg(unix)]
fn copy_safe_relative_symlink(src_path: &Path, dst_path: &Path) -> Result<()> {
    use std::path::Component;
    let target = std::fs::read_link(src_path)?;
    let is_safe = target.is_relative()
        && target
            .components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
    if !is_safe {
        tracing::warn!(
            "Skipping unsafe symlink '{}' during offline asset migration",
            src_path.display()
        );
        return Ok(());
    }
    if let Ok(meta) = std::fs::symlink_metadata(dst_path) {
        if meta.file_type().is_symlink() || meta.is_file() {
            let _ = std::fs::remove_file(dst_path);
        }
    }
    std::os::unix::fs::symlink(&target, dst_path).map_err(|e| {
        AppError::data_directory(format!(
            "failed to recreate symlink '{}' during migration: {e}",
            dst_path.display()
        ))
    })
}

#[cfg(not(unix))]
fn copy_safe_relative_symlink(src_path: &Path, _dst_path: &Path) -> Result<()> {
    tracing::warn!(
        "Skipping symlink '{}' during offline asset migration on non-Unix platform",
        src_path.display()
    );
    Ok(())
}

fn resolve_custom_dir(default_dir: &Path) -> Result<Option<PathBuf>> {
    let marker_path = default_dir.join(DATA_DIR_MARKER_FILE);
    let marker = match std::fs::read_to_string(&marker_path) {
        Ok(marker) => marker,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(AppError::internal(format!(
                "failed to read {}: {error}",
                marker_path.display()
            )))
        }
    };

    let target = match serde_json::from_str::<DataDirMarker>(&marker) {
        Ok(marker) => match marker.pending {
            Some(pending) => Some(pending),
            None if marker.current != default_dir => Some(marker.current),
            None => None,
        },
        Err(_) => {
            let path = PathBuf::from(marker.trim());
            (path != default_dir).then_some(path)
        }
    };
    let Some(custom_dir) = target else {
        return Ok(None);
    };
    if !custom_dir.is_absolute() {
        return Err(AppError::internal(
            "data directory marker must contain an absolute path",
        ));
    }

    validate_data_dir(&custom_dir)?;
    // Custom directories are shared-location candidates; the default app-data
    // directory is trusted and skips the ACL check so a misconfigured profile
    // ACL cannot brick startup.
    crate::data_dir_acl::validate_custom_dir_acl(&custom_dir)?;
    Ok(Some(custom_dir))
}

pub(crate) fn write_marker(default_dir: &Path, current: &Path, pending: &Path) -> Result<()> {
    validate_data_dir(pending)?;
    crate::data_dir_acl::validate_custom_dir_acl(pending)?;
    let marker = DataDirMarker {
        current: current.to_path_buf(),
        pending: Some(pending.to_path_buf()),
    };
    let marker_path = default_dir.join(DATA_DIR_MARKER_FILE);
    let bytes = serde_json::to_vec(&marker)?;
    crate::util::write_atomic(&marker_path, &bytes).map_err(|error| {
        AppError::data_directory(format!("failed to write data directory marker: {error}"))
    })
}

pub(crate) fn validate_data_dir(path: &Path) -> Result<()> {
    if !path.is_absolute() {
        return Err(AppError::data_directory(
            "data directory must be an absolute path",
        ));
    }
    if is_network_path(path) {
        return Err(AppError::data_directory("network drives are not supported"));
    }
    if path.exists() {
        if !path.is_dir() {
            return Err(AppError::data_directory(format!(
                "data directory target is not a directory: {}",
                path.display()
            )));
        }
    } else {
        std::fs::create_dir_all(path).map_err(|error| {
            AppError::data_directory(format!("failed to create data directory target: {error}"))
        })?;
    }

    let probe_path = path.join(format!(".voxitype-write-probe-{}", std::process::id()));
    std::fs::write(&probe_path, []).map_err(|error| {
        AppError::data_directory(format!("data directory target is not writable: {error}"))
    })?;
    std::fs::remove_file(&probe_path).map_err(|error| {
        AppError::data_directory(format!(
            "failed to remove data directory write probe: {error}"
        ))
    })?;
    ensure_free_space(path)
}

#[cfg(windows)]
fn is_network_path(path: &Path) -> bool {
    if path.to_string_lossy().starts_with(r"\\") {
        return true;
    }
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Storage::FileSystem::GetDriveTypeW;
    use windows::Win32::System::WindowsProgramming::{DRIVE_REMOTE, DRIVE_REMOVABLE};
    let value = path.as_os_str().encode_wide().collect::<Vec<_>>();
    if value.get(1) != Some(&(':' as u16)) {
        return false;
    }
    let mut root = value[..value.len().min(3)].to_vec();
    root.push(0);
    let drive_type = unsafe { GetDriveTypeW(windows::core::PCWSTR(root.as_ptr())) };
    drive_type == DRIVE_REMOTE || drive_type == DRIVE_REMOVABLE
}

#[cfg(not(windows))]
fn is_network_path(path: &Path) -> bool {
    path.to_string_lossy().starts_with(r"\\")
}

#[cfg(windows)]
fn ensure_free_space(path: &Path) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    wide.push(0);
    let mut free = 0u64;
    let result = unsafe {
        GetDiskFreeSpaceExW(
            windows::core::PCWSTR(wide.as_ptr()),
            None,
            None,
            Some(&mut free),
        )
    };
    if result.is_err() {
        return Err(AppError::data_directory(
            "unable to determine free disk space",
        ));
    }
    (free >= MIN_FREE_SPACE_BYTES)
        .then_some(())
        .ok_or_else(|| AppError::data_directory("at least 50 MB free space is required"))
}

#[cfg(not(windows))]
fn ensure_free_space(_path: &Path) -> Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn fallback_error_message_contains_both_paths_and_warning() {
        let failed = Path::new("D:\\custom\\path");
        let fallback = Path::new("C:\\Users\\default\\path");
        let message = fallback_error_message(failed, fallback, &"permission denied");
        assert!(message.contains("D:\\custom\\path"));
        assert!(message.contains("C:\\Users\\default\\path"));
        assert!(message.contains("Settings and history may appear empty"));
    }

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            // Tests run in parallel and the clock alone can repeat a value on
            // coarse-resolution platforms, which would let two tests share a
            // directory and delete it under each other.
            static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let id = NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or_default();
            let path = std::env::temp_dir().join(format!(
                "voxitype-data-dir-{}-{nonce}-{id}",
                std::process::id()
            ));
            std::fs::create_dir_all(&path).expect("test temp directory should be creatable");
            restrict_to_current_user(&path);
            Self(path)
        }
    }

    /// Custom directories used in tests must satisfy the H-2 ACL check. Some
    /// environments (CI containers, shared temp roots) inherit a DACL that
    /// grants write to a group, so pin the test directory to the current user.
    /// Best effort: on non-Windows, or when ACL editing is refused, the base
    /// ACL is left as-is.
    #[cfg(windows)]
    fn restrict_to_current_user(path: &Path) {
        let Ok(sid) = crate::data_dir_acl::current_user_sid_string() else {
            return;
        };
        let _ = std::process::Command::new("icacls")
            .arg(path)
            .arg("/inheritance:r")
            .arg("/grant:r")
            .arg(format!("*{sid}:(OI)(CI)F"))
            .status();
    }

    #[cfg(not(windows))]
    fn restrict_to_current_user(_path: &Path) {}

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn marker_absent_uses_default() {
        let default_dir = TempDir::new();
        assert_eq!(resolve_app_data_dir(default_dir.0.clone()), default_dir.0);
    }

    #[test]
    fn valid_marker_uses_custom_directory() {
        let default_dir = TempDir::new();
        let custom_dir = default_dir.0.join("custom");
        std::fs::write(
            default_dir.0.join(DATA_DIR_MARKER_FILE),
            custom_dir.to_string_lossy().as_bytes(),
        )
        .expect("test marker should be writable");

        assert_eq!(resolve_app_data_dir(default_dir.0.clone()), custom_dir);
    }

    #[test]
    fn invalid_marker_content_uses_default() {
        let default_dir = TempDir::new();
        std::fs::write(default_dir.0.join(DATA_DIR_MARKER_FILE), "relative/path")
            .expect("test marker should be writable");

        assert_eq!(resolve_app_data_dir(default_dir.0.clone()), default_dir.0);
    }

    #[test]
    fn unwritable_target_uses_default() {
        let default_dir = TempDir::new();
        let target_file = default_dir.0.join("not-a-directory");
        std::fs::write(&target_file, []).expect("test target should be writable");
        std::fs::write(
            default_dir.0.join(DATA_DIR_MARKER_FILE),
            target_file.to_string_lossy().as_bytes(),
        )
        .expect("test marker should be writable");

        assert_eq!(resolve_app_data_dir(default_dir.0.clone()), default_dir.0);
    }

    #[test]
    fn rejects_relative_and_network_paths() {
        assert!(validate_data_dir(Path::new("relative")).is_err());
        assert!(validate_data_dir(Path::new(r"\\server\share")).is_err());
    }

    #[test]
    fn marker_write_read_roundtrip() {
        let default_dir = TempDir::new();
        let target = TempDir::new();
        write_marker(&default_dir.0, &default_dir.0, &target.0).expect("marker should be writable");
        assert_eq!(resolve_app_data_dir(default_dir.0.clone()), target.0);
    }

    #[test]
    fn atomic_write_marker_produces_valid_marker() {
        let default_dir = TempDir::new();
        let target = TempDir::new();
        write_marker(&default_dir.0, &default_dir.0, &target.0).expect("marker should be writable");

        let marker_file = default_dir.0.join(DATA_DIR_MARKER_FILE);
        assert!(marker_file.exists());
        let contents = std::fs::read_to_string(&marker_file).expect("marker should be readable");
        let parsed: serde_json::Value =
            serde_json::from_str(&contents).expect("marker should be valid json");
        assert_eq!(parsed["current"], default_dir.0.to_string_lossy().as_ref());
        assert_eq!(parsed["pending"], target.0.to_string_lossy().as_ref());

        let entries = std::fs::read_dir(&default_dir.0).unwrap();
        let tmp_files: Vec<_> = entries
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp-"))
            .collect();
        assert!(
            tmp_files.is_empty(),
            "temporary marker files should be cleaned up"
        );
    }

    #[test]
    fn pending_resolve_roundtrip_and_status() {
        let default_dir = TempDir::new();
        let target = TempDir::new();
        write_marker(&default_dir.0, &default_dir.0, &target.0).expect("marker should be writable");

        assert_eq!(
            read_pending(&default_dir.0),
            Some(target.0.to_string_lossy().into_owned())
        );
        let status = get_status(&default_dir.0, &default_dir.0);
        assert_eq!(status.active, default_dir.0.to_string_lossy());
        assert_eq!(status.default, default_dir.0.to_string_lossy());
        assert_eq!(
            status.pending,
            Some(target.0.to_string_lossy().into_owned())
        );
        assert_eq!(status.last_error, None);

        assert_eq!(resolve_app_data_dir(default_dir.0.clone()), target.0);
    }

    #[test]
    fn invalid_target_records_diagnostic_and_falls_back() {
        let default_dir = TempDir::new();
        let invalid_target = default_dir.0.join("not-a-directory");
        std::fs::write(&invalid_target, []).unwrap();
        std::fs::write(
            default_dir.0.join(DATA_DIR_MARKER_FILE),
            invalid_target.to_string_lossy().as_bytes(),
        )
        .unwrap();

        let resolved = resolve_app_data_dir(default_dir.0.clone());
        assert_eq!(resolved, default_dir.0);
        assert!(!default_dir.0.join(DATA_DIR_MARKER_FILE).exists());

        let err = read_error(&default_dir.0);
        assert!(err.is_some(), "diagnostic error should be recorded");
        let msg = err.unwrap();
        assert!(msg.contains("not-a-directory"));
        assert!(msg.contains("Settings and history may appear empty"));

        let status = get_status(&default_dir.0, &default_dir.0);
        assert_eq!(status.active, default_dir.0.to_string_lossy());
        assert_eq!(status.last_error, Some(msg));
    }

    #[test]
    fn pending_marker_graduates_to_stable_marker() {
        let default_dir = TempDir::new();
        let target = TempDir::new();
        write_marker(&default_dir.0, &default_dir.0, &target.0).expect("marker should be writable");

        graduate_marker(&default_dir.0, &target.0).expect("marker should graduate");

        let marker = std::fs::read_to_string(default_dir.0.join(DATA_DIR_MARKER_FILE))
            .expect("graduated marker should be readable");
        let parsed: serde_json::Value =
            serde_json::from_str(&marker).expect("marker should be JSON");
        assert_eq!(parsed["current"], target.0.to_string_lossy().as_ref());
        assert!(parsed.get("pending").is_none() || parsed["pending"].is_null());
    }

    #[test]
    fn resolver_accepts_pending_stable_and_plain_markers() {
        let default_dir = TempDir::new();
        let target = TempDir::new();
        for marker in [
            serde_json::json!({ "current": default_dir.0, "pending": target.0 }),
            serde_json::json!({ "current": target.0 }),
        ] {
            std::fs::write(
                default_dir.0.join(DATA_DIR_MARKER_FILE),
                serde_json::to_vec(&marker).expect("marker should serialize"),
            )
            .expect("marker should be writable");
            assert_eq!(resolve_app_data_dir(default_dir.0.clone()), target.0);
        }
        std::fs::write(
            default_dir.0.join(DATA_DIR_MARKER_FILE),
            target.0.to_string_lossy().as_bytes(),
        )
        .expect("marker should be writable");
        assert_eq!(resolve_app_data_dir(default_dir.0.clone()), target.0);
    }

    #[test]
    fn fresh_install_migration_leaves_target_for_initialization() {
        let source = TempDir::new();
        let target = TempDir::new();
        write_marker(&source.0, &source.0, &target.0).expect("marker should be writable");

        assert_eq!(migrate_data_if_needed(&source.0, &target.0), target.0);
        assert!(!target.0.join("data/voxitype.db").exists());
        assert!(source.0.join(DATA_DIR_MARKER_FILE).exists());
    }

    #[test]
    fn migration_source_returns_custom_path_for_graduated_marker() {
        let default_dir = TempDir::new();
        let custom_dir = TempDir::new();
        // Graduated marker: the steady state after a successful switch.
        let marker = serde_json::json!({ "current": custom_dir.0, "pending": null });
        std::fs::write(
            default_dir.0.join(DATA_DIR_MARKER_FILE),
            serde_json::to_vec(&marker).unwrap(),
        )
        .unwrap();

        assert_eq!(
            migration_source(&default_dir.0, &custom_dir.0),
            custom_dir.0
        );
    }

    #[test]
    fn migration_source_falls_back_to_plain_path_for_legacy_marker() {
        let default_dir = TempDir::new();
        let custom_dir = TempDir::new();
        std::fs::write(
            default_dir.0.join(DATA_DIR_MARKER_FILE),
            custom_dir.0.to_string_lossy().as_bytes(),
        )
        .unwrap();

        assert_eq!(
            migration_source(&default_dir.0, &custom_dir.0),
            custom_dir.0
        );
    }

    #[test]
    fn migration_source_returns_current_for_pending_marker() {
        let default_dir = TempDir::new();
        let first = TempDir::new();
        let second = TempDir::new();
        write_marker(&default_dir.0, &first.0, &second.0).unwrap();

        assert_eq!(migration_source(&default_dir.0, &second.0), first.0);
    }

    #[test]
    fn migration_uses_previous_active_directory() {
        let default_dir = TempDir::new();
        let first = TempDir::new();
        let second = TempDir::new();
        std::fs::create_dir_all(default_dir.0.join("data")).unwrap();
        std::fs::write(
            default_dir.0.join("data/voxitype.db"),
            b"SQLite format 3\0default",
        )
        .unwrap();
        std::fs::write(default_dir.0.join("master.key"), [1u8; 32]).unwrap();

        write_marker(&default_dir.0, &default_dir.0, &first.0).unwrap();
        migrate_data_if_needed(&default_dir.0, &first.0);
        std::fs::write(first.0.join("data/voxitype.db"), b"SQLite format 3\0latest").unwrap();
        write_marker(&default_dir.0, &first.0, &second.0).unwrap();

        assert_eq!(migration_source(&default_dir.0, &second.0), first.0);
        migrate_data_if_needed(&first.0, &second.0);
        assert_eq!(
            std::fs::read(second.0.join("data/voxitype.db")).unwrap(),
            b"SQLite format 3\0latest"
        );
    }

    #[test]
    fn interrupted_target_without_key_is_recovered() {
        let source = TempDir::new();
        let target = TempDir::new();
        std::fs::create_dir_all(source.0.join("data")).unwrap();
        std::fs::write(
            source.0.join("data/voxitype.db"),
            b"SQLite format 3\0source",
        )
        .unwrap();
        std::fs::write(source.0.join("master.key"), [7u8; 32]).unwrap();
        std::fs::create_dir_all(target.0.join("data")).unwrap();
        std::fs::write(target.0.join("data/voxitype.db"), b"SQLite format 3\0stale").unwrap();

        assert_eq!(migrate_data_if_needed(&source.0, &target.0), target.0);
        // Migration preserves the key value. A distinct "default" dir is passed
        // so the load path treats `target` as a custom dir: on Windows the raw
        // source key must have been re-wrapped during migration (M-4), else this
        // load would fail closed.
        let default_dir = TempDir::new();
        assert_eq!(
            crate::crypto::get_master_key(&target.0, &default_dir.0).unwrap(),
            [7u8; 32]
        );
    }

    #[test]
    fn interrupted_target_without_source_key_recopies_source() {
        let source = TempDir::new();
        let target = TempDir::new();
        std::fs::create_dir_all(source.0.join("data")).unwrap();
        std::fs::write(
            source.0.join("data/voxitype.db"),
            b"SQLite format 3\0fresh-source",
        )
        .unwrap();
        // Source key was lost too; the newer source DB must still win.
        std::fs::create_dir_all(target.0.join("data")).unwrap();
        std::fs::write(target.0.join("data/voxitype.db"), b"SQLite format 3\0stale").unwrap();

        assert_eq!(migrate_data_if_needed(&source.0, &target.0), target.0);
        assert_eq!(
            std::fs::read(target.0.join("data/voxitype.db")).unwrap(),
            b"SQLite format 3\0fresh-source"
        );
        assert!(
            !target.0.join("master.key").exists(),
            "no key should be invented when neither side holds one"
        );
    }

    #[test]
    fn target_without_key_is_kept_when_source_has_no_database() {
        let source = TempDir::new();
        let target = TempDir::new();
        std::fs::create_dir_all(target.0.join("data")).unwrap();
        std::fs::write(
            target.0.join("data/voxitype.db"),
            b"SQLite format 3\0only-copy",
        )
        .unwrap();

        assert_eq!(migrate_data_if_needed(&source.0, &target.0), target.0);
        assert_eq!(
            std::fs::read(target.0.join("data/voxitype.db")).unwrap(),
            b"SQLite format 3\0only-copy",
            "the target is the only copy and must not be deleted"
        );
    }

    #[test]
    fn fresh_target_copies_critical_files() {
        let source = TempDir::new();
        let target = TempDir::new();
        let db = source.0.join("data");
        std::fs::create_dir_all(&db).unwrap();
        std::fs::write(db.join("voxitype.db"), b"SQLite format 3\0payload").unwrap();
        std::fs::write(source.0.join("master.key"), [7u8; 32]).unwrap();

        assert_eq!(migrate_data_if_needed(&source.0, &target.0), target.0);
        assert_eq!(
            std::fs::read(target.0.join("data/voxitype.db")).unwrap(),
            std::fs::read(source.0.join("data/voxitype.db")).unwrap()
        );
        // Value preserved; re-wrapped at the custom destination on Windows (M-4).
        let default_dir = TempDir::new();
        assert_eq!(
            crate::crypto::get_master_key(&target.0, &default_dir.0).unwrap(),
            [7u8; 32]
        );
    }

    #[test]
    fn migrates_database_without_master_key() {
        let source = TempDir::new();
        let target = TempDir::new();
        std::fs::create_dir_all(source.0.join("data")).unwrap();
        std::fs::write(
            source.0.join("data/voxitype.db"),
            b"SQLite format 3\0payload",
        )
        .unwrap();
        // No source master.key: the DB must still migrate.

        assert_eq!(migrate_data_if_needed(&source.0, &target.0), target.0);
        assert_eq!(
            std::fs::read(target.0.join("data/voxitype.db")).unwrap(),
            b"SQLite format 3\0payload"
        );
        assert!(
            !target.0.join("master.key").exists(),
            "no key should be invented when the source key is absent"
        );
    }

    #[test]
    fn existing_target_database_is_noop() {
        let source = TempDir::new();
        let target = TempDir::new();
        std::fs::create_dir_all(target.0.join("data")).unwrap();
        std::fs::write(
            target.0.join("data/voxitype.db"),
            b"SQLite format 3\0existing",
        )
        .unwrap();
        std::fs::write(target.0.join("master.key"), [9u8; 32]).unwrap();
        std::fs::write(source.0.join("master.key"), [7u8; 32]).unwrap();
        std::fs::create_dir_all(source.0.join("data")).unwrap();
        std::fs::write(
            source.0.join("data/voxitype.db"),
            b"SQLite format 3\0source",
        )
        .unwrap();

        assert_eq!(migrate_data_if_needed(&source.0, &target.0), target.0);
        assert_eq!(
            std::fs::read(target.0.join("master.key")).unwrap(),
            vec![9u8; 32]
        );
    }

    #[test]
    fn missing_source_keeps_marker_for_fresh_initialization() {
        let source = TempDir::new();
        let target = TempDir::new();
        std::fs::write(
            source.0.join(DATA_DIR_MARKER_FILE),
            target.0.to_string_lossy().as_bytes(),
        )
        .unwrap();

        assert_eq!(migrate_data_if_needed(&source.0, &target.0), target.0);
        assert!(source.0.join(DATA_DIR_MARKER_FILE).exists());
    }

    #[test]
    fn clean_startup_after_fallback_clears_stale_error() {
        let default_dir = TempDir::new();
        let invalid_target = default_dir.0.join("not-a-directory");
        std::fs::write(&invalid_target, []).unwrap();
        std::fs::write(
            default_dir.0.join(DATA_DIR_MARKER_FILE),
            invalid_target.to_string_lossy().as_bytes(),
        )
        .unwrap();

        // 1. Initial failed run: resolve falls back and records diagnostic error.
        let (resolved, fallback) = resolve_app_data_dir_checked(default_dir.0.clone());
        assert_eq!(resolved, default_dir.0);
        assert!(fallback, "fallback should be detected on invalid target");
        assert!(!default_dir.0.join(DATA_DIR_MARKER_FILE).exists());
        finish_startup(&default_dir.0, &resolved, fallback);
        assert!(
            read_error(&default_dir.0).is_some(),
            "error should remain after failed startup"
        );

        // 2. Subsequent clean run without marker: resolve succeeds with default and no fallback.
        let (resolved_next, fallback_next) = resolve_app_data_dir_checked(default_dir.0.clone());
        assert_eq!(resolved_next, default_dir.0);
        assert!(!fallback_next, "clean startup should not trigger fallback");
        finish_startup(&default_dir.0, &resolved_next, fallback_next);
        assert_eq!(
            read_error(&default_dir.0),
            None,
            "stale error should be cleared on subsequent clean startup"
        );
        let status = get_status(&default_dir.0, &default_dir.0);
        assert_eq!(status.last_error, None);
    }

    #[test]
    fn migration_checkpoints_and_copies_wal_sidecar() {
        let source = TempDir::new();
        let target = TempDir::new();
        let db_dir = source.0.join("data");
        std::fs::create_dir_all(&db_dir).unwrap();
        let source_db = db_dir.join("voxitype.db");
        let source_key = source.0.join("master.key");
        std::fs::write(&source_key, [7u8; 32]).unwrap();

        // Populate a real SQLite database in WAL mode.
        {
            let conn = rusqlite::Connection::open(&source_db).unwrap();
            conn.pragma_update(None, "journal_mode", "WAL").unwrap();
            conn.execute_batch(
                "CREATE TABLE test (id INTEGER PRIMARY KEY, name TEXT);
                 INSERT INTO test (name) VALUES ('checkpoint_test');",
            )
            .unwrap();
        }

        assert_eq!(migrate_data_if_needed(&source.0, &target.0), target.0);

        let target_db = target.0.join("data/voxitype.db");
        assert!(target_db.exists());
        let conn = rusqlite::Connection::open(&target_db).unwrap();
        let name: String = conn
            .query_row("SELECT name FROM test WHERE id = 1", [], |r| r.get(0))
            .unwrap();
        assert_eq!(name, "checkpoint_test");
    }
}
