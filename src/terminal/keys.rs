//! Turning keystrokes into the bytes a terminal program expects.

/// Modifier state for one keystroke.
#[derive(Clone, Copy, Default, Debug)]
pub struct Mods {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub cmd: bool,
    pub caps_lock: bool,
}

/// Bytes for a keystroke, or None when the terminal should ignore it (for example ⌘ shortcuts
/// that are not bound to anything). `key` is GPUI's key name ("a", "enter", "left", …) and
/// `text` the character it would type, if any. `app_cursor` is DECCKM (cursor keys mode).
pub fn to_bytes(key: &str, text: Option<&str>, m: Mods, app_cursor: bool) -> Option<Vec<u8>> {
    let s = |v: &str| Some(v.as_bytes().to_vec());

    // Mac editing keys, mapped to what shells understand.
    if m.cmd && !m.alt && !m.ctrl {
        return match key {
            "left" => s("\x01"),      // start of line
            "right" => s("\x05"),     // end of line
            "backspace" => s("\x15"), // delete to start of line
            _ => None,
        };
    }
    if m.alt && !m.ctrl && !m.cmd {
        match key {
            "left" => return s("\x1bb"),     // word left
            "right" => return s("\x1bf"),    // word right
            "backspace" => return s("\x17"), // delete word
            _ => {}
        }
    }

    // xterm modifier parameter: 1 + shift + 2·alt + 4·ctrl.
    let modp = 1 + m.shift as u8 + 2 * m.alt as u8 + 4 * m.ctrl as u8;
    let cursor = |c: char| {
        if modp > 1 {
            Some(format!("\x1b[1;{modp}{c}").into_bytes())
        } else if app_cursor {
            Some(format!("\x1bO{c}").into_bytes())
        } else {
            Some(format!("\x1b[{c}").into_bytes())
        }
    };
    let tilde = |n: u8| {
        if modp > 1 { Some(format!("\x1b[{n};{modp}~").into_bytes()) } else { Some(format!("\x1b[{n}~").into_bytes()) }
    };
    match key {
        "up" => return cursor('A'),
        "down" => return cursor('B'),
        "right" => return cursor('C'),
        "left" => return cursor('D'),
        "home" => return cursor('H'),
        "end" => return cursor('F'),
        "pageup" => return tilde(5),
        "pagedown" => return tilde(6),
        "delete" => return tilde(3),
        "insert" => return tilde(2),
        "f1" => return s("\x1bOP"),
        "f2" => return s("\x1bOQ"),
        "f3" => return s("\x1bOR"),
        "f4" => return s("\x1bOS"),
        "f5" => return tilde(15),
        "f6" => return tilde(17),
        "f7" => return tilde(18),
        "f8" => return tilde(19),
        "f9" => return tilde(20),
        "f10" => return tilde(21),
        "f11" => return tilde(23),
        "f12" => return tilde(24),
        "enter" if m.shift && !m.ctrl => return s("\x1b\r"), // new line without running
        "enter" => return s(if m.alt { "\x1b\r" } else { "\r" }),
        "tab" if m.shift => return s("\x1b[Z"),
        "tab" => return s("\t"),
        "escape" => return s("\x1b"),
        "backspace" if m.ctrl => return s("\x08"),
        "backspace" => return s(if m.alt { "\x1b\x7f" } else { "\x7f" }),
        "space" if m.ctrl => return Some(vec![0]),
        _ => {}
    }

    if m.ctrl && !m.cmd {
        // Ctrl+letter and the classic punctuation controls.
        let k = key.chars().next()?;
        if key.chars().count() == 1 {
            let byte = match k.to_ascii_lowercase() {
                c @ 'a'..='z' => Some(c as u8 - b'a' + 1),
                '@' | '2' => Some(0),
                '[' | '3' => Some(0x1b),
                '\\' | '4' => Some(0x1c),
                ']' | '5' => Some(0x1d),
                '^' | '6' => Some(0x1e),
                '_' | '-' | '7' => Some(0x1f),
                '/' => Some(0x1f),
                '8' => Some(0x7f),
                _ => None,
            };
            if let Some(b) = byte {
                return Some(if m.alt { vec![0x1b, b] } else { vec![b] });
            }
        }
    }

    let text = text.filter(|t| !t.is_empty())?;
    if m.caps_lock
        && !m.ctrl
        && let Some(capital) = capital(text)
    {
        return Some(capital.into_bytes());
    }
    if m.alt && !m.ctrl {
        // Option types special characters on Mac layouts (#, @, €, …); send what it typed.
        return Some(text.as_bytes().to_vec());
    }
    Some(text.as_bytes().to_vec())
}

