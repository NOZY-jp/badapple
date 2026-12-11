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
/// Prefix of the temporary folder a download is staged in.
pub const STAGING_PREFIX: &str = ".download-";
/// Prefix of the in-cache name a new video rests under during install.
const PENDING_VIDEO_PREFIX: &str = ".video-new.";
/// Prefix of the in-cache name an old video is parked under during install.
const BACKUP_VIDEO_PREFIX: &str = ".video-old.";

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

/// What a run should do with the cache, decided without touching the network.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceDecision {
    /// The cache already came from the requested URL (or is a legacy cache
    /// played with the default URL), so it can be played as is.
    Reuse,
    /// The cache is missing or came from another URL: download again.
    Refetch,
}

/// Decide whether `dir` may be reused for `requested`.
pub fn decide_source(dir: &Path, requested: &str, default_url: &str) -> SourceDecision {
    if cache_hit(dir, requested, default_url) {
        SourceDecision::Reuse
    } else {
        SourceDecision::Refetch
    }
}

/// Remove leftover staging folders of an interrupted download. Best effort:
/// a failure here must never stop playback.
pub fn clean_staging(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.starts_with(STAGING_PREFIX) {
            continue;
        }
        let path = entry.path();
        if entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false) {
            let _ = std::fs::remove_dir_all(&path);
        } else {
            let _ = std::fs::remove_file(&path);
        }
    }
}

