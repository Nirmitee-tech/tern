//! What the mouse does in a terminal, decided from the modes the running program turned on: the
//! wheel, and clicks, drags and motion for programs that asked for mouse reports.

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

/// A mouse button, numbered as mouse reports number it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Button {
    Left = 0,
    Middle = 1,
    Right = 2,
}

/// True when the running program asked to be told about clicks (Claude Code's and Codex's
/// full-screen modes, opencode, vim with mouse=a, htop). Tern then sends it presses, drags and
/// releases instead of selecting text itself; Shift-drag still selects.
pub fn reporting(mode: TermMode) -> bool {
    mode.intersects(TermMode::MOUSE_MODE)
}

/// A press of `button` on the 0-based screen cell `col`, `row`.
pub fn press(mode: TermMode, button: Button, col: usize, row: usize, mods: Mods) -> Vec<u8> {
    report(mode, button as u32, col, row, mods)
}

/// `button` let go. SGR reports say which button and end in `m`; the older encodings only say
/// that a button was let go (button 3).
pub fn release(mode: TermMode, button: Button, col: usize, row: usize, mods: Mods) -> Vec<u8> {
    if mode.contains(TermMode::SGR_MOUSE) {
        let mut bytes = report(mode, button as u32, col, row, mods);
        bytes.pop();
        bytes.push(b'm');
        return bytes;
    }
    report(mode, 3, col, row, mods)
}

/// The pointer moved onto a new cell, with `held` pressed or no button. None when the program did
/// not ask for that kind of motion: drags need ?1002 or ?1003, motion with no button ?1003.
pub fn motion(mode: TermMode, held: Option<Button>, col: usize, row: usize, mods: Mods) -> Option<Vec<u8>> {
    let button = match held {
        Some(b) if mode.intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION) => b as u32,
        None if mode.contains(TermMode::MOUSE_MOTION) => 3,
        _ => return None,
    };
    Some(report(mode, button + 32, col, row, mods))
}

/// One mouse report for `button` (a press, or motion when 32 is added), in the encoding the
/// program asked for. Empty when the cell cannot be expressed in that encoding.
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
    fn clicks_are_reported_as_a_press_and_a_release() {
        let none = Mods::default();
        assert_eq!(press(CLAUDE_FULLSCREEN, Button::Left, 4, 2, none), b"\x1b[<0;5;3M");
        assert_eq!(release(CLAUDE_FULLSCREEN, Button::Left, 4, 2, none), b"\x1b[<0;5;3m");
        assert_eq!(press(CLAUDE_FULLSCREEN, Button::Right, 0, 0, none), b"\x1b[<2;1;1M");
        assert_eq!(release(CLAUDE_FULLSCREEN, Button::Middle, 0, 0, none), b"\x1b[<1;1;1m");
        // The original encoding reports any release as button 3.
        let x10 = TermMode::MOUSE_REPORT_CLICK;
        assert_eq!(press(x10, Button::Left, 9, 4, none), vec![0x1b, b'[', b'M', 32, 42, 37]);
        assert_eq!(release(x10, Button::Left, 9, 4, none), vec![0x1b, b'[', b'M', 35, 42, 37]);
    }

    #[test]
    fn drags_and_motion_are_reported_only_when_asked_for() {
        let none = Mods::default();
        assert_eq!(motion(CLAUDE_FULLSCREEN, Some(Button::Left), 1, 1, none), Some(b"\x1b[<32;2;2M".to_vec()));
        assert_eq!(motion(CLAUDE_FULLSCREEN, None, 1, 1, none), Some(b"\x1b[<35;2;2M".to_vec()));
        // ?1002: drags only.
        let drag = TermMode::MOUSE_REPORT_CLICK | TermMode::MOUSE_DRAG | TermMode::SGR_MOUSE;
        assert_eq!(motion(drag, Some(Button::Left), 0, 0, none), Some(b"\x1b[<32;1;1M".to_vec()));
        assert_eq!(motion(drag, None, 0, 0, none), None);
        // ?1000: clicks only.
        let click = TermMode::MOUSE_REPORT_CLICK | TermMode::SGR_MOUSE;
        assert_eq!(motion(click, Some(Button::Left), 0, 0, none), None);
        assert!(reporting(click) && !reporting(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL));
    }

    #[test]
    fn a_plain_shell_scrolls_the_scrollback() {
        assert_eq!(wheel(TermMode::default(), 4, 0, 0, Mods::default()), Wheel::Scrollback(4));
        assert_eq!(wheel(TermMode::ALT_SCREEN, -2, 0, 0, Mods::default()), Wheel::Scrollback(-2));
    }
}
