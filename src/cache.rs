//! Cache location and files for the downloaded video and extracted audio.

use anyhow::{anyhow, Result};
use std::path::{Path, PathBuf};

/// Directory name inside the data directory.
pub const APP_DIR: &str = "badapple";
/// Cache file stem for the downloaded video (the extension depends on yt-dlp).
pub const VIDEO_STEM: &str = "video";
/// Cache file name for the extracted audio track.
pub const AUDIO_FILE: &str = "audio.wav";
/// Cache file name holding the URL the video was downloaded from.
pub const SOURCE_FILE: &str = "source.txt";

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

/// The file that records the download source URL.
pub fn source_path(dir: &Path) -> PathBuf {
    dir.join(SOURCE_FILE)
}

/// Trim a URL and drop trailing slashes, so equivalent spellings compare equal.
pub fn normalize_url(url: &str) -> String {
    url.trim().trim_end_matches('/').to_string()
}

/// The recorded source URL, if the cache has one.
pub fn read_source(dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(source_path(dir)).ok()?;
    let first = text.lines().next().map(str::trim).unwrap_or_default();
    let normalized = normalize_url(first);
    (!normalized.is_empty()).then_some(normalized)
}

/// Record `url` as the source of the cached video, replacing an older record.
pub fn write_source(dir: &Path, url: &str) -> Result<()> {
    let url = normalize_url(url);
    if url.is_empty() {
        return Err(anyhow!("取得元 URL が空のため記録できません"));
    }
    std::fs::create_dir_all(dir).map_err(|error| {
        anyhow!(
            "キャッシュフォルダーを作れませんでした: {}: {error}",
            dir.display()
        )
    })?;
    std::fs::write(source_path(dir), format!("{url}\n"))
        .map_err(|error| anyhow!("取得元 URL を記録できませんでした: {error}"))
}

/// Whether a cached source matches the requested one. A cache without a
/// record (written before sources were tracked) only counts for the default
/// URL, so existing users are not forced to download again.
pub fn source_matches(recorded: Option<&str>, requested: &str, default_url: &str) -> bool {
    let requested = normalize_url(requested);
    if requested.is_empty() {
        return false;
    }
    match recorded.map(normalize_url) {
        Some(recorded) => !recorded.is_empty() && recorded == requested,
        None => requested == normalize_url(default_url),
    }
}

/// True when the cached video was fetched from `requested` (or is a legacy
/// cache played with the default URL), so it can be reused as is.
pub fn cache_hit(dir: &Path, requested: &str, default_url: &str) -> bool {
    find_video(dir).is_some() && source_matches(read_source(dir).as_deref(), requested, default_url)
}

/// Whether the audio track must be (re)extracted: after a fresh download, or
/// when a reused video has no cached audio yet.
pub fn audio_needs_extract(cache_reused: bool, fully_cached: bool) -> bool {
    !cache_reused || !fully_cached
}

/// Remove cached videos and audio before installing a new download. The source
/// record and unrelated files are left alone; a missing directory is fine.
pub fn clear_media(dir: &Path) -> Result<()> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => {
            return Err(anyhow!(
                "キャッシュフォルダーを読めませんでした: {}: {error}",
                dir.display()
            ))
        }
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_lowercase();
        let is_video = name.starts_with(&format!("{VIDEO_STEM}."));
        if is_video || name == AUDIO_FILE {
            std::fs::remove_file(&path).map_err(|error| {
                anyhow!(
                    "古いキャッシュを消せませんでした: {}: {error}",
                    path.display()
                )
            })?;
        }
    }
    Ok(())
}

