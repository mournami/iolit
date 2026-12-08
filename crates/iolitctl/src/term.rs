//! Terminal colors of the Iolit brand and small text layout helpers.
//!
//! The brand violet `#32216B` is unreadable as text on a dark terminal, so it
//! fills badges, and text uses its lighter shades, like the window does.
use std::io::IsTerminal;

pub type Rgb = (u8, u8, u8);

/// The brand colour, `--brand` in `ui/src/style.css`.
pub const BRAND: Rgb = (0x32, 0x21, 0x6b);
const ON_BRAND: Rgb = (0xf4, 0xf1, 0xff);
// Facets of the icon crystal, light to deep, and the ring next to it.
pub const FACET_1: Rgb = (0xc9, 0xbb, 0xff);
pub const FACET_2: Rgb = (0xa6, 0x91, 0xf6);
pub const FACET_3: Rgb = (0x8a, 0x73, 0xea);
pub const FACET_4: Rgb = (0x6a, 0x52, 0xcf);
pub const RING: Rgb = (0xf1, 0xee, 0xfb);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Depth {
    None,
    Ansi16,
    Ansi256,
    Full,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Accent,
    Text,
    Label,
    Dim,
    Ok,
    Bad,
    Warn,
}

#[derive(Clone, Copy, Debug)]
pub struct Theme {
    pub depth: Depth,
    pub light: bool,
    /// Standard output is a terminal a person looks at.
    pub tty: bool,
}

impl Theme {
    pub fn detect(no_color: bool) -> Self {
        let tty = std::io::stdout().is_terminal();
        // A console that cannot show escape sequences gets plain text.
        let plain = tty && !console_colours(false);
        Self::from_env(|key| std::env::var(key).ok(), tty, no_color || plain)
    }

    /// Colours for messages on standard error.
    pub fn detect_stderr(no_color: bool) -> Self {
        let tty = std::io::stderr().is_terminal();
        let plain = tty && !console_colours(true);
        Self::from_env(|key| std::env::var(key).ok(), tty, no_color || plain)
    }

    fn from_env(env: impl Fn(&str) -> Option<String>, tty: bool, no_color: bool) -> Self {
        let set = |key: &str| env(key).filter(|v| !v.is_empty());
        let term = set("TERM").unwrap_or_default();
        let tty = tty && term != "dumb";
        // Some terminals publish "foreground;background" colour indexes.
        let light = match set("IOLITCTL_THEME").as_deref() {
            Some("light") => true,
            Some(_) => false,
            None => {
                set("COLORFGBG").is_some_and(|v| matches!(v.rsplit(';').next(), Some("7" | "15")))
            }
        };
        let detected = || {
            let truecolor =
                set("COLORTERM").is_some_and(|v| v.contains("truecolor") || v.contains("24bit"));
            // Windows Terminal and the Windows 10+ console take 24-bit
            // colour and set no TERM.
            let windows = set("WT_SESSION").is_some() || (cfg!(windows) && term.is_empty());
            if truecolor || windows {
                Depth::Full
            } else if term.contains("256") || term.contains("kitty") || term.contains("alacritty") {
                Depth::Ansi256
            } else {
                Depth::Ansi16
            }
        };
        let depth = match set("IOLITCTL_COLOR").as_deref() {
            _ if no_color => Depth::None,
            Some("never") => Depth::None,
            Some("16") => Depth::Ansi16,
            Some("256") => Depth::Ansi256,
            Some("truecolor") => Depth::Full,
            Some("always") => detected(),
            _ if set("NO_COLOR").is_some() || !tty => Depth::None,
            _ => detected(),
        };
        Self { depth, light, tty }
    }

    fn rgb(&self, role: Role) -> Rgb {
        match (role, self.light) {
            (Role::Accent, false) => (0xad, 0x9b, 0xff),
            (Role::Text, false) => (0xdc, 0xd4, 0xff),
            (Role::Label, false) => FACET_3,
            (Role::Dim, false) => (0x7c, 0x7c, 0x84),
            (Role::Ok, false) => (0x5f, 0xd3, 0x9a),
            (Role::Bad, false) => (0xff, 0x7a, 0x6e),
            (Role::Warn, false) => (0xf2, 0xb3, 0x3d),
            (Role::Accent, true) => BRAND,
            (Role::Text, true) => (0x3f, 0x2a, 0x88),
            (Role::Label, true) => FACET_4,
            (Role::Dim, true) => (0x63, 0x63, 0x6b),
            (Role::Ok, true) => (0x15, 0x80, 0x4d),
            (Role::Bad, true) => (0xc8, 0x37, 0x2a),
            (Role::Warn, true) => (0x9a, 0x65, 0x05),
        }
    }

