//! Frame pacing: decide whether to draw the next frame, skip it, or wait.

use std::time::Duration;

/// What to do with the frame at `frame_index` when `elapsed` time has passed
/// since playback started (paused time excluded).
#[derive(Debug, Clone, PartialEq)]
pub enum Pace {
    /// Playback is ahead of the frame: sleep this long, then re-check.
    Wait(Duration),
    /// Drawing this frame is on time.
    Draw,
    /// Playback is behind: drop this frame and move on without drawing.
    Skip,
}

/// Presentation time of frame `frame_index`.
pub fn frame_time(frame_index: u64, fps: f64) -> Duration {
    if !(fps.is_finite() && fps > 0.0) {
        return Duration::ZERO;
    }
    Duration::from_secs_f64(frame_index as f64 / fps)
}

/// How many frames `elapsed` covers at `fps`.
pub fn frame_count(elapsed: Duration, fps: f64) -> u64 {
    if !(fps.is_finite() && fps > 0.0) {
        return 0;
    }
    (elapsed.as_secs_f64() * fps).floor().max(0.0) as u64
}

/// Choose between waiting, drawing and skipping for `frame_index`.
pub fn pace(elapsed: Duration, frame_index: u64, fps: f64) -> Pace {
    let start = frame_time(frame_index, fps).as_secs_f64();
    let end = frame_time(frame_index.saturating_add(1), fps).as_secs_f64();
    let now = elapsed.as_secs_f64();
    const EPSILON: f64 = 1e-6;
    if now + EPSILON < start {
        Pace::Wait(Duration::from_secs_f64((start - now).max(0.0)))
    } else if now >= end {
        Pace::Skip
    } else {
        Pace::Draw
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    #[test]
    fn frame_time_uses_fps() {
        assert_eq!(frame_time(0, 30.0), Duration::ZERO);
        assert!((frame_time(3, 30.0).as_secs_f64() - 0.1).abs() < 1e-9);
    }

    #[test]
    fn frame_count_counts_finished_frames() {
        assert_eq!(frame_count(ms(0), 30.0), 0);
        assert_eq!(frame_count(ms(33), 30.0), 0);
        assert_eq!(frame_count(ms(34), 30.0), 1);
        assert_eq!(frame_count(ms(1000), 30.0), 30);
    }

    #[test]
    fn pace_draws_inside_frame_window() {
        assert_eq!(pace(ms(0), 0, 30.0), Pace::Draw);
        assert_eq!(pace(ms(10), 0, 30.0), Pace::Draw);
        assert_eq!(pace(ms(40), 1, 30.0), Pace::Draw);
    }

    #[test]
    fn pace_waits_when_ahead() {
        match pace(ms(0), 1, 30.0) {
            Pace::Wait(wait) => assert!(wait.as_millis() >= 33 && wait.as_millis() <= 34),
            other => panic!("expected Wait, got {other:?}"),
        }
        assert_eq!(pace(ms(0), 0, 30.0), Pace::Draw);
    }

    #[test]
    fn pace_skips_when_behind() {
        assert_eq!(pace(ms(34), 0, 30.0), Pace::Skip);
        assert_eq!(pace(ms(70), 1, 30.0), Pace::Skip);
        assert_eq!(pace(ms(500), 2, 30.0), Pace::Skip);
    }

    #[test]
    fn pace_handles_odd_fps() {
        assert_eq!(pace(ms(0), 0, 24.0), Pace::Draw);
        assert_eq!(pace(ms(42), 0, 24.0), Pace::Skip);
        assert_eq!(pace(ms(42), 1, 24.0), Pace::Draw);
    }
}
