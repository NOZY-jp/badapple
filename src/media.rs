//! Talking to the outside tools: `ffprobe`, `ffmpeg` and `yt-dlp`.

use anyhow::{anyhow, bail, Context, Result};
use std::io::{BufReader, ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};

/// Width of the grayscale frames streamed out of ffmpeg. The player resizes
/// them again to the current terminal grid, so this only needs to be big
/// enough to keep detail.
pub const EXTRACT_WIDTH: u32 = 320;

/// Raw frame pixel format asked of ffmpeg.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
pub enum PixelFormat {
    /// One byte per pixel: the light default used for monochrome playback.
    Gray,
    /// Three bytes per pixel: only requested when `--color` is given.
    Rgb24,
}

impl PixelFormat {
    /// The format the color flag asks for.
    pub const fn from_color(color: bool) -> Self {
        if color {
            Self::Rgb24
        } else {
            Self::Gray
        }
    }

    /// The `ffmpeg -pix_fmt` name.
    pub const fn ffmpeg_name(self) -> &'static str {
        match self {
            Self::Gray => "gray",
            Self::Rgb24 => "rgb24",
        }
    }

    /// Bytes one pixel occupies in the raw stream.
    pub const fn bytes_per_pixel(self) -> usize {
        match self {
            Self::Gray => 1,
            Self::Rgb24 => 3,
        }
    }
}

/// Bytes in one raw frame of `width` x `height` pixels.
pub fn frame_len(width: u32, height: u32, format: PixelFormat) -> usize {
    width as usize * height as usize * format.bytes_per_pixel()
}

/// Hint printed when a required external tool is missing.
pub fn missing_tool_hint(tool: &str) -> String {
    let install = match tool {
        "ffmpeg" | "ffprobe" => {
            "Windows: winget install Gyan.FFmpeg / macOS: brew install ffmpeg / Ubuntu: sudo apt install ffmpeg"
        }
        "yt-dlp" => {
            "Windows: winget install yt-dlp.yt-dlp / macOS: brew install yt-dlp / どこでも: uv tool install yt-dlp"
        }
        _ => "各 OS のパッケージマネージャーで導入してください",
    };
    format!(
        "`{tool}` が見つかりません。Bad Apple!! の再生に必要です。\n  導入方法: {install}\n  導入後に `{tool} --version` で確認してください。"
    )
}

/// Convert a video aspect ratio into the fixed size of extracted gray frames.
pub fn extract_dimensions(aspect: f64) -> (u32, u32) {
    let aspect = if aspect.is_finite() && aspect > 0.0 {
        aspect
    } else {
        4.0 / 3.0
    };
    let even = |value: f64| -> u32 {
        let rounded = value.round().max(2.0) as u32;
        rounded - rounded % 2
    };
    if aspect >= 1.0 {
        (EXTRACT_WIDTH, even(f64::from(EXTRACT_WIDTH) / aspect))
    } else {
        (even(f64::from(EXTRACT_WIDTH) * aspect), EXTRACT_WIDTH)
    }
}

/// Parse `ffprobe -of csv=p=0` output such as `320,240`.
pub fn parse_probe_size(stdout: &str) -> Option<(u32, u32)> {
    let line = stdout
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())?;
    let mut parts = line.split(',');
    let width = parts.next()?.trim().parse().ok()?;
    let height = parts.next()?.trim().parse().ok()?;
    if width == 0 || height == 0 {
        return None;
    }
    Some((width, height))
}

/// Arguments for `ffprobe` (video stream size only).
pub fn probe_args(path: &Path) -> Vec<String> {
    vec![
        "-v".into(),
        "error".into(),
        "-select_streams".into(),
        "v:0".into(),
        "-show_entries".into(),
        "stream=width,height".into(),
        "-of".into(),
        "csv=p=0".into(),
        path.display().to_string(),
    ]
}

/// Arguments for the frame stream: raw video at `fps` to stdout.
pub fn frame_args(
    path: &Path,
    width: u32,
    height: u32,
    fps: f64,
    format: PixelFormat,
) -> Vec<String> {
    vec![
        "-nostdin".into(),
        "-v".into(),
        "error".into(),
        "-i".into(),
        path.display().to_string(),
        "-an".into(),
        "-vf".into(),
        format!("scale={width}:{height}"),
        "-r".into(),
        format!("{fps}"),
        "-f".into(),
        "rawvideo".into(),
        "-pix_fmt".into(),
        format.ffmpeg_name().into(),
        "-".into(),
    ]
}

/// Arguments for extracting a WAV track.
pub fn wav_args(path: &Path, out: &Path) -> Vec<String> {
    vec![
        "-nostdin".into(),
        "-v".into(),
        "error".into(),
        "-y".into(),
        "-i".into(),
        path.display().to_string(),
        "-vn".into(),
        "-acodec".into(),
        "pcm_s16le".into(),
        "-ar".into(),
        "44100".into(),
        "-ac".into(),
        "2".into(),
        out.display().to_string(),
    ]
}

