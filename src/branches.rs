//! The branch button at the top right: shows the active terminal's branch, and lists the repository's
//! branches (local first, then remote ones without a local branch) to switch to, with a filter box, or to
//! open in a worktree. In a workspace with several repositories, a button before it picks the repository.

use std::path::PathBuf;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{Icon, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::git::{self, Branch};
use crate::repos::Repository;
use crate::theme::{self, c};
use crate::ui;

/// The most characters of a branch's and of a repository's name the title bar's buttons show.
const BUTTON_CHARS: usize = 36;
const REPOSITORY_CHARS: usize = 24;

pub enum BranchEvent {
    /// Tern switched branches; files, git status and terminals' branch labels need reading again.
    Switched,
    /// Another of the workspace's repositories was picked, by its folder.
    Picked(PathBuf),
    /// The folder of a worktree to show as a project.
    Worktree(PathBuf),
}

pub struct BranchPicker {
    root: Option<PathBuf>,
    /// The checked-out branch as the git panel last read it.
    label: Option<String>,
    open: bool,
    filter: Entity<InputState>,
    branches: Option<Vec<Branch>>,
    scroll: ScrollHandle,
    /// The branch something is being done with, and what its row says meanwhile.
    busy: Option<(String, &'static str)>,
    error: Option<String>,
    /// The repositories of the workspace on screen; none for a project.
    repositories: Vec<Repository>,
    picking: bool,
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
        BranchPicker {
            root: None,
            label: None,
            open: false,
            filter,
            branches: None,
            scroll: ScrollHandle::new(),
            busy: None,
            error: None,
            repositories: vec![],
            picking: false,
            _subs: vec![sub],
        }
    }

    pub fn set_root(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        if self.root.as_ref() != Some(&root) {
            self.root = Some(root);
            self.label = None;
            self.open = false;
            cx.notify();
        }
    }

    /// The checked-out branch, or None outside a repository (the button hides), and the repositories to pick from.
    pub fn show(&mut self, label: Option<String>, repositories: Vec<Repository>, cx: &mut Context<Self>) {
        if self.label != label || self.repositories != repositories {
            self.label = label;
            self.repositories = repositories;
            self.picking &= self.has_choice();
            cx.notify();
        }
    }

    /// There is a repository to pick other than the one the branch button is on.
    fn has_choice(&self) -> bool {
        self.repositories.iter().any(|r| Some(&r.root) != self.root.as_ref())
    }

    fn set_picking(&mut self, picking: bool, cx: &mut Context<Self>) {
        self.picking = picking && self.has_choice();
        cx.notify();
    }

    fn pick(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        self.set_picking(false, cx);
        if self.root.as_ref() != Some(&root) {
            cx.emit(BranchEvent::Picked(root));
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
        let read = root.clone();
        let task = cx.background_spawn(async move { git::branches(&read) });
        cx.spawn(async move |this, cx| {
            let branches = task.await;
            let _ = this.update(cx, |this, cx| {
                // Another repository may have been picked meanwhile, and these are not its branches.
                if this.root.as_ref() == Some(&root) {
                    this.branches = Some(branches);
                    cx.notify();
                }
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
        self.change(&branch.clone(), "Switching…", cx, move |root| git::switch(root, &branch).map(|()| BranchEvent::Switched));
    }

    /// Open a branch in a worktree: the one that has it checked out, or a new one beside the repository.
    fn open_worktree(&mut self, branch: Branch, cx: &mut Context<Self>) {
        self.change(&branch.clone(), "Opening…", cx, move |root| {
            let there = branch.worktree.clone().map(Ok);
            there.unwrap_or_else(|| git::add_worktree(root, &branch)).map(BranchEvent::Worktree)
        });
    }

    /// Run `f`, which has git do something with a branch of the repository, and close the list when it's done; or show
    /// what git said. One at a time, and nothing with the branch that is checked out here.
    fn change(
        &mut self,
        branch: &Branch,
        doing: &'static str,
        cx: &mut Context<Self>,
        f: impl FnOnce(&std::path::Path) -> Result<BranchEvent, String> + Send + 'static,
    ) {
        let Some(root) = self.root.clone() else { return };
        if branch.current || self.busy.is_some() {
            return;
        }
        self.busy = Some((branch.name.clone(), doing));
        self.error = None;
        cx.notify();
        let at = root.clone();
        let task = cx.background_spawn(async move { f(&at) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.busy = None;
                match result {
                    Ok(event) => {
                        this.open = false;
                        cx.emit(event);
                    }
                    // Not under another repository's branches, if one was picked meanwhile.
                    Err(msg) => this.error = (this.root.as_ref() == Some(&root)).then_some(msg),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Branch names as listed, the current one marked with * and one in another worktree with +, the last error, and
    /// the repositories to pick from with the picked one; where the list's rows are, headings too (for tests).
    pub fn test_state(&self) -> serde_json::Value {
        let mark = |b: &Branch| match (b.current, &b.worktree) {
            (true, _) => "*",
            (false, Some(_)) => "+",
            (false, None) => "",
        };
        let names: Vec<String> = self.branches.iter().flatten().map(|b| format!("{}{}", b.name, mark(b))).collect();
        let listed: Vec<String> = self.repositories.iter().filter(|_| self.has_choice()).map(|r| format!("{} {}", r.name, r.head)).collect();
        let off = self.scroll.offset();
        let rects = (0..).map_while(|i| self.scroll.bounds_for_item(i)).map(|b| {
            serde_json::json!({
                "x": f32::from(b.origin.x + off.x), "y": f32::from(b.origin.y + off.y), "w": f32::from(b.size.width), "h": f32::from(b.size.height)
            })
        });
        let rows: Vec<serde_json::Value> = rects.filter(|_| self.open).collect();
        serde_json::json!({
            "label": self.label, "open": self.open, "branches": names, "error": self.error, "rows": rows,
            "repository": self.repository().filter(|_| self.has_choice()), "repositories": listed, "picking": self.picking,
        })
    }

    /// As the lists do, by name (for tests): "switch" to a branch, open its "worktree", or "pick" a repository.
    pub fn test_op(&mut self, op: &str, name: &str, cx: &mut Context<Self>) {
        let branch = self.branches.iter().flatten().find(|b| b.name == name).cloned();
        let repository = self.repositories.iter().find(|r| r.name == name).map(|r| r.root.clone());
        match (op, branch, repository) {
            ("switch", Some(b), _) => self.switch(b, cx),
            ("worktree", Some(b), _) => self.open_worktree(b, cx),
            ("pick", _, Some(root)) => self.pick(root, cx),
            ("pick", _, None) => self.set_picking(true, cx),
            _ => {}
        }
    }

    /// What the repository the branch button is on is called in its workspace.
    fn repository(&self) -> Option<String> {
        let found = self.repositories.iter().find(|r| Some(&r.root) == self.root.as_ref()).map(|r| r.name.clone());
        found.or_else(|| self.root.as_ref().map(|r| crate::paths::file_name(r)))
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
            let doing = self.busy.as_ref().filter(|(name, _)| *name == b.name).map(|(_, doing)| *doing);
            let (me, open) = (me.clone(), me.clone());
            let (name, current, there) = (b.name.clone(), b.current, b.clone());
            let (icon, tip) = match b.worktree {
                Some(_) => ("icons/folder-open.svg", "Open its worktree"),
                None => ("icons/folder-plus.svg", "Open in new worktree"),
            };
            rows.push(
                div()
                    .id(("branch", i))
                    .group("branch-row")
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
                    .when_some(doing, |d, doing| d.child(div().flex_none().text_size(px(11.)).text_color(c(theme::FAINT)).child(doing)))
                    .when(!current && doing.is_none(), |d| {
                        d.child(div().id(("branch-worktree", i)).flex_none().invisible().group_hover("branch-row", |s| s.visible()).child(
                            ui::icon_button(("branch-worktree-btn", i), icon, tip).on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                open.update(cx, |this, cx| this.open_worktree(there.clone(), cx));
                            }),
                        ))
                    })
                    .into_any_element(),
            );
        }
        div().id("branch-list").max_h(px(360.)).overflow_y_scroll().track_scroll(&self.scroll).pb(px(4.)).children(rows).into_any_element()
    }
}

/// A name as a button shows it: a long one is cut, so the title bar's other buttons keep their place.
fn cut(name: &str, chars: usize) -> Option<String> {
    name.char_indices().nth(chars).map(|(end, _)| format!("{}…", &name[..end]))
}

impl BranchPicker {
    /// The button that picks a workspace's repository, and its list: each with the branch it is on.
    fn repository_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let name = self.repository().filter(|_| self.has_choice())?;
        let tip = match cut(&name, REPOSITORY_CHARS) {
            Some(_) => format!("Pick a repository (on {name})"),
            None => "Pick a repository".to_string(),
        };
        let (me, list) = (cx.entity(), cx.entity());
        let button = Button::new("repository-btn")
            .ghost()
            .compact()
            .icon(Icon::default().path("icons/folder-git-2.svg"))
            .label(cut(&name, REPOSITORY_CHARS).unwrap_or(name))
            .dropdown_caret(true)
            .tooltip(tip);
        let popover = Popover::new("repository-popover")
            .anchor(Anchor::TopRight)
            .open(self.picking)
            .on_open_change(move |open, _, cx| me.update(cx, |this, cx| this.set_picking(*open, cx)))
            .trigger(button)
            .content(move |_, _, cx| {
                let this = list.read(cx);
                let rows = this.repositories.iter().enumerate().map(|(i, r)| {
                    let (picked, root, list) = (Some(&r.root) == this.root.as_ref(), r.root.clone(), list.clone());
                    div()
                        .id(("repository", i))
                        .h(px(28.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .px(px(10.))
                        .rounded(px(5.))
                        .hover(|s| s.bg(c(theme::HOVER)))
                        .on_click(move |_, _, cx| list.update(cx, |this, cx| this.pick(root.clone(), cx)))
                        .child(div().w(px(14.)).flex_none().text_color(c(theme::AMBER)).when(picked, |d| d.child(ui::icon("icons/check.svg", 13.))))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(12.5))
                                .text_color(if picked { c(theme::TEXT) } else { c(theme::TEXT_SOFT) })
                                .child(r.name.clone()),
                        )
                        .child(div().flex_none().max_w(px(150.)).truncate().text_size(px(12.)).text_color(c(theme::FAINT)).child(r.head.clone()))
                });
                div().id("repository-list").w(px(300.)).max_h(px(360.)).overflow_y_scroll().children(rows)
            });
        Some(popover.into_any_element())
    }

    /// The button with the branch, and the list it opens. None outside a repository.
    fn branch_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let label = self.label.clone()?;
        // The tooltip has a cut name whole.
        let (shown, tip) = match cut(&label, BUTTON_CHARS) {
            Some(shown) => (shown, format!("Switch branch (on {label})")),
            None => (label, "Switch branch".to_string()),
        };
        let me = cx.entity();
        let me2 = me.clone();
        let popover = Popover::new("branch-popover")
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
            });
        Some(popover.into_any_element())
    }
}

impl Render for BranchPicker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let repository = self.repository_button(cx);
        div().flex().items_center().gap(px(4.)).children(repository).children(self.branch_button(cx))
    }
}
