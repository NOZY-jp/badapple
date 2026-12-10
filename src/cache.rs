//! Cache location and files for the downloaded video and extracted audio.

use anyhow::{anyhow, Result};
use std::path::{Path, PathBuf};

/// Directory name inside the data directory.
pub const APP_DIR: &str = "badapple";
/// Cache file stem for the downloaded video (the extension depends on yt-dlp).
pub const VIDEO_STEM: &str = "video";
/// Cache file name for the extracted audio track.
pub const AUDIO_FILE: &str = "audio.wav";

/// Video container extensions accepted for a cached download.
pub const VIDEO_EXTENSIONS: [&str; 4] = ["mp4", "webm", "mkv", "mov"];

/// Resolve the cache directory: `XDG_DATA_HOME/badapple` when `XDG_DATA_HOME`
/// is usable, otherwise the OS data directory, otherwise an error.
pub fn resolve_cache_dir(
    xdg_data_home: Option<&Path>,
    os_data_dir: Option<&Path>,
) -> Result<PathBuf> {
    if let Some(dir) = xdg_data_home.filter(|path| !path.as_os_str().is_empty()) {
        return Ok(dir.join(APP_DIR));
    }
    if let Some(dir) = os_data_dir.filter(|path| !path.as_os_str().is_empty()) {
        return Ok(dir.join(APP_DIR));
    }
    Err(missing_data_dir_error())
}

/// The cached video file, if one exists (`video.mp4`, `video.webm`, ...).
pub fn find_video(dir: &Path) -> Option<PathBuf> {
    let mut candidates: Vec<(usize, PathBuf)> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if !path.is_file() {
                return None;
            }
            let name = entry.file_name().to_string_lossy().to_lowercase();
            if !name.starts_with(&format!("{VIDEO_STEM}.")) {
                return None;
            }
            let extension = name.rsplit('.').next().unwrap_or_default().to_string();
            let rank = VIDEO_EXTENSIONS.iter().position(|ext| *ext == extension)?;
            Some((rank, path))
        })
        .collect();
    candidates.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    candidates.into_iter().next().map(|(_, path)| path)
}

/// The cached audio file path (may not exist yet).
pub fn audio_path(dir: &Path) -> PathBuf {
    dir.join(AUDIO_FILE)
}

/// True when both the video and the extracted audio are cached.
pub fn is_cached(dir: &Path) -> bool {
    find_video(dir).is_some() && audio_path(dir).is_file()
}

/// Wrap a cache directory resolution failure with guidance.
pub fn missing_data_dir_error() -> anyhow::Error {
    anyhow!(
        "キャッシュの保存先を決められませんでした。環境変数 XDG_DATA_HOME を設定するか、--file で動画を指定してください"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xdg_wins_when_set() {
        let xdg = Path::new("/tmp/xdg-data");
        let os = Path::new("/tmp/os-data");
        assert_eq!(
            resolve_cache_dir(Some(xdg), Some(os)).unwrap(),
            PathBuf::from("/tmp/xdg-data").join(APP_DIR)
        );
    }

    #[test]
    fn os_data_dir_is_the_fallback() {
        let os = Path::new("/tmp/os-data");
        assert_eq!(
            resolve_cache_dir(None, Some(os)).unwrap(),
            PathBuf::from("/tmp/os-data").join(APP_DIR)
        );
    }

    #[test]
    fn empty_xdg_is_ignored() {
        let os = Path::new("/tmp/os-data");
        assert_eq!(
            resolve_cache_dir(Some(Path::new("")), Some(os)).unwrap(),
            PathBuf::from("/tmp/os-data").join(APP_DIR)
        );
    }

    #[test]
    fn no_data_dir_is_an_error() {
        assert!(resolve_cache_dir(None, None).is_err());
    }

    #[test]
    fn find_video_accepts_known_extensions() {
        let dir = tempfile::tempdir().unwrap();
        assert!(find_video(dir.path()).is_none());
        std::fs::write(dir.path().join("video.webm"), b"x").unwrap();
        assert_eq!(
            find_video(dir.path()).unwrap(),
            dir.path().join("video.webm")
        );
    }

    #[test]
    fn find_video_ignores_other_files() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("audio.wav"), b"x").unwrap();
        std::fs::write(dir.path().join("notes.txt"), b"x").unwrap();
        assert!(find_video(dir.path()).is_none());
    }

    #[test]
    fn cache_requires_video_and_audio() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!is_cached(dir.path()));
        std::fs::write(dir.path().join("video.mp4"), b"x").unwrap();
        assert!(!is_cached(dir.path()));
        std::fs::write(audio_path(dir.path()), b"x").unwrap();
        assert!(is_cached(dir.path()));
    }
}
