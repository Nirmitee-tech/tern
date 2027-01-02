//! A workspace window: the projects (a list on the left or a bar on top), the shown project's
//! terminals as tabs, the Files and Git panels and the editor. With the setting on, a section opens
//! as one workspace: its projects share one pane, with every folder in Files, every repository in
//! Git and every terminal as a tab.

mod focus;
mod panes;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, SystemTime};

use futures::StreamExt as _;

use gpui_kit::component::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState, TextareaState};
use gpui_kit::component::menu::{ContextMenuExt, DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_kit::component::{Sizable, TitleBar};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::{self, *};
use crate::arrange::{self, Slot};
use crate::bindings::{self, Scope};
use crate::blocks::Blocks;
use crate::branches::{BranchEvent, BranchPicker};
use crate::codeworkspace::{self, CodeWorkspace, Names};
use crate::editor::{DISK_CHECK, EditorArea, EditorEvent, Source};
use crate::explorer::{Explorer, ExplorerEvent};
use crate::format::{self, Format};
use crate::git::{self, DiffBase};
use crate::gitpanel::GitPanelEvent;
use crate::palette::{Mode as PaletteMode, Palette, PaletteEvent, Place, TerminalEntry};
use crate::paths;
use crate::remote::{self, RemoteEvent, RemotePanel};
use crate::repos::Repos;
use crate::settings::{self, EditorPosition, ProjectList, Settings};
use crate::settings_page::{SettingsEvent, SettingsPage};
use crate::splits;
use crate::store::{
    FocusTask, Group, Panel, ProjectView, SUBTABS_WIDTH, Section, TAB_COLORS, TerminalState, WORKSPACE_KEY, Workspace, new_id, project_key, workspace_key,
};
use crate::terminal::status::Tally;
use crate::terminal::view::{TerminalEvent, TerminalView};
use crate::theme::{self, c};
use crate::ui;
use crate::watch::{self, RepoWatcher};

#[derive(Clone)]
enum Drag {
    Rail {
        x0: f32,
        w0: f32,
    },
    Panel {
        x0: f32,
        w0: f32,
    },
    /// The divider between an editor left or right of the terminal; `right` is to dragging right what
    /// `down` is to dragging down below.
    Editor {
        x0: f32,
        f0: f32,
        total: f32,
        right: f32,
    },
    /// The divider between an editor above or below the terminal; `down` is +1 when dragging down
    /// makes the editor taller (it is above), -1 when it is below.
    EditorHeight {
        y0: f32,
        f0: f32,
        total: f32,
        down: f32,
    },
    /// The divider between the panes of the terminals `a` and `b`: where the pointer started, the share `a` had then,
    /// and how much share each pixel is.
    Pane {
        a: String,
        b: String,
        x0: f32,
        share: f32,
        each: f32,
    },
    /// The left edge of the list of a tab's terminals; `most` is how wide it can get in this window.
    Subtabs {
        x0: f32,
        w0: f32,
        most: f32,
    },
}

enum Rename {
    Workspace(Entity<InputState>),
    Terminal(String, Entity<InputState>),
    /// A tab that holds several terminals, by one of theirs.
    Split(String, Entity<InputState>),
    Group(String, Entity<InputState>),
    Section(String, Entity<InputState>),
    /// A task's title, by the task's id.
    Task(String, Entity<InputState>),
    /// A task's description.
    TaskNote(String, Entity<TextareaState>),
}

/// Something dragged in the project list, the tab bar or the list of a tab's terminals.
#[derive(Clone, Debug, PartialEq)]
enum Dragged {
    /// A project (by group id; None: the terminals in no group).
    Project(Option<String>),
    Section(String),
    /// A tab, with all its terminals (by the id of one).
    Term(String),
    /// One terminal of a tab that holds several.
    Pane(String),
}

/// What an item is dragged over, each with its rows.
#[derive(Clone, Copy, PartialEq)]
enum Bar {
    /// The project list, or the projects along the top.
    Projects,
    Tabs,
    /// The list of the shown tab's terminals.
    Panes,
}

/// What a dragged item is over: a project or section in the project list, a tab, or the space
/// after the list. In Focus Mode the list holds tasks, which take no drops.
#[derive(Clone, Debug, PartialEq)]
enum Target {
    Project(Option<String>),
    Section(String),
    /// A tab, by the first of its terminals on screen.
    Term(String),
    /// A terminal in the list of a tab's.
    Pane(String),
    Task(String),
    End,
}

/// Where a dragged item goes: just before or after what it is over, or into it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Side {
    Before,
    After,
    Into,
}

type DropAt = Option<(Target, Side)>;

/// What a pane is kept for: a project (by group id; None: the terminals in no group), or a workspace
/// (by its section's id), whose projects share one pane.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum Owner {
    Project(Option<String>),
    Workspace(String),
}

impl Owner {
    /// Its key in `Workspace::projects`, where its open files and side panel are saved.
    fn key(&self) -> String {
        match self {
            Owner::Project(group) => project_key(group),
            Owner::Workspace(sid) => workspace_key(sid),
        }
    }

    /// Its row in the project list.
    fn target(&self) -> Target {
        match self {
            Owner::Project(group) => Target::Project(group.clone()),
            Owner::Workspace(sid) => Target::Section(sid.clone()),
        }
    }

    /// That row being dragged.
    fn dragged(&self) -> Dragged {
        match self {
            Owner::Project(group) => Dragged::Project(group.clone()),
            Owner::Workspace(sid) => Dragged::Section(sid.clone()),
        }
    }

    fn from_key(key: &str) -> Owner {
        match key.strip_prefix(WORKSPACE_KEY) {
            Some(sid) => Owner::Workspace(sid.to_string()),
            None => Owner::Project(Some(key.to_string()).filter(|k| !k.is_empty())),
        }
    }
}

/// The folders the shown pane shows.
struct PaneRoots {
    /// Each folder with its project (group): a project's one, or each of a workspace's projects'.
    folders: Vec<(PathBuf, Option<String>)>,
    /// The active terminal's folder, which the header's buttons, the branch button and new files use.
    active: PathBuf,
    /// What the workspace and its folders are called, when one is shown.
    workspace: Option<Names>,
}

/// A workspace's repository picked in the title bar, by the project of its folder. It holds while the terminal on
/// screen, and the folder that terminal is in, are those it was picked over.
struct Pick {
    folder: String,
    over: (Option<String>, Option<String>),
}

/// The project folder a new terminal is opened on, which its panels show.
struct OpenOn {
    folder: PathBuf,
    /// The repository `folder` is in, when another terminal of the project has looked it up.
    repository: Option<PathBuf>,
}

impl From<PathBuf> for OpenOn {
    fn from(folder: PathBuf) -> Self {
        OpenOn { folder, repository: None }
    }
}

/// Whose pane a terminal in `group` shows: its section's, when that is a workspace; else its
/// project's.
fn owner_in(ws: &Workspace, group: &Option<String>) -> Owner {
    let section = group.as_ref().and_then(|g| ws.groups.iter().find(|x| &x.id == g)).and_then(|g| g.section.clone());
    match section.filter(|s| ws.is_workspace(s)) {
        Some(sid) => Owner::Workspace(sid),
        None => Owner::Project(group.clone()),
    }
}

/// A task's terminal: one picked for it that is still in its project.
fn in_task(task: &FocusTask, terminal: &TerminalState) -> bool {
    terminal.group.as_ref() == Some(&task.project) && task.terminals.contains(&terminal.id)
}

/// What a window opens on when that has no terminal: the project (or workspace) on screen when it was
/// saved, or the first of its projects when none of them has one. None: it opens on a terminal.
fn opens_empty(ws: &Workspace) -> Option<Owner> {
    let owner = |g: &Group| owner_in(ws, &Some(g.id.clone()));
    let saved = ws.shown.as_deref().map(Owner::from_key).filter(|o| ws.groups.iter().any(|g| owner(g) == *o));
    let first = || ws.groups.first().filter(|_| ws.terminals.is_empty()).map(owner);
    saved.or_else(first).filter(|o| !ws.terminals.iter().any(|t| owner_in(ws, &t.group) == *o))
}

/// What a project shows beside its terminals: its open files, its file browser and Git panel (with
/// their search, commit message and tab), and which side panel is open. Each project has its own,
/// so switching projects swaps them and nothing of one project shows up in another.
struct Pane {
    editor: Entity<EditorArea>,
    explorer: Entity<Explorer>,
    /// The Git panel: a project's repository, or each of a workspace's.
    git: Entity<Repos>,
    panel: Option<Panel>,
    /// Where its editor goes, when that isn't what the setting says.
    editor_position: Option<EditorPosition>,
    _subs: Vec<Subscription>,
}

impl Pane {
    fn view(&self, cx: &App) -> ProjectView {
        let ed = self.editor.read(cx);
        ProjectView {
            open_files: ed.open_files(),
            active_file: ed.active_file(),
            preview: ed.preview_file(),
            panel: self.panel,
            editor_position: self.editor_position,
        }
    }
}

pub struct WorkspaceView {
    ws: Workspace,
    terminals: Vec<Entity<TerminalView>>,
    active: Option<usize>,
    /// The terminal last shown in each project (by group id; None holds the terminals in no group).
    recent_tab: HashMap<Option<String>, String>,
    /// The terminal last shown in each workspace (by section id).
    recent_ws: HashMap<String, String>,
    /// The pane on screen, and what it belongs to: the active terminal's project, or its workspace.
    pane: Pane,
    shown: Owner,
    /// The other projects' and workspaces' panes, as they were left. Each gets its pane when first
    /// shown.
    away: HashMap<Owner, Pane>,
    /// Whose pane each terminal showed when the panes were last matched to their owners, to tell
    /// where a gone project's (or workspace's) terminals went. A project with no terminal is here
    /// by its group's id.
    last_owner: HashMap<String, Owner>,
    /// The projects (groups) whose terminals were all closed, kept until they are closed themselves.
    idle: HashSet<String>,
    /// Each workspace's file (by section id) as it was last read.
    file_seen: HashMap<String, FileSeen>,
    /// The project of the folder the panels were last on in each workspace (by section id).
    recent_folder: HashMap<String, String>,
    /// The repository picked in each workspace (by section id), while it holds.
    picked: HashMap<String, Pick>,
    branch: Entity<BranchPicker>,
    focus: FocusHandle,
    git_count: Option<usize>,
    drag: Option<Drag>,
    rename: Option<Rename>,
    /// The card that adds or changes a task in Focus Mode, while open.
    task_form: Option<focus::TaskForm>,
    /// The project list's rows (or, on top, its items) as last drawn, and where a dragged item
    /// would go there.
    rail_rows: Vec<Target>,
    rail_scroll: ScrollHandle,
    rail_drop: DropAt,
    /// The same for the tab bar's tabs.
    tab_rows: Vec<Target>,
    tab_scroll: ScrollHandle,
    tab_drop: DropAt,
    /// And for the list of the shown tab's terminals (src/workspace/panes.rs).
    pane_rows: Vec<Target>,
    pane_scroll: ScrollHandle,
    pane_drop: DropAt,
    started: bool,
    window_active: bool,
    /// Where the panes were last drawn, to turn a divider's drag into shares.
    split_bounds: Rc<std::cell::Cell<Bounds<Pixels>>>,
    handle: AnyWindowHandle,
    /// The Settings page, made when first opened; shown in place of the terminals while open.
    settings_page: Option<Entity<SettingsPage>>,
    settings_open: bool,
    /// Watch the shown pane's repositories (a workspace has several), so the panels follow changes
    /// as they happen.
    watchers: Vec<RepoWatcher>,
    /// The folders last asked to watch (their repositories are looked up only when they change).
    watch_folders: Vec<PathBuf>,
    watch_seq: u64,
    _watch: Option<Task<()>>,
    /// The command palette or quick open, while shown.
    palette: Option<OpenPalette>,
    /// The Remote Access panel, while shown.
    remote: Option<(Entity<RemotePanel>, Subscription)>,
    /// A short message at the bottom of the window, such as what Format document did.
    notice: Option<Notice>,
    notice_seq: u64,
    _subs: Vec<Subscription>,
    _disk: Task<()>,
}

/// Height of the title bar, and of the projects' row above it when they are on top.
const TITLE_BAR: f32 = 40.;

/// The room macOS's close, minimize and zoom buttons take at the left of the window's first row.
const WINDOW_BUTTONS: f32 = 80.;

/// The least a project or task on top is drawn at. They share the row's width; when it holds no more, it scrolls.
const LEAST_SHARE: f32 = 160.;

/// Width of the collapsed list on the left.
const COLLAPSED_RAIL: f32 = 52.;

/// The title bar's left padding where there are no close, minimize and zoom buttons to keep room for: in full screen,
/// where macOS hides them (the sidebar button then sits centred over the collapsed list), and under the projects.
const TITLE_INSET: f32 = 9.;

/// A project in the project list: its row, and what its square shows.
struct RailEntry {
    target: Target,
    name: String,
    color: Option<theme::Token>,
    active: bool,
    /// Its terminals (tabs), and what their programs say they are doing.
    count: usize,
    tally: Tally,
}

/// A workspace's file as it was last read. It is read again once it was written since, or while a
/// folder it lists isn't there: that one may be by now.
#[derive(Clone, Default, PartialEq)]
struct FileSeen {
    /// When it was last written; None when it couldn't be read.
    written: Option<SystemTime>,
    missing: Vec<String>,
}

struct OpenPalette {
    view: Entity<Palette>,
    /// Where the keyboard was before it opened, to go back to.
    prev_focus: Option<FocusHandle>,
    _sub: Subscription,
}

struct Notice {
    text: String,
    error: bool,
}

