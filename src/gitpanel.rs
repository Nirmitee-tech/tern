//! The Git panel for the active terminal's repository. Changes: changed files as a list or a folder
//! tree; click one to see its changes. History: commits of every branch with a graph; click a commit
//! for its files, and a file for what the commit changed in it.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::git::{self, Code, Commit, FileStatus, GraphRow, RefLabel, Status};
use crate::theme::{self, c, ca};
use crate::ui::{self, icon_button};

/// Commits read at a time; "Show older commits" reads this many more.
const HISTORY_PAGE: usize = 300;
const ROW_H: f32 = 26.;
const LANE_W: f32 = 12.;
/// Lanes drawn. Lanes past the last one share it (drawn faint), so every commit keeps its dot.
const MAX_LANES: usize = 10;
const LANE_COLORS: [theme::Token; 8] = [theme::BLUE, theme::GREEN, theme::AMBER, theme::VIOLET, theme::CYAN, theme::PINK, theme::ORANGE, theme::RED];

pub enum GitPanelEvent {
    OpenDiff {
        root: PathBuf,
        file: FileStatus,
        staged: bool,
    },
    OpenFile(PathBuf),
    /// What a commit changed in one file.
    OpenCommitDiff {
        root: PathBuf,
        commit: Commit,
        file: FileStatus,
    },
    /// Number of changed files, or None outside a repository.
    Count(Option<usize>),
    /// The checked-out branch ("Detached at 1a2b3c4" when detached), or None outside a repository.
    Head(Option<String>),
    /// The list/tree choice changed (to save with the workspace).
    TreeView(bool),
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Section {
    Conflicts,
    Staged,
    Changes,
    New,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Tab {
    Changes,
    History,
}

struct History {
    root: PathBuf,
    commits: Vec<Commit>,
    graph: Vec<GraphRow>,
    /// More commits may exist past the ones read.
    more: bool,
}

/// One row of the history list.
#[derive(Clone, Copy)]
enum HistoryRow {
    Commit(usize),
    /// A file changed by the open commit: (commit, file).
    File(usize, usize),
    /// The open commit's files are being read.
    Loading(usize),
    More,
}

/// One row of the folder tree of changed files.
#[derive(Debug, PartialEq)]
enum TreeItem {
    Dir { path: String, label: String, depth: usize, open: bool },
    File { ix: usize, depth: usize },
}

#[derive(Default)]
struct Node {
    dirs: BTreeMap<String, Node>,
    files: Vec<usize>,
}

/// Changed files as a folder tree: folders before files, a folder that holds only one folder shown as
/// one row ("src/util"), and the contents of closed folders left out.
fn file_tree(files: &[FileStatus], is_closed: &dyn Fn(&str) -> bool) -> Vec<TreeItem> {
    let mut root = Node::default();
    for (ix, f) in files.iter().enumerate() {
        let mut node = &mut root;
        let mut parts: Vec<&str> = f.path.split('/').collect();
        parts.pop();
        for d in parts {
            node = node.dirs.entry(d.to_string()).or_default();
        }
        node.files.push(ix);
    }
    let mut out = vec![];
    emit_tree(&root, "", 0, is_closed, &mut out);
    out
}

fn emit_tree(node: &Node, prefix: &str, depth: usize, is_closed: &dyn Fn(&str) -> bool, out: &mut Vec<TreeItem>) {
    for (name, child) in &node.dirs {
        let (mut label, mut path, mut n) = (name.clone(), format!("{prefix}{name}"), child);
        while n.files.is_empty() && n.dirs.len() == 1 {
            let (sub, next) = n.dirs.iter().next().unwrap();
            label = format!("{label}/{sub}");
            path = format!("{path}/{sub}");
            n = next;
        }
        let open = !is_closed(&path);
        out.push(TreeItem::Dir { path: path.clone(), label, depth, open });
        if open {
            emit_tree(n, &format!("{path}/"), depth + 1, is_closed, out);
        }
    }
    out.extend(node.files.iter().map(|&ix| TreeItem::File { ix, depth }));
}

/// "now", "5m", "3h", "2d", "3w", "4mo", "2y".
fn short_age(then: i64, now: i64) -> String {
    let s = (now - then).max(0);
    let (m, h, d) = (s / 60, s / 3600, s / 86_400);
    match () {
        _ if m < 1 => "now".into(),
        _ if h < 1 => format!("{m}m"),
        _ if d < 1 => format!("{h}h"),
        _ if d < 14 => format!("{d}d"),
        _ if d < 60 => format!("{}w", d / 7),
        _ if d < 365 => format!("{}mo", d / 30),
        _ => format!("{}y", d / 365),
    }
}

fn now_secs() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

pub struct GitPanel {
    root: Option<PathBuf>,
    status: Option<Status>,
    loaded: bool,
    seq: u64,
    tab: Tab,
    tree: bool,
    /// The panel is on screen (history is read only then).
    visible: bool,
    closed_dirs: HashSet<(Section, String)>,
    history: Option<History>,
    history_seq: u64,
    history_limit: usize,
    history_loading: bool,
    /// The commit whose files are shown, and its files once read.
    open_commit: Option<(String, Option<Vec<FileStatus>>)>,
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

fn split_path(path: &str) -> (String, String) {
    match path.rsplit_once('/') {
        Some((d, n)) => (d.to_string(), n.to_string()),
        None => (String::new(), path.to_string()),
    }
}

impl GitPanel {
    pub fn new(tree: bool) -> Self {
        GitPanel {
            root: None,
            status: None,
            loaded: false,
            seq: 0,
            tab: Tab::Changes,
            tree,
            visible: false,
            closed_dirs: HashSet::new(),
            history: None,
            history_seq: 0,
            history_limit: HISTORY_PAGE,
            history_loading: false,
            open_commit: None,
        }
    }

    /// Point the panel at a folder (the active terminal's project) and read its status.
    pub fn set_root(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        if self.root.as_ref() != Some(&root) {
            self.root = Some(root);
            self.history = None;
            self.open_commit = None;
            self.history_limit = HISTORY_PAGE;
            self.refresh(cx);
        }
    }

    /// The panel was shown or hidden.
    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        self.visible = visible;
        if visible && self.tab == Tab::History {
            self.load_history(cx);
        }
    }

    pub fn file_names(&self) -> Vec<String> {
        self.status.as_ref().map(|s| s.files.iter().map(|f| f.path.clone()).collect()).unwrap_or_default()
    }

    pub fn find(&self, path: &str) -> Option<(PathBuf, FileStatus)> {
        let s = self.status.as_ref()?;
        s.files.iter().find(|f| f.path == path).map(|f| (s.root.clone(), f.clone()))
    }

    /// Reads the status again, and the history too when it is on screen.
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
                cx.emit(GitPanelEvent::Head(status.as_ref().map(head_label)));
                this.status = status;
                cx.notify();
            });
        })
        .detach();
        if self.visible && self.tab == Tab::History {
            self.load_history(cx);
        }
    }

    fn set_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.tab = tab;
        if tab == Tab::History {
            self.load_history(cx);
        }
        cx.notify();
    }

    fn set_tree(&mut self, tree: bool, cx: &mut Context<Self>) {
        self.tree = tree;
        cx.emit(GitPanelEvent::TreeView(tree));
        cx.notify();
    }

    fn toggle_dir(&mut self, section: Section, path: String, cx: &mut Context<Self>) {
        let key = (section, path);
        if !self.closed_dirs.remove(&key) {
            self.closed_dirs.insert(key);
        }
        cx.notify();
    }

    // ---------- history ----------

    fn load_history(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.status.as_ref().map(|s| s.root.clone()).or_else(|| self.root.clone()) else { return };
        self.history_seq += 1;
        let (seq, limit) = (self.history_seq, self.history_limit);
        self.history_loading = true;
        let task = cx.background_spawn({
            let root = root.clone();
            async move {
                let commits = git::log(&root, limit);
                let graph = git::graph(&commits);
                (commits, graph)
            }
        });
        cx.spawn(async move |this, cx| {
            let (commits, graph) = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.history_seq != seq {
                    return;
                }
                let more = commits.len() >= limit;
                if this.open_commit.as_ref().is_some_and(|(h, _)| !commits.iter().any(|c| c.hash == *h)) {
                    this.open_commit = None;
                }
                this.history = Some(History { root, commits, graph, more });
                this.history_loading = false;
                cx.notify();
            });
        })
        .detach();
    }

    fn show_more(&mut self, cx: &mut Context<Self>) {
        self.history_limit += HISTORY_PAGE;
        self.load_history(cx);
    }

    /// Shows or hides the files a commit changed.
    fn toggle_commit(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(h) = &self.history else { return };
        let Some(commit) = h.commits.get(ix).cloned() else { return };
        if self.open_commit.as_ref().is_some_and(|(hash, _)| *hash == commit.hash) {
            self.open_commit = None;
            cx.notify();
            return;
        }
        self.open_commit = Some((commit.hash.clone(), None));
        cx.notify();
        let root = h.root.clone();
        let task = cx.background_spawn(async move { git::commit_files(&root, &commit) });
        cx.spawn(async move |this, cx| {
            let files = task.await;
            let _ = this.update(cx, |this, cx| {
                if let Some((hash, slot)) = this.open_commit.as_mut() {
                    if this.history.as_ref().and_then(|h| h.commits.get(ix)).is_some_and(|c| c.hash == *hash) {
                        *slot = Some(files);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn history_rows(&self) -> Vec<HistoryRow> {
        let Some(h) = &self.history else { return vec![] };
        let mut rows = Vec::with_capacity(h.commits.len() + 1);
        for (i, commit) in h.commits.iter().enumerate() {
            rows.push(HistoryRow::Commit(i));
            if let Some((hash, files)) = &self.open_commit {
                if *hash == commit.hash {
                    match files {
                        None => rows.push(HistoryRow::Loading(i)),
                        Some(files) => rows.extend((0..files.len()).map(|f| HistoryRow::File(i, f))),
                    }
                }
            }
        }
        if h.more {
            rows.push(HistoryRow::More);
        }
        rows
    }

    fn render_history_rows(&mut self, range: std::ops::Range<usize>, _: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let rows = self.history_rows();
        let Some(h) = &self.history else { return vec![] };
        let now = now_secs();
        range
            .filter_map(|r| {
                Some(match *rows.get(r)? {
                    HistoryRow::Commit(i) => {
                        let commit = &h.commits[i];
                        let open = self.open_commit.as_ref().is_some_and(|(hash, _)| *hash == commit.hash);
                        let short = &commit.hash[..commit.hash.len().min(7)];
                        let tip = format!(
                            "{}\n{} · {} · {}",
                            commit.subject,
                            commit.author,
                            crate::store::time_ago(commit.time as u64 * 1000, now as u64 * 1000),
                            short
                        );
                        div()
                            .id(("hist", r))
                            .h(px(ROW_H))
                            .w_full()
                            .flex()
                            .items_center()
                            .pr(px(10.))
                            .when(open, |d| d.bg(c(theme::RAISED)))
                            .when(!open, |d| d.hover(|s| s.bg(c(theme::HOVER))))
                            .tooltip(ui::tooltip(tip))
                            .on_click(cx.listener(move |this, _, _, cx| this.toggle_commit(i, cx)))
                            .child(graph_cell(Some(&h.graph[i]), commit.is_head))
                            .child(
                                div().flex_1().min_w_0().flex().items_center().gap(px(5.)).children(commit.refs.iter().map(ref_pill)).child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(12.5))
                                        .text_color(if commit.is_head { c(theme::TEXT) } else { c(theme::TEXT_SOFT) })
                                        .when(commit.is_head, |d| d.font_weight(FontWeight::MEDIUM))
                                        .child(commit.subject.clone()),
                                ),
                            )
                            .child(div().flex_none().pl(px(8.)).text_size(px(11.)).text_color(c(theme::FAINT)).child(short_age(commit.time, now)))
                            .into_any_element()
                    }
                    HistoryRow::File(i, f) => {
                        let Some((_, Some(files))) = &self.open_commit else { return None };
                        let file = files.get(f)?.clone();
                        let (dir, name) = split_path(&file.path);
                        let code = file.index;
                        let (root, commit) = (h.root.clone(), h.commits[i].clone());
                        let tip = match &file.orig_path {
                            Some(orig) => format!("{}: {} → {}", code.describe(), orig, file.path),
                            None => format!("{}: {}", code.describe(), file.path),
                        };
                        div()
                            .id(("hist-file", r))
                            .h(px(ROW_H))
                            .w_full()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .pr(px(10.))
                            .bg(ca(theme::RAISED, 0.5))
                            .hover(|s| s.bg(c(theme::HOVER)))
                            .tooltip(ui::tooltip(tip))
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(GitPanelEvent::OpenCommitDiff { root: root.clone(), commit: commit.clone(), file: file.clone() })
                            }))
                            .child(graph_cell(None, false).below(&h.graph[i].below).pad(18.))
                            .child(
                                div()
                                    .w(px(10.))
                                    .flex_none()
                                    .font_family("Menlo")
                                    .text_size(px(11.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(code_color(code))
                                    .child(code.letter()),
                            )
                            .child(div().flex_none().max_w(relative(0.6)).truncate().text_size(px(12.5)).child(name))
                            .child(div().flex_1().min_w_0().truncate().text_size(px(11.5)).text_color(c(theme::FAINT)).child(dir))
                            .into_any_element()
                    }
                    HistoryRow::Loading(i) => div()
                        .h(px(ROW_H))
                        .flex()
                        .items_center()
                        .child(graph_cell(None, false).below(&h.graph[i].below).pad(18.))
                        .child(div().text_size(px(12.)).text_color(c(theme::FAINT)).child("Reading changed files…"))
                        .into_any_element(),
                    HistoryRow::More => div()
                        .id("hist-more")
                        .h(px(ROW_H))
                        .flex()
                        .items_center()
                        .px(px(13.))
                        .text_size(px(12.))
                        .text_color(c(theme::BLUE))
                        .hover(|s| s.text_color(c(theme::TEXT)))
                        .on_click(cx.listener(|this, _, _, cx| this.show_more(cx)))
                        .child("Show older commits")
                        .into_any_element(),
                })
            })
            .collect()
    }

    // ---------- changes ----------

    fn row(&self, ix: usize, f: &FileStatus, section: Section, root: &Path, depth: Option<usize>, cx: &mut Context<Self>) -> AnyElement {
        let code = match section {
            Section::Staged => f.index,
            Section::Changes => f.worktree,
            Section::Conflicts => Code::Conflict,
            Section::New => Code::Untracked,
        };
        let (dir, name) = split_path(&f.path);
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
            .pl(px(13. + depth.map_or(0., |d| 14. * d as f32 + 18.)))
            .pr(px(13.))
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
            .child(div().flex_none().max_w(relative(0.7)).truncate().when(code == Code::Deleted, |d| d.line_through().text_color(c(theme::MUTED))).child(name))
            .when(depth.is_none(), |d| d.child(div().flex_1().min_w_0().truncate().text_size(px(12.)).text_color(c(theme::FAINT)).child(dir)))
            .into_any_element()
    }

    fn dir_row(&self, ix: usize, section: Section, path: &str, label: &str, depth: usize, open: bool, cx: &mut Context<Self>) -> AnyElement {
        let path = path.to_string();
        div()
            .id(("git-dir", ix))
            .h(px(26.))
            .flex()
            .items_center()
            .gap(px(4.))
            .pl(px(13. + 14. * depth as f32))
            .pr(px(13.))
            .hover(|s| s.bg(c(theme::HOVER)))
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_dir(section, path.clone(), cx)))
            .child(
                div()
                    .w(px(16.))
                    .flex_none()
                    .text_color(c(theme::FAINT))
                    .child(ui::icon(if open { "icons/chevron-down.svg" } else { "icons/chevron-right.svg" }, 12.)),
            )
            .child(div().min_w_0().truncate().text_color(c(theme::TEXT_SOFT)).child(label.to_string()))
            .into_any_element()
    }

    fn section(&self, label: &'static str, files: &[FileStatus], section: Section, root: &Path, start: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        if files.is_empty() {
            return None;
        }
        let rows: Vec<AnyElement> = if self.tree {
            let closed = |p: &str| self.closed_dirs.contains(&(section, p.to_string()));
            file_tree(files, &closed)
                .into_iter()
                .enumerate()
                .map(|(n, item)| match item {
                    TreeItem::Dir { path, label, depth, open } => self.dir_row(start + n, section, &path, &label, depth, open, cx),
                    TreeItem::File { ix, depth } => self.row(start + n, &files[ix], section, root, Some(depth), cx),
                })
                .collect()
        } else {
            files.iter().enumerate().map(|(i, f)| self.row(start + i, f, section, root, None, cx)).collect()
        };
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
                .children(rows)
                .into_any_element(),
        )
    }

    // ---------- tests ----------

    /// What the panel lists, one string per row (for tests).
    pub fn test_rows(&self) -> Vec<String> {
        if self.tab == Tab::History {
            let Some(h) = &self.history else { return vec![] };
            return self
                .history_rows()
                .into_iter()
                .map(|r| match r {
                    HistoryRow::Commit(i) => {
                        let c = &h.commits[i];
                        let refs: Vec<String> = c
                            .refs
                            .iter()
                            .map(|r| match r {
                                RefLabel::Branch { name, head: true } => format!("{name}*"),
                                RefLabel::Branch { name, .. } | RefLabel::Remote(name) => name.clone(),
                                RefLabel::Tag(t) => format!("tag {t}"),
                            })
                            .collect();
                        format!(
                            "{}{} {}{}",
                            h.graph[i].col,
                            if c.is_head { "@" } else { "*" },
                            c.subject,
                            if refs.is_empty() { String::new() } else { format!(" [{}]", refs.join(", ")) }
                        )
                    }
                    HistoryRow::File(_, f) => match &self.open_commit {
                        Some((_, Some(files))) => format!("    {} {}", files[f].index.letter(), files[f].path),
                        _ => String::new(),
                    },
                    HistoryRow::Loading(_) => "    …".into(),
                    HistoryRow::More => "more".into(),
                })
                .collect();
        }
        let Some(s) = &self.status else { return vec![] };
        let g = git::group(&s.files);
        let mut out = vec![];
        for (label, files, section) in [
            ("Merge conflicts", &g.conflicts, Section::Conflicts),
            ("Staged", &g.staged, Section::Staged),
            ("Changes", &g.changes, Section::Changes),
            ("New files", &g.untracked, Section::New),
        ] {
            if files.is_empty() {
                continue;
            }
            out.push(format!("# {label}"));
            if self.tree {
                let closed = |p: &str| self.closed_dirs.contains(&(section, p.to_string()));
                for item in file_tree(files, &closed) {
                    out.push(match item {
                        TreeItem::Dir { label, depth, .. } => format!("{}{label}/", "  ".repeat(depth)),
                        TreeItem::File { ix, depth } => format!("{}{}", "  ".repeat(depth), split_path(&files[ix].path).1),
                    });
                }
            } else {
                out.extend(files.iter().map(|f| f.path.clone()));
            }
        }
        out
    }

    /// Test hooks: "tab" ("changes"/"history"), "tree" (true/false), "dir" (section label, path),
    /// "commit" (row index of a commit), "commit_file" (file index of the open commit), "more".
    pub fn test_op(&mut self, op: &str, arg: &serde_json::Value, cx: &mut Context<Self>) {
        match op {
            "tab" => self.set_tab(if arg == "history" { Tab::History } else { Tab::Changes }, cx),
            "tree" => self.set_tree(arg.as_bool().unwrap_or(true), cx),
            "dir" => {
                let section = match arg["section"].as_str().unwrap_or("") {
                    "Staged" => Section::Staged,
                    "New files" => Section::New,
                    "Merge conflicts" => Section::Conflicts,
                    _ => Section::Changes,
                };
                self.toggle_dir(section, arg["path"].as_str().unwrap_or("").to_string(), cx);
            }
            "commit" => self.toggle_commit(arg.as_u64().unwrap_or(0) as usize, cx),
            "commit_file" => {
                let (Some(h), Some((hash, Some(files)))) = (&self.history, &self.open_commit) else { return };
                let Some(commit) = h.commits.iter().find(|c| c.hash == *hash).cloned() else { return };
                if let Some(file) = files.get(arg.as_u64().unwrap_or(0) as usize).cloned() {
                    cx.emit(GitPanelEvent::OpenCommitDiff { root: h.root.clone(), commit, file });
                }
            }
            "more" => self.show_more(cx),
            _ => {}
        }
    }
}

