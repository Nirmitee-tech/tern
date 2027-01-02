//! Saved workspaces: a set of terminals and their folders, open files and layout.
//! Same JSON shape as the Electron version, so its workspaces open here unchanged.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::settings::EditorPosition;
use crate::splits::{self, Split};

/// Colours a terminal or group can be marked with (see theme::tab_color).
pub const TAB_COLORS: [&str; 9] = ["red", "orange", "yellow", "green", "cyan", "blue", "violet", "pink", "gray"];

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TerminalState {
    pub id: String,
    pub cwd: PathBuf,
    /// The folder the terminal was opened in. The file browser and Git panel stay on its project
    /// while the shell moves around with `cd`. Older files have none: it is set to `cwd` on load.
    #[serde(default)]
    pub project: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Id of the group the terminal is in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

impl TerminalState {
    pub fn new(cwd: PathBuf) -> Self {
        TerminalState { id: new_id(), project: cwd.clone(), cwd, ..Default::default() }
    }
}

/// A named set of terminals shown together, usually one project's.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Id of the section the group is filed under in the project list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    /// The project's folder, kept with it so that it stays when its last terminal closes. Older
    /// files have none: it is taken from the group's first terminal on load.
    #[serde(default, skip_serializing_if = "no_path")]
    pub folder: PathBuf,
    /// The repository `folder` is inside, which the project's panels show, noted as its last terminal
    /// closes. None when that is `folder` itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<PathBuf>,
}

impl Group {
    /// The terminals of a workspace itself, started where its file says and in none of its folders. The
    /// group has its section's id, so a workspace has one at most. It isn't a folder: it has no row in the
    /// list, in Files or in Git, and goes with its last terminal.
    pub fn is_own(&self) -> bool {
        self.section.as_ref() == Some(&self.id)
    }
}

/// Where a workspace's terminals start, from the terminal settings in its file.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct TerminalStart {
    /// `terminal.integrated.cwd`. None when the file names no one folder: people are asked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<PathBuf>,
    /// `terminal.integrated.splitCwd`: a split starts where the terminal beside it did, not where that one
    /// is now.
    pub split_there: bool,
}

fn no_start(s: &TerminalStart) -> bool {
    *s == TerminalStart::default()
}

fn no_path(p: &Path) -> bool {
    p.as_os_str().is_empty()
}

/// A named heading in the project list that holds projects (groups) and workspaces, or with a `file` a
/// workspace: the folders a VS Code workspace file lists, shown together.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Section {
    pub id: String,
    pub name: String,
    /// A workspace's colour. Its projects have none of their own (see `Workspace::color_of`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default)]
    pub collapsed: bool,
    /// The `.code-workspace` file it was opened from, whose folders its projects are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<PathBuf>,
    /// What that file says about terminals, as it was last read.
    #[serde(default, skip_serializing_if = "no_start")]
    pub terminals: TerminalStart,
    /// The section a workspace is filed under, as a project is. A heading is in none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Panel {
    Files,
    Git,
}

/// How narrow and how wide the list of a tab's terminals can be dragged. At its narrowest a name still has a few letters.
pub const SUBTABS_WIDTH: std::ops::RangeInclusive<f32> = 72.0..=420.0;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Layout {
    pub panel: Option<Panel>,
    pub panel_width: f32,
    pub rail_width: f32,
    pub editor_fraction: f32,
    /// The editor's share of the height when it is above or below the terminal.
    pub editor_height: f32,
    /// The list of a tab's terminals, in a tab with several.
    pub subtabs_width: f32,
    /// The Git panel shows changed files as a folder tree rather than a list.
    pub git_tree: bool,
    /// The project list on the left is collapsed to a strip of squares, one per project, that
    /// still switch between them.
    pub rail_collapsed: bool,
}

impl Default for Layout {
    fn default() -> Self {
        Layout {
            panel: None,
            panel_width: 280.,
            rail_width: 220.,
            editor_fraction: 0.5,
            editor_height: 0.5,
            subtabs_width: 140.,
            git_tree: false,
            rail_collapsed: false,
        }
    }
}

/// What one project has open beside its terminals: its files and which side panel. Each project
/// keeps its own, so switching projects never brings another project's files or panel along.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ProjectView {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub open_files: Vec<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_file: Option<PathBuf>,
    /// Which of the open files is the preview, the one the next file clicked takes the place of.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub panel: Option<Panel>,
    /// Where its editor goes, when that isn't what the setting says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub editor_position: Option<EditorPosition>,
}

impl ProjectView {
    pub fn is_empty(&self) -> bool {
        *self == ProjectView::default()
    }
}

/// A piece of work in Focus Mode: what it is, and the terminals of its project that it needs.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FocusTask {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Id of the project (group) it is in.
    pub project: String,
    /// Ids of its terminals. The others of its project have no tab while it is shown.
    #[serde(default)]
    pub terminals: Vec<String>,
    /// The one of them last on screen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recent: Option<String>,
}

/// Focus Mode: the window shows a few tasks in place of its projects.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Focus {
    pub on: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tasks: Vec<FocusTask>,
    /// Id of the task on screen.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shown: Option<String>,
    /// The one on screen before it, which Switch task goes back to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous: Option<String>,
    /// The tasks there were when Focus Mode was last left. A session starts with none, and offers these.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ended: Vec<FocusTask>,
}

impl Focus {
    fn is_default(&self) -> bool {
        *self == Focus::default()
    }

    pub fn task(&self, id: &str) -> Option<&FocusTask> {
        self.tasks.iter().find(|t| t.id == id)
    }

    pub fn task_mut(&mut self, id: &str) -> Option<&mut FocusTask> {
        self.tasks.iter_mut().find(|t| t.id == id)
    }

    /// The task on screen.
    pub fn shown_task(&self) -> Option<&FocusTask> {
        self.task(self.shown.as_deref().filter(|_| self.on)?)
    }

    /// Start a session, with no task in it.
    pub fn begin(&mut self) {
        *self = Focus { on: true, ended: std::mem::take(&mut self.ended), ..Default::default() };
    }

    /// End it. Its tasks are kept for the next one to offer; a session that had none leaves those there were.
    pub fn end(&mut self) {
        let tasks = std::mem::take(&mut self.tasks);
        let ended = if tasks.is_empty() { std::mem::take(&mut self.ended) } else { tasks };
        *self = Focus { ended, ..Default::default() };
    }

    /// Take up the last session's tasks again, the first of them on screen.
    pub fn bring_back(&mut self) {
        self.tasks.append(&mut self.ended);
        self.shown = self.tasks.first().map(|t| t.id.clone());
    }