impl WorkspaceView {
    pub fn new(ws: Workspace, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let branch = cx.new(|cx| BranchPicker::new(window, cx));
        // The pane of the project (or workspace) shown first; the others are made when shown.
        let first = ws.terminals.iter().find(|t| ws.active_terminal_id.as_ref() == Some(&t.id)).or(ws.terminals.first()).and_then(|t| t.group.clone());
        let empty = opens_empty(&ws);
        // In Focus Mode, the project of the task on screen, or with no task the project that was.
        let focused = ws.focus.shown_task().map(|t| owner_in(&ws, &Some(t.project.clone())));
        let left = || ws.shown.as_deref().filter(|_| ws.focus.on).map(Owner::from_key);
        let shown = focused.or_else(left).or_else(|| empty.clone()).unwrap_or_else(|| owner_in(&ws, &first));
        let idle = ws.groups.iter().map(|g| g.id.clone()).filter(|g| !ws.terminals.iter().any(|t| t.group.as_ref() == Some(g))).collect();
        let pane = Self::new_pane(ws.projects.get(&shown.key()).cloned().unwrap_or_default(), ws.layout.git_tree, window, cx);
        let mut subs = vec![
            cx.subscribe(&branch, |this, _, e: &BranchEvent, cx| match e {
                BranchEvent::Switched => {
                    // Files, status and every terminal's branch label may have changed.
                    this.refresh_panels(cx);
                    for t in &this.terminals {
                        t.update(cx, |t, cx| t.refresh_branch(cx));
                    }
                }
                BranchEvent::Picked(root) => {
                    let root = root.clone();
                    this.later(cx, move |this, window, cx| this.pick_repository(&root, window, cx));
                }
                // A project of its own, as its folder is not one the workspace's file lists.
                BranchEvent::Worktree(dir) => {
                    let dir = dir.clone();
                    this.later(cx, move |this, window, cx| this.show_folder(&dir, window, cx));
                }
            }),
            cx.observe_window_bounds(window, |this, window, cx| {
                if let WindowBounds::Windowed(b) = window.window_bounds() {
                    this.ws.bounds = Some(crate::store::Bounds {
                        x: f32::from(b.origin.x),
                        y: f32::from(b.origin.y),
                        width: f32::from(b.size.width),
                        height: f32::from(b.size.height),
                    });
                    this.save(cx);
                }
            }),
            cx.observe_window_appearance(window, |_, _, cx| settings::appearance_changed(cx)),
            cx.observe_window_activation(window, |this, window, cx| {
                this.window_active = window.is_window_active();
                // ⌘ let go in another app (a link opened it, or ⌘Tab) is not heard here.
                this.hover_links(false, window, cx);
                if this.window_active {
                    this.sync_component_accent(cx);
                    this.refresh_panels(cx);
                    this.pane.editor.update(cx, |ed, cx| ed.check_disk(window, cx));
                    this.reload_shown(cx);
                    settings::check_file(cx);
                    // Tether may have been started or stopped in a terminal; the panel shows more of it.
                    if this.remote.is_some() { crate::tether::look(cx) } else { crate::tether::glance(cx) }
                }
            }),
        ];

        // Ask before closing a window with unsaved files.
        let weak = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            let Some(this) = weak.upgrade() else { return true };
            this.update(cx, |this, cx| this.can_close(window, cx))
        });

        let disk = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(DISK_CHECK).await;
                // A few file-status calls every 2 seconds; cheap enough to run while in the background,
                // where AI agents and builds edit files too. settings.json rides along (one more call).
                let alive = this.update_in(cx, |this, window, cx| {
                    this.pane.editor.update(cx, |ed, cx| ed.check_disk(window, cx));
                    settings::check_file(cx);
                });
                if alive.is_err() {
                    break;
                }
            }
        });

        let mut view = WorkspaceView {
            terminals: vec![],
            active: None,
            recent_tab: HashMap::new(),
            recent_ws: HashMap::new(),
            pane,
            shown,
            away: HashMap::new(),
            last_owner: HashMap::new(),
            idle,
            file_seen: HashMap::new(),
            recent_folder: HashMap::new(),
            picked: HashMap::new(),
            branch,
            focus: cx.focus_handle(),
            git_count: None,
            drag: None,
            rename: None,
            task_form: None,
            rail_rows: vec![],
            rail_scroll: ScrollHandle::new(),
            rail_drop: None,
            tab_rows: vec![],
            tab_scroll: ScrollHandle::new(),
            tab_drop: None,
            pane_rows: vec![],
            pane_scroll: ScrollHandle::new(),
            pane_drop: None,
            started: false,
            window_active: true,
            split_bounds: Rc::default(),
            handle: window.window_handle(),
            settings_page: None,
            settings_open: false,
            watchers: vec![],
            watch_folders: vec![],
            watch_seq: 0,
            _watch: None,
            palette: None,
            remote: None,
            notice: None,
            notice_seq: 0,
            _subs: vec![],
            _disk: disk,
            ws,
        };

        // Start each saved terminal in its folder. A window with neither a terminal nor a project
        // starts one; a window whose projects have none starts none.
        let size = view.size_hint(window, cx);
        let saved = if view.ws.terminals.is_empty() && empty.is_none() {
            let folder = if view.ws.folder.as_os_str().is_empty() { paths::home() } else { view.ws.folder.clone() };
            vec![TerminalState::new(folder)]
        } else {
            view.ws.terminals.clone()
        };
        for state in saved {
            let t = view.spawn_terminal(state, size, cx);
            subs.push(t.1);
            view.terminals.push(t.0);
        }
        view._subs = subs;
        let active = view.ws.active_terminal_id.as_ref().and_then(|id| view.terminals.iter().position(|t| &t.read(cx).state.id == id)).unwrap_or(0);
        view.last_owner = view.owners(cx).map(|(id, owner)| (id.clone(), owner)).collect();
        view.show_pane(window, cx);
        match empty {
            _ if view.ws.focus.on => view.show_task(window, cx),
            Some(_) => view.show_active(window, cx),
            None => view.activate(active, window, cx),
        }
        view.started = true;
        view.save(cx);
        for sid in view.ws.sections.iter().filter(|s| s.file.is_some()).map(|s| s.id.clone()).collect::<Vec<_>>() {
            view.reload_code_workspace(&sid, cx);
        }
        view
    }

    /// Terminal size before the first layout: the window size divided by a typical cell.
    fn size_hint(&self, window: &Window, cx: &App) -> (u16, u16) {
        let vp = window.viewport_size();
        let w = f32::from(vp.width) - self.rail_width(cx) - 40.;
        let h = f32::from(vp.height) - 60.;
        (((w / 8.).max(20.)) as u16, ((h / 17.).max(5.)) as u16)
    }

    fn spawn_terminal(&mut self, state: TerminalState, size: (u16, u16), cx: &mut Context<Self>) -> (Entity<TerminalView>, Subscription) {
        let cli = cx.global::<AppState>().cli_dir.clone();
        let term = cx.new(|cx| TerminalView::new(state, size, cli, cx));
        let sub = cx.subscribe(&term, |this, term, e: &TerminalEvent, cx| this.on_terminal_event(term, e, cx));
        (term, sub)
    }

    fn on_terminal_event(&mut self, term: Entity<TerminalView>, e: &TerminalEvent, cx: &mut Context<Self>) {
        let is_active = self.active.and_then(|i| self.terminals.get(i)) == Some(&term);
        match e {
            TerminalEvent::Info => {
                if is_active {
                    self.later(cx, |this, window, cx| this.sync_panels(window, cx));
                }
                self.save(cx);
                cx.notify();
            }
            TerminalEvent::CommandDone => {
                if self.on_screen(cx).contains(&term.read(cx).state.id) {
                    self.refresh_panels(cx);
                }
            }
            TerminalEvent::Status => cx.notify(),
            TerminalEvent::TookKeyboard => {
                let id = term.read(cx).state.id.clone();
                self.later(cx, move |this, window, cx| this.enter_pane(&id, window, cx));
            }
            TerminalEvent::Exited => {
                if let Some(ix) = self.terminals.iter().position(|t| *t == term) {
                    self.remove_terminal(ix, cx);
                }
            }
            TerminalEvent::OpenFile { path, line, column } => {
                self.open_file(path.clone(), line.map(|l| (l, column.unwrap_or(1))), cx);
                // Selected in Files too, but only when it is open: opening it would move the text under the pointer.
                if self.pane.panel == Some(Panel::Files) {
                    let path = path.clone();
                    self.later(cx, move |this, window, cx| {
                        this.pane.explorer.update(cx, |ex, cx| ex.reveal(&path, window, cx));
                    });
                }
            }
            TerminalEvent::OpenFolder(path) => {
                let path = path.clone();
                self.later(cx, move |this, window, cx| {
                    if !this.reveal_in_files(&path, window, cx) {
                        this.show_notice(format!("{} is outside this project, so Files can't show it.", paths::tildify(&path, &paths::home())), true, cx);
                    }
                });
            }
            TerminalEvent::OpenChange { path, line } => self.open_change(path.clone(), *line, cx),
            TerminalEvent::ChatEnded(chat) => {
                let chat = chat.clone();
                self.later(cx, move |this, window, cx| {
                    // Not from the editor or another terminal: what is written there would go on in a shell.
                    if chat.read(cx).has_keyboard(window, cx) {
                        this.focus_active(window, cx);
                    }
                });
            }
            TerminalEvent::Notice(text) => self.show_notice(text, true, cx),
        }
    }

    /// ⌘ was pressed or let go: the terminal under the pointer marks the link there, or stops.
    fn hover_links(&mut self, command: bool, window: &mut Window, cx: &mut Context<Self>) {
        for id in self.on_screen(cx) {
            if let Some(ix) = self.term_ix(&id, cx) {
                self.terminals[ix].update(cx, |t, cx| t.hover_links(command, window, cx));
            }
        }
    }

    /// Run `f` with this workspace's window, after the current update finishes.
    fn later(&self, cx: &mut Context<Self>, f: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static) {
        let handle = self.handle;
        let this = cx.entity();
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| this.update(cx, |this, cx| f(this, window, cx)));
        });
    }

    fn open_file(&mut self, path: PathBuf, line: Option<(u32, u32)>, cx: &mut Context<Self>) {
        self.leave_settings(cx);
        self.later(cx, move |this, window, cx| this.pane.editor.update(cx, |ed, cx| ed.open(path, line, true, window, cx)));
    }

    /// Show what changed in a file since the last commit, or the file at `line` when git has nothing to compare it with.
    fn open_change(&mut self, path: PathBuf, line: u32, cx: &mut Context<Self>) {
        let look = cx.background_spawn({
            let path = path.clone();
            async move {
                let root = git::head(path.parent()?).0?;
                // Git names the folder as it is on the disk.
                let file = path.canonicalize().ok()?;
                let name = file.strip_prefix(root.canonicalize().ok()?).ok()?.to_str()?.to_string();
                let file = git::status_of(&root, &name)?.files.into_iter().find(|f| f.path == name && f.kind == git::Kind::Tracked)?;
                Some((root, file))
            }
        });
        cx.spawn(async move |this, cx| {
            let change = look.await;
            let _ = this.update(cx, |this, cx| match change {
                Some((root, file)) => {
                    this.leave_settings(cx);
                    this.pane.editor.update(cx, |ed, cx| ed.open_diff(root, file, git::DiffBase::All, cx));
                }
                None if path.is_file() => this.open_file(path, Some((line, 1)), cx),
                None => this.show_notice(format!("There is no file {} any more.", paths::tildify(&path, &paths::home())), true, cx),
            });
        })
        .detach();
    }

    /// Show a file clicked in the file browser in the shown project's preview tab.
    fn preview_file(&mut self, path: PathBuf, line: Option<(u32, u32)>, cx: &mut Context<Self>) {
        self.leave_settings(cx);
        self.later(cx, move |this, window, cx| this.pane.editor.update(cx, |ed, cx| ed.preview(path, line, window, cx)));
    }

    /// An empty text file with no name yet, in the shown project's editor, to paste into and read.
    fn on_new_text_file(&mut self, _: &NewTextFile, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_settings(cx);
        self.pane.editor.update(cx, |ed, cx| ed.new_untitled(window, cx));
    }

    /// What is dropped from Finder on the title bar, the tab bar or the editor, or on Tern's Dock icon
    /// (see app::open_urls): files open in the editor, a folder is shown as a project and a VS Code
    /// workspace file as a workspace. Dropped on a
    /// terminal they are typed as paths instead, for the shell or Claude Code (see TerminalView).
    pub fn open_dropped(&mut self, dropped: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        for dir in dropped.iter().filter(|p| p.is_dir()) {
            self.show_folder(dir, window, cx);
        }
        // Each opens once a new project is on screen, so it opens beside it.
        for file in dropped.iter().filter(|p| p.is_file()) {
            if codeworkspace::is_file(file) {
                self.open_code_workspace(file, window, cx);
            } else {
                self.open_file(file.clone(), None, cx);
            }
        }
    }

    // ---------- each project's pane ----------

    /// Every pane with its owner, the shown one first.
    fn panes(&self) -> impl Iterator<Item = (&Owner, &Pane)> {
        std::iter::once((&self.shown, &self.pane)).chain(&self.away)
    }

    /// The editor of an owner that has a pane.
    fn editor_of(&self, owner: &Owner) -> Option<Entity<EditorArea>> {
        let pane = if *owner == self.shown { Some(&self.pane) } else { self.away.get(owner) };
        pane.map(|p| p.editor.clone())
    }

    /// Whose pane a terminal in `group` shows: its project's, or its workspace's.
    fn owner_of(&self, group: &Option<String>) -> Owner {
        owner_in(&self.ws, group)
    }

    /// Whose pane each terminal shows, by terminal id, and each project with no terminal, by its
    /// group's id.
    fn owners<'a>(&'a self, cx: &'a App) -> impl Iterator<Item = (&'a String, Owner)> {
        let terminals = self.terminals.iter().map(|t| {
            let st = &t.read(cx).state;
            (&st.id, self.owner_of(&st.group))
        });
        let idle = self.ws.groups.iter().filter(|g| self.idle.contains(&g.id)).map(|g| (&g.id, self.owner_of(&Some(g.id.clone()))));
        terminals.chain(idle)
    }

    /// A terminal shows `owner`'s pane, or it is a project kept with none.
    fn exists(&self, owner: &Owner, cx: &App) -> bool {
        self.owners(cx).any(|(_, o)| o == *owner)
    }

    /// Where the terminals (or the project itself, when it has none) went that showed `owner`'s pane
    /// when the panes were last matched: the shown owner if one of them shows it now, else the
    /// first's owner; None if all were closed.
    fn went(&self, owner: &Owner, cx: &App) -> Option<Owner> {
        let mut now = self.owners(cx).filter(|(id, _)| self.last_owner.get(*id) == Some(owner)).map(|(_, o)| o);
        let first = now.next()?;
        Some(if first == self.shown || now.any(|o| o == self.shown) { self.shown.clone() } else { first })
    }

    /// A project's pane, with the files and side panel it had open when it was saved.
    fn new_pane(saved: ProjectView, tree: bool, window: &mut Window, cx: &mut Context<Self>) -> Pane {
        let explorer = cx.new(|cx| Explorer::new(window, cx));
        let git = cx.new(|cx| Repos::new(tree, window, cx));
        let editor = cx.new(EditorArea::new);
        let _subs = Self::pane_subs(&explorer, &git, &editor, cx);
        editor.update(cx, |ed, cx| ed.restore(&saved.open_files, saved.active_file.as_ref(), saved.preview.as_ref(), window, cx));
        Pane { editor, explorer, git, panel: saved.panel, editor_position: saved.editor_position, _subs }
    }

    fn pane_subs(explorer: &Entity<Explorer>, git: &Entity<Repos>, editor: &Entity<EditorArea>, cx: &mut Context<Self>) -> Vec<Subscription> {
        let (ed, ex, repos) = (editor.downgrade(), explorer.downgrade(), git.downgrade());
        vec![
            cx.subscribe(explorer, |this, _, e: &ExplorerEvent, cx| match e {
                ExplorerEvent::PreviewFile(p, line) => this.preview_file(p.clone(), line.map(|l| (l, 1)), cx),
                ExplorerEvent::OpenFile(p, line) => this.open_file(p.clone(), line.map(|l| (l, 1)), cx),
                // A folder in the project the file browser shows: the new terminal is in that project.
                ExplorerEvent::NewTerminal(dir) => this.new_terminal_from_files(dir.clone(), cx),
                ExplorerEvent::OpenWorkspace(file) => {
                    let file = file.clone();
                    this.later(cx, move |this, window, cx| this.open_code_workspace(&file, window, cx));
                }
            }),
            cx.subscribe(git, move |this, git, e: &GitPanelEvent, cx| {
                // Only the shown project's panel is on screen, but another's refresh may still finish.
                let shown = this.pane.git == git;
                match e {
                    GitPanelEvent::OpenDiff { root, file, base } => {
                        let (root, file, base) = (root.clone(), file.clone(), *base);
                        let _ = ed.update(cx, |ed, cx| ed.open_diff(root, file, base, cx));
                    }
                    GitPanelEvent::OpenFile(p) => this.open_file(p.clone(), None, cx),
                    GitPanelEvent::OpenConflict { root, file } => {
                        let (root, file) = (root.clone(), file.clone());
                        let _ = ed.update(cx, |ed, cx| ed.open_conflict(root, file, cx));
                    }
                    GitPanelEvent::Count(n) if shown => {
                        this.git_count = *n;
                        cx.notify();
                    }
                    GitPanelEvent::Head if shown => this.sync_branch(cx),
                    GitPanelEvent::Count(_) | GitPanelEvent::Head | GitPanelEvent::ShowAlone => {}
                    GitPanelEvent::Changed => {
                        let _ = ed.update(cx, |ed, cx| ed.refresh_diffs(cx));
                    }
                    GitPanelEvent::OpenCommitDiff { root, commit, file } => {
                        let (root, commit, file) = (root.clone(), commit.clone(), file.clone());
                        let _ = ed.update(cx, |ed, cx| ed.open_commit_diff(root, &commit, file, cx));
                    }
                    GitPanelEvent::TreeView(tree) => {
                        // A list or a tree is one choice for every project.
                        this.ws.layout.git_tree = *tree;
                        for (_, pane) in this.panes() {
                            pane.git.update(cx, |g, cx| g.follow_tree(*tree, cx));
                        }
                        this.save(cx);
                    }
                }
            }),
            cx.subscribe(editor, move |this, editor, e: &EditorEvent, cx| match e {
                EditorEvent::Changed => {
                    this.save(cx);
                    cx.notify();
                    // The keyboard was in the last file, now closed: without it no shortcut would be heard.
                    if this.pane.editor == editor && editor.read(cx).is_empty() {
                        this.later(cx, |this, window, cx| {
                            let editor = this.pane.editor.read(cx);
                            if editor.is_empty() && (window.focused(cx).is_none() || editor.contains_focus(window, cx)) {
                                this.focus_active(window, cx);
                            }
                        });
                    }
                }
                EditorEvent::ActiveFile(p) => {
                    let p = p.clone();
                    let _ = ex.update(cx, |ex, cx| ex.set_active_file(p, cx));
                }
                EditorEvent::Problem(text) => this.show_notice(text.clone(), true, cx),
                EditorEvent::Note(text) => this.show_notice(text.clone(), false, cx),
                // Without waiting for the watcher, which a folder reached through a link may not have.
                EditorEvent::GitChanged(root) => {
                    let _ = repos.update(cx, |g, cx| g.refresh_in(root, true, cx));
                }
                EditorEvent::ShowInFiles(p) => {
                    let p = p.clone();
                    this.later(cx, move |this, window, cx| {
                        this.reveal_in_files(&p, window, cx);
                    });
                }
            }),
        ]
    }

    /// Whose pane the window shows: the project's on screen, or its workspace's. When that is gone (its
    /// section was removed), where it went.
    fn shown_owner(&self, cx: &App) -> Owner {
        match self.shown_project(cx) {
            Some(project) => self.owner_of(&project),
            None => self.went(&self.shown, cx).unwrap_or(Owner::Project(None)),
        }
    }

    /// Show the pane of the project on screen (or its workspace).
    fn sync_shown(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // In Focus Mode the task says which terminal is on screen, not the project: none, when it has none.
        if self.ws.focus.on {
            match self.is_on_task(cx) {
                true => self.show_owner(self.shown_owner(cx), window, cx),
                false => self.show_task(window, cx),
            }
            return;
        }
        let owner = self.shown_owner(cx);
        // One with no terminal may have got some: moved into it, or it moved into a workspace with them.
        let tab = match &owner {
            _ if self.active.is_some() => None,
            Owner::Project(p) => self.project_tab(p, cx),
            Owner::Workspace(sid) => self.workspace_tab(sid, cx),
        };
        if let Some(ix) = tab {
            self.activate(ix, window, cx);
            return;
        }
        self.show_owner(owner, window, cx);
    }

    /// Show `owner`'s pane and point it at its folders. Each gets its pane the first time it is
    /// shown. The other panes are matched to their owners as well: terminals may have moved between
    /// projects, sections or closed since.
    fn show_owner(&mut self, owner: Owner, window: &mut Window, cx: &mut Context<Self>) {
        if owner == self.shown {
            self.match_panes(window, cx);
        } else {
            self.pane.git.update(cx, |g, cx| g.set_visible(false, cx));
            let left = std::mem::replace(&mut self.shown, owner.clone());
            // The pane stays on screen when its owner became this one: its terminals were made a
            // group, ungrouped, moved here or their section opened (or closed) as a workspace, and
            // this one had nothing of its own yet. So it does when the window had no terminal left
            // and this is its first again.
            let came_here = self.last_owner.is_empty() || self.went(&left, cx).as_ref() == Some(&owner);
            let renamed = came_here && !self.away.contains_key(&owner) && !self.exists(&left, cx);
            if renamed {
                self.ws.projects.remove(&left.key());
                if let Some(saved) = self.ws.projects.remove(&owner.key()) {
                    self.pane.editor_position = saved.editor_position;
                    self.pane.editor.update(cx, |ed, cx| ed.restore(&saved.open_files, None, None, window, cx));
                }
            } else {
                let pane = match self.away.remove(&owner) {
                    Some(pane) => pane,
                    None => {
                        let saved = self.ws.projects.get(&owner.key()).cloned().unwrap_or_default();
                        Self::new_pane(saved, self.ws.layout.git_tree, window, cx)
                    }
                };
                let hidden = std::mem::replace(&mut self.pane, pane);
                hidden.editor.update(cx, |ed, cx| ed.hide(window, cx));
                self.away.insert(left, hidden);
            }
            self.match_panes(window, cx);
            self.show_pane(window, cx);
            self.reload_shown(cx);
        }
        self.sync_visible(cx);
        self.sync_panels(window, cx);
    }

    /// The shown pane has just come on screen: its Git panel reads history again if that is its
    /// side panel, and the pane catches up with what changed while another project was shown.
    fn show_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let panel = self.pane.panel;
        self.pane.git.update(cx, |g, cx| g.set_visible(panel == Some(Panel::Git), cx));
        self.git_count = self.pane.git.read(cx).count(cx);
        self.refresh_panels(cx);
        self.pane.editor.update(cx, |ed, cx| {
            ed.refresh_diffs(cx);
            ed.check_disk(window, cx);
        });
        cx.notify();
    }

    /// Match the panes that are not shown to their owners, after terminals moved between projects
    /// or sections, closed, or left their workspace. An owner that is gone hands
    /// its open files to the one its terminals went to (it was dropped on another, made a group,
    /// ungrouped, or its section opened as a workspace). If they were all closed, its files close
    /// with it, except those with unsaved changes: they move to the shown pane.
    fn match_panes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Most calls are a switch of terminal, with no terminal moved or closed since the last one.
        let unchanged = self.last_owner.len() == self.terminals.len() + self.idle.len() && self.owners(cx).all(|(id, o)| self.last_owner.get(id) == Some(&o));
        if unchanged {
            return;
        }
        // Owners with a pane, or with files saved for them and not shown since Tern started.
        let saved = self.ws.projects.keys().map(|k| Owner::from_key(k));
        let mut gone: Vec<Owner> = self.away.keys().cloned().chain(saved).filter(|k| *k != self.shown && !self.exists(k, cx)).collect();
        gone.sort();
        gone.dedup();
        let moves: Vec<(Owner, Option<Owner>)> = gone
            .into_iter()
            .map(|owner| {
                let to = self.went(&owner, cx);
                (owner, to)
            })
            .collect();
        for (project, to) in moves {
            let saved = self.ws.projects.remove(&project.key());
            match (self.away.remove(&project), to) {
                (Some(mut pane), Some(to)) => match self.editor_of(&to) {
                    Some(there) => {
                        let tabs = pane.editor.update(cx, |ed, cx| ed.take_tabs(false, cx));
                        there.update(cx, |ed, cx| ed.adopt(tabs, window, cx));
                    }
                    None => {
                        // It becomes that owner's pane, with the files saved for it too.
                        if let Some(v) = self.ws.projects.remove(&to.key()) {
                            pane.editor_position = v.editor_position;
                            pane.editor.update(cx, |ed, cx| ed.restore(&v.open_files, None, None, window, cx));
                        }
                        self.away.insert(to, pane);
                    }
                },
                (Some(pane), None) => {
                    let tabs = pane.editor.update(cx, |ed, cx| ed.take_tabs(true, cx));
                    self.pane.editor.update(cx, |ed, cx| ed.adopt(tabs, window, cx));
                }
                // Only saved files: they go along, to open when that project is shown.
                (None, Some(to)) => {
                    let Some(v) = saved else { continue };
                    match self.editor_of(&to) {
                        Some(there) => there.update(cx, |ed, cx| ed.restore(&v.open_files, None, None, window, cx)),
                        None => {
                            let new = || ProjectView { editor_position: v.editor_position, ..Default::default() };
                            let there = self.ws.projects.entry(to.key()).or_insert_with(new);
                            for f in v.open_files {
                                if !there.open_files.contains(&f) {
                                    there.open_files.push(f);
                                }
                            }
                            there.active_file = there.active_file.take().or(v.active_file);
                            there.panel = there.panel.or(v.panel);
                        }
                    }
                }
                (None, None) => {}
            }
        }
        self.last_owner = self.owners(cx).map(|(id, owner)| (id.clone(), owner)).collect();
        // A tab holds terminals of one project or workspace: one moved to another leaves it.
        splits::part(&mut self.ws.splits, |id| self.last_owner.get(id));
    }

    // ---------- terminals ----------

    fn activate(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if ix >= self.terminals.len() {
            return;
        }
        if self.ws.focus.on && !self.show_task_of(ix, cx) {
            self.offer_task(ix, window, cx);
            return;
        }
        self.active = Some(ix);
        let term = self.terminals[ix].clone();
        let (group, id) = {
            let st = &term.read(cx).state;
            (st.group.clone(), st.id.clone())
        };
        if let Owner::Workspace(sid) = self.owner_of(&group) {
            self.recent_ws.insert(sid, id.clone());
        }
        if let Some(split) = self.ws.splits.iter_mut().find(|s| s.contains(&id)) {
            split.last = id.clone();
        }
        self.recent_tab.insert(group, id);
        window.focus(&term.focus_handle(cx), cx);
        self.sync_shown(window, cx);
        self.sync_component_accent(cx);
        self.save(cx);
        cx.notify();
    }

    /// Show the active terminal, or with none the project on screen, which has no terminal.
    fn show_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.active {
            Some(ix) => self.activate(ix, window, cx),
            None => {
                let owner = self.shown_owner(cx);
                self.show_empty(owner, window, cx);
            }
        }
    }

    /// Show a project (or workspace) that has no terminal.
    fn show_empty(&mut self, owner: Owner, window: &mut Window, cx: &mut Context<Self>) {
        self.active = None;
        self.focus_active(window, cx);
        self.show_owner(owner, window, cx);
        self.sync_component_accent(cx);
        self.save(cx);
        cx.notify();
    }

    /// Give the keyboard to the terminal on screen, or with none to the window, for its shortcuts.
    fn focus_active(&self, window: &mut Window, cx: &mut Context<Self>) {
        // The card that adds a task keeps the keyboard, whatever terminal is shown behind it.
        if let Some(form) = &self.task_form {
            return form.take_keyboard(window, cx);
        }
        let terminal = self.active.and_then(|i| self.terminals.get(i));
        let handle = terminal.map_or_else(|| self.focus.clone(), |t| t.focus_handle(cx));
        window.focus(&handle, cx);
    }

    /// The colour of the project on screen (its group), which this window uses as its accent; None
    /// for the theme's own.
    fn accent(&self, cx: &App) -> Option<theme::Token> {
        self.color_of(&self.shown_project(cx)?).and_then(theme::tab_color)
    }

    /// The colour a project is shown in: its own, or its workspace's.
    fn color_of(&self, project: &Option<String>) -> Option<&str> {
        self.group(project).and_then(|g| self.ws.color_of(g))
    }

    /// The component library's accent (the editor's caret, switches) is one for the whole app: it
    /// follows the window in front.
    fn sync_component_accent(&self, cx: &mut Context<Self>) {
        if self.window_active {
            theme::set_component_accent(self.accent(cx), cx);
        }
    }

    /// The project whose folder the panels are on: the one on screen, or in a workspace the folder picked in the
    /// title bar, else that of the terminal on screen, else the one they were last on.
    fn folder_project(&self, cx: &App) -> Option<Option<String>> {
        let project = self.shown_project(cx)?;
        let Owner::Workspace(sid) = self.owner_of(&project) else { return Some(project) };
        let over = self.picked_over(&sid, cx);
        let picked = self.picked.get(&sid).filter(|p| p.over == over).map(|p| &p.folder);
        let find = |id: Option<&String>| self.folders_of(&sid).find(|g| Some(&g.id) == id);
        let found = find(picked).or_else(|| find(over.1.as_ref())).or_else(|| find(self.recent_folder.get(&sid)));
        found.or_else(|| self.folders_of(&sid).next()).map(|g| Some(g.id.clone()))
    }

    /// What a pick in the title bar holds over: the terminal on screen, and the folder of the workspace `sid` it is in.
    /// That is its project's, or for one of the workspace's own terminals the one it has gone into.
    fn picked_over(&self, sid: &str, cx: &App) -> (Option<String>, Option<String>) {
        let Some(t) = self.active.and_then(|i| self.terminals.get(i)).map(|t| t.read(cx)) else {
            // In Focus Mode a task can be on a folder with no terminal on screen.
            return (None, self.ws.focus.shown_task().filter(|_| self.ws.focus.on).map(|t| t.project.clone()));
        };
        let folder = if self.is_own(&t.state.group) { self.folder_at(sid, &t.info.cwd).map(|g| g.id.clone()) } else { t.state.group.clone() };
        (Some(t.state.id.clone()), folder)
    }

    /// The folder of the workspace `sid` that `dir` is in.
    fn folder_at<'a>(&'a self, sid: &'a str, dir: &std::path::Path) -> Option<&'a Group> {
        self.folders_of(sid).filter(|g| dir.starts_with(&g.folder)).max_by_key(|g| g.folder.components().count())
    }

    /// Put the branch button and the panels' buttons on another of the shown workspace's repositories. No terminal
    /// and no branch changes.
    fn pick_repository(&mut self, root: &std::path::Path, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sid) = self.shown_workspace(cx) else { return };
        let folders = self.pane_roots(cx).map(|r| r.folders).unwrap_or_default();
        let Some(folder) = folders.into_iter().find(|(r, _)| r == root).and_then(|(_, project)| project) else { return };
        let over = self.picked_over(&sid, cx);
        self.picked.insert(sid, Pick { folder, over });
        self.sync_panels(window, cx);
        cx.notify();
    }

    /// The shown pane's folders: a project's one, or each of a workspace's, as its file lists them. A
    /// project shows the folder of the active terminal, and with no terminal the folder it keeps. None when
    /// the window has no project.
    fn pane_roots(&self, cx: &App) -> Option<PaneRoots> {
        let group = self.folder_project(cx)?;
        let Owner::Workspace(sid) = self.owner_of(&group) else {
            // In Focus Mode a project can have terminals with none of them on screen.
            let shown = self.active.or_else(|| self.project_tab(&group, cx)).and_then(|i| self.terminals.get(i));
            let root = shown.map(|t| t.read(cx).root()).or_else(|| self.group_root(&group))?;
            return Some(PaneRoots { folders: vec![(root.clone(), group)], active: root, workspace: None });
        };
        let mut folders: Vec<(PathBuf, Option<String>)> = vec![];
        let mut names = vec![];
        for g in self.folders_of(&sid) {
            // Several folders of one repository show it once, by its own name.
            let root = g.root.clone().unwrap_or_else(|| g.folder.clone());
            if !folders.iter().any(|(r, _)| *r == root) {
                if g.root.is_none() {
                    names.push((root.clone(), g.name.clone()));
                }
                folders.push((root, Some(g.id.clone())));
            }
        }
        Some(PaneRoots { active: self.group_root(&group)?, folders, workspace: Some(Names { workspace: self.section_name(&sid)?, folders: names }) })
    }

    /// Point the file browser and the Git panel at the active terminal's project, or at every
    /// project of its workspace.
    fn sync_panels(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(sid) = self.shown_workspace(cx) {
            // A pick ends with what it was picked over, also when that is on screen again later.
            let over = self.picked_over(&sid, cx);
            if self.picked.get(&sid).is_some_and(|p| p.over != over) {
                self.picked.remove(&sid);
            }
            if let Some(folder) = self.folder_project(cx).flatten() {
                self.recent_folder.insert(sid, folder);
            }
        }
        let Some(PaneRoots { folders, active: root, workspace }) = self.pane_roots(cx) else {
            // No project is left in the window: no branch to show, and nothing to watch.
            self.branch.update(cx, |b, cx| b.show(None, vec![], cx));
            self.watch_repos(vec![], cx);
            return;
        };
        let folders: Vec<PathBuf> = folders.into_iter().map(|(r, _)| r).collect();
        self.pane.editor.update(cx, |ed, _| ed.set_folders(root.clone(), &folders));
        self.pane.explorer.update(cx, |ex, cx| ex.set_roots(folders.clone(), root.clone(), workspace.clone(), cx));
        self.branch.update(cx, |b, cx| b.set_root(root.clone(), cx));
        self.pane.git.update(cx, |g, cx| g.set_roots(folders.clone(), root, workspace, window, cx));
        self.sync_branch(cx);
        self.watch_repos(folders, cx);
    }

    /// The title bar's branch and repositories as the Git panel last read them, until it reads them again: a pane
    /// shown again has them already.
    fn sync_branch(&self, cx: &mut Context<Self>) {
        let git = self.pane.git.read(cx);
        let (head, repositories) = (git.title_head(cx), git.repositories(cx));
        self.branch.update(cx, |b, cx| b.show(head, repositories, cx));
    }

    /// Follow changes in the repositories `folders` are in, whatever makes them.
    fn watch_repos(&mut self, folders: Vec<PathBuf>, cx: &mut Context<Self>) {
        if self.watch_folders == folders {
            return;
        }
        self.watch_folders = folders.clone();
        self.watch_seq += 1;
        let seq = self.watch_seq;
        let task = cx.background_spawn(async move {
            let mut tops: Vec<PathBuf> = vec![];
            for top in folders.iter().filter_map(|f| git::head(f).0) {
                if !tops.contains(&top) {
                    tops.push(top);
                }
            }
            tops
        });
        cx.spawn(async move |this, cx| {
            let tops = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.watch_seq == seq {
                    this.set_watches(tops, cx);
                }
            });
        })
        .detach();
    }

    fn set_watches(&mut self, tops: Vec<PathBuf>, cx: &mut Context<Self>) {
        if self.watchers.len() == tops.len() && self.watchers.iter().zip(&tops).all(|(w, t)| w.root == *t) {
            return;
        }
        // One stream per repository, all signalling one task.
        self.watchers.clear();
        self._watch = None;
        let (tx, mut rx) = futures::channel::mpsc::unbounded();
        self.watchers = tops.iter().filter_map(|top| watch::watch(top, tx.clone())).collect();
        if self.watchers.is_empty() {
            return;
        }
        let handle = self.handle;
        self._watch = Some(cx.spawn(async move |this, cx| {
            while rx.next().await.is_some() {
                // Let a burst of writes settle, then refresh once.
                cx.background_executor().timer(Duration::from_millis(200)).await;
                let alive = cx.update_window(handle, |_, window, cx| this.update(cx, |this, cx| this.on_disk_change(window, cx)));
                if !matches!(alive, Ok(Ok(()))) {
                    break;
                }
                // At most about one refresh a second while files keep changing.
                cx.background_executor().timer(Duration::from_millis(800)).await;
            }
        }));
    }

    /// Files or git's state changed in a watched repository.
    fn on_disk_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let changed: Vec<(PathBuf, u8)> = self.watchers.iter().map(|w| (w.root.clone(), w.take())).filter(|(_, bits)| *bits != 0).collect();
        let bits = changed.iter().fold(0, |all, (_, b)| all | b);
        if bits == 0 {
            return;
        }
        let files = bits & watch::FILES != 0;
        self.pane.git.update(cx, |g, cx| {
            for (top, b) in &changed {
                g.refresh_in(top, b & watch::GIT != 0, cx);
            }
        });
        self.pane.editor.update(cx, |ed, cx| {
            ed.refresh_diffs(cx);
            if files {
                ed.check_disk(window, cx);
            }
        });
        if files && self.pane.panel == Some(Panel::Files) {
            self.pane.explorer.update(cx, |ex, cx| ex.refresh_tree(cx));
        }
    }

    /// A command finished or the window came forward: files and git status may have changed.
    fn refresh_panels(&mut self, cx: &mut Context<Self>) {
        self.pane.git.update(cx, |g, cx| g.refresh(cx));
        if self.pane.panel == Some(Panel::Files) {
            self.pane.explorer.update(cx, |ex, cx| ex.refresh(cx));
        }
    }

    /// Open a terminal with `dir` as its own project, after the last terminal in no group.
    fn new_terminal_at(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        let at = self.project_end(&None, cx);
        self.add_terminal(dir, None, None, at, cx);
    }

    /// Open a terminal in `dir`, in the project on screen and optionally in a group, and show it. It
    /// goes after the group's last terminal, not after the active one, so the tabs people already have
    /// keep their order.
    fn new_terminal_in(&mut self, dir: PathBuf, group: Option<String>, cx: &mut Context<Self>) -> Entity<TerminalView> {
        let at = self.project_end(&group, cx);
        let project = match self.active {
            Some(ix) => self.project_at(ix, cx),
            None => self.shown_project(cx).and_then(|p| self.group_folder(&p)).map(OpenOn::from),
        };
        self.add_terminal(dir, project, group, at, cx)
    }

    /// Open a terminal in `dir` at position `at` in the list and show it. Its project, which the
    /// file browser and Git panel show, is `project`, or `dir` when that is None.
    fn add_terminal(&mut self, dir: PathBuf, project: Option<OpenOn>, group: Option<String>, at: usize, cx: &mut Context<Self>) -> Entity<TerminalView> {
        self.leave_settings(cx);
        let term = self.open_terminal(dir, project, group, at, cx);
        self.join_task(&term, cx);
        let shown = term.clone();
        self.later(cx, move |this, window, cx| {
            if let Some(ix) = this.terminals.iter().position(|t| *t == shown) {
                this.activate(ix, window, cx);
            }
        });
        term
    }

    /// The same without showing it.
    fn open_terminal(&mut self, dir: PathBuf, project: Option<OpenOn>, group: Option<String>, at: usize, cx: &mut Context<Self>) -> Entity<TerminalView> {
        let size = self.active.and_then(|i| self.terminals.get(i)).and_then(|t| t.read(cx).grid_size()).unwrap_or((100, 30));
        if let Some(g) = &group {
            self.idle.remove(g);
        }
        let OpenOn { folder, repository } = project.unwrap_or_else(|| dir.clone().into());
        let state = TerminalState { group, project: folder, ..TerminalState::new(dir) };
        let (term, sub) = self.spawn_terminal(state, size, cx);
        if let Some(repository) = repository {
            term.update(cx, |t, _| t.expect_repository(repository));
        }
        self._subs.push(sub);
        self.terminals.insert(at.min(self.terminals.len()), term.clone());
        self.reorder(cx);
        term
    }

    /// A terminal from the file browser's "Open a terminal here". In a workspace it joins the
    /// project whose folder `dir` is in, after that project's last terminal.
    fn new_terminal_from_files(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        let place = match (self.pane_roots(cx), self.shown_workspace(cx)) {
            (Some(PaneRoots { folders, .. }), Some(sid)) => {
                // The project on that folder, before the one whose repository it is in: a repository may
                // have several of the workspace's folders, and is shown once.
                let own = self.folders_of(&sid).map(|g| (g.folder.clone(), Some(g.id.clone())));
                let nearest =
                    |places: Vec<(PathBuf, Option<String>)>| places.into_iter().filter(|(r, _)| dir.starts_with(r)).max_by_key(|(r, _)| r.components().count());
                nearest(own.collect()).or_else(|| nearest(folders))
            }
            _ => None,
        };
        match place {
            Some((root, group)) => {
                let at = self.project_end(&group, cx);
                self.add_terminal(dir, Some(root.into()), group, at, cx);
            }
            // A project with no terminal gets its first this way, and in Focus Mode the task one more.
            None => {
                let group = self.shown_project(cx).flatten().filter(|_| self.active.is_none() || self.ws.focus.on);
                self.new_terminal_in(dir, group, cx);
            }
        }
    }

    /// The project on screen (None inside: the terminals in no group): the active terminal's, or the
    /// one shown with no terminal, which in a workspace is its first. None when the window has none.
    fn shown_project(&self, cx: &App) -> Option<Option<String>> {
        if let Some(t) = self.active.and_then(|i| self.terminals.get(i)) {
            return Some(t.read(cx).state.group.clone());
        }
        if let Some(task) = self.ws.focus.shown_task().filter(|t| self.ws.groups.iter().any(|g| g.id == t.project)) {
            return Some(Some(task.project.clone()));
        }
        match &self.shown {
            Owner::Project(Some(g)) => self.ws.groups.iter().any(|x| &x.id == g).then(|| Some(g.clone())),
            Owner::Project(None) => (!self.project_members(&None, cx).is_empty()).then_some(None),
            Owner::Workspace(sid) => self.projects(cx).into_iter().find(|p| self.section_of(p).as_ref() == Some(sid)),
        }
    }

    fn group(&self, project: &Option<String>) -> Option<&Group> {
        project.as_ref().and_then(|g| self.ws.groups.iter().find(|x| &x.id == g))
    }

    /// The folder a project keeps, where its first terminal opens when it has none.
    fn group_folder(&self, project: &Option<String>) -> Option<PathBuf> {
        self.group(project).map(|g| g.folder.clone()).filter(|f| f.is_absolute())
    }

    /// The project of the terminal at `ix`: where its new terminals start, wherever `cd` has taken this
    /// one. That is the folder the project was added on, or for a terminal in no group, or one moved
    /// here from another project, the folder it was opened on itself.
    fn project_at(&self, ix: usize, cx: &App) -> Option<OpenOn> {
        let t = self.terminals.get(ix)?.read(cx);
        let kept = self.group_folder(&t.state.group).filter(|f| f.starts_with(t.root()));
        Some(OpenOn { folder: kept.unwrap_or_else(|| t.state.project.clone()), repository: t.repository() })
    }

    /// What its panels show while it has none: the repository that folder is in, or the folder.
    fn group_root(&self, project: &Option<String>) -> Option<PathBuf> {
        self.group(project).and_then(|g| g.root.clone()).or_else(|| self.group_folder(project))
    }

    /// The project with no terminal that was added on `dir`.
    fn empty_project_at(&self, dir: &std::path::Path) -> Option<String> {
        self.ws.groups.iter().find(|g| self.idle.contains(&g.id) && g.folder == dir).map(|g| g.id.clone())
    }

    /// The folder you're in: the active terminal's, or with none that of the project on screen.
    fn current_dir(&self, cx: &App) -> PathBuf {
        let active = self.active.and_then(|i| self.terminals.get(i)).map(|t| t.read(cx).info.cwd.clone());
        active
            .or_else(|| self.group_folder(&self.shown_project(cx)?))
            .unwrap_or_else(|| if self.ws.folder.as_os_str().is_empty() { paths::home() } else { self.ws.folder.clone() })
    }

    fn close_terminal(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(term) = self.terminals.get(ix) else { return };
        if let Some(program) = term.read(cx).info.process.clone() {
            let answer = window.prompt(
                PromptLevel::Warning,
                "Close this terminal?",
                Some(&format!("{program} is still running in it and will be stopped.")),
                &["Close terminal", "Cancel"],
                cx,
            );
            let term = term.clone();
            cx.spawn_in(window, async move |this, cx| {
                if answer.await == Ok(0) {
                    let _ = this.update(cx, |this, cx| {
                        if let Some(ix) = this.terminals.iter().position(|t| *t == term) {
                            this.remove_terminal(ix, cx);
                        }
                    });
                }
            })
            .detach();
            return;
        }
        self.remove_terminal(ix, cx);
    }

    fn remove_terminal(&mut self, ix: usize, cx: &mut Context<Self>) {
        if ix >= self.terminals.len() {
            return;
        }
        let (mut group, id) = {
            let st = &self.terminals[ix].read(cx).state;
            (st.group.clone(), st.id.clone())
        };
        // The project stays when its last terminal closes; a workspace's own terminals are no project.
        if self.project_members(&group, cx).len() == 1 && !self.is_own(&group) {
            group = self.keep_project(ix, cx);
        }
        let owner = self.owner_of(&group);
        // A pane closes with its terminal, and you go to the next one in the tab.
        let heir = self.shown_split(cx).and_then(|split| split.heir(&id).map(String::from));
        splits::close(&mut self.ws.splits, &id);
        // Dropping the view ends its shell.
        self.terminals.remove(ix);
        for task in &mut self.ws.focus.tasks {
            task.terminals.retain(|t| *t != id);
        }
        self.prune_groups(cx);
        // The next terminal in the same project takes its place, else the one before it in the
        // project, else one of its workspace's. Another project's never does: this one stays shown.
        // In Focus Mode only the task's own do.
        let n = self.terminals.len();
        let nearest = |shows: &dyn Fn(&TerminalState) -> bool| {
            let shows = |i: &usize| shows(&self.terminals[*i].read(cx).state);
            (ix..n).find(shows).or_else(|| (0..ix.min(n)).rev().find(shows))
        };
        let was_active = self.active == Some(ix);
        self.active = match self.active {
            Some(a) if a > ix => Some(a - 1),
            Some(a) if a == ix => heir.and_then(|id| self.term_ix(&id, cx)).or_else(|| match self.ws.focus.on {
                true => self.ws.focus.shown_task().and_then(|task| nearest(&|t| in_task(task, t))),
                false => nearest(&|t| t.group == group).or_else(|| nearest(&|t| self.owner_of(&t.group) == owner)),
            }),
            other => other,
        };
        // Both read what is active by then: closing a project's terminals runs this once for each.
        if was_active {
            self.later(cx, |this, window, cx| this.show_active(window, cx));
        } else {
            self.later(cx, |this, window, cx| this.sync_shown(window, cx));
        }
        self.save(cx);
        cx.notify();
    }

    fn remove_terminals(&mut self, terminals: &[Entity<TerminalView>], cx: &mut Context<Self>) {
        for t in terminals {
            if let Some(ix) = self.terminals.iter().position(|x| x == t) {
                self.remove_terminal(ix, cx);
            }
        }
    }

    /// Keep the project of a terminal that is closing, its last: it stays in the list where it is, on
    /// the folder it was added on and what its panels show. Returns its group, which the terminals in
    /// no group become.
    fn keep_project(&mut self, ix: usize, cx: &mut Context<Self>) -> Option<String> {
        let (opened, repository) = {
            let t = self.terminals[ix].read(cx);
            (t.state.project.clone(), t.repository())
        };
        let gid = self.terminals[ix].read(cx).state.group.clone().or_else(|| self.keep_loose(cx))?;
        if let Some(g) = self.ws.groups.iter_mut().find(|g| g.id == gid) {
            // A workspace's file says what its folders are, and their repositories are read with it.
            let listed = g.section.as_ref().is_some_and(|s| self.ws.sections.iter().any(|x| &x.id == s && x.file.is_some()));
            // Not a folder it has left: its last terminal may have been moved here from another project.
            if !listed && !g.folder.starts_with(repository.as_ref().unwrap_or(&opened)) {
                g.folder = opened;
                g.root = None;
            }
            // One closed before its repository was looked up leaves the one noted before.
            if !listed && repository.is_some() {
                g.root = repository.filter(|r| *r != g.folder);
            }
        }
        // With no terminal its place in the list comes from the order of the groups.
        let order = self.projects(cx);
        self.sort_groups(&order);
        self.idle.insert(gid.clone());
        Some(gid)
    }

    /// Make the terminals in no group a group, named as they were and with no colour, so that they
    /// stay a project with none of them left. What was theirs is the group's: nothing moves.
    fn keep_loose(&mut self, cx: &mut Context<Self>) -> Option<String> {
        let folder = self.terminals[self.project_tab(&None, cx)?].read(cx).state.project.clone();
        let group = Group { id: new_id(), name: self.project_name(&None, cx), color: None, section: None, folder, root: None };
        let gid = group.id.clone();
        for i in self.project_members(&None, cx) {
            self.terminals[i].update(cx, |t, _| t.state.group = Some(gid.clone()));
        }
        self.ws.groups.push(group);
        self.place_group(&Some(gid.clone()), &None, cx);
        let (from, to) = (Owner::Project(None), Owner::Project(Some(gid.clone())));
        if self.shown == from {
            self.shown = to.clone();
        }
        if let Some(pane) = self.away.remove(&from) {
            self.away.insert(to.clone(), pane);
        }
        if let Some(view) = self.ws.projects.remove(&from.key()) {
            self.ws.projects.insert(to.key(), view);
        }
        if let Some(id) = self.recent_tab.remove(&None) {
            self.recent_tab.insert(Some(gid.clone()), id);
        }
        for owner in self.last_owner.values_mut().filter(|o| **o == from) {
            *owner = to.clone();
        }
        Some(gid)
    }

    // ---------- tab colours and groups ----------

    fn term_ix(&self, id: &str, cx: &App) -> Option<usize> {
        self.terminals.iter().position(|t| t.read(cx).state.id == id)
    }

    fn set_tab_color(&mut self, id: &str, color: Option<String>, cx: &mut Context<Self>) {
        if let Some(ix) = self.term_ix(id, cx) {
            self.terminals[ix].update(cx, |t, _| t.state.color = color);
            self.save(cx);
            cx.notify();
        }
    }

    fn copy_path(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(ix) = self.term_ix(id, cx) {
            let path = self.terminals[ix].read(cx).info.cwd.display().to_string();
            cx.write_to_clipboard(ClipboardItem::new_string(path));
        }
    }

    /// Puts a project's folder on the clipboard: the repository (or folder) the terminal it shows
    /// was opened in, which its name comes from.
    fn copy_project_path(&mut self, project: &Option<String>, cx: &mut Context<Self>) {
        let path = self.project_tab(project, cx).map(|ix| self.terminals[ix].read(cx).root()).or_else(|| self.group_root(project));
        if let Some(path) = path {
            cx.write_to_clipboard(ClipboardItem::new_string(path.display().to_string()));
        }
    }

    fn reveal_terminal(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(ix) = self.term_ix(id, cx) {
            let path = self.terminals[ix].read(cx).info.cwd.clone();
            cx.reveal_path(&path);
        }
    }

    fn rename_terminal_by_id(&mut self, id: &str, cx: &mut Context<Self>) {
        let id = id.to_string();
        // After the menu has closed, so it does not take focus back from the text field.
        self.later(cx, move |this, window, cx| {
            if let Some(ix) = this.term_ix(&id, cx) {
                this.start_rename_terminal(ix, window, cx);
            }
        });
    }

    fn close_terminal_by_id(&mut self, id: &str, cx: &mut Context<Self>) {
        let id = id.to_string();
        self.later(cx, move |this, window, cx| {
            if let Some(ix) = this.term_ix(&id, cx) {
                this.close_terminal(ix, window, cx);
            }
        });
    }

    /// A new group for a project whose folder is `folder`.
    fn create_group(&mut self, name: String, folder: PathBuf) -> String {
        let group = Group { id: new_id(), name, color: Some(theme::next_group_color(&self.ws.used_colors())), section: None, folder, root: None };
        let id = group.id.clone();
        self.ws.groups.push(group);
        id
    }

    /// Put every terminal in this terminal's project (same git repository, or same folder outside
    /// one) into one group: the group one of them is already in, or a new one named after the project.
    fn group_project(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(ix) = self.term_ix(id, cx) else { return };
        let root = self.terminals[ix].read(cx).root();
        // Not those of a workspace's folders, which are its file's: a repository may have several.
        let free = |i: &usize| !self.in_workspace(&self.terminals[*i].read(cx).state.group);
        let members: Vec<usize> = (0..self.terminals.len()).filter(|&i| self.terminals[i].read(cx).root() == root).filter(free).collect();
        if !members.contains(&ix) {
            return;
        }
        let existing = self.terminals[ix].read(cx).state.group.clone().or_else(|| members.iter().find_map(|&i| self.terminals[i].read(cx).state.group.clone()));
        let new = existing.is_none();
        let gid = existing.unwrap_or_else(|| self.create_group(paths::file_name(&root), root.clone()));
        for i in members {
            let gid = gid.clone();
            self.terminals[i].update(cx, |t, _| t.state.group = Some(gid));
        }
        if new {
            self.place_group(&Some(gid), &None, cx);
        }
        self.after_group_change(cx);
    }

    fn move_to_group(&mut self, id: &str, gid: Option<String>, cx: &mut Context<Self>) {
        if let Some(ix) = self.term_ix(id, cx) {
            // A project with no terminal keeps its place in the list, which is the terminal's to take.
            let empty = gid.as_ref().is_some_and(|g| self.idle.contains(g));
            let to = empty.then(|| self.joins_at(&gid, cx));
            let new = !empty && self.project_members(&gid, cx).is_empty();
            let left = self.terminals[ix].read(cx).state.group.clone();
            self.terminals[ix].update(cx, |t, _| t.state.group = gid.clone());
            if let Some(to) = to {
                self.apply_order(arrange::move_to(self.terminals.len(), &[ix], to));
            } else if new {
                self.place_group(&gid, &left, cx);
            }
            self.after_group_change(cx);
        }
    }

    /// Start a group with this terminal, and let you name it.
    fn move_to_new_group(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(ix) = self.term_ix(id, cx) else { return };
        let root = self.terminals[ix].read(cx).root();
        let gid = self.create_group(paths::file_name(&root), root);
        self.move_to_group(id, Some(gid.clone()), cx);
        self.later(cx, move |this, window, cx| this.start_rename_group(&gid, window, cx));
    }

    fn after_group_change(&mut self, cx: &mut Context<Self>) {
        self.reorder(cx);
        self.prune_groups(cx);
        self.sync_component_accent(cx);
        // The active terminal may be in another project now, and a project's files go where its
        // terminals went.
        self.later(cx, |this, window, cx| this.sync_shown(window, cx));
        self.save(cx);
        cx.notify();
    }

    /// Keep each section's projects together, and each project's terminals, where each first
    /// appears (see `arrange::tidy`), with the projects that have no terminal between them.
    fn reorder(&mut self, cx: &App) {
        self.apply_order(arrange::tidy(&self.slots(cx)));
        let order = self.projects(cx);
        self.set_project_order(&order, cx);
    }

    /// Where each terminal sits in the list.
    fn slots(&self, cx: &App) -> Vec<Slot> {
        self.terminals.iter().map(|t| self.slot(t.read(cx).state.group.clone())).collect()
    }

    fn slot(&self, group: Option<String>) -> Slot {
        let owner = self.owner_of(&group);
        let section = self.heading_of(&owner);
        let workspace = if let Owner::Workspace(sid) = owner { Some(sid) } else { None };
        Slot { section, workspace, group }
    }

    /// Put the projects in `order`: their terminals, and their groups, which hold the places of
    /// those with no terminal.
    fn set_project_order(&mut self, order: &[Option<String>], cx: &App) {
        self.sort_groups(order);
        self.apply_order(arrange::follow(&self.slots(cx), order));
    }

    /// Give a group just made, or the first terminals in no group, its place among the groups: that of
    /// the project its terminals left, or beside it while that has some, on the side they are on in
    /// the list. Left at the end, it would pass the projects with no terminal that are there.
    fn place_group(&mut self, new: &Option<String>, left: &Option<String>, cx: &App) {
        let mut order = self.saved_order();
        order.retain(|p| p != new);
        let first = |p: &Option<String>| self.project_members(p, cx).first().copied();
        let Some(at) = order.iter().position(|p| p == left) else { return };
        let after = first(left).is_some_and(|l| first(new).is_some_and(|n| n > l));
        order.insert(at + after as usize, new.clone());
        self.sort_groups(&order);
    }

    /// The groups in their saved order, with the terminals in no group (None) where they come.
    fn saved_order(&self) -> Vec<Option<String>> {
        let mut order: Vec<Option<String>> = self.ws.groups.iter().map(|g| Some(g.id.clone())).collect();
        order.insert(self.ws.loose_at.min(order.len()), None);
        order
    }

    fn sort_groups(&mut self, order: &[Option<String>]) {
        self.ws.loose_at = order.iter().position(Option::is_none).unwrap_or(order.len());
        self.ws.groups.sort_by_key(|g| order.iter().position(|p| p.as_ref() == Some(&g.id)).unwrap_or(order.len()));
    }

    /// Put the terminals in `order` (their current positions); the active one stays active.
    fn apply_order(&mut self, order: Vec<usize>) {
        let active = self.active.and_then(|i| self.terminals.get(i).cloned());
        self.terminals = order.into_iter().map(|i| self.terminals[i].clone()).collect();
        self.active = active.and_then(|a| self.terminals.iter().position(|t| *t == a));
    }

    /// Drop groups with no terminals left, unless they were closed in them rather than moved away,
    /// then sections with nothing left in them.
    fn prune_groups(&mut self, cx: &App) {
        let used: HashSet<String> = self.terminals.iter().filter_map(|t| t.read(cx).state.group.clone()).collect();
        // One with a task in Focus Mode stays too: the task can be given other terminals.
        self.idle.extend(self.ws.focus.tasks.iter().map(|t| t.project.clone()).filter(|p| self.ws.groups.iter().any(|g| g.id == *p)));
        self.idle.retain(|g| !used.contains(g));
        // A workspace's folders are its file's: one whose terminals moved away is only empty. Its own
        // terminals are in none, so their group goes with the last, or with the last task on it.
        let listed = self.ws.groups.iter().filter(|g| g.section.as_ref().is_some_and(|s| self.ws.is_workspace(s)));
        self.idle.extend(listed.map(|g| g.id.clone()).filter(|g| !used.contains(g)));
        let tasks = &self.ws.focus.tasks;
        self.idle.retain(|g| !self.ws.is_workspace(g) || tasks.iter().any(|t| t.project == *g));
        let stays = |g: &Group| used.contains(&g.id) || self.idle.contains(&g.id);
        self.ws.loose_at = self.ws.groups.iter().take(self.ws.loose_at).filter(|g| stays(g)).count();
        self.ws.groups.retain(stays);
        self.ws.drop_empty_sections();
    }

    fn group_members(&self, gid: &str, cx: &App) -> Vec<Entity<TerminalView>> {
        self.terminals.iter().filter(|t| t.read(cx).state.group.as_deref() == Some(gid)).cloned().collect()
    }

    fn set_group_color(&mut self, gid: &str, color: Option<String>, cx: &mut Context<Self>) {
        if let Some(g) = self.ws.groups.iter_mut().find(|g| g.id == gid) {
            g.color = color;
        }
        self.sync_component_accent(cx);
        self.save(cx);
        cx.notify();
    }

    fn set_workspace_color(&mut self, sid: &str, color: Option<String>, cx: &mut Context<Self>) {
        if let Some(s) = self.ws.sections.iter_mut().find(|s| s.id == sid) {
            s.color = color;
        }
        self.sync_component_accent(cx);
        self.save(cx);
        cx.notify();
    }

    fn new_terminal_in_group(&mut self, gid: &str, cx: &mut Context<Self>) {
        self.new_terminal_in_project(Some(gid.to_string()), cx);
    }

    /// A terminal after the project's last one, in the project's folder.
    fn new_terminal_in_project(&mut self, project: Option<String>, cx: &mut Context<Self>) {
        let (dir, place, at) = self.next_terminal(&project, cx);
        self.add_terminal(dir, place, project, at, cx);
    }

    /// Where that terminal starts, the project it is opened on and its place in the list.
    fn next_terminal(&self, project: &Option<String>, cx: &App) -> (PathBuf, Option<OpenOn>, usize) {
        let shown = self.project_tab(project, cx).and_then(|ix| self.project_at(ix, cx));
        let place = shown.or_else(|| self.group_folder(project).map(OpenOn::from));
        let dir = place.as_ref().map_or_else(|| self.current_dir(cx), |p| p.folder.clone());
        (dir, place, self.project_end(project, cx))
    }

    /// Close every terminal in a project (a group, or the terminals in no group), after asking. The
    /// project stays in the list; `remove` takes it out too, and one with no terminal goes unasked.
    fn close_project(&mut self, project: Option<String>, remove: bool, window: &mut Window, cx: &mut Context<Self>) {
        let members: Vec<Entity<TerminalView>> = self.project_members(&project, cx).into_iter().map(|i| self.terminals[i].clone()).collect();
        if members.is_empty() {
            if let Some(gid) = project.filter(|_| remove) {
                self.remove_projects(&[gid], window, cx);
            }
            return;
        }
        let message = close_question(&self.project_name(&project, cx), members.len(), remove);
        self.ask_to_close(message, members, window, cx, move |this, members, window, cx| {
            // The terminals in no group become one, which is what is removed.
            let gid = if remove { project.or_else(|| this.keep_loose(cx)) } else { None };
            this.remove_terminals(&members, cx);
            if let Some(gid) = gid {
                this.remove_projects(&[gid], window, cx);
            }
        });
    }

    /// Close every terminal in a workspace, after asking. The workspace stays in the list; `remove` takes it
    /// out too, with its folders. Its file stays as it is.
    fn close_workspace(&mut self, sid: &str, remove: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.section_name(sid).filter(|_| self.ws.is_workspace(sid)) else { return };
        let members: Vec<Entity<TerminalView>> = self.section_members(sid, cx).into_iter().map(|i| self.terminals[i].clone()).collect();
        let question = close_question(&name, members.len(), remove);
        let sid = sid.to_string();
        let leave = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            if !remove {
                return;
            }
            let folders: Vec<String> = this.ws.groups.iter().filter(|g| g.section.as_ref() == Some(&sid)).map(|g| g.id.clone()).collect();
            this.remove_projects(&folders, window, cx);
        };
        if members.is_empty() {
            leave(self, window, cx);
            return;
        }
        self.ask_to_close(question, members, window, cx, move |this, members, window, cx| {
            this.remove_terminals(&members, cx);
            leave(this, window, cx);
        });
    }

    /// Ask before closing terminals, naming the programs running in them, and go on with a yes.
    fn ask_to_close(
        &mut self,
        message: String,
        members: Vec<Entity<TerminalView>>,
        window: &mut Window,
        cx: &mut Context<Self>,
        yes: impl FnOnce(&mut Self, Vec<Entity<TerminalView>>, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let detail = ended(&members, cx);
        let answer = window.prompt(PromptLevel::Warning, &message, Some(&detail), &["Close", "Cancel"], cx);
        cx.spawn_in(window, async move |this, cx| {
            if answer.await == Ok(0) {
                let _ = this.update_in(cx, |this, window, cx| yes(this, members, window, cx));
            }
        })
        .detach();
    }

    /// Take projects out of the list, once none has a terminal. Their files close with them, except
    /// those with unsaved changes (see `match_panes`). If one was on screen the project after them
    /// takes its place, or the one before.
    fn remove_projects(&mut self, gids: &[String], window: &mut Window, cx: &mut Context<Self>) {
        // One opened in them while the question was up keeps them.
        if !gids.iter().all(|g| self.idle.contains(g)) {
            return;
        }
        let gone = |p: &Option<String>| p.as_ref().is_some_and(|g| gids.contains(g));
        let order = self.projects(cx);
        let was_shown = self.shown_project(cx).is_some_and(|p| gone(&p));
        let after = order.iter().rposition(gone).and_then(|last| order.get(last + 1));
        let next = after.or_else(|| order.iter().rfind(|p| !gone(p))).cloned();
        let saved: Vec<Option<String>> = self.saved_order().into_iter().filter(|p| !gone(p)).collect();
        self.ws.groups.retain(|g| !gids.contains(&g.id));
        self.sort_groups(&saved);
        self.idle.retain(|g| !gids.contains(g));
        let tasks: Vec<String> = self.ws.focus.tasks.iter().filter(|t| gids.contains(&t.project)).map(|t| t.id.clone()).collect();
        tasks.iter().for_each(|id| self.ws.focus.remove(id));
        self.recent_tab.retain(|p, _| !gone(p));
        self.prune_groups(cx);
        match next {
            _ if !was_shown || self.ws.focus.on => self.sync_shown(window, cx),
            Some(next) => self.select_project(next, window, cx),
            None => self.show_empty(Owner::Project(None), window, cx),
        }
        self.save(cx);
        cx.notify();
    }

    fn start_rename_group(&mut self, gid: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.ws.groups.iter().find(|g| g.id == gid).map(|g| g.name.clone()) else { return };
        let input = self.rename_input(name, window, cx);
        self.rename = Some(Rename::Group(gid.to_string(), input));
        cx.notify();
    }

    // ---------- projects ----------

    /// The projects are in a bar along the top rather than the list on the left.
    fn projects_on_top(&self, cx: &App) -> bool {
        cx.global::<Settings>().file.terminal_list.projects == ProjectList::Top
    }

    /// How much of the window's top the title bar takes, with the projects' row when they are on top.
    fn title_height(&self, cx: &App) -> f32 {
        if self.projects_on_top(cx) { 2. * TITLE_BAR } else { TITLE_BAR }
    }

    /// How wide the project list on the left is drawn: none when the projects are on top.
    fn rail_width(&self, cx: &App) -> f32 {
        match (self.projects_on_top(cx), self.ws.layout.rail_collapsed) {
            (true, _) => 0.,
            (false, true) => COLLAPSED_RAIL,
            (false, false) => self.ws.layout.rail_width,
        }
    }

    /// What the list holds, in order: its projects, and each workspace once.
    fn entries(&self, cx: &App) -> Vec<Owner> {
        let mut seen = HashSet::new();
        self.projects(cx).iter().map(|p| self.owner_of(p)).filter(|o| seen.insert(o.clone())).collect()
    }

    /// Projects in list order: each group, and None for the terminals in no group.
    fn projects(&self, cx: &App) -> Vec<Option<String>> {
        let kept: Vec<Slot> = self.saved_order().into_iter().map(|group| self.slot(group)).collect();
        arrange::projects(&self.slots(cx), &kept)
    }

    /// Positions of a project's terminals in the list.
    fn project_members(&self, project: &Option<String>, cx: &App) -> Vec<usize> {
        (0..self.terminals.len()).filter(|&i| &self.terminals[i].read(cx).state.group == project).collect()
    }

    /// What the programs in these terminals say they are doing, counted as it is drawn: the
    /// terminals are the only record of it.
    fn tally(&self, members: &[usize], cx: &App) -> Tally {
        Tally::of(members.iter().filter_map(|&i| self.terminals.get(i)).map(|t| t.read(cx).status))
    }

    /// The dots of a section's terminals while its projects, which show them, are folded away.
    fn section_dots(&self, section: &Section, cx: &App) -> Option<Div> {
        let members = if section.collapsed { self.section_members(&section.id, cx) } else { vec![] };
        ui::status_dots(self.tally(&members, cx))
    }

    /// Where a new terminal in a project goes: after the project's last one. A project with none
    /// keeps its place in the list: before the next project's first.
    fn project_end(&self, project: &Option<String>, cx: &App) -> usize {
        let members = self.project_members(project, cx);
        if members.is_empty() {
            let next = self.projects(cx).into_iter().skip_while(|p| p != project).find_map(|p| self.project_members(&p, cx).first().copied());
            return next.unwrap_or(self.terminals.len());
        }
        arrange::after_last(&members, self.terminals.len())
    }

    /// Where a terminal moved into a project goes, for `arrange::move_to`: after its last one. A
    /// project with none keeps its place in the list. Read before the terminal changes project.
    fn joins_at(&self, project: &Option<String>, cx: &App) -> Option<(usize, bool)> {
        match self.project_members(project, cx).last() {
            Some(&last) => Some((last, true)),
            None => Some((self.project_end(project, cx), false)).filter(|(i, _)| *i < self.terminals.len()),
        }
    }

    /// The terminal a project shows: the one last shown in it, else its first.
    fn project_tab(&self, project: &Option<String>, cx: &App) -> Option<usize> {
        let members = self.project_members(project, cx);
        let recent = self.recent_tab.get(project).and_then(|id| self.term_ix(id, cx)).filter(|ix| members.contains(ix));
        recent.or(members.first().copied())
    }

    /// A group's name; terminals in no group are named after the folder of the one they show, and a
    /// workspace's own after the workspace.
    fn project_name(&self, project: &Option<String>, cx: &App) -> String {
        match self.group(project) {
            Some(g) if g.is_own() => self.section_name(&g.id).unwrap_or_default(),
            Some(g) => g.name.clone(),
            None => self.project_tab(project, cx).map(|i| paths::file_name(&self.terminals[i].read(cx).root())).unwrap_or_default(),
        }
    }

    /// Make the terminals in no group a group of their own, named as their project was, so the
    /// project can be renamed or coloured. Returns the group's id.
    fn adopt_loose(&mut self, cx: &mut Context<Self>) -> String {
        let name = self.project_name(&None, cx);
        let folder = self.project_tab(&None, cx).map(|i| self.terminals[i].read(cx).root()).unwrap_or_default();
        let gid = self.create_group(name, folder);
        for i in self.project_members(&None, cx) {
            let g = gid.clone();
            self.terminals[i].update(cx, |t, _| t.state.group = Some(g));
        }
        self.place_group(&Some(gid.clone()), &None, cx);
        // The project keeps showing the same tab.
        if let Some(id) = self.recent_tab.remove(&None) {
            self.recent_tab.insert(Some(gid.clone()), id);
        }
        self.after_group_change(cx);
        gid
    }

    fn rename_project(&mut self, project: Option<String>, cx: &mut Context<Self>) {
        let gid = project.unwrap_or_else(|| self.adopt_loose(cx));
        // After the menu has closed, so it does not take focus back from the text field.
        self.later(cx, move |this, window, cx| this.start_rename_group(&gid, window, cx));
    }

    fn color_project(&mut self, project: Option<String>, color: Option<String>, cx: &mut Context<Self>) {
        let gid = project.unwrap_or_else(|| self.adopt_loose(cx));
        self.set_group_color(&gid, color, cx);
    }

    fn select_project(&mut self, project: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ix) = self.project_tab(&project, cx) {
            self.activate(ix, window, cx);
            return;
        }
        match self.owner_of(&project) {
            // With no terminal of its own, it shows its workspace, with the branch button on this folder.
            Owner::Workspace(sid) => {
                if let Some(folder) = project.filter(|g| *g != sid) {
                    self.recent_folder.insert(sid.clone(), folder);
                }
                self.select_workspace(&sid, window, cx);
            }
            owner if self.exists(&owner, cx) => self.show_empty(owner, window, cx),
            _ => {}
        }
    }

    /// Show what a row of the project list stands for: a project, or a section's workspace.
    fn select_target(&mut self, target: &Target, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_settings(cx);
        match target {
            Target::Project(project) => self.select_project(project.clone(), window, cx),
            Target::Section(sid) => self.select_workspace(sid, window, cx),
            Target::Task(id) => self.select_task(id, window, cx),
            Target::Term(_) | Target::Pane(_) | Target::End => {}
        }
    }

    // ---------- workspaces: sections whose projects share one pane ----------

    fn section_name(&self, sid: &str) -> Option<String> {
        self.ws.sections.iter().find(|s| s.id == sid).map(|s| s.name.clone())
    }

    /// Positions of the terminals an owner shows as tabs: a project's, or every terminal of a
    /// workspace's projects.
    fn owner_members(&self, owner: &Owner, cx: &App) -> Vec<usize> {
        match owner {
            Owner::Project(group) => self.project_members(group, cx),
            Owner::Workspace(sid) => self.section_members(sid, cx),
        }
    }

    fn owner_name(&self, owner: &Owner, cx: &App) -> String {
        match owner {
            Owner::Project(group) => self.project_name(group, cx),
            Owner::Workspace(sid) => self.section_name(sid).unwrap_or_default(),
        }
    }

    /// The colour an owner's row shows: a project's, or a workspace's.
    fn owner_color(&self, owner: &Owner) -> Option<&str> {
        match owner {
            Owner::Project(group) => self.color_of(group),
            Owner::Workspace(sid) => self.ws.sections.iter().find(|s| &s.id == sid).and_then(|s| s.color.as_deref()),
        }
    }

    /// The folder and branch an owner's row shows: those of the terminal it shows, or with none the folder a
    /// project keeps, or the one a workspace's file is in.
    fn owner_place(&self, owner: &Owner, cx: &App) -> Option<(PathBuf, Option<String>)> {
        let sid = match owner {
            Owner::Project(group) => return self.project_place(group, cx),
            Owner::Workspace(sid) => sid,
        };
        if let Some(i) = self.workspace_tab(sid, cx) {
            let info = &self.terminals[i].read(cx).info;
            return Some((info.cwd.clone(), info.branch.clone()));
        }
        let file = self.ws.sections.iter().find(|s| &s.id == sid)?.file.as_ref()?;
        Some((file.parent().unwrap_or(file).to_path_buf(), None))
    }

    /// The text field in an owner's row while it is being renamed.
    fn owner_rename(&self, owner: &Owner) -> Option<&Entity<InputState>> {
        match (&self.rename, owner) {
            (Some(Rename::Group(id, input)), Owner::Project(Some(gid))) if id == gid => Some(input),
            (Some(Rename::Section(id, input)), Owner::Workspace(sid)) if id == sid => Some(input),
            _ => None,
        }
    }

    /// A click on an owner's row shows it, and a second one renames it.
    fn click_owner(&mut self, owner: &Owner, clicks: usize, window: &mut Window, cx: &mut Context<Self>) {
        // On top, the projects stay in sight over the Settings page.
        self.leave_settings(cx);
        match owner {
            Owner::Project(Some(gid)) if clicks >= 2 => self.start_rename_group(gid, window, cx),
            Owner::Workspace(sid) if clicks >= 2 => self.start_rename_section(sid, window, cx),
            Owner::Project(project) => self.select_project(project.clone(), window, cx),
            Owner::Workspace(sid) => self.select_workspace(sid, window, cx),
        }
    }

    /// The terminals on screen as tabs: the shown project's, or its workspace's; in Focus Mode the shown
    /// task's. ⌥⌘1…⌥⌘9 and ⇧⌘[ / ⇧⌘] move through the tabs they make (`tabs`).
    fn shown_members(&self, cx: &App) -> Vec<usize> {
        if self.ws.focus.on {
            return self.ws.focus.shown_task().map(|t| self.task_members(t, cx)).unwrap_or_default();
        }
        self.shown_project(cx).map(|p| self.owner_members(&self.owner_of(&p), cx)).unwrap_or_default()
    }

    /// The terminal a workspace shows: the one last shown in it, else its first.
    fn workspace_tab(&self, sid: &str, cx: &App) -> Option<usize> {
        let members = self.section_members(sid, cx);
        let recent = self.recent_ws.get(sid).and_then(|id| self.term_ix(id, cx)).filter(|ix| members.contains(ix));
        recent.or(members.first().copied())
    }

    fn select_workspace(&mut self, sid: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_settings(cx);
        let owner = Owner::Workspace(sid.to_string());
        if let Some(ix) = self.workspace_tab(sid, cx) {
            self.activate(ix, window, cx);
        } else if self.exists(&owner, cx) {
            self.show_empty(owner, window, cx);
        }
    }

    /// The section shown as a workspace, if one is.
    fn shown_workspace(&self, cx: &App) -> Option<String> {
        match self.shown_project(cx).map(|p| self.owner_of(&p)) {
            Some(Owner::Workspace(sid)) => Some(sid),
            _ => None,
        }
    }

    /// The project is a workspace's own terminals, which are in none of its folders.
    fn is_own(&self, project: &Option<String>) -> bool {
        self.group(project).is_some_and(Group::is_own)
    }

    /// The projects of a workspace's folders, in its file's order.
    fn folders_of<'a>(&'a self, sid: &'a str) -> impl Iterator<Item = &'a Group> {
        self.ws.groups.iter().filter(move |g| g.section.as_deref() == Some(sid) && !g.is_own())
    }

    /// The group for a terminal of the workspace itself, made for its first and placed before its folders.
    fn own_group(&mut self, sid: &str, folder: &std::path::Path) -> Option<String> {
        let id = Some(sid.to_string());
        if !self.is_own(&id) {
            let at = self.ws.groups.iter().position(|g| g.section == id)?;
            let group =
                Group { id: sid.to_string(), name: self.section_name(sid)?, color: None, section: id.clone(), folder: folder.to_path_buf(), root: None };
            self.ws.groups.insert(at, group);
            self.ws.loose_at += (at < self.ws.loose_at) as usize;
        }
        id
    }

    /// A new terminal in a workspace. As in VS Code it starts where the workspace's file says
    /// (`terminal.integrated.cwd`), and with nothing said there, in the folder picked from a list of the
    /// workspace's. With one folder there is nothing to pick: it is that project's next terminal.
    fn new_terminal_in_workspace(&mut self, sid: &str, window: &mut Window, cx: &mut Context<Self>) {
        let start = self.ws.sections.iter().find(|s| s.id == sid).and_then(|s| s.terminals.folder.clone());
        let Some(dir) = start else {
            let folders: Vec<String> = self.folders_of(sid).map(|g| g.id.clone()).collect();
            match folders.as_slice() {
                [only] => self.new_terminal_in_group(only, cx),
                _ => self.ask_folder(sid, window, cx),
            }
            return;
        };
        let project = self.group_at(sid, &dir);
        let on = self.group_folder(&project).filter(|_| !self.is_own(&project));
        let at = self.project_end(&project, cx);
        self.add_terminal(dir, on.map(OpenOn::from), project, at, cx);
    }

    /// The project for a terminal of a workspace in `dir`: that of the folder `dir` is in, else the workspace's own.
    fn group_at(&mut self, sid: &str, dir: &std::path::Path) -> Option<String> {
        let folder = self.folder_at(sid, dir).map(|g| g.id.clone());
        folder.or_else(|| self.own_group(sid, dir))
    }

    /// Ask which of a workspace's folders a new terminal starts in; Enter picks the one the panels are on.
    fn ask_folder(&mut self, sid: &str, window: &mut Window, cx: &mut Context<Self>) {
        let home = paths::home();
        let place = |g: &Group| Place { project: g.id.clone(), name: g.name.clone(), folder: paths::tildify(&g.folder, &home) };
        let places: Vec<Place> = self.folders_of(sid).map(place).collect();
        let on = self.folder_project(cx).flatten();
        let current = places.iter().position(|p| Some(&p.project) == on.as_ref()).unwrap_or(0);
        let view = cx.new(|cx| Palette::folder(places, current, window, cx));
        self.show_palette(view, window, cx);
    }

    /// A new terminal at the top of one of a workspace's folders, whatever folder its others have gone to.
    fn new_terminal_in_folder(&mut self, gid: String, cx: &mut Context<Self>) {
        let project = Some(gid);
        let Some(folder) = self.group_folder(&project) else { return };
        let at = self.project_end(&project, cx);
        self.add_terminal(folder.clone(), Some(folder.into()), project, at, cx);
    }

    /// From a workspace's menu: show it, with a new terminal.
    fn show_with_new_terminal(&mut self, sid: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.select_workspace(sid, window, cx);
        self.new_terminal_in_workspace(sid, window, cx);
    }

    /// A folder as a new project, with one terminal in it, at the end of the list. One kept with no
    /// terminal gets its terminal back instead.
    fn add_project(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        if let Some(gid) = self.empty_project_at(&dir) {
            self.new_terminal_in_project(Some(gid), cx);
            return;
        }
        let gid = self.create_group(paths::file_name(&dir), dir.clone());
        self.add_terminal(dir, None, Some(gid), self.terminals.len(), cx);
    }

    /// Open a VS Code workspace file as a workspace at the end of the list, with its first terminal (see
    /// `new_terminal_in_workspace`); or show the one it already is. A file that isn't one opens as text, with why.
    pub fn open_code_workspace(&mut self, file: &std::path::Path, window: &mut Window, cx: &mut Context<Self>) {
        if self.show_code_workspace(file, window, cx) {
            return;
        }
        let file = file.to_path_buf();
        let here: Vec<PathBuf> = self.ws.sections.iter().filter_map(|s| s.file.clone()).collect();
        // Not on this thread, which every terminal waits for: the folders may be on a slow drive.
        let read = cx.background_spawn({
            let file = file.clone();
            async move { (codeworkspace::same_file(&file, &here), codeworkspace::modified(&file), codeworkspace::read(&file)) }
        });
        cx.spawn_in(window, async move |this, cx| {
            let (known, written, found) = read.await;
            let _ = this.update_in(cx, |this, window, cx| match found {
                // Open under another spelling of its path; or dropped twice, and added meanwhile.
                Ok(_) if this.show_code_workspace(known.as_ref().unwrap_or(&file), window, cx) => {}
                Ok(cw) => {
                    let sid = codeworkspace::add_to(&mut this.ws, &file, &cw);
                    this.file_seen.insert(sid.clone(), FileSeen { written, missing: cw.missing.clone() });
                    let folders: Vec<String> = this.ws.groups.iter().filter(|g| g.section.as_ref() == Some(&sid)).map(|g| g.id.clone()).collect();
                    this.idle.extend(folders);
                    this.show_with_new_terminal(&sid, window, cx);
                    if let Some(text) = codeworkspace::missing_text(&file, &cw) {
                        this.show_notice(text, true, cx);
                    }
                }
                Err(problem) => {
                    this.open_file(file, None, cx);
                    this.show_notice(problem, true, cx);
                }
            });
        })
        .detach();
    }

    /// Show the workspace of a window just made for `file`, with its first terminal.
    pub fn start_code_workspace(&mut self, file: &std::path::Path, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(sid) = self.ws.sections.iter().find(|s| s.file.as_deref() == Some(file)).map(|s| s.id.clone()) {
            self.show_with_new_terminal(&sid, window, cx);
        }
    }

    /// Show the workspace `file` is open as in this window, if it is.
    pub fn show_code_workspace(&mut self, file: &std::path::Path, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(sid) = self.ws.sections.iter().find(|s| s.file.as_deref() == Some(file)).map(|s| s.id.clone()) else { return false };
        self.select_workspace(&sid, window, cx);
        // Already on screen, it was not read again by being shown.
        self.reload_code_workspace(&sid, cx);
        true
    }

    /// The shown workspace's file may have changed since it was read.
    fn reload_shown(&mut self, cx: &mut Context<Self>) {
        if let Owner::Workspace(sid) = &self.shown {
            self.reload_code_workspace(&sid.clone(), cx);
        }
    }

    /// Read a workspace's file again if it may say something else now (see `FileSeen`), and match its
    /// projects to it. One that can't be read leaves the workspace as it is, and is told once.
    fn reload_code_workspace(&mut self, sid: &str, cx: &mut Context<Self>) {
        let Some(file) = self.ws.sections.iter().find(|s| s.id == sid).and_then(|s| s.file.clone()) else { return };
        let (sid, seen) = (sid.to_string(), self.file_seen.get(sid).cloned());
        let read = cx.background_spawn(async move {
            let written = codeworkspace::modified(&file);
            let same = seen.is_some_and(|s| s.written == written && s.missing.is_empty());
            (!same).then(|| (written, codeworkspace::read(&file), file))
        });
        cx.spawn(async move |this, cx| {
            let Some((written, found, file)) = read.await else { return };
            let _ = this.update(cx, |this, cx| {
                // Closed while its file was read.
                if !this.ws.sections.iter().any(|s| s.id == sid && s.file.as_ref() == Some(&file)) {
                    return;
                }
                let missing = found.as_ref().map(|cw| cw.missing.clone()).unwrap_or_default();
                let now = FileSeen { written, missing };
                let before = this.file_seen.insert(sid.clone(), now.clone());
                match found {
                    Ok(cw) => {
                        this.follow_file(&sid, &cw, cx);
                        // As its window opens, a folder that isn't there is no news: its row is still in the list.
                        let news = before.is_some_and(|b| b.missing != now.missing);
                        if let Some(text) = codeworkspace::missing_text(&file, &cw).filter(|_| news) {
                            this.show_notice(text, true, cx);
                        }
                    }
                    // Read twice at once (the window came forward as it was shown), the first has told it.
                    Err(problem) if before.as_ref() != Some(&now) => this.show_notice(problem, true, cx),
                    Err(_) => {}
                }
            });
        })
        .detach();
    }

    /// Make a workspace's projects the folders its file lists now.
    fn follow_file(&mut self, sid: &str, cw: &CodeWorkspace, cx: &mut Context<Self>) {
        let live: HashSet<String> = self.terminals.iter().filter_map(|t| t.read(cx).state.group.clone()).collect();
        if !codeworkspace::sync(&mut self.ws, sid, cw, &live) {
            return;
        }
        self.idle = self.ws.groups.iter().map(|g| g.id.clone()).filter(|g| !live.contains(g)).collect();
        // The terminals follow: the file has the say over the order of its folders.
        let order = self.saved_order();
        self.set_project_order(&order, cx);
        self.after_group_change(cx);
    }

    /// Shows the project `dir` is open as, or adds it as one. The tab a project shows comes first, so
    /// that a project already on screen stays on its tab.
    fn show_folder(&mut self, dir: &std::path::Path, window: &mut Window, cx: &mut Context<Self>) {
        match self.folder_tab(dir, cx) {
            Some(ix) => {
                self.leave_settings(cx);
                self.activate(ix, window, cx);
            }
            None => match self.empty_project_at(dir) {
                Some(gid) => self.select_target(&Target::Project(Some(gid)), window, cx),
                None => self.add_project(dir.to_path_buf(), cx),
            },
        }
    }

    /// The terminal that shows `dir`, if a project is open on it.
    fn folder_tab(&self, dir: &std::path::Path, cx: &App) -> Option<usize> {
        let mut tabs = self.projects(cx).into_iter().filter_map(|p| self.project_tab(&p, cx)).chain(0..self.terminals.len());
        // In a repository's subfolder a terminal's root is the repository, and `project` is the folder.
        tabs.find(|&ix| {
            self.terminals.get(ix).is_some_and(|t| {
                let t = t.read(cx);
                t.state.project == dir || t.root() == dir
            })
        })
    }

    fn select_nth(&mut self, n: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_settings(cx);
        if let Some(ix) = self.tabs(cx).get(n).and_then(|tab| self.tab_shows(tab, cx)) {
            self.activate(ix, window, cx);
        }
    }

    /// The projects in order, a workspace as one: what ⌘1…⌘9 pick and the collapsed list shows. In Focus
    /// Mode, the tasks.
    fn rail_entries(&self, cx: &App) -> Vec<RailEntry> {
        if self.ws.focus.on {
            return self.task_entries(cx);
        }
        let mut seen = HashSet::new();
        let shown = self.shown_project(cx).map(|p| self.owner_of(&p));
        self.projects(cx)
            .into_iter()
            .filter_map(|group| {
                let owner = self.owner_of(&group);
                let active = shown.as_ref() == Some(&owner);
                if let Owner::Workspace(sid) = owner {
                    if !seen.insert(sid.clone()) {
                        return None;
                    }
                    let members = self.section_members(&sid, cx);
                    return Some(RailEntry {
                        name: self.section_name(&sid).unwrap_or_default(),
                        color: self.color_of(&group).and_then(theme::tab_color),
                        active,
                        count: members.len(),
                        tally: self.tally(&members, cx),
                        target: Target::Section(sid),
                    });
                }
                let members = self.project_members(&group, cx);
                Some(RailEntry {
                    name: self.project_name(&group, cx),
                    color: self.color_of(&group).and_then(theme::tab_color),
                    active,
                    count: members.len(),
                    tally: self.tally(&members, cx),
                    target: Target::Project(group),
                })
            })
            .collect()
    }

    /// Collapse the list on the left to its squares, or expand it again. Saved with the workspace.
    /// With the projects on top there is no list on the left to collapse.
    fn toggle_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.projects_on_top(cx) {
            return;
        }
        let collapsed = !self.ws.layout.rail_collapsed;
        self.ws.layout.rail_collapsed = collapsed;
        if collapsed {
            // A name being edited in the list goes with it, and the keyboard goes to the terminal.
            if !matches!(self.rename, Some(Rename::Workspace(..)) | None) {
                self.rename = None;
            }
            self.rail_drop = None;
            self.focus_active(window, cx);
        }
        self.save(cx);
        cx.notify();
    }

    /// ⌘1…⌘9: the nth project in the list, at the tab it showed last.
    fn select_project_nth(&mut self, n: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_settings(cx);
        if let Some(entry) = self.rail_entries(cx).get(n) {
            self.select_target(&entry.target, window, cx);
        }
    }

    /// The project after the shown one in the list, or before it, round from one end to the other.
    fn cycle_project(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let entries = self.rail_entries(cx);
        let at = entries.iter().position(|e| e.active).unwrap_or(0) as isize;
        if !entries.is_empty() {
            self.select_project_nth((at + step).rem_euclid(entries.len() as isize) as usize, window, cx);
        }
    }

    // ---------- the command palette and quick open ----------

    fn open_palette(&mut self, mode: PaletteMode, window: &mut Window, cx: &mut Context<Self>) {
        // ⇧⌘P again (or ⌘P in quick open) closes it, as in other editors.
        if self.palette.as_ref().is_some_and(|p| p.view.read(cx).mode() == mode) {
            self.close_palette(window, cx);
            return;
        }
        let view = match mode {
            PaletteMode::Commands => {
                let rendered = self.pane.editor.read(cx).is_rendered().filter(|_| !self.settings_open);
                cx.new(|cx| Palette::commands(rendered, window, cx))
            }
            PaletteMode::Open => {
                let (folders, terminals) = (self.palette_folders(cx), self.palette_terminals(cx));
                cx.new(|cx| Palette::open(folders, terminals, window, cx))
            }
            // Only asked for a workspace's new terminal (see `ask_folder`), and for text to format.
            PaletteMode::Folder | PaletteMode::Format => return,
        };
        self.show_palette(view, window, cx);
    }

    /// Where quick open looks for files: the project's folder, or each of a workspace's, named.
    fn palette_folders(&self, cx: &App) -> Vec<(String, PathBuf)> {
        if let Some(PaneRoots { folders, workspace: Some(names), .. }) = self.pane_roots(cx) {
            return folders.into_iter().map(|(folder, _)| (names.of(&folder), folder)).collect();
        }
        let root = match self.active.and_then(|i| self.terminals.get(i)) {
            Some(t) => t.read(cx).root(),
            None => self.current_dir(cx),
        };
        vec![(String::new(), root)]
    }

    fn palette_terminals(&self, cx: &App) -> Vec<TerminalEntry> {
        let home = paths::home();
        self.terminals
            .iter()
            // In Focus Mode, the tasks' own.
            .filter(|t| !self.ws.focus.on || self.ws.focus.tasks.iter().any(|task| in_task(task, &t.read(cx).state)))
            .map(|t| {
                let t = t.read(cx);
                TerminalEntry { id: t.state.id.clone(), name: t.display_name(), folder: paths::abbreviate(&t.info.cwd, &home, 3) }
            })
            .collect()
    }

    /// Put a palette on screen, in place of the one there is, with the keyboard in it.
    fn show_palette(&mut self, view: Entity<Palette>, window: &mut Window, cx: &mut Context<Self>) {
        let prev_focus = match self.palette.take() {
            Some(open) => open.prev_focus,
            None => window.focused(cx),
        };
        let sub = cx.subscribe_in(&view, window, |this, palette, e: &PaletteEvent, window, cx| {
            // A palette replaced by another (the palette's "Go to file…") may still report closing.
            if this.palette.as_ref().is_none_or(|p| &p.view != palette) {
                return;
            }
            match e {
                PaletteEvent::Close => this.close_palette(window, cx),
                PaletteEvent::OpenFile(path) => this.open_file(path.clone(), None, cx),
                PaletteEvent::NewTerminal(gid) => this.new_terminal_in_folder(gid.clone(), cx),
                PaletteEvent::Format(source, format) => this.format_source(source.clone(), Some(format), window, cx),
                PaletteEvent::Terminal(id) => {
                    if let Some(ix) = this.term_ix(id, cx) {
                        this.leave_settings(cx);
                        this.activate(ix, window, cx);
                    }
                }
            }
        });
        view.update(cx, |p, cx| p.focus_query(window, cx));
        self.palette = Some(OpenPalette { view, prev_focus, _sub: sub });
        cx.notify();
    }

    fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = self.palette.take() else { return };
        // Back to where the keyboard was, unless what was picked moved it (to a terminal, say).
        if open.view.read(cx).has_focus(window, cx)
            && let Some(prev) = open.prev_focus
        {
            window.focus(&prev, cx);
        }
        cx.notify();
    }

    // ---------- formatting ----------

    /// Runs the formatter for the open file's type on its text, which stays unsaved until ⌘S. Asks what to format it
    /// as when the type doesn't say, and when only a part is selected, which may be something else.
    fn format_document(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(source) = self.pane.editor.read(cx).to_format(cx) else {
            self.show_notice("Open a text file to format it.", true, cx);
            return;
        };
        if source.part.is_none() && source.text.trim().is_empty() {
            self.show_notice(format!("{} is empty, so there is nothing to format.", source.what), false, cx);
        } else if source.part.is_some() || format::tools_for(&source.file).is_empty() {
            let view = cx.new(|cx| Palette::format(source, window, cx));
            self.show_palette(view, window, cx);
        } else {
            self.format_source(Rc::new(source), None, window, cx);
        }
    }

    /// Formats `source` as the format picked for it, or else as its file's type.
    fn format_source(&mut self, source: Rc<Source>, picked: Option<&'static Format>, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self.pane.editor.clone();
        let task = cx.background_spawn({
            let file = picked.map(|f| f.path_for(&source.file)).unwrap_or_else(|| source.file.clone());
            let (what, text, part) = (source.what.clone(), source.text.clone(), source.part.clone());
            async move {
                match part {
                    Some(part) => format::format_part(&file, &what, &text, part),
                    None => format::format(&file, &what, &text),
                }
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let (formatted, tool) = match result {
                    Ok(done) => done,
                    Err(e) => return this.show_notice(e, true, cx),
                };
                let (what, opening) = (&source.what, format::opening(&source.what));
                let old = source.part.clone().and_then(|part| source.text.get(part)).unwrap_or(&source.text);
                // Only if it is still the text in front, unchanged since formatting began.
                if !editor.read(cx).shows(&source, cx) {
                    return this.show_notice(format!("{opening} changed while it was being formatted. Format it again."), true, cx);
                }
                let (done, how) = picked.map(|f| (f.name, format!("as {}", f.name))).unwrap_or((tool, format!("with {tool}")));
                if formatted == old {
                    return this.show_notice(format!("{opening} is already formatted ({done})."), false, cx);
                }
                editor.update(cx, |ed, cx| ed.put_formatted(&source, formatted, window, cx));
                let save = bindings::shortcut("saveFile", cx).map(|keys| format!(" Save it with {keys}.")).unwrap_or_default();
                this.show_notice(format!("Formatted {what} {how}.{save}"), false, cx);
            });
        })
        .detach();
    }

    /// A message at the bottom of the window for a few seconds (an error for longer); a click closes it.
    pub fn show_notice(&mut self, text: impl Into<String>, error: bool, cx: &mut Context<Self>) {
        self.notice_seq += 1;
        let seq = self.notice_seq;
        self.notice = Some(Notice { text: text.into(), error });
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(if error { 10 } else { 4 })).await;
            let _ = this.update(cx, |this, cx| {
                if this.notice_seq == seq {
                    this.notice = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn render_notice(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let n = self.notice.as_ref()?;
        let tint = if n.error { theme::RED } else { theme::GREEN };
        Some(
            div()
                .id("notice")
                .max_w(px(460.))
                .flex()
                .gap(px(9.))
                .px(px(12.))
                .py(px(10.))
                .rounded(px(8.))
                .border_1()
                .border_color(theme::ca(tint, 0.45))
                .bg(c(theme::RAISED))
                .shadow_lg()
                .text_size(px(12.5))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.notice = None;
                    cx.notify();
                }))
                .child(div().pt(px(1.)).child(ui::icon(if n.error { "icons/circle-alert.svg" } else { "icons/circle-check.svg" }, 15.).text_color(c(tint))))
                .child(div().flex_1().min_w_0().text_color(c(theme::TEXT)).child(n.text.clone()))
                .into_any_element(),
        )
    }

    /// The update card where no full list on the left holds it: the projects are on top, or collapsed to squares.
    fn render_update(&self, cx: &App) -> Option<Div> {
        if self.settings_open || !(self.projects_on_top(cx) || self.ws.layout.rail_collapsed) {
            return None;
        }
        let card = crate::update::banner(cx)?;
        Some(div().w(px(240.)).rounded(px(8.)).bg(c(theme::RAISED)).shadow_lg().occlude().child(card))
    }

    // ---------- sections: headings that hold projects and workspaces in the project list ----------

    /// The section a project is filed under, or the workspace it is a folder of.
    fn section_of(&self, project: &Option<String>) -> Option<String> {
        let group = project.as_ref().and_then(|g| self.ws.groups.iter().find(|x| &x.id == g));
        group.and_then(|g| g.section.clone())
    }

    /// The project is a folder of a workspace.
    fn in_workspace(&self, project: &Option<String>) -> bool {
        self.section_of(project).is_some_and(|s| self.ws.is_workspace(&s))
    }

    /// The section a row of the list is under.
    fn heading_of(&self, owner: &Owner) -> Option<String> {
        match owner {
            Owner::Project(p) => self.section_of(p),
            Owner::Workspace(sid) => self.ws.heading_of(sid).map(String::from),
        }
    }

    /// The project is in the section `sid`, also as a folder of a workspace filed under it.
    fn is_within(&self, project: &Option<String>, sid: &str) -> bool {
        self.section_of(project).is_some_and(|s| s == sid || self.ws.heading_of(&s) == Some(sid))
    }

    /// Sections and workspaces in list order, a section before what it holds.
    fn sections(&self, cx: &App) -> Vec<Section> {
        let mut ids: Vec<String> = vec![];
        for owner in self.entries(cx) {
            let workspace = if let Owner::Workspace(sid) = &owner { Some(sid.clone()) } else { None };
            for sid in self.heading_of(&owner).into_iter().chain(workspace) {
                if !ids.contains(&sid) {
                    ids.push(sid);
                }
            }
        }
        ids.iter().filter_map(|id| self.ws.sections.iter().find(|s| &s.id == id).cloned()).collect()
    }

    /// Positions of the terminals of every project in a section.
    fn section_members(&self, sid: &str, cx: &App) -> Vec<usize> {
        (0..self.terminals.len()).filter(|&i| self.is_within(&self.terminals[i].read(cx).state.group, sid)).collect()
    }

    /// A section holds groups and workspaces: the terminals in no group become one first.
    fn as_group(&mut self, entry: Owner, cx: &mut Context<Self>) -> Owner {
        match entry {
            Owner::Project(None) => Owner::Project(Some(self.adopt_loose(cx))),
            entry => entry,
        }
    }

    /// File a project or a workspace under a section, or under none.
    fn file_entry(&mut self, entry: &Owner, sid: Option<String>) {
        let section = match entry {
            Owner::Project(p) => self.ws.groups.iter_mut().find(|g| Some(&g.id) == p.as_ref()).map(|g| &mut g.section),
            Owner::Workspace(w) => self.ws.sections.iter_mut().find(|s| &s.id == w).map(|s| &mut s.section),
        };
        if let Some(section) = section {
            *section = sid;
        }
    }

    /// Put a project or a workspace beside what `target` shows, under the section `sid` or under none.
    fn place_entry(&mut self, entry: Owner, sid: Option<String>, target: &Target, side: Side, cx: &mut Context<Self>) {
        let entry = if sid.is_some() { self.as_group(entry, cx) } else { entry };
        let moving = match &entry {
            Owner::Project(p) => vec![p.clone()],
            Owner::Workspace(w) => self.projects_within(w, cx),
        };
        // Filed before it is moved, it would bring a section further down up to where it was.
        self.move_projects(&moving, target, side, cx);
        self.file_entry(&entry, sid);
    }

    /// The projects of a section or a workspace, in list order.
    fn projects_within(&self, sid: &str, cx: &App) -> Vec<Option<String>> {
        self.projects(cx).into_iter().filter(|p| self.is_within(p, sid)).collect()
    }

    /// Start a section with this project or workspace in it, and let you name it.
    fn move_to_new_section(&mut self, entry: Owner, cx: &mut Context<Self>) {
        // Before there is a section: making a group drops those with nothing in them.
        let entry = self.as_group(entry, cx);
        let sid = new_id();
        self.ws.sections.push(Section {
            id: sid.clone(),
            name: "New section".into(),
            color: None,
            collapsed: false,
            file: None,
            terminals: Default::default(),
            section: None,
        });
        self.file_entry(&entry, Some(sid.clone()));
        self.after_group_change(cx);
        self.later(cx, move |this, window, cx| this.start_rename_section(&sid, window, cx));
    }

    /// File a project or a workspace under a section, at its end; or under none, just after the section it leaves.
    fn move_to_section(&mut self, entry: Owner, sid: Option<String>, cx: &mut Context<Self>) {
        if let Some(beside) = sid.clone().or_else(|| self.heading_of(&entry)) {
            self.place_entry(entry, sid, &Target::Section(beside), Side::After, cx);
        }
        self.after_group_change(cx);
    }

    /// Remove the section; its projects and workspaces stay where they are.
    fn remove_section(&mut self, sid: &str, cx: &mut Context<Self>) {
        let inside = self.ws.groups.iter_mut().map(|g| &mut g.section).chain(self.ws.sections.iter_mut().map(|s| &mut s.section));
        for section in inside.filter(|s| s.as_deref() == Some(sid)) {
            *section = None;
        }
        self.after_group_change(cx);
    }

    fn toggle_section(&mut self, sid: &str, cx: &mut Context<Self>) {
        if let Some(s) = self.ws.sections.iter_mut().find(|s| s.id == sid) {
            s.collapsed = !s.collapsed;
        }
        self.save(cx);
        cx.notify();
    }

    fn start_rename_section(&mut self, sid: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.ws.sections.iter().find(|s| s.id == sid).map(|s| s.name.clone()) else { return };
        let input = self.rename_input(name, window, cx);
        self.rename = Some(Rename::Section(sid.to_string(), input));
        cx.notify();
    }

    // ---------- dragging in the project list and the tab bar ----------

    /// Whether `dragged` can be dropped on `target`, and where: `frac` is how far along the row
    /// (down a row on the left, across a tab or a project on top) the pointer is.
    fn drop_side(&self, dragged: &Dragged, target: &Target, frac: f32, cx: &App) -> Option<Side> {
        let half = if frac < 0.5 { Side::Before } else { Side::After };
        let group_of = |id: &str| self.term_ix(id, cx).and_then(|i| self.terminals[i].read(cx).state.group.clone());
        let is_workspace = |s: &str| self.ws.is_workspace(s);
        match (dragged, target) {
            (_, Target::End) => Some(Side::After),
            (Dragged::Section(s), Target::Section(t)) if s == t => None,
            // A project or a workspace next to another (joining its section) or into a section. Nothing goes
            // into a workspace, whose folders are its file's.
            (Dragged::Project(p), Target::Project(q)) => (p != q).then_some(half),
            (Dragged::Project(_), Target::Section(t)) => Some(if is_workspace(t) { half } else { Side::Into }),
            (Dragged::Section(s), Target::Section(t)) if is_workspace(s) => Some(if is_workspace(t) { half } else { Side::Into }),
            (Dragged::Section(s), Target::Project(_)) if is_workspace(s) => Some(half),
            // A section next to another, or next to a project or a workspace in no section.
            (Dragged::Section(_), Target::Section(t)) => self.ws.heading_of(t).is_none().then_some(half),
            (Dragged::Section(_), Target::Project(q)) => self.section_of(q).is_none().then_some(half),
            // A tab next to another, into the shown tab, or into another project.
            (Dragged::Term(id), Target::Term(t)) => (id != t).then_some(half),
            (Dragged::Term(id), Target::Pane(t)) => (!self.tab_ids(id).contains(t)).then_some(half),
            (Dragged::Term(id) | Dragged::Pane(id), Target::Project(q)) => (group_of(id) != *q).then_some(Side::Into),
            (Dragged::Term(id) | Dragged::Pane(id), Target::Section(s)) => {
                (self.ws.is_workspace(s) && self.section_of(&group_of(id)).as_ref() != Some(s)).then_some(Side::Into)
            }
            // One of a tab's terminals out of it, also next to the tab itself, or to another place in it.
            (Dragged::Pane(_), Target::Term(_)) => Some(half),
            (Dragged::Pane(id), Target::Pane(t)) => (id != t).then_some(half),
            _ => None,
        }
    }

    /// Where the dragged item would go among the rows of `bar`, with the pointer where `e` says. Past
    /// the last project is `Target::End`, and past the last tab is after it; on the gap between two rows
    /// the last answer stays.
    fn drop_at(&self, bar: Bar, e: &DragMoveEvent<Dragged>, cx: &App) -> DropAt {
        let (rows, scroll, kept, across) = match bar {
            Bar::Projects => (&self.rail_rows, &self.rail_scroll, &self.rail_drop, self.projects_on_top(cx)),
            Bar::Tabs => (&self.tab_rows, &self.tab_scroll, &self.tab_drop, true),
            Bar::Panes => (&self.pane_rows, &self.pane_scroll, &self.pane_drop, false),
        };
        let (dragged, pos) = (e.drag(cx), e.event.position);
        if !e.bounds.contains(&pos) {
            return None;
        }
        let off = scroll.offset();
        let along = |p: Point<Pixels>| f32::from(if across { p.x } else { p.y });
        let mut last_end = f32::MIN;
        for (i, target) in rows.iter().enumerate() {
            let Some(b) = scroll.bounds_for_item(i) else { continue };
            let (start, size) = (along(b.origin + off), f32::from(if across { b.size.width } else { b.size.height }));
            let at = along(pos);
            if at >= start && at < start + size {
                return self.drop_side(dragged, target, (at - start) / size.max(1.), cx).map(|side| (target.clone(), side));
            }
            last_end = last_end.max(start + size);
        }
        if along(pos) >= last_end {
            let last = if bar == Bar::Projects { Some(&Target::End) } else { rows.last() };
            return last.and_then(|target| self.drop_side(dragged, target, 1., cx).map(|side| (target.clone(), side)));
        }
        kept.clone()
    }

    /// The pointer moved while dragging: update the mark in `bar`.
    fn drag_over(&mut self, bar: Bar, e: &DragMoveEvent<Dragged>, cx: &mut Context<Self>) {
        let at = self.drop_at(bar, e, cx);
        let shown = match bar {
            Bar::Projects => &mut self.rail_drop,
            Bar::Tabs => &mut self.tab_drop,
            Bar::Panes => &mut self.pane_drop,
        };
        if at != *shown {
            *shown = at;
            cx.notify();
        }
    }

    /// Drop a dragged project, section or terminal where `at` says.
    fn drop_dragged(&mut self, dragged: Dragged, at: DropAt, cx: &mut Context<Self>) {
        let Some((target, side)) = at else { return };
        self.reorder(cx); // the positions below assume a tidy list
        // A project or a workspace joins the section of what it is put next to.
        let joins = match &target {
            Target::Project(q) => self.section_of(q),
            Target::Section(s) if side == Side::Into => Some(s.clone()),
            Target::Section(s) => self.ws.heading_of(s).map(String::from),
            Target::Term(_) | Target::Pane(_) | Target::Task(_) | Target::End => None,
        };
        match dragged {
            Dragged::Project(p) => self.place_entry(Owner::Project(p), joins, &target, side, cx),
            Dragged::Section(sid) if self.ws.is_workspace(&sid) => self.place_entry(Owner::Workspace(sid), joins, &target, side, cx),
            Dragged::Section(sid) => self.move_projects(&self.projects_within(&sid, cx), &target, side, cx),
            Dragged::Term(id) => self.drop_tab(self.tab_ids(&id), &target, side, cx),
            Dragged::Pane(id) => {
                let rest = self.tab_ids(&id).into_iter().find(|other| *other != id);
                match (&target, rest) {
                    // Next to the tab it was in, it stays in its project.
                    (Target::Term(t), Some(rest)) if self.tab_ids(&id).contains(t) => self.leave_tab(&id, &rest, side, cx),
                    // To another place in its tab.
                    (Target::Pane(_), _) => self.drop_tab(vec![id], &target, side, cx),
                    _ => {
                        splits::close(&mut self.ws.splits, &id);
                        self.drop_tab(vec![id.clone()], &target, side, cx);
                        if matches!(target, Target::Term(_)) {
                            self.show_later(id, cx);
                        }
                    }
                }
            }
        }
        self.after_group_change(cx);
    }

    /// Put projects (in list order) beside what `target` shows: before its first project or after its
    /// last, or at the end of the list.
    fn move_projects(&mut self, moving: &[Option<String>], target: &Target, side: Side, cx: &App) {
        let order = self.projects(cx);
        let places = |of: &dyn Fn(&Option<String>) -> bool| -> Vec<usize> { (0..order.len()).filter(|&i| of(&order[i])).collect() };
        let moved = places(&|p| moving.contains(p));
        let beside = places(&|p| {
            !moving.contains(p)
                && match target {
                    Target::Project(q) => p == q,
                    Target::Section(s) => self.is_within(p, s),
                    Target::Term(_) | Target::Pane(_) | Target::Task(_) | Target::End => false,
                }
        });
        let to = match side {
            Side::Before => beside.first().map(|&i| (i, false)),
            Side::After | Side::Into => beside.last().map(|&i| (i, true)),
        };
        if to.is_some() || *target == Target::End {
            let order: Vec<Option<String>> = arrange::move_to(order.len(), &moved, to).into_iter().map(|i| order[i].clone()).collect();
            self.set_project_order(&order, cx);
        }
    }

    /// Drop a tab, with its terminals `ids`, beside another tab, into the shown one, on a project or workspace, or past
    /// the end of the project list, where it becomes a project of its own.
    fn drop_tab(&mut self, ids: Vec<String>, target: &Target, side: Side, cx: &mut Context<Self>) {
        let moving: Vec<usize> = ids.iter().filter_map(|id| self.term_ix(id, cx)).collect();
        let Some(&first) = moving.first() else { return };
        let current = self.terminals[first].read(cx).state.group.clone();
        let group = match target {
            Target::Term(t) => self.term_ix(t, cx).and_then(|i| self.terminals[i].read(cx).state.group.clone()),
            Target::Project(q) => q.clone(),
            Target::Pane(at) => return self.join_tab(ids, at, side, cx),
            Target::Section(sid) if self.ws.is_workspace(sid) => {
                let root = self.terminals[first].read(cx).root();
                self.group_at(sid, &root)
            }
            // Tabs aren't dropped on headings or tasks (see `drop_side`).
            Target::Section(_) | Target::Task(_) => return,
            Target::End => {
                if current.is_some() && self.project_members(&current, cx).iter().all(|i| moving.contains(i)) && !self.in_workspace(&current) {
                    self.file_entry(&Owner::Project(current.clone()), None);
                    current.clone()
                } else {
                    let root = self.terminals[first].read(cx).root();
                    Some(self.create_group(paths::file_name(&root), root))
                }
            }
        };
        // Where it goes among the terminals, read before it changes project: a project with none keeps
        // its place in the list.
        let to = match (target, side) {
            (Target::Term(t), _) => self.tab_start(t, cx).map(|i| (i, side != Side::Before)),
            (Target::Project(_) | Target::Section(_), _) => self.joins_at(&group, cx),
            _ => None,
        };
        for &ix in &moving {
            let left = self.terminals[ix].read(cx).state.group.clone();
            if left != group {
                self.terminals[ix].update(cx, |t, _| t.state.group = group.clone());
                if self.active == Some(ix) {
                    self.recent_tab.insert(group.clone(), self.terminals[ix].read(cx).state.id.clone());
                }
            }
        }
        self.apply_order(arrange::move_to(self.terminals.len(), &moving, to));
        if *target == Target::End {
            self.move_projects(&[group], target, side, cx);
        }
    }

    // ---------- actions ----------

    fn on_new_project(&mut self, _: &NewProject, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions { files: true, directories: true, multiple: false, prompt: Some("Add project".into()) });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picked.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = this.update_in(cx, |this, window, cx| match path.is_dir() {
                    true => this.add_project(path, cx),
                    // A VS Code workspace file adds a workspace; any other opens in the editor.
                    false => this.open_dropped(&[path], window, cx),
                });
            }
        })
        .detach();
    }

    fn on_new_terminal(&mut self, _: &NewTerminal, window: &mut Window, cx: &mut Context<Self>) {
        if self.task_form.is_some() {
            return self.new_form_terminal(cx);
        }
        // In Focus Mode a terminal belongs to a task, so with none on screen there is one to add first.
        if self.ws.focus.on && self.ws.focus.shown.is_none() {
            return self.add_task(window, cx);
        }
        // In Focus Mode it is in the task's project, so there is nothing to ask.
        if let Some(sid) = self.shown_workspace(cx).filter(|_| !self.ws.focus.on) {
            self.leave_settings(cx);
            return self.new_terminal_in_workspace(&sid, window, cx);
        }
        // In the project's folder, not the one the active terminal's shell has moved to.
        let place = self.active.and_then(|ix| self.project_at(ix, cx));
        let dir = place.map_or_else(|| self.current_dir(cx), |p| p.folder);
        let group = self.shown_project(cx).flatten();
        self.new_terminal_in(dir, group, cx);
    }

    fn on_new_terminal_in_folder(&mut self, _: &NewTerminalInFolder, _: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("Open terminal".into()) });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picked.await
                && let Some(dir) = paths.into_iter().next()
            {
                let _ = this.update(cx, |this, cx| this.new_terminal_at(dir, cx));
            }
        })
        .detach();
    }

    fn on_close_tab(&mut self, _: &CloseTab, window: &mut Window, cx: &mut Context<Self>) {
        // ⌘W on the Settings page closes the page, not the terminal hidden behind it.
        if self.settings_open {
            self.close_settings(window, cx);
            return;
        }
        // Nor does it close one behind the card that adds a task.
        if self.task_form.is_some() {
            return self.close_form(window, cx);
        }
        let editor = self.pane.editor.clone();
        let editor_focused = editor.read(cx).contains_focus(window, cx);
        if editor_focused && !editor.read(cx).is_empty() {
            editor.update(cx, |ed, cx| ed.close_active(window, cx));
        } else if let Some(ix) = self.active {
            self.close_terminal(ix, window, cx);
        } else if !editor.read(cx).is_empty() {
            editor.update(cx, |ed, cx| ed.close_active(window, cx));
        } else if self.terminals.is_empty() {
            // Not while another project has terminals: this one only has nothing left to close.
            self.close_window(window, cx);
        }
    }

    fn on_close_window(&mut self, _: &CloseWindow, window: &mut Window, cx: &mut Context<Self>) {
        self.close_window(window, cx);
    }

    fn close_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.can_close(window, cx) {
            app::close_window(window.window_handle(), cx);
        }
    }

    /// Save state, and ask first when files have unsaved changes. Returns whether to close now.
    fn can_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.save_now(cx);
        let dirty = self.dirty_names(cx);
        if dirty.is_empty() {
            app::forget_window(window.window_handle(), cx);
            return true;
        }
        let message = if dirty.len() == 1 { format!("{} has unsaved changes.", dirty[0]) } else { format!("{} files have unsaved changes.", dirty.len()) };
        let answer =
            window.prompt(PromptLevel::Warning, &message, Some("Close the window anyway? Your changes will be lost."), &["Close without saving", "Cancel"], cx);
        let handle = window.window_handle();
        cx.spawn(async move |_, cx| {
            if answer.await == Ok(0) {
                cx.update(|cx| app::close_window(handle, cx));
            }
        })
        .detach();
        false
    }

    pub fn unsaved_count(&self, cx: &App) -> usize {
        self.dirty_names(cx).len()
    }

    /// Files with unsaved changes, in every project.
    fn dirty_names(&self, cx: &App) -> Vec<String> {
        self.panes().flat_map(|(_, pane)| pane.editor.read(cx).dirty_names()).collect()
    }

    /// Open a file from the `tern` command.
    pub fn open_path(&mut self, path: PathBuf, line: Option<u32>, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_settings(cx);
        let path = paths::resolve(std::path::Path::new("/"), &path.to_string_lossy(), &paths::home());
        if codeworkspace::is_file(&path) && path.is_file() {
            self.open_code_workspace(&path, window, cx);
            return;
        }
        self.pane.editor.update(cx, |ed, cx| ed.open(path, line.map(|l| (l, 1)), true, window, cx));
    }

    // ---------- the Settings page ----------

    /// Show the Settings page in place of the terminals (⌘, or the gear under the terminal list).
    pub fn open_settings_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let page = match &self.settings_page {
            Some(p) => p.clone(),
            None => {
                let page = cx.new(SettingsPage::new);
                self._subs.push(cx.subscribe_in(&page, window, |this, _, e: &SettingsEvent, window, cx| match e {
                    SettingsEvent::Close => this.close_settings(window, cx),
                    SettingsEvent::OpenFile(path) => {
                        let path = path.clone();
                        this.close_settings(window, cx);
                        this.pane.editor.update(cx, |ed, cx| ed.open(path, None, true, window, cx));
                    }
                }));
                self.settings_page = Some(page.clone());
                page
            }
        };
        let width = self.ws.layout.rail_width;
        page.update(cx, |p, _| p.nav_width = width);
        self.settings_open = true;
        self.pane.editor.update(cx, |ed, cx| ed.hide(window, cx));
        window.focus(&page.focus_handle(cx), cx);
        cx.notify();
    }

    /// Back to the terminals.
    pub fn show_settings_section(&mut self, section: crate::settings_page::Section, cx: &mut Context<Self>) {
        if let Some(page) = &self.settings_page {
            page.update(cx, |p, cx| p.set_section(section, cx));
        }
    }

    /// The programs running in this window's terminals.
    pub fn running_programs(&self, cx: &App) -> Vec<String> {
        self.terminals.iter().filter_map(|t| t.read(cx).info.process.clone()).collect()
    }

    fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.settings_open {
            return;
        }
        self.leave_settings(cx);
        self.focus_active(window, cx);
        cx.notify();
    }

    /// Something else wants the screen (a new terminal, a panel, a file): leave the Settings page.
    fn leave_settings(&mut self, cx: &mut Context<Self>) {
        if self.settings_open {
            self.settings_open = false;
            if let Some(page) = &self.settings_page {
                page.update(cx, |p, cx| p.stop_choosing(cx));
            }
            cx.notify();
        }
    }

    // ---------- test hooks (used by the control socket when TERN_TEST=1) ----------

    pub fn test_state(&self, cx: &App) -> serde_json::Value {
        let terminals: Vec<_> = self
            .terminals
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let t = t.read(cx);
                let (suggestions, suggested) = t.suggestions();
                serde_json::json!({
                    "id": t.state.id, "name": t.display_name(), "cwd": t.info.cwd, "project": t.root(), "branch": t.info.branch,
                    "color": t.state.color, "group": t.state.group,
                    "process": t.info.process, "status": format!("{:?}", t.status), "active": self.active == Some(i), "screen": t.screen_text(), "selection": t.selection_text(), "grid": t.grid_layout(), "link": t.link_text(), "lookingForLink": t.is_looking(),
                    "suggestions": suggestions, "suggested": suggested,
                    "agent": t.agent().map(|agent| agent.name()), "chat": t.chat().map(|chat| chat.read(cx).test_state(cx)),
                })
            })
            .collect();
        let editor = self.pane.editor.clone();
        let ed = editor.read(cx);
        // The active terminal's repository's panel.
        let git = self.pane.git.read(cx).test_panel(None, cx);
        let dots =
            |members: &[usize]| self.tally(members, cx).0.iter().filter(|(_, n)| *n > 0).map(|(s, n)| format!("{n} {s:?}")).collect::<Vec<_>>().join(", ");
        let mut state = serde_json::json!({
            "id": self.ws.id, "name": self.ws.name, "terminals": terminals,
            "groups": self.ws.groups.iter().map(|g| serde_json::json!({"id": g.id, "name": g.name, "color": g.color, "folder": g.folder})).collect::<Vec<_>>(),
            "projects": self.projects(cx).iter().map(|p| serde_json::json!({
                "group": p, "name": self.project_name(p, cx), "count": self.project_members(p, cx).len(),
                "dots": dots(&self.project_members(p, cx)),
                "hue": format!("#{:06x}", hue_rgb(self.color_of(p))),
                "active": self.shown_project(cx).as_ref() == Some(p),
                "section": self.section_of(p).and_then(|s| self.ws.sections.iter().find(|x| x.id == s)).map(|s| s.name.clone()),
            })).collect::<Vec<_>>(),
            "sections": self.sections(cx).iter().map(|s| serde_json::json!({"id": s.id, "name": s.name, "color": s.color, "collapsed": s.collapsed, "file": s.file, "section": s.section.as_ref().and_then(|h| self.section_name(h)), "dots": dots(&self.section_members(&s.id, cx))})).collect::<Vec<_>>(),
            // Rows of the project list and the tab bar's tabs where they were last drawn, for drags.
            "rail": self.test_rects(&self.rail_rows, &self.rail_scroll, cx),
            "tabRects": self.test_rects(&self.tab_rows, &self.tab_scroll, cx),
            "projectsOnTop": self.projects_on_top(cx),
            "tabBar": self.tabs(cx).iter().map(|tab| self.tab_label(tab, cx)).collect::<Vec<_>>(),
            "workspace": self.shown_workspace(cx).and_then(|sid| self.section_name(&sid)),
            "repos": self.pane.git.read(cx).test_state(cx),
            "renaming": match &self.rename {
                Some(Rename::Terminal(..)) => "terminal",
                Some(Rename::Split(..)) => "split",
                Some(Rename::Group(..)) => "group",
                Some(Rename::Section(..)) => "section",
                Some(Rename::Workspace(..)) => "workspace",
                Some(Rename::Task(..)) => "task",
                Some(Rename::TaskNote(..)) => "taskNote",
                None => "",
            },
            "panel": self.pane.panel, "gitCount": self.git_count, "panes": 1 + self.away.len(),
            "files": self.pane.explorer.read(cx).row_names(), "fileIcons": self.pane.explorer.read(cx).row_icons(), "selected": self.pane.explorer.read(cx).selected(), "createIn": self.pane.explorer.read(cx).create_dir(),
            "git": git.as_ref().map(|g| g.read(cx).file_names()).unwrap_or_default(),
            "gitRows": git.as_ref().map(|g| g.read(cx).test_rows()).unwrap_or_default(),
            "gitInfo": git.as_ref().map(|g| g.read(cx).test_info(cx)), "branch": self.branch.read(cx).test_state(),
            "tabs": ed.tab_names(), "activeText": ed.active_text(cx), "activeDirty": ed.active_dirty(), "activePatch": ed.active_patch(), "rendered": ed.test_rendered(cx), "activeCursor": ed.active_cursor(cx), "preview": ed.preview_file(),
            // The accent as last drawn (a window sets it as it starts drawing).
            "accent": format!("#{:06x}", theme::hex(theme::AMBER)),
            "settingsPage": if self.settings_open { self.settings_page.as_ref().map(|p| p.read(cx).section().key()) } else { None },
            "bindings": self.settings_page.as_ref().filter(|_| self.settings_open).and_then(|p| p.read(cx).test_bindings(cx)),
            "palette": self.palette.as_ref().map(|p| p.view.read(cx).test_state(cx)),
            "railCollapsed": self.ws.layout.rail_collapsed,
            "remote": self.remote.is_some(),
            "notice": self.notice.as_ref().map(|n| serde_json::json!({"text": n.text, "error": n.error})),
        });
        // Set apart: the macro takes no more keys than it has above.
        state["emptyScreen"] = self.empty_text(cx).into();
        state["focusMode"] = self.test_focus(cx);
        state["definition"] = ed.test_definition();
        state["selectedText"] = ed.test_selected(cx).into();
        state["conflict"] = ed.test_conflict(cx).unwrap_or_default();
        let (marks, minimap) = ed.test_marks(cx);
        state["marks"] = marks.unwrap_or_default();
        state["minimap"] = minimap.unwrap_or_default();
        state["blocks"] = ed.test_blocks(cx).unwrap_or_default();
        state["splits"] = self.test_splits(cx);
        state["editorPosition"] = serde_json::json!({"shown": self.editor_position(cx), "own": self.pane.editor_position});
        state
    }

    /// Each row's kind, name and bounds in the window (for tests that drag rows about).
    fn test_rects(&self, rows: &[Target], scroll: &ScrollHandle, cx: &App) -> serde_json::Value {
        let off = scroll.offset();
        let rects: Vec<serde_json::Value> = rows
            .iter()
            .enumerate()
            .filter_map(|(i, t)| {
                let b = scroll.bounds_for_item(i)?;
                let (kind, name) = match t {
                    Target::Project(p) => ("project", self.project_name(p, cx)),
                    Target::Section(s) => ("section", self.ws.sections.iter().find(|x| &x.id == s).map(|x| x.name.clone()).unwrap_or_default()),
                    Target::Task(id) => ("task", self.ws.focus.task(id).map(|t| t.title.clone()).unwrap_or_default()),
                    Target::Term(id) => {
                        let tabs = self.tabs(cx);
                        let tab = self.term_ix(id, cx).and_then(|ix| tabs.iter().find(|tab| tab.contains(&ix)));
                        ("term", tab.map(|tab| self.tab_label(tab, cx)).unwrap_or_default())
                    }
                    Target::Pane(id) => ("pane", self.term_ix(id, cx).map(|i| self.terminals[i].read(cx).tab_name()).unwrap_or_default()),
                    Target::End => ("end", String::new()),
                };
                let o = b.origin + off;
                let id = match t {
                    Target::Term(id) | Target::Pane(id) => id.as_str(),
                    _ => "",
                };
                Some(serde_json::json!({"kind": kind, "name": name, "id": id, "x": f32::from(o.x), "y": f32::from(o.y), "w": f32::from(b.size.width), "h": f32::from(b.size.height)}))
            })
            .collect();
        serde_json::Value::Array(rects)
    }

    pub fn test_command(&mut self, req: &serde_json::Value, window: &mut Window, cx: &mut Context<Self>) -> serde_json::Value {
        let ok = serde_json::json!({"ok": true});
        match req["cmd"].as_str().unwrap_or("") {
            "type" => {
                let text = req["text"].as_str().unwrap_or("").to_string();
                match self.active.and_then(|i| self.terminals.get(i)).cloned() {
                    Some(t) => {
                        t.update(cx, |t, _| t.type_text(&text));
                        ok
                    }
                    None => serde_json::json!({"error": "no terminal"}),
                }
            }
            "chat" => {
                // The chat of the active terminal: "toggle" it, or what `ChatView::test_op` does.
                let Some(t) = self.active.and_then(|i| self.terminals.get(i)).cloned() else { return serde_json::json!({"error": "no terminal"}) };
                let chat = t.read(cx).chat().cloned();
                match chat {
                    _ if req["op"] == "toggle" => self.toggle_chat(window, cx),
                    Some(chat) => chat.update(cx, |chat, cx| chat.test_op(req, window, cx)),
                    None => return serde_json::json!({"error": "no chat"}),
                }
                ok
            }
            "tab" => {
                // Tab menu operations, by terminal index.
                let ix = req["index"].as_u64().unwrap_or(0) as usize;
                let Some(id) = self.terminals.get(ix).map(|t| t.read(cx).state.id.clone()) else { return serde_json::json!({"error": "no such terminal"}) };
                let gid = self.terminals[ix].read(cx).state.group.clone();
                let value = req["value"].as_str().map(String::from);
                match req["op"].as_str().unwrap_or("") {
                    "color" => self.set_tab_color(&id, value, cx),
                    "copy_path" => self.copy_path(&id, cx),
                    "rename" => self.rename_terminal_by_id(&id, cx),
                    // What is typed in the name being edited: keys sent here don't reach text fields.
                    "name" => match &self.rename {
                        Some(Rename::Terminal(_, input) | Rename::Split(_, input)) => {
                            input.clone().update(cx, |s, cx| s.set_value(value.unwrap_or_default(), window, cx));
                        }
                        _ => return serde_json::json!({"error": "no tab is being named"}),
                    },
                    "group_project" => self.group_project(&id, cx),
                    "new_group" => self.move_to_new_group(&id, cx),
                    "move" => self.move_to_group(&id, value, cx),
                    "group_color" => gid.iter().for_each(|g| self.set_group_color(g, value.clone(), cx)),
                    "new_in_group" => gid.iter().for_each(|g| self.new_terminal_in_group(g, cx)),
                    _ => return serde_json::json!({"error": "unknown tab op"}),
                }
                ok
            }
            "project" => {
                // Projects: "new" (a folder, as ⌘N adds one); by place in the list, "select", "rename",
                // "color" (value), "copy_path" and "new_terminal", as the project's row and its menu do.
                match req["op"].as_str().unwrap_or("") {
                    "new" => match req["path"].as_str() {
                        Some(p) => self.add_project(PathBuf::from(p), cx),
                        None => return serde_json::json!({"error": "path missing"}),
                    },
                    // The name being edited in a project's row, as if typed.
                    "rename_text" => {
                        if let Some(Rename::Group(_, input)) = &self.rename {
                            let name = req["value"].as_str().unwrap_or("").to_string();
                            input.update(cx, |s, cx| s.set_value(name, window, cx));
                        }
                    }
                    // A workspace file, as ⌘N opens one.
                    "open_workspace" => self.open_code_workspace(std::path::Path::new(req["path"].as_str().unwrap_or("")), window, cx),
                    op @ ("select" | "rename" | "color" | "copy_path" | "new_terminal" | "new_section" | "to_section" | "close" | "close_terminals") => {
                        // As the project's row and its menu do. "to_section" takes a section's place in
                        // the list as value, or null for none.
                        let ix = req["index"].as_u64().unwrap_or(0) as usize;
                        let Some(p) = self.projects(cx).get(ix).cloned() else { return serde_json::json!({"error": "no such project"}) };
                        match op {
                            "select" => self.select_project(p, window, cx),
                            "rename" => self.rename_project(p, cx),
                            "color" => self.color_project(p, req["value"].as_str().map(String::from), cx),
                            "copy_path" => self.copy_project_path(&p, cx),
                            "new_section" => self.move_to_new_section(Owner::Project(p), cx),
                            "close" | "close_terminals" => self.close_project(p, op == "close", window, cx),
                            "to_section" => {
                                let sid = req["value"].as_u64().and_then(|n| self.sections(cx).get(n as usize).map(|s| s.id.clone()));
                                self.move_to_section(Owner::Project(p), sid, cx);
                            }
                            _ => self.new_terminal_in_project(p, cx),
                        }
                    }
                    op @ ("toggle_section"
                    | "rename_section"
                    | "remove_section"
                    | "select_section"
                    | "close_workspace"
                    | "close_workspace_terminals"
                    | "workspace_to_new_section"
                    | "workspace_to_section"
                    | "color_workspace") => {
                        // As a section's header and its menu do, or a workspace's row, by its place in the list.
                        // "workspace_to_section" takes a section's place as value, or null for none.
                        let ix = req["section"].as_u64().unwrap_or(0) as usize;
                        let sections = self.sections(cx);
                        let Some(sid) = sections.get(ix).map(|s| s.id.clone()) else { return serde_json::json!({"error": "no such section"}) };
                        match op {
                            "toggle_section" => self.toggle_section(&sid, cx),
                            "rename_section" => self.start_rename_section(&sid, window, cx),
                            "select_section" => self.select_workspace(&sid, window, cx),
                            "close_workspace" | "close_workspace_terminals" => self.close_workspace(&sid, op == "close_workspace", window, cx),
                            "color_workspace" => self.set_workspace_color(&sid, req["value"].as_str().map(String::from), cx),
                            "workspace_to_new_section" => self.move_to_new_section(Owner::Workspace(sid), cx),
                            "workspace_to_section" => {
                                let to = req["value"].as_u64().and_then(|n| sections.get(n as usize)).map(|s| s.id.clone());
                                self.move_to_section(Owner::Workspace(sid), to, cx);
                            }
                            _ => self.remove_section(&sid, cx),
                        }
                    }
                    _ => return serde_json::json!({"error": "unknown project op"}),
                }
                ok
            }
            "focus" => self.test_focus_op(req, window, cx),
            // The command palette and quick open: "open" ("commands" or "open"), "query" (as if typed), "close".
            "palette" => {
                match req["op"].as_str().unwrap_or("") {
                    "open" => {
                        let mode = if req["value"] == "open" { PaletteMode::Open } else { PaletteMode::Commands };
                        if self.palette.as_ref().is_none_or(|p| p.view.read(cx).mode() != mode) {
                            self.open_palette(mode, window, cx);
                        }
                    }
                    "query" => {
                        let q = req["value"].as_str().unwrap_or("").to_string();
                        if let Some(p) = &self.palette {
                            p.view.update(cx, |p, cx| p.test_set_query(q, window, cx));
                        }
                    }
                    "close" => self.close_palette(window, cx),
                    "focus" => {}
                    _ => return serde_json::json!({"error": "unknown palette op"}),
                }
                serde_json::json!({"ok": true, "focused": self.palette.as_ref().map(|p| p.view.read(cx).has_focus(window, cx))})
            }
            "settings_page" => {
                // The Settings page: "open", "close", or one of SettingsPage::test_op's.
                let op = req["op"].as_str().unwrap_or("").to_string();
                let arg = req["value"].clone();
                match op.as_str() {
                    "open" => self.open_settings_page(window, cx),
                    "close" => self.close_settings(window, cx),
                    _ => match self.settings_page.clone() {
                        Some(p) => p.update(cx, |p, cx| p.test_op(&op, &arg, window, cx)),
                        None => return serde_json::json!({"error": "the settings page is not open"}),
                    },
                }
                ok
            }
            "editor_save_as" => {
                // Saves the active untitled file to `path`, as Save's dialog would.
                let path = PathBuf::from(req["path"].as_str().unwrap_or(""));
                let saved = self.pane.editor.update(cx, |ed, cx| ed.save_active_to(path, window, cx));
                serde_json::json!({"ok": saved})
            }
            "editor_bounds" => {
                // Where `len` characters of the active file are in the window, from `line` and `column` (counted from 1).
                let number = |key: &str| req[key].as_u64().unwrap_or(1) as u32;
                let bounds = self.pane.editor.read(cx).test_text_bounds(number("line"), number("column"), number("len") as usize, cx);
                match bounds {
                    Some(b) => {
                        serde_json::json!({"x": f32::from(b.origin.x), "y": f32::from(b.origin.y), "w": f32::from(b.size.width), "h": f32::from(b.size.height)})
                    }
                    None => serde_json::json!({"error": "that text is not on screen"}),
                }
            }
            "editor_set" => {
                let text = req["text"].as_str().unwrap_or("").to_string();
                self.pane.editor.update(cx, |ed, cx| ed.set_active_text(text, window, cx));
                ok
            }
            "editor_select" => {
                // Selects the first place `text` is at in the active file.
                let text = req["text"].as_str().unwrap_or("");
                let at = self.pane.editor.read(cx).active_text(cx).and_then(|all| all.find(text));
                if let Some(at) = at {
                    self.pane.editor.update(cx, |ed, cx| ed.test_select(at..at + text.len(), cx));
                }
                serde_json::json!({"ok": at.is_some()})
            }
            "git_open" => {
                let name = req["path"].as_str().unwrap_or("");
                let base = match req["staged"].as_bool() {
                    Some(true) => DiffBase::Staged,
                    Some(false) => DiffBase::Unstaged,
                    None => DiffBase::All,
                };
                match self.pane.git.read(cx).find(name, cx) {
                    // As a click on its row: a file in conflict shows its conflicts.
                    Some((root, file)) if file.kind == crate::git::Kind::Conflict && req["staged"].is_null() => {
                        self.pane.editor.update(cx, |ed, cx| ed.open_conflict(root, file.path, cx));
                        ok
                    }
                    Some((root, file)) => {
                        self.pane.editor.update(cx, |ed, cx| ed.open_diff(root, file, base, cx));
                        ok
                    }
                    None => serde_json::json!({"error": "no such changed file"}),
                }
            }
            "conflict" => {
                // The open conflict tab: see EditorArea::test_conflict_op.
                let op = req["op"].as_str().unwrap_or("").to_string();
                let done = self.pane.editor.update(cx, |ed, cx| ed.test_conflict_op(&op, req, window, cx));
                serde_json::json!({"ok": done})
            }
            "git" => {
                // The Git panel: see Repos::test_op and GitPanel::test_op. In a workspace, "repo" is a
                // repository's place in it; without it, the active terminal's.
                let op = req["op"].as_str().unwrap_or("").to_string();
                let arg = req["value"].clone();
                let repo = req["repo"].as_u64().map(|n| n as usize);
                self.pane.git.update(cx, |g, cx| g.test_op(repo, &op, &arg, window, cx));
                ok
            }
            "branch" => {
                // The branch button: "open" (true/false), "switch" (name) or "worktree" (name); and the repository
                // button before it: "pick" (name; with none, open its list).
                let name = req["value"].as_str().unwrap_or("").to_string();
                match req["op"].as_str().unwrap_or("") {
                    "open" => {
                        let open = req["value"].as_bool().unwrap_or(true);
                        self.branch.update(cx, |b, cx| b.set_open(open, window, cx));
                    }
                    op @ ("switch" | "worktree" | "pick") => self.branch.update(cx, |b, cx| b.test_op(op, &name, cx)),
                    _ => return serde_json::json!({"error": "unknown branch op"}),
                }
                ok
            }
            "explorer" => {
                // The file browser: "search" (text), "new_file" / "new_folder" (dir, default where the
                // header's buttons create), "name" (text), "terminal" (dir, as a folder's "Open a
                // terminal here").
                // "reveal" (path) shows a file or folder in the tree, opening the panel.
                if req["op"] == "reveal" {
                    let shown = self.reveal_in_files(std::path::Path::new(req["path"].as_str().unwrap_or("")), window, cx);
                    return serde_json::json!({"ok": shown});
                }
                let text = req["text"].as_str().unwrap_or("").to_string();
                let dir = req["dir"].as_str().map(PathBuf::from);
                let op = req["op"].as_str().unwrap_or("").to_string();
                self.pane.explorer.update(cx, |ex, cx| match op.as_str() {
                    "search" => ex.set_search_text(&text, window, cx),
                    // With no folder, as the header's buttons: in the selected folder.
                    "new_file" | "new_folder" => match dir {
                        Some(dir) => ex.start_create(dir, op == "new_folder", window, cx),
                        None => ex.create_here(op == "new_folder", window, cx),
                    },
                    "name" => ex.set_create_name(&text, window, cx),
                    "terminal" => dir.into_iter().for_each(|d| cx.emit(ExplorerEvent::NewTerminal(d))),
                    // A file's row, double-clicked.
                    "open_file" => cx.emit(ExplorerEvent::OpenFile(PathBuf::from(req["path"].as_str().unwrap_or("")), None)),
                    _ => {}
                });
                ok
            }
            "action" => {
                // Handlers are called directly: GPUI routes dispatched actions through the last
                // drawn frame, which a background test window may not have refreshed.
                let name = req["name"].as_str().unwrap_or("");
                match name {
                    "new_terminal" => self.on_new_terminal(&NewTerminal, window, cx),
                    // New terminal in folder, with `path` as the folder its picker would return.
                    "new_terminal_in_folder" => self.new_terminal_at(PathBuf::from(req["path"].as_str().unwrap_or("")), cx),
                    "new_text_file" => self.on_new_text_file(&NewTextFile, window, cx),
                    "toggle_files" => self.toggle_panel(Panel::Files, window, cx),
                    "toggle_git" => self.toggle_panel(Panel::Git, window, cx),
                    "toggle_remote" => self.toggle_remote(window, cx),
                    "rename_workspace" => self.start_rename_workspace(window, cx),
                    "save" => self.on_save(&SaveFile, window, cx),
                    "close_tab" => self.on_close_tab(&CloseTab, window, cx),
                    "next_terminal" => self.cycle(1, window, cx),
                    "prev_terminal" => self.cycle(-1, window, cx),
                    "close_terminal" => {
                        // As ⌘W in a terminal (the editor may have focus in a test window).
                        if let Some(ix) = self.active {
                            self.close_terminal(ix, window, cx);
                        }
                    }
                    "focus_terminal" => self.focus_terminal(&FocusTerminal, window, cx),
                    "split" => self.split(cx),
                    "next_pane" => self.step_pane(1, window, cx),
                    "prev_pane" => self.step_pane(-1, window, cx),
                    "own_tab" => {
                        if let Some(id) = self.active_id(cx) {
                            self.own_tab(&id, cx);
                        }
                    }
                    "format_document" => self.format_document(window, cx),
                    "go_to_definition" => self.pane.editor.update(cx, |ed, cx| ed.go_to_definition(window, cx)),
                    "fold" => self.pane.editor.update(cx, |ed, cx| ed.fold(Blocks::fold, cx)),
                    "unfold" => self.pane.editor.update(cx, |ed, cx| ed.fold(Blocks::unfold, cx)),
                    "fold_all" => self.pane.editor.update(cx, |ed, cx| ed.fold(Blocks::fold_all, cx)),
                    "unfold_all" => self.pane.editor.update(cx, |ed, cx| ed.fold(Blocks::unfold_all, cx)),
                    "toggle_sidebar" => self.toggle_sidebar(window, cx),
                    "toggle_full_screen" => window.toggle_fullscreen(),
                    // From a tab's menu: "join_tab:<terminal id>".
                    _ if name.starts_with("join_tab:") => self.join_shown_tab(&name["join_tab:".len()..], cx),
                    _ => match (name.strip_prefix("select_terminal:"), name.strip_prefix("select_nth:")) {
                        (Some(n), _) if n.parse::<usize>().is_ok() => self.activate(n.parse().unwrap_or(0), window, cx),
                        (_, Some(n)) if n.parse::<usize>().is_ok() => self.select_nth(n.parse().unwrap_or(0), window, cx),
                        _ => return serde_json::json!({"error": "unknown action"}),
                    },
                }
                ok
            }
            _ => serde_json::json!({"error": "unknown command"}),
        }
    }

    fn on_save(&mut self, _: &SaveFile, window: &mut Window, cx: &mut Context<Self>) {
        self.pane.editor.update(cx, |ed, cx| ed.save_active(window, cx));
        // Saving settings.json here applies it at once, and so does the shown workspace's file.
        settings::check_file_now(cx);
        self.reload_shown(cx);
    }

    /// Slide the Remote Access panel in, or take it away.
    fn toggle_remote(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.remote.is_some() {
            return self.close_remote(window, cx);
        }
        let panel = cx.new(RemotePanel::new);
        let sub = cx.subscribe_in(&panel, window, |this, _, e: &RemoteEvent, window, cx| match e {
            RemoteEvent::Close => this.close_remote(window, cx),
        });
        window.focus(&panel.focus_handle(cx), cx);
        self.remote = Some((panel, sub));
        cx.notify();
    }

    fn close_remote(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((panel, _)) = self.remote.take() else { return };
        // Back to the terminal, unless you are typing somewhere else by now.
        if panel.focus_handle(cx).contains_focused(window, cx) {
            self.focus_active(window, cx);
        }
        cx.notify();
    }

    fn toggle_panel(&mut self, panel: Panel, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_settings(cx);
        // Each project has its own side panel open, or none.
        let open = if self.pane.panel == Some(panel) { None } else { Some(panel) };
        self.pane.panel = open;
        self.pane.git.update(cx, |g, cx| g.set_visible(open == Some(Panel::Git), cx));
        match open {
            Some(Panel::Files) => self.pane.explorer.update(cx, |ex, cx| ex.refresh(cx)),
            Some(Panel::Git) => self.pane.git.update(cx, |g, cx| g.refresh(cx)),
            None => self.focus_active(window, cx),
        }
        self.save(cx);
        cx.notify();
    }

    /// Show `path` in the file browser, opening its panel. False when it is outside the folders the
    /// browser shows: there is no row for it, so nothing changes.
    fn reveal_in_files(&mut self, path: &std::path::Path, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.pane.explorer.update(cx, |ex, cx| ex.reveal(path, window, cx)) {
            return false;
        }
        self.leave_settings(cx);
        if self.pane.panel != Some(Panel::Files) {
            self.pane.panel = Some(Panel::Files);
            self.pane.git.update(cx, |g, cx| g.set_visible(false, cx));
            self.save(cx);
        }
        cx.notify();
        true
    }

    fn focus_terminal(&mut self, _: &FocusTerminal, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_settings(cx);
        self.focus_active(window, cx);
    }

    fn cycle(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_settings(cx);
        let tabs = self.tabs(cx);
        if tabs.len() < 2 {
            return;
        }
        let pos = self.active.and_then(|a| tabs.iter().position(|tab| tab.contains(&a))).unwrap_or(0);
        let tab = &tabs[(pos as isize + step).rem_euclid(tabs.len() as isize) as usize];
        if let Some(ix) = self.tab_shows(tab, cx) {
            self.activate(ix, window, cx);
        }
    }

    fn set_font_size(&mut self, size: f32, cx: &mut Context<Self>) {
        cx.global_mut::<Settings>().font_size = size.clamp(9., 28.);
        cx.refresh_windows();
    }

    fn start_rename_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.rename_input(self.ws.name.clone(), window, cx);
        self.rename = Some(Rename::Workspace(input));
        cx.notify();
    }

    fn start_rename_terminal(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(term) = self.terminals.get(ix) else { return };
        let (id, name) = {
            let t = term.read(cx);
            (t.state.id.clone(), t.tab_name())
        };
        let input = self.rename_input(name, window, cx);
        self.rename = Some(Rename::Terminal(id, input));
        cx.notify();
    }

    fn rename_input(&mut self, value: String, window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        let input = cx.new(|cx| InputState::new(window, cx).default_value(value));
        input.update(cx, |s, cx| s.focus(window, cx));
        self._subs.push(cx.subscribe_in(&input, window, |this, _, e: &InputEvent, window, cx| match e {
            InputEvent::PressEnter { .. } | InputEvent::Blur => this.finish_rename(window, cx),
            _ => {}
        }));
        input
    }

    fn finish_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(rename) = self.rename.take() else { return };
        match rename {
            Rename::Workspace(input) => {
                let name = input.read(cx).value().trim().to_string();
                if !name.is_empty() {
                    self.ws.name = name.clone();
                    window.set_window_title(&name);
                }
            }
            Rename::Group(gid, input) => {
                let name = input.read(cx).value().trim().to_string();
                if let Some(g) = self.ws.groups.iter_mut().find(|g| g.id == gid)
                    && !name.is_empty()
                {
                    g.name = name;
                    // A workspace's panels name its folders.
                    self.sync_panels(window, cx);
                }
            }
            Rename::Section(sid, input) => {
                let name = input.read(cx).value().trim().to_string();
                if let Some(s) = self.ws.sections.iter_mut().find(|s| s.id == sid)
                    && !name.is_empty()
                {
                    s.name = name;
                    // A shown workspace's panels are titled with its name.
                    self.sync_panels(window, cx);
                }
            }
            Rename::Task(id, input) => {
                let title = input.read(cx).value().trim().to_string();
                if let Some(task) = self.ws.focus.task_mut(&id).filter(|_| !title.is_empty()) {
                    task.title = title;
                }
            }
            Rename::TaskNote(id, input) => {
                let description = input.read(cx).value().trim().to_string();
                if let Some(task) = self.ws.focus.task_mut(&id) {
                    task.description = description;
                }
            }
            Rename::Split(id, input) => {
                let name = input.read(cx).value().trim().to_string();
                self.name_split(&id, name, cx);
            }
            Rename::Terminal(id, input) => {
                let name = input.read(cx).value().trim().to_string();
                if let Some(term) = self.terminals.iter().find(|t| t.read(cx).state.id == id).cloned() {
                    term.update(cx, |t, _| {
                        // Giving it an automatic name again (its project's, or on a tab its folder's)
                        // goes back to following the folder.
                        let auto = [paths::file_name(&t.root()), paths::file_name(&t.info.cwd)];
                        t.state.title = (!name.is_empty() && !auto.contains(&name)).then_some(name);
                    });
                }
            }
        }
        self.focus_active(window, cx);
        self.save(cx);
        cx.notify();
    }

    // ---------- saving ----------

    fn snapshot(&mut self, cx: &mut Context<Self>) -> Workspace {
        let terminals: Vec<TerminalState> =
            self.terminals.iter().map(|t| t.update(cx, |t, _| TerminalState { cwd: t.saved_cwd(), ..t.state.clone() })).collect();
        let mut ws = self.ws.clone();
        ws.folder = terminals.first().map(|t| t.project.clone()).unwrap_or(ws.folder);
        ws.active_terminal_id = self.active.and_then(|i| terminals.get(i)).map(|t| t.id.clone());
        // Each project's (and workspace's) files and panel. One that is gone is left to
        // match_panes, which hands its files on; one not shown since start keeps what was saved.
        let live: HashSet<Owner> = self.owners(cx).map(|(_, owner)| owner).collect();
        // What is on screen when no terminal is.
        ws.shown = Some(&self.shown).filter(|o| self.active.is_none() && live.contains(*o)).map(Owner::key);
        for (owner, pane) in self.panes().filter(|(k, _)| live.contains(*k)) {
            let view = pane.view(cx);
            if view.is_empty() {
                ws.projects.remove(&owner.key());
            } else {
                ws.projects.insert(owner.key(), view);
            }
        }
        // The shown project's also where older versions look.
        let shown = self.pane.view(cx);
        ws.open_files = shown.open_files;
        ws.active_file = shown.active_file;
        ws.layout.panel = shown.panel;
        ws.terminals = terminals;
        ws
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        if !self.started {
            return;
        }
        let ws = self.snapshot(cx);
        self.ws = ws.clone();
        app::put_workspace(ws, cx);
    }

    pub fn save_now(&mut self, cx: &mut Context<Self>) {
        self.save(cx);
        app::save_now(cx);
    }

    // ---------- drawing ----------

    /// The title bar's button that collapses the list on the left to its squares and expands it again.
    fn sidebar_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let tip = bindings::tip(if self.ws.layout.rail_collapsed { "Expand sidebar" } else { "Collapse sidebar" }, "toggleSidebar", cx);
        ui::icon_button("sidebar-btn", "icons/panel-left.svg", tip)
            .on_click(cx.listener(|this, _, window, cx| this.toggle_sidebar(window, cx)))
            .into_any_element()
    }

    /// The workspace's name, with its menu. With the projects on top they take its place, and the File menu has what
    /// its menu holds; there is only the field to rename it in, while it is renamed.
    fn workspace_name(&self, cx: &App) -> Option<AnyElement> {
        if let Some(Rename::Workspace(input)) = &self.rename {
            return Some(div().w(px(220.)).child(Input::new(input).small()).into_any_element());
        }
        if self.projects_on_top(cx) {
            return None;
        }
        let id = self.ws.id.clone();
        let name = Button::new("ws-name").label(self.ws.name.clone()).ghost().compact().dropdown_menu(move |mut menu, _, cx| {
            menu = menu.menu("Rename workspace…", Box::new(RenameWorkspace)).separator();
            let recent: Vec<_> = cx.global::<AppState>().store.recent().into_iter().filter(|w| w.id != id).take(8).collect();
            let home = paths::home();
            for w in recent {
                let wid = w.id.clone();
                let hint = paths::abbreviate(&w.folder, &home, 2);
                menu = menu.item(PopupMenuItem::new(format!("{}    {}", w.name, hint)).on_click(move |_, _, cx| app::open_workspace(&wid, None, cx)));
            }
            menu.separator().menu("Open folder or workspace…", Box::new(OpenFolder)).menu("New window", Box::new(NewWindow))
        });
        Some(name.into_any_element())
    }

    /// The top of the window: the workspace's name, and the buttons for the project on screen. With the projects on top
    /// they are the first row, and the title bar comes under them with the buttons the list on the left has at its end.
    fn render_titlebar(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let panel = self.pane.panel;
        let top = self.projects_on_top(cx);
        let projects = top.then(|| self.render_project_bar(window, cx));
        let list_buttons = top.then(|| {
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(4.))
                .pr(px(10.))
                .child(div().w(px(1.)).h(px(18.)).mr(px(4.)).bg(c(theme::LINE_STRONG)))
                .child(self.new_project_button(cx))
                .child(self.focus_button(cx))
                .child(self.settings_button(cx))
        });
        let count = self.git_count.filter(|n| *n > 0);
        let bar = TitleBar::new()
            .h(px(TITLE_BAR - 1.))
            .bg(c(theme::RAIL))
            .border_b_0()
            .when(top || window.is_fullscreen(), |bar| bar.pl(px(TITLE_INSET)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .min_w_0()
                    .pl(px(4.))
                    // On top, the projects have no list on the left to collapse.
                    .when(!top, |d| d.child(self.sidebar_button(cx)))
                    .children(self.workspace_name(cx)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .pr(px(10.))
                    .child(self.branch.clone())
                    .child(
                        ui::titlebar_button("text-btn", "icons/file-pen-line.svg", "Text", false)
                            .tooltip(ui::tooltip(bindings::tip("New text file, to paste into and read", "newTextFile", cx)))
                            .on_click(cx.listener(|this, _, window, cx| this.on_new_text_file(&NewTextFile, window, cx))),
                    )
                    .child(
                        ui::titlebar_button("files-btn", "icons/folder.svg", "Files", panel == Some(Panel::Files))
                            .tooltip(ui::tooltip(bindings::tip("Files", "toggleFiles", cx)))
                            .on_click(cx.listener(|this, _, window, cx| this.toggle_panel(Panel::Files, window, cx))),
                    )
                    .child(
                        ui::titlebar_button("git-btn", "icons/git-branch.svg", "Git", panel == Some(Panel::Git))
                            .when_some(count, |d, n| {
                                d.child(
                                    div()
                                        .min_w(px(18.))
                                        .h(px(17.))
                                        .px(px(5.))
                                        .rounded(px(9.))
                                        .bg(theme::ca(theme::AMBER, 0.15))
                                        .text_color(c(theme::AMBER))
                                        .text_size(px(11.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(if n > 99 { "99+".to_string() } else { n.to_string() }),
                                )
                            })
                            .tooltip(ui::tooltip(match count {
                                Some(n) => bindings::tip(format!("Git status: {n} changed file{}", if n == 1 { "" } else { "s" }), "toggleGit", cx),
                                None => bindings::tip("Git status", "toggleGit", cx),
                            }))
                            .on_click(cx.listener(|this, _, window, cx| this.toggle_panel(Panel::Git, window, cx))),
                    )
                    .child(self.layout_button(cx))
                    .child(remote::button(self.remote.is_some(), cx).on_click(cx.listener(|this, _, window, cx| this.toggle_remote(window, cx)))),
            );
        // In a narrow window a long branch name pushes the last of the bar's buttons out of sight, but not the list's.
        let bar = div()
            .flex()
            .items_center()
            .bg(c(theme::RAIL))
            .border_b_1()
            .border_color(c(theme::LINE))
            .child(div().flex_1().min_w_0().overflow_hidden().child(bar))
            .children(list_buttons);
        // Files dropped from Finder on the title bar open in the editor.
        div()
            .flex_none()
            .w_full()
            .relative()
            .on_drop(cx.listener(|this, p: &ExternalPaths, window, cx| this.open_dropped(p.paths(), window, cx)))
            .children(projects)
            .child(bar)
            .children(ui::drop_light(cx))
            .into_any_element()
    }

    /// Where the shown project's editor goes: its own place, else what the setting says.
    fn editor_position(&self, cx: &App) -> EditorPosition {
        self.pane.editor_position.unwrap_or(cx.global::<Settings>().file.editor.position)
    }

    /// Give the shown project's editor a place of its own, or with None leave it to the setting again.
    fn set_own_editor_position(&mut self, at: Option<EditorPosition>, cx: &mut Context<Self>) {
        self.pane.editor_position = at;
        self.save(cx);
        cx.notify();
    }

    /// The title bar's picture of which side the terminal is on in the shown project, with a menu to change it there.
    fn layout_button(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (own, usual) = (self.pane.editor_position, cx.global::<Settings>().file.editor.position);
        let at = own.unwrap_or(usual);
        let ws = cx.entity().downgrade();
        // Its icon as large as those beside it: the button's own icon is smaller, and too small to tell the sides apart.
        let picture = |at: EditorPosition| ui::icon(at.icon(), 16.);
        Button::new("layout-btn")
            .ghost()
            .compact()
            .h(px(28.))
            .px(px(8.))
            .child(div().flex().items_center().gap(px(5.)).child(picture(at)).child(ui::icon("icons/chevron-down.svg", 12.)))
            .tooltip(format!("{}{}", at.terminal(), if own.is_some() { ", in this project" } else { ", as in Settings" }))
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                let item = |label: &'static str, shows: EditorPosition, to: Option<EditorPosition>| {
                    PopupMenuItem::element(move |_, _| div().flex().flex_1().items_center().gap(px(8.)).child(picture(shows)).child(label))
                        .accessibility_label(label)
                        .checked(own == to)
                        .on_click(on_ws(&ws, move |v, _, cx| v.set_own_editor_position(to, cx)))
                };
                let sides = EditorPosition::ALL.into_iter().map(|at| item(at.terminal(), at, Some(at)));
                let menu = sides.fold(menu.check_side(gpui_kit::component::Side::Right), PopupMenu::item);
                menu.separator().item(item("Same as Settings", usual, None))
            })
    }

    /// The settings button under the project list (or at the end of the title bar when they are on top), with a dot
    /// when a new version is waiting; then it opens Settings at Updates.
    fn settings_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let update = crate::update::needs_attention(cx);
        let tip = bindings::tip("Settings", "settings", cx);
        ui::icon_button("rail-settings", "icons/settings.svg", if update { format!("{tip}: a new version is available") } else { tip })
            .relative()
            .when(update, |d| d.child(div().absolute().top(px(3.)).right(px(3.)).size(px(7.)).rounded_full().bg(c(theme::AMBER))))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_settings_page(window, cx);
                if update {
                    this.show_settings_section(crate::settings_page::Section::Updates, cx);
                }
            }))
            .into_any_element()
    }

    /// Adds a project, or in Focus Mode a task.
    fn new_project_button(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.ws.focus.on {
            return ui::icon_button("rail-new", "icons/plus.svg", bindings::tip("Add a task", "addTask", cx))
                .on_click(cx.listener(|this, _, window, cx| this.add_task(window, cx)))
                .into_any_element();
        }
        ui::icon_button("rail-new", "icons/plus.svg", bindings::tip("Add a folder, or a VS Code workspace file", "newProject", cx))
            .on_click(cx.listener(|this, _, window, cx| this.on_new_project(&NewProject, window, cx)))
            .into_any_element()
    }

    /// The list on the left collapsed: a square per project with its initials, in its colour, that
    /// shows it when clicked; the shown one is filled. Then new project and settings.
    fn render_rail_collapsed(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let entries = self.rail_entries(cx);
        self.rail_rows = entries.iter().map(|e| e.target.clone()).collect();
        let squares: Vec<AnyElement> = entries
            .into_iter()
            .enumerate()
            .map(|(n, e)| {
                let tint = e.color.unwrap_or_else(|| ui::name_color(&e.name));
                let tip = e.tally.add_to(format!("{}{}", e.name, nth_key("project", n, cx)));
                let target = e.target.clone();
                div()
                    .id(("rail-square", n))
                    .relative()
                    .w_full()
                    .flex()
                    .justify_center()
                    .py(px(3.))
                    .tooltip(ui::tooltip(tip))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.select_target(&target, window, cx);
                    }))
                    // The shown project is marked at the edge, as its row is in the full list.
                    .when(e.active, |d| d.child(div().absolute().left_0().top(px(9.)).w(px(3.)).h(px(22.)).rounded_r(px(2.)).bg(c(tint))))
                    .child(
                        div()
                            .relative()
                            .size(px(34.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(9.))
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .when(e.active, |d| d.bg(c(tint)).text_color(c(theme::ON_AMBER)))
                            .when(!e.active, |d| {
                                d.bg(theme::ca(tint, 0.18))
                                    .border_1()
                                    .border_color(theme::ca(tint, 0.35))
                                    .text_color(c(tint))
                                    .hover(|s| s.bg(theme::ca(tint, 0.3)))
                            })
                            .child(ui::initials(&e.name))
                            // How many terminals (tabs) a project has, when it has more than one.
                            .when(e.count > 1, |d| {
                                d.child(
                                    div()
                                        .absolute()
                                        .bottom(px(-4.))
                                        .right(px(-4.))
                                        .min_w(px(15.))
                                        .h(px(15.))
                                        .px(px(3.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded_full()
                                        .border_1()
                                        .border_color(c(theme::RAIL))
                                        .bg(c(theme::RAISED))
                                        .text_size(px(9.5))
                                        .text_color(c(theme::TEXT))
                                        .child(e.count.min(99).to_string()),
                                )
                            }),
                    )
                    // Over the square's corner, on a patch of the list's own colour to stand out on any
                    // project's. Not in the square, whose border would be drawn across them.
                    .children(
                        ui::status_dots(e.tally.for_square())
                            .map(|dots| dots.absolute().top(px(-1.)).right(px(5.)).p(px(2.)).rounded_full().bg(c(theme::RAIL))),
                    )
                    .into_any_element()
            })
            .collect();
        div()
            .w(px(COLLAPSED_RAIL))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .bg(c(theme::RAIL))
            .child(div().id("rail-list").track_scroll(&self.rail_scroll).flex_1().min_h_0().overflow_y_scroll().py(px(6.)).children(squares))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .items_center()
                    .gap(px(4.))
                    .py(px(8.))
                    .border_t_1()
                    .border_color(c(theme::LINE))
                    .child(self.new_project_button(cx))
                    .child(self.focus_button(cx))
                    .child(self.settings_button(cx)),
            )
            .relative()
            .child(bindings::layer(Scope::Projects, |_, _| {}))
            .into_any_element()
    }

    fn render_rail(&mut self, cx: &mut Context<Self>) -> AnyElement {
        if self.ws.focus.on {
            return self.render_task_rail(cx);
        }
        let (targets, rows): (Vec<Target>, Vec<AnyElement>) = self.project_rows(false, cx).into_iter().unzip();
        self.rail_rows = targets;
        let end_mark = matches!(self.rail_drop, Some((Target::End, _)));
        let new_button = div()
            .id("new-project")
            .flex_1()
            .flex()
            .items_center()
            .gap(px(6.))
            .h(px(28.))
            .px(px(9.))
            .rounded(px(7.))
            .border_1()
            .border_color(c(theme::LINE))
            .text_color(c(theme::MUTED))
            .hover(|s| s.border_color(c(theme::LINE_STRONG)).bg(c(theme::HOVER)).text_color(c(theme::TEXT)))
            .tooltip(ui::tooltip(bindings::tip("Add a folder, or a VS Code workspace file", "newProject", cx)))
            .on_click(cx.listener(|this, _, window, cx| this.on_new_project(&NewProject, window, cx)))
            .child(ui::icon("icons/plus.svg", 16.))
            .child("New project");
        div()
            .w(px(self.ws.layout.rail_width))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .bg(c(theme::RAIL))
            .child(
                div()
                    .id("rail-list")
                    .track_scroll(&self.rail_scroll)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p(px(6.))
                    .children(rows)
                    // Past the last row: a dragged project or section goes to the end of the list.
                    .when(end_mark, |d| d.child(div().h(px(2.)).mx(px(4.)).mt(px(2.)).rounded(px(1.)).bg(c(theme::AMBER))))
                    .on_drag_move(cx.listener(|this, e: &DragMoveEvent<Dragged>, _, cx| this.drag_over(Bar::Projects, e, cx)))
                    .on_drop(cx.listener(|this, dragged: &Dragged, _, cx| {
                        let at = this.rail_drop.take();
                        this.drop_dragged(dragged.clone(), at, cx);
                    })),
            )
            // A new version, offered next to the settings button.
            .children(crate::update::banner(cx).map(|card| card.mx(px(6.)).mb(px(6.))))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(4.))
                    .p(px(8.))
                    .border_t_1()
                    .border_color(c(theme::LINE))
                    .child(new_button)
                    .child(self.focus_button(cx))
                    .child(self.settings_button(cx)),
            )
            .relative()
            .child(bindings::layer(Scope::Projects, |_, _| {}))
            .into_any_element()
    }

    /// The project list's rows: projects in order, a workspace as one, as its folders are in Files and Git; a
    /// section's header comes where the first of what it holds is, the rest after it. `top` draws them for
    /// the bar along the top.
    fn project_rows(&mut self, top: bool, cx: &mut Context<Self>) -> Vec<(Target, AnyElement)> {
        let shown = self.shown_project(cx).map(|p| self.owner_of(&p));
        let shown_in = shown.as_ref().and_then(|o| self.heading_of(o));
        let entries: Vec<(Owner, Option<String>)> = self.entries(cx).into_iter().map(|o| (o.clone(), self.heading_of(&o))).collect();
        // Places in the list for ⌘1…⌘9 (a workspace is one), named in the bar's tooltips.
        let places: Vec<Target> = if top { self.rail_entries(cx).into_iter().map(|e| e.target).collect() } else { vec![] };
        let mut rows: Vec<(Target, AnyElement)> = vec![];
        let row = |this: &Self, owner: Owner, in_section: bool, cx: &mut Context<Self>| {
            let (target, is_shown) = (owner.target(), shown.as_ref() == Some(&owner));
            let el = if top {
                let n = places.iter().position(|t| *t == target).unwrap_or(usize::MAX);
                this.project_chip(&owner, is_shown, in_section, n, cx)
            } else {
                this.project_item(&owner, is_shown, in_section, cx)
            };
            (target, el)
        };
        // What a section holds is together in the list (see `arrange::tidy`).
        for held in entries.chunk_by(|(_, a), (_, b)| a.is_some() && a == b) {
            let heading = held.first().and_then(|(_, h)| h.as_ref());
            let section = heading.and_then(|h| self.ws.sections.iter().find(|s| &s.id == h).cloned());
            if let Some(section) = &section {
                let has_active = shown_in.as_ref() == Some(&section.id);
                let header =
                    if top { self.section_chip(section, held.len(), has_active, cx) } else { self.section_header(section, held.len(), has_active, cx) };
                rows.push((Target::Section(section.id.clone()), header));
                if section.collapsed {
                    continue;
                }
            }
            for (owner, _) in held {
                rows.push(row(self, owner.clone(), section.is_some(), cx));
            }
        }
        rows
    }

    /// A section's heading in the list on the left. A click shows or hides its projects.
    fn section_header(&self, section: &Section, count: usize, has_active: bool, cx: &mut Context<Self>) -> AnyElement {
        let weak = cx.entity().downgrade();
        let sid = section.id.clone();
        let renaming = matches!(&self.rename, Some(Rename::Section(rid, _)) if *rid == sid);
        let name: AnyElement = match &self.rename {
            Some(Rename::Section(rid, input)) if *rid == sid => Input::new(input).small().into_any_element(),
            _ => div().truncate().child(section.name.clone()).into_any_element(),
        };
        let (click_sid, menu_sid, more_sid, label) = (sid.clone(), sid.clone(), sid.clone(), section.name.clone());
        let more_weak = weak.clone();
        let header = div()
            .id(SharedString::from(format!("section-{sid}")))
            .relative()
            .flex()
            .items_center()
            .gap(px(6.))
            .h(px(26.))
            .mt(px(6.))
            .mb(px(2.))
            .pl(px(6.))
            .pr(px(32.))
            .rounded(px(6.))
            .text_size(px(11.5))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(c(theme::MUTED))
            .hover(|s| s.bg(c(theme::HOVER)).text_color(c(theme::TEXT_SOFT)))
            // A hidden section holding the active project shows where you are.
            .when(has_active && section.collapsed, |d| {
                d.bg(c(theme::RAISED))
                    .text_color(c(theme::TEXT))
                    .child(div().absolute().left_0().top(px(6.)).bottom(px(6.)).w(px(3.)).rounded(px(2.)).bg(c(theme::AMBER)))
            })
            .tooltip(ui::tooltip(section_tip(section)))
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                if e.click_count() >= 2 {
                    this.start_rename_section(&click_sid, window, cx);
                } else {
                    this.toggle_section(&click_sid, cx);
                }
            }))
            .when(!renaming, |d| d.on_drag(Dragged::Section(sid.clone()), move |_, at, _, cx| cx.new(|_| ui::DragLabel::new(label.clone(), at))))
            .child(section_chevron(section))
            .child(div().flex_1().min_w_0().child(name))
            .children(self.section_dots(section, cx))
            .child(div().flex_none().font_weight(FontWeight::NORMAL).text_color(c(theme::FAINT)).child(count.to_string()));
        drop_mark(header, mark(&self.rail_drop, &Target::Section(sid.clone())), false)
            .child(
                div().absolute().top(px(2.)).right(px(5.)).child(
                    Button::new(SharedString::from(format!("section-more-{sid}")))
                        .icon(IconName::Ellipsis)
                        .ghost()
                        .xsmall()
                        .tooltip("More")
                        .dropdown_menu(move |m, _, cx| section_menu(more_weak.clone(), more_sid.clone(), m, cx)),
                ),
            )
            .context_menu(move |m, _, cx| section_menu(weak.clone(), menu_sid.clone(), m, cx))
            .into_any_element()
    }

    /// The folder and branch a project's row shows: those of the terminal it shows, or with none the
    /// folder it keeps.
    fn project_place(&self, project: &Option<String>, cx: &App) -> Option<(PathBuf, Option<String>)> {
        match self.project_tab(project, cx) {
            Some(i) => {
                let info = &self.terminals[i].read(cx).info;
                Some((info.cwd.clone(), info.branch.clone()))
            }
            None => self.group_folder(project).map(|folder| (folder, None)),
        }
    }

    /// A project or workspace in the list on the left: its name, how many terminals it has, and the folder,
    /// branch and running programs of the terminal it shows. One with no terminal shows its name and
    /// folder. Under a section it is indented.
    fn project_item(&self, owner: &Owner, active: bool, in_section: bool, cx: &mut Context<Self>) -> AnyElement {
        let home = paths::home();
        let list = cx.global::<Settings>().file.terminal_list.clone();
        let members = self.owner_members(owner, cx);
        let tally = self.tally(&members, cx);
        let Some((cwd, branch)) = self.owner_place(owner, cx) else { return div().into_any_element() };
        let (key, label, color) = (owner.key(), self.owner_name(owner, cx), self.owner_color(owner));
        let rename = self.owner_rename(owner);
        let name: AnyElement = match rename {
            Some(input) => Input::new(input).small().into_any_element(),
            None => div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::MEDIUM)
                .text_color(if active { c(theme::TEXT) } else { c(theme::TEXT_SOFT) })
                .child(label.clone())
                .into_any_element(),
        };
        let folder = list.show_folder.then(|| paths::abbreviate(&cwd, &home, 2));
        let branch = branch.filter(|_| list.show_branch);
        let running: Vec<String> =
            if list.show_program { members.iter().filter_map(|&i| self.terminals[i].read(cx).info.process.clone()).collect() } else { vec![] };
        let compact = folder.is_none() && branch.is_none() && running.is_empty();
        let meta = (branch.is_some() || !running.is_empty()).then(|| {
            div()
                .flex()
                .gap(px(10.))
                .mt(px(3.))
                .text_size(px(11.5))
                .text_color(c(theme::FAINT))
                .min_w_0()
                .when_some(branch, |d, b| {
                    d.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .min_w_0()
                            .child(ui::icon("icons/git-branch.svg", 12.).text_color(c(theme::FAINT)))
                            .child(div().truncate().child(b)),
                    )
                })
                .when(!running.is_empty(), |d| d.child(div().flex_none().truncate().text_color(hue(color)).child(running.join(", "))))
        });
        let (top, bar) = if compact { (5., 7.) } else { (7., 9.) };
        let clicked = owner.clone();
        let item =
            div()
                .id(SharedString::from(format!("project-{key}")))
                .relative()
                .px(px(13.))
                .py(px(if compact { 6. } else { 8. }))
                .pr(px(36.))
                .mb(px(2.))
                .rounded(px(7.))
                .when(in_section, |d| {
                    d.ml(px(12.)).child(div().absolute().left(px(-7.)).top(px(2.)).bottom(px(2.)).w(px(2.)).rounded(px(1.)).bg(c(theme::LINE_STRONG)))
                })
                .when(active, |d| {
                    d.bg(c(theme::RAISED)).child(div().absolute().left_0().top(px(bar)).bottom(px(bar)).w(px(3.)).rounded(px(2.)).bg(c(theme::AMBER)))
                })
                .when(!active, |d| d.hover(|s| s.bg(c(theme::HOVER))))
                .when(rename.is_none(), |d| d.on_drag(owner.dragged(), move |_, at, _, cx| cx.new(|_| ui::DragLabel::new(label.clone(), at))))
                .tooltip(ui::tooltip(tally.add_to(paths::tildify(&cwd, &home))))
                .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| this.click_owner(&clicked, e.click_count(), window, cx)))
                .child(
                    div().flex().items_center().gap(px(8.)).child(swatch(color)).child(name).children(ui::status_dots(tally)).when(!members.is_empty(), |d| {
                        d.child(div().flex_none().text_size(px(11.5)).text_color(c(theme::FAINT)).child(members.len().to_string()))
                    }),
                )
                .children(folder.map(|f| div().mt(px(1.)).pl(px(18.)).truncate().text_size(px(12.)).text_color(c(theme::MUTED)).child(f)))
                .children(meta.map(|m| m.pl(px(18.))));
        let item = drop_mark(item, mark(&self.rail_drop, &owner.target()), false);
        let weak = cx.entity().downgrade();
        let (more_weak, more_owner, menu_owner) = (weak.clone(), owner.clone(), owner.clone());
        item.child(
            div().absolute().top(px(top - 1.)).right(px(5.)).child(
                Button::new(SharedString::from(format!("project-more-{key}")))
                    .icon(IconName::Ellipsis)
                    .ghost()
                    .xsmall()
                    .tooltip("More")
                    .dropdown_menu(move |m, w, cx| owner_menu(more_weak.clone(), more_owner.clone(), m, w, cx)),
            ),
        )
        .context_menu(move |m, w, cx| owner_menu(weak.clone(), menu_owner.clone(), m, w, cx))
        .into_any_element()
    }

    /// The projects along the top, when the settings put them there: the window's first row, which they share equally,
    /// one item per project in the list's order (a section's name comes first and folds its projects away). It holds
    /// what the list on the left holds and drags the same way, across.
    fn render_project_bar(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let focus = self.ws.focus.on;
        let rows = if focus { self.task_chips(cx) } else { self.project_rows(true, cx) };
        let (targets, items): (Vec<Target>, Vec<AnyElement>) = rows.into_iter().unzip();
        self.rail_rows = targets;
        let end_mark = matches!(self.rail_drop, Some((Target::End, _)));
        // The room round the window's buttons moves the window, as a title bar does. The projects are beside it rather
        // than in it: there, a press on one would move the window and a second click zoom it.
        let handle = div()
            .id("window-buttons")
            .flex_none()
            .w(px(if window.is_fullscreen() { TITLE_INSET } else { WINDOW_BUTTONS }))
            .child(TitleBar::new().h(px(TITLE_BAR - 1.)).p_0().bg(c(theme::RAIL)).border_b_0());
        div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(TITLE_BAR))
            .pr(px(6.))
            .bg(c(theme::RAIL))
            .border_b_1()
            .border_color(c(theme::LINE))
            .child(handle)
            .child(
                div()
                    .id("rail-list")
                    .track_scroll(&self.rail_scroll)
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    // Room for the mark before the first project while one is dragged.
                    .px(px(3.))
                    .overflow_x_scroll()
                    .children(items)
                    // Past the last project: a dragged project, section or tab goes to the end.
                    .when(end_mark, |d| d.child(div().flex_none().w(px(2.)).h(px(20.)).rounded(px(1.)).bg(c(theme::AMBER))))
                    .when(!focus, |d| {
                        d.on_drag_move(cx.listener(|this, e: &DragMoveEvent<Dragged>, _, cx| this.drag_over(Bar::Projects, e, cx))).on_drop(cx.listener(
                            |this, dragged: &Dragged, _, cx| {
                                let at = this.rail_drop.take();
                                this.drop_dragged(dragged.clone(), at, cx);
                            },
                        ))
                    }),
            )
            .relative()
            // Not over the Settings page, where a mouse button may be pressed to choose it for a command.
            .when(!self.settings_open, |d| d.child(bindings::layer(Scope::Projects, |_, _| {})))
            .into_any_element()
    }

    /// A project or workspace in the bar along the top: its colour, name, how many terminals it has and what
    /// runs in them; its folder and branch are in its tooltip. `n` is its place in the list (⌘1…⌘9).
    fn project_chip(&self, owner: &Owner, active: bool, in_section: bool, n: usize, cx: &mut Context<Self>) -> AnyElement {
        let home = paths::home();
        let show_program = cx.global::<Settings>().file.terminal_list.show_program;
        let members = self.owner_members(owner, cx);
        let tally = self.tally(&members, cx);
        let Some((cwd, branch)) = self.owner_place(owner, cx) else { return div().into_any_element() };
        let (key, label, color) = (owner.key(), self.owner_name(owner, cx), self.owner_color(owner));
        let rename = self.owner_rename(owner);
        let name: AnyElement = match rename {
            Some(input) => div().w(px(140.)).child(Input::new(input).xsmall()).into_any_element(),
            None => div()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::MEDIUM)
                .text_color(if active { c(theme::TEXT) } else { c(theme::TEXT_SOFT) })
                .child(label.clone())
                .into_any_element(),
        };
        let running: Vec<String> =
            if show_program { members.iter().filter_map(|&i| self.terminals[i].read(cx).info.process.clone()).collect() } else { vec![] };
        let tip = tally.add_to(format!(
            "{}{}{}",
            paths::tildify(&cwd, &home),
            branch.as_ref().map(|b| format!(" on {b}")).unwrap_or_default(),
            nth_key("project", n, cx)
        ));
        let clicked = owner.clone();
        let chip = share(div().id(SharedString::from(format!("project-{key}"))), active)
            // A project filed under a section sits on a line that runs on from the section's name.
            .when(in_section, |d| d.child(div().absolute().left(px(-2.)).right(px(-2.)).bottom(px(-5.)).h(px(2.)).bg(c(theme::LINE_STRONG))))
            .when(rename.is_none(), |d| d.on_drag(owner.dragged(), move |_, at, _, cx| cx.new(|_| ui::DragLabel::new(label.clone(), at))))
            .tooltip(ui::tooltip(tip))
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| this.click_owner(&clicked, e.click_count(), window, cx)))
            .child(
                share_middle()
                    .child(swatch(color))
                    .child(name)
                    .children(ui::status_dots(tally))
                    .when(!members.is_empty(), |d| d.child(div().flex_none().text_size(px(11.5)).text_color(c(theme::FAINT)).child(members.len().to_string())))
                    .when(!running.is_empty(), |d| {
                        // In a narrow share this goes before any of the name does.
                        let running = div().flex_shrink(100.).min_w_0().max_w(px(96.)).truncate().child(running.join(", "));
                        d.child(running.text_size(px(11.5)).text_color(hue(color)))
                    }),
            );
        let weak = cx.entity().downgrade();
        let (more_weak, more_owner, menu_owner) = (weak.clone(), owner.clone(), owner.clone());
        drop_mark(chip, mark(&self.rail_drop, &owner.target()), true)
            .child(
                Button::new(SharedString::from(format!("project-more-{key}")))
                    .icon(IconName::Ellipsis)
                    .ghost()
                    .xsmall()
                    .tooltip("More")
                    .dropdown_menu(move |m, w, cx| owner_menu(more_weak.clone(), more_owner.clone(), m, w, cx)),
            )
            .context_menu(move |m, w, cx| owner_menu(weak.clone(), menu_owner.clone(), m, w, cx))
            .into_any_element()
    }

    /// A section in the bar along the top: its name and how many projects it holds, before them.
    /// A click shows or hides its projects.
    fn section_chip(&self, section: &Section, count: usize, has_active: bool, cx: &mut Context<Self>) -> AnyElement {
        let weak = cx.entity().downgrade();
        let sid = section.id.clone();
        let renaming = matches!(&self.rename, Some(Rename::Section(rid, _)) if *rid == sid);
        let name: AnyElement = match &self.rename {
            Some(Rename::Section(rid, input)) if *rid == sid => div().w(px(120.)).child(Input::new(input).xsmall()).into_any_element(),
            _ => div().truncate().child(section.name.clone()).into_any_element(),
        };
        let (click_sid, menu_sid, label) = (sid.clone(), sid.clone(), section.name.clone());
        let chip = div()
            .id(SharedString::from(format!("section-{sid}")))
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(5.))
            .h(px(28.))
            .max_w(px(200.))
            .px(px(7.))
            .rounded(px(6.))
            .text_size(px(11.5))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(c(theme::MUTED))
            .hover(|s| s.bg(c(theme::HOVER)).text_color(c(theme::TEXT_SOFT)))
            // A hidden section holding the active project shows where you are.
            .when(has_active && section.collapsed, |d| {
                d.bg(c(theme::RAISED))
                    .text_color(c(theme::TEXT))
                    .child(div().absolute().left(px(8.)).right(px(8.)).bottom_0().h(px(2.)).rounded(px(1.)).bg(c(theme::AMBER)))
            })
            // The line its projects sit on starts here.
            .when(!section.collapsed, |d| d.child(div().absolute().left(px(4.)).right(px(-2.)).bottom(px(-5.)).h(px(2.)).bg(c(theme::LINE_STRONG))))
            .tooltip(ui::tooltip(section_tip(section)))
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                if e.click_count() >= 2 {
                    this.start_rename_section(&click_sid, window, cx);
                } else {
                    this.toggle_section(&click_sid, cx);
                }
            }))
            .when(!renaming, |d| d.on_drag(Dragged::Section(sid.clone()), move |_, at, _, cx| cx.new(|_| ui::DragLabel::new(label.clone(), at))))
            .child(section_chevron(section))
            .child(div().min_w_0().child(name))
            .children(self.section_dots(section, cx))
            .child(div().flex_none().font_weight(FontWeight::NORMAL).text_color(c(theme::FAINT)).child(count.to_string()));
        drop_mark(chip, mark(&self.rail_drop, &Target::Section(sid)), true)
            .context_menu(move |m, _, cx| section_menu(weak.clone(), menu_sid.clone(), m, cx))
            .into_any_element()
    }

    /// The row above the terminal: the active project's (or workspace's) terminals as tabs, some of them
    /// together in one, and a button for another tab.
    fn render_tab_bar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let new_button = ui::icon_button("tab-new", "icons/plus.svg", bindings::tip(self.new_terminal_text(cx), "newTerminal", cx))
            .on_click(cx.listener(|this, _, window, cx| this.on_new_terminal(&NewTerminal, window, cx)));
        let tabs = self.tabs(cx);
        self.tab_rows = tabs.iter().filter_map(|tab| tab.first()).map(|&ix| Target::Term(self.terminals[ix].read(cx).state.id.clone())).collect();
        let tabs: Vec<AnyElement> = tabs.iter().enumerate().filter_map(|(n, tab)| self.tab_item(tab, n, cx)).collect();
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(4.))
            .h(px(38.))
            .px(px(3.))
            .bg(c(theme::RAIL))
            .border_b_1()
            .border_color(c(theme::LINE))
            .relative()
            .on_drop(cx.listener(|this, p: &ExternalPaths, window, cx| this.open_dropped(p.paths(), window, cx)))
            // The whole bar takes tabs, also where it is empty.
            .on_drag_move(cx.listener(|this, e: &DragMoveEvent<Dragged>, _, cx| this.drag_over(Bar::Tabs, e, cx)))
            .on_drop(cx.listener(|this, dragged: &Dragged, _, cx| {
                let at = this.tab_drop.take();
                this.drop_dragged(dragged.clone(), at, cx);
            }))
            .child(
                div()
                    .id("tab-strip")
                    .track_scroll(&self.tab_scroll)
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    // Room for the mark before the first tab or after the last while one is dragged.
                    .px(px(3.))
                    .min_w_0()
                    .overflow_x_scroll()
                    .children(tabs),
            )
            // With no task in Focus Mode there is nothing to add a tab to.
            .when(!self.ws.focus.on || self.ws.focus.shown.is_some(), |d| d.child(new_button))
            .child(div().flex_1())
            .children(self.chat_switch(cx))
            .children(self.split_button(cx))
            .children(ui::drop_light(cx))
            .child(bindings::layer(Scope::TerminalTabs, |_, _| {}))
            .into_any_element()
    }

    /// Where the next terminal starts (see `on_new_terminal`), for the button that opens one.
    fn new_terminal_text(&self, cx: &App) -> String {
        let shown = self.shown_workspace(cx).filter(|_| !self.ws.focus.on);
        let start = shown.as_ref().and_then(|sid| self.ws.sections.iter().find(|s| s.id == *sid)).and_then(|s| s.terminals.folder.as_ref());
        match (start, shown.as_ref().map(|sid| self.folders_of(sid).count())) {
            (Some(dir), _) => format!("New terminal in {}", paths::tildify(dir, &paths::home())),
            (None, Some(2..)) => "New terminal in one of the workspace's folders".into(),
            _ => "New terminal in the project's folder".into(),
        }
    }

    /// What the screen says when no terminal is on it.
    fn empty_text(&self, cx: &App) -> Option<String> {
        if self.active.is_some() {
            return None;
        }
        if self.ws.focus.on {
            return Some(self.ws.focus.shown_task().map_or_else(|| "No tasks yet.".to_string(), |t| format!("No terminal open in {}.", t.title)));
        }
        let name = match self.shown_workspace(cx) {
            Some(sid) => self.section_name(&sid),
            None => self.shown_project(cx).map(|p| self.project_name(&p, cx)),
        };
        Some(name.map_or_else(|| "No terminals open.".to_string(), |name| format!("No terminal open in {name}.")))
    }

    /// The screen of a project with no terminal: Tern's mark, which project it is and a way to open
    /// one.
    fn render_empty(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.ws.focus.on {
            return self.render_empty_task(cx);
        }
        let keys = bindings::shortcut("newTerminal", cx).map(|keys| div().text_size(px(11.5)).text_color(c(theme::FAINT)).child(keys));
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .p(px(24.))
            .child(ui::wordmark(30., cx).text_color(c(theme::FAINT)))
            .child(div().mt(px(14.)).mb(px(18.)).max_w_full().truncate().text_color(c(theme::MUTED)).children(self.empty_text(cx)))
            .child(
                ui::text_button("empty-new", "New terminal")
                    .children(keys)
                    .on_click(cx.listener(|this, _, window, cx| this.on_new_terminal(&NewTerminal, window, cx))),
            )
            .into_any_element()
    }

    /// A tab in the tab bar, with its terminals; `n` is its place there (⌥⌘1…⌥⌘9).
    fn tab_item(&self, tab: &[usize], n: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let &first = tab.first()?;
        let weak = cx.entity().downgrade();
        let id = self.terminals[first].read(cx).state.id.clone();
        let active = self.active.is_some_and(|a| tab.contains(&a));
        let el = div().id(SharedString::from(format!("tab-{id}"))).h(px(28.)).min_w(px(96.)).max_w(px(220.)).pl(px(11.)).pr(px(5.));
        let shared = tab.len() > 1;
        let el = if shared { self.shared_tab(el, tab, active, n, cx) } else { self.terminal_tab(el, first, active, Some(n), cx) };
        let label = self.tab_label(tab, cx);
        let renaming = matches!(&self.rename, Some(Rename::Terminal(rid, _) | Rename::Split(rid, _)) if *rid == id);
        let el = el
            .when(active, |d| d.child(div().absolute().left(px(10.)).right(px(10.)).bottom_0().h(px(2.)).rounded(px(1.)).bg(c(theme::AMBER))))
            .when(!renaming, |d| d.on_drag(Dragged::Term(id.clone()), move |_, at, _, cx| cx.new(|_| ui::DragLabel::new(label.clone(), at))));
        let el = drop_mark(el, mark(&self.tab_drop, &Target::Term(id.clone())), true);
        Some(
            el.context_menu(
                move |m, w, cx| if shared { panes::split_menu(weak.clone(), id.clone(), m, cx) } else { terminal_menu(weak.clone(), id.clone(), m, w, cx) },
            )
            .into_any_element(),
        )
    }

    /// A terminal as a tab (`el`): its name, what its program does, and a button to close it. In the tab bar, or in the
    /// list of a tab's terminals, with no place among the tabs (`n`).
    fn terminal_tab(&self, el: Stateful<Div>, ix: usize, active: bool, n: Option<usize>, cx: &mut Context<Self>) -> Stateful<Div> {
        let list = cx.global::<Settings>().file.terminal_list.clone();
        let t = self.terminals[ix].read(cx);
        let id = t.state.id.clone();
        let name = match &self.rename {
            Some(Rename::Terminal(rid, input)) if *rid == id => TabName::Input(input.clone()),
            _ => TabName::Text(t.tab_name()),
        };
        // A narrow list of a tab's terminals keeps its room for their names.
        let room = n.is_some() || self.ws.layout.subtabs_width >= 120.;
        let process = t.info.process.clone().filter(|_| list.show_program && room);
        // In a workspace, whose tabs are of several folders, the tooltip has the folder's name.
        let group = &t.state.group;
        let folder = matches!(self.owner_of(group), Owner::Workspace(_)).then(|| self.project_name(group, cx));
        let tip = format!(
            "{}{}{}",
            folder.map(|name| format!("{name}: ")).unwrap_or_default(),
            paths::tildify(&t.info.cwd, &paths::home()),
            n.map(|n| nth_key("tab", n, cx)).unwrap_or_default()
        );
        let tip = t.status.label().map(|said| format!("{tip}  ·  {said}")).unwrap_or(tip);
        tab_look(el, active, t.state.color.as_deref(), list.color_strength)
            .tooltip(ui::tooltip(tip))
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                if e.click_count() >= 2 {
                    this.start_rename_terminal(ix, window, cx);
                } else {
                    this.activate(ix, window, cx);
                }
            }))
            .capture_any_mouse_down(cx.listener(move |this, e, window, cx| {
                if bindings::closes_tab(e, Scope::TerminalTabs, cx) {
                    cx.stop_propagation();
                    this.close_terminal(ix, window, cx);
                }
            }))
            .child(name.draw(active))
            .children(ui::status_dots(self.tally(&[ix], cx)))
            .children(process.map(|p| div().flex_none().text_size(px(11.5)).text_color(c(theme::AMBER)).child(p)))
            .child(tab_close(&id, active, bindings::tip("Close terminal", "closeTab", cx)).on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.close_terminal(ix, window, cx);
            })))
    }

    /// A tab (`el`) that holds several terminals: its name, how many there are, and what their programs do.
    fn shared_tab(&self, el: Stateful<Div>, tab: &[usize], active: bool, n: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let strength = cx.global::<Settings>().file.terminal_list.color_strength;
        let first = self.terminals[tab[0]].read(cx);
        let id = first.state.id.clone();
        let name = match &self.rename {
            Some(Rename::Split(rid, input)) if *rid == id => TabName::Input(input.clone()),
            _ => TabName::Text(self.tab_label(tab, cx)),
        };
        let names: Vec<String> = tab.iter().map(|&ix| self.terminals[ix].read(cx).tab_name()).collect();
        let tip = format!("{}{}", names.join(", "), nth_key("tab", n, cx));
        let shows = self.tab_shows(tab, cx);
        let (rename, close, pressed) = (id.clone(), id.clone(), id.clone());
        tab_look(el, active, first.state.color.as_deref(), strength)
            .tooltip(ui::tooltip(tip))
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                if e.click_count() >= 2 {
                    this.start_rename_split(&rename, window, cx);
                } else if let Some(ix) = shows {
                    this.activate(ix, window, cx);
                }
            }))
            .capture_any_mouse_down(cx.listener(move |this, e, window, cx| {
                if bindings::closes_tab(e, Scope::TerminalTabs, cx) {
                    cx.stop_propagation();
                    this.close_tab_of(&pressed, window, cx);
                }
            }))
            .child(name.draw(active))
            .child(div().flex_none().text_size(px(11.5)).text_color(c(theme::FAINT)).child(tab.len().to_string()))
            .children(ui::status_dots(self.tally(tab, cx)))
            .child(tab_close(&id, active, format!("Close the tab and its {} terminals", tab.len())).on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.close_tab_of(&close, window, cx);
            })))
    }

    /// The terminal and, with files open, the editor: on either side of it, or across the window
    /// above or below it, with a divider to drag between them.
    fn render_work_area(
        &self,
        terminal: AnyElement,
        editor: Entity<EditorArea>,
        has_editor: bool,
        layout: &crate::store::Layout,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let at = self.editor_position(cx);
        let stacked = at.stacked();
        let terminal = div().flex_1().when(stacked, |d| d.min_h(px(120.)).w_full()).when(!stacked, |d| d.min_w(px(200.)).h_full()).child(terminal);
        let area = div().flex().flex_1().min_w_0().min_h_0().h_full().when(stacked, |d| d.flex_col());
        if !has_editor {
            return area.child(terminal).into_any_element();
        }
        let editor = div()
            .relative()
            // In a low window it gives way to the terminal, whose last rows, with the prompt, would be cut off.
            .when(stacked, |d| d.h(relative(layout.editor_height)).min_h(px(120.)).w_full())
            .when(!stacked, |d| d.flex_none().w(relative(layout.editor_fraction)).min_w(px(240.)).h_full())
            .on_drop(cx.listener(|this, p: &ExternalPaths, window, cx| this.open_dropped(p.paths(), window, cx)))
            .child(editor)
            .children(ui::drop_light(cx));
        let divider = if stacked {
            ui::splitter_h("split-editor").on_mouse_down(MouseButton::Left, cx.listener(|this, e, window, cx| this.start_drag("editor-height", e, window, cx)))
        } else {
            ui::splitter("split-editor").on_mouse_down(MouseButton::Left, cx.listener(|this, e, window, cx| this.start_drag("editor", e, window, cx)))
        };
        if at.editor_first() { area.child(editor).child(divider).child(terminal) } else { area.child(terminal).child(divider).child(editor) }.into_any_element()
    }

    fn start_drag(&mut self, kind: &'static str, e: &MouseDownEvent, window: &Window, cx: &App) {
        let x = f32::from(e.position.x);
        let rail = self.rail_width(cx);
        let l = &self.ws.layout;
        // Right or down makes an editor that comes first larger, and one that comes last smaller.
        let grows = if self.editor_position(cx).editor_first() { 1. } else { -1. };
        self.drag = Some(match kind {
            "rail" => Drag::Rail { x0: x, w0: l.rail_width },
            "panel" => Drag::Panel { x0: x, w0: l.panel_width },
            "subtabs" => {
                // As wide as it is drawn: in a narrow window that is less than was saved.
                let w0 = f32::from(self.pane_scroll.bounds().size.width);
                let most = (w0 + f32::from(self.split_bounds.get().size.width)) * panes::LIST_MOST;
                Drag::Subtabs { x0: x, w0, most: most.clamp(*SUBTABS_WIDTH.start(), *SUBTABS_WIDTH.end()) }
            }
            "editor-height" => {
                let used = self.title_height(cx) + 5.;
                let total = (f32::from(window.viewport_size().height) - used).max(200.);
                Drag::EditorHeight { y0: f32::from(e.position.y), f0: l.editor_height, total, down: grows }
            }
            _ => {
                let used = rail + if l.panel.is_some() { l.panel_width + 5. } else { 0. } + 10.;
                Drag::Editor { x0: x, f0: l.editor_fraction, total: (f32::from(window.viewport_size().width) - used).max(300.), right: grows }
            }
        });
    }

    fn drag_move(&mut self, e: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.clone() else { return };
        if e.pressed_button != Some(MouseButton::Left) {
            self.drag = None;
            self.save(cx);
            return;
        }
        let x = f32::from(e.position.x);
        let l = &mut self.ws.layout;
        match drag {
            Drag::Rail { x0, w0 } => l.rail_width = (w0 + x - x0).clamp(150., 420.),
            Drag::Panel { x0, w0 } => l.panel_width = (w0 + x - x0).clamp(180., 640.),
            Drag::Editor { x0, f0, total, right } => l.editor_fraction = (f0 + right * (x - x0) / total).clamp(0.15, 0.85),
            Drag::EditorHeight { y0, f0, total, down } => l.editor_height = (f0 + down * (f32::from(e.position.y) - y0) / total).clamp(0.15, 0.85),
            Drag::Subtabs { x0, w0, most } => l.subtabs_width = (w0 + x0 - x).clamp(*SUBTABS_WIDTH.start(), most),
            Drag::Pane { a, b, x0, share, each } => self.ws.splits.iter_mut().for_each(|split| split.set_share(&a, &b, share + (x - x0) * each)),
        }
        cx.notify();
    }
}

