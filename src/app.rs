//! App-wide state: saved workspaces, which window shows which workspace, menus and shortcuts.

use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui_kit::component::input::{Copy, Cut, Paste, Redo, SelectAll, Undo};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::codeworkspace;
use crate::paths;
use crate::settings::{self, EditorPosition, ProjectList, Settings, ThemeChoice};
use crate::store::{Put, Store, Workspace, now_ms};
use crate::themes::ThemeId;
use crate::welcome::WelcomeView;
use crate::workspace::WorkspaceView;

pub use crate::actions::*;

pub struct AppState {
    pub store: Store,
    /// Open windows and the workspace each shows (None for the welcome screen).
    pub windows: Vec<(AnyWindowHandle, Option<String>)>,
    /// The workspace view in each workspace window.
    pub views: Vec<(AnyWindowHandle, WeakEntity<WorkspaceView>)>,
    /// Folder holding the `tern` shell command, added to each terminal's PATH.
    pub cli_dir: Option<PathBuf>,
    save_pending: bool,
    /// Under tests, the windows in the order Tern brought them forward, the latest last: macOS doesn't
    /// reorder the windows of an app that isn't the active one, so its list can't say which is in front.
    /// On Windows always, and in the order anyone did: GPUI has no such list there.
    raised: Vec<AnyWindowHandle>,
    /// On Windows, the workspace of the last window, once that is closed: closing it is how people leave Tern there.
    left_with: Option<String>,
    /// Workspace files being read to open a window each. Started with one, Tern waits for its window
    /// rather than showing the welcome window first.
    pub opening: usize,
}

impl Global for AppState {}

impl AppState {
    /// The workspaces to open next time.
    pub fn open_workspaces(&self) -> Vec<String> {
        let open: Vec<String> = self.windows.iter().filter_map(|(_, id)| id.clone()).collect();
        if self.windows.is_empty() { self.left_with.iter().cloned().collect() } else { open }
    }

    pub fn new() -> Self {
        AppState {
            store: Store::open_default(),
            windows: vec![],
            views: vec![],
            cli_dir: find_cli_dir(),
            save_pending: false,
            raised: vec![],
            left_with: None,
            opening: 0,
        }
    }
}

/// `Tern.app/Contents/Resources/bin` when packaged; in development, the project's `bin/`, found by
/// walking up from the executable (target/debug/tern), so moving the project does not break it.
#[cfg(not(windows))]
fn find_cli_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let packaged = exe.parent()?.parent()?.join("Resources/bin");
    if packaged.join("tern").exists() {
        return Some(packaged);
    }
    exe.ancestors().take(6).find(|dir| dir.join("Cargo.toml").exists() && dir.join("bin/tern").exists()).map(|dir| dir.join("bin"))
}

/// On Windows Tern.exe is the command itself (src/launch.rs).
#[cfg(windows)]
fn find_cli_dir() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.to_path_buf())
}

/// Write workspaces to disk soon, batching changes made close together.
pub fn schedule_save(cx: &mut App) {
    if cx.global::<AppState>().save_pending {
        return;
    }
    cx.global_mut::<AppState>().save_pending = true;
    cx.spawn(async move |cx| {
        cx.background_executor().timer(Duration::from_millis(300)).await;
        cx.update(save_now);
    })
    .detach();
}

pub fn save_now(cx: &mut App) {
    let state = cx.global_mut::<AppState>();
    state.save_pending = false;
    if let Err(e) = state.store.save() {
        eprintln!("tern: could not save workspaces: {e}");
    }
}

/// How many workspaces File → Open recent lists.
const RECENT_IN_MENU: usize = 12;

/// Store a workspace's latest state, and save it shortly if anything changed.
pub fn put_workspace(ws: Workspace, cx: &mut App) {
    let put = cx.global_mut::<AppState>().store.put(ws);
    if put != Put::Unchanged {
        schedule_save(cx);
    }
    // The menu bar shows the recent workspaces and nothing else of a workspace. Rebuilding it takes
    // milliseconds (macOS rebuilds its own items too), and a workspace changes on every switch of
    // terminal and every finished command: it is rebuilt only when that list changes.
    if put == Put::Relisted {
        set_menus(cx);
    }
}

