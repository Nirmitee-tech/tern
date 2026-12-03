//! App-wide settings kept in memory: text size and the monospace font.

use gpui_kit::{App, Global, SharedString};

#[derive(Clone)]
pub struct Settings {
    pub mono_family: SharedString,
    pub font_size: f32,
}

impl Global for Settings {}

pub const DEFAULT_FONT_SIZE: f32 = 13.;

impl Settings {
    /// JetBrains Mono when installed, else Menlo (always present on macOS).
    pub fn detect(cx: &App) -> Self {
        let names = cx.text_system().all_font_names();
        let mono_family = ["JetBrains Mono", "SF Mono", "Menlo"]
            .into_iter()
            .find(|f| names.iter().any(|n| n == f))
            .unwrap_or("Menlo");
        Settings { mono_family: mono_family.into(), font_size: DEFAULT_FONT_SIZE }
    }
}