/// The branch name, or "Detached at 1a2b3c4", or "No commits yet".
fn head_label(s: &Status) -> String {
    s.branch.clone().unwrap_or_else(|| match &s.commit {
        Some(sha) => format!("Detached at {}", &sha[..sha.len().min(7)]),
        None => "No commits yet".into(),
    })
}

fn ref_pill(r: &RefLabel) -> AnyElement {
    let (text, fg, bg) = match r {
        RefLabel::Branch { name, head: true } => (name.clone(), theme::AMBER, ca(theme::AMBER, 0.16)),
        RefLabel::Branch { name, .. } => (name.clone(), theme::BLUE, ca(theme::BLUE, 0.14)),
        RefLabel::Remote(name) => (name.clone(), theme::MUTED, ca(theme::MUTED, 0.12)),
        RefLabel::Tag(t) => (t.clone(), theme::VIOLET, ca(theme::VIOLET, 0.14)),
    };
    div()
        .flex_none()
        .max_w(px(110.))
        .truncate()
        .px(px(5.))
        .h(px(17.))
        .flex()
        .items_center()
        .rounded(px(4.))
        .bg(bg)
        .text_size(px(11.))
        .text_color(c(fg))
        .child(text)
        .into_any_element()
}

/// The graph part of a history row: lines and the commit's dot, or just the lanes that run past (for
/// the rows under an open commit).
struct GraphCell {
    row: Option<GraphRow>,
    below: Vec<(usize, usize)>,
    head: bool,
    lanes: usize,
    /// Extra room after the lanes.
    pad: f32,
}

