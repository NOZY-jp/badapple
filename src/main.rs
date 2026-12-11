//! `badapple`: play Bad Apple!! as terminal-sized black and white squares,
//! with the audio track in sync.

mod audio;
mod cache;
mod cli;
mod geometry;
mod media;
mod pacing;
mod screen;
mod term;

use anyhow::{anyhow, bail, Context, Result};
use clap::Parser;
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use cli::Cli;

fn main() {
    let cli = Cli::parse();
    if let Err(error) = run(cli) {
        eprintln!("エラー: {error:?}");
        std::process::exit(1);
    }
}

/// The video to play and, when audio is on, the WAV to play with it.
struct Sources {
    video: PathBuf,
    wav: Option<PathBuf>,
    /// Keeps a temporary audio file alive for `--file` playback.
    _temp: Option<tempfile::TempDir>,
}

fn prepare_sources(cli: &Cli) -> Result<Sources> {
    if let Some(file) = &cli.file {
        if !file.is_file() {
            bail!(
                "動画ファイルが見つかりません: {}（パスを確認してください）",
                file.display()
            );
        }
        let mut wav = None;
        let mut temp = None;
        if !cli.no_audio {
            let dir = tempfile::Builder::new()
                .prefix("badapple-audio")
                .tempdir()
                .context("一時フォルダーを作れませんでした")?;
            let out = dir.path().join(cache::AUDIO_FILE);
            match media::extract_wav(file, &out) {
                Ok(()) => {
                    wav = Some(out);
                    temp = Some(dir);
                }
                Err(error) => {
                    eprintln!("注意: 音声を用意できなかったため映像だけ再生します: {error}");
                }
            }
        }
        return Ok(Sources {
            video: file.clone(),
            wav,
            _temp: temp,
        });
    }

    let dir = media::runtime_cache_dir()?;
    let requested = cli.source_url();
    let acquired = acquire_video(&dir, &requested, cli.refresh, media::download_replacing)?;
    let video = acquired.video;
    let mut wav = None;
    if !cli.no_audio {
        let path = cache::audio_path(&dir);
        if cache::audio_needs_extract(acquired.reused, cache::is_cached(&dir)) {
            media::extract_wav(&video, &path)?;
        }
        wav = Some(path);
    }
    Ok(Sources {
        video,
        wav,
        _temp: None,
    })
}

/// The video to play and whether it came from the existing cache.
struct Acquired {
    video: PathBuf,
    reused: bool,
}

/// Cache decision for a playback run. The default URL lives in the CLI layer,
/// so the cache module stays free of it.
fn decide_cache(dir: &Path, requested: &str) -> cache::SourceDecision {
    cache::decide_source(dir, requested, cli::DEFAULT_URL)
}

/// Play from the cache when it matches `requested`, otherwise download. The
/// download step is injected so the branch is testable without ffmpeg/yt-dlp.
fn acquire_video(
    dir: &Path,
    requested: &str,
    refresh: bool,
    download: impl FnOnce(&str, &Path) -> Result<PathBuf>,
) -> Result<Acquired> {
    cache::clean_staging(dir);
    let decision = if refresh {
        cache::SourceDecision::Refetch
    } else {
        decide_cache(dir, requested)
    };
    match decision {
        cache::SourceDecision::Reuse => {
            let video = cache::find_video(dir).ok_or_else(|| {
                anyhow!(
                    "キャッシュの動画を見つけられませんでした: {}",
                    dir.display()
                )
            })?;
            Ok(Acquired {
                video,
                reused: true,
            })
        }
        cache::SourceDecision::Refetch => {
            let video = download(requested, dir)?;
            Ok(Acquired {
                video,
                reused: false,
            })
        }
    }
}

fn run(cli: Cli) -> Result<()> {
    cli.validate()?;
    let sources = prepare_sources(&cli)?;
    let aspect = media::probe_aspect(&sources.video).unwrap_or(geometry::DEFAULT_ASPECT_RATIO);
    play(&cli, &sources, aspect)
}

/// Playback commands a key press can ask for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KeyCommand {
    Quit,
    TogglePause,
    ToggleMute,
    VolumeUp,
    VolumeDown,
    Ignore,
}