impl Render for WorkspaceView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Before anything is drawn: this window's accent is its project's colour.
        theme::set_accent(self.accent(cx));
        if !cx.has_active_drag() {
            // A drag let go outside the lists and the tab bar leaves no mark behind.
            self.rail_drop = None;
            self.tab_drop = None;
            self.pane_drop = None;
        }
        let layout = self.ws.layout.clone();
        let panel = self.pane.panel;
        let terminal: AnyElement = match (self.active.and_then(|i| self.terminals.get(i)), self.shown_split(cx)) {
            (Some(_), Some(split)) => self.render_split(&split, cx),
            (Some(t), None) => t.clone().into_any_element(),
            (None, _) => self.render_empty(cx),
        };
        let terminal = div().size_full().flex().flex_col().child(self.render_tab_bar(cx)).child(div().flex_1().min_h_0().child(terminal)).into_any_element();
        let editor = self.pane.editor.clone();
        let has_editor = !editor.read(cx).is_empty();
        let titlebar = self.render_titlebar(window, cx);
        // The projects: a list on the left (perhaps collapsed to squares), or on top, drawn with the title bar.
        let top = self.projects_on_top(cx);
        let collapsed = self.ws.layout.rail_collapsed;
        let rail = match (top, collapsed) {
            (true, _) => None,
            (false, true) => Some(self.render_rail_collapsed(cx)),
            (false, false) => Some(self.render_rail(cx)),
        };
        // In the corner, one above the other.
        let (update, notice) = (self.render_update(cx), self.render_notice(cx));
        let corner = (update.is_some() || notice.is_some())
            .then(|| div().absolute().bottom(px(16.)).right(px(16.)).flex().flex_col().items_end().gap(px(10.)).children(update).children(notice));
        // Under the title bar, and cut off at the window's edge while it slides in.
        let remote = self.remote.as_ref().map(|(panel, _)| div().absolute().top(px(self.title_height(cx))).bottom_0().right_0().child(panel.clone()));
        let page = self.settings_page.clone().filter(|_| self.settings_open);
        // A mouse button pressed for a new binding doesn't run the one it has.
        let choosing = page.as_ref().is_some_and(|p| p.read(cx).is_choosing(cx));
        let task_form = self.render_task_form(cx);
        let palette = self.palette.as_ref().map(|p| {
            div()
                .id("palette-backdrop")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .flex()
                .justify_center()
                .pt(px(64.))
                .bg(hsla(0., 0., 0., 0.3))
                .occlude()
                .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| this.close_palette(window, cx)))
                .child(div().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(p.view.clone()))
        });
        div()
            .id("workspace")
            .key_context("Workspace")
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(c(theme::BG))
            .text_color(c(theme::TEXT))
            .text_size(px(13.))
            .on_action(cx.listener(Self::on_new_terminal))
            .on_action(cx.listener(Self::on_new_terminal_in_folder))
            .on_action(cx.listener(Self::on_new_project))
            .on_action(cx.listener(Self::on_new_text_file))
            .on_action(cx.listener(Self::on_close_tab))
            .on_action(cx.listener(Self::on_close_window))
            .on_action(cx.listener(Self::on_save))
            .on_action(cx.listener(Self::focus_terminal))
            .on_action(cx.listener(|this, _: &ToggleFiles, window, cx| this.toggle_panel(Panel::Files, window, cx)))
            .on_action(cx.listener(|this, _: &ToggleGit, window, cx| this.toggle_panel(Panel::Git, window, cx)))
            .on_action(cx.listener(|this, _: &ToggleRemote, window, cx| this.toggle_remote(window, cx)))
            .on_action(cx.listener(|this, _: &NextTerminal, window, cx| this.cycle(1, window, cx)))
            .on_action(cx.listener(|this, _: &SplitTerminal, _, cx| this.split(cx)))
            .on_action(cx.listener(|this, _: &ToggleChat, window, cx| this.toggle_chat(window, cx)))
            .on_action(cx.listener(|this, _: &NextPane, window, cx| this.step_pane(1, window, cx)))
            .on_action(cx.listener(|this, _: &PrevPane, window, cx| this.step_pane(-1, window, cx)))
            .on_action(cx.listener(|this, _: &OwnTab, _, cx| {
                if let Some(id) = this.active_id(cx) {
                    this.own_tab(&id, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &PrevTerminal, window, cx| this.cycle(-1, window, cx)))
            .on_action(cx.listener(|this, _: &NextProject, window, cx| this.cycle_project(1, window, cx)))
            .on_action(cx.listener(|this, _: &PrevProject, window, cx| this.cycle_project(-1, window, cx)))
            .on_action(|a: &RunCommand, window, cx| bindings::run(&a.id, window, cx))
            .on_action(cx.listener(|this, a: &SelectTerminal, window, cx| this.select_nth(a.index, window, cx)))
            .on_action(cx.listener(|this, a: &SelectProject, window, cx| this.select_project_nth(a.index, window, cx)))
            .on_action(cx.listener(|this, _: &CommandPalette, window, cx| this.open_palette(PaletteMode::Commands, window, cx)))
            .on_action(cx.listener(|this, _: &QuickOpen, window, cx| this.open_palette(PaletteMode::Open, window, cx)))
            .on_action(cx.listener(|this, _: &FormatDocument, window, cx| this.format_document(window, cx)))
            .on_action(cx.listener(|this, _: &GoToDefinition, window, cx| this.pane.editor.update(cx, |ed, cx| ed.go_to_definition(window, cx))))
            .on_action(cx.listener(|this, _: &Fold, _, cx| this.pane.editor.update(cx, |ed, cx| ed.fold(Blocks::fold, cx))))
            .on_action(cx.listener(|this, _: &Unfold, _, cx| this.pane.editor.update(cx, |ed, cx| ed.fold(Blocks::unfold, cx))))
            .on_action(cx.listener(|this, _: &FoldAll, _, cx| this.pane.editor.update(cx, |ed, cx| ed.fold(Blocks::fold_all, cx))))
            .on_action(cx.listener(|this, _: &UnfoldAll, _, cx| this.pane.editor.update(cx, |ed, cx| ed.fold(Blocks::unfold_all, cx))))
            .on_action(cx.listener(|this, _: &ToggleRendered, window, cx| this.pane.editor.update(cx, |ed, cx| ed.toggle_rendered(window, cx))))
            .on_action(cx.listener(|this, _: &ToggleSidebar, window, cx| this.toggle_sidebar(window, cx)))
            .on_action(cx.listener(|this, _: &ToggleFocusMode, window, cx| this.toggle_focus_mode(window, cx)))
            .on_action(cx.listener(|this, _: &AddTask, window, cx| this.add_task(window, cx)))
            .on_action(cx.listener(|this, _: &SwitchTask, window, cx| this.switch_task(window, cx)))
            .on_action(cx.listener(|this, _: &ClearTerminal, _, cx| {
                if let Some(t) = this.active.and_then(|i| this.terminals.get(i)).cloned() {
                    t.update(cx, |t, cx| t.clear(cx));
                }
            }))
            .on_action(cx.listener(|this, _: &FontBigger, _, cx| {
                let s = cx.global::<Settings>().font_size + 1.;
                this.set_font_size(s, cx)
            }))
            .on_action(cx.listener(|this, _: &FontSmaller, _, cx| {
                let s = cx.global::<Settings>().font_size - 1.;
                this.set_font_size(s, cx)
            }))
            .on_action(cx.listener(|this, _: &FontReset, _, cx| {
                let s = cx.global::<Settings>().file.font_size;
                this.set_font_size(s, cx)
            }))
            .on_action(cx.listener(|this, _: &RenameWorkspace, window, cx| this.start_rename_workspace(window, cx)))
            .on_action(cx.listener(|_, _: &Minimize, window, _| window.minimize_window()))
            .on_action(cx.listener(|_, _: &Zoom, window, _| window.zoom_window()))
            // Here rather than in the terminal, which hears of keys only while it has focus: a ⌘-clicked file
            // opens in the editor and takes it, with ⌘ still down.
            .on_modifiers_changed(cx.listener(|this, e: &ModifiersChangedEvent, window, cx| this.hover_links(e.modifiers.platform, window, cx)))
            .on_mouse_move(cx.listener(Self::drag_move))
            .on_drag_move(|e: &DragMoveEvent<ExternalPaths>, window, cx| ui::notice_pointer(&e.event, window, cx))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.drag.take().is_some() {
                        this.save(cx);
                    }
                }),
            )
            .child(titlebar)
            .when_some(page, |d, page| d.child(div().flex_1().min_h_0().child(page)))
            .when(!self.settings_open, |d| {
                d.child(
                    div()
                        .flex()
                        .flex_1()
                        .min_h_0()
                        .children(rail)
                        // The collapsed list has one width; only the full list can be resized.
                        .when(!top && !collapsed, |d| {
                            d.child(
                                ui::splitter("split-rail")
                                    .on_mouse_down(MouseButton::Left, cx.listener(|this, e, window, cx| this.start_drag("rail", e, window, cx))),
                            )
                        })
                        .when(!top && collapsed, |d| d.child(div().w(px(1.)).h_full().flex_none().bg(c(theme::LINE))))
                        .when(panel.is_some(), |d| {
                            d.child(div().w(px(layout.panel_width)).h_full().flex_none().bg(c(theme::RAIL)).child(match panel {
                                Some(Panel::Git) => self.pane.git.clone().into_any_element(),
                                _ => self.pane.explorer.clone().into_any_element(),
                            }))
                            .child(
                                ui::splitter("split-panel")
                                    .on_mouse_down(MouseButton::Left, cx.listener(|this, e, window, cx| this.start_drag("panel", e, window, cx))),
                            )
                        })
                        .child(self.render_work_area(terminal, editor, has_editor, &layout, cx)),
                )
            })
            .when(!choosing, |d| d.child(bindings::layer(Scope::Anywhere, |_, _| {})))
            .children(remote)
            .children(corner)
            .children(task_form)
            .children(palette)
    }
}