fn window_options(ws: Option<&Workspace>, cx: &App) -> WindowOptions {
    let bounds = ws
        .and_then(|w| w.bounds)
        .map(|b| Bounds::new(point(px(b.x), px(b.y)), size(px(b.width), px(b.height))))
        .filter(|b| cx.displays().iter().any(|d| d.bounds().intersects(b)))
        .unwrap_or_else(|| {
            let s = if ws.is_some() { size(px(1400.), px(880.)) } else { size(px(980.), px(680.)) };
            Bounds::centered(None, s, cx)
        });
    WindowOptions {
        titlebar: Some(TitlebarOptions {
            title: Some(ws.map(|w| w.name.clone()).unwrap_or_else(|| "Tern".into()).into()),
            appears_transparent: true,
            traffic_light_position: Some(point(px(14.), px(13.))),
        }),
        app_owns_titlebar_drag: true,
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(640.), px(400.))),
        ..Default::default()
    }
}

/// Make Tern the active app, unless a test drives it: tests send input straight to the windows, and a
/// run shouldn't take the keyboard from the person at the Mac. (A window raised within Tern doesn't.)
pub fn activate(cx: &mut App) {
    if !crate::control::in_background() {
        cx.activate(true);
    }
}

/// Bring a window in front of Tern's others.
pub fn raise(window: &mut Window, cx: &mut App) {
    window.activate_window();
    raised(window.window_handle(), cx);
}

/// Note that `handle` came forward (see `AppState::raised`).
pub fn raised(handle: AnyWindowHandle, cx: &mut App) {
    if cfg!(windows) || crate::control::testing() {
        let r = &mut cx.global_mut::<AppState>().raised;
        r.retain(|h| *h != handle);
        r.push(handle);
    }
}

/// Show a workspace: focus its window if open, otherwise open one (closing `replace`, a welcome
/// window, so the workspace takes its place).
pub fn open_workspace(id: &str, replace: Option<AnyWindowHandle>, cx: &mut App) {
    if let Some((handle, _)) = cx.global::<AppState>().windows.iter().find(|(_, w)| w.as_deref() == Some(id)).cloned() {
        let _ = handle.update(cx, |_, window, cx| raise(window, cx));
        return;
    }
    let Some(mut ws) = cx.global::<AppState>().store.get(id).cloned() else { return };
    ws.last_opened_at = now_ms();
    put_workspace(ws.clone(), cx);
    let options = window_options(Some(&ws), cx);
    let opened = gpui_kit::open_window(options, cx, move |window, cx| cx.new(|cx| WorkspaceView::new(ws, window, cx)));
    match opened {
        Ok((handle, view)) => {
            let state = cx.global_mut::<AppState>();
            state.windows.push((handle, Some(id.to_string())));
            state.views.push((handle, view.downgrade()));
            if let Some(old) = replace {
                close_window(old, cx);
            }
            raised(handle, cx);
            activate(cx);
        }
        Err(e) => eprintln!("tern: could not open a window: {e}"),
    }
}

/// The workspace window in front, whatever else is before it. macOS leaves minimized windows out of
/// its list; when there are only those, any of them.
fn front_workspace(cx: &App) -> Option<(AnyWindowHandle, Entity<WorkspaceView>)> {
    let state = cx.global::<AppState>();
    let views = &state.views;
    let stack = if cfg!(windows) || crate::control::testing() { state.raised.iter().rev().copied().collect() } else { cx.window_stack().unwrap_or_default() };
    let (handle, view) = stack.iter().find_map(|w| views.iter().find(|(h, _)| h == w)).or(views.first())?;
    Some((*handle, view.upgrade()?))
}

/// The welcome window, while it is showing.
fn welcome(cx: &App) -> Option<AnyWindowHandle> {
    cx.global::<AppState>().windows.iter().find(|(_, id)| id.is_none()).map(|(h, _)| *h)
}

/// Open what macOS hands Tern: files and folders dropped on its Dock icon, opened with Finder's Open
/// With or `open -a Tern`.
pub fn open_urls(urls: &[String], cx: &mut App) {
    let dropped: Vec<PathBuf> = urls.iter().filter_map(|u| paths::from_url(u)).filter(|p| p.exists()).collect();
    open_all(dropped, cx);
}

