//! A workspace window: the terminal list, the Files and Git panels, terminals and the editor.

use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{ContextMenuExt, DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_kit::component::{Icon, IconName};
use gpui_kit::component::{Sizable, TitleBar};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::{self, *};
use crate::branches::{BranchEvent, BranchPicker};
use crate::editor::{DISK_CHECK, EditorArea, EditorEvent};
use crate::explorer::{Explorer, ExplorerEvent};
use crate::gitpanel::{GitPanel, GitPanelEvent};
use crate::paths;
use crate::settings::{self, Settings, ThemeChoice};
use crate::store::{Group, Panel, TAB_COLORS, TerminalState, Workspace, new_id};
use crate::terminal::view::{TerminalEvent, TerminalView};
use crate::theme::{self, c};
use crate::ui;

#[derive(Clone, Copy)]
enum Drag {
    Rail { x0: f32, w0: f32 },
    Panel { x0: f32, w0: f32 },
    Editor { x0: f32, f0: f32, total: f32 },
}

enum Rename {
    Workspace(Entity<InputState>),
    Terminal(String, Entity<InputState>),
    Group(String, Entity<InputState>),
}

pub struct WorkspaceView {
    ws: Workspace,
    terminals: Vec<Entity<TerminalView>>,
    active: Option<usize>,
    explorer: Entity<Explorer>,
    git: Entity<GitPanel>,
    branch: Entity<BranchPicker>,
    editor: Entity<EditorArea>,
    focus: FocusHandle,
    git_count: Option<usize>,
    drag: Option<Drag>,
    rename: Option<Rename>,
    started: bool,
    window_active: bool,
    handle: AnyWindowHandle,
    _subs: Vec<Subscription>,
    _disk: Task<()>,
}

impl WorkspaceView {
    pub fn new(ws: Workspace, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let explorer = cx.new(|cx| Explorer::new(window, cx));
        let git = cx.new(|_| GitPanel::new(ws.layout.git_tree));
        let branch = cx.new(|cx| BranchPicker::new(window, cx));
        let editor = cx.new(EditorArea::new);
        let mut subs = vec![
            cx.subscribe(&explorer, |this, _, e: &ExplorerEvent, cx| match e {
                ExplorerEvent::OpenFile(p, line) => this.open_file(p.clone(), line.map(|l| (l, 1)), cx),
                ExplorerEvent::NewTerminal(dir) => this.new_terminal_at(dir.clone(), cx),
            }),
            cx.subscribe(&git, |this, _, e: &GitPanelEvent, cx| match e {
                GitPanelEvent::OpenDiff { root, file, staged } => {
                    let (root, file, staged) = (root.clone(), file.clone(), *staged);
                    this.editor.update(cx, |ed, cx| ed.open_diff(root, file, staged, cx));
                }
                GitPanelEvent::OpenFile(p) => this.open_file(p.clone(), None, cx),
                GitPanelEvent::Count(n) => {
                    this.git_count = *n;
                    cx.notify();
                }
                GitPanelEvent::Head(label) => {
                    let label = label.clone();
                    this.branch.update(cx, |b, cx| b.set_label(label, cx));
                }
                GitPanelEvent::OpenCommitDiff { root, commit, file } => {
                    let (root, commit, file) = (root.clone(), commit.clone(), file.clone());
                    this.editor.update(cx, |ed, cx| ed.open_commit_diff(root, &commit, file, cx));
                }
                GitPanelEvent::TreeView(tree) => {
                    this.ws.layout.git_tree = *tree;
                    this.save(cx);
                }
            }),
            cx.subscribe(&branch, |this, _, e: &BranchEvent, cx| match e {
                BranchEvent::Switched => {
                    // Files, status and every terminal's branch label may have changed.
                    this.refresh_panels(cx);
                    for t in &this.terminals {
                        t.update(cx, |t, cx| t.refresh_branch(cx));
                    }
                }
            }),
            cx.subscribe(&editor, |this, _, e: &EditorEvent, cx| match e {
                EditorEvent::Changed => {
                    this.save(cx);
                    cx.notify();
                }
                EditorEvent::ActiveFile(p) => {
                    let p = p.clone();
                    this.explorer.update(cx, |ex, cx| ex.set_active_file(p, cx));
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
                if this.window_active {
                    this.refresh_panels(cx);
                    this.editor.update(cx, |ed, cx| ed.check_disk(window, cx));
                    settings::check_file(cx);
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
                    this.editor.update(cx, |ed, cx| ed.check_disk(window, cx));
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
            explorer,
            git,
            branch,
            editor,
            focus: cx.focus_handle(),
            git_count: None,
            drag: None,
            rename: None,
            started: false,
            window_active: true,
            handle: window.window_handle(),
            _subs: vec![],
            _disk: disk,
            ws,
        };

        // Start each saved terminal in its folder.
        let size = view.size_hint(window);
        let saved = if view.ws.terminals.is_empty() {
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
        view.activate(active, window, cx);

        let files = view.ws.open_files.clone();
        let active_file = view.ws.active_file.clone();
        view.editor.update(cx, |ed, cx| ed.restore(&files, active_file.as_ref(), window, cx));
        let git_open = view.ws.layout.panel == Some(Panel::Git);
        view.git.update(cx, |g, cx| g.set_visible(git_open, cx));
        view.started = true;
        view.save(cx);
        view
    }

    /// Terminal size before the first layout: the window size divided by a typical cell.
    fn size_hint(&self, window: &Window) -> (u16, u16) {
        let vp = window.viewport_size();
        let w = f32::from(vp.width) - self.ws.layout.rail_width - 40.;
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
                    self.sync_panels(cx);
                }
                self.save(cx);
                cx.notify();
            }
            TerminalEvent::CommandDone => {
                if is_active {
                    self.refresh_panels(cx);
                }
            }
            TerminalEvent::Exited => {
                if let Some(ix) = self.terminals.iter().position(|t| *t == term) {
                    self.remove_terminal(ix, cx);
                }
            }
            TerminalEvent::OpenFile { path, line, column } => self.open_file(path.clone(), line.map(|l| (l, column.unwrap_or(1))), cx),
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
        self.later(cx, move |this, window, cx| this.editor.update(cx, |ed, cx| ed.open(path, line, true, window, cx)));
    }

    // ---------- terminals ----------

    fn activate(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if ix >= self.terminals.len() {
            return;
        }
        if let Some(prev) = self.active.and_then(|i| self.terminals.get(i)).filter(|_| self.active != Some(ix)) {
            prev.update(cx, |t, cx| t.set_visible(false, cx));
        }
        self.active = Some(ix);
        let term = self.terminals[ix].clone();
        // Showing a terminal opens its group if it was collapsed.
        if let Some(gid) = term.read(cx).state.group.clone() {
            if let Some(g) = self.ws.groups.iter_mut().find(|g| g.id == gid) {
                g.collapsed = false;
            }
        }
        term.update(cx, |t, cx| t.set_visible(true, cx));
        window.focus(&term.focus_handle(cx), cx);
        self.sync_panels(cx);
        self.save(cx);
        cx.notify();
    }

    /// Point the file browser and git panel at the active terminal's project.
    fn sync_panels(&mut self, cx: &mut Context<Self>) {
        let Some(term) = self.active.and_then(|i| self.terminals.get(i)) else { return };
        let root = term.read(cx).root();
        self.explorer.update(cx, |ex, cx| ex.set_root(root.clone(), cx));
        self.branch.update(cx, |b, cx| b.set_root(root.clone(), cx));
        self.git.update(cx, |g, cx| g.set_root(root, cx));
    }

    /// A command finished or the window came forward: files and git status may have changed.
    fn refresh_panels(&mut self, cx: &mut Context<Self>) {
        self.git.update(cx, |g, cx| g.refresh(cx));
        if self.ws.layout.panel == Some(Panel::Files) {
            self.explorer.update(cx, |ex, cx| ex.refresh(cx));
        }
    }

    fn new_terminal_at(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        self.new_terminal_in(dir, None, cx);
    }

    /// Open a terminal after the active one, optionally in a group, and show it.
    fn new_terminal_in(&mut self, dir: PathBuf, group: Option<String>, cx: &mut Context<Self>) {
        let size = self.active.and_then(|i| self.terminals.get(i)).and_then(|t| t.read(cx).grid_size()).unwrap_or((100, 30));
        let state = TerminalState { group, ..TerminalState::new(dir) };
        let (term, sub) = self.spawn_terminal(state, size, cx);
        self._subs.push(sub);
        let at = self.active.map(|a| a + 1).unwrap_or(self.terminals.len());
        self.terminals.insert(at, term.clone());
        self.reorder(cx);
        self.later(cx, move |this, window, cx| {
            if let Some(ix) = this.terminals.iter().position(|t| *t == term) {
                this.activate(ix, window, cx);
            }
        });
    }

    fn active_group(&self, cx: &App) -> Option<String> {
        self.active.and_then(|i| self.terminals.get(i)).and_then(|t| t.read(cx).state.group.clone())
    }

    fn current_dir(&self, cx: &App) -> PathBuf {
        self.active
            .and_then(|i| self.terminals.get(i))
            .map(|t| t.read(cx).info.cwd.clone())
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
        // Dropping the view ends its shell.
        self.terminals.remove(ix);
        self.prune_groups(cx);
        let was_active = self.active == Some(ix);
        self.active = match self.active {
            _ if self.terminals.is_empty() => None,
            Some(a) if a > ix => Some(a - 1),
            Some(a) if a == ix => Some(ix.min(self.terminals.len() - 1)),
            other => other,
        };
        if was_active {
            if let Some(a) = self.active {
                self.later(cx, move |this, window, cx| this.activate(a, window, cx));
            }
        }
        self.save(cx);
        cx.notify();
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

    fn create_group(&mut self, name: String) -> String {
        let used: Vec<Option<String>> = self.ws.groups.iter().map(|g| g.color.clone()).collect();
        let group = Group { id: new_id(), name, color: Some(theme::next_group_color(&used)), collapsed: false };
        let id = group.id.clone();
        self.ws.groups.push(group);
        id
    }

    /// Put every terminal in this terminal's project (same git repository, or same folder outside
    /// one) into one group: the group one of them is already in, or a new one named after the project.
    fn group_project(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(ix) = self.term_ix(id, cx) else { return };
        let root = self.terminals[ix].read(cx).root();
        let members: Vec<usize> = (0..self.terminals.len()).filter(|&i| self.terminals[i].read(cx).root() == root).collect();
        let existing = self.terminals[ix].read(cx).state.group.clone().or_else(|| members.iter().find_map(|&i| self.terminals[i].read(cx).state.group.clone()));
        let gid = existing.unwrap_or_else(|| self.create_group(paths::file_name(&root)));
        for i in members {
            let gid = gid.clone();
            self.terminals[i].update(cx, |t, _| t.state.group = Some(gid));
        }
        self.after_group_change(cx);
    }

    fn move_to_group(&mut self, id: &str, gid: Option<String>, cx: &mut Context<Self>) {
        if let Some(ix) = self.term_ix(id, cx) {
            self.terminals[ix].update(cx, |t, _| t.state.group = gid);
            self.after_group_change(cx);
        }
    }

    /// Start a group with this terminal, and let you name it.
    fn move_to_new_group(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(ix) = self.term_ix(id, cx) else { return };
        let name = paths::file_name(&self.terminals[ix].read(cx).root());
        let gid = self.create_group(name);
        self.move_to_group(id, Some(gid.clone()), cx);
        self.later(cx, move |this, window, cx| this.start_rename_group(&gid, window, cx));
    }

    fn after_group_change(&mut self, cx: &mut Context<Self>) {
        self.reorder(cx);
        self.prune_groups(cx);
        self.save(cx);
        cx.notify();
    }

    /// Keep each group's terminals together, in their order, where the group first appears.
    fn reorder(&mut self, cx: &App) {
        let active = self.active.and_then(|i| self.terminals.get(i).cloned());
        let groups: Vec<Option<String>> = self.terminals.iter().map(|t| t.read(cx).state.group.clone()).collect();
        let mut seen = HashSet::new();
        let mut order = Vec::with_capacity(self.terminals.len());
        for (i, g) in groups.iter().enumerate() {
            match g {
                Some(g) if seen.insert(g.clone()) => {
                    order.extend((0..groups.len()).filter(|&j| groups[j].as_ref() == Some(g)));
                }
                Some(_) => {}
                None => order.push(i),
            }
        }
        self.terminals = order.into_iter().map(|i| self.terminals[i].clone()).collect();
        self.active = active.and_then(|a| self.terminals.iter().position(|t| *t == a));
    }

    fn prune_groups(&mut self, cx: &App) {
        let used: HashSet<String> = self.terminals.iter().filter_map(|t| t.read(cx).state.group.clone()).collect();
        self.ws.groups.retain(|g| used.contains(&g.id));
    }

    fn group_members(&self, gid: &str, cx: &App) -> Vec<Entity<TerminalView>> {
        self.terminals.iter().filter(|t| t.read(cx).state.group.as_deref() == Some(gid)).cloned().collect()
    }

    fn set_group_color(&mut self, gid: &str, color: Option<String>, cx: &mut Context<Self>) {
        if let Some(g) = self.ws.groups.iter_mut().find(|g| g.id == gid) {
            g.color = color;
        }
        self.save(cx);
        cx.notify();
    }

    fn toggle_group(&mut self, gid: &str, cx: &mut Context<Self>) {
        if let Some(g) = self.ws.groups.iter_mut().find(|g| g.id == gid) {
            g.collapsed = !g.collapsed;
        }
        self.save(cx);
        cx.notify();
    }

    /// Remove the group; its terminals stay open.
    fn ungroup(&mut self, gid: &str, cx: &mut Context<Self>) {
        for t in self.group_members(gid, cx) {
            t.update(cx, |t, _| t.state.group = None);
        }
        self.after_group_change(cx);
    }

    fn new_terminal_in_group(&mut self, gid: &str, cx: &mut Context<Self>) {
        let dir = self.group_members(gid, cx).first().map(|t| t.read(cx).info.cwd.clone()).unwrap_or_else(|| self.current_dir(cx));
        self.new_terminal_in(dir, Some(gid.to_string()), cx);
    }

    /// Close every terminal in a group, after asking.
    fn close_group(&mut self, gid: &str, window: &mut Window, cx: &mut Context<Self>) {
        let members = self.group_members(gid, cx);
        let name = self.ws.groups.iter().find(|g| g.id == gid).map(|g| g.name.clone()).unwrap_or_default();
        let running: Vec<String> = members.iter().filter_map(|t| t.read(cx).info.process.clone()).collect();
        let detail = if running.is_empty() {
            "Their shells will be ended.".to_string()
        } else {
            format!("{} still running and will be stopped.", running.join(", ") + if running.len() == 1 { " is" } else { " are" })
        };
        let n = members.len();
        let message = if n == 1 { format!("Close the terminal in {name}?") } else { format!("Close the {n} terminals in {name}?") };
        let answer = window.prompt(PromptLevel::Warning, &message, Some(&detail), &["Close", "Cancel"], cx);
        cx.spawn_in(window, async move |this, cx| {
            if answer.await == Ok(0) {
                let _ = this.update(cx, |this, cx| {
                    for t in members {
                        if let Some(ix) = this.terminals.iter().position(|x| *x == t) {
                            this.remove_terminal(ix, cx);
                        }
                    }
                });
            }
        })
        .detach();
    }

    fn start_rename_group(&mut self, gid: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.ws.groups.iter().find(|g| g.id == gid).map(|g| g.name.clone()) else { return };
        let input = self.rename_input(name, window, cx);
        self.rename = Some(Rename::Group(gid.to_string(), input));
        cx.notify();
    }

    // ---------- actions ----------

    fn on_new_terminal(&mut self, _: &NewTerminal, _: &mut Window, cx: &mut Context<Self>) {
        // A new terminal opens in the same folder and the same group as the active one.
        let dir = self.current_dir(cx);
        let group = self.active_group(cx);
        self.new_terminal_in(dir, group, cx);
    }

    fn on_new_terminal_in_folder(&mut self, _: &NewTerminalInFolder, _: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("Open terminal".into()) });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picked.await {
                if let Some(dir) = paths.into_iter().next() {
                    let _ = this.update(cx, |this, cx| this.new_terminal_at(dir, cx));
                }
            }
        })
        .detach();
    }

    fn on_close_tab(&mut self, _: &CloseTab, window: &mut Window, cx: &mut Context<Self>) {
        let editor_focused = self.editor.read(cx).contains_focus(window, cx);
        if editor_focused && !self.editor.read(cx).is_empty() {
            self.editor.update(cx, |ed, cx| ed.close_active(window, cx));
        } else if let Some(ix) = self.active {
            self.close_terminal(ix, window, cx);
        } else if !self.editor.read(cx).is_empty() {
            self.editor.update(cx, |ed, cx| ed.close_active(window, cx));
        } else {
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
        let dirty = self.editor.read(cx).dirty_names();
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
                let _ = cx.update(|cx| app::close_window(handle, cx));
            }
        })
        .detach();
        false
    }

    pub fn unsaved_count(&self, cx: &App) -> usize {
        self.editor.read(cx).dirty_names().len()
    }

    /// Open a file from the `tern` command.
    pub fn open_path(&mut self, path: PathBuf, line: Option<u32>, window: &mut Window, cx: &mut Context<Self>) {
        let path = paths::resolve(std::path::Path::new("/"), &path.to_string_lossy(), &paths::home());
        self.editor.update(cx, |ed, cx| ed.open(path, line.map(|l| (l, 1)), true, window, cx));
    }

    // ---------- test hooks (used by the control socket when TERN_TEST=1) ----------

    pub fn test_state(&self, cx: &App) -> serde_json::Value {
        let terminals: Vec<_> = self
            .terminals
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let t = t.read(cx);
                serde_json::json!({
                    "id": t.state.id, "name": t.display_name(), "cwd": t.info.cwd, "branch": t.info.branch,
                    "color": t.state.color, "group": t.state.group,
                    "process": t.info.process, "active": self.active == Some(i), "screen": t.screen_text(),
                })
            })
            .collect();
        let ed = self.editor.read(cx);
        serde_json::json!({
            "id": self.ws.id, "name": self.ws.name, "terminals": terminals,
            "groups": self.ws.groups.iter().map(|g| serde_json::json!({"id": g.id, "name": g.name, "color": g.color, "collapsed": g.collapsed})).collect::<Vec<_>>(),
            "renaming": match &self.rename { Some(Rename::Terminal(..)) => "terminal", Some(Rename::Group(..)) => "group", Some(Rename::Workspace(..)) => "workspace", None => "" },
            "panel": self.ws.layout.panel, "gitCount": self.git_count,
            "files": self.explorer.read(cx).row_names(), "git": self.git.read(cx).file_names(),
            "gitRows": self.git.read(cx).test_rows(), "branch": self.branch.read(cx).test_state(),
            "tabs": ed.tab_names(), "activeText": ed.active_text(cx), "activeDirty": ed.active_dirty(),
        })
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
                    "group_project" => self.group_project(&id, cx),
                    "new_group" => self.move_to_new_group(&id, cx),
                    "move" => self.move_to_group(&id, value, cx),
                    "toggle_group" => gid.iter().for_each(|g| self.toggle_group(g, cx)),
                    "group_color" => gid.iter().for_each(|g| self.set_group_color(g, value.clone(), cx)),
                    "ungroup" => gid.iter().for_each(|g| self.ungroup(g, cx)),
                    "new_in_group" => gid.iter().for_each(|g| self.new_terminal_in_group(g, cx)),
                    _ => return serde_json::json!({"error": "unknown tab op"}),
                }
                ok
            }
            "editor_set" => {
                let text = req["text"].as_str().unwrap_or("").to_string();
                self.editor.update(cx, |ed, cx| ed.set_active_text(text, window, cx));
                ok
            }
            "git_open" => {
                let name = req["path"].as_str().unwrap_or("");
                let staged = req["staged"].as_bool().unwrap_or(false);
                match self.git.read(cx).find(name) {
                    Some((root, file)) => {
                        self.editor.update(cx, |ed, cx| ed.open_diff(root, file, staged, cx));
                        ok
                    }
                    None => serde_json::json!({"error": "no such changed file"}),
                }
            }
            "git" => {
                // The Git panel: see GitPanel::test_op.
                let op = req["op"].as_str().unwrap_or("").to_string();
                let arg = req["value"].clone();
                self.git.update(cx, |g, cx| g.test_op(&op, &arg, cx));
                ok
            }
            "branch" => {
                // The branch button: "open" (true/false) or "switch" (name).
                let name = req["value"].as_str().unwrap_or("").to_string();
                match req["op"].as_str().unwrap_or("") {
                    "open" => {
                        let open = req["value"].as_bool().unwrap_or(true);
                        self.branch.update(cx, |b, cx| b.set_open(open, window, cx));
                    }
                    "switch" => self.branch.update(cx, |b, cx| b.test_switch(&name, cx)),
                    _ => return serde_json::json!({"error": "unknown branch op"}),
                }
                ok
            }
            "explorer" => {
                // The file browser: "search" (text), "new_file" / "new_folder" (dir, default the root), "name" (text).
                let text = req["text"].as_str().unwrap_or("").to_string();
                let dir = req["dir"].as_str().map(PathBuf::from);
                let op = req["op"].as_str().unwrap_or("").to_string();
                self.explorer.update(cx, |ex, cx| match op.as_str() {
                    "search" => ex.set_search_text(&text, window, cx),
                    "new_file" | "new_folder" => {
                        if let Some(dir) = dir.or_else(|| ex.root()) {
                            ex.start_create(dir, op == "new_folder", window, cx);
                        }
                    }
                    "name" => ex.set_create_name(&text, window, cx),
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
                    "toggle_files" => self.toggle_panel(Panel::Files, window, cx),
                    "toggle_git" => self.toggle_panel(Panel::Git, window, cx),
                    "save" => self.on_save(&SaveFile, window, cx),
                    "close_tab" => self.on_close_tab(&CloseTab, window, cx),
                    "next_terminal" => self.cycle(1, window, cx),
                    "focus_terminal" => self.focus_terminal(&FocusTerminal, window, cx),
                    _ => match name.strip_prefix("select_terminal:").and_then(|n| n.parse().ok()) {
                        Some(ix) => self.activate(ix, window, cx),
                        None => return serde_json::json!({"error": "unknown action"}),
                    },
                }
                ok
            }
            _ => serde_json::json!({"error": "unknown command"}),
        }
    }

    fn on_save(&mut self, _: &SaveFile, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, |ed, cx| ed.save_active(window, cx));
        // Saving settings.json here applies it at once.
        settings::check_file_now(cx);
    }

    fn toggle_panel(&mut self, panel: Panel, window: &mut Window, cx: &mut Context<Self>) {
        self.ws.layout.panel = if self.ws.layout.panel == Some(panel) { None } else { Some(panel) };
        let git_open = self.ws.layout.panel == Some(Panel::Git);
        self.git.update(cx, |g, cx| g.set_visible(git_open, cx));
        match self.ws.layout.panel {
            Some(Panel::Files) => self.explorer.update(cx, |ex, cx| ex.refresh(cx)),
            Some(Panel::Git) => self.git.update(cx, |g, cx| g.refresh(cx)),
            None => {
                if let Some(t) = self.active.and_then(|i| self.terminals.get(i)) {
                    window.focus(&t.focus_handle(cx), cx);
                }
            }
        }
        self.save(cx);
        cx.notify();
    }

    fn focus_terminal(&mut self, _: &FocusTerminal, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(t) = self.active.and_then(|i| self.terminals.get(i)) {
            window.focus(&t.focus_handle(cx), cx);
        }
    }

    fn cycle(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let n = self.terminals.len() as isize;
        if n < 2 {
            return;
        }
        let ix = ((self.active.unwrap_or(0) as isize + step).rem_euclid(n)) as usize;
        self.activate(ix, window, cx);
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
            (t.state.id.clone(), t.display_name())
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
                if let Some(g) = self.ws.groups.iter_mut().find(|g| g.id == gid) {
                    if !name.is_empty() {
                        g.name = name;
                    }
                }
            }
            Rename::Terminal(id, input) => {
                let name = input.read(cx).value().trim().to_string();
                if let Some(term) = self.terminals.iter().find(|t| t.read(cx).state.id == id).cloned() {
                    term.update(cx, |t, _| {
                        // Giving it its automatic name again goes back to following the folder.
                        let auto = paths::file_name(&t.root());
                        t.state.title = (!name.is_empty() && name != auto).then_some(name);
                    });
                }
            }
        }
        if let Some(t) = self.active.and_then(|i| self.terminals.get(i)) {
            window.focus(&t.focus_handle(cx), cx);
        }
        self.save(cx);
        cx.notify();
    }

    // ---------- saving ----------

    fn snapshot(&mut self, cx: &mut Context<Self>) -> Workspace {
        let terminals: Vec<TerminalState> =
            self.terminals.iter().map(|t| t.update(cx, |t, _| TerminalState { cwd: t.saved_cwd(), ..t.state.clone() })).collect();
        let ed = self.editor.read(cx);
        let mut ws = self.ws.clone();
        ws.folder = terminals.first().map(|t| t.cwd.clone()).unwrap_or(ws.folder);
        ws.active_terminal_id = self.active.and_then(|i| terminals.get(i)).map(|t| t.id.clone());
        ws.terminals = terminals;
        ws.open_files = ed.open_files();
        ws.active_file = ed.active_file();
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

    fn render_titlebar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let panel = self.ws.layout.panel;
        let name: AnyElement = match &self.rename {
            Some(Rename::Workspace(input)) => div().w(px(220.)).child(Input::new(input).small()).into_any_element(),
            _ => {
                let id = self.ws.id.clone();
                Button::new("ws-name")
                    .label(self.ws.name.clone())
                    .ghost()
                    .compact()
                    .dropdown_menu(move |mut menu, _, cx| {
                        menu = menu.menu("Rename workspace…", Box::new(RenameWorkspace)).separator();
                        let recent: Vec<_> = cx.global::<AppState>().store.recent().into_iter().filter(|w| w.id != id).take(8).collect();
                        let home = paths::home();
                        for w in recent {
                            let wid = w.id.clone();
                            let hint = paths::abbreviate(&w.folder, &home, 2);
                            menu =
                                menu.item(PopupMenuItem::new(format!("{}    {}", w.name, hint)).on_click(move |_, _, cx| app::open_workspace(&wid, None, cx)));
                        }
                        menu.separator().menu("Open folder…", Box::new(OpenFolder)).menu("New window", Box::new(NewWindow))
                    })
                    .into_any_element()
            }
        };
        let tb_button = |id: &'static str, icon: &'static str, label: &'static str, on: bool| {
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(6.))
                .h(px(28.))
                .px(px(11.))
                .rounded(px(7.))
                .border_1()
                .border_color(if on { c(theme::LINE_STRONG) } else { Hsla::transparent_black() })
                .when(on, |d| d.bg(c(theme::RAISED)))
                .text_color(if on { c(theme::TEXT) } else { c(theme::MUTED) })
                .font_weight(FontWeight::MEDIUM)
                .hover(|s| s.bg(c(theme::RAISED)).text_color(c(theme::TEXT)))
                .child(ui::icon(icon, 16.).text_color(if on { c(theme::AMBER) } else { c(theme::MUTED) }))
                .child(label)
        };
        let count = self.git_count.filter(|n| *n > 0);
        TitleBar::new()
            .h(px(40.))
            .bg(c(theme::RAIL))
            .border_b_1()
            .border_color(c(theme::LINE))
            .child(div().flex().items_center().min_w_0().pl(px(4.)).child(name))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .pr(px(10.))
                    .child(self.branch.clone())
                    .child(
                        tb_button("files-btn", "icons/folder.svg", "Files", panel == Some(Panel::Files))
                            .tooltip(ui::tooltip("Files (⌘B)"))
                            .on_click(cx.listener(|this, _, window, cx| this.toggle_panel(Panel::Files, window, cx))),
                    )
                    .child(
                        tb_button("git-btn", "icons/git-branch.svg", "Git", panel == Some(Panel::Git))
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
                                Some(n) => format!("Git status: {n} changed file{} (⇧⌘G)", if n == 1 { "" } else { "s" }),
                                None => "Git status (⇧⌘G)".to_string(),
                            }))
                            .on_click(cx.listener(|this, _, window, cx| this.toggle_panel(Panel::Git, window, cx))),
                    ),
            )
            .into_any_element()
    }

    fn render_rail(&mut self, cx: &mut Context<Self>) -> AnyElement {
        // Terminals in order; a group's header comes where its first terminal is, its members under it.
        let mut seen = HashSet::new();
        let mut rows: Vec<AnyElement> = vec![];
        for ix in 0..self.terminals.len() {
            let gid = self.terminals[ix].read(cx).state.group.clone();
            match gid.and_then(|g| self.ws.groups.iter().find(|x| x.id == g).cloned()) {
                Some(group) => {
                    if !seen.insert(group.id.clone()) {
                        continue;
                    }
                    let members: Vec<usize> =
                        (0..self.terminals.len()).filter(|&j| self.terminals[j].read(cx).state.group.as_deref() == Some(&group.id)).collect();
                    let has_active = self.active.is_some_and(|a| members.contains(&a));
                    rows.push(self.group_header(&group, members.len(), has_active, cx));
                    if !group.collapsed {
                        for j in members {
                            rows.push(self.term_item(j, Some(&group), cx));
                        }
                    }
                }
                None => rows.push(self.term_item(ix, None, cx)),
            }
        }
        div()
            .w(px(self.ws.layout.rail_width))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .bg(c(theme::RAIL))
            .child(div().id("rail-list").flex_1().min_h_0().overflow_y_scroll().p(px(6.)).children(rows))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(4.))
                    .p(px(8.))
                    .border_t_1()
                    .border_color(c(theme::LINE))
                    .child(
                        div()
                            .id("new-term")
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
                            .tooltip(ui::tooltip("New terminal in the same folder (⌘T)"))
                            .on_click(cx.listener(|this, _, window, cx| this.on_new_terminal(&NewTerminal, window, cx)))
                            .child(ui::icon("icons/plus.svg", 16.))
                            .child("New terminal"),
                    )
                    .child(
                        ui::icon_button("term-in-folder", "icons/folder-plus.svg", "New terminal in another folder (⇧⌘T)")
                            .on_click(cx.listener(|this, _, window, cx| this.on_new_terminal_in_folder(&NewTerminalInFolder, window, cx))),
                    )
                    .child(
                        Button::new("rail-settings")
                            .icon(Icon::new(IconName::Settings).with_size(px(16.)).text_color(c(theme::MUTED)))
                            .ghost()
                            .with_size(px(26.))
                            .tooltip("Theme and terminal list")
                            .dropdown_menu(settings_menu),
                    ),
            )
            .into_any_element()
    }

    fn term_item(&self, ix: usize, group: Option<&Group>, cx: &mut Context<Self>) -> AnyElement {
        let home = paths::home();
        let weak = cx.entity().downgrade();
        let list = cx.global::<Settings>().file.terminal_list.clone();
        let t = self.terminals[ix].read(cx);
        let id = t.state.id.clone();
        let active = self.active == Some(ix);
        let name: AnyElement = match &self.rename {
            Some(Rename::Terminal(rid, input)) if *rid == t.state.id => Input::new(input).small().into_any_element(),
            _ => div()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::MEDIUM)
                .text_color(if active { c(theme::TEXT) } else { c(theme::TEXT_SOFT) })
                .child(t.display_name())
                .into_any_element(),
        };
        let tip = format!("{}{}", paths::tildify(&t.info.cwd, &home), if ix < 9 { format!("  (⌘{})", ix + 1) } else { String::new() });
        // A coloured terminal's whole row is tinted; stronger on hover and when it is the active one.
        let tint = t.state.color.as_deref().and_then(theme::tab_color);
        let k = list.color_strength;
        let (bg_idle, bg_hover, bg_active) = match tint {
            Some(tk) => (Some(theme::ca(tk, k)), theme::ca(tk, (k * 1.45).min(1.)), theme::ca(tk, (k * 2.).min(1.))),
            None => (None, c(theme::HOVER), c(theme::RAISED)),
        };
        let branch = t.info.branch.clone().filter(|_| list.show_branch);
        let process = t.info.process.clone().filter(|_| list.show_program);
        let folder = list.show_folder.then(|| paths::abbreviate(&t.info.cwd, &home, 2));
        let compact = folder.is_none() && branch.is_none() && process.is_none();
        let meta = (branch.is_some() || process.is_some()).then(|| {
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
                .when_some(process, |d, p| d.child(div().flex_none().text_color(c(theme::AMBER)).child(p)))
        });
        let guide = group.map(|g| g.color.as_deref().and_then(theme::tab_color).unwrap_or(theme::MUTED));
        let (top, bar) = if compact { (5., 7.) } else { (7., 9.) };
        let menu_id = id.clone();
        let more_id = id.clone();
        let more_weak = weak.clone();
        div()
            .id(SharedString::from(format!("term-item-{id}")))
            .group("term-item")
            .relative()
            .px(px(13.))
            .py(px(if compact { 6. } else { 8. }))
            .pr(px(48.))
            .mb(px(2.))
            .rounded(px(7.))
            .when(group.is_some(), |d| d.ml(px(12.)))
            .when_some(guide, |d, tk| d.child(div().absolute().left(px(-7.)).top(px(2.)).bottom(px(2.)).w(px(2.)).rounded(px(1.)).bg(theme::ca(tk, 0.55))))
            .when_some(bg_idle.filter(|_| !active), |d, bg| d.bg(bg))
            .when(active, |d| d.bg(bg_active).child(div().absolute().left_0().top(px(bar)).bottom(px(bar)).w(px(3.)).rounded(px(2.)).bg(c(theme::AMBER))))
            .when(!active, |d| d.hover(move |s| s.bg(bg_hover)))
            .tooltip(ui::tooltip(tip))
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                if e.click_count() >= 2 {
                    this.start_rename_terminal(ix, window, cx);
                } else {
                    this.activate(ix, window, cx);
                }
            }))
            .child(name)
            .children(folder.map(|f| div().mt(px(1.)).truncate().text_size(px(12.)).text_color(c(theme::MUTED)).child(f)))
            .children(meta)
            .child(
                div()
                    .id(SharedString::from(format!("term-close-{id}")))
                    .absolute()
                    .top(px(top))
                    .right(px(27.))
                    .size(px(20.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(5.))
                    .invisible()
                    .group_hover("term-item", |s| s.visible())
                    .hover(|s| s.bg(c(theme::LINE_STRONG)))
                    .tooltip(ui::tooltip("Close terminal"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.close_terminal(ix, window, cx);
                    }))
                    .child(ui::icon("icons/close.svg", 14.)),
            )
            .child(
                div().absolute().top(px(top - 1.)).right(px(5.)).child(
                    Button::new(SharedString::from(format!("term-more-{id}")))
                        .icon(IconName::Ellipsis)
                        .ghost()
                        .xsmall()
                        .tooltip("More")
                        .dropdown_menu(move |m, w, cx| terminal_menu(more_weak.clone(), more_id.clone(), m, w, cx)),
                ),
            )
            .context_menu(move |m, w, cx| terminal_menu(weak.clone(), menu_id.clone(), m, w, cx))
            .into_any_element()
    }

    fn group_header(&self, group: &Group, count: usize, has_active: bool, cx: &mut Context<Self>) -> AnyElement {
        let weak = cx.entity().downgrade();
        let gid = group.id.clone();
        let dot = group.color.as_deref().and_then(theme::tab_color).unwrap_or(theme::MUTED);
        let name: AnyElement = match &self.rename {
            Some(Rename::Group(rid, input)) if *rid == group.id => Input::new(input).small().into_any_element(),
            _ => div().truncate().font_weight(FontWeight::SEMIBOLD).child(group.name.clone()).into_any_element(),
        };
        let click_gid = gid.clone();
        let menu_gid = gid.clone();
        let more_gid = gid.clone();
        let more_weak = weak.clone();
        div()
            .id(SharedString::from(format!("group-{gid}")))
            .relative()
            .flex()
            .items_center()
            .gap(px(7.))
            .h(px(30.))
            .mt(px(4.))
            .mb(px(2.))
            .pl(px(8.))
            .pr(px(32.))
            .rounded(px(7.))
            .text_size(px(12.5))
            .hover(|s| s.bg(c(theme::HOVER)))
            // A collapsed group holding the active terminal shows where you are.
            .when(has_active && group.collapsed, |d| {
                d.bg(c(theme::RAISED)).child(div().absolute().left_0().top(px(7.)).bottom(px(7.)).w(px(3.)).rounded(px(2.)).bg(c(theme::AMBER)))
            })
            .tooltip(ui::tooltip(if group.collapsed { "Show this group's terminals" } else { "Hide this group's terminals" }))
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                if e.click_count() >= 2 {
                    this.start_rename_group(&click_gid, window, cx);
                } else {
                    this.toggle_group(&click_gid, cx);
                }
            }))
            .child(div().text_color(c(theme::FAINT)).child(ui::icon(if group.collapsed { "icons/chevron-right.svg" } else { "icons/chevron-down.svg" }, 12.)))
            .child(div().size(px(9.)).flex_none().rounded_full().bg(c(dot)))
            .child(div().flex_1().min_w_0().child(name))
            .child(div().flex_none().text_size(px(11.5)).text_color(c(theme::FAINT)).child(count.to_string()))
            .child(
                div().absolute().top(px(4.)).right(px(5.)).child(
                    Button::new(SharedString::from(format!("group-more-{gid}")))
                        .icon(IconName::Ellipsis)
                        .ghost()
                        .xsmall()
                        .tooltip("More")
                        .dropdown_menu(move |m, w, cx| group_menu(more_weak.clone(), more_gid.clone(), m, w, cx)),
                ),
            )
            .context_menu(move |m, w, cx| group_menu(weak.clone(), menu_gid.clone(), m, w, cx))
            .into_any_element()
    }

    fn start_drag(&mut self, kind: &'static str, e: &MouseDownEvent, window: &Window) {
        let x = f32::from(e.position.x);
        let l = &self.ws.layout;
        self.drag = Some(match kind {
            "rail" => Drag::Rail { x0: x, w0: l.rail_width },
            "panel" => Drag::Panel { x0: x, w0: l.panel_width },
            _ => {
                let used = l.rail_width + if l.panel.is_some() { l.panel_width + 5. } else { 0. } + 10.;
                Drag::Editor { x0: x, f0: l.editor_fraction, total: (f32::from(window.viewport_size().width) - used).max(300.) }
            }
        });
    }

    fn drag_move(&mut self, e: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = self.drag else { return };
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
            Drag::Editor { x0, f0, total } => l.editor_fraction = (f0 - (x - x0) / total).clamp(0.15, 0.85),
        }
        cx.notify();
    }
}