/// Arguments for downloading the source video once into the cache directory.
pub fn download_args(url: &str, dir: &Path) -> Vec<String> {
    vec![
        "--no-playlist".into(),
        "--no-warnings".into(),
        "-o".into(),
        dir.join("video.%(ext)s").display().to_string(),
        url.to_string(),
    ]
}

/// Run a command, turning "not found" into a friendly, actionable error.
fn spawn_tool(tool: &str, args: &[String]) -> Result<Child> {
    Command::new(tool)
        .args(args)
        .stdin(Stdio::null())
        .spawn()
        .map_err(|error| {
            if error.kind() == ErrorKind::NotFound {
                anyhow!(missing_tool_hint(tool))
            } else {
                anyhow!("`{tool}` を起動できませんでした: {error}")
            }
        })
}

fn stderr_excerpt(bytes: &[u8], limit: usize) -> String {
    let text = String::from_utf8_lossy(bytes);
    let text = text.trim();
    let start = text.len().saturating_sub(limit);
    text[start..].to_string()
}

/// Measure the video aspect ratio with `ffprobe`; `None` when unavailable.
pub fn probe_aspect(path: &Path) -> Option<f64> {
    let output = Command::new("ffprobe")
        .args(probe_args(path))
        .stdin(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let (width, height) = parse_probe_size(&String::from_utf8_lossy(&output.stdout))?;
    Some(crate::geometry::aspect_from_size(width, height))
}

/// Download the video into `dir` with `yt-dlp`.
pub fn download(url: &str, dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir)
        .with_context(|| format!("キャッシュフォルダーを作れませんでした: {}", dir.display()))?;
    eprintln!("動画を取得しています: {url}");
    let mut child = spawn_tool("yt-dlp", &download_args(url, dir))?;
    let status = child.wait().context("yt-dlp の終了を待てませんでした")?;
    if !status.success() {
        bail!(
            "動画の取得に失敗しました（yt-dlp 終了コード {:?}）。URL が正しいか、ネットワーク接続を確認してください。--file でローカル動画を指定することもできます。",
            status.code()
        );
    }
    Ok(())
}

/// Download `url` into a staging folder inside `dir`, then install it only
/// once the download succeeded. An existing cache is left untouched on failure.
pub fn download_replacing(url: &str, dir: &Path) -> Result<PathBuf> {
    std::fs::create_dir_all(dir)
        .with_context(|| format!("キャッシュフォルダーを作れませんでした: {}", dir.display()))?;
    let staging = tempfile::Builder::new()
        .prefix(".download-")
        .tempdir_in(dir)
        .context("取得用の一時フォルダーを作れませんでした")?;
    download(url, staging.path())?;
    let downloaded = crate::cache::find_video(staging.path()).ok_or_else(|| {
        anyhow!(
            "取得した動画が見つかりません（yt-dlp の出力を確認してください）: {}",
            staging.path().display()
        )
    })?;
    crate::cache::clear_media(dir)?;
    let video = crate::cache::install_video(dir, &downloaded)?;
    crate::cache::write_source(dir, url)?;
    Ok(video)
}

/// Extract the audio track of `path` into `out` as WAV.
pub fn extract_wav(path: &Path, out: &Path) -> Result<()> {
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("音声の保存先を作れませんでした: {}", parent.display()))?;
    }
    let mut child = spawn_tool("ffmpeg", &wav_args(path, out))?;
    let status = child.wait().context("ffmpeg の終了を待てませんでした")?;
    if !status.success() || !out.is_file() {
        bail!(
            "音声の抽出に失敗しました（ffmpeg 終了コード {:?}）。--no-audio で映像だけ再生できます。",
            status.code()
        );
    }
    Ok(())
}

/// Streaming raw frames out of ffmpeg's stdout, in `PixelFormat`.
pub struct FrameStream {
    child: Child,
    stdout: BufReader<ChildStdout>,
    stderr: Option<std::thread::JoinHandle<String>>,
    width: u32,
    height: u32,
    format: PixelFormat,
}

impl FrameStream {
    /// Start `ffmpeg` and stream frames of `width` x `height` in `format`.
    pub fn spawn(
        path: &Path,
        width: u32,
        height: u32,
        fps: f64,
        format: PixelFormat,
    ) -> Result<Self> {
        let mut command = Command::new("ffmpeg");
        command
            .args(frame_args(path, width, height, fps, format))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn().map_err(|error| {
            if error.kind() == ErrorKind::NotFound {
                anyhow!(missing_tool_hint("ffmpeg"))
            } else {
                anyhow!("`ffmpeg` を起動できませんでした: {error}")
            }
        })?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| anyhow!("ffmpeg の出力を開けませんでした"))?;
        let mut stderr_pipe = child
            .stderr
            .take()
            .ok_or_else(|| anyhow!("ffmpeg のログを開けませんでした"))?;
        let stderr = std::thread::spawn(move || {
            let mut buffer = Vec::new();
            let _ = stderr_pipe.read_to_end(&mut buffer);
            String::from_utf8_lossy(&buffer).to_string()
        });
        Ok(Self {
            child,
            stdout: BufReader::with_capacity(frame_len(width, height, format) * 2, stdout),
            stderr: Some(stderr),
            width,
            height,
            format,
        })
    }

    /// Bytes one frame of this stream occupies.
    pub fn frame_len(&self) -> usize {
        frame_len(self.width, self.height, self.format)
    }

    /// Read the next frame, or `None` at the end of the video.
    pub fn read_frame(&mut self) -> Result<Option<Vec<u8>>> {
        let mut frame = vec![0u8; self.frame_len()];
        match self.stdout.read_exact(&mut frame) {
            Ok(()) => Ok(Some(frame)),
            Err(error) if error.kind() == ErrorKind::UnexpectedEof => Ok(None),
            Err(error) => Err(error).context("ffmpeg からのフレーム読み取りに失敗しました"),
        }
    }

    /// stderr text collected from ffmpeg so far (for error reports).
    pub fn finish(mut self) -> Result<()> {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(handle) = self.stderr.take() {
            let text = handle.join().unwrap_or_default();
            if !text.trim().is_empty() {
                eprintln!("ffmpeg: {}", stderr_excerpt(text.as_bytes(), 800));
            }
        }
        Ok(())
    }
}