/// The key for the nth project or tab, after its name in a tooltip.
fn nth_key(kind: &str, n: usize, cx: &App) -> String {
    bindings::shortcut(&format!("{kind}{}", n + 1), cx).map(|keys| format!("  ({keys})")).unwrap_or_default()
}

/// What closing these terminals ends, for the question asked first.
fn ended(terminals: &[Entity<TerminalView>], cx: &App) -> String {
    let running: Vec<String> = terminals.iter().filter_map(|t| t.read(cx).info.process.clone()).collect();
    match running.len() {
        0 => "Their shells will be ended.".to_string(),
        1 => format!("{} is still running and will be stopped.", running[0]),
        _ => format!("{} are still running and will be stopped.", running.join(", ")),
    }
}

// ---------- menus for terminals and groups ----------

/// A menu click that runs `f` on the workspace.
fn on_ws(
    ws: &WeakEntity<WorkspaceView>,
    f: impl Fn(&mut WorkspaceView, &mut Window, &mut Context<WorkspaceView>) + 'static,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let ws = ws.clone();
    move |_, window, cx| {
        let _ = ws.update(cx, |v, cx| f(v, window, cx));
    }
}

/// A tab's name, or the field to change it.
enum TabName {
    Text(String),
    Input(Entity<InputState>),
}