    /// Put a task on screen. Returns whether there is one with that id.
    pub fn show(&mut self, id: &str) -> bool {
        if self.task(id).is_none() {
            return false;
        }
        if self.shown.as_deref() != Some(id) {
            self.previous = self.shown.replace(id.to_string());
        }
        true
    }

    /// The task Switch task goes to: the one shown before, else the next in the list.
    pub fn switch_to(&self) -> Option<&str> {
        let at = self.tasks.iter().position(|t| self.shown.as_ref() == Some(&t.id));
        let next = || self.tasks.get(at.map_or(0, |i| (i + 1) % self.tasks.len())).map(|t| t.id.as_str());
        let last = self.previous.as_deref().filter(|id| self.task(id).is_some() && self.shown.as_deref() != Some(id));
        last.or_else(next).filter(|id| self.shown.as_deref() != Some(id))
    }

    /// Take a task out of the list. If it was on screen, the one shown before it is, else the one that takes its
    /// place, or the last.
    pub fn remove(&mut self, id: &str) {
        let Some(at) = self.tasks.iter().position(|t| t.id == id) else { return };
        self.tasks.remove(at);
        self.previous = self.previous.take().filter(|p| p != id);
        if self.shown.as_deref() == Some(id) {
            let near = || self.tasks.get(at).or(self.tasks.last()).map(|t| t.id.clone());
            self.shown = self.previous.take().or_else(near);
        }
    }

    /// Drop what is gone: tasks whose project `stays` says is not there, and terminals that aren't.
    fn normalize(&mut self, stays: impl Fn(&str) -> bool, terminals: &std::collections::HashSet<String>) {
        if !self.on && !self.tasks.is_empty() {
            self.end();
        }
        let mut seen = std::collections::HashSet::new();
        for list in [&mut self.tasks, &mut self.ended] {
            list.retain(|t| !t.id.is_empty() && stays(&t.project) && seen.insert(t.id.clone()));
            for t in list {
                if t.title.trim().is_empty() {
                    t.title = "Task".into();
                }
                t.terminals.retain(|id| terminals.contains(id));
                t.recent = t.recent.take().filter(|id| t.terminals.contains(id));
            }
        }
        let known = |id: &String| self.tasks.iter().any(|t| t.id == *id);
        self.previous = self.previous.take().filter(known);
        self.shown = self.shown.take().filter(known).or_else(|| self.tasks.first().map(|t| t.id.clone()));
    }
}

/// A project's key in `Workspace::projects`: its group's id, or "" for the terminals in no group.
pub fn project_key(group: &Option<String>) -> String {
    group.clone().unwrap_or_default()
}

/// How a workspace's key in `Workspace::projects` starts: a section open as a workspace keeps its
/// files and panel there too. Group ids are hex digits, so it can't be taken for one.
pub const WORKSPACE_KEY: &str = "section:";