/// Tern was started, maybe while it ran, with these files and folders. A file that isn't there yet opens empty.
#[cfg(windows)]
pub fn started_again(paths: Vec<PathBuf>, cx: &mut App) {
    let (there, new): (Vec<_>, Vec<_>) = paths.into_iter().partition(|p| p.exists());
    if there.is_empty() && new.is_empty() {
        match front_workspace(cx).map(|(handle, _)| handle).or_else(|| welcome(cx)) {
            Some(handle) => drop(handle.update(cx, |_, window, cx| raise(window, cx))),
            None => open_welcome(cx),
        }
    }
    if !there.is_empty() {
        open_all(there, cx);
    }
    let Some(first) = new.first() else { return };
    let Some((handle, view)) = workspace_for(paths::project_of(first), cx) else { return };
    let _ = handle.update(cx, |_, window, cx| {
        raise(window, cx);
        view.update(cx, |v, cx| new.into_iter().for_each(|path| v.open_path(path, None, window, cx)));
    });
}

fn open_all(mut dropped: Vec<PathBuf>, cx: &mut App) {
    // A VS Code workspace file that is open in a window behind the one in front is shown there.
    dropped.retain(|file| {
        let Some((handle, view)) = window_with(file, cx) else { return true };
        let shown = handle.update(cx, |_, window, cx| {
            window.activate_window();
            view.update(cx, |v, cx| v.show_code_workspace(file, window, cx))
        });
        shown.is_err()
    });
    // With no window open, one opens a window of its own.
    let file = dropped.iter().position(|p| codeworkspace::is_file(p) && p.is_file());
    match file.filter(|_| front_workspace(cx).is_none()) {
        Some(i) => {
            let mut others = dropped;
            let file = others.remove(i);
            open_code_workspace(file, others, welcome, cx);
        }
        None => open_paths(&dropped, cx),
    }
}

/// Open files and folders in the workspace in front. With none open, the first folder opens as one, or
/// else the project the first file is in, in place of the welcome window if that is showing.
fn open_paths(dropped: &[PathBuf], cx: &mut App) {
    let Some(first) = dropped.first() else { return };
    let folder = dropped.iter().find(|p| p.is_dir()).map(PathBuf::as_path).or_else(|| paths::project_of(first));
    let Some((handle, view)) = workspace_for(folder, cx) else { return };
    let _ = handle.update(cx, |_, window, cx| {
        raise(window, cx);
        view.update(cx, |v, cx| v.open_dropped(dropped, window, cx));
    });
}

/// The workspace in front. With none open, one opens on `folder`, in place of the welcome window.
fn workspace_for(folder: Option<&Path>, cx: &mut App) -> Option<(AnyWindowHandle, Entity<WorkspaceView>)> {
    if front_workspace(cx).is_none() {
        let folder = folder?;
        let welcome = welcome(cx);
        let ws = cx.global::<AppState>().store.with_folder(folder).cloned().unwrap_or_else(|| Workspace::new(folder));
        let id = ws.id.clone();
        put_workspace(ws, cx);
        open_workspace(&id, welcome, cx);
    }
    front_workspace(cx)
}

/// The open window that has this workspace file, when the one in front doesn't.
fn window_with(file: &Path, cx: &App) -> Option<(AnyWindowHandle, Entity<WorkspaceView>)> {
    let state = cx.global::<AppState>();
    let front = front_workspace(cx)?.0;
    let has = |id: &String| state.store.get(id).is_some_and(|w| w.sections.iter().any(|s| s.file.as_deref() == Some(file)));
    let mut with = state.windows.iter().filter_map(|(h, id)| id.as_ref().filter(|id| has(id)).map(|id| (*h, id)));
    if with.clone().any(|(h, _)| h == front) {
        return None;
    }
    window_of(with.next()?.1, cx)
}