impl TabName {
    fn draw(self, active: bool) -> Div {
        match self {
            TabName::Text(name) => div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::MEDIUM)
                .text_color(if active { c(theme::TEXT) } else { c(theme::MUTED) })
                .child(name),
            TabName::Input(input) => div().flex_1().min_w(px(100.)).child(Input::new(&input).xsmall()),
        }
    }
}

/// How a tab looks, with the terminal's colour, which tints it as it does a row in the list.
fn tab_look(el: Stateful<Div>, active: bool, color: Option<&str>, k: f32) -> Stateful<Div> {
    let (idle, hover, shown) = match color.and_then(theme::tab_color) {
        Some(tk) => (Some(theme::ca(tk, k)), theme::ca(tk, (k * 1.45).min(1.)), theme::ca(tk, (k * 2.).min(1.))),
        None => (None, c(theme::HOVER), c(theme::RAISED)),
    };
    el.group("tab-item")
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .rounded(px(7.))
        .when_some(idle.filter(|_| !active), |d, bg| d.bg(bg))
        .when(active, |d| d.bg(shown))
        .when(!active, |d| d.hover(move |s| s.bg(hover)))
}

/// The button that closes a tab, shown on the active one and on the one under the pointer.
fn tab_close(id: &str, active: bool, tip: impl Into<SharedString>) -> Stateful<Div> {
    div()
        .id(SharedString::from(format!("tab-close-{id}")))
        .size(px(18.))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .rounded(px(5.))
        .when(!active, |d| d.invisible().group_hover("tab-item", |s| s.visible()))
        .hover(|s| s.bg(c(theme::LINE_STRONG)))
        .tooltip(ui::tooltip(tip))
        .child(ui::icon("icons/close.svg", 13.))
}

