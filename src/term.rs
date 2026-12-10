//! Terminal setup and guaranteed restore.

use anyhow::Result;
use crossterm::cursor;
use crossterm::execute;
use crossterm::terminal::{
    self, DisableLineWrap, EnableLineWrap, EnterAlternateScreen, LeaveAlternateScreen,
};
use std::io::{stdout, IsTerminal};

/// Used when the terminal reports no size (for example when output is piped).
pub const FALLBACK_COLS: u16 = 80;
/// Used when the terminal reports no size (for example when output is piped).
pub const FALLBACK_ROWS: u16 = 24;

/// Size from `COLUMNS` / `LINES`, else 80x24.
pub fn env_size() -> (u16, u16) {
    let read = |name: &str| {
        std::env::var(name)
            .ok()
            .and_then(|value| value.trim().parse::<u16>().ok())
            .filter(|value| *value > 0)
    };
    (
        read("COLUMNS").unwrap_or(FALLBACK_COLS),
        read("LINES").unwrap_or(FALLBACK_ROWS),
    )
}

/// Alternate screen + hidden cursor that is always undone on drop.
pub struct Terminal {
    active: bool,
    interactive: bool,
}

impl Terminal {
    /// Enter the alternate screen and raw mode when attached to a terminal.
    pub fn new() -> Result<Self> {
        let interactive = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
        if interactive {
            let _ = terminal::enable_raw_mode();
        }
        execute!(
            stdout(),
            EnterAlternateScreen,
            cursor::Hide,
            DisableLineWrap
        )?;
        Ok(Self {
            active: true,
            interactive,
        })
    }

    /// Current terminal size in cells, with a fallback when unknown.
    pub fn size(&self) -> (u16, u16) {
        terminal::size().unwrap_or_else(|_| env_size())
    }

    /// True when keys can be read (stdin/stdout are a terminal).
    pub fn is_interactive(&self) -> bool {
        self.interactive
    }

    /// Leave the alternate screen, show the cursor and restore line wrapping.
    pub fn restore(&mut self) {
        if !self.active {
            return;
        }
        self.active = false;
        let _ = execute!(stdout(), cursor::Show, EnableLineWrap, LeaveAlternateScreen);
        if self.interactive {
            let _ = terminal::disable_raw_mode();
        }
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        self.restore();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_size_falls_back() {
        let (cols, rows) = env_size();
        assert!(cols >= 1 && rows >= 1);
    }
}