/// A section's key in `Workspace::projects`, for when it is open as a workspace.
pub fn workspace_key(section: &str) -> String {
    format!("{WORKSPACE_KEY}{section}")
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct Bounds {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Workspace {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub folder: PathBuf,
    #[serde(default)]
    pub terminals: Vec<TerminalState>,
    #[serde(default)]
    pub groups: Vec<Group>,
    /// Where the terminals in no group come in the project list: after this many of `groups`.
    #[serde(default)]
    pub loose_at: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sections: Vec<Section>,
    #[serde(default)]
    pub active_terminal_id: Option<String>,
    /// The key in `projects` of the project (or workspace) on screen when no terminal is: one whose
    /// terminals were all closed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shown: Option<String>,
    /// The shown project's open files, active file and side panel (`layout.panel`), as older
    /// versions and the Electron version read them. Every project's own are in `projects`.
    #[serde(default)]
    pub open_files: Vec<PathBuf>,
    #[serde(default)]
    pub active_file: Option<PathBuf>,
    #[serde(default)]
    pub layout: Layout,
    /// Each project's open files and side panel, by `project_key`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub projects: BTreeMap<String, ProjectView>,
    /// The tabs that hold several terminals, by terminal id. A terminal in none has a tab of its own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub splits: Vec<Split>,
    #[serde(default, skip_serializing_if = "Focus::is_default")]
    pub focus: Focus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bounds: Option<Bounds>,
    #[serde(default)]
    pub created_at: u64,
    #[serde(default)]
    pub last_opened_at: u64,
}

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

pub fn new_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    format!("{:x}{:x}", now_ms(), (std::process::id() as u64) << 8 | n)
}

impl Workspace {
    pub fn new(folder: &Path) -> Self {
        let t = TerminalState::new(folder.to_path_buf());
        let now = now_ms();
        Workspace {
            id: new_id(),
            name: crate::paths::file_name(folder),
            folder: folder.to_path_buf(),
            active_terminal_id: Some(t.id.clone()),
            shown: None,
            terminals: vec![t],
            groups: vec![],
            loose_at: 0,
            sections: vec![],
            open_files: vec![],
            active_file: None,
            layout: Layout::default(),
            projects: BTreeMap::new(),
            splits: vec![],
            focus: Focus::default(),
            bounds: None,
            created_at: now,
            last_opened_at: now,
        }
    }

    /// The section `sid` is a workspace: it has a workspace file.
    pub fn is_workspace(&self, sid: &str) -> bool {
        self.sections.iter().any(|s| s.id == sid && s.file.is_some())
    }

    /// The section whose heading `sid` is listed under, when it is a workspace filed under one.
    pub fn heading_of(&self, sid: &str) -> Option<&str> {
        self.sections.iter().find(|s| s.id == sid).and_then(|s| s.section.as_deref())
    }

    /// Drop the sections with nothing in them: no project, nor a workspace that has one.
    pub fn drop_empty_sections(&mut self) {
        let mut filed: std::collections::HashSet<String> = self.groups.iter().filter_map(|g| g.section.clone()).collect();
        let holders: Vec<String> = self.sections.iter().filter(|s| filed.contains(&s.id)).filter_map(|s| s.section.clone()).collect();
        filed.extend(holders);
        self.sections.retain(|s| filed.contains(&s.id));
    }

    /// The colour a project is shown in: its own, or its workspace's, which is one for all its folders.
    pub fn color_of<'a>(&'a self, group: &'a Group) -> Option<&'a str> {
        let workspace = self.sections.iter().find(|s| s.file.is_some() && group.section.as_ref() == Some(&s.id));
        workspace.map_or(group.color.as_deref(), |s| s.color.as_deref())
    }

    /// The colours of the projects and workspaces there are, for a new one to differ from.
    pub fn used_colors(&self) -> Vec<Option<String>> {
        self.groups.iter().map(|g| g.color.clone()).chain(self.sections.iter().map(|s| s.color.clone())).collect()
    }

    /// The folders of its projects, for the list of recent workspaces: those its terminals were opened
    /// in, then those of projects with no terminal. With no project, the one it was opened with.
    pub fn folders(&self) -> Vec<&Path> {
        let empty = self.groups.iter().filter(|g| !self.terminals.iter().any(|t| t.group.as_ref() == Some(&g.id)));
        let mut folders: Vec<&Path> = vec![];
        for f in self.terminals.iter().map(|t| t.project.as_path()).chain(empty.map(|g| g.folder.as_path())) {
            if !folders.contains(&f) {
                folders.push(f);
            }
        }
        if folders.is_empty() && !self.folder.as_os_str().is_empty() {
            folders.push(&self.folder);
        }
        folders
    }

    /// Repair fields so a hand-edited or older file cannot break the app.
    fn normalize(mut self) -> Self {
        if self.folder.as_os_str().is_empty()
            && let Some(t) = self.terminals.first()
        {
            self.folder = t.cwd.clone();
        }
        if self.name.trim().is_empty() {
            self.name = crate::paths::file_name(&self.folder);
        }
        self.terminals.retain(|t| !t.id.is_empty() && t.cwd.is_absolute());
        let valid_color = |c: &mut Option<String>| {
            if c.as_deref().is_some_and(|c| !TAB_COLORS.contains(&c)) {
                *c = None;
            }
        };
        let mut seen = std::collections::HashSet::new();
        self.groups.retain(|g| !g.id.is_empty() && seen.insert(g.id.clone()));
        for g in &mut self.groups {
            valid_color(&mut g.color);
            if g.name.trim().is_empty() {
                g.name = "Group".into();
            }
        }
        for t in &mut self.terminals {
            if t.title.as_deref().is_some_and(|s| s.trim().is_empty()) {
                t.title = None;
            }
            valid_color(&mut t.color);
            if !t.project.is_absolute() {
                t.project = t.cwd.clone();
            }
            if t.group.as_ref().is_some_and(|g| !self.groups.iter().any(|x| &x.id == g)) {
                t.group = None;
            }
        }
        // A project keeps its folder; an older file's is the folder of its first terminal.
        for g in self.groups.iter_mut().filter(|g| !g.folder.is_absolute()) {
            let first = self.terminals.iter().find(|t| t.group.as_ref() == Some(&g.id));
            g.folder = first.map(|t| t.project.clone()).unwrap_or_default();
        }
        for g in &mut self.groups {
            g.root = g.root.take().filter(|r| r.is_absolute());
        }
        // A group with neither a folder nor a terminal is gone, and so is a section with no groups left.
        self.groups.retain(|g| g.folder.is_absolute());
        let mut seen = std::collections::HashSet::new();
        self.sections.retain(|s| !s.id.is_empty() && seen.insert(s.id.clone()));
        for g in &mut self.groups {
            if g.section.as_ref().is_some_and(|s| !self.sections.iter().any(|x| &x.id == s)) {
                g.section = None;
            }
        }
        // Only a workspace is in a section, and only in a heading.
        let headings: Vec<String> = self.sections.iter().filter(|s| s.file.is_none()).map(|s| s.id.clone()).collect();
        for s in &mut self.sections {
            s.section = s.section.take().filter(|h| s.file.is_some() && headings.contains(h));
        }
        self.drop_empty_sections();
        for s in &mut self.sections {
            if s.name.trim().is_empty() {
                s.name = "Section".into();
            }
            valid_color(&mut s.color);
            if s.file.is_none() {
                s.color = None;
                continue;
            }
            // An older file has a colour for each folder of a workspace, which takes the first's.
            let folders = self.groups.iter_mut().filter(|g| g.section.as_ref() == Some(&s.id));
            let first = folders.fold(None, |first, g| first.or(g.color.take()));
            s.color = s.color.take().or(first);
        }
        let mut live: std::collections::HashSet<String> = self.terminals.iter().map(|t| project_key(&t.group)).collect();
        live.extend(self.groups.iter().map(|g| g.id.clone()));
        live.extend(self.sections.iter().filter(|s| s.file.is_some()).map(|s| workspace_key(&s.id)));
        self.shown = self.shown.take().filter(|k| !k.is_empty() && live.contains(k));
        if self.shown.is_some() {
            self.active_terminal_id = None;
        } else if !self.active_terminal_id.as_ref().is_some_and(|id| self.terminals.iter().any(|t| &t.id == id)) {
            self.active_terminal_id = self.terminals.first().map(|t| t.id.clone());
        }
        self.open_files.retain(|f| f.is_absolute());
        if !self.active_file.as_ref().is_some_and(|f| self.open_files.contains(f)) {
            self.active_file = self.open_files.first().cloned();
        }
        // What a section had open while a setting made it a workspace goes to its project on screen, or
        // its first: it is a heading now.
        for s in self.sections.iter().filter(|s| s.file.is_none()) {
            let Some(old) = self.projects.remove(&workspace_key(&s.id)) else { continue };
            let shown = self.terminals.iter().find(|t| self.active_terminal_id.as_ref() == Some(&t.id)).and_then(|t| t.group.as_ref());
            let inside = |g: &&Group| g.section.as_ref() == Some(&s.id);
            let group = self.groups.iter().filter(inside).find(|g| Some(&g.id) == shown).or(self.groups.iter().find(inside));
            let Some(group) = group else { continue };
            let there = self.projects.entry(group.id.clone()).or_default();
            for f in old.open_files {
                if !there.open_files.contains(&f) {
                    there.open_files.push(f);
                }
            }
            there.active_file = there.active_file.take().or(old.active_file);
            there.panel = there.panel.or(old.panel);
        }
        // Each project's, and each workspace's.
        self.projects.retain(|k, _| live.contains(k));
        for v in self.projects.values_mut() {
            v.open_files.retain(|f| f.is_absolute());
            if !v.active_file.as_ref().is_some_and(|f| v.open_files.contains(f)) {
                v.active_file = v.open_files.first().cloned();
            }
            v.preview = v.preview.take().filter(|f| v.open_files.contains(f));
        }
        self.projects.retain(|_, v| !v.is_empty());
        splits::repair(&mut self.splits, |id| self.terminals.iter().any(|t| t.id == id));
        let open = self.terminals.iter().map(|t| t.id.clone()).collect();
        self.focus.normalize(|project| self.groups.iter().any(|g| g.id == project), &open);
        let l = &mut self.layout;
        l.panel_width = l.panel_width.clamp(180., 700.);
        l.rail_width = l.rail_width.clamp(150., 480.);
        l.editor_fraction = l.editor_fraction.clamp(0.15, 0.85);
        l.editor_height = l.editor_height.clamp(0.15, 0.85);
        l.subtabs_width = l.subtabs_width.clamp(*SUBTABS_WIDTH.start(), *SUBTABS_WIDTH.end());
        self
    }

    /// A file from before each project kept its own files has only what was on screen
    /// (`open_files`, `active_file`, `layout.panel`): that belongs to the project shown then, the
    /// active terminal's. So does what a window showed that had no terminal left. For workspaces
    /// read from disk, after `normalize`; a workspace saved since has `projects` whenever it has
    /// anything open.
    fn adopt_legacy_view(mut self) -> Self {
        if self.projects.is_empty() && (!self.open_files.is_empty() || self.layout.panel.is_some()) {
            let shown = self.terminals.iter().find(|t| self.active_terminal_id.as_ref() == Some(&t.id)).map(|t| project_key(&t.group)).unwrap_or_default();
            let view =
                ProjectView { open_files: self.open_files.clone(), active_file: self.active_file.clone(), panel: self.layout.panel, ..Default::default() };
            self.projects.insert(shown, view);
        }
        self
    }
}

/// What `Store::put` changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Put {
    /// The workspace was already stored just so.
    Unchanged,
    /// The workspace changed, in nothing the list of recent workspaces shows.
    Changed,
    /// A workspace was added, renamed or opened: the list of recent workspaces changed with it.
    Relisted,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct State {
    #[serde(default = "one")]
    pub version: u32,
    #[serde(default)]
    pub workspaces: Vec<Workspace>,
    #[serde(default)]
    pub open_windows: Vec<String>,
}

fn one() -> u32 {
    1
}

/// Parse saved state, keeping every valid workspace even when others are malformed.
pub fn parse_state(text: &str) -> State {
    let Ok(v) = serde_json::from_str::<Value>(text) else { return State { version: 1, ..Default::default() } };
    let workspaces: Vec<Workspace> = v
        .get("workspaces")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(|w| serde_json::from_value::<Workspace>(w.clone()).ok()).map(|w| w.normalize().adopt_legacy_view()).collect())
        .unwrap_or_default();
    let open_windows = v
        .get("openWindows")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(Value::as_str).filter(|id| workspaces.iter().any(|w| w.id == *id)).map(String::from).collect())
        .unwrap_or_default();
    State { version: 1, workspaces, open_windows }
}

