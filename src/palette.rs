//! The command palette (⇧⌘P) and quick open (⌘P), shown over the window: a search field over a list.
//! ↑ ↓ move, Enter picks, Escape or a click outside closes. The palette lists what the menus and
//! shortcuts do, Format document first. Quick open finds the project's files by name and the
//! window's terminals, marked apart; it reads the file names once, when it opens. The same list asks
//! which folder of a workspace a new terminal starts in, and what to format text as.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui_kit::base::actions::Cancel;
use gpui_kit::component::command::{Command, CommandItem, CommandState};
use gpui_kit::component::{Icon, IndexPath, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::actions::ToggleRendered;
use crate::bindings::Bindings;
use crate::editor::Source;
use crate::fileicons;
use crate::format::{self, FORMATS, Format};
use crate::theme::{self, c};
use crate::ui;

/// File names read for quick open at most; a bigger folder (a home folder) is cut there.
const MAX_FILES: usize = 50_000;
/// Files quick open lists at most.
const MAX_RESULTS: usize = 60;

pub enum PaletteEvent {
    Close,
    OpenFile(PathBuf),
    /// A terminal, by id.
    Terminal(String),
    /// A new terminal in this folder of the workspace, by its project's id.
    NewTerminal(String),
    /// Format the text the list was opened for as this.
    Format(Rc<Source>, &'static Format),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    Commands,
    Open,
    /// Where a workspace's new terminal starts.
    Folder,
    /// What to format text as.
    Format,
}

/// A folder of the workspace a new terminal can start in.
#[derive(Clone)]
pub struct Place {
    /// Id of its project (group).
    pub project: String,
    pub name: String,
    /// Its path, shortened for display.
    pub folder: String,
}

/// A terminal quick open can switch to.
#[derive(Clone)]
pub struct TerminalEntry {
    pub id: String,
    pub name: String,
    /// Its folder, shortened for display.
    pub folder: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Hit {
    Terminal(usize),
    File(usize),
    Place(usize),
    Format(usize),
}

/// A command as the palette lists it.
struct Cmd {
    label: SharedString,
    keywords: &'static [&'static str],
    icon: &'static str,
    action: Box<dyn Action>,
}

/// Everything the palette lists, in order (src/bindings.rs). Each shows its shortcut by itself.
/// `rendered`: whether the open Markdown file is shown formatted; None when no such file is open.
fn commands(rendered: Option<bool>, cx: &App) -> Vec<Cmd> {
    let listed = cx.global::<Bindings>().commands.iter();
    let mut list: Vec<Cmd> =
        listed.filter_map(|c| Some(Cmd { label: c.label.clone().into(), keywords: c.keywords, icon: c.icon?, action: c.action.boxed_clone() })).collect();
    if let Some(rendered) = rendered {
        let (label, icon) = if rendered { ("Markdown: Show source", "icons/file-text.svg") } else { ("Markdown: Open preview", "icons/eye.svg") };
        list.insert(1.min(list.len()), Cmd { label: label.into(), keywords: &["md", "formatted", "rendered"], icon, action: Box::new(ToggleRendered) });
    }
    list
}

pub struct Palette {
    mode: Mode,
    state: Entity<CommandState>,
    focus: FocusHandle,
    /// The folders quick open looks in, each with what its files are listed under: nothing for a project's
    /// one, its name for each of a workspace's.
    folders: Vec<(String, PathBuf)>,
    terminals: Vec<TerminalEntry>,
    places: Vec<Place>,
    /// The text to format, when the list asks what as.
    source: Option<Rc<Source>>,
    /// What formats each of `FORMATS` here, once that has been looked up.
    formatters: Vec<String>,
    rendered: Option<bool>,
    /// The files in `folders`, as listed: each folder's after the one before, by path with forward slashes.
    files: Vec<String>,
    /// Where each folder's files start in `files`.
    starts: Vec<usize>,
    query: String,
    hits: Vec<Hit>,
    /// The row to select once the list has been drawn: it has none before.
    select: Option<usize>,
}

impl EventEmitter<PaletteEvent> for Palette {}

impl Palette {
    fn empty(mode: Mode, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Palette {
            mode,
            state: cx.new(|cx| CommandState::new(window, cx)),
            focus: cx.focus_handle(),
            folders: vec![],
            terminals: vec![],
            places: vec![],
            source: None,
            formatters: vec![],
            rendered: None,
            files: vec![],
            starts: vec![],
            query: String::new(),
            hits: vec![],
            select: None,
        }
    }

    pub fn commands(rendered: Option<bool>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Palette { rendered, ..Self::empty(Mode::Commands, window, cx) }
    }

    pub fn open(folders: Vec<(String, PathBuf)>, terminals: Vec<TerminalEntry>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut palette = Palette { folders, terminals, ..Self::empty(Mode::Open, window, cx) };
        palette.rank();
        palette.read_files(window, cx);
        palette
    }

    /// Ask which of `places` a new terminal starts in, with the one at `current` picked by Enter.
    pub fn folder(places: Vec<Place>, current: usize, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut palette = Palette { places, select: Some(current), ..Self::empty(Mode::Folder, window, cx) };
        palette.rank();
        palette
    }

    /// Ask what to format `source` as, with its likely format picked by Enter.
    pub fn format(source: Source, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let text = source.part.clone().and_then(|part| source.text.get(part)).unwrap_or(&source.text);
        let select = Some(format::likely(&source.file, text));
        let file = source.file.clone();
        let mut palette = Palette { source: Some(Rc::new(source)), select, ..Self::empty(Mode::Format, window, cx) };
        palette.rank();
        let task = cx.background_spawn(async move { format::available(&file) });
        cx.spawn(async move |this, cx| {
            let formatters = task.await;
            let _ = this.update(cx, |this, cx| {
                this.formatters = formatters;
                cx.notify();
            });
        })
        .detach();
        palette
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn focus_query(&self, window: &mut Window, cx: &mut App) {
        self.state.update(cx, |s, cx| s.focus(window, cx));
    }

    /// Whether the keyboard is in the palette (so closing it should put focus back).
    pub fn has_focus(&self, window: &Window, cx: &App) -> bool {
        self.focus.contains_focused(window, cx)
    }

    fn read_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let folders = self.folders.clone();
        self.state.update(cx, |s, cx| s.set_loading(true, window, cx));
        let task = cx.background_spawn(async move { list_all(&folders) });
        cx.spawn_in(window, async move |this, cx| {
            let (files, starts) = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.files = files;
                this.starts = starts;
                this.rank();
                this.state.update(cx, |s, cx| s.set_loading(false, window, cx));
                cx.notify();
            });
        })
        .detach();
    }

    fn set_query(&mut self, query: &str, cx: &mut Context<Self>) {
        self.query = query.to_string();
        self.rank();
        cx.notify();
    }

    fn rank(&mut self) {
        self.hits = match self.mode {
            Mode::Folder => rank_places(&self.query, &self.places),
            Mode::Format => rank_formats(&self.query),
            _ => rank(&self.query, &self.terminals, &self.files),
        };
    }

    /// Where the file listed at `i` is.
    fn path_of(&self, i: usize) -> Option<PathBuf> {
        let at = self.starts.iter().rposition(|start| *start <= i)?;
        let ((name, folder), file) = (self.folders.get(at)?, self.files.get(i)?);
        Some(folder.join(if name.is_empty() { file } else { file.get(name.len() + 1..)? }))
    }

    fn pick(&mut self, ix: IndexPath, cx: &mut Context<Self>) {
        match self.hits.get(ix.row) {
            Some(Hit::Terminal(i)) => cx.emit(PaletteEvent::Terminal(self.terminals[*i].id.clone())),
            Some(Hit::File(i)) => {
                if let Some(path) = self.path_of(*i) {
                    cx.emit(PaletteEvent::OpenFile(path));
                }
            }
            Some(Hit::Place(i)) => cx.emit(PaletteEvent::NewTerminal(self.places[*i].project.clone())),
            Some(Hit::Format(i)) => {
                if let Some(source) = self.source.clone() {
                    cx.emit(PaletteEvent::Format(source, &FORMATS[*i]));
                }
            }
            None => {}
        }
        cx.emit(PaletteEvent::Close);
    }

    /// The icon of a file or a folder. None: a terminal, or a format.
    fn file_icon(&self, hit: &Hit) -> Option<fileicons::Name> {
        match hit {
            Hit::Terminal(_) | Hit::Format(_) => None,
            Hit::File(i) => Some(fileicons::of(self.files[*i].rsplit('/').next().unwrap_or_default())),
            Hit::Place(_) => Some(fileicons::FOLDER),
        }
    }

    /// A quick open row: an icon, the name, where it is, and "Terminal" for a terminal.
    fn hit_item(&self, hit: Hit) -> CommandItem {
        let file_icon = self.file_icon(&hit);
        let other_icon = if matches!(hit, Hit::Format(_)) { "icons/wand-sparkles.svg" } else { "icons/square-terminal.svg" };
        let (name, detail, kind) = match hit {
            Hit::Terminal(i) => {
                let t = &self.terminals[i];
                (t.name.clone(), t.folder.clone(), "Terminal")
            }
            Hit::File(i) => {
                let p = &self.files[i];
                let (dir, name) = p.rsplit_once('/').unwrap_or(("", p));
                (name.to_string(), dir.to_string(), "")
            }
            Hit::Place(i) => {
                let p = &self.places[i];
                (p.name.clone(), p.folder.clone(), "")
            }
            Hit::Format(i) => (FORMATS[i].name.to_string(), self.formatters.get(i).cloned().unwrap_or_default(), ""),
        };
        CommandItem::new().label(name.clone()).child(move |_, _| {
            div()
                .w_full()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(match file_icon {
                    Some(icon) => fileicons::icon(icon).into_any_element(),
                    None => ui::icon(other_icon, 16.).into_any_element(),
                })
                .child(div().flex_none().text_color(c(theme::TEXT)).child(name.clone()))
                .child(div().flex_1().min_w_0().truncate().text_size(px(12.)).text_color(c(theme::FAINT)).child(detail.clone()))
                .when(!kind.is_empty(), |d| d.child(div().flex_none().text_size(px(11.5)).text_color(c(theme::FAINT)).child(kind)))
        })
    }

    // ---------- tests ----------

    pub fn test_set_query(&mut self, query: String, window: &mut Window, cx: &mut Context<Self>) {
        self.state.update(cx, |s, cx| s.set_query(query, window, cx));
    }

    /// What the palette lists for the query typed, as its rows read (for tests).
    pub fn test_state(&self, cx: &App) -> serde_json::Value {
        let state = self.state.read(cx);
        let query = state.query(cx).to_string();
        let items: Vec<String> = match self.mode {
            Mode::Commands => {
                let q = query.to_lowercase();
                commands(self.rendered, cx)
                    .into_iter()
                    .filter(|c| c.label.to_lowercase().contains(&q) || c.keywords.iter().any(|k| k.contains(&q)))
                    .map(|c| c.label.to_string())
                    .collect()
            }
            Mode::Open | Mode::Folder | Mode::Format => self
                .hits
                .iter()
                .map(|h| match h {
                    Hit::Terminal(i) => format!("terminal:{}", self.terminals[*i].name),
                    Hit::File(i) => self.files[*i].clone(),
                    Hit::Place(i) => self.places[*i].name.clone(),
                    Hit::Format(i) => FORMATS[*i].name.to_string(),
                })
                .collect(),
        };
        let icons: Vec<_> = self.hits.iter().map(|h| self.file_icon(h)).collect();
        let mode = match self.mode {
            Mode::Commands => "commands",
            Mode::Open => "open",
            Mode::Folder => "folder",
            Mode::Format => "format",
        };
        serde_json::json!({ "mode": mode, "query": query, "items": items, "icons": icons, "selected": state.selected_index().map(|i| i.row), "files": self.files.len(), "formatters": self.formatters })
    }
}

