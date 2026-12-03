//! What a mouse wheel does in a terminal, decided from the modes the running program turned on.

use alacritty_terminal::term::TermMode;

use super::keys::Mods;

/// The result of turning the wheel.
#[derive(Debug, PartialEq)]
pub enum Wheel {
    /// Bytes for the program: wheel reports, or arrow keys.
    Send(Vec<u8>),
    /// Scroll Tern's own scrollback by this many lines (positive: towards older output).
    Scrollback(i32),
}

/// `lines` is the wheel movement (positive: up, towards older output); `col` and `row` are the
/// 0-based screen cell under the pointer.
///
/// A program that asked for mouse reports (Claude Code's full-screen mode, vim with mouse=a, htop)
/// gets one wheel report per line, as other terminals send. Other full-screen programs (less, man)
/// get ↑/↓ instead (alternate scroll). Anything else scrolls Tern's scrollback.
pub fn wheel(mode: TermMode, lines: i32, col: usize, row: usize, mods: Mods) -> Wheel {
    let count = lines.unsigned_abs() as usize;
    if mode.intersects(TermMode::MOUSE_MODE) {
        let button = if lines > 0 { 64 } else { 65 };
        return Wheel::Send(report(mode, button, col, row, mods).repeat(count));
    }
    if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) {
        let key: &[u8] = if lines > 0 { b"\x1bOA" } else { b"\x1bOB" };
        return Wheel::Send(key.repeat(count));
    }
    Wheel::Scrollback(lines)
}

/// One mouse report (a press) for `button`, in the encoding the program asked for. Empty when the
/// cell cannot be expressed in that encoding.
fn report(mode: TermMode, button: u32, col: usize, row: usize, mods: Mods) -> Vec<u8> {
    let button = button + if mods.shift { 4 } else { 0 } + if mods.alt { 8 } else { 0 } + if mods.ctrl { 16 } else { 0 };
    let (x, y) = (col as u32 + 1, row as u32 + 1);
    if mode.contains(TermMode::SGR_MOUSE) {
        return format!("\x1b[<{button};{x};{y}M").into_bytes();
    }
    if mode.contains(TermMode::UTF8_MOUSE) {
        let ch = |v: u32| char::from_u32(32 + v).filter(|_| v < 2016);
        let (Some(b), Some(cx), Some(cy)) = (ch(button), ch(x), ch(y)) else { return Vec::new() };
        return format!("\x1b[M{b}{cx}{cy}").into_bytes();
    }
    // The original encoding: one byte each, so cells past 223 cannot be reported.
    if x > 223 || y > 223 {
        return Vec::new();
    }
    vec![0x1b, b'[', b'M', (32 + button) as u8, (32 + x) as u8, (32 + y) as u8]
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLAUDE_FULLSCREEN: TermMode = TermMode::ALT_SCREEN
        .union(TermMode::ALTERNATE_SCROLL)
        .union(TermMode::MOUSE_REPORT_CLICK)
        .union(TermMode::MOUSE_DRAG)
        .union(TermMode::MOUSE_MOTION)
        .union(TermMode::SGR_MOUSE);

    fn send(s: &str) -> Wheel {
        Wheel::Send(s.as_bytes().to_vec())
    }

    #[test]
    fn programs_that_ask_for_mouse_reports_get_wheel_reports() {
        assert_eq!(wheel(CLAUDE_FULLSCREEN, 3, 10, 5, Mods::default()), send(&"\x1b[<64;11;6M".repeat(3)));
        assert_eq!(wheel(CLAUDE_FULLSCREEN, -1, 0, 0, Mods::default()), send("\x1b[<65;1;1M"));
        // Click reporting alone is enough, in the main screen too.
        assert_eq!(wheel(TermMode::MOUSE_REPORT_CLICK | TermMode::SGR_MOUSE, 1, 2, 3, Mods::default()), send("\x1b[<64;3;4M"));
    }

    #[test]
    fn wheel_reports_carry_modifiers() {
        let ctrl = Mods { ctrl: true, ..Mods::default() };
        assert_eq!(wheel(CLAUDE_FULLSCREEN, 1, 0, 0, ctrl), send("\x1b[<80;1;1M"));
    }

    #[test]
    fn original_and_utf8_encodings() {
        let mode = TermMode::ALT_SCREEN | TermMode::MOUSE_REPORT_CLICK;
        assert_eq!(wheel(mode, 1, 9, 4, Mods::default()), Wheel::Send(vec![0x1b, b'[', b'M', 96, 42, 37]));
        assert_eq!(wheel(mode, 1, 300, 4, Mods::default()), Wheel::Send(Vec::new()));
        let utf8 = mode | TermMode::UTF8_MOUSE;
        assert_eq!(wheel(utf8, -1, 300, 4, Mods::default()), send("\x1b[Ma\u{14d}%"));
    }

    #[test]
    fn full_screen_programs_without_mouse_reports_get_arrows() {
        let less = TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL;
        assert_eq!(wheel(less, 2, 0, 0, Mods::default()), send("\x1bOA\x1bOA"));
        assert_eq!(wheel(less, -1, 0, 0, Mods::default()), send("\x1bOB"));
    }

    #[test]
    fn a_plain_shell_scrolls_the_scrollback() {
        assert_eq!(wheel(TermMode::default(), 4, 0, 0, Mods::default()), Wheel::Scrollback(4));
        assert_eq!(wheel(TermMode::ALT_SCREEN, -2, 0, 0, Mods::default()), Wheel::Scrollback(-2));
    }
}