/// The capital of a single lower-case letter, as Caps Lock types it on a Mac (Shift doesn't undo
/// it). None for anything else, and for a letter with no single capital ("ß" is "SS").
fn capital(text: &str) -> Option<String> {
    let mut chars = text.chars();
    let (Some(c), None) = (chars.next(), chars.next()) else { return None };
    let mut upper = c.to_uppercase();
    let (Some(u), None) = (upper.next(), upper.next()) else { return None };
    (u != c).then(|| u.to_string())
}

/// Ctrl+V: the key terminal agents (Claude Code, Codex) read an image from the clipboard on.
pub const IMAGE_PASTE: &[u8] = b"\x16";

/// Wrap pasted text as the program asked (bracketed paste), or turn line breaks into returns. Control characters are
/// left out: a program reads them as keys, and an Escape can end the paste early, so what follows it is typed.
pub fn paste_bytes(text: &str, bracketed: bool) -> Vec<u8> {
    let clean: String = text.chars().filter(|ch| matches!(ch, '\n' | '\r' | '\t') || !ch.is_control()).collect();
    if bracketed { format!("\x1b[200~{clean}\x1b[201~").into_bytes() } else { clean.replace("\r\n", "\r").replace('\n', "\r").into_bytes() }
}

/// A message for an agent as its user would type it, without the Return that sends it. Not a paste: Claude Code
/// marks a long paste as text from somewhere else, and the model then takes it for that rather than for a request.
pub fn typed_bytes(text: &str) -> Vec<u8> {
    let mut typed = String::with_capacity(text.len());
    // A backslash before a Return is taken as a new line, and lost. A space after it keeps it.
    let keep = |typed: &mut String| {
        if typed.ends_with('\\') {
            typed.push(' ');
        }
    };
    for ch in text.replace("\r\n", "\n").trim_end().chars() {
        match ch {
            // ⌥Return starts a new line, where Return would send.
            '\n' | '\r' => {
                keep(&mut typed);
                typed.push_str("\x1b\r");
            }
            // Tab picks a suggestion.
            '\t' => typed.push_str("    "),
            // Such as Escape, which would stop Claude.
            ch if ch.is_control() => {}
            ch => typed.push(ch),
        }
    }
    keep(&mut typed);
    if picks_from_list(&typed) {
        typed.push(' ');
    }
    typed.into_bytes()
}

/// A message for Codex, without the Return that sends it. It takes much typed at once for a paste, and the Return after
/// that for a part of it; one that says it is a paste ends where it says. To the model it is the user's own words either way.
pub fn pasted_message(text: &str) -> Vec<u8> {
    let lines = text.trim_end().replace("\r\n", "\n").replace('\r', "\n");
    let mut message: String = lines.chars().filter(|ch| matches!(ch, '\n' | '\t') || !ch.is_control()).collect();
    if picks_from_list(&message) {
        message.push(' ');
    }
    paste_bytes(&message, true)
}

