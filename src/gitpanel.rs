//! Changed files in the active terminal's repository. Click one to see its changes.

use std::path::{Path, PathBuf};

use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::git::{self, Code, FileStatus, Status};
use crate::theme::{self, c};
use crate::ui::{self, icon_button};

pub enum GitPanelEvent {
    OpenDiff { root: PathBuf, file: FileStatus, staged: bool },
    OpenFile(PathBuf),
    /// Number of changed files, or None outside a repository.
    Count(Option<usize>),
}

#[derive(Clone, Copy, PartialEq)]
enum Section {
    Conflicts,
    Staged,
    Changes,
    New,
}

pub struct GitPanel {
    root: Option<PathBuf>,
    status: Option<Status>,
    loaded: bool,
    seq: u64,
}

impl EventEmitter<GitPanelEvent> for GitPanel {}

fn code_color(code: Code) -> Hsla {
    match code {
        Code::Modified | Code::TypeChanged => c(theme::BLUE),
        Code::Added | Code::Untracked => c(theme::GREEN),
        Code::Deleted => c(theme::RED),
        Code::Renamed | Code::Copied => c(theme::VIOLET),
        Code::Conflict => c(theme::AMBER),
        Code::Unchanged => c(theme::MUTED),
    }
}

impl GitPanel {
    pub fn new() -> Self {
        GitPanel { root: None, status: None, loaded: false, seq: 0 }
    }

    /// Point the panel at a folder (the active terminal's project) and read its status.
    pub fn set_root(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        if self.root.as_ref() != Some(&root) {
            self.root = Some(root);
            self.refresh(cx);
        }
    }

    pub fn file_names(&self) -> Vec<String> {
        self.status.as_ref().map(|s| s.files.iter().map(|f| f.path.clone()).collect()).unwrap_or_default()
    }

    pub fn find(&self, path: &str) -> Option<(PathBuf, FileStatus)> {
        let s = self.status.as_ref()?;
        s.files.iter().find(|f| f.path == path).map(|f| (s.root.clone(), f.clone()))
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else { return };
        self.seq += 1;
        let seq = self.seq;
        let task = cx.background_spawn(async move { git::status(&root) });
        cx.spawn(async move |this, cx| {
            let status = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.seq != seq {
                    return; // a newer refresh is on its way
                }
                this.loaded = true;
                cx.emit(GitPanelEvent::Count(status.as_ref().map(|s| s.files.len())));
                this.status = status;
                cx.notify();
            });
        })
        .detach();
    }

    fn row(&self, ix: usize, f: &FileStatus, section: Section, root: &Path, cx: &mut Context<Self>) -> AnyElement {
        let code = match section {
            Section::Staged => f.index,
            Section::Changes => f.worktree,
            Section::Conflicts => Code::Conflict,
            Section::New => Code::Untracked,
        };
        let (dir, name) = match f.path.rsplit_once('/') {
            Some((d, n)) => (d.to_string(), n.to_string()),
            None => (String::new(), f.path.clone()),
        };
        let tip = match &f.orig_path {
            Some(orig) => format!("{}: {} → {}", code.describe(), orig, f.path),
            None => format!("{}: {}", code.describe(), f.path),
        };
        let file = f.clone();
        let root = root.to_path_buf();
        div()
            .id(("git-row", ix))
            .h(px(26.))
            .flex()
            .items_center()
            .gap(px(9.))
            .px(px(13.))
            .hover(|s| s.bg(c(theme::HOVER)))
            .tooltip(ui::tooltip(tip))
            .on_click(cx.listener(move |_, _, _, cx| match section {
                Section::Staged | Section::Changes => {
                    cx.emit(GitPanelEvent::OpenDiff { root: root.clone(), file: file.clone(), staged: section == Section::Staged })
                }
                _ => cx.emit(GitPanelEvent::OpenFile(root.join(&file.path))),
            }))
            .child(
                div()
                    .w(px(12.))
                    .flex_none()
                    .font_family("Menlo")
                    .text_size(px(11.5))
                    .font_weight(FontWeight::BOLD)
                    .text_color(code_color(code))
                    .child(code.letter()),
            )
            .child(
                div()
                    .flex_none()
                    .max_w(relative(0.7))
                    .truncate()
                    .when(code == Code::Deleted, |d| d.line_through().text_color(c(theme::MUTED)))
                    .child(name),
            )
            .child(div().flex_1().min_w_0().truncate().text_size(px(12.)).text_color(c(theme::FAINT)).child(dir))
            .into_any_element()
    }

    fn section(&self, label: &'static str, files: &[FileStatus], section: Section, root: &Path, start: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        if files.is_empty() {
            return None;
        }
        Some(
            div()
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .mx(px(13.))
                        .mt(px(12.))
                        .mb(px(4.))
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c(theme::MUTED))
                        .child(label)
                        .child(div().font_weight(FontWeight::NORMAL).text_color(c(theme::FAINT)).child(files.len().to_string())),
                )
                .children(files.iter().enumerate().map(|(i, f)| self.row(start + i, f, section, root, cx)))
                .into_any_element(),
        )
    }
}

fn note(lines: &[&'static str]) -> AnyElement {
    div()
        .p(px(16.))
        .flex()
        .flex_col()
        .gap(px(4.))
        .text_color(c(theme::MUTED))
        .children(lines.iter().enumerate().map(|(i, l)| div().when(i > 0, |d| d.text_color(c(theme::FAINT))).child(*l)))
        .into_any_element()
}

impl Render for GitPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (title, sync, body): (AnyElement, String, Vec<AnyElement>) = match self.status.clone() {
            None if !self.loaded => (div().child("Git").into_any_element(), String::new(), vec![note(&["Reading git status…"])]),
            None => (
                div().child("Git").into_any_element(),
                String::new(),
                vec![note(&["This folder is not in a git repository.", "Run git init in the terminal to start one."])],
            ),
            Some(s) => {
                let branch = s.branch.clone().unwrap_or_else(|| match &s.commit {
                    Some(sha) => format!("Detached at {}", &sha[..sha.len().min(7)]),
                    None => "No commits yet".into(),
                });
                let mut sync = vec![];
                if s.ahead > 0 {
                    sync.push(format!("{} to push", s.ahead));
                }
                if s.behind > 0 {
                    sync.push(format!("{} to pull", s.behind));
                }
                let g = git::group(&s.files);
                let mut sections = vec![];
                let mut n = 0;
                for (label, files, kind) in [
                    ("Merge conflicts", &g.conflicts, Section::Conflicts),
                    ("Staged", &g.staged, Section::Staged),
                    ("Changes", &g.changes, Section::Changes),
                    ("New files", &g.untracked, Section::New),
                ] {
                    if let Some(el) = self.section(label, files, kind, &s.root, n, cx) {
                        sections.push(el);
                    }
                    n += files.len();
                }
                if sections.is_empty() {
                    sections.push(note(&["No changes.", "Your files match the last commit."]));
                }
                (
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(ui::icon("icons/git-branch.svg", 14.).text_color(c(theme::AMBER)))
                        .child(div().truncate().child(branch))
                        .into_any_element(),
                    sync.join(", "),
                    sections,
                )
            }
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(ui::panel_header(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(title)
                    .when(!sync.is_empty(), |d| d.child(div().text_size(px(12.)).text_color(c(theme::MUTED)).child(sync))),
                icon_button("git-refresh", "icons/refresh-cw.svg", "Refresh").on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
            ))
            .child(div().id("git-body").flex_1().min_h_0().overflow_y_scroll().pb(px(16.)).children(body))
    }
}