    /// SGR parameters that select a colour as foreground or background.
    pub fn sgr(&self, rgb: Rgb, background: bool) -> String {
        let base = if background { 48 } else { 38 };
        let (r, g, b) = rgb;
        match self.depth {
            Depth::None => String::new(),
            Depth::Full => format!("{base};2;{r};{g};{b}"),
            Depth::Ansi256 => format!("{base};5;{}", ansi256(rgb)),
            Depth::Ansi16 => {
                let luma = (299 * r as u32 + 587 * g as u32 + 114 * b as u32) / 1000;
                let color = match luma {
                    200.. => 97,
                    130.. => 95,
                    _ => 35,
                };
                (color + if background { 10 } else { 0 }).to_string()
            }
        }
    }

    fn role_sgr(&self, role: Role) -> String {
        if self.depth != Depth::Ansi16 {
            return self.sgr(self.rgb(role), false);
        }
        match role {
            Role::Accent if self.light => "35",
            Role::Accent => "95",
            Role::Text => "39",
            Role::Label => "35",
            Role::Dim => "90",
            Role::Ok => "32",
            Role::Bad => "31",
            Role::Warn => "33",
        }
        .into()
    }

    fn wrap_sgr(&self, params: &str, text: &str) -> String {
        if self.depth == Depth::None || text.is_empty() {
            text.into()
        } else {
            format!("\x1b[{params}m{text}\x1b[0m")
        }
    }

    pub fn paint(&self, role: Role, text: &str) -> String {
        self.wrap_sgr(&self.role_sgr(role), text)
    }

    pub fn bold(&self, role: Role, text: &str) -> String {
        self.wrap_sgr(&format!("1;{}", self.role_sgr(role)), text)
    }

    /// A chip filled with the brand colour.
    pub fn badge(&self, text: &str) -> String {
        if self.depth == Depth::None {
            return format!("[{text}]");
        }
        let params = format!("1;{};{}", self.sgr(ON_BRAND, false), self.sgr(BRAND, true));
        self.wrap_sgr(&params, &format!(" {text} "))
    }
}

/// Nearest colour of the xterm 256-colour palette.
fn ansi256(rgb: Rgb) -> u8 {
    // The cube's nearest entry to the brand violet turns magenta.
    if rgb == BRAND {
        return 54;
    }
    const LEVELS: [i32; 6] = [0, 95, 135, 175, 215, 255];
    let level = |v: u8| {
        (0..6)
            .min_by_key(|&i| (v as i32 - LEVELS[i]).abs())
            .unwrap_or(0)
    };
    let (r, g, b) = rgb;
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let (ri, gi, bi) = (level(r), level(g), level(b));
    let cube = (16 + 36 * ri + 6 * gi + bi) as u8;
    if max - min > 24 {
        return cube;
    }
    let step = (((r as i32 + g as i32 + b as i32) / 3 - 8 + 5) / 10).clamp(0, 23);
    (232 + step) as u8
}

/// Columns a string takes on screen, ignoring colour sequences.
pub fn width(text: &str) -> usize {
    let mut count = 0;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            count += 1;
        }
    }
    count
}

pub fn pad(text: &str, columns: usize) -> String {
    format!("{text}{}", " ".repeat(columns.saturating_sub(width(text))))
}