/// Each row is as wide as the lanes it draws, so text starts right after the graph.
fn graph_cell(row: Option<&GraphRow>, head: bool) -> GraphCell {
    GraphCell { row: row.cloned(), below: vec![], head, lanes: row.map_or(1, |r| r.width.min(MAX_LANES)), pad: 0. }
}

impl GraphCell {
    fn below(mut self, below: &[(usize, usize)]) -> Self {
        self.below = below.to_vec();
        self.lanes = below.iter().map(|(col, _)| col + 1).max().unwrap_or(1).min(MAX_LANES);
        self
    }

    fn pad(mut self, pad: f32) -> Self {
        self.pad = pad;
        self
    }
}

impl IntoElement for GraphCell {
    type Element = AnyElement;

    fn into_element(self) -> Self::Element {
        let GraphCell { row, below, head, lanes, pad } = self;
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let x = |col: usize| bounds.origin.x + px(6. + LANE_W * col as f32 + LANE_W / 2.);
                let y = |pos: u8| bounds.origin.y + bounds.size.height * (pos as f32 / 2.);
                let color = |i: usize| c(LANE_COLORS[i % LANE_COLORS.len()]);
                let mut stroke = |from: Point<Pixels>, to: Point<Pixels>, ctrl: Option<Point<Pixels>>, color: Hsla| {
                    let mut b = PathBuilder::stroke(px(1.5));
                    b.move_to(from);
                    match ctrl {
                        Some(ctrl) => b.curve_to(to, ctrl),
                        None => b.line_to(to),
                    }
                    if let Ok(path) = b.build() {
                        window.paint_path(path, color);
                    }
                };
                // Lanes past the last drawn one are folded into it, in a faint colour.
                let last = MAX_LANES - 1;
                let lane = |col: usize| col.min(last);
                let tint = |col: usize, i: usize| if col >= last { ca(theme::MUTED, 0.5) } else { color(i) };
                let Some(row) = &row else {
                    for &(col, lc) in &below {
                        stroke(point(x(lane(col)), y(0)), point(x(lane(col)), y(2)), None, tint(col, lc));
                    }
                    return;
                };
                for s in &row.segments {
                    let (from, to) = (point(x(lane(s.from.0)), y(s.from.1)), point(x(lane(s.to.0)), y(s.to.1)));
                    // Bend into the commit from above, and out of it sideways before going down.
                    let ctrl = (from.x != to.x).then(|| if s.from.1 == 0 { point(from.x, to.y) } else { point(to.x, from.y) });
                    stroke(from, to, ctrl, tint(s.from.0.max(s.to.0), s.color));
                }
                {
                    let center = point(x(lane(row.col)), y(1));
                    let dot = |r: f32| Bounds::new(point(center.x - px(r), center.y - px(r)), size(px(2. * r), px(2. * r)));
                    if head {
                        window.paint_quad(fill(dot(5.5), c(theme::TEXT)).corner_radii(px(5.5)));
                    }
                    window.paint_quad(fill(dot(4.), color(row.color)).corner_radii(px(4.)));
                }
            },
        )
        .w(px(12. + LANE_W * lanes as f32 + pad))
        .h_full()
        .flex_none()
        .into_any_element()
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
        let in_repo = self.status.is_some();
        let (title, sync) = match &self.status {
            None => (div().child("Git").into_any_element(), String::new()),
            Some(s) => {
                let mut sync = vec![];
                if s.ahead > 0 {
                    sync.push(format!("{} to push", s.ahead));
                }
                if s.behind > 0 {
                    sync.push(format!("{} to pull", s.behind));
                }
                (
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(ui::icon("icons/git-branch.svg", 14.).text_color(c(theme::AMBER)))
                        .child(div().truncate().child(head_label(s)))
                        .into_any_element(),
                    sync.join(", "),
                )
            }
        };
        let body: AnyElement = match (&self.status, self.tab) {
            (None, _) if !self.loaded => note(&["Reading git status…"]),
            (None, _) => note(&["This folder is not in a git repository.", "Run git init in the terminal to start one."]),
            (Some(_), Tab::History) => match &self.history {
                None => note(&["Reading the history…"]),
                Some(h) if h.commits.is_empty() => note(&["No commits yet."]),
                Some(_) => {
                    uniform_list("git-history", self.history_rows().len(), cx.processor(Self::render_history_rows)).flex_1().py(px(4.)).into_any_element()
                }
            },
            (Some(s), Tab::Changes) => {
                let s = s.clone();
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
                    n += files.len() * 2; // room for folder rows in tree view
                }
                if sections.is_empty() {
                    sections.push(note(&["No changes.", "Your files match the last commit."]));
                }
                div().id("git-body").flex_1().min_h_0().overflow_y_scroll().pb(px(16.)).children(sections).into_any_element()
            }
        };
        let count = self.status.as_ref().map(|s| s.files.len()).filter(|n| *n > 0);
        let tab = |id: &'static str, label: &'static str, which: Tab, badge: Option<usize>, cx: &mut Context<Self>| {
            let on = self.tab == which;
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(6.))
                .h(px(24.))
                .px(px(10.))
                .rounded(px(6.))
                .text_size(px(12.5))
                .when(on, |d| d.bg(c(theme::RAISED)).text_color(c(theme::TEXT)))
                .when(!on, |d| d.text_color(c(theme::MUTED)).hover(|s| s.text_color(c(theme::TEXT))))
                .on_click(cx.listener(move |this, _, _, cx| this.set_tab(which, cx)))
                .child(label)
                .when_some(badge, |d, n| d.child(div().text_size(px(11.)).text_color(c(theme::FAINT)).child(n.to_string())))
        };
        let tree = self.tree;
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
                div()
                    .flex()
                    .gap(px(1.))
                    .when(in_repo && self.tab == Tab::Changes, |d| {
                        d.child(
                            icon_button(
                                "git-view",
                                if tree { "icons/list.svg" } else { "icons/list-tree.svg" },
                                if tree { "View as list" } else { "View as tree" },
                            )
                            .on_click(cx.listener(move |this, _, _, cx| this.set_tree(!tree, cx))),
                        )
                    })
                    .child(icon_button("git-refresh", "icons/refresh-cw.svg", "Refresh").on_click(cx.listener(|this, _, _, cx| this.refresh(cx)))),
            ))
            .when(in_repo, |d| {
                d.child(
                    div()
                        .flex()
                        .flex_none()
                        .gap(px(2.))
                        .px(px(8.))
                        .py(px(6.))
                        .border_b_1()
                        .border_color(c(theme::LINE))
                        .child(tab("git-tab-changes", "Changes", Tab::Changes, count, cx))
                        .child(tab("git-tab-history", "History", Tab::History, None, cx))
                        .when(self.tab == Tab::History && self.history_loading && self.history.is_some(), |d| {
                            d.child(div().ml_auto().text_size(px(11.)).text_color(c(theme::FAINT)).flex().items_center().child("Updating…"))
                        }),
                )
            })
            .child(body)
    }
}