/// Map a key press to a playback command.
fn key_command(key: &KeyEvent) -> KeyCommand {
    let control = key.modifiers.contains(KeyModifiers::CONTROL);
    match key.code {
        KeyCode::Esc => KeyCommand::Quit,
        KeyCode::Char('c') if control => KeyCommand::Quit,
        KeyCode::Char('q') => KeyCommand::Quit,
        KeyCode::Char(' ') => KeyCommand::TogglePause,
        KeyCode::Char('m') => KeyCommand::ToggleMute,
        KeyCode::Char('+') | KeyCode::Char('=') | KeyCode::Up => KeyCommand::VolumeUp,
        KeyCode::Char('-') | KeyCode::Char('_') | KeyCode::Down => KeyCommand::VolumeDown,
        _ => KeyCommand::Ignore,
    }
}

/// Apply a command to the playback state. Returns false to stop playback.
fn apply_command(
    command: KeyCommand,
    audio: &mut Option<audio::Audio>,
    volume: &mut f32,
    pause_started: &mut Option<Instant>,
    paused_total: &mut Duration,
) -> bool {
    match command {
        KeyCommand::Quit => return false,
        KeyCommand::TogglePause => {
            if let Some(start) = pause_started.take() {
                *paused_total += start.elapsed();
            } else {
                *pause_started = Some(Instant::now());
            }
            if let Some(audio) = audio {
                audio.set_paused(pause_started.is_some());
            }
        }
        KeyCommand::ToggleMute => {
            if let Some(audio) = audio {
                audio.toggle_mute();
            }
        }
        KeyCommand::VolumeUp | KeyCommand::VolumeDown => {
            let step = if command == KeyCommand::VolumeUp {
                audio::VOLUME_STEP
            } else {
                -audio::VOLUME_STEP
            };
            *volume = audio::stepped_volume(*volume, step);
            if let Some(audio) = audio {
                audio.set_volume(*volume);
            }
        }
        KeyCommand::Ignore => {}
    }
    true
}

/// Turn one raw frame into the ANSI text for the current grid. The monochrome
/// path never touches RGB data: only the color flag allocates a color buffer.
fn frame_text(
    frame: &[u8],
    frame_w: usize,
    frame_h: usize,
    grid_w: usize,
    grid_h: usize,
    color: bool,
    threshold: u8,
) -> String {
    if color {
        let rgb = screen::resize_rgb(frame, frame_w, frame_h, grid_w, grid_h);
        screen::render_color(&rgb, grid_w, grid_h)
    } else {
        let grid = screen::to_grid(frame, frame_w, frame_h, grid_w, grid_h, threshold);
        screen::render(&grid, grid_w, grid_h)
    }
}