const MAX_WORKSPACES: usize = 50;

/// `~/Library/Application Support/Tern`, or TERN_USER_DATA (tests use a throwaway folder).
pub fn data_dir() -> PathBuf {
    std::env::var_os("TERN_USER_DATA").map(PathBuf::from).unwrap_or_else(|| dirs::data_dir().unwrap_or_else(crate::paths::home).join("Tern"))
}

/// Workspaces on disk. Writes go to a temporary file first, then replace the real one.
pub struct Store {
    file: PathBuf,
    pub state: State,
}

impl Store {
    /// `~/Library/Application Support/Tern/state.json`. On first run, workspaces are imported
    /// from the Electron version's `workspaces.json` in the same folder.
    pub fn open_default() -> Self {
        Self::open(&data_dir())
    }

    pub fn open(dir: &Path) -> Self {
        let file = dir.join("state.json");
        let state = std::fs::read_to_string(&file)
            .or_else(|_| std::fs::read_to_string(dir.join("workspaces.json")))
            .map(|t| parse_state(&t))
            .unwrap_or_else(|_| State { version: 1, ..Default::default() });
        Store { file, state }
    }

    /// Most recently opened first.
    pub fn recent(&self) -> Vec<Workspace> {
        let mut list = self.state.workspaces.clone();
        list.sort_by_key(|w| std::cmp::Reverse(w.last_opened_at));
        list
    }

    /// The ids and names of the `n` workspaces opened last, in the order of `recent`, without
    /// copying the workspaces.
    pub fn recent_names(&self, n: usize) -> Vec<(String, String)> {
        let mut list: Vec<&Workspace> = self.state.workspaces.iter().collect();
        list.sort_by_key(|w| std::cmp::Reverse(w.last_opened_at));
        list.into_iter().take(n).map(|w| (w.id.clone(), w.name.clone())).collect()
    }

    pub fn get(&self, id: &str) -> Option<&Workspace> {
        self.state.workspaces.iter().find(|w| w.id == id)
    }

    /// The workspace saved for `folder`, the one opened last if there are several.
    pub fn with_folder(&self, folder: &Path) -> Option<&Workspace> {
        self.state.workspaces.iter().filter(|w| w.folder == folder).max_by_key(|w| w.last_opened_at)
    }

    /// The window a workspace file is open in, the one opened last if there are several.
    pub fn with_code_workspace(&self, file: &Path) -> Option<&Workspace> {
        let has = |w: &&Workspace| w.sections.iter().any(|s| s.file.as_deref() == Some(file));
        self.state.workspaces.iter().filter(has).max_by_key(|w| w.last_opened_at)
    }

    /// Insert or replace, and say what that changed.
    pub fn put(&mut self, ws: Workspace) -> Put {
        let ws = ws.normalize();
        let relisted = match self.state.workspaces.iter_mut().find(|w| w.id == ws.id) {
            Some(existing) if *existing == ws => return Put::Unchanged,
            Some(existing) => {
                // The list of recent workspaces shows their names, in the order they were opened.
                let relisted = existing.name != ws.name || existing.last_opened_at != ws.last_opened_at;
                *existing = ws;
                relisted
            }
            None => {
                self.state.workspaces.push(ws);
                true
            }
        };
        if self.state.workspaces.len() > MAX_WORKSPACES {
            let keep: Vec<String> = self.recent().into_iter().take(MAX_WORKSPACES).map(|w| w.id).collect();
            self.state.workspaces.retain(|w| keep.contains(&w.id));
        }
        if relisted { Put::Relisted } else { Put::Changed }
    }

    pub fn remove(&mut self, id: &str) {
        self.state.workspaces.retain(|w| w.id != id);
        self.state.open_windows.retain(|w| w != id);
    }

    pub fn save(&self) -> std::io::Result<()> {
        if let Some(dir) = self.file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = self.file.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(&self.state)?)?;
        std::fs::rename(&tmp, &self.file)
    }
}

