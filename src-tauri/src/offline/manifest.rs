//! Pinned offline GGML model and whisper-server runtime manifest.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OfflineAccelerator {
    Cpu,
    Cuda,
    Vulkan,
    Metal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveKind {
    Zip,
    TarGz,
}

#[derive(Debug, Clone, Copy)]
pub struct OfflineModelManifest {
    pub id: &'static str,
    pub name: &'static str,
    pub filename: &'static str,
    pub size_bytes: u64,
    pub ram_mb: u32,
    pub quantization: &'static str,
    pub recommended: bool,
    pub sha256: &'static str,
    pub url: &'static str,
}

#[derive(Debug, Clone, Copy)]
pub struct OfflineRuntimeManifest {
    pub id: &'static str,
    pub name: &'static str,
    pub platform: &'static str,
    pub accelerator: OfflineAccelerator,
    pub version: &'static str,
    pub archive_kind: ArchiveKind,
    pub binary_name: &'static str,
    pub size_bytes: u64,
    pub sha256: &'static str,
    pub url: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfflineModelInfo {
    pub id: String,
    pub name: String,
    pub filename: String,
    pub size_bytes: u64,
    pub ram_mb: u32,
    pub quantization: String,
    pub recommended: bool,
    pub installed: bool,
    pub partial_bytes: u64,
    pub active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfflineRuntimeInfo {
    pub id: String,
    pub name: String,
    pub platform: String,
    pub accelerator: OfflineAccelerator,
    pub version: String,
    pub size_bytes: u64,
    pub installed: bool,
    pub partial_bytes: u64,
    pub active: bool,
    pub available_for_platform: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfflineCatalogStatus {
    pub mode: String,
    pub server_running: bool,
    pub server_port: Option<u16>,
    pub active_runtime_id: Option<String>,
    pub active_model_id: Option<String>,
    pub runtimes: Vec<OfflineRuntimeInfo>,
    pub models: Vec<OfflineModelInfo>,
}

const HF_HOST: &str = "huggingface.co";
const HF_PATH_PREFIX: &str = "/ggerganov/whisper.cpp/";
const GITHUB_HOST: &str = "github.com";
const GITHUB_PATH_PREFIX: &str = "/ggml-org/whisper.cpp/releases/download/";

pub const OFFLINE_MODELS: &[OfflineModelManifest] = &[
    OfflineModelManifest {
        id: "tiny",
        name: "Tiny",
        filename: "ggml-tiny.bin",
        size_bytes: 77_691_713,
        ram_mb: 273,
        quantization: "F16",
        recommended: false,
        sha256: "be07e048e1e599ad46341c8d2a135645097a538221678b7acdd1b1919c6e1b21",
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-tiny.bin",
    },
    OfflineModelManifest {
        id: "base",
        name: "Base",
        filename: "ggml-base.bin",
        size_bytes: 147_951_465,
        ram_mb: 388,
        quantization: "F16",
        recommended: true,
        sha256: "60ed5bc3dd14eea856493d334349b405782ddcaf0028d4b5df4088345fba2efe",
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.bin",
    },
    OfflineModelManifest {
        id: "small",
        name: "Small",
        filename: "ggml-small.bin",
        size_bytes: 487_601_967,
        ram_mb: 852,
        quantization: "F16",
        recommended: false,
        sha256: "1be3a9b2063867b937e64e2ec7483364a79917e157fa98c5d94b5c1fffea987b",
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small.bin",
    },
    OfflineModelManifest {
        id: "medium-q5_0",
        name: "Medium (Q5_0)",
        filename: "ggml-medium-q5_0.bin",
        size_bytes: 539_212_467,
        ram_mb: 1100,
        quantization: "Q5_0",
        recommended: false,
        sha256: "19fea4b380c3a618ec4723c3eef2eb785ffba0d0538cf43f8f235e7b3b34220f",
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-medium-q5_0.bin",
    },
    OfflineModelManifest {
        id: "large-v3-turbo-q5_0",
        name: "Large v3 Turbo (Q5_0)",
        filename: "ggml-large-v3-turbo-q5_0.bin",
        size_bytes: 574_041_195,
        ram_mb: 1150,
        quantization: "Q5_0",
        recommended: false,
        sha256: "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2",
        url:
            "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q5_0.bin",
    },
    OfflineModelManifest {
        id: "large-v3-turbo-q8_0",
        name: "Large v3 Turbo (Q8_0)",
        filename: "ggml-large-v3-turbo-q8_0.bin",
        size_bytes: 874_188_075,
        ram_mb: 1500,
        quantization: "Q8_0",
        recommended: false,
        sha256: "317eb69c11673c9de1e1f0d459b253999804ec71ac4c23c17ecf5fbe24e259a1",
        url:
            "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q8_0.bin",
    },
];

pub const OFFLINE_RUNTIMES: &[OfflineRuntimeManifest] = &[
    OfflineRuntimeManifest {
        id: "whisper-server-win-x64-cpu",
        name: "whisper-server (CPU)",
        platform: "windows-x86_64",
        accelerator: OfflineAccelerator::Cpu,
        version: "b5907",
        archive_kind: ArchiveKind::Zip,
        binary_name: "whisper-server.exe",
        size_bytes: 9_168_428,
        sha256: "ecca07b277d943e9b9f4712856a144b857271a6b333104e511e1988e80db582b",
        url: "https://github.com/ggml-org/whisper.cpp/releases/download/b5907/whisper-bin-x64.zip",
    },
    OfflineRuntimeManifest {
        id: "whisper-server-win-x64-cuda",
        name: "whisper-server (CUDA 12.4)",
        platform: "windows-x86_64",
        accelerator: OfflineAccelerator::Cuda,
        version: "b5907",
        archive_kind: ArchiveKind::Zip,
        binary_name: "whisper-server.exe",
        size_bytes: 735_571_214,
        sha256: "34f872ce724ca1ff0a4afca481853e5ee74250f8cb22153e499f953562846039",
        url: "https://github.com/ggml-org/whisper.cpp/releases/download/b5907/whisper-bin-win-cuda-12.4.0-x64.zip",
    },
    OfflineRuntimeManifest {
        id: "whisper-server-win-arm64-cpu",
        name: "whisper-server (CPU ARM64)",
        platform: "windows-aarch64",
        accelerator: OfflineAccelerator::Cpu,
        version: "b5907",
        archive_kind: ArchiveKind::Zip,
        binary_name: "whisper-server.exe",
        size_bytes: 4_379_517,
        sha256: "4e522946827dcbc517d3cd7ee8d6cfe760e8143076924ac8513622694aa3ccfd",
        url: "https://github.com/ggml-org/whisper.cpp/releases/download/b5907/whisper-bin-win-cpu-arm64.zip",
    },
    OfflineRuntimeManifest {
        id: "whisper-server-linux-x64-cpu",
        name: "whisper-server (CPU)",
        platform: "linux-x86_64",
        accelerator: OfflineAccelerator::Cpu,
        version: "b5907",
        archive_kind: ArchiveKind::TarGz,
        binary_name: "whisper-server",
        size_bytes: 10_413_708,
        sha256: "a6199027fe5b4239c84171d2bca4c0ff44ec86a515494d5a39b237b212d429bd",
        url: "https://github.com/ggml-org/whisper.cpp/releases/download/b5907/whisper-bin-ubuntu-x64.tar.gz",
    },
    OfflineRuntimeManifest {
        id: "whisper-server-linux-arm64-cpu",
        name: "whisper-server (CPU ARM64)",
        platform: "linux-aarch64",
        accelerator: OfflineAccelerator::Cpu,
        version: "b5907",
        archive_kind: ArchiveKind::TarGz,
        binary_name: "whisper-server",
        size_bytes: 4_623_550,
        sha256: "da2e86ac058e1db0281167355428665b82c0d92e4506d186a3894bec55ceefef",
        url: "https://github.com/ggml-org/whisper.cpp/releases/download/b5907/whisper-bin-ubuntu-arm64.tar.gz",
    },
];

pub fn current_platform_tag() -> &'static str {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => "windows-x86_64",
        ("windows", "aarch64") => "windows-aarch64",
        ("macos", "aarch64") => "macos-aarch64",
        ("macos", "x86_64") => "macos-x86_64",
        ("linux", "x86_64") => "linux-x86_64",
        ("linux", "aarch64") => "linux-aarch64",
        _ => "unknown",
    }
}

pub fn find_model(id: &str) -> Option<&'static OfflineModelManifest> {
    OFFLINE_MODELS.iter().find(|model| model.id == id)
}