fn play(cli: &Cli, sources: &Sources, aspect: f64) -> Result<()> {
    let (frame_w, frame_h) = media::extract_dimensions(aspect);
    let format = media::PixelFormat::from_color(cli.color);
    let mut frames = media::FrameStream::spawn(&sources.video, frame_w, frame_h, cli.fps, format)?;

    let mut terminal = term::Terminal::new()?;
    let (cols, rows) = terminal.size();
    let (mut grid_w, mut grid_h) = geometry::grid_size(cols, rows, aspect);

    let mut audio = match &sources.wav {
        Some(path) => match audio::Audio::play(path, cli.volume) {
            Ok(audio) => Some(audio),
            Err(error) => {
                eprintln!("注意: 音声を再生できませんでした（映像のみ続けます）: {error}");
                None
            }
        },
        None => None,
    };
    let mut volume = cli.volume;

    let origin = Instant::now();
    let mut paused_total = Duration::ZERO;
    let mut pause_started: Option<Instant> = None;
    let mut frame_index: u64 = 0;

    let mut stdout = std::io::stdout();
    let mut buffer = String::new();

    'playback: loop {
        if terminal.is_interactive() {
            while event::poll(Duration::ZERO).unwrap_or(false) {
                match event::read() {
                    Ok(Event::Key(key))
                        if matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat) =>
                    {
                        let command = key_command(&key);
                        let keep_playing = apply_command(
                            command,
                            &mut audio,
                            &mut volume,
                            &mut pause_started,
                            &mut paused_total,
                        );
                        if !keep_playing {
                            break 'playback;
                        }
                    }
                    Ok(Event::Resize(new_cols, new_rows)) => {
                        let (w, h) = geometry::grid_size(new_cols, new_rows, aspect);
                        grid_w = w;
                        grid_h = h;
                    }
                    _ => {}
                }
            }
        }

        let paused_now = pause_started
            .map(|start| start.elapsed())
            .unwrap_or_default();
        let elapsed = origin.elapsed().saturating_sub(paused_total + paused_now);
        if pause_started.is_some() {
            std::thread::sleep(Duration::from_millis(20));
            continue;
        }

        match pacing::pace(elapsed, frame_index, cli.fps) {
            pacing::Pace::Wait(wait) => {
                std::thread::sleep(wait.min(Duration::from_millis(20)));
                continue;
            }
            pacing::Pace::Skip => {
                if frames.read_frame()?.is_none() {
                    break;
                }
                frame_index += 1;
                // Catch up without drawing frames we are already late for.
                let target = pacing::frame_count(elapsed, cli.fps);
                while frame_index < target {
                    if frames.read_frame()?.is_none() {
                        break;
                    }
                    frame_index += 1;
                }
                continue;
            }
            pacing::Pace::Draw => {}
        }

        let Some(frame) = frames.read_frame()? else {
            break;
        };
        buffer.clear();
        buffer.push_str(&frame_text(
            &frame,
            frame_w as usize,
            frame_h as usize,
            grid_w as usize,
            grid_h as usize,
            cli.color,
            cli.threshold,
        ));
        stdout
            .write_all(buffer.as_bytes())
            .context("端末への描画に失敗しました")?;
        stdout.flush().context("端末への描画に失敗しました")?;
        frame_index += 1;
    }

    if let Some(audio) = &audio {
        audio.stop();
    }
    let _ = frames.finish();
    terminal.restore();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn quit_keys() {
        assert_eq!(key_command(&key(KeyCode::Char('q'))), KeyCommand::Quit);
        assert_eq!(key_command(&key(KeyCode::Esc)), KeyCommand::Quit);
        assert_eq!(
            key_command(&KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            KeyCommand::Quit
        );
        assert_eq!(
            key_command(&key(KeyCode::Char('c'))),
            KeyCommand::Ignore,
            "plain c must not quit"
        );
    }

    #[test]
    fn pause_mute_and_volume_keys() {
        assert_eq!(
            key_command(&key(KeyCode::Char(' '))),
            KeyCommand::TogglePause
        );
        assert_eq!(
            key_command(&key(KeyCode::Char('m'))),
            KeyCommand::ToggleMute
        );
        for code in [KeyCode::Char('+'), KeyCode::Char('='), KeyCode::Up] {
            assert_eq!(key_command(&key(code)), KeyCommand::VolumeUp);
        }
        for code in [KeyCode::Char('-'), KeyCode::Char('_'), KeyCode::Down] {
            assert_eq!(key_command(&key(code)), KeyCommand::VolumeDown);
        }
        assert_eq!(key_command(&key(KeyCode::Char('x'))), KeyCommand::Ignore);
    }

    #[test]
    fn monochrome_frames_stay_256_color() {
        let frame = vec![128u8; 4 * 4];
        let out = frame_text(&frame, 4, 4, 2, 2, false, 128);
        assert!(!out.contains("\x1b[48;2;"), "mono must stay 256-color");
        assert!(out.contains("\x1b[48;5;"));
    }

    #[test]
    fn color_frames_use_truecolor_backgrounds() {
        let frame = vec![200u8; 4 * 4 * 3];
        let out = frame_text(&frame, 4, 4, 2, 2, true, 128);
        assert!(out.contains("\x1b[48;2;200;200;200m"), "out: {out:?}");
        assert!(!out.contains("\x1b[48;5;"));
    }

    #[test]
    fn color_flag_selects_the_rgb24_stream() {
        assert_eq!(
            media::PixelFormat::from_color(false),
            media::PixelFormat::Gray
        );
        assert_eq!(
            media::PixelFormat::from_color(true),
            media::PixelFormat::Rgb24
        );
    }

    fn seed_video(dir: &Path, source: Option<&str>) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("video.webm"), b"old").unwrap();
        if let Some(url) = source {
            cache::write_source(dir, url).unwrap();
        }
    }

    /// A stand-in for `media::download_replacing` that never touches the network.
    fn fake_download(video: &'static [u8]) -> impl FnOnce(&str, &Path) -> Result<PathBuf> {
        move |url, dir| {
            cache::clear_media(dir)?;
            let path = dir.join("video.mp4");
            std::fs::write(&path, video).unwrap();
            cache::write_source(dir, url)?;
            Ok(path)
        }
    }

    fn never_download(_: &str, _: &Path) -> Result<PathBuf> {
        panic!("the cache matched, so no download may run");
    }

    #[test]
    fn acquire_reuses_a_cache_with_the_same_source() {
        let dir = tempfile::tempdir().unwrap();
        seed_video(dir.path(), Some(cli::DEFAULT_URL));
        let acquired = acquire_video(dir.path(), cli::DEFAULT_URL, false, never_download).unwrap();
        assert!(acquired.reused);
        assert_eq!(acquired.video, dir.path().join("video.webm"));
    }

    #[test]
    fn acquire_refetches_when_the_source_changed() {
        let dir = tempfile::tempdir().unwrap();
        seed_video(dir.path(), Some("https://example.com/old"));
        let acquired = acquire_video(
            dir.path(),
            "https://example.com/new",
            false,
            fake_download(b"new"),
        )
        .unwrap();
        assert!(!acquired.reused);
        assert_eq!(acquired.video, dir.path().join("video.mp4"));
        assert_eq!(std::fs::read(&acquired.video).unwrap(), b"new");
        assert_eq!(
            cache::read_source(dir.path()).as_deref(),
            Some("https://example.com/new")
        );
    }

    #[test]
    fn acquire_reuses_a_legacy_cache_for_the_default_url() {
        let dir = tempfile::tempdir().unwrap();
        seed_video(dir.path(), None);
        let acquired = acquire_video(dir.path(), cli::DEFAULT_URL, false, never_download).unwrap();
        assert!(acquired.reused);
        assert_eq!(acquired.video, dir.path().join("video.webm"));
    }

    #[test]
    fn acquire_refetches_a_legacy_cache_for_an_explicit_url() {
        let dir = tempfile::tempdir().unwrap();
        seed_video(dir.path(), None);
        let acquired = acquire_video(
            dir.path(),
            "https://example.com/explicit",
            false,
            fake_download(b"new"),
        )
        .unwrap();
        assert!(!acquired.reused);
        assert_eq!(acquired.video, dir.path().join("video.mp4"));
        assert_eq!(
            cache::read_source(dir.path()).as_deref(),
            Some("https://example.com/explicit")
        );
    }

    #[test]
    fn acquire_downloads_when_there_is_no_cache_at_all() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path()).unwrap();
        let acquired =
            acquire_video(dir.path(), cli::DEFAULT_URL, false, fake_download(b"new")).unwrap();
        assert!(!acquired.reused);
        assert_eq!(std::fs::read(&acquired.video).unwrap(), b"new");
    }

    #[test]
    fn refresh_downloads_even_when_the_source_matches() {
        let dir = tempfile::tempdir().unwrap();
        seed_video(dir.path(), Some(cli::DEFAULT_URL));
        let acquired =
            acquire_video(dir.path(), cli::DEFAULT_URL, true, fake_download(b"new")).unwrap();
        assert!(!acquired.reused);
        assert_eq!(std::fs::read(&acquired.video).unwrap(), b"new");
    }

    #[test]
    fn apply_command_tracks_pause_and_volume_without_audio() {
        let mut audio = None;
        let mut volume = 0.4f32;
        let mut pause_started = None;
        let mut paused_total = Duration::ZERO;

        assert!(apply_command(
            KeyCommand::TogglePause,
            &mut audio,
            &mut volume,
            &mut pause_started,
            &mut paused_total,
        ));
        assert!(pause_started.is_some());
        std::thread::sleep(Duration::from_millis(5));
        assert!(apply_command(
            KeyCommand::TogglePause,
            &mut audio,
            &mut volume,
            &mut pause_started,
            &mut paused_total,
        ));
        assert!(pause_started.is_none());
        assert!(paused_total >= Duration::from_millis(5));

        assert!(apply_command(
            KeyCommand::VolumeUp,
            &mut audio,
            &mut volume,
            &mut pause_started,
            &mut paused_total,
        ));
        assert!((volume - 0.5).abs() < 1e-6);
        assert!(apply_command(
            KeyCommand::VolumeDown,
            &mut audio,
            &mut volume,
            &mut pause_started,
            &mut paused_total,
        ));
        assert!((volume - 0.4).abs() < 1e-6);
        assert!(!apply_command(
            KeyCommand::Quit,
            &mut audio,
            &mut volume,
            &mut pause_started,
            &mut paused_total,
        ));
    }
}
