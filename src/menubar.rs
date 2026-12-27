//! The app's menus in the title bar of each window, on Windows, which has no menu bar of its own.

use gpui_kit::component::GlobalState;
use gpui_kit::component::menu::AppMenuBar;
use gpui_kit::prelude::*;
use gpui_kit::*;

/// Every window's.
#[derive(Default)]
struct Bars(Vec<WeakEntity<AppMenuBar>>);

impl Global for Bars {}

/// One for a new window; None where the system shows the menus.
pub fn new(cx: &mut App) -> Option<Entity<AppMenuBar>> {
    if cfg!(not(windows)) {
        return None;
    }
    let bar = AppMenuBar::new(cx);
    cx.default_global::<Bars>().0.push(bar.downgrade());
    Some(bar)
}

pub fn draw(bar: &Option<Entity<AppMenuBar>>) -> Option<Div> {
    bar.clone().map(|bar| div().flex_none().mr(px(4.)).child(bar))
}

/// Show the menus as they are now. Deferred: one of them may be what changed them, and is still handling its click.
pub fn menus_changed(cx: &mut App) {
    if cfg!(not(windows)) {
        return;
    }
    cx.defer(|cx| {
        let menus = cx.get_menus().unwrap_or_default();
        GlobalState::global_mut(cx).set_app_menus(menus);
        let bars = &mut cx.default_global::<Bars>().0;
        bars.retain(|bar| bar.upgrade().is_some());
        for bar in bars.clone() {
            let _ = bar.update(cx, |bar, cx| bar.reload(cx));
        }
    });
}
