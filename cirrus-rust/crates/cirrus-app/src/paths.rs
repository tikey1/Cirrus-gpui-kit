//! Filesystem layout. Mirrors what the .NET build used (%LOCALAPPDATA%\Cirrus).
//!
//! All UI assets and language packs are compiled into the single executable;
//! there is no external `ui/` directory to resolve.

use std::path::PathBuf;

pub const APP_NAME: &str = "Cirrus";

pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let dir = base.join(APP_NAME);
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn cache_dir() -> PathBuf {
    let dir = data_dir().join("Cache");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn audio_dir() -> PathBuf {
    let dir = cache_dir().join("audio");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn session_file() -> PathBuf {
    data_dir().join("session.json")
}

pub fn settings_file() -> PathBuf {
    data_dir().join("settings.json")
}

/// Persisted local-library scan cache (`{digest, dirs, tracks}`).
pub fn local_library_file() -> PathBuf {
    cache_dir().join("local_library.json")
}

pub fn log_file() -> PathBuf {
    data_dir().join("cirrus.log")
}
