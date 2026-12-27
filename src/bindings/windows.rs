//! The keys commands have at first on Windows. Programs in a terminal need Ctrl with a letter, so Ctrl+Shift stands
//! where macOS has ⌘, as in Windows Terminal, and Ctrl+Alt where it has ⌥⌘. Of two that would then be the same, the one
//! Windows Terminal or VS Code has too keeps it, and the other has Alt+Shift.

pub const KEYS: [(&str, &[&str]); 37] = [
    ("goToDefinition", &["f12 in editor"]),
    ("quickOpen", &["alt-shift-p", "ctrl-p in editor"]),
    ("newTerminal", &["ctrl-shift-t"]),
    ("newTerminalInFolder", &["alt-shift-t"]),
    ("newProject", &["alt-shift-n"]),
    ("newTextFile", &["ctrl-alt-n"]),
    ("saveFile", &["ctrl-shift-s", "ctrl-s in editor"]),
    ("closeTab", &["ctrl-shift-w"]),
    ("toggleSidebar", &["ctrl-alt-s"]),
    ("toggleFiles", &["ctrl-shift-b"]),
    ("toggleGit", &["ctrl-shift-g"]),
    ("focusTerminal", &["ctrl-shift-j"]),
    ("clearTerminal", &["ctrl-shift-k in terminal"]),
    ("nextTerminal", &["ctrl-tab"]),
    ("previousTerminal", &["ctrl-shift-tab"]),
    ("splitTerminal", &["ctrl-shift-d in terminal"]),
    ("nextPane", &["ctrl-alt-right in terminal", "ctrl-alt-down in terminal"]),
    ("previousPane", &["ctrl-alt-left in terminal", "ctrl-alt-up in terminal"]),
    ("ownTab", &["ctrl-shift-enter in terminal"]),
    ("toggleChat", &["ctrl-shift-i"]),
    ("focusMode", &["ctrl-alt-f"]),
    ("switchTask", &["ctrl-shift-e"]),
    ("biggerText", &["ctrl-=", "ctrl-+"]),
    ("smallerText", &["ctrl--"]),
    ("defaultTextSize", &["ctrl-0"]),
    ("settings", &["ctrl-,"]),
    ("newWindow", &["ctrl-shift-n"]),
    ("openFolder", &["ctrl-shift-o"]),
    ("commandPalette", &["ctrl-shift-p"]),
    ("closeWindow", &["alt-f4"]),
    // Windows has its own for these: the Windows key with an arrow or M.
    ("minimize", &[]),
    ("quit", &["ctrl-shift-q"]),
    // Ctrl+C copies too while something is selected (terminal/view.rs).
    ("copy", &["ctrl-shift-c in terminal"]),
    ("paste", &["ctrl-shift-v in terminal", "ctrl-v in terminal"]),
    ("selectAll", &["ctrl-shift-a in terminal"]),
    // Followed by the number.
    ("project", &["ctrl-shift-"]),
    ("tab", &["ctrl-alt-"]),
];

/// What Tern doesn't do on Windows: hiding is macOS's own, and Remote Access needs Homebrew.
pub const ABSENT: [&str; 4] = ["hide", "hideOthers", "showAll", "toggleRemote"];

/// Shortcuts Windows takes for itself.
#[cfg(windows)]
pub const SYSTEM_KEYS: [(&str, &str); 9] = [
    ("alt-tab", "switching windows"),
    ("alt-shift-tab", "switching windows"),
    ("ctrl-alt-tab", "switching windows"),
    ("alt-escape", "switching windows"),
    ("alt-space", "the window's menu"),
    ("ctrl-escape", "the Start menu"),
    ("ctrl-shift-escape", "Task Manager"),
    ("ctrl-alt-delete", "the security screen"),
    ("cmd-space", "switching keyboards"),
];

/// A command's keys, if it has any on macOS.
pub fn keys(id: &str) -> Vec<String> {
    let of = |name: &str| KEYS.iter().find(|(known, _)| *known == name).map(|(_, keys)| *keys).unwrap_or_default();
    match id.strip_suffix(|last: char| last.is_ascii_digit()) {
        Some(numbered) => of(numbered).iter().map(|held| format!("{held}{}", &id[numbered.len()..])).collect(),
        None => of(id).iter().map(|key| key.to_string()).collect(),
    }
}