#[cfg(test)]
mod tests {
    // Not a glob: GPUI's own #[test] macro would replace the standard one.
    use super::{TreeItem, file_tree, short_age};
    use crate::git::{Code, FileStatus, Kind};

    fn file(path: &str) -> FileStatus {
        FileStatus { path: path.into(), orig_path: None, index: Code::Modified, worktree: Code::Unchanged, kind: Kind::Tracked }
    }

    #[test]
    fn builds_a_folder_tree_with_single_folder_chains_joined() {
        let files = [file("README.md"), file("src/app.rs"), file("src/ui/button.rs"), file("docs/guide/intro.md")];
        let tree = file_tree(&files, &|_| false);
        assert_eq!(
            tree,
            vec![
                TreeItem::Dir { path: "docs/guide".into(), label: "docs/guide".into(), depth: 0, open: true },
                TreeItem::File { ix: 3, depth: 1 },
                TreeItem::Dir { path: "src".into(), label: "src".into(), depth: 0, open: true },
                TreeItem::Dir { path: "src/ui".into(), label: "ui".into(), depth: 1, open: true },
                TreeItem::File { ix: 2, depth: 2 },
                TreeItem::File { ix: 1, depth: 1 },
                TreeItem::File { ix: 0, depth: 0 },
            ]
        );
        let closed = file_tree(&files, &|p| p == "src");
        assert!(closed.contains(&TreeItem::Dir { path: "src".into(), label: "src".into(), depth: 0, open: false }));
        assert!(!closed.iter().any(|t| matches!(t, TreeItem::File { ix: 1 | 2, .. })));
    }

    #[test]
    fn short_ages() {
        let now = 1_000_000_000;
        assert_eq!(short_age(now - 10, now), "now");
        assert_eq!(short_age(now - 300, now), "5m");
        assert_eq!(short_age(now - 3 * 3600, now), "3h");
        assert_eq!(short_age(now - 2 * 86_400, now), "2d");
        assert_eq!(short_age(now - 21 * 86_400, now), "3w");
        assert_eq!(short_age(now - 120 * 86_400, now), "4mo");
        assert_eq!(short_age(now - 800 * 86_400, now), "2y");
    }
}