/// While the name of a file is written after an @, or in Codex that of a skill after a $, Return picks from a list. A
/// space ends it.
fn picks_from_list(message: &str) -> bool {
    !message.ends_with(char::is_whitespace) && message.split_whitespace().next_back().is_some_and(|word| word.starts_with(['@', '$']))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn k(key: &str, text: Option<&str>, m: Mods) -> Option<Vec<u8>> {
        to_bytes(key, text, m, false)
    }

    #[test]
    fn plain_text_and_enter() {
        assert_eq!(k("a", Some("a"), Mods::default()), Some(b"a".to_vec()));
        assert_eq!(k("enter", None, Mods::default()), Some(b"\r".to_vec()));
        assert_eq!(k("backspace", None, Mods::default()), Some(vec![0x7f]));
    }

    #[test]
    fn control_keys() {
        let ctrl = Mods { ctrl: true, ..Default::default() };
        assert_eq!(k("c", Some("c"), ctrl), Some(vec![3]));
        assert_eq!(k("d", Some("d"), ctrl), Some(vec![4]));
        assert_eq!(k("[", Some("["), ctrl), Some(vec![0x1b]));
    }

    #[test]
    fn arrows_respect_cursor_mode_and_modifiers() {
        assert_eq!(to_bytes("up", None, Mods::default(), false), Some(b"\x1b[A".to_vec()));
        assert_eq!(to_bytes("up", None, Mods::default(), true), Some(b"\x1bOA".to_vec()));
        let shift = Mods { shift: true, ..Default::default() };
        assert_eq!(to_bytes("right", None, shift, true), Some(b"\x1b[1;2C".to_vec()));
    }

    #[test]
    fn mac_editing_keys() {
        let cmd = Mods { cmd: true, ..Default::default() };
        let alt = Mods { alt: true, ..Default::default() };
        assert_eq!(k("left", None, cmd), Some(vec![1]));
        assert_eq!(k("backspace", None, cmd), Some(vec![0x15]));
        assert_eq!(k("left", None, alt), Some(b"\x1bb".to_vec()));
        assert_eq!(k("backspace", None, alt), Some(vec![0x17]));
        assert_eq!(k("t", Some("t"), cmd), None, "⌘ shortcuts are not typed");
        let shift = Mods { shift: true, ..Default::default() };
        assert_eq!(k("enter", None, shift), Some(b"\x1b\r".to_vec()));
    }

    #[test]
    fn caps_lock_types_capitals() {
        let caps = Mods { caps_lock: true, ..Default::default() };
        assert_eq!(k("a", Some("a"), caps), Some(b"A".to_vec()));
        assert_eq!(k("a", Some("A"), Mods { shift: true, ..caps }), Some(b"A".to_vec()), "Shift doesn't undo it on a Mac");
        assert_eq!(k("a", Some("å"), Mods { alt: true, ..caps }), Some("Å".as_bytes().to_vec()));
        assert_eq!(k("1", Some("1"), caps), Some(b"1".to_vec()), "only letters change");
        assert_eq!(k("ф", Some("ф"), caps), Some("Ф".as_bytes().to_vec()), "in any alphabet");
        assert_eq!(k("ß", Some("ß"), caps), Some("ß".as_bytes().to_vec()), "a letter with no single capital stays");
        assert_eq!(k("c", Some("c"), Mods { ctrl: true, ..caps }), Some(vec![3]), "Ctrl+C is still Ctrl+C");
        assert_eq!(k("t", Some("t"), Mods { cmd: true, ..caps }), None);
    }

    #[test]
    fn paste() {
        assert_eq!(paste_bytes("a\nb", false), b"a\rb".to_vec());
        assert_eq!(paste_bytes("a\r\n\tb", true), b"\x1b[200~a\r\n\tb\x1b[201~".to_vec());
    }

    #[test]
    fn a_paste_is_only_ever_text() {
        assert_eq!(paste_bytes("x\x1b[201~y", true), b"\x1b[200~x[201~y\x1b[201~".to_vec());
        for text in ["\x1b[20\x1b[201~1~ls\n", "\u{9b}201~ls\n", "\x03ls\n", "\x7f\x15ls\n"] {
            for bracketed in [true, false] {
                let sent = String::from_utf8(paste_bytes(text, bracketed)).unwrap();
                let inside = if bracketed { sent.strip_prefix("\x1b[200~").unwrap().strip_suffix("\x1b[201~").unwrap() } else { &sent };
                assert!(!inside.chars().any(|ch| ch.is_control() && !matches!(ch, '\n' | '\r' | '\t')), "{text:?} became {inside:?}");
            }
        }
    }

    #[test]
    fn messages_are_typed_and_never_sent_early() {
        assert_eq!(typed_bytes("Fix it\n\nplease\n"), b"Fix it\x1b\r\x1b\rplease".to_vec());
        assert_eq!(typed_bytes("a\r\nb\rc"), b"a\x1b\rb\x1b\rc".to_vec());
        assert_eq!(typed_bytes("a\tb\x1b[201~\x03"), b"a    b[201~".to_vec(), "nothing in it is a key");
        assert_eq!(typed_bytes("look at @src/main.rs"), b"look at @src/main.rs ".to_vec());
        assert_eq!(typed_bytes("use $imagegen"), b"use $imagegen ".to_vec());
        assert_eq!(typed_bytes("@a.rs is wrong"), b"@a.rs is wrong".to_vec());
        assert_eq!(typed_bytes("look at\n@a.rs"), b"look at\x1b\r@a.rs ".to_vec());
        assert_eq!(pasted_message("a\r\n\n\tb \\\nc\x1b[201~\x03"), b"\x1b[200~a\n\n\tb \\\nc[201~\x1b[201~".to_vec());
        assert_eq!(pasted_message("use $imagegen"), b"\x1b[200~use $imagegen \x1b[201~".to_vec());
        assert_eq!(typed_bytes("run a \\\n b C:\\tmp\\"), b"run a \\ \x1b\r b C:\\tmp\\ ".to_vec());
    }
}
