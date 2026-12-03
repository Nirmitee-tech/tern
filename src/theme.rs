//! Tern's colours: a slate room with one amber light. Amber marks only where you are.

use gpui_kit::component::theme::{Theme, ThemeMode};
use gpui_kit::{App, Hsla, Rgba, px, rgb};

pub const BG: u32 = 0x171b24;
pub const RAIL: u32 = 0x1b202b;
pub const RAISED: u32 = 0x252c3a;
pub const HOVER: u32 = 0x202633;
pub const LINE: u32 = 0x2a3140;
pub const LINE_STRONG: u32 = 0x364056;
pub const TEXT: u32 = 0xd8dde6;
pub const MUTED: u32 = 0x8f98aa;
pub const FAINT: u32 = 0x5f687b;
pub const AMBER: u32 = 0xe9a84c;
pub const GREEN: u32 = 0x8cc67a;
pub const BLUE: u32 = 0x7fb0e6;
pub const RED: u32 = 0xe5806f;
pub const VIOLET: u32 = 0xc792ea;
pub const SELECTION: u32 = 0x3a5a80;

/// ANSI colours 0–15 for the terminal.
pub const ANSI: [u32; 16] = [
    0x2a3140, 0xe5806f, 0x8cc67a, 0xe9c46a, 0x7fb0e6, 0xc792ea, 0x6cc4c4, 0xc8cfdb, //
    0x606a7e, 0xf09a8b, 0xa6d996, 0xf2d389, 0x9cc5f0, 0xd8acf2, 0x8ed8d8, 0xf2f4f8,
];

/// Hex value for a terminal or group colour name (store::TAB_COLORS).
pub fn tab_color(name: &str) -> Option<u32> {
    Some(match name {
        "red" => 0xe5806f,
        "orange" => 0xf09a5a,
        "yellow" => 0xe9c46a,
        "green" => 0x8cc67a,
        "cyan" => 0x6cc4c4,
        "blue" => 0x7fb0e6,
        "violet" => 0xc792ea,
        "pink" => 0xee8fb8,
        "gray" => 0x8f98aa,
        _ => return None,
    })
}

/// The colour a new group gets: the first one no other group uses.
pub fn next_group_color(used: &[Option<String>]) -> String {
    let order = ["blue", "green", "violet", "orange", "pink", "cyan", "yellow", "red", "gray"];
    order.iter().find(|c| !used.iter().any(|u| u.as_deref() == Some(**c))).unwrap_or(&"blue").to_string()
}

pub fn c(hex: u32) -> Hsla {
    rgb(hex).into()
}

pub fn ca(hex: u32, alpha: f32) -> Hsla {
    let mut h: Hsla = rgb(hex).into();
    h.a = alpha;
    h
}

pub fn rgba(r: u8, g: u8, b: u8) -> Hsla {
    Rgba { r: r as f32 / 255., g: g as f32 / 255., b: b as f32 / 255., a: 1. }.into()
}

/// Dark component theme with Tern's colours.
pub fn apply(cx: &mut App) {
    Theme::change(ThemeMode::Dark, None, cx);
    Theme::update(cx, |t| {
        let k = &mut t.colors;
        k.background = c(BG);
        k.foreground = c(TEXT);
        k.border = c(LINE);
        k.muted = c(RAISED);
        k.muted_foreground = c(MUTED);
        k.accent = c(RAISED);
        k.accent_foreground = c(TEXT);
        k.primary = c(AMBER);
        k.primary_hover = c(0xf0b562);
        k.primary_active = c(0xd9983c);
        k.primary_foreground = c(0x1d1505);
        k.secondary = c(RAISED);
        k.secondary_hover = c(LINE_STRONG);
        k.secondary_active = c(LINE_STRONG);
        k.secondary_foreground = c(TEXT);
        k.caret = c(AMBER);
        k.ring = ca(AMBER, 0.6);
        k.selection = ca(SELECTION, 0.8);
        k.input = c(LINE_STRONG);
        k.list = c(RAIL);
        k.list_hover = c(HOVER);
        k.list_active = c(RAISED);
        k.list_active_border = c(RAISED);
        k.popover = c(0x1f2431);
        k.popover_foreground = c(TEXT);
        k.sidebar = c(RAIL);
        k.sidebar_border = c(LINE);
        k.sidebar_foreground = c(TEXT);
        k.tab_bar = c(RAIL);
        k.tab = c(RAIL);
        k.tab_active = c(BG);
        k.tab_foreground = c(MUTED);
        k.tab_active_foreground = c(TEXT);
        k.title_bar = c(RAIL);
        k.title_bar_border = c(LINE);
        k.scrollbar = Hsla::transparent_black();
        k.scrollbar_thumb = ca(0xffffff, 0.08);
        k.scrollbar_thumb_hover = ca(0xffffff, 0.16);
        k.window_border = c(LINE);
        // The code editor takes its own colours from the syntax theme.
        let mut ht = (*t.highlight_theme).clone();
        ht.style.editor_background = Some(c(BG));
        ht.style.editor_gutter_background = Some(c(BG));
        ht.style.editor_foreground = Some(c(TEXT));
        ht.style.editor_active_line = Some(c(0x1d2230));
        ht.style.editor_line_number = Some(c(0x465064));
        ht.style.editor_active_line_number = Some(c(0x9aa3b5));
        t.highlight_theme = std::sync::Arc::new(ht);
        // A steady caret: measured, a blinking one kept about 100 MB of graphics memory while the
        // editor had focus (and cost CPU in the Electron version too).
        t.cursor_blink = gpui_kit::component::input::CursorBlink::steady();
        t.radius = px(6.);
        t.font_size = px(13.);
        t.mono_font_family = "Menlo".into();
        t.mono_font_size = px(13.);
    });
}
