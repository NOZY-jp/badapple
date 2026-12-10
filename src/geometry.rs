//! Terminal grid geometry: how many square pixels fit on screen.

/// Fallback video aspect ratio (width / height) when probing is impossible.
pub const DEFAULT_ASPECT_RATIO: f64 = 4.0 / 3.0;

/// A square pixel is drawn as two terminal columns wide and one row tall,
/// which is roughly square because terminal cells are about 1:2 (w:h).
pub const CHARS_PER_PIXEL: u16 = 2;

/// Clamp an aspect ratio to a sane positive, finite value.
pub fn sanitize_aspect(aspect: f64) -> f64 {
    if aspect.is_finite() && aspect > 0.0 {
        aspect
    } else {
        DEFAULT_ASPECT_RATIO
    }
}

/// Aspect ratio of a frame with the given pixel size, or the fallback.
pub fn aspect_from_size(width: u32, height: u32) -> f64 {
    if width == 0 || height == 0 {
        DEFAULT_ASPECT_RATIO
    } else {
        sanitize_aspect(f64::from(width) / f64::from(height))
    }
}

/// Largest grid that fits `cols` x `rows` terminal cells and keeps the
/// video aspect ratio, using one pixel = 2 columns x 1 row.
pub fn grid_size(cols: u16, rows: u16, aspect: f64) -> (u16, u16) {
    let aspect = sanitize_aspect(aspect);
    let max_w = (cols / CHARS_PER_PIXEL).max(1);
    let max_h = rows.max(1);

    // Try using every row first; if that is too wide, use every column.
    let width_at_full_height = (aspect * f64::from(max_h)).round();
    if width_at_full_height <= f64::from(max_w) {
        let w = (width_at_full_height as u16).clamp(1, max_w);
        (w, max_h)
    } else {
        let h = (f64::from(max_w) / aspect).round();
        let h = (h as u16).clamp(1, max_h);
        (max_w, h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn square_pixels_use_two_columns() {
        // 40 pixel columns fit in 80 chars, 24 rows are available,
        // 4:3 wants 32 x 24, which fits inside 40 x 24.
        assert_eq!(grid_size(80, 24, 4.0 / 3.0), (32, 24));
    }

    #[test]
    fn wide_video_is_width_limited() {
        // 16:9 at 24 rows would need 43 pixel columns, only 40 fit.
        assert_eq!(grid_size(80, 24, 16.0 / 9.0), (40, 23));
    }

    #[test]
    fn tall_video_reports_positive_size() {
        let (w, h) = grid_size(80, 24, 9.0 / 16.0);
        assert!(w >= 1 && h >= 1);
        assert!(h <= 24);
        assert!(w <= 40);
        // Height-limited: 24 rows tall, 13.5 -> 14 pixel columns.
        assert_eq!((w, h), (14, 24));
    }

    #[test]
    fn invalid_aspect_falls_back_to_four_thirds() {
        assert_eq!(
            grid_size(100, 40, 0.0),
            grid_size(100, 40, DEFAULT_ASPECT_RATIO)
        );
        assert_eq!(
            grid_size(100, 40, f64::NAN),
            grid_size(100, 40, DEFAULT_ASPECT_RATIO)
        );
    }

    #[test]
    fn tiny_terminal_still_yields_one_pixel() {
        assert_eq!(grid_size(0, 0, 4.0 / 3.0), (1, 1));
        assert_eq!(grid_size(1, 1, 4.0 / 3.0), (1, 1));
        assert_eq!(grid_size(3, 2, 4.0 / 3.0), (1, 1));
    }

    #[test]
    fn aspect_from_size_handles_zero() {
        assert_eq!(aspect_from_size(0, 240), DEFAULT_ASPECT_RATIO);
        assert_eq!(aspect_from_size(320, 0), DEFAULT_ASPECT_RATIO);
        assert!((aspect_from_size(640, 360) - 16.0 / 9.0).abs() < 1e-9);
    }

    #[test]
    fn grid_never_exceeds_terminal() {
        for cols in 1..200u16 {
            for rows in 1..80u16 {
                for aspect in [0.5, 1.0, 4.0 / 3.0, 16.0 / 9.0, 2.39] {
                    let (w, h) = grid_size(cols, rows, aspect);
                    assert!(w >= 1 && h >= 1, "empty grid for {cols}x{rows}");
                    assert!(
                        w * CHARS_PER_PIXEL <= cols.max(2),
                        "too wide: {cols}x{rows} -> {w}x{h} @ {aspect}"
                    );
                    assert!(
                        h <= rows.max(1),
                        "too tall: {cols}x{rows} -> {w}x{h} @ {aspect}"
                    );
                }
            }
        }
    }
}
