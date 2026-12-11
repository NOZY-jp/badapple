//! Command line interface.

use anyhow::{bail, Result};
use clap::Parser;
use std::path::PathBuf;

/// Default source video: the original Bad Apple!! shadow art video.
pub const DEFAULT_URL: &str = "https://www.youtube.com/watch?v=FtutLA63Cp8";
/// Default playback frame rate.
pub const DEFAULT_FPS: f64 = 30.0;
/// Default binarization threshold (0..=255).
pub const DEFAULT_THRESHOLD: u8 = 128;
/// Default initial volume (0.0..=1.0).
pub const DEFAULT_VOLUME: f32 = 0.4;

/// Pick the source URL: the flag, then `BADAPPLE_URL`, then the default.
pub fn resolve_url(flag: Option<&str>, env: Option<&str>) -> String {
    [flag, env]
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|value| !value.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| DEFAULT_URL.to_string())
}

fn parse_fps(value: &str) -> Result<f64, String> {
    let fps: f64 = value
        .trim()
        .parse()
        .map_err(|_| format!("フレームレートは数値で指定してください（例: --fps 30）: {value}"))?;
    if !fps.is_finite() || fps <= 0.0 {
        return Err(format!(
            "フレームレートは 0 より大きい有限の数値にしてください: {value}"
        ));
    }
    Ok(fps)
}

fn parse_volume(value: &str) -> Result<f32, String> {
    let volume: f32 = value.trim().parse().map_err(|_| {
        format!("音量は数値で指定してください（0.0〜1.0、例: --volume 0.4）: {value}")
    })?;
    if !volume.is_finite() || !(0.0..=1.0).contains(&volume) {
        return Err(format!(
            "音量は 0.0 〜 1.0 の範囲で指定してください: {value}"
        ));
    }
    Ok(volume)
}

/// Play Bad Apple!! as black and white squares in the terminal.
#[derive(Debug, Clone, Parser)]
#[command(
    name = "badapple",
    version,
    about = "端末サイズに合わせた白黒四角で Bad Apple!! を再生する",
    long_about = None
)]
pub struct Cli {
    /// 再生するローカル動画ファイル（キャッシュもネット取得も使わない）
    #[arg(long, value_name = "PATH")]
    pub file: Option<PathBuf>,

    /// 取得元の動画 URL（未指定なら環境変数 BADAPPLE_URL、なければ既定の Bad Apple!!）
    #[arg(long, value_name = "URL")]
    pub url: Option<String>,

    /// 再生フレームレート
    #[arg(long, default_value_t = DEFAULT_FPS, value_name = "FPS", value_parser = parse_fps)]
    pub fps: f64,

    /// 白黒二値化のしきい値（0..=255、モノクロ再生時のみ有効）
    #[arg(long, default_value_t = DEFAULT_THRESHOLD, value_name = "0-255")]
    pub threshold: u8,

    /// 動画本来の色で再生する（既定は軽量なモノクロ）
    #[arg(long)]
    pub color: bool,

    /// 音声なしで再生する
    #[arg(long)]
    pub no_audio: bool,

    /// 初期音量（0.0..=1.0）
    #[arg(long, default_value_t = DEFAULT_VOLUME, value_name = "0.0-1.0", value_parser = parse_volume)]
    pub volume: f32,

    /// ローカルキャッシュを取得し直す
    #[arg(long)]
    pub refresh: bool,
}

impl Cli {
    /// Source URL after applying the flag, the environment and the default.
    pub fn source_url(&self) -> String {
        let from_env = std::env::var("BADAPPLE_URL").ok();
        resolve_url(self.url.as_deref(), from_env.as_deref())
    }