/// True for cache entries that hold a downloaded video (`video.mp4`, ...).
fn is_video_name(name: &str) -> bool {
    name.to_lowercase().starts_with(&format!("{VIDEO_STEM}."))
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
        let name = entry.file_name().to_string_lossy().to_string();
        if is_video_name(&name) || name.eq_ignore_ascii_case(AUDIO_FILE) {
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

/// Move a file within the cache directory, replacing the target if needed.
fn move_file(from: &Path, to: &Path) -> Result<()> {
    if to.exists() {
        std::fs::remove_file(to).map_err(|error| {
            anyhow!("古いファイルを消せませんでした: {}: {error}", to.display())
        })?;
    }
    if std::fs::rename(from, to).is_err() {
        std::fs::copy(from, to).map_err(|error| {
            anyhow!("ファイルを設置できませんでした: {}: {error}", to.display())
        })?;
        let _ = std::fs::remove_file(from);
    }
    Ok(())
}

/// Park the previous videos under `.video-old.*` so the swap can be undone.
fn backup_videos(dir: &Path) -> Result<Vec<(PathBuf, PathBuf)>> {
    let mut backups: Vec<(PathBuf, PathBuf)> = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Ok(backups);
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if !is_video_name(&name) {
            continue;
        }
        let backup = dir.join(format!("{BACKUP_VIDEO_PREFIX}{name}"));
        if let Err(error) = move_file(&path, &backup) {
            restore_backups(&backups);
            return Err(error);
        }
        backups.push((backup, path));
    }
    Ok(backups)
}

/// Undo `backup_videos` (best effort, in reverse order).
fn restore_backups(backups: &[(PathBuf, PathBuf)]) {
    for (backup, original) in backups.iter().rev() {
        let _ = move_file(backup, original);
    }
}

/// Put the source record back to what it was before the install attempt.
fn restore_source(dir: &Path, saved: Option<&str>) {
    match saved {
        Some(url) => {
            let _ = write_source(dir, url);
        }
        None => {
            let _ = std::fs::remove_file(source_path(dir));
        }
    }
}

/// Install a finished download from `staging` into `dir`: the new video enters
/// the cache before the old media goes away, the source record is installed
/// last, and a failed record install rolls the video swap back.
pub fn install_download(dir: &Path, staging: &Path) -> Result<PathBuf> {
    install_download_with(dir, staging, |dir, staging| {
        move_file(&source_path(staging), &source_path(dir))
    })
}

/// `install_download` with the source-record step injectable for tests.
fn install_download_with<F>(dir: &Path, staging: &Path, install_source: F) -> Result<PathBuf>
where
    F: FnOnce(&Path, &Path) -> Result<()>,
{
    let downloaded = find_video(staging)
        .ok_or_else(|| anyhow!("取得した動画が見つかりません: {}", staging.display()))?;
    if !source_path(staging).is_file() {
        return Err(anyhow!(
            "取得元 URL の記録が無いため設置しません: {}",
            staging.display()
        ));
    }
    let ext = downloaded
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_lowercase)
        .unwrap_or_else(|| "mp4".to_string());
    let pending = staging.join(format!("{PENDING_VIDEO_PREFIX}{ext}"));
    move_file(&downloaded, &pending)?;
    // The new video enters the cache folder before any old media is touched.
    let pending = install_video(dir, &pending)?;
    let saved_source = read_source(dir);
    let backups = backup_videos(dir)?;
    let target = dir.join(format!("{VIDEO_STEM}.{ext}"));

    if let Err(error) = clear_media(dir).and_then(|()| move_file(&pending, &target)) {
        let _ = std::fs::remove_file(&pending);
        restore_backups(&backups);
        return Err(error);
    }

    if let Err(error) = install_source(dir, staging) {
        // Never leave a new video paired with the old source record.
        let _ = std::fs::remove_file(&target);
        restore_backups(&backups);
        restore_source(dir, saved_source.as_deref());
        return Err(
            error.context("取得元 URL の記録を設置できなかったため、新しい動画を取り消しました")
        );
    }

    for (backup, _) in &backups {
        let _ = std::fs::remove_file(backup);
    }
    Ok(target)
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

    #[test]
    fn decide_source_table() {
        use crate::cli::DEFAULT_URL;
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            decide_source(dir.path(), DEFAULT_URL, DEFAULT_URL),
            SourceDecision::Refetch,
            "no video means refetch"
        );
        std::fs::write(dir.path().join("video.webm"), b"x").unwrap();
        assert_eq!(
            decide_source(dir.path(), DEFAULT_URL, DEFAULT_URL),
            SourceDecision::Reuse,
            "legacy cache + default URL"
        );
        assert_eq!(
            decide_source(dir.path(), "https://example.com/other", DEFAULT_URL),
            SourceDecision::Refetch,
            "legacy cache + explicit URL"
        );
        write_source(dir.path(), "https://example.com/other").unwrap();
        assert_eq!(
            decide_source(dir.path(), "https://example.com/other", DEFAULT_URL),
            SourceDecision::Reuse,
            "matching source"
        );
        assert_eq!(
            decide_source(dir.path(), DEFAULT_URL, DEFAULT_URL),
            SourceDecision::Refetch,
            "mismatching source"
        );
    }

    #[test]
    fn clean_staging_removes_leftovers_only() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("video.webm"), b"keep").unwrap();
        let leftover = dir.path().join(format!("{STAGING_PREFIX}abc"));
        std::fs::create_dir_all(&leftover).unwrap();
        std::fs::write(leftover.join("video.mp4"), b"junk").unwrap();
        let stray = dir.path().join(format!("{STAGING_PREFIX}stray"));
        std::fs::write(&stray, b"junk").unwrap();

        clean_staging(dir.path());

        assert!(!leftover.exists());
        assert!(!stray.exists());
        assert!(dir.path().join("video.webm").is_file());
    }

    #[test]
    fn install_download_moves_video_and_source_records() {
        let dir = tempfile::tempdir().unwrap();
        let staging = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("video.webm"), b"old").unwrap();
        std::fs::write(audio_path(dir.path()), b"old audio").unwrap();
        write_source(dir.path(), "https://example.com/old").unwrap();
        std::fs::write(staging.path().join("video.mp4"), b"new").unwrap();
        write_source(staging.path(), "https://example.com/new").unwrap();

        let installed = install_download(dir.path(), staging.path()).unwrap();

        assert_eq!(installed, dir.path().join("video.mp4"));
        assert_eq!(std::fs::read(&installed).unwrap(), b"new");
        assert!(!dir.path().join("video.webm").exists());
        assert!(!audio_path(dir.path()).exists(), "old audio must go");
        assert_eq!(
            read_source(dir.path()).as_deref(),
            Some("https://example.com/new")
        );
        assert!(
            !dir.path().join(".video-new.mp4").exists(),
            "pending file must be renamed away"
        );
    }

    #[test]
    fn install_download_without_a_staged_source_record_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let staging = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("video.webm"), b"old").unwrap();
        write_source(dir.path(), "https://example.com/old").unwrap();
        std::fs::write(staging.path().join("video.mp4"), b"new").unwrap();

        assert!(install_download(dir.path(), staging.path()).is_err());
        assert_eq!(
            std::fs::read(dir.path().join("video.webm")).unwrap(),
            b"old"
        );
        assert_eq!(
            read_source(dir.path()).as_deref(),
            Some("https://example.com/old")
        );
    }

    #[test]
    fn a_failed_source_record_never_pairs_a_new_video_with_the_old_source() {
        let dir = tempfile::tempdir().unwrap();
        let staging = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("video.webm"), b"old").unwrap();
        write_source(dir.path(), "https://example.com/old").unwrap();
        std::fs::write(staging.path().join("video.mp4"), b"new").unwrap();
        write_source(staging.path(), "https://example.com/new").unwrap();

        let result = install_download_with(dir.path(), staging.path(), |_, _| {
            Err(anyhow!("injected source install failure"))
        });

        assert!(result.is_err());
        assert_eq!(
            find_video(dir.path()),
            Some(dir.path().join("video.webm")),
            "the old video must come back, never a new one with the old source"
        );
        assert_eq!(
            std::fs::read(dir.path().join("video.webm")).unwrap(),
            b"old"
        );
        assert!(!dir.path().join("video.mp4").exists());
        assert!(!dir.path().join(".video-new.mp4").exists());
        assert_eq!(
            read_source(dir.path()).as_deref(),
            Some("https://example.com/old")
        );
        let leftovers: Vec<String> = std::fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().to_string())
            .filter(|name| name.starts_with(BACKUP_VIDEO_PREFIX))
            .collect();
        assert!(leftovers.is_empty(), "no parked files left: {leftovers:?}");
    }
}