/// Where `at` puts a dragged item if `target` is what it is over.
fn mark(at: &DropAt, target: &Target) -> Option<Side> {
    at.as_ref().filter(|(t, _)| t == target).map(|(_, side)| *side)
}

/// Shows where a dragged item would go: a line just before or after a row (or, `across`, a tab),
/// or a tint over it for "into".
fn drop_mark<E: ParentElement + Styled>(el: E, side: Option<Side>, across: bool) -> E {
    let line = || {
        let d = div().absolute().rounded(px(1.)).bg(c(theme::AMBER));
        if across { d.top(px(4.)).bottom(px(4.)).w(px(2.)) } else { d.left(px(4.)).right(px(4.)).h(px(2.)) }
    };
    match side {
        Some(Side::Before) => el.child(if across { line().left(px(-3.)) } else { line().top(px(-2.)) }),
        Some(Side::After) => el.child(if across { line().right(px(-3.)) } else { line().bottom(px(-2.)) }),
        Some(Side::Into) => el.bg(theme::ca(theme::AMBER, 0.16)),
        None => el,
    }
}

/// A project or a task in the row along the top: an equal share of its width, whatever its name.
fn share(el: Stateful<Div>, active: bool) -> Stateful<Div> {
    el.relative()
        .flex()
        .flex_1()
        .min_w(px(LEAST_SHARE))
        .items_center()
        .h(px(28.))
        .pl(px(10.))
        .pr(px(3.))
        .rounded(px(7.))
        .when(active, |d| d.bg(c(theme::RAISED)).child(div().absolute().left(px(10.)).right(px(10.)).bottom_0().h(px(2.)).rounded(px(1.)).bg(c(theme::AMBER))))
        .when(!active, |d| d.hover(|s| s.bg(c(theme::HOVER))))
}