impl Render for WorkspaceView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let layout = self.ws.layout.clone();
        let terminal: AnyElement = match self.active.and_then(|i| self.terminals.get(i)) {
            Some(t) => t.clone().into_any_element(),
            None => div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(12.))
                .text_color(c(theme::MUTED))
                .child("No terminals open.")
                .child(ui::text_button("empty-new", "New terminal").on_click(cx.listener(|this, _, _, cx| {
                    let dir = this.current_dir(cx);
                    this.new_terminal_at(dir, cx);
                })))
                .into_any_element(),
        };
        let has_editor = !self.editor.read(cx).is_empty();
        let titlebar = self.render_titlebar(cx);
        let rail = self.render_rail(cx);
        div()
            .id("workspace")
            .key_context("Workspace")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(c(theme::BG))
            .text_color(c(theme::TEXT))
            .text_size(px(13.))
            .on_action(cx.listener(Self::on_new_terminal))
            .on_action(cx.listener(Self::on_new_terminal_in_folder))
            .on_action(cx.listener(Self::on_close_tab))
            .on_action(cx.listener(Self::on_close_window))
            .on_action(cx.listener(Self::on_save))
            .on_action(cx.listener(Self::focus_terminal))
            .on_action(cx.listener(|this, _: &ToggleFiles, window, cx| this.toggle_panel(Panel::Files, window, cx)))
            .on_action(cx.listener(|this, _: &ToggleGit, window, cx| this.toggle_panel(Panel::Git, window, cx)))
            .on_action(cx.listener(|this, _: &NextTerminal, window, cx| this.cycle(1, window, cx)))
            .on_action(cx.listener(|this, _: &PrevTerminal, window, cx| this.cycle(-1, window, cx)))
            .on_action(cx.listener(|this, a: &SelectTerminal, window, cx| this.activate(a.index, window, cx)))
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
            .on_mouse_move(cx.listener(Self::drag_move))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.drag.take().is_some() {
                        this.save(cx);
                    }
                }),
            )
            .child(titlebar)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(rail)
                    .child(ui::splitter("split-rail").on_mouse_down(MouseButton::Left, cx.listener(|this, e, window, _| this.start_drag("rail", e, window))))
                    .when(layout.panel.is_some(), |d| {
                        d.child(div().w(px(layout.panel_width)).h_full().flex_none().bg(c(theme::RAIL)).child(match layout.panel {
                            Some(Panel::Git) => self.git.clone().into_any_element(),
                            _ => self.explorer.clone().into_any_element(),
                        }))
                        .child(
                            ui::splitter("split-panel").on_mouse_down(MouseButton::Left, cx.listener(|this, e, window, _| this.start_drag("panel", e, window))),
                        )
                    })
                    .child(div().flex().flex_1().min_w_0().h_full().child(div().flex_1().min_w(px(200.)).h_full().child(terminal)).when(has_editor, |d| {
                        d.child(
                            ui::splitter("split-editor")
                                .on_mouse_down(MouseButton::Left, cx.listener(|this, e, window, _| this.start_drag("editor", e, window))),
                        )
                        .child(div().w(relative(layout.editor_fraction)).min_w(px(240.)).h_full().flex_none().child(self.editor.clone()))
                    })),
            )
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