/// Move a freshly downloaded video into the cache directory.
pub fn install_video(dir: &Path, downloaded: &Path) -> Result<PathBuf> {
    let name = downloaded.file_name().ok_or_else(|| {
        anyhow!(
            "取得した動画のファイル名を読めませんでした: {}",
            downloaded.display()
        )
    })?;
    let target = dir.join(name);
    if target == downloaded {
        return Ok(target);
    }
    if std::fs::rename(downloaded, &target).is_err() {
        std::fs::copy(downloaded, &target)
            .map_err(|error| anyhow!("取得した動画をキャッシュに置けませんでした: {error}"))?;
        let _ = std::fs::remove_file(downloaded);
    }
    Ok(target)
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

    #[test]
    fn source_round_trips_and_is_normalized() {
        use crate::cli::DEFAULT_URL;
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read_source(dir.path()), None);
        write_source(dir.path(), "  https://Example.com/watch?v=1/  ").unwrap();
        assert_eq!(
            read_source(dir.path()).as_deref(),
            Some("https://Example.com/watch?v=1")
        );
        write_source(dir.path(), DEFAULT_URL).unwrap();
        assert_eq!(read_source(dir.path()).as_deref(), Some(DEFAULT_URL));
    }

    #[test]
    fn source_matches_the_same_url_only() {
        use crate::cli::DEFAULT_URL;
        assert!(source_matches(
            Some("https://a/v"),
            "https://a/v",
            DEFAULT_URL
        ));
        assert!(source_matches(
            Some("https://a/v/"),
            " https://a/v ",
            DEFAULT_URL
        ));
        assert!(!source_matches(
            Some("https://a/v"),
            "https://a/w",
            DEFAULT_URL
        ));
        assert!(!source_matches(
            Some("https://a/v"),
            DEFAULT_URL,
            DEFAULT_URL
        ));
    }

    #[test]
    fn legacy_cache_without_source_plays_the_default_only() {
        use crate::cli::DEFAULT_URL;
        assert!(source_matches(None, DEFAULT_URL, DEFAULT_URL));
        assert!(!source_matches(
            None,
            "https://example.com/other",
            DEFAULT_URL
        ));
        assert!(!source_matches(None, "", DEFAULT_URL));
    }

    #[test]
    fn cache_hit_requires_a_video_and_a_matching_source() {
        use crate::cli::DEFAULT_URL;
        let dir = tempfile::tempdir().unwrap();
        assert!(!cache_hit(dir.path(), DEFAULT_URL, DEFAULT_URL));
        std::fs::write(dir.path().join("video.webm"), b"x").unwrap();
        // Legacy cache: the default URL may reuse it, an explicit one may not.
        assert!(cache_hit(dir.path(), DEFAULT_URL, DEFAULT_URL));
        assert!(!cache_hit(
            dir.path(),
            "https://example.com/other",
            DEFAULT_URL
        ));
        write_source(dir.path(), "https://example.com/other").unwrap();
        assert!(cache_hit(
            dir.path(),
            "https://example.com/other",
            DEFAULT_URL
        ));
        assert!(!cache_hit(dir.path(), DEFAULT_URL, DEFAULT_URL));
    }

    #[test]
    fn audio_is_extracted_after_a_refetch_or_when_missing() {
        assert!(audio_needs_extract(false, true), "fresh video needs audio");
        assert!(
            audio_needs_extract(true, false),
            "missing audio must be extracted"
        );
        assert!(!audio_needs_extract(true, true), "full cache is reused");
        assert!(audio_needs_extract(false, false));
    }

    #[test]
    fn clear_media_removes_old_video_and_audio_only() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("video.webm"), b"old").unwrap();
        std::fs::write(dir.path().join("video.mp4"), b"old").unwrap();
        std::fs::write(audio_path(dir.path()), b"old").unwrap();
        write_source(dir.path(), "https://a/v").unwrap();
        std::fs::write(dir.path().join("notes.txt"), b"keep").unwrap();

        clear_media(dir.path()).unwrap();

        assert!(find_video(dir.path()).is_none());
        assert!(!audio_path(dir.path()).exists());
        assert!(source_path(dir.path()).is_file(), "source record must stay");
        assert!(dir.path().join("notes.txt").is_file());
    }

    #[test]
    fn install_video_moves_the_new_download_into_place() {
        let dir = tempfile::tempdir().unwrap();
        let staging = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("video.webm"), b"old").unwrap();
        let downloaded = staging.path().join("video.mp4");
        std::fs::write(&downloaded, b"new").unwrap();

        clear_media(dir.path()).unwrap();
        let installed = install_video(dir.path(), &downloaded).unwrap();

        assert_eq!(installed, dir.path().join("video.mp4"));
        assert_eq!(std::fs::read(&installed).unwrap(), b"new");
        assert!(!dir.path().join("video.webm").exists());
        assert_eq!(find_video(dir.path()), Some(installed));
    }

    #[test]
    fn install_video_is_a_no_op_when_the_source_is_already_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("video.mp4");
        std::fs::write(&path, b"same").unwrap();
        let installed = install_video(dir.path(), &path).unwrap();
        assert_eq!(installed, path);
        assert_eq!(std::fs::read(&installed).unwrap(), b"same");
    }
}