/// Open a VS Code workspace file in a window: the one it was last open in, or a new one that holds
/// only it, in place of the window `replace` gives by then. `others` opened with it go to that window
/// too. A file that isn't one opens as any file does, which tells why.
fn open_code_workspace(file: PathBuf, others: Vec<PathBuf>, replace: impl FnOnce(&App) -> Option<AnyWindowHandle> + 'static, cx: &mut App) {
    let state = cx.global_mut::<AppState>();
    state.opening += 1;
    let saved: Vec<PathBuf> = state.store.state.workspaces.iter().flat_map(|w| &w.sections).filter_map(|s| s.file.clone()).collect();
    // Not on this thread, which every window waits for: the folders may be on a slow drive.
    let read = cx.background_spawn({
        let file = file.clone();
        async move { (codeworkspace::same_file(&file, &saved), codeworkspace::read(&file)) }
    });
    cx.spawn(async move |cx| {
        let (same, found) = read.await;
        cx.update(|cx| {
            cx.global_mut::<AppState>().opening -= 1;
            let Ok(cw) = found else {
                open_paths(&[vec![file], others].concat(), cx);
                if cx.global::<AppState>().windows.is_empty() {
                    open_welcome(cx);
                }
                return;
            };
            let file = same.unwrap_or(file);
            let replace = replace(cx);
            let known = cx.global::<AppState>().store.with_code_workspace(&file).map(|w| w.id.clone());
            let new = known.is_none();
            let id = known.unwrap_or_else(|| {
                let ws = codeworkspace::new_window(&file, &cw);
                let id = ws.id.clone();
                put_workspace(ws, cx);
                id
            });
            open_workspace(&id, replace, cx);
            let Some((handle, view)) = window_of(&id, cx) else { return };
            let _ = handle.update(cx, |_, window, cx| {
                view.update(cx, |v, cx| {
                    match new {
                        true => v.start_code_workspace(&file, window, cx),
                        false => drop(v.show_code_workspace(&file, window, cx)),
                    }
                    if let Some(text) = codeworkspace::missing_text(&file, &cw).filter(|_| new) {
                        v.show_notice(text, true, cx);
                    }
                    v.open_dropped(&others, window, cx);
                });
            });
        });
    })
    .detach();
}

/// The window a workspace is open in.
fn window_of(id: &str, cx: &App) -> Option<(AnyWindowHandle, Entity<WorkspaceView>)> {
    let state = cx.global::<AppState>();
    let (handle, _) = state.windows.iter().find(|(_, w)| w.as_deref() == Some(id))?;
    let (_, view) = state.views.iter().find(|(h, _)| h == handle)?;
    Some((*handle, view.upgrade()?))
}

pub fn open_welcome(cx: &mut App) {
    let options = window_options(None, cx);
    if let Ok((handle, _)) = gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| WelcomeView::new(window, cx))) {
        cx.global_mut::<AppState>().windows.push((handle, None));
        raised(handle, cx);
        activate(cx);
    }
}

pub fn close_window(handle: AnyWindowHandle, cx: &mut App) {
    forget_window(handle, cx);
    // Deferred: a click or key in the window itself (a recent workspace on the welcome screen, ⌘W,
    // ⇧⌘W, the menu) runs inside that window's update, which cannot be re-entered: it would stay open.
    cx.defer(move |cx| {
        let _ = handle.update(cx, |_, window, _| window.remove_window());
    });
}

pub fn forget_window(handle: AnyWindowHandle, cx: &mut App) {
    let state = cx.global_mut::<AppState>();
    let shown = state.windows.iter().position(|(h, _)| *h == handle).and_then(|ix| state.windows.remove(ix).1);
    if cfg!(windows) && state.windows.is_empty() && shown.is_some() {
        state.left_with = shown;
    }
    state.views.retain(|(h, _)| *h != handle);
    state.raised.retain(|h| *h != handle);
}

/// Quit, asking first when any window has files with unsaved changes.
pub fn quit(cx: &mut App) {
    quit_then_open(None, cx);
}

