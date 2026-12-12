//! The branch button at the top right: shows the active terminal's branch, and lists the repository's
//! branches (local first, then remote ones without a local branch) to switch to, with a filter box.

use std::path::PathBuf;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{Icon, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::git::{self, Branch};
use crate::theme::{self, c};
use crate::ui;

/// The most characters of a branch name the title bar's button shows.
const BUTTON_CHARS: usize = 36;

pub enum BranchEvent {
    /// Tern switched branches; files, git status and terminals' branch labels need reading again.
    Switched,
}

pub struct BranchPicker {
    root: Option<PathBuf>,
    /// The checked-out branch as the git panel last read it.
    label: Option<String>,
    open: bool,
    filter: Entity<InputState>,
    branches: Option<Vec<Branch>>,
    /// The branch being switched to.
    switching: Option<String>,
    error: Option<String>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<BranchEvent> for BranchPicker {}

impl BranchPicker {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Find a branch"));
        let sub = cx.subscribe(&filter, |this: &mut Self, _, e: &InputEvent, cx| match e {
            InputEvent::Change => cx.notify(),
            // Enter switches to the first branch that matches.
            InputEvent::PressEnter { .. } => {
                if let Some(b) = this.matching(cx).into_iter().find(|b| !b.current) {
                    this.switch(b, cx);
                }
            }
            _ => {}
        });
        BranchPicker { root: None, label: None, open: false, filter, branches: None, switching: None, error: None, _subs: vec![sub] }
    }

    pub fn set_root(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        if self.root.as_ref() != Some(&root) {
            self.root = Some(root);
            self.label = None;
            self.open = false;
            cx.notify();
        }
    }

    /// The checked-out branch, or None outside a repository (the button hides).
    pub fn set_label(&mut self, label: Option<String>, cx: &mut Context<Self>) {
        if self.label != label {
            self.label = label;
            cx.notify();
        }
    }

    pub fn set_open(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        if open == self.open {
            return;
        }
        self.open = open;
        if open {
            self.error = None;
            self.branches = None;
            self.filter.update(cx, |f, cx| {
                f.set_value("", window, cx);
                f.focus(window, cx);
            });
            self.load(cx);
        }
        cx.notify();
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else { return };
        let task = cx.background_spawn(async move { git::branches(&root) });
        cx.spawn(async move |this, cx| {
            let branches = task.await;
            let _ = this.update(cx, |this, cx| {
                this.branches = Some(branches);
                cx.notify();
            });
        })
        .detach();
    }

    /// Branches whose name contains the filter text, ignoring case.
    fn matching(&self, cx: &App) -> Vec<Branch> {
        let q = self.filter.read(cx).value().trim().to_lowercase();
        self.branches.iter().flatten().filter(|b| b.name.to_lowercase().contains(&q)).cloned().collect()
    }

    pub fn switch(&mut self, branch: Branch, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else { return };
        if branch.current || self.switching.is_some() {
            return;
        }
        self.switching = Some(branch.name.clone());
        self.error = None;
        cx.notify();
        let task = cx.background_spawn(async move { git::switch(&root, &branch) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.switching = None;
                match result {
                    Ok(()) => {
                        this.open = false;
                        cx.emit(BranchEvent::Switched);
                    }
                    Err(msg) => this.error = Some(msg),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Branch names as listed, the current one marked with *, and the last error (for tests).
    pub fn test_state(&self) -> serde_json::Value {
        let names: Vec<String> = self.branches.iter().flatten().map(|b| format!("{}{}", b.name, if b.current { "*" } else { "" })).collect();
        serde_json::json!({"label": self.label, "open": self.open, "branches": names, "error": self.error})
    }

    /// Switches to the branch with this name (for tests).
    pub fn test_switch(&mut self, name: &str, cx: &mut Context<Self>) {
        let branch = self.branches.iter().flatten().find(|b| b.name == name).cloned();
        if let Some(b) = branch {
            self.switch(b, cx);
        }
    }

    fn render_list(&self, cx: &App, me: &Entity<Self>) -> AnyElement {
        let Some(_) = &self.branches else {
            return div().p(px(10.)).text_size(px(12.)).text_color(c(theme::FAINT)).child("Reading branches…").into_any_element();
        };
        let matching = self.matching(cx);
        if matching.is_empty() {
            return div().p(px(10.)).text_size(px(12.)).text_color(c(theme::FAINT)).child("No branch matches.").into_any_element();
        }
        let heading = |text: &'static str| {
            div().px(px(10.)).pt(px(8.)).pb(px(3.)).text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(c(theme::FAINT)).child(text)
        };
        let mut rows: Vec<AnyElement> = vec![];
        let mut seen_remote = false;
        for (i, b) in matching.into_iter().enumerate() {
            if i == 0 && !b.remote {
                rows.push(heading("Branches").into_any_element());
            }
            if b.remote && !seen_remote {
                seen_remote = true;
                rows.push(heading("Remote branches").into_any_element());
            }
            let switching = self.switching.as_deref() == Some(b.name.as_str());
            let me = me.clone();
            let (name, current) = (b.name.clone(), b.current);
            rows.push(
                div()
                    .id(("branch", i))
                    .h(px(28.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(10.))
                    .rounded(px(5.))
                    .when(!current, |d| d.hover(|s| s.bg(c(theme::HOVER))))
                    .on_click(move |_, _, cx| me.update(cx, |this, cx| this.switch(b.clone(), cx)))
                    .child(div().w(px(14.)).flex_none().text_color(c(theme::AMBER)).when(current, |d| d.child(ui::icon("icons/check.svg", 13.))))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.5))
                            .text_color(if current { c(theme::TEXT) } else { c(theme::TEXT_SOFT) })
                            .child(name),
                    )
                    .when(switching, |d| d.child(div().flex_none().text_size(px(11.)).text_color(c(theme::FAINT)).child("Switching…")))
                    .into_any_element(),
            );
        }
        div().id("branch-list").max_h(px(360.)).overflow_y_scroll().pb(px(4.)).children(rows).into_any_element()
    }
}

impl Render for BranchPicker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(label) = self.label.clone() else { return div().into_any_element() };
        // A long name is cut so the title bar's other buttons keep their place; the tooltip has it whole.
        let (shown, tip) = match label.char_indices().nth(BUTTON_CHARS) {
            Some((end, _)) => (format!("{}…", &label[..end]), format!("Switch branch (on {label})")),
            None => (label.clone(), "Switch branch".to_string()),
        };
        let me = cx.entity();
        let me2 = me.clone();
        Popover::new("branch-popover")
            .anchor(Anchor::TopRight)
            .open(self.open)
            .on_open_change(move |open, window, cx| me.update(cx, |this, cx| this.set_open(*open, window, cx)))
            .trigger(
                Button::new("branch-btn").ghost().compact().icon(Icon::default().path("icons/git-branch.svg")).label(shown).dropdown_caret(true).tooltip(tip),
            )
            .content(move |_, _, cx| {
                let this = me2.read(cx);
                let (filter, error) = (this.filter.clone(), this.error.clone());
                let list = this.render_list(cx, &me2);
                div()
                    .w(px(320.))
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(Input::new(&filter).small())
                    .when_some(error, |d, e| {
                        d.child(div().id("branch-error").max_h(px(120.)).overflow_y_scroll().px(px(4.)).text_size(px(12.)).text_color(c(theme::RED)).child(e))
                    })
                    .child(list)
            })
            .into_any_element()
    }
}