fn swatch(name: Option<&str>) -> Div {
    let d = div().size(px(10.)).flex_none().rounded_full();
    match name.and_then(theme::tab_color) {
        Some(tk) => d.bg(c(tk)),
        None => d.border_1().border_color(c(theme::FAINT)),
    }
}

fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    chars.next().map(|f| f.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// "None" and each colour, with a swatch; the current one is checked.
fn color_items(mut menu: PopupMenu, current: Option<String>, pick: Rc<dyn Fn(Option<String>, &mut Window, &mut App)>) -> PopupMenu {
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

/// The terminal list's settings button: what each row shows, the theme, and the settings file.
fn settings_menu(menu: PopupMenu, window: &mut Window, cx: &mut Context<PopupMenu>) -> PopupMenu {
    let f = cx.global::<Settings>().file.clone();
    let l = &f.terminal_list;
    let detail =
        |label: &'static str, key: &'static str, on: bool| PopupMenuItem::new(label).checked(on).on_click(move |_, _, cx| app::toggle_list_detail(key, cx));
    let theme = f.theme;
    menu.label("Terminal list shows")
        .item(detail("Folder", "folder", l.show_folder))
        .item(detail("Branch", "branch", l.show_branch))
        .item(detail("Running program", "program", l.show_program))
        .separator()
        .submenu("Theme", window, cx, move |m, _, _| {
            let pick = |label: &'static str, key: &'static str, choice: ThemeChoice| {
                PopupMenuItem::new(label).checked(theme == choice).on_click(move |_, _, cx| app::set_theme(key, cx))
            };
            m.item(pick("Dark", "dark", ThemeChoice::Dark)).item(pick("Light", "light", ThemeChoice::Light)).item(pick(
                "Match system",
                "system",
                ThemeChoice::System,
            ))
        })
        .separator()
        .menu("Open settings file", Box::new(OpenSettings))
}

fn terminal_menu(ws: WeakEntity<WorkspaceView>, id: String, menu: PopupMenu, window: &mut Window, cx: &mut Context<PopupMenu>) -> PopupMenu {
    let Some(view) = ws.upgrade() else { return menu };
    let (color, group, groups, project_grouped) = {
        let v = view.read(cx);
        let Some(ix) = v.term_ix(&id, cx) else { return menu };
        let t = v.terminals[ix].read(cx);
        let root = t.root();
        let same: Vec<Option<String>> = v.terminals.iter().map(|x| x.read(cx)).filter(|x| x.root() == root).map(|x| x.state.group.clone()).collect();
        let grouped = same.iter().all(|g| g.is_some() && *g == same[0]);
        let groups: Vec<(String, String, Option<String>)> = v.ws.groups.iter().map(|g| (g.id.clone(), g.name.clone(), g.color.clone())).collect();
        (t.state.color.clone(), t.state.group.clone(), groups, grouped)
    };
    let i = id.clone();
    let mut menu = menu.item(PopupMenuItem::new("Rename…").on_click(on_ws(&ws, move |v, _, cx| v.rename_terminal_by_id(&i, cx))));
    let i = id.clone();
    menu = menu.item(PopupMenuItem::new("Copy path").on_click(on_ws(&ws, move |v, _, cx| v.copy_path(&i, cx))));
    let i = id.clone();
    menu = menu.item(PopupMenuItem::new("Show in Finder").on_click(on_ws(&ws, move |v, _, cx| v.reveal_terminal(&i, cx)))).separator();

    let (w, i) = (ws.clone(), id.clone());
    let pick: Rc<dyn Fn(Option<String>, &mut Window, &mut App)> = Rc::new(move |color, _, cx| {
        let _ = w.update(cx, |v, cx| v.set_tab_color(&i, color, cx));
    });
    menu = menu.submenu("Colour", window, cx, move |m, _, _| color_items(m, color.clone(), pick.clone())).separator();

    if !project_grouped {
        let i = id.clone();
        menu = menu.item(PopupMenuItem::new("Group this project's terminals").on_click(on_ws(&ws, move |v, _, cx| v.group_project(&i, cx))));
    }
    let (w, i, current) = (ws.clone(), id.clone(), group.clone());
    menu = menu.submenu("Move to group", window, cx, move |mut m, _, _| {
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
        m.item(PopupMenuItem::new("New group…").on_click(on_ws(&w, move |v, _, cx| v.move_to_new_group(&i, cx))))
    });
    if group.is_some() {
        let i = id.clone();
        menu = menu.item(PopupMenuItem::new("Remove from group").on_click(on_ws(&ws, move |v, _, cx| v.move_to_group(&i, None, cx))));
    }
    let i = id.clone();
    menu.separator().item(PopupMenuItem::new("Close terminal").on_click(on_ws(&ws, move |v, _, cx| v.close_terminal_by_id(&i, cx))))
}

fn group_menu(ws: WeakEntity<WorkspaceView>, gid: String, menu: PopupMenu, window: &mut Window, cx: &mut Context<PopupMenu>) -> PopupMenu {
    let Some(view) = ws.upgrade() else { return menu };
    let Some((color, collapsed, count)) = ({
        let v = view.read(cx);
        v.ws.groups.iter().find(|g| g.id == gid).map(|g| (g.color.clone(), g.collapsed, v.group_members(&gid, cx).len()))
    }) else {
        return menu;
    };
    let g = gid.clone();
    let mut menu = menu.item(PopupMenuItem::new("Rename group…").on_click(on_ws(&ws, move |v, _, cx| {
        let g = g.clone();
        v.later(cx, move |v, window, cx| v.start_rename_group(&g, window, cx));
    })));
    let (w, g) = (ws.clone(), gid.clone());
    let pick: Rc<dyn Fn(Option<String>, &mut Window, &mut App)> = Rc::new(move |color, _, cx| {
        let _ = w.update(cx, |v, cx| v.set_group_color(&g, color, cx));
    });
    menu = menu.submenu("Colour", window, cx, move |m, _, _| color_items(m, color.clone(), pick.clone()));
    let g = gid.clone();
    menu = menu.item(PopupMenuItem::new("New terminal in group").on_click(on_ws(&ws, move |v, _, cx| v.new_terminal_in_group(&g, cx))));
    let g = gid.clone();
    menu =
        menu.item(PopupMenuItem::new(if collapsed { "Show terminals" } else { "Hide terminals" }).on_click(on_ws(&ws, move |v, _, cx| v.toggle_group(&g, cx))));
    let g = gid.clone();
    menu = menu.separator().item(PopupMenuItem::new("Ungroup").on_click(on_ws(&ws, move |v, _, cx| v.ungroup(&g, cx))));
    let g = gid.clone();
    let label = if count == 1 { "Close terminal".to_string() } else { format!("Close {count} terminals") };
    menu.item(PopupMenuItem::new(label).on_click(on_ws(&ws, move |v, _, cx| {
        let g = g.clone();
        v.later(cx, move |v, window, cx| v.close_group(&g, window, cx));
    })))
}