    /// Reject option combinations that cannot work. `--threshold` is not an
    /// error with `--color`: it is simply unused, so the flag stays combinable.
    pub fn validate(&self) -> Result<()> {
        if self.file.is_some() && self.refresh {
            bail!("--refresh は --file と一緒に使えません（--file はキャッシュを使わないため）");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Cli, clap::Error> {
        Cli::try_parse_from(std::iter::once("badapple").chain(args.iter().copied()))
    }

    #[test]
    fn defaults_match_the_spec() {
        let cli = parse(&[]).unwrap();
        assert!(cli.file.is_none());
        assert!(cli.url.is_none());
        assert_eq!(cli.fps, 30.0);
        assert_eq!(cli.threshold, 128);
        assert!(!cli.color);
        assert!(!cli.no_audio);
        assert_eq!(cli.volume, 0.4);
        assert!(!cli.refresh);
    }

    #[test]
    fn all_options_parse() {
        let cli = parse(&[
            "--file",
            "movie.mp4",
            "--fps",
            "24",
            "--threshold",
            "200",
            "--no-audio",
            "--volume",
            "0.8",
        ])
        .unwrap();
        assert_eq!(cli.file.unwrap(), PathBuf::from("movie.mp4"));
        assert_eq!(cli.fps, 24.0);
        assert_eq!(cli.threshold, 200);
        assert!(cli.no_audio);
        assert_eq!(cli.volume, 0.8);
    }

    #[test]
    fn url_resolution_prefers_flag_then_default() {
        let cli = parse(&["--url", "https://example.com/v"]).unwrap();
        let from_env = std::env::var("BADAPPLE_URL").ok();
        assert_eq!(
            resolve_url(cli.url.as_deref(), from_env.as_deref()),
            "https://example.com/v"
        );
    }

    #[test]
    fn url_resolution_table() {
        assert_eq!(resolve_url(Some("a"), Some("b")), "a");
        assert_eq!(resolve_url(None, Some("b")), "b");
        assert_eq!(resolve_url(None, None), DEFAULT_URL);
        assert_eq!(resolve_url(Some("  "), Some("b")), "b");
        assert_eq!(resolve_url(None, Some("   ")), DEFAULT_URL);
    }

    #[test]
    fn zero_fps_is_rejected() {
        assert!(parse(&["--fps", "0"]).is_err());
        assert!(parse(&["--fps", "-30"]).is_err());
        assert!(parse(&["--fps", "abc"]).is_err());
        assert!(parse(&["--fps", "nan"]).is_err());
        assert!(parse(&["--fps", "inf"]).is_err());
    }

    #[test]
    fn volume_is_clamped_to_range() {
        assert!(parse(&["--volume", "1.5"]).is_err());
        assert!(parse(&["--volume", "-0.1"]).is_err());
        assert_eq!(parse(&["--volume", "0"]).unwrap().volume, 0.0);
        assert_eq!(parse(&["--volume", "1"]).unwrap().volume, 1.0);
    }

    #[test]
    fn threshold_must_fit_in_a_byte() {
        assert!(parse(&["--threshold", "256"]).is_err());
        assert_eq!(parse(&["--threshold", "0"]).unwrap().threshold, 0);
        assert_eq!(parse(&["--threshold", "255"]).unwrap().threshold, 255);
    }

    #[test]
    fn color_is_off_by_default() {
        assert!(!parse(&[]).unwrap().color);
    }

    #[test]
    fn color_flag_turns_color_on() {
        assert!(parse(&["--color"]).unwrap().color);
    }

    #[test]
    fn threshold_is_accepted_and_ignored_with_color() {
        let cli = parse(&["--color", "--threshold", "200"]).unwrap();
        assert!(cli.color);
        assert_eq!(cli.threshold, 200);
        assert!(
            cli.validate().is_ok(),
            "--color must not turn --threshold into an error"
        );
    }

    #[test]
    fn help_documents_color_and_monochrome_threshold() {
        use clap::CommandFactory;
        let help = Cli::command().render_help().to_string();
        assert!(help.contains("--color"), "help must list --color: {help}");
        let threshold_line = help
            .lines()
            .find(|line| line.contains("--threshold"))
            .expect("help must list --threshold");
        assert!(
            threshold_line.contains("モノクロ"),
            "threshold help must say it is monochrome only: {threshold_line}"
        );
    }

    #[test]
    fn refresh_with_file_is_rejected_by_validate() {
        let cli = parse(&["--file", "movie.mp4", "--refresh"]).unwrap();
        assert!(cli.validate().is_err());
        assert!(parse(&["--file", "movie.mp4"]).unwrap().validate().is_ok());
        assert!(parse(&["--refresh"]).unwrap().validate().is_ok());
    }
}
