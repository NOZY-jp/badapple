//! Frame conversion: grayscale frames become a black and white pixel grid,
//! and a grid becomes the ANSI string that draws it.

/// ANSI color for a white pixel (white background, 256-color palette).
pub const WHITE_BG: &str = "\x1b[48;5;15m";
/// ANSI color for a black pixel (black background).
pub const BLACK_BG: &str = "\x1b[48;5;0m";
/// Reset all attributes.
pub const RESET: &str = "\x1b[0m";
/// Move the cursor to the top-left corner.
pub const HOME: &str = "\x1b[H";

/// Box-sample `src` (sw x sh grayscale) down/up to `dw x dh`.
pub fn resize_gray(src: &[u8], sw: usize, sh: usize, dw: usize, dh: usize) -> Vec<u8> {
    if sw == 0 || sh == 0 || dw == 0 || dh == 0 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(dw * dh);
    for dy in 0..dh {
        let y0 = dy * sh / dh;
        let y1 = (((dy + 1) * sh) / dh).max(y0 + 1).min(sh);
        for dx in 0..dw {
            let x0 = dx * sw / dw;
            let x1 = (((dx + 1) * sw) / dw).max(x0 + 1).min(sw);
            let mut sum = 0u64;
            let mut count = 0u64;
            for y in y0..y1 {
                for x in x0..x1 {
                    sum += u64::from(src.get(y * sw + x).copied().unwrap_or(0));
                    count += 1;
                }
            }
            out.push((sum / count.max(1)) as u8);
        }
    }
    out
}

/// Pixels at or above `threshold` are white, the rest are black.
pub fn binarize(gray: &[u8], threshold: u8) -> Vec<bool> {
    gray.iter().map(|&value| value >= threshold).collect()
}

/// Resize and binarize in one step. Output is row-major, `dw * dh` bools.
pub fn to_grid(src: &[u8], sw: usize, sh: usize, dw: usize, dh: usize, threshold: u8) -> Vec<bool> {
    let _ = (src, sw, sh, dw, dh, threshold);
    let resized = resize_gray(src, sw, sh, dw, dh);
    binarize(&resized, threshold)
}

/// Render a grid as ANSI text: one row per terminal line, two spaces per
/// pixel, background color per pixel, run-length encoded color changes.
pub fn render(grid: &[bool], width: usize, height: usize) -> String {
    let mut out = String::with_capacity(width * height * 2 + height * 2 + 8);
    out.push_str(HOME);
    for y in 0..height {
        let mut current: Option<bool> = None;
        for x in 0..width {
            let white = grid.get(y * width + x).copied().unwrap_or(false);
            if current != Some(white) {
                out.push_str(if white { WHITE_BG } else { BLACK_BG });
                current = Some(white);
            }
            out.push_str("  ");
        }
        if y + 1 < height {
            out.push_str("\r\n");
        }
    }
    out.push_str(RESET);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binarize_uses_threshold_inclusive() {
        assert_eq!(
            binarize(&[0, 127, 128, 255], 128),
            vec![false, false, true, true]
        );
        assert_eq!(binarize(&[0, 0], 0), vec![true, true]);
        assert_eq!(binarize(&[254, 255], 255), vec![false, true]);
    }

    #[test]
    fn resize_averages_downscale() {
        let src = [0u8, 255, 0, 255];
        assert_eq!(resize_gray(&src, 2, 2, 1, 1), vec![127]);
        let src = [10u8; 16];
        assert_eq!(resize_gray(&src, 4, 4, 2, 2), vec![10, 10, 10, 10]);
    }

    #[test]
    fn resize_handles_upscale() {
        let src = [0u8, 255];
        let out = resize_gray(&src, 2, 1, 4, 2);
        assert_eq!(out.len(), 8);
        assert_eq!(&out[0..2], &[0, 0]);
        assert_eq!(&out[2..4], &[255, 255]);
    }

    #[test]
    fn to_grid_matches_source_shape() {
        let src = [0u8, 255, 255, 0];
        assert_eq!(
            to_grid(&src, 2, 2, 2, 2, 128),
            vec![false, true, true, false]
        );
    }

    #[test]
    fn render_draws_two_spaces_per_pixel() {
        let grid = [true, false, false, true];
        let out = render(&grid, 2, 2);
        assert!(out.starts_with(HOME), "frame must start at home: {out:?}");
        assert!(out.contains(WHITE_BG));
        assert!(out.contains(BLACK_BG));
        assert!(out.ends_with(RESET));
        assert_eq!(out.matches(' ').count(), 2 * 2 * 2);
        assert_eq!(out.matches("\r\n").count(), 1);
        assert!(!out.ends_with("\r\n"), "last row must not scroll");
    }

    #[test]
    fn render_run_length_encodes_colors() {
        let out = render(&[true; 8], 8, 1);
        assert_eq!(out.matches(WHITE_BG).count(), 1);
        assert_eq!(out.matches(BLACK_BG).count(), 0);
        assert_eq!(out.matches(' ').count(), 16);
    }

    #[test]
    fn render_switches_color_per_run() {
        let out = render(&[true, true, false, false], 4, 1);
        assert_eq!(out.matches(WHITE_BG).count(), 1);
        assert_eq!(out.matches(BLACK_BG).count(), 1);
    }
}