/// Cuts plain text to the given columns, marking the cut with an ellipsis.
pub fn truncate(text: &str, columns: usize) -> String {
    if text.chars().count() <= columns {
        return text.into();
    }
    let mut cut: String = text.chars().take(columns.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

/// Greedy word wrap of plain text; long words are kept whole.
pub fn wrap(text: &str, columns: usize) -> Vec<String> {
    let mut lines = Vec::new();
    for paragraph in text.lines() {
        let mut line = String::new();
        for word in paragraph.split_whitespace() {
            if !line.is_empty() && line.chars().count() + 1 + word.chars().count() > columns {
                lines.push(std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
        lines.push(line);
    }
    lines
}

/// Terminal columns and rows, `80x24` when unknown.
pub fn size() -> (usize, usize) {
    let env = |key: &str| {
        std::env::var(key)
            .ok()?
            .parse::<usize>()
            .ok()
            .filter(|v| *v > 0)
    };
    let probed = window_size();
    (
        env("COLUMNS").or(probed.map(|s| s.0)).unwrap_or(80),
        env("LINES").or(probed.map(|s| s.1)).unwrap_or(24),
    )
}

#[cfg(unix)]
fn window_size() -> Option<(usize, usize)> {
    // SAFETY: a zeroed winsize is valid, and TIOCGWINSZ only writes into it.
    let mut size: libc::winsize = unsafe { std::mem::zeroed() };
    let ok = unsafe { libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, &mut size) } == 0;
    (ok && size.ws_col > 0 && size.ws_row > 0)
        .then_some((size.ws_col as usize, size.ws_row as usize))
}

#[cfg(windows)]
fn window_size() -> Option<(usize, usize)> {
    use windows_sys::Win32::System::Console::{
        CONSOLE_SCREEN_BUFFER_INFO, GetConsoleScreenBufferInfo, GetStdHandle, STD_OUTPUT_HANDLE,
    };
    // SAFETY: a zeroed buffer info is valid, and the call only writes into it.
    let mut info: CONSOLE_SCREEN_BUFFER_INFO = unsafe { std::mem::zeroed() };
    let ok = unsafe { GetConsoleScreenBufferInfo(GetStdHandle(STD_OUTPUT_HANDLE), &mut info) } != 0;
    let window = info.srWindow;
    let columns = (window.Right - window.Left + 1) as usize;
    let rows = (window.Bottom - window.Top + 1) as usize;
    (ok && columns > 0 && rows > 0).then_some((columns, rows))
}

#[cfg(not(any(unix, windows)))]
fn window_size() -> Option<(usize, usize)> {
    None
}

/// The Windows console shows colours and moves the cursor only after the
/// program turns on escape sequences; consoles older than Windows 10 cannot.
#[cfg(windows)]
fn console_colours(stderr: bool) -> bool {
    use windows_sys::Win32::System::Console::{
        CONSOLE_MODE, ENABLE_VIRTUAL_TERMINAL_PROCESSING, GetConsoleMode, GetStdHandle,
        STD_ERROR_HANDLE, STD_OUTPUT_HANDLE, SetConsoleMode,
    };
    let which = if stderr {
        STD_ERROR_HANDLE
    } else {
        STD_OUTPUT_HANDLE
    };
    // SAFETY: the calls take the process's own standard handle and a mode
    // value; they do not keep any pointer.
    unsafe {
        let handle = GetStdHandle(which);
        let mut mode: CONSOLE_MODE = 0;
        if GetConsoleMode(handle, &mut mode) == 0 {
            return false;
        }
        mode & ENABLE_VIRTUAL_TERMINAL_PROCESSING != 0
            || SetConsoleMode(handle, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING) != 0
    }
}

#[cfg(not(windows))]
fn console_colours(_stderr: bool) -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn theme(vars: &[(&str, &str)], tty: bool) -> Theme {
        Theme::from_env(
            |key| {
                vars.iter()
                    .find(|(k, _)| *k == key)
                    .map(|(_, v)| (*v).to_owned())
            },
            tty,
            false,
        )
    }

    #[test]
    fn colours_follow_the_terminal() {
        assert_eq!(
            theme(&[("COLORTERM", "truecolor")], true).depth,
            Depth::Full
        );
        assert_eq!(
            theme(&[("TERM", "xterm-256color")], true).depth,
            Depth::Ansi256
        );
        assert_eq!(theme(&[("TERM", "linux")], true).depth, Depth::Ansi16);
        // Pipes, NO_COLOR and dumb terminals stay plain.
        assert_eq!(
            theme(&[("COLORTERM", "truecolor")], false).depth,
            Depth::None
        );
        assert_eq!(theme(&[("NO_COLOR", "1")], true).depth, Depth::None);
        assert!(!theme(&[("TERM", "dumb")], true).tty);
        assert!(theme(&[("COLORFGBG", "0;15")], true).light);
        assert_eq!(
            theme(&[("IOLITCTL_COLOR", "truecolor")], false).depth,
            Depth::Full
        );
    }

    #[test]
    fn brand_text_uses_the_exact_hex() {
        let full = theme(&[("COLORTERM", "truecolor")], true);
        assert_eq!(
            full.paint(Role::Accent, "ok"),
            "\x1b[38;2;173;155;255mok\x1b[0m"
        );
        assert!(full.badge("iolit").contains("48;2;50;33;107"));
        assert_eq!(theme(&[], false).paint(Role::Accent, "ok"), "ok");
    }

    #[test]
    fn layout_ignores_colour_sequences() {
        assert_eq!(width("\x1b[1;38;5;141mАб\x1b[0m"), 2);
        assert_eq!(pad("\x1b[31mx\x1b[0m", 3), "\x1b[31mx\x1b[0m  ");
        assert_eq!(truncate("стратегия", 5), "стра…");
        assert_eq!(wrap("раз два три", 7), ["раз два", "три"]);
    }
}