pub fn find_runtime(id: &str) -> Option<&'static OfflineRuntimeManifest> {
    OFFLINE_RUNTIMES.iter().find(|runtime| runtime.id == id)
}

fn has_parent_segment(path: &str) -> bool {
    path.split('/').any(|seg| {
        matches!(
            seg.to_ascii_lowercase().as_str(),
            ".." | "%2e%2e" | "%2e." | ".%2e"
        )
    })
}

fn raw_path_portion(raw: &str) -> &str {
    let without_query = raw.split(['?', '#']).next().unwrap_or(raw);
    let Some((_, after_scheme)) = without_query.split_once("://") else {
        return "";
    };
    after_scheme
        .find('/')
        .map_or("", |idx| &after_scheme[idx..])
}

pub fn is_allowlisted_download_url(raw: &str) -> bool {
    if raw.contains('\\') {
        return false;
    }
    let Ok(parsed) = url::Url::parse(raw) else {
        return false;
    };
    if parsed.scheme() != "https" {
        return false;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
    let path = parsed.path();
    if has_parent_segment(path) || has_parent_segment(raw_path_portion(raw)) {
        return false;
    }
    match parsed.host_str() {
        Some(HF_HOST) => path.starts_with(HF_PATH_PREFIX),
        Some(GITHUB_HOST) => path.starts_with(GITHUB_PATH_PREFIX),
        _ => false,
    }
}
