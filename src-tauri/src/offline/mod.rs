//! Offline model & managed whisper-server runtime subsystem.

pub mod downloader;
pub mod manifest;

use std::path::{Path, PathBuf};

pub use downloader::{
    available_disk_space_bytes, download_model, download_runtime, ensure_disk_space,
    extract_runtime_archive, find_installed_runtime_binary, install_model_from_spec,
    install_runtime_from_spec, seal_runtime_binary, verify_file_sha256,
    verify_runtime_binary_token, DownloadGuard, DownloadSpec, InstalledRuntime,
    OfflineDownloadState, DISK_SPACE_BUFFER_BYTES,
};
pub use manifest::{
    current_platform_tag, find_model, find_runtime, is_allowlisted_download_url, ArchiveKind,
    OfflineAccelerator, OfflineCatalogStatus, OfflineModelInfo, OfflineModelManifest,
    OfflineRuntimeInfo, OfflineRuntimeManifest, OFFLINE_MODELS, OFFLINE_RUNTIMES,
};

const OFFLINE_DIR: &str = "offline";
const RUNTIMES_DIR: &str = "runtimes";
const MODELS_DIR: &str = "models";
const DOWNLOADS_DIR: &str = "downloads";

pub fn offline_root(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join(OFFLINE_DIR)
}

pub fn runtimes_dir(app_data_dir: &Path) -> PathBuf {
    offline_root(app_data_dir).join(RUNTIMES_DIR)
}

pub fn models_dir(app_data_dir: &Path) -> PathBuf {
    offline_root(app_data_dir).join(MODELS_DIR)
}

pub fn downloads_dir(app_data_dir: &Path) -> PathBuf {
    offline_root(app_data_dir).join(DOWNLOADS_DIR)
}

pub fn runtime_dir(app_data_dir: &Path, runtime_id: &str) -> PathBuf {
    runtimes_dir(app_data_dir).join(runtime_id)
}

pub fn model_file_path(app_data_dir: &Path, filename: &str) -> PathBuf {
    models_dir(app_data_dir).join(filename)
}

pub fn part_file_path(app_data_dir: &Path, kind: &str, id: &str) -> PathBuf {
    downloads_dir(app_data_dir).join(format!("{kind}-{id}.part"))
}
