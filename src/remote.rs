//! The Remote Access button at the top right. Remote access is not built yet: the button marks it as
//! coming soon, and clicking it says what it will do and that it arrives in the next update.

use gpui_kit::component::Selectable;
use gpui_kit::component::popover::Popover;
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::theme::{self, c};
use crate::ui;

const ICON: &str = "icons/screen-share.svg";

/// The button and the card it opens.
pub fn button() -> AnyElement {
    Popover::new("remote-popover")
        .anchor(Anchor::TopRight)
        .trigger(Trigger { open: false })
        .content(|_, _, cx| {
            let me = cx.entity();
            div()
                .w(px(300.))
                .flex()
                .flex_col()
                .gap(px(10.))
                .p(px(4.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(ui::icon(ICON, 16.).text_color(c(theme::AMBER)))
                        .child(div().flex_1().font_weight(FontWeight::SEMIBOLD).text_color(c(theme::TEXT_STRONG)).child("Remote Access"))
                        .child(pill("Coming soon")),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .line_height(px(19.))
                        .text_color(c(theme::TEXT_SOFT))
                        .child("Open your workspace from another device: its terminals, files and Git, just as you left them."),
                )
                .child(div().text_size(px(12.)).text_color(c(theme::MUTED)).child("Arrives in the next update."))
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .child(ui::small_button("remote-ok", "Got it").on_click(move |_, window, cx| me.update(cx, |state, cx| state.dismiss(window, cx)))),
                )
        })
        .into_any_element()
}

/// A small accent-coloured label marking something not released yet.
fn pill(text: &'static str) -> Div {
    div()
        .flex_none()
        .h(px(17.))
        .px(px(6.))
        .rounded(px(9.))
        .bg(theme::ca(theme::AMBER, 0.15))
        .text_color(c(theme::AMBER))
        .text_size(px(10.5))
        .font_weight(FontWeight::SEMIBOLD)
        .flex()
        .items_center()
        .child(text)
}

/// The title-bar button; the popover marks it open while its card shows.
#[derive(IntoElement)]
struct Trigger {
    open: bool,
}

impl Selectable for Trigger {
    fn selected(mut self, selected: bool) -> Self {
        self.open = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.open
    }
}

impl RenderOnce for Trigger {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let tip = ui::tooltip("Remote Access: coming in the next update");
        ui::titlebar_button("remote-btn", ICON, "Remote Access", self.open).child(pill("Soon")).when(!self.open, |d| d.tooltip(tip))
    }
}