/// Quit as `quit` does; once Tern has exited, open `app` (an updated Tern) if given.
pub fn quit_then_open(app: Option<PathBuf>, cx: &mut App) {
    let views = cx.global::<AppState>().views.clone();
    let mut unsaved = 0;
    let mut first = None;
    for (handle, view) in &views {
        if let Some(v) = view.upgrade() {
            let n = v.update(cx, |v, cx| {
                v.save_now(cx);
                v.unsaved_count(cx)
            });
            if n > 0 && first.is_none() {
                first = Some(*handle);
            }
            unsaved += n;
        }
    }
    let Some(handle) = first else {
        if let Some(app) = &app {
            crate::update::open_after_exit(app);
        }
        cx.quit();
        return;
    };
    let message = if unsaved == 1 { "A file has unsaved changes.".to_string() } else { format!("{unsaved} files have unsaved changes.") };
    // Deferred: ⌘Q, the menu and a click on Restart run inside a window's update, and that window
    // cannot be updated again until they are handled, so the question would never show.
    cx.defer(move |cx| {
        let _ = handle.update(cx, |_, window, cx| {
            raise(window, cx);
            let answer = window.prompt(PromptLevel::Warning, &message, Some("Quit anyway? Your changes will be lost."), &["Quit without saving", "Cancel"], cx);
            cx.spawn(async move |cx| {
                if answer.await == Ok(0) {
                    if let Some(app) = &app {
                        crate::update::open_after_exit(app);
                    }
                    cx.update(|cx| cx.quit());
                }
            })
            .detach();
        });
    });
}

/// Ask for a folder, or a VS Code workspace file, and open it as a new workspace. Any other file opens
/// in the workspace in front.
pub fn open_folder(replace: Option<AnyWindowHandle>, cx: &mut App) {
    let picked = cx.prompt_for_paths(PathPromptOptions { files: true, directories: true, multiple: false, prompt: Some("Open".into()) });
    cx.spawn(async move |cx| {
        let Ok(Ok(Some(paths))) = picked.await else { return };
        let Some(folder) = paths.into_iter().next() else { return };
        cx.update(|cx| {
            if !folder.is_dir() {
                return if codeworkspace::is_file(&folder) { open_code_workspace(folder, vec![], move |_| replace, cx) } else { open_paths(&[folder], cx) };
            }
            let ws = Workspace::new(&folder);
            let id = ws.id.clone();
            put_workspace(ws, cx);
            open_workspace(&id, replace, cx);
        });
    })
    .detach();
}