/// The files of every folder, each listed after its folder's name if it has one, and where each folder's start.
fn list_all(folders: &[(String, PathBuf)]) -> (Vec<String>, Vec<usize>) {
    let (mut files, mut starts) = (vec![], vec![]);
    for (name, folder) in folders {
        starts.push(files.len());
        let found = list_files(folder).into_iter();
        files.extend(found.map(|f| if name.is_empty() { f } else { format!("{name}/{f}") }));
    }
    (files, starts)
}

/// The files under `root` that git doesn't ignore (also outside a repository), relative and sorted.
fn list_files(root: &Path) -> Vec<String> {
    let mut out = vec![];
    let walk = ignore::WalkBuilder::new(root).hidden(false).require_git(false).filter_entry(|e| e.file_name() != ".git").build();
    for entry in walk.flatten() {
        if entry.file_type().is_some_and(|t| t.is_file())
            && let Ok(rel) = entry.path().strip_prefix(root)
        {
            out.push(rel.to_string_lossy().into_owned());
            if out.len() >= MAX_FILES {
                break;
            }
        }
    }
    out.sort();
    out
}

/// How well `query` matches `path`, or None. Higher is better: the file's name starting with the
/// query, then containing it, then the path containing it, then the query's letters in order in the
/// name, then in the path; a shorter path wins a tie. Spaces in the query are ignored, case too.
pub fn score(query: &str, path: &str) -> Option<i64> {
    let q: String = query.chars().filter(|c| !c.is_whitespace()).flat_map(char::to_lowercase).collect();
    if q.is_empty() {
        return Some(0);
    }
    let p = path.to_lowercase();
    let name = p.rsplit('/').next().unwrap_or(&p);
    let in_order = |hay: &str| {
        let mut chars = hay.chars();
        q.chars().all(|c| chars.any(|h| h == c))
    };
    let short = -(p.chars().count() as i64);
    let tier = if name.starts_with(&q) {
        5
    } else if name.contains(&q) {
        4
    } else if p.contains(&q) {
        3
    } else if in_order(name) {
        2
    } else if in_order(&p) {
        1
    } else {
        return None;
    };
    Some(tier * 10_000 + short)
}