/// What a share of the row along the top says, in its middle; its menu's button is at its end.
fn share_middle() -> Div {
    div().flex().flex_1().min_w_0().items_center().justify_center().gap(px(7.))
}

fn swatch(name: Option<&str>) -> Div {
    let d = div().size(px(10.)).flex_none().rounded_full();
    match name.and_then(theme::tab_color) {
        Some(tk) => d.bg(c(tk)),
        None => d.border_1().border_color(c(theme::FAINT)),
    }
}

/// The colour what runs in a project is written in: the project's own, or the theme's accent when it has none. Not the
/// window's accent, which is the shown project's colour and would give every project's row that one colour.
fn hue(name: Option<&str>) -> Hsla {
    rgb(hue_rgb(name)).into()
}

fn hue_rgb(name: Option<&str>) -> u32 {
    name.and_then(theme::tab_color).map(theme::hex).unwrap_or_else(theme::own_accent)
}

/// The chevron before a section's name.
fn section_chevron(section: &Section) -> Div {
    let icon = if section.collapsed { "icons/chevron-right.svg" } else { "icons/chevron-down.svg" };
    div().flex_none().text_color(c(theme::FAINT)).child(ui::icon(icon, 12.))
}

fn section_tip(section: &Section) -> &'static str {
    if section.collapsed { "Show this section's projects" } else { "Hide this section's projects" }
}

fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    chars.next().map(|f| f.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// What a colour menu does with the colour picked (None for no colour).
type PickColor = Rc<dyn Fn(Option<String>, &mut Window, &mut App)>;

/// "None" and each colour, with a swatch; the current one is checked.
fn color_items(mut menu: PopupMenu, current: Option<String>, pick: PickColor) -> PopupMenu {
    for name in std::iter::once(None).chain(TAB_COLORS.iter().map(|c| Some(c.to_string()))) {
        let label = name.as_deref().map(capitalize).unwrap_or_else(|| "None".into());
        let shown = name.clone();
        let chosen = name.clone();
        let pick = pick.clone();
        menu = menu.item(
            PopupMenuItem::element(move |_, _| div().flex().items_center().gap(px(8.)).child(swatch(shown.as_deref())).child(label.clone()))
                .checked(current == name)
                .on_click(move |_, window, cx| pick(chosen.clone(), window, cx)),
        );
    }
    menu
}

/// A tab's menu: rename, copy its path, colour it, and move it to another project.
fn terminal_menu(ws: WeakEntity<WorkspaceView>, id: String, menu: PopupMenu, window: &mut Window, cx: &mut Context<PopupMenu>) -> PopupMenu {
    let Some(view) = ws.upgrade() else { return menu };
    /// The terminal's tab: one it shares, its own on screen, or its own behind another.
    enum Place {
        Shared,
        Shown,
        Other,
    }
    let (color, group, groups, project_grouped, place) = {
        let v = view.read(cx);
        let Some(ix) = v.term_ix(&id, cx) else { return menu };
        let t = v.terminals[ix].read(cx);
        let root = t.root();
        // A workspace's folders are projects as they are.
        let free = |g: &Option<String>| !v.in_workspace(g);
        let same: Vec<Option<String>> =
            v.terminals.iter().map(|x| x.read(cx)).filter(|x| x.root() == root).map(|x| x.state.group.clone()).filter(free).collect();
        let grouped = !free(&t.state.group) || same.iter().all(|g| g.is_some() && *g == same[0]);
        let groups: Vec<(String, String, Option<String>)> =
            v.ws.groups.iter().map(|g| (g.id.clone(), v.project_name(&Some(g.id.clone()), cx), v.ws.color_of(g).map(String::from))).collect();
        let shares = v.split_of(&id).is_some();
        let place = if shares {
            Place::Shared
        } else if v.active == Some(ix) {
            Place::Shown
        } else {
            Place::Other
        };
        (t.state.color.clone(), t.state.group.clone(), groups, grouped, place)
    };
    let i = id.clone();
    let mut menu = menu.item(PopupMenuItem::new("Rename…").on_click(on_ws(&ws, move |v, _, cx| v.rename_terminal_by_id(&i, cx))));
    let i = id.clone();
    menu = menu.item(PopupMenuItem::new("Copy path").on_click(on_ws(&ws, move |v, _, cx| v.copy_path(&i, cx))));
    let i = id.clone();
    menu = menu.item(PopupMenuItem::new("Show in Finder").on_click(on_ws(&ws, move |v, _, cx| v.reveal_terminal(&i, cx)))).separator();
    let i = id.clone();
    menu = match place {
        // One of the terminals in a tab.
        Place::Shared => menu.item(PopupMenuItem::new("Move to its own tab").on_click(on_ws(&ws, move |v, _, cx| v.own_tab(&i, cx)))),
        Place::Shown => menu.item(PopupMenuItem::new("Split terminal").on_click(on_ws(&ws, move |v, _, cx| v.split(cx)))),
        Place::Other => menu.item(PopupMenuItem::new("Move into the shown tab").on_click(on_ws(&ws, move |v, _, cx| v.join_shown_tab(&i, cx)))),
    }
    .separator();

    let (w, i) = (ws.clone(), id.clone());
    let pick: PickColor = Rc::new(move |color, _, cx| {
        let _ = w.update(cx, |v, cx| v.set_tab_color(&i, color, cx));
    });
    menu = menu.submenu("Colour", window, cx, move |m, _, _| color_items(m, color.clone(), pick.clone())).separator();

    if !project_grouped {
        let i = id.clone();
        menu = menu.item(PopupMenuItem::new("Make this folder's terminals a project").on_click(on_ws(&ws, move |v, _, cx| v.group_project(&i, cx))));
    }
    let (w, i, current) = (ws.clone(), id.clone(), group.clone());
    menu = menu.submenu("Move to project", window, cx, move |mut m, _, _| {
        for (gid, name, color) in groups.iter().filter(|(gid, ..)| Some(gid) != current.as_ref()) {
            let (gid, name, color) = (gid.clone(), name.clone(), color.clone());
            let i = i.clone();
            m = m.item(
                PopupMenuItem::element(move |_, _| div().flex().items_center().gap(px(8.)).child(swatch(color.as_deref())).child(name.clone()))
                    .on_click(on_ws(&w, move |v, _, cx| v.move_to_group(&i, Some(gid.clone()), cx))),
            );
        }
        if groups.iter().any(|(gid, ..)| Some(gid) != current.as_ref()) {
            m = m.separator();
        }
        let i = i.clone();
        m.item(PopupMenuItem::new("New project…").on_click(on_ws(&w, move |v, _, cx| v.move_to_new_group(&i, cx))))
    });
    if group.is_some() {
        let i = id.clone();
        menu = menu.item(PopupMenuItem::new("Remove from project").on_click(on_ws(&ws, move |v, _, cx| v.move_to_group(&i, None, cx))));
    }
    let i = id.clone();
    menu.separator().item(PopupMenuItem::new("Close terminal").on_click(on_ws(&ws, move |v, _, cx| v.close_terminal_by_id(&i, cx))))
}

/// The menu of a row of the project list.
fn owner_menu(ws: WeakEntity<WorkspaceView>, owner: Owner, menu: PopupMenu, window: &mut Window, cx: &mut Context<PopupMenu>) -> PopupMenu {
    match owner {
        Owner::Project(project) => project_menu(ws, project, menu, window, cx),
        Owner::Workspace(sid) => workspace_menu(ws, sid, menu, window, cx),
    }
}

/// A project's menu: a group's, or for the terminals in no group the same items (renaming or
/// colouring them makes them a group).
fn project_menu(ws: WeakEntity<WorkspaceView>, project: Option<String>, menu: PopupMenu, window: &mut Window, cx: &mut Context<PopupMenu>) -> PopupMenu {
    if let Some(gid) = project {
        return group_menu(ws, gid, menu, window, cx);
    }
    let Some(view) = ws.upgrade() else { return menu };
    let count = view.read(cx).project_members(&None, cx).len();
    let mut menu = menu.item(PopupMenuItem::new("Rename project…").on_click(on_ws(&ws, |v, _, cx| v.rename_project(None, cx))));
    menu = menu.item(PopupMenuItem::new("Copy path").on_click(on_ws(&ws, |v, _, cx| v.copy_project_path(&None, cx))));
    let w = ws.clone();
    let pick: PickColor = Rc::new(move |color, _, cx| {
        let _ = w.update(cx, |v, cx| v.color_project(None, color, cx));
    });
    menu = menu.submenu("Colour", window, cx, move |m, _, _| color_items(m, None, pick.clone()));
    menu = section_items(&ws, Owner::Project(None), menu, window, cx);
    menu = menu.item(PopupMenuItem::new("New terminal").on_click(on_ws(&ws, |v, _, cx| v.new_terminal_in_project(None, cx))));
    close_items(&ws, Owner::Project(None), count, menu.separator())
}

fn group_menu(ws: WeakEntity<WorkspaceView>, gid: String, menu: PopupMenu, window: &mut Window, cx: &mut Context<PopupMenu>) -> PopupMenu {
    let Some(view) = ws.upgrade() else { return menu };
    let Some((color, count)) = ({
        let v = view.read(cx);
        v.ws.groups.iter().find(|g| g.id == gid).map(|g| (g.color.clone(), v.group_members(&gid, cx).len()))
    }) else {
        return menu;
    };
    let g = gid.clone();
    let mut menu = menu.item(PopupMenuItem::new("Rename project…").on_click(on_ws(&ws, move |v, _, cx| {
        let g = g.clone();
        v.later(cx, move |v, window, cx| v.start_rename_group(&g, window, cx));
    })));
    let g = gid.clone();
    menu = menu.item(PopupMenuItem::new("Copy path").on_click(on_ws(&ws, move |v, _, cx| v.copy_project_path(&Some(g.clone()), cx))));
    let (w, g) = (ws.clone(), gid.clone());
    let pick: PickColor = Rc::new(move |color, _, cx| {
        let _ = w.update(cx, |v, cx| v.set_group_color(&g, color, cx));
    });
    menu = menu.submenu("Colour", window, cx, move |m, _, _| color_items(m, color.clone(), pick.clone()));
    menu = section_items(&ws, Owner::Project(Some(gid.clone())), menu, window, cx);
    let g = gid.clone();
    menu = menu.item(PopupMenuItem::new("New terminal").on_click(on_ws(&ws, move |v, _, cx| v.new_terminal_in_group(&g, cx)))).separator();
    close_items(&ws, Owner::Project(Some(gid)), count, menu)
}

/// A workspace's menu: a project's, with a terminal in one of its folders and its file to read.
fn workspace_menu(ws: WeakEntity<WorkspaceView>, sid: String, menu: PopupMenu, window: &mut Window, cx: &mut Context<PopupMenu>) -> PopupMenu {
    let Some(view) = ws.upgrade() else { return menu };
    let v = view.read(cx);
    let Some((color, Some(file))) = v.ws.sections.iter().find(|s| s.id == sid).map(|s| (s.color.clone(), s.file.clone())) else { return menu };
    let count = v.section_members(&sid, cx).len();
    let folders: Vec<(String, String)> = v.folders_of(&sid).map(|g| (g.id.clone(), g.name.clone())).collect();
    // Run once the menu has closed, which would otherwise take the keyboard back.
    let there = |f: fn(&mut WorkspaceView, &str, &mut Window, &mut Context<WorkspaceView>)| {
        let s = sid.clone();
        on_ws(&ws, move |v, _, cx| {
            let s = s.clone();
            v.later(cx, move |v, window, cx| f(v, &s, window, cx));
        })
    };
    let mut menu = menu.item(PopupMenuItem::new("Rename workspace…").on_click(there(|v, s, window, cx| v.start_rename_section(s, window, cx))));
    let (w, s) = (ws.clone(), sid.clone());
    let pick: PickColor = Rc::new(move |color, _, cx| {
        let _ = w.update(cx, |v, cx| v.set_workspace_color(&s, color, cx));
    });
    let new_terminal = there(|v, s, window, cx| v.show_with_new_terminal(s, window, cx));
    menu = menu.submenu("Colour", window, cx, move |m, _, _| color_items(m, color.clone(), pick.clone()));
    menu = section_items(&ws, Owner::Workspace(sid.clone()), menu, window, cx);
    menu = menu.item(PopupMenuItem::new("New terminal").on_click(new_terminal));
    if folders.len() > 1 {
        let (w, s) = (ws.clone(), sid.clone());
        menu = menu.submenu("New terminal in", window, cx, move |m, _, _| {
            folders.iter().fold(m, |m, (gid, name)| {
                let (s, gid) = (s.clone(), gid.clone());
                m.item(PopupMenuItem::new(name.clone()).on_click(on_ws(&w, move |v, _, cx| {
                    let (s, gid) = (s.clone(), gid.clone());
                    v.later(cx, move |v, window, cx| {
                        v.select_workspace(&s, window, cx);
                        v.new_terminal_in_folder(gid, cx);
                    });
                })))
            })
        });
    }
    let s = sid.clone();
    menu = menu.item(PopupMenuItem::new("Open workspace file").on_click(on_ws(&ws, move |v, _, cx| {
        // Beside its own folders, not among the files of the project on screen.
        let (s, file) = (s.clone(), file.clone());
        v.later(cx, move |v, window, cx| {
            v.select_workspace(&s, window, cx);
            v.open_file(file, None, cx);
        });
    })));
    close_items(&ws, Owner::Workspace(sid), count, menu.separator())
}

/// The end of a project's or workspace's menu: close its `count` terminals, which keeps it in the list, or close it.
fn close_items(ws: &WeakEntity<WorkspaceView>, owner: Owner, count: usize, menu: PopupMenu) -> PopupMenu {
    let close = if matches!(owner, Owner::Workspace(_)) { "Close workspace" } else { "Close project" };
    let item = |label: String, remove: bool| {
        let owner = owner.clone();
        PopupMenuItem::new(label).on_click(on_ws(ws, move |v, _, cx| {
            let owner = owner.clone();
            v.later(cx, move |v, window, cx| match owner {
                Owner::Project(project) => v.close_project(project, remove, window, cx),
                Owner::Workspace(sid) => v.close_workspace(&sid, remove, window, cx),
            });
        }))
    };
    let menu = match count {
        0 => menu,
        1 => menu.item(item("Close terminal".into(), false)),
        n => menu.item(item(format!("Close {n} terminals"), false)),
    };
    menu.item(item(close.into(), true))
}

/// A project's or workspace's "Move to section" (the sections there are, and a new one) and "Remove from section".
fn section_items(ws: &WeakEntity<WorkspaceView>, entry: Owner, mut menu: PopupMenu, window: &mut Window, cx: &mut Context<PopupMenu>) -> PopupMenu {
    let Some(view) = ws.upgrade() else { return menu };
    let (current, others) = {
        let v = view.read(cx);
        let current = v.heading_of(&entry);
        let others: Vec<(String, String)> =
            v.sections(cx).into_iter().filter(|s| s.file.is_none() && Some(&s.id) != current.as_ref()).map(|s| (s.id, s.name)).collect();
        (current, others)
    };
    let (w, e) = (ws.clone(), entry.clone());
    menu = menu.submenu("Move to section", window, cx, move |mut m, _, _| {
        for (sid, name) in &others {
            let (sid, e) = (sid.clone(), e.clone());
            m = m.item(PopupMenuItem::new(name.clone()).on_click(on_ws(&w, move |v, _, cx| v.move_to_section(e.clone(), Some(sid.clone()), cx))));
        }
        if !others.is_empty() {
            m = m.separator();
        }
        let e = e.clone();
        m.item(PopupMenuItem::new("New section…").on_click(on_ws(&w, move |v, _, cx| v.move_to_new_section(e.clone(), cx))))
    });
    if current.is_some() {
        menu = menu.item(PopupMenuItem::new("Remove from section").on_click(on_ws(ws, move |v, _, cx| v.move_to_section(entry.clone(), None, cx))));
    }
    menu
}

/// A section's menu: rename it, show or hide its projects, or remove it (its projects stay).
fn section_menu(ws: WeakEntity<WorkspaceView>, sid: String, menu: PopupMenu, cx: &App) -> PopupMenu {
    let Some(view) = ws.upgrade() else { return menu };
    let Some(collapsed) = view.read(cx).ws.sections.iter().find(|s| s.id == sid).map(|s| s.collapsed) else { return menu };
    let (rename, fold) = (sid.clone(), sid.clone());
    menu.item(PopupMenuItem::new("Rename section…").on_click(on_ws(&ws, move |v, _, cx| {
        let s = rename.clone();
        v.later(cx, move |v, window, cx| v.start_rename_section(&s, window, cx));
    })))
    .item(PopupMenuItem::new(if collapsed { "Show projects" } else { "Hide projects" }).on_click(on_ws(&ws, move |v, _, cx| v.toggle_section(&fold, cx))))
    .separator()
    .item(PopupMenuItem::new("Remove section").on_click(on_ws(&ws, move |v, _, cx| v.remove_section(&sid, cx))))
}

/// What is asked before the `n` terminals of a project or workspace close, and with `remove` it with them.
fn close_question(name: &str, n: usize, remove: bool) -> String {
    match (remove, n) {
        (false, 1) => format!("Close the terminal in {name}?"),
        (false, n) => format!("Close the {n} terminals in {name}?"),
        (true, 1) => format!("Close {name} and its terminal?"),
        (true, n) => format!("Close {name} and its {n} terminals?"),
    }
}

#[cfg(test)]
mod tests {
    // Not a glob: GPUI's own #[test] macro would replace the standard one.
    use super::{Owner, opens_empty, owner_in};
    use crate::store::{Group, Section, Workspace};
    use std::path::PathBuf;

    fn workspace() -> Workspace {
        let mut ws = Workspace::new(std::path::Path::new("/tmp/tern-ws"));
        ws.groups = vec![
            Group { id: "a1".into(), name: "argocd".into(), color: None, section: Some("s1".into()), folder: PathBuf::new(), root: None },
            Group { id: "b2".into(), name: "deploy".into(), color: None, section: Some("s1".into()), folder: PathBuf::new(), root: None },
            Group { id: "c3".into(), name: "site".into(), color: None, section: None, folder: PathBuf::new(), root: None },
            // Filed under a section that no longer exists.
            Group { id: "d4".into(), name: "old".into(), color: None, section: Some("gone".into()), folder: PathBuf::new(), root: None },
        ];
        ws.sections = vec![Section {
            id: "s1".into(),
            name: "NSDL_Deployment".into(),
            color: None,
            collapsed: false,
            file: None,
            terminals: Default::default(),
            section: None,
        }];
        ws
    }

    #[test]
    fn a_sections_projects_share_its_pane_only_when_it_has_a_file() {
        let mut ws = workspace();
        assert_eq!(owner_in(&ws, &Some("a1".into())), Owner::Project(Some("a1".into())), "a heading: each project its own");
        ws.sections[0].file = Some("/p/app.code-workspace".into());
        assert_eq!(owner_in(&ws, &Some("a1".into())), Owner::Workspace("s1".into()));
        assert_eq!(owner_in(&ws, &Some("b2".into())), Owner::Workspace("s1".into()));
        assert_eq!(owner_in(&ws, &Some("c3".into())), Owner::Project(Some("c3".into())), "in no section");
        assert_eq!(owner_in(&ws, &Some("d4".into())), Owner::Project(Some("d4".into())), "its section is gone");
        assert_eq!(owner_in(&ws, &None), Owner::Project(None));
    }

    #[test]
    fn a_window_opens_on_a_project_with_no_terminal_only_when_that_was_shown() {
        let mut ws = workspace();
        ws.terminals[0].group = Some("a1".into());
        assert_eq!(opens_empty(&ws), None, "a window with terminals opens on one");
        ws.shown = Some("b2".into());
        assert_eq!(opens_empty(&ws), Some(Owner::Project(Some("b2".into()))));
        ws.sections[0].file = Some("/p/app.code-workspace".into());
        assert_eq!(opens_empty(&ws), None, "its workspace has a terminal to show");
        ws.sections[0].file = None;
        ws.shown = Some("a1".into());
        assert_eq!(opens_empty(&ws), None, "that project has a terminal");
        ws.shown = None;
        ws.terminals.clear();
        assert_eq!(opens_empty(&ws), Some(Owner::Project(Some("a1".into()))), "no terminal at all: the first project");
        ws.groups.clear();
        assert_eq!(opens_empty(&ws), None, "and with no project either, it starts a terminal");
    }

    #[test]
    fn owner_keys_round_trip_and_keep_project_keys() {
        for owner in [Owner::Project(None), Owner::Project(Some("19a2b3".into())), Owner::Workspace("19a2c4".into())] {
            assert_eq!(Owner::from_key(&owner.key()), owner);
        }
        // Projects keep the keys older versions saved them under.
        assert_eq!(Owner::Project(Some("19a2b3".into())).key(), "19a2b3");
        assert_eq!(Owner::Project(None).key(), "");
        assert_eq!(Owner::Workspace("19a2c4".into()).key(), "section:19a2c4");
    }
}
