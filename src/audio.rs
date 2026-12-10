//! Audio playback with rodio: extracted WAV, low default volume, mute,
//! pause/resume and live volume changes.

use anyhow::{Context, Result};
use rodio::{Decoder, OutputStream, Sink};
use std::fs::File;
use std::io::BufReader;
use std::path::Path;

/// Smallest volume step used by the volume keys.
pub const VOLUME_STEP: f32 = 0.1;

/// Volume after one step, clamped to 0.0..=1.0.
pub fn stepped_volume(current: f32, delta: f32) -> f32 {
    (current + delta).clamp(0.0, 1.0)
}

/// A running audio sink. Dropping it stops the sound.
pub struct Audio {
    sink: Sink,
    stream: OutputStream,
    volume: f32,
    muted: bool,
}

impl Audio {
    /// Decode `path` (WAV) and start playing it at `volume`.
    pub fn play(path: &Path, volume: f32) -> Result<Self> {
        let (stream, handle) = OutputStream::try_default().context(
            "音声デバイスを開けませんでした。`--no-audio` を付けると映像だけ再生できます",
        )?;
        let sink = Sink::try_new(&handle).context("音声出力を初期化できませんでした")?;
        let file = File::open(path)
            .with_context(|| format!("音声ファイルを開けませんでした: {}", path.display()))?;
        let source = Decoder::new(BufReader::new(file))
            .with_context(|| format!("音声ファイルを読めませんでした: {}", path.display()))?;
        let volume = volume.clamp(0.0, 1.0);
        sink.set_volume(volume);
        sink.append(source);
        Ok(Self {
            sink,
            stream,
            volume,
            muted: false,
        })
    }

    /// Current effective volume (0.0 while muted).
    pub fn volume(&self) -> f32 {
        if self.muted {
            0.0
        } else {
            self.volume
        }
    }

    /// Pause or resume playback.
    pub fn set_paused(&self, paused: bool) {
        if paused {
            self.sink.pause();
        } else {
            self.sink.play();
        }
    }

    /// Toggle mute, keeping the previous volume for unmuting.
    pub fn toggle_mute(&mut self) -> bool {
        self.muted = !self.muted;
        self.apply_volume();
        self.muted
    }

    /// Set the volume (0.0..=1.0) and unmute when it is raised.
    pub fn set_volume(&mut self, volume: f32) {
        self.volume = volume.clamp(0.0, 1.0);
        if self.volume > 0.0 {
            self.muted = false;
        }
        self.apply_volume();
    }

    fn apply_volume(&self) {
        self.sink.set_volume(self.volume());
    }

    /// Stop the sink (dropping it would do the same).
    pub fn stop(&self) {
        self.sink.stop();
    }
}

// Keep the output stream alive for as long as the sink is used.
impl Drop for Audio {
    fn drop(&mut self) {
        self.sink.stop();
        let _ = &self.stream;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stepped_volume_clamps() {
        assert!((stepped_volume(0.4, VOLUME_STEP) - 0.5).abs() < 1e-6);
        assert!((stepped_volume(0.4, -VOLUME_STEP) - 0.3).abs() < 1e-6);
        assert_eq!(stepped_volume(0.95, VOLUME_STEP), 1.0);
        assert_eq!(stepped_volume(0.05, -VOLUME_STEP), 0.0);
    }
}