pub fn set_menus(cx: &mut App) {
    let recent: Vec<MenuItem> =
        cx.global::<AppState>().store.recent_names(RECENT_IN_MENU).into_iter().map(|(id, name)| MenuItem::action(name, OpenRecent { id })).collect();
    let recent = if recent.is_empty() { vec![MenuItem::action("No recent workspaces", NewWindow).disabled(true)] } else { recent };
    let file = &cx.global::<Settings>().file;
    let theme_item =
        |name: &str, choice: ThemeChoice| MenuItem::action(name.to_string(), SetTheme { theme: choice.key().into() }).checked(file.theme == choice);
    let themes_that = |dark: bool| ThemeId::ALL.iter().filter(move |t| t.is_dark() == dark).map(|t| theme_item(t.name(), ThemeChoice::Fixed(*t)));
    let mut themes = vec![theme_item("Match system", ThemeChoice::System), MenuItem::separator()];
    themes.extend(themes_that(true));
    themes.push(MenuItem::separator());
    themes.extend(themes_that(false));
    let list = &file.terminal_list;
    let detail_item = |name: &str, value: &str, on: bool| MenuItem::action(name.to_string(), ToggleListDetail { detail: value.into() }).checked(on);
    let details = vec![
        detail_item("Folder", "folder", list.show_folder),
        detail_item("Branch", "branch", list.show_branch),
        detail_item("Running program", "program", list.show_program),
    ];
    let place_item =
        |name: &str, value: &str, at: ProjectList| MenuItem::action(name.to_string(), SetProjectList { at: value.into() }).checked(list.projects == at);
    let places = vec![place_item("On the left", "left", ProjectList::Left), place_item("On top", "top", ProjectList::Top)];
    let editor_item =
        |name: &str, at: EditorPosition| MenuItem::action(name.to_string(), SetEditorPosition { at: at.key().into() }).checked(file.editor.position == at);
    let editor_places = vec![
        editor_item("Beside the terminal", EditorPosition::Beside),
        editor_item("Above the terminal", EditorPosition::Above),
        editor_item("Below the terminal", EditorPosition::Below),
    ];
    let mut view = vec![
        MenuItem::action("Command palette…", CommandPalette),
        MenuItem::action("Go to file or terminal…", QuickOpen),
        MenuItem::separator(),
        MenuItem::action("Sidebar", ToggleSidebar),
        MenuItem::action("Files", ToggleFiles),
        MenuItem::action("Git status", ToggleGit),
        MenuItem::action("Remote Access", ToggleRemote),
        MenuItem::separator(),
        MenuItem::action("Focus terminal", FocusTerminal),
        MenuItem::action("Clear terminal", ClearTerminal),
        MenuItem::action("Next tab", NextTerminal),
        MenuItem::action("Previous tab", PrevTerminal),
        MenuItem::action("Split terminal", SplitTerminal),
        MenuItem::action("Show Claude Code or Codex as a chat", ToggleChat),
        MenuItem::action("Next terminal in tab", NextPane),
        MenuItem::action("Previous terminal in tab", PrevPane),
        MenuItem::action("Move terminal to its own tab", OwnTab),
        MenuItem::action("Next project", NextProject),
        MenuItem::action("Previous project", PrevProject),
        MenuItem::separator(),
        MenuItem::action("Focus Mode", ToggleFocusMode),
        MenuItem::action("Switch task", SwitchTask),
        MenuItem::action("Add task…", AddTask),
        MenuItem::separator(),
        MenuItem::action("Bigger text", FontBigger),
        MenuItem::action("Smaller text", FontSmaller),
        MenuItem::action("Default text size", FontReset),
        MenuItem::separator(),
        MenuItem::submenu(Menu::new("Theme").items(themes)),
        MenuItem::submenu(Menu::new("Show projects").items(places)),
        MenuItem::submenu(Menu::new("Show the editor").items(editor_places)),
        MenuItem::submenu(Menu::new("Each project shows").items(details)),
    ];
    if !crate::tether::AVAILABLE {
        view.retain(|item| !matches!(item, MenuItem::Action { action, .. } if action.partial_eq(&ToggleRemote)));
    }
    let mut tern = vec![MenuItem::action("Settings…", OpenSettings), MenuItem::action("Check for Updates…", CheckForUpdates), MenuItem::separator()];
    if cfg!(not(windows)) {
        tern.extend([
            MenuItem::os_submenu("Services", SystemMenuType::Services),
            MenuItem::separator(),
            MenuItem::action("Hide Tern", Hide),
            MenuItem::action("Hide others", HideOthers),
            MenuItem::action("Show all", ShowAll),
            MenuItem::separator(),
        ]);
    }
    tern.push(MenuItem::action("Quit Tern", Quit));
    cx.set_menus([
        Menu::new("Tern").items(tern),
        Menu::new("File").items([
            MenuItem::action("New terminal", NewTerminal),
            MenuItem::action("New terminal in folder…", NewTerminalInFolder),
            MenuItem::action("New project…", NewProject),
            MenuItem::action("New text file", NewTextFile),
            MenuItem::separator(),
            MenuItem::action("New window", NewWindow),
            MenuItem::action("Open folder or workspace…", OpenFolder),
            MenuItem::submenu(Menu::new("Open recent").items(recent)),
            MenuItem::separator(),
            MenuItem::action("Save file", SaveFile),
            MenuItem::action("Format document", FormatDocument),
            MenuItem::action("Rename workspace…", RenameWorkspace),
            MenuItem::separator(),
            MenuItem::action("Close tab", CloseTab),
            MenuItem::action("Close window", CloseWindow),
        ]),
        Menu::new("Edit").items([
            MenuItem::action("Undo", Undo),
            MenuItem::action("Redo", Redo),
            MenuItem::separator(),
            MenuItem::os_action("Cut", Cut, OsAction::Cut),
            MenuItem::os_action("Copy", Copy, OsAction::Copy),
            MenuItem::os_action("Paste", Paste, OsAction::Paste),
            MenuItem::os_action("Select all", SelectAll, OsAction::SelectAll),
        ]),
        Menu::new("View").items(view),
        Menu::new("Window").items([MenuItem::action("Minimize", Minimize), MenuItem::action("Zoom", Zoom)]),
        Menu::new("Help").items([MenuItem::action("Report an issue", ReportIssue)]),
    ]);
    crate::menubar::menus_changed(cx);
}