/// What quick open lists for a query: matching terminals first, then the best files.
fn rank(query: &str, terminals: &[TerminalEntry], files: &[String]) -> Vec<Hit> {
    let mut terms: Vec<(i64, usize)> =
        terminals.iter().enumerate().filter_map(|(i, t)| score(query, &t.name).map(|s| s + 1).max(score(query, &t.folder)).map(|s| (s, i))).collect();
    terms.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut found: Vec<(i64, usize)> = files.iter().enumerate().filter_map(|(i, f)| score(query, f).map(|s| (s, i))).collect();
    // Files are sorted by path, so an equal score keeps that order.
    found.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    found.truncate(MAX_RESULTS);
    terms.into_iter().map(|(_, i)| Hit::Terminal(i)).chain(found.into_iter().map(|(_, i)| Hit::File(i))).collect()
}

/// The folders that match, best first; all of them, in the workspace's order, with nothing typed.
fn rank_places(query: &str, places: &[Place]) -> Vec<Hit> {
    let mut found: Vec<(i64, usize)> =
        places.iter().enumerate().filter_map(|(i, p)| score(query, &p.name).map(|s| s + 1).max(score(query, &p.folder)).map(|s| (s, i))).collect();
    found.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    found.into_iter().map(|(_, i)| Hit::Place(i)).collect()
}

