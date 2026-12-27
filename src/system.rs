//! What each system calls things, and the font it always has.

#[cfg(not(windows))]
mod names {
    pub const NAME: &str = "macOS";
    /// Opens links, and goes to a definition.
    pub const CLICK: &str = "⌘ click";
    pub const SENDS: &str = "Return sends, ⇧Return starts a new line";
    pub const COMMIT: &str = "⌘↵";
    /// A shortcut as it is shown, and as settings.json has it.
    pub const EXAMPLE: (&str, &str) = ("⌘P", "cmd-p");
    pub const MODIFIERS: &str = "⌘, ⌃ or ⌥";
    pub const MODIFIERS_AND_SHIFT: &str = "⌘, ⌃, ⌥ or ⇧";
    pub const SHOW_FILE: &str = "Show in Finder";
    pub const MONO: &str = "Menlo";
    /// The best first; the last is always there.
    pub const MONO_FONTS: [&str; 3] = ["JetBrains Mono", "SF Mono", MONO];
}

#[cfg(windows)]
mod names {
    pub const NAME: &str = "Windows";
    pub const CLICK: &str = "Ctrl+click";
    pub const SENDS: &str = "Enter sends, Shift+Enter starts a new line";
    pub const COMMIT: &str = "Ctrl+Enter";
    pub const EXAMPLE: (&str, &str) = ("Ctrl+Shift+P", "ctrl-shift-p");
    pub const MODIFIERS: &str = "Ctrl or Alt";
    pub const MODIFIERS_AND_SHIFT: &str = "Ctrl, Alt or Shift";
    pub const SHOW_FILE: &str = "Show in File Explorer";
    pub const MONO: &str = "Consolas";
    pub const MONO_FONTS: [&str; 3] = ["JetBrains Mono", "Cascadia Mono", MONO];
}

pub use names::*;