pub fn register_global_actions(cx: &mut App) {
    cx.on_action(|_: &Quit, cx| quit(cx));
    // Only macOS hides apps; GPUI has nothing behind these elsewhere.
    if cfg!(target_os = "macos") {
        cx.on_action(|_: &Hide, cx| cx.hide());
        cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
        cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    }
    cx.on_action(|_: &NewWindow, cx| open_welcome(cx));
    cx.on_action(|_: &OpenFolder, cx| open_folder(None, cx));
    // A workspace window adds the project to itself; anywhere else it opens in a new window.
    cx.on_action(|_: &NewProject, cx| open_folder(None, cx));
    cx.on_action(|a: &OpenRecent, cx| open_workspace(&a.id, None, cx));
    cx.on_action(|_: &OpenSettings, cx| open_settings(cx));
    cx.on_action(|_: &CheckForUpdates, cx| check_for_updates(cx));
    cx.on_action(|_: &ReportIssue, cx| crate::about::report_issue(cx));
    cx.on_action(|a: &SetTheme, cx| set_theme(&a.theme, cx));
    cx.on_action(|a: &ToggleListDetail, cx| toggle_list_detail(&a.detail, cx));
    cx.on_action(|a: &SetProjectList, cx| set_project_list(&a.at, cx));
    cx.on_action(|a: &SetEditorPosition, cx| set_editor_position(&a.at, cx));
}

/// Check for a new version now, and show the Settings page's Updates section, which says how it went.
pub fn check_for_updates(cx: &mut App) {
    crate::update::check(true, cx);
    open_settings_section(Some(crate::settings_page::Section::Updates), cx);
}

/// Show the Settings page in the frontmost workspace (behind a welcome window, if one is in front),
/// or open settings.json in the system's app for it when no workspace is open.
pub fn open_settings(cx: &mut App) {
    open_settings_section(None, cx);
}

fn open_settings_section(section: Option<crate::settings_page::Section>, cx: &mut App) {
    match front_workspace(cx) {
        // Deferred: a menu click runs inside that window's update, which cannot be re-entered.
        Some((handle, view)) => cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                raise(window, cx);
                view.update(cx, |v, cx| {
                    v.open_settings_page(window, cx);
                    if let Some(section) = section {
                        v.show_settings_section(section, cx);
                    }
                });
            });
        }),
        None => {
            let path = settings::ensure_file(cx);
            cx.open_with_system(&path)
        }
    }
}

pub fn set_theme(name: &str, cx: &mut App) {
    if let Some(choice) = ThemeChoice::from_key(name) {
        settings::update(cx, |f| f.theme = choice);
    }
}

/// Use `id` when "Match system" is chosen and macOS is as dark or light as the theme is.
pub fn set_system_theme(id: ThemeId, cx: &mut App) {
    settings::update(cx, |f| f.system_themes.set(id));
}

pub fn toggle_list_detail(detail: &str, cx: &mut App) {
    settings::update(cx, |f| {
        let l = &mut f.terminal_list;
        match detail {
            "folder" => l.show_folder = !l.show_folder,
            "branch" => l.show_branch = !l.show_branch,
            "program" => l.show_program = !l.show_program,
            _ => {}
        }
    });
}

pub fn set_minimap(on: bool, cx: &mut App) {
    settings::update(cx, |f| f.editor.minimap = on);
}

pub fn set_project_list(at: &str, cx: &mut App) {
    let at = if at == "top" { ProjectList::Top } else { ProjectList::Left };
    settings::update(cx, |f| f.terminal_list.projects = at);
}

/// Where the editor goes. An unknown place changes nothing.
pub fn set_editor_position(at: &str, cx: &mut App) {
    if let Some(at) = EditorPosition::from_key(at) {
        settings::update(cx, |f| f.editor.position = at);
    }
}