/// The formats that match, best first; all of them, in their order, with nothing typed.
fn rank_formats(query: &str) -> Vec<Hit> {
    let mut found: Vec<(i64, usize)> = FORMATS.iter().enumerate().filter_map(|(i, f)| score(query, f.name).map(|s| (s, i))).collect();
    found.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    found.into_iter().map(|(_, i)| Hit::Format(i)).collect()
}

impl Render for Palette {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let me = cx.entity().downgrade();
        if let Some(row) = self.select.take() {
            let state = self.state.clone();
            window.defer(cx, move |window, cx| state.update(cx, |s, cx| s.set_selected_index(Some(IndexPath::new(row)), window, cx)));
        }
        let command = Command::new(&self.state).large().bordered(false).max_h(px(380.));
        let command = match self.mode {
            Mode::Commands => command
                .placeholder("Type a command")
                .highlight_matches(true)
                .items(
                    commands(self.rendered, cx)
                        .into_iter()
                        .map(|c| CommandItem::new().label(c.label).keywords(c.keywords.iter().copied()).icon(Icon::default().path(c.icon)).action(c.action)),
                )
                // The command's action was sent first, from inside the palette.
                .on_confirm({
                    let me = me.clone();
                    move |_, _, cx| {
                        let _ = me.update(cx, |_, cx| cx.emit(PaletteEvent::Close));
                    }
                })
                .empty(|_, _, _| div().p(px(14.)).text_color(c(theme::MUTED)).child("No command matches.")),
            Mode::Open | Mode::Folder | Mode::Format => command
                .placeholder(match self.mode {
                    Mode::Folder => "Choose the folder the new terminal starts in",
                    Mode::Format if self.source.as_ref().is_some_and(|s| s.part.is_some()) => "Format the selection as",
                    Mode::Format => "Format as",
                    _ => "Find a file or a terminal by name",
                })
                .filterable(false)
                .items(self.hits.iter().map(|h| self.hit_item(*h)))
                .on_query({
                    let me = me.clone();
                    move |q, _, cx| {
                        let q = q.to_string();
                        let _ = me.update(cx, |this, cx| this.set_query(&q, cx));
                    }
                })
                .on_confirm({
                    let me = me.clone();
                    move |ix, _, cx| {
                        let _ = me.update(cx, |this, cx| this.pick(ix, cx));
                    }
                })
                .empty({
                    let none = match self.mode {
                        Mode::Folder => "No folder matches.",
                        Mode::Format => "No format matches.",
                        _ => "No file or terminal matches.",
                    };
                    move |_, _, _| div().p(px(14.)).text_color(c(theme::MUTED)).child(none)
                }),
        };
        div()
            .id("palette")
            .track_focus(&self.focus)
            // Escape closes at once, even with something typed (the field alone would clear it first).
            .capture_action(cx.listener(|_, _: &Cancel, _, cx| {
                cx.stop_propagation();
                cx.emit(PaletteEvent::Close);
            }))
            .w(px(580.))
            .rounded(px(10.))
            .border_1()
            .border_color(c(theme::LINE_STRONG))
            .bg(c(theme::RAISED))
            .shadow_lg()
            .overflow_hidden()
            .child(command)
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that brings in GPUI's `test` macro in place of the standard one.
    use super::{FORMATS, Hit, Place, TerminalEntry, list_all, rank, rank_formats, rank_places, score};
    use std::path::PathBuf;