impl Drop for FrameStream {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(handle) = self.stderr.take() {
            let _ = handle.join();
        }
    }
}

/// Where downloaded cache files live, resolved at runtime.
pub fn runtime_cache_dir() -> Result<PathBuf> {
    let xdg = std::env::var_os("XDG_DATA_HOME").filter(|value| !value.is_empty());
    let os_data = dirs::data_dir();
    crate::cache::resolve_cache_dir(xdg.as_deref().map(Path::new), os_data.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_size_parsing() {
        assert_eq!(parse_probe_size("320,240\n"), Some((320, 240)));
        assert_eq!(parse_probe_size(" 1920,1080 "), Some((1920, 1080)));
        assert_eq!(parse_probe_size("320x240"), None);
        assert_eq!(parse_probe_size("0,240"), None);
        assert_eq!(parse_probe_size(""), None);
    }

    #[test]
    fn extract_dimensions_keeps_aspect_and_is_even() {
        assert_eq!(extract_dimensions(4.0 / 3.0), (320, 240));
        assert_eq!(extract_dimensions(16.0 / 9.0), (320, 180));
        assert_eq!(extract_dimensions(1.0), (320, 320));
        let (w, h) = extract_dimensions(9.0 / 16.0);
        assert_eq!(h, 320);
        assert_eq!(w % 2, 0);
        assert!((f64::from(w) / 320.0 - 9.0 / 16.0).abs() < 0.02);
        assert_eq!(extract_dimensions(f64::NAN), (320, 240));
    }

    #[test]
    fn frame_args_request_gray_rawvideo() {
        let args = frame_args(Path::new("in.mp4"), 320, 240, 30.0, PixelFormat::Gray);
        let joined = args.join(" ");
        assert!(joined.contains("-i in.mp4"));
        assert!(joined.contains("scale=320:240"));
        assert!(joined.contains("rawvideo"));
        assert!(joined.contains("-pix_fmt gray"));
        assert!(args.last().unwrap() == "-");
    }

    #[test]
    fn frame_args_request_rgb24_in_color_mode() {
        let args = frame_args(Path::new("in.mp4"), 320, 240, 30.0, PixelFormat::Rgb24);
        let joined = args.join(" ");
        assert!(joined.contains("-pix_fmt rgb24"), "args: {joined}");
        assert!(!joined.contains("gray"), "args: {joined}");
        assert!(joined.contains("scale=320:240"));
    }

    #[test]
    fn pixel_format_follows_the_color_flag() {
        assert_eq!(PixelFormat::from_color(false), PixelFormat::Gray);
        assert_eq!(PixelFormat::from_color(true), PixelFormat::Rgb24);
        assert_eq!(PixelFormat::Gray.ffmpeg_name(), "gray");
        assert_eq!(PixelFormat::Rgb24.ffmpeg_name(), "rgb24");
    }

    #[test]
    fn frame_len_matches_pixel_format() {
        assert_eq!(frame_len(320, 240, PixelFormat::Gray), 320 * 240);
        assert_eq!(frame_len(320, 240, PixelFormat::Rgb24), 320 * 240 * 3);
    }

    #[test]
    fn wav_args_extract_pcm() {
        let args = wav_args(Path::new("in.mp4"), Path::new("out.wav"));
        let joined = args.join(" ");
        assert!(joined.contains("-vn"));
        assert!(joined.contains("pcm_s16le"));
        assert!(joined.ends_with("out.wav"));
    }

    #[test]
    fn download_args_write_video_template_in_cache() {
        let args = download_args("https://example.com/v", Path::new("/cache"));
        assert!(args[0] == "--no-playlist");
        assert!(args.iter().any(|arg| arg.contains("video.%(ext)s")));
        assert_eq!(args.last().unwrap(), "https://example.com/v");
    }

    #[test]
    fn missing_tool_hint_mentions_install() {
        let hint = missing_tool_hint("ffmpeg");
        assert!(hint.contains("ffmpeg"));
        assert!(hint.contains("brew install ffmpeg"));
        let hint = missing_tool_hint("yt-dlp");
        assert!(hint.contains("yt-dlp"));
    }
}