/// "just now", "5 minutes ago", "yesterday", "3 days ago".
pub fn time_ago(then_ms: u64, now: u64) -> String {
    let s = now.saturating_sub(then_ms) / 1000;
    let m = (s + 30) / 60;
    let h = (m + 30) / 60;
    let d = (h + 12) / 24;
    match () {
        _ if s < 60 => "just now".into(),
        _ if m < 60 => {
            if m == 1 {
                "1 minute ago".into()
            } else {
                format!("{m} minutes ago")
            }
        }
        _ if h < 24 => {
            if h == 1 {
                "1 hour ago".into()
            } else {
                format!("{h} hours ago")
            }
        }
        _ if d == 1 => "yesterday".into(),
        _ => format!("{d} days ago"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_electron_format_and_repairs_fields() {
        let s = parse_state(
            r#"{"version":1,"openWindows":["w1","gone"],"workspaces":[
              {"id":"w1","name":"  ","terminals":[{"id":"t1","cwd":"/x/proj"},{"id":"t2","cwd":"rel"},{"id":"t3","cwd":"/y","title":""}],
               "activeTerminalId":"nope","openFiles":["/x/proj/a.ts"],"activeFile":"/other",
               "layout":{"panel":"git","panelWidth":99999,"railWidth":220,"editorFraction":0.5,"subtabsWidth":3}},
              {"name":"no id"}]}"#,
        );
        assert_eq!(s.workspaces.len(), 1);
        let w = &s.workspaces[0];
        assert_eq!(w.name, "proj");
        assert_eq!(w.folder, PathBuf::from("/x/proj"));
        assert_eq!(w.terminals.len(), 2);
        assert_eq!(w.terminals[1].title, None);
        assert_eq!(w.terminals[0].project, PathBuf::from("/x/proj"), "an older file's terminal keeps its folder as its project");
        assert_eq!(w.active_terminal_id.as_deref(), Some("t1"));
        assert_eq!(w.active_file, Some(PathBuf::from("/x/proj/a.ts")));
        assert_eq!(w.layout.panel, Some(Panel::Git));
        assert_eq!((w.layout.panel_width, w.layout.subtabs_width), (700., 72.));
        assert_eq!(s.open_windows, vec!["w1".to_string()]);
    }

    #[test]
    fn put_reports_changes_and_round_trips() {
        let dir = std::env::temp_dir().join(format!("tern-store-{}", new_id()));
        let mut store = Store::open(&dir);
        let ws = Workspace::new(Path::new("/code/api"));
        assert_eq!(store.put(ws.clone()), Put::Relisted, "a new workspace is one more in the list of recent ones");
        assert_eq!(store.put(ws.clone()), Put::Unchanged, "unchanged workspace is not a change");
        // What the list of recent workspaces shows changes only with a name or the time one was opened.
        let mut ws = ws;
        ws.layout.rail_width = 300.;
        assert_eq!(store.put(ws.clone()), Put::Changed, "a wider list of terminals does not change that list");
        ws.name = "api server".into();
        assert_eq!(store.put(ws.clone()), Put::Relisted, "a new name does");
        ws.last_opened_at += 1;
        assert_eq!(store.put(ws.clone()), Put::Relisted, "and so does opening it");
        ws.name = "api".into();
        store.put(ws.clone());
        let ws = store.get(&ws.id).cloned().unwrap();
        let older = Workspace { last_opened_at: ws.last_opened_at - 1, ..Workspace::new(Path::new("/code/web")) };
        assert_eq!(store.put(older.clone()), Put::Relisted);
        let names = |s: &Store, n| s.recent_names(n).into_iter().map(|(_, name)| name).collect::<Vec<_>>();
        assert_eq!(names(&store, 12), ["api", "web"], "the one opened last first");
        assert_eq!(names(&store, 1), ["api"]);
        let order: Vec<String> = store.recent().into_iter().map(|w| w.id).collect();
        assert_eq!(store.recent_names(12).into_iter().map(|(id, _)| id).collect::<Vec<_>>(), order, "as recent() orders them");
        store.remove(&older.id);
        store.save().unwrap();
        let again = Store::open(&dir);
        assert_eq!(again.state.workspaces, vec![ws]);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn finds_the_workspace_of_a_folder_opened_last() {
        let mut store = Store { file: PathBuf::new(), state: State::default() };
        let opened = |folder: &str, at| Workspace { last_opened_at: at, ..Workspace::new(Path::new(folder)) };
        let (older, newer) = (opened("/code/api", 1), opened("/code/api", 3));
        for ws in [&older, &newer, &opened("/code/web", 5)] {
            store.put(ws.clone());
        }
        assert_eq!(store.with_folder(Path::new("/code/api")).map(|w| &w.id), Some(&newer.id));
        assert!(store.with_folder(Path::new("/code")).is_none());
    }

    #[test]
    fn keeps_groups_and_colours_and_drops_broken_ones() {
        let s = parse_state(
            r#"{"workspaces":[{"id":"w","name":"x","terminals":[
                {"id":"a","cwd":"/p","color":"blue","group":"g1"},
                {"id":"b","cwd":"/p","color":"plaid","group":"missing"},
                {"id":"c","cwd":"/q/sub","project":"/q"}],
              "groups":[{"id":"g1","name":"proj","color":"green"},{"id":"g2","name":"empty"},{"id":"g1","name":"dup"}]}]}"#,
        );
        let w = &s.workspaces[0];
        assert_eq!(w.terminals[0].color.as_deref(), Some("blue"));
        assert_eq!(w.terminals[0].group.as_deref(), Some("g1"));
        assert_eq!(w.terminals[1].color, None, "unknown colour dropped");
        assert_eq!(w.terminals[1].group, None, "unknown group dropped");
        assert_eq!(w.groups.len(), 1, "empty and duplicate groups dropped");
        assert_eq!(w.groups[0].color.as_deref(), Some("green"));
        assert_eq!(w.terminals[2].project, PathBuf::from("/q"), "the project stays where the terminal was opened");
    }

    #[test]
    fn keeps_sections_and_drops_broken_ones() {
        let s = parse_state(
            r#"{"workspaces":[{"id":"w","name":"x","terminals":[
                {"id":"a","cwd":"/p","group":"g1"},{"id":"b","cwd":"/q","group":"g2"},{"id":"c","cwd":"/r","group":"g3"}],
              "groups":[{"id":"g1","name":"api","section":"s1"},{"id":"g2","name":"web","section":"gone"},{"id":"g3","name":"blog"}],
              "sections":[{"id":"s1","name":"Client work","collapsed":true},{"id":"s2","name":"empty"},{"id":"s1","name":"dup"},{"id":"s3","name":" "}]}]}"#,
        );
        let w = &s.workspaces[0];
        assert_eq!(w.groups[0].section.as_deref(), Some("s1"));
        assert_eq!(w.groups[1].section, None, "unknown section dropped");
        assert_eq!(w.sections.len(), 1, "empty and duplicate sections dropped");
        assert_eq!((w.sections[0].name.as_str(), w.sections[0].collapsed), ("Client work", true));
        let old = parse_state(r#"{"workspaces":[{"id":"w","name":"x","terminals":[{"id":"a","cwd":"/p"}]}]}"#);
        assert!(old.workspaces[0].sections.is_empty(), "an older file has no sections");
    }

    #[test]
    fn a_workspace_has_one_colour() {
        let s = parse_state(
            r#"{"workspaces":[{"id":"w","name":"x","terminals":[{"id":"a","cwd":"/p","group":"g1"}],
              "groups":[{"id":"g1","name":"api","folder":"/p","color":"green","section":"s1"},{"id":"g2","name":"web","folder":"/q","color":"blue","section":"s1"},
                        {"id":"g3","name":"blog","folder":"/r","color":"red","section":"s2"},{"id":"g4","name":"docs","folder":"/s","color":"pink","section":"s3"}],
              "sections":[{"id":"s1","name":"app","file":"/p/app.code-workspace"},{"id":"s2","name":"Heading","color":"cyan"},
                          {"id":"s3","name":"other","file":"/p/other.code-workspace","color":"violet"}]}]}"#,
        );
        let w = &s.workspaces[0];
        let shown: Vec<Option<&str>> = w.groups.iter().map(|g| w.color_of(g)).collect();
        assert_eq!(shown, [Some("green"), Some("green"), Some("red"), Some("violet")], "the first folder's in an older file; a heading has none");
        assert_eq!(w.used_colors().iter().flatten().collect::<Vec<_>>(), ["red", "green", "violet"], "none of it is kept twice");
        // "None" picked for it stays: no folder has a colour to take any more.
        let mut none = s.clone();
        none.workspaces[0].sections[0].color = None;
        let again = parse_state(&serde_json::to_string(&none).unwrap());
        assert_eq!(again.workspaces[0].sections[0].color, None);
    }

    #[test]
    fn a_section_keeps_its_files_and_panel_only_as_a_workspace() {
        let s = parse_state(
            r#"{"workspaces":[{"id":"w","name":"x","terminals":[{"id":"a","cwd":"/p","group":"g1"},{"id":"b","cwd":"/q","group":"g2"}],
              "groups":[{"id":"g1","name":"api","section":"s1"},{"id":"g2","name":"web","section":"s2"}],
              "sections":[{"id":"s1","name":"Client work","file":"/p/client.code-workspace"},{"id":"s2","name":"Heading"}],
              "projects":{"section:s1":{"openFiles":["/p/a.rs"],"panel":"git"},"section:s2":{"panel":"git"},"section:gone":{"panel":"files"}},
              "shown":"section:s2"}]}"#,
        );
        let w = &s.workspaces[0];
        assert_eq!(w.projects[&workspace_key("s1")].panel, Some(Panel::Git));
        assert_eq!(w.projects.keys().collect::<Vec<_>>(), ["g2", "section:s1"], "a section that is gone or only a heading has none");
        assert_eq!(w.projects["g2"].panel, Some(Panel::Git), "what a heading had, from when a setting made it a workspace, is its first project's");
        assert_eq!(w.shown, None, "and a heading is never what is on screen");
    }

    #[test]
    fn files_open_in_a_section_that_was_a_workspace_by_the_old_setting_stay() {
        let s = parse_state(
            r#"{"workspaces":[{"id":"w","name":"x","activeTerminalId":"b","terminals":[
                {"id":"a","cwd":"/p","group":"g1"},{"id":"b","cwd":"/q","group":"g2"}],
              "groups":[{"id":"g1","name":"api","section":"s1"},{"id":"g2","name":"web","section":"s1"}],"sections":[{"id":"s1","name":"Work"}],
              "projects":{"g2":{"openFiles":["/q/own.ts"],"activeFile":"/q/own.ts"},
                          "section:s1":{"openFiles":["/p/a.rs","/q/own.ts"],"activeFile":"/p/a.rs","panel":"files"}}}]}"#,
        );
        let w = &s.workspaces[0];
        let g2 = &w.projects["g2"];
        assert_eq!(g2.open_files, [PathBuf::from("/q/own.ts"), PathBuf::from("/p/a.rs")], "with the project on screen, after its own");
        assert_eq!((g2.active_file.as_deref(), g2.panel), (Some(Path::new("/q/own.ts")), Some(Panel::Files)));
        assert_eq!(w.projects.len(), 1);
    }

    #[test]
    fn each_project_keeps_its_own_files_and_panel() {
        let s = parse_state(
            r#"{"workspaces":[{"id":"w","name":"x","activeTerminalId":"b","terminals":[
                {"id":"a","cwd":"/p","group":"g1"},{"id":"b","cwd":"/q","group":"g2"},{"id":"c","cwd":"/r"}],
              "groups":[{"id":"g1","name":"api"},{"id":"g2","name":"web"}],
              "openFiles":["/q/b.ts"],"activeFile":"/q/b.ts","layout":{"panel":"files"},
              "projects":{"g1":{"openFiles":["/p/a.rs","rel.rs"],"activeFile":"/elsewhere","panel":"git"},
                          "g2":{"openFiles":["/q/b.ts"],"activeFile":"/q/b.ts","panel":"files"},
                          "":{"panel":"files"},"gone":{"openFiles":["/z/z.rs"]}}}]}"#,
        );
        let w = &s.workspaces[0];
        let g1 = &w.projects["g1"];
        assert_eq!(g1.open_files, vec![PathBuf::from("/p/a.rs")], "a relative path is dropped");
        assert_eq!(g1.active_file, Some(PathBuf::from("/p/a.rs")), "the active file is one of the open ones");
        assert_eq!(g1.panel, Some(Panel::Git));
        assert_eq!(w.projects[""].panel, Some(Panel::Files), "the terminals in no group are a project too");
        assert!(!w.projects.contains_key("gone"), "a project with no terminals left is dropped");

        // Which file is the preview: one of the open ones, saved only when there is one.
        let preview = |files: &str| {
            let json = format!(r#"{{"workspaces":[{{"id":"w","name":"x","terminals":[{{"id":"a","cwd":"/p"}}],"projects":{{"":{files}}}}}]}}"#);
            parse_state(&json).workspaces[0].projects[""].clone()
        };
        let with = preview(r#"{"openFiles":["/p/a.rs","/p/b.rs"],"preview":"/p/b.rs"}"#);
        assert_eq!(with.preview, Some(PathBuf::from("/p/b.rs")));
        assert_eq!(serde_json::from_value::<ProjectView>(serde_json::to_value(&with).unwrap()).unwrap(), with);
        assert_eq!(preview(r#"{"openFiles":["/p/a.rs"],"preview":"/p/gone.rs"}"#).preview, None, "a preview that is not open is dropped");
        let without = preview(r#"{"openFiles":["/p/a.rs"]}"#);
        assert_eq!(without.preview, None, "an older file has none");
        assert!(!serde_json::to_string(&without).unwrap().contains("preview"));

        // An older file has only the shown project's: they go to that project, and the others start empty.
        let old = parse_state(
            r#"{"workspaces":[{"id":"w","name":"x","activeTerminalId":"b","terminals":[
                {"id":"a","cwd":"/p","group":"g1"},{"id":"b","cwd":"/q","group":"g2"}],
              "groups":[{"id":"g1","name":"api"},{"id":"g2","name":"web"}],
              "openFiles":["/q/b.ts"],"layout":{"panel":"git"}}]}"#,
        );
        // So does what a window showed that had no terminal left: its files open with the terminal it starts with.
        let bare = parse_state(r#"{"workspaces":[{"id":"w","name":"x","folder":"/q","terminals":[],"openFiles":["/q/b.ts"]}]}"#);
        assert_eq!(bare.workspaces[0].projects[""].open_files, vec![PathBuf::from("/q/b.ts")]);
        let w = &old.workspaces[0];
        assert_eq!(w.projects.len(), 1);
        assert_eq!(
            w.projects["g2"],
            ProjectView {
                open_files: vec![PathBuf::from("/q/b.ts")],
                active_file: Some(PathBuf::from("/q/b.ts")),
                panel: Some(Panel::Git),
                ..Default::default()
            }
        );
    }

    #[test]
    fn a_project_keeps_its_own_editor_position() {
        let s = parse_state(
            r#"{"workspaces":[{"id":"w","name":"x","terminals":[{"id":"a","cwd":"/p","group":"g1"},{"id":"b","cwd":"/q","group":"g2"}],
              "groups":[{"id":"g1","name":"api"},{"id":"g2","name":"web"}],
              "projects":{"g1":{"editorPosition":"left"},"g2":{"panel":"git"}}}]}"#,
        );
        let projects = &s.workspaces[0].projects;
        assert_eq!(projects["g1"].editor_position, Some(EditorPosition::Left), "also with nothing open in it");
        assert_eq!(projects["g2"].editor_position, None, "one without follows the setting");
        assert_eq!(serde_json::to_string(&projects["g1"]).unwrap(), r#"{"editorPosition":"left"}"#);
        assert!(!serde_json::to_string(&projects["g2"]).unwrap().contains("editorPosition"));
    }

    #[test]
    fn a_project_with_a_folder_outlives_its_terminals() {
        let text = r#"{"workspaces":[{"id":"w","name":"w","folder":"/p/a",
            "terminals":[{"id":"t","cwd":"/p/a/src","project":"/p/a","group":"ga"}],
            "groups":[{"id":"ga","name":"a"},{"id":"gb","name":"b","folder":"/p/b","section":"s"},{"id":"gc","name":"c"}],
            "sections":[{"id":"s","name":"S"}],
            "projects":{"gb":{"panel":"files"},"gc":{"panel":"git"}},"shown":"gb"}]}"#;
        let ws = &parse_state(text).workspaces[0];
        let ids: Vec<&str> = ws.groups.iter().map(|g| g.id.as_str()).collect();
        assert_eq!(ids, ["ga", "gb"], "gc has neither a terminal nor a folder");
        assert_eq!(ws.groups[0].folder, PathBuf::from("/p/a"), "filled from its first terminal's project");
        assert_eq!(ws.sections.len(), 1, "a section holding only an empty project stays");
        assert!(ws.projects.contains_key("gb") && !ws.projects.contains_key("gc"));
        assert_eq!(ws.shown.as_deref(), Some("gb"));
        assert_eq!(ws.active_terminal_id, None, "the window opens on the empty project, not on a terminal");
    }

    #[test]
    fn the_folders_of_a_workspace_include_those_of_projects_with_no_terminal() {
        let text = r#"{"workspaces":[{"id":"w","name":"w","folder":"/p/a",
            "terminals":[{"id":"t","cwd":"/p/a/src","project":"/p/a/src","group":"ga"},{"id":"u","cwd":"/p/a/src","group":"ga"},{"id":"v","cwd":"/p/c"}],
            "groups":[{"id":"ga","name":"a","folder":"/p/a"},{"id":"gb","name":"b","folder":"/p/b"}]}]}"#;
        assert_eq!(parse_state(text).workspaces[0].folders(), [Path::new("/p/a/src"), Path::new("/p/c"), Path::new("/p/b")]);
        let bare = r#"{"workspaces":[{"id":"w","name":"w","folder":"/p/a","terminals":[]}]}"#;
        assert_eq!(parse_state(bare).workspaces[0].folders(), [Path::new("/p/a")], "with no project, the folder it was opened with");
    }

    #[test]
    fn shown_is_dropped_when_it_names_nothing() {
        let text = r#"{"workspaces":[{"id":"w","name":"w","folder":"/p/a",
            "terminals":[{"id":"t","cwd":"/p/a","group":"ga"}],"groups":[{"id":"ga","name":"a"}],"shown":"gone"}]}"#;
        let ws = &parse_state(text).workspaces[0];
        assert_eq!(ws.shown, None);
        assert_eq!(ws.active_terminal_id.as_deref(), Some("t"));
    }

    #[test]
    fn an_older_file_keeps_every_group_where_it_was() {
        let text = r#"{"workspaces":[{"id":"w","name":"w","folder":"/p/a",
            "terminals":[{"id":"t","cwd":"/p/a","group":"ga"},{"id":"u","cwd":"/p/b","group":"gb"}],
            "groups":[{"id":"gb","name":"b"},{"id":"ga","name":"a"}]}]}"#;
        let ws = &parse_state(text).workspaces[0];
        let got: Vec<(&str, &Path)> = ws.groups.iter().map(|g| (g.id.as_str(), g.folder.as_path())).collect();
        assert_eq!(got, [("gb", Path::new("/p/b")), ("ga", Path::new("/p/a"))]);
        assert!(!serde_json::to_string(ws).unwrap().contains("shown"), "saved only when no terminal is on screen");
    }

    fn focus(ids: &[&str]) -> Focus {
        let task = |id: &&str| FocusTask { id: id.to_string(), title: id.to_string(), project: "g".into(), ..Default::default() };
        Focus { on: true, tasks: ids.iter().map(task).collect(), ..Default::default() }
    }

    #[test]
    fn switching_goes_between_the_last_two_tasks() {
        let mut f = focus(&["a", "b", "c"]);
        assert!(f.show("a"));
        assert_eq!(f.switch_to(), Some("b"), "with none shown before it, the next in the list");
        f.show("c");
        assert_eq!(f.switch_to(), Some("a"));
        f.show("a");
        f.show("a");
        assert_eq!(f.switch_to(), Some("c"), "showing a task again is not a switch");
        assert!(!f.show("gone"));
        assert_eq!(f.shown.as_deref(), Some("a"));
        let mut one = focus(&["a"]);
        one.show("a");
        assert_eq!(one.switch_to(), None, "nothing to switch to");
        assert_eq!(focus(&[]).switch_to(), None);
    }

    #[test]
    fn a_removed_task_gives_its_place_to_the_one_shown_before() {
        let mut f = focus(&["a", "b", "c"]);
        f.show("c");
        f.show("a");
        f.remove("a");
        assert_eq!((f.shown.as_deref(), f.previous.as_deref()), (Some("c"), None));
        f.remove("c");
        assert_eq!(f.shown.as_deref(), Some("b"), "with none shown before, the nearest");
        f.remove("b");
        assert_eq!(f.shown, None);
        let mut f = focus(&["a", "b", "c"]);
        f.show("a");
        f.show("b");
        f.remove("a");
        assert_eq!((f.shown.as_deref(), f.previous.as_deref()), (Some("b"), None), "one off screen changes nothing on it");
    }

    #[test]
    fn a_session_starts_empty_and_can_take_up_the_last_ones_tasks() {
        let mut f = focus(&["a", "b"]);
        f.show("b");
        f.end();
        assert!(!f.on && f.tasks.is_empty() && f.shown.is_none());
        f.begin();
        assert!(f.on && f.tasks.is_empty() && f.shown_task().is_none());
        // Turned on and off again by mistake: the tasks are still there to bring back.
        f.end();
        f.begin();
        assert_eq!(f.ended.len(), 2);
        f.bring_back();
        assert_eq!((f.tasks.len(), f.ended.len(), f.shown.as_deref()), (2, 0, Some("a")));
    }

    #[test]
    fn focus_mode_is_read_back_without_what_is_gone() {
        let text = r#"{"workspaces":[{"id":"w","name":"w","folder":"/p/a",
            "terminals":[{"id":"t","cwd":"/p/a","group":"ga"},{"id":"u","cwd":"/p/a","group":"ga"}],"groups":[{"id":"ga","name":"a"}],
            "focus":{"on":true,"shown":"gone","previous":"y","tasks":[
              {"id":"x","title":"Fix it","description":"Next: the index","project":"ga","terminals":["t","closed"],"recent":"closed"},
              {"id":"x","title":"Twice","project":"ga"},{"id":"y","title":" ","project":"closed"}]}}]}"#;
        let ws = &parse_state(text).workspaces[0];
        assert_eq!(ws.focus.tasks.len(), 1, "one whose project is gone is dropped, and so is a second with the same id");
        let task = ws.focus.shown_task().expect("the first task takes the screen of one that is gone");
        assert_eq!((task.title.as_str(), task.description.as_str()), ("Fix it", "Next: the index"));
        assert_eq!((task.terminals.as_slice(), &task.recent), (["t".to_string()].as_slice(), &None));
        assert_eq!(ws.focus.previous, None);
        assert_eq!(parse_state(&format!(r#"{{"workspaces":[{}]}}"#, serde_json::to_string(ws).unwrap())).workspaces[0], *ws);
        let plain = Workspace::new(Path::new("/p/a"));
        assert!(!serde_json::to_string(&plain).unwrap().contains("focus"), "nothing is saved for a window that never used it");
    }

    #[test]
    fn a_section_with_a_file_is_a_workspace() {
        let text = r#"{"workspaces":[{"id":"w","name":"w","folder":"/p/a",
            "terminals":[{"id":"t","cwd":"/p/a","group":"ga"},{"id":"u","cwd":"/p/b","group":"gb"}],
            "groups":[{"id":"ga","name":"a","section":"s1"},{"id":"gb","name":"b","section":"s2"}],
            "sections":[{"id":"s1","name":"app","file":"/p/app.code-workspace"},{"id":"s2","name":"Old"}]}]}"#;
        let state = parse_state(text);
        let ws = &state.workspaces[0];
        assert!(ws.is_workspace("s1") && !ws.is_workspace("s2") && !ws.is_workspace("nope"));
        let json = serde_json::to_string(ws).unwrap();
        assert!(json.contains(r#""file":"/p/app.code-workspace""#) && json.matches("\"file\"").count() == 1);
        let store = Store { file: PathBuf::from("/tmp/none.json"), state };
        assert_eq!(store.with_code_workspace(Path::new("/p/app.code-workspace")).map(|w| w.id.as_str()), Some("w"));
        assert!(store.with_code_workspace(Path::new("/p/other.code-workspace")).is_none());
    }

    #[test]
    fn a_workspace_is_filed_under_a_heading_only() {
        let text = r#"{"workspaces":[{"id":"w","name":"w","folder":"/p/a",
            "groups":[{"id":"ga","name":"a","folder":"/p/a","section":"s1"},{"id":"gb","name":"b","folder":"/p/b","section":"s3"},
                {"id":"gc","name":"c","folder":"/p/c","section":"s4"},{"id":"gd","name":"d","folder":"/p/d","section":"s5"}],
            "sections":[{"id":"s1","name":"app","file":"/p/app.code-workspace","section":"s2"},{"id":"s2","name":"Work"},
                {"id":"s3","name":"in a workspace","file":"/p/b.code-workspace","section":"s1"},{"id":"s4","name":"a heading","section":"s2"},
                {"id":"s5","name":"in one that is gone","file":"/p/d.code-workspace","section":"gone"},
                {"id":"s6","name":"empty","file":"/p/e.code-workspace","section":"s7"},{"id":"s7","name":"holds an empty one"}]}]}"#;
        let ws = &parse_state(text).workspaces[0];
        let filed: Vec<(&str, Option<&str>)> = ws.sections.iter().map(|s| (s.id.as_str(), ws.heading_of(&s.id))).collect();
        assert_eq!(filed, [("s1", Some("s2")), ("s2", None), ("s3", None), ("s4", None), ("s5", None)], "s2 holds only a workspace, and stays");
        let json = serde_json::to_string(ws).unwrap();
        assert_eq!(parse_state(&format!(r#"{{"workspaces":[{json}]}}"#)).workspaces[0], *ws, "saved and read back");
    }

    #[test]
    fn time_ago_words() {
        let now = 1_000_000_000_000;
        assert_eq!(time_ago(now - 10_000, now), "just now");
        assert_eq!(time_ago(now - 60_000, now), "1 minute ago");
        assert_eq!(time_ago(now - 5 * 60_000, now), "5 minutes ago");
        assert_eq!(time_ago(now - 3 * 3_600_000, now), "3 hours ago");
        assert_eq!(time_ago(now - 26 * 3_600_000, now), "yesterday");
        assert_eq!(time_ago(now - 5 * 86_400_000, now), "5 days ago");
    }
}