    #[test]
    fn scores_names_before_paths() {
        let s = |q: &str, p: &str| score(q, p);
        assert!(s("work", "src/workspace.rs") > s("work", "docs/network.md"), "a name starting with it beats one containing it");
        assert!(s("space", "src/workspace.rs") > s("space", "space/notes.md"), "the name beats a folder");
        assert!(s("wsp", "src/workspace.rs").is_some(), "letters in order match");
        assert!(s("srcws", "src/workspace.rs").is_some(), "across the path too");
        assert_eq!(s("xyz", "src/workspace.rs"), None);
        assert!(s("main", "src/main.rs") > s("main", "src/deep/folder/main.rs"), "a shorter path wins a tie");
        assert_eq!(s("Work Space", "src/workspace.rs"), s("workspace", "src/workspace.rs"), "spaces and case are ignored");
        assert_eq!(s("", "anything"), Some(0));
    }

    #[test]
    fn lists_terminals_before_files() {
        let terms = vec![
            TerminalEntry { id: "a".into(), name: "server".into(), folder: "~/app".into() },
            TerminalEntry { id: "b".into(), name: "tests".into(), folder: "~/app/tests".into() },
        ];
        let files: Vec<String> = ["README.md", "src/server.rs", "tests/server_test.rs"].map(String::from).to_vec();
        assert_eq!(rank("serv", &terms, &files), vec![Hit::Terminal(0), Hit::File(1), Hit::File(2)]);
        assert_eq!(rank("tests", &terms, &files), vec![Hit::Terminal(1), Hit::File(2)]);
        assert_eq!(rank("app", &terms, &files), vec![Hit::Terminal(0), Hit::Terminal(1)], "terminals are found by their folder too");
        assert_eq!(rank("", &terms, &files).len(), 5, "everything, with nothing typed");
    }

    #[test]
    fn finds_a_workspaces_folder_by_name_or_path() {
        let place = |name: &str, folder: &str| Place { project: name.into(), name: name.into(), folder: folder.into() };
        let places = [place("Frontend", "~/w/RaptorXFrontend"), place("Backend", "~/w/RaptorXBackend")];
        assert_eq!(rank_places("", &places), vec![Hit::Place(0), Hit::Place(1)], "in the workspace's order");
        assert_eq!(rank_places("back", &places), vec![Hit::Place(1)]);
        assert_eq!(rank_places("raptorxfront", &places), vec![Hit::Place(0)], "by its folder too");
        assert!(rank_places("zzz", &places).is_empty());
    }

    #[test]
    fn finds_a_format_by_name() {
        let names = |q: &str| rank_formats(q).iter().filter_map(|h| if let Hit::Format(i) = h { Some(FORMATS[*i].name) } else { None }).collect::<Vec<_>>();
        assert_eq!(names("").len(), FORMATS.len());
        assert_eq!(names("json"), ["JSON"]);
        assert_eq!(names("js")[0], "JSON");
        assert!(names("js").contains(&"JavaScript"));
        assert_eq!(names("c")[0], "C", "the shortest name first");
        assert!(names("zzz").is_empty());
    }

    #[test]
    fn lists_the_files_of_every_folder_under_its_name() {
        let top = std::env::temp_dir().join(format!("tern-list-{}", std::process::id()));
        for f in ["one/a.txt", "one/src/b.txt", "two/a.txt"] {
            std::fs::create_dir_all(top.join(f).parent().unwrap()).unwrap();
            std::fs::write(top.join(f), "").unwrap();
        }
        let folders: Vec<(String, PathBuf)> = vec![("One".into(), top.join("one")), ("Empty".into(), top.join("none")), ("Two".into(), top.join("two"))];
        let (files, starts) = list_all(&folders);
        assert_eq!((files, starts), (vec!["One/a.txt".to_string(), "One/src/b.txt".into(), "Two/a.txt".into()], vec![0, 2, 2]));
        assert_eq!(list_all(&[(String::new(), top.join("two"))]).0, ["a.txt"], "a project's have no name before them");
        let _ = std::fs::remove_dir_all(&top);
    }
}
