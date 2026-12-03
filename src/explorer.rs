//! Folder tree for the active terminal's project. Folders are read in the background when opened;
//! only the rows on screen are built.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::paths;
use crate::theme::{self, c};
use crate::ui::{self, icon_button};

const ROW_H: f32 = 25.;
const HIDDEN: [&str; 2] = [".git", ".DS_Store"];
const MAX_ENTRIES: usize = 5_000;

pub enum ExplorerEvent {
    OpenFile(PathBuf),
    NewTerminal(PathBuf),
}

#[derive(Clone)]
struct Entry {
    name: String,
    path: PathBuf,
    is_dir: bool,
    is_link: bool,
}

enum Row {
    Item { entry: Entry, depth: usize },
    Note { text: String, depth: usize },
}

pub struct Explorer {
    root: Option<PathBuf>,
    expanded: HashSet<PathBuf>,
    cache: HashMap<PathBuf, Result<Vec<Entry>, String>>,
    rows: Vec<Row>,
    active_file: Option<PathBuf>,
    scroll: UniformListScrollHandle,
    loading: bool,
}

impl EventEmitter<ExplorerEvent> for Explorer {}

/// Natural order: "file2" before "file10", ignoring case.
fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let (mut ai, mut bi) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (ai.peek().copied(), bi.peek().copied()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, _) => return std::cmp::Ordering::Less,
            (_, None) => return std::cmp::Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let mut na = String::new();
                while let Some(d) = ai.peek().copied().filter(char::is_ascii_digit) {
                    na.push(d);
                    ai.next();
                }
                let mut nb = String::new();
                while let Some(d) = bi.peek().copied().filter(char::is_ascii_digit) {
                    nb.push(d);
                    bi.next();
                }
                let ord = na.trim_start_matches('0').len().cmp(&nb.trim_start_matches('0').len()).then(na.cmp(&nb));
                if ord.is_ne() {
                    return ord;
                }
            }
            (Some(x), Some(y)) => {
                let ord = x.to_lowercase().cmp(y.to_lowercase());
                if ord.is_ne() {
                    return ord;
                }
                ai.next();
                bi.next();
            }
        }
    }
}

fn read_dir(dir: &Path) -> Result<Vec<Entry>, String> {
    let read = std::fs::read_dir(dir).map_err(|_| "Can't read this folder.".to_string())?;
    let mut out: Vec<Entry> = read
        .filter_map(Result::ok)
        .filter(|e| !HIDDEN.contains(&e.file_name().to_string_lossy().as_ref()))
        .map(|e| {
            let path = e.path();
            let ft = e.file_type().ok();
            let is_link = ft.is_some_and(|t| t.is_symlink());
            let is_dir = if is_link { path.is_dir() } else { ft.is_some_and(|t| t.is_dir()) };
            Entry { name: e.file_name().to_string_lossy().into_owned(), path, is_dir, is_link }
        })
        .collect();
    out.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| natural_cmp(&a.name, &b.name)));
    Ok(out)
}

impl Explorer {
    pub fn new() -> Self {
        Explorer {
            root: None,
            expanded: HashSet::new(),
            cache: HashMap::new(),
            rows: vec![],
            active_file: None,
            scroll: UniformListScrollHandle::new(),
            loading: false,
        }
    }

    pub fn set_root(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        if self.root.as_ref() == Some(&root) {
            return;
        }
        self.root = Some(root);
        self.cache.clear();
        self.rows.clear();
        self.refresh(cx);
    }

    pub fn row_names(&self) -> Vec<String> {
        self.rows.iter().filter_map(|r| match r { Row::Item { entry, depth } => Some(format!("{}{}", "  ".repeat(*depth), entry.name)), _ => None }).collect()
    }

    pub fn set_active_file(&mut self, path: Option<PathBuf>, cx: &mut Context<Self>) {
        if self.active_file != path {
            self.active_file = path;
            cx.notify();
        }
    }

    /// Re-read the root and every open folder in the background, keeping what is open.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else { return };
        let mut dirs = vec![root.clone()];
        dirs.extend(self.expanded.iter().filter(|p| p.starts_with(&root)).cloned());
        self.load(dirs, true, cx);
    }

    fn load(&mut self, dirs: Vec<PathBuf>, replace: bool, cx: &mut Context<Self>) {
        self.loading = true;
        let task = cx.background_spawn(async move { dirs.into_iter().map(|d| { let r = read_dir(&d); (d, r) }).collect::<Vec<_>>() });
        cx.spawn(async move |this, cx| {
            let results = task.await;
            let _ = this.update(cx, |this, cx| {
                if replace {
                    this.cache.clear();
                }
                this.cache.extend(results);
                this.loading = false;
                this.rebuild();
                cx.notify();
            });
        })
        .detach();
    }

    fn rebuild(&mut self) {
        let mut rows = vec![];
        if let Some(root) = &self.root {
            self.walk(root, 0, &mut rows);
        }
        self.rows = rows;
    }

    fn walk(&self, dir: &Path, depth: usize, rows: &mut Vec<Row>) {
        match self.cache.get(dir) {
            None => {}
            Some(Err(e)) => rows.push(Row::Note { text: e.clone(), depth }),
            Some(Ok(entries)) if entries.is_empty() && depth == 0 => {
                rows.push(Row::Note { text: "This folder is empty.".into(), depth })
            }
            Some(Ok(entries)) => {
                for e in entries.iter().take(MAX_ENTRIES) {
                    rows.push(Row::Item { entry: e.clone(), depth });
                    if e.is_dir && self.expanded.contains(&e.path) {
                        self.walk(&e.path, depth + 1, rows);
                    }
                }
                if entries.len() > MAX_ENTRIES {
                    rows.push(Row::Note { text: format!("{} more items not shown.", entries.len() - MAX_ENTRIES), depth });
                }
            }
        }
    }

    fn click(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(Row::Item { entry, .. }) = self.rows.get(ix) else { return };
        let entry = entry.clone();
        if entry.is_dir {
            if !self.expanded.remove(&entry.path) {
                self.expanded.insert(entry.path.clone());
                if !self.cache.contains_key(&entry.path) {
                    self.load(vec![entry.path], false, cx);
                    return;
                }
            }
            self.rebuild();
            cx.notify();
        } else {
            cx.emit(ExplorerEvent::OpenFile(entry.path));
        }
    }

    fn collapse_all(&mut self, cx: &mut Context<Self>) {
        if let Some(root) = &self.root {
            self.expanded.retain(|p| !p.starts_with(root));
        }
        self.rebuild();
        cx.notify();
    }

    fn render_rows(&mut self, range: std::ops::Range<usize>, _: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        range
            .filter_map(|ix| {
                let row = self.rows.get(ix)?;
                Some(match row {
                    Row::Note { text, depth } => div()
                        .h(px(ROW_H))
                        .pl(px(24. + *depth as f32 * 14.))
                        .flex()
                        .items_center()
                        .text_size(px(12.))
                        .text_color(c(theme::FAINT))
                        .child(text.clone())
                        .into_any_element(),
                    Row::Item { entry, depth } => {
                        let open = entry.is_dir && self.expanded.contains(&entry.path);
                        let active = self.active_file.as_ref() == Some(&entry.path);
                        let dotfile = entry.name.starts_with('.');
                        let path = entry.path.clone();
                        let name_color = if active {
                            c(0xffffff)
                        } else if dotfile {
                            c(theme::MUTED)
                        } else if entry.is_dir {
                            c(0xc8d2e2)
                        } else {
                            c(theme::TEXT)
                        };
                        div()
                            .id(("tree-row", ix))
                            .group("tree-row")
                            .h(px(ROW_H))
                            .w_full()
                            .flex()
                            .items_center()
                            .gap(px(3.))
                            .pl(px(10. + *depth as f32 * 14.))
                            .pr(px(8.))
                            .when(active, |d| d.bg(c(theme::RAISED)))
                            .when(!active, |d| d.hover(|s| s.bg(c(theme::HOVER))))
                            .on_click(cx.listener(move |this, _, _, cx| this.click(ix, cx)))
                            .child(
                                div().w(px(16.)).flex().justify_center().text_color(c(theme::FAINT)).when(entry.is_dir, |d| {
                                    d.child(ui::icon(if open { "icons/chevron-down.svg" } else { "icons/chevron-right.svg" }, 12.))
                                }),
                            )
                            .child(div().flex_1().min_w_0().truncate().text_color(name_color).child(entry.name.clone()))
                            .when(entry.is_link, |d| d.child(div().text_size(px(10.5)).text_color(c(theme::FAINT)).child("link")))
                            .when(entry.is_dir, |d| {
                                d.child(
                                    div()
                                        .id(("tree-term", ix))
                                        .invisible()
                                        .group_hover("tree-row", |s| s.visible())
                                        .child(icon_button(("tree-term-btn", ix), "icons/terminal.svg", "Open a terminal here").on_click(
                                            cx.listener(move |_, _, _, cx| cx.emit(ExplorerEvent::NewTerminal(path.clone()))),
                                        )),
                                )
                            })
                            .into_any_element()
                    }
                })
            })
            .collect()
    }
}

impl Render for Explorer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let home = paths::home();
        let title = self.root.as_ref().map(|r| paths::file_name(r)).unwrap_or_default();
        let tip = self.root.as_ref().map(|r| paths::tildify(r, &home)).unwrap_or_default();
        let root = self.root.clone();
        let root2 = self.root.clone();
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(ui::panel_header(
                div().id("explorer-title").truncate().font_weight(FontWeight::SEMIBOLD).child(title).tooltip(ui::tooltip(tip)),
                div()
                    .flex()
                    .gap(px(1.))
                    .child(icon_button("ex-term", "icons/terminal.svg", "Open a terminal in this folder").on_click(cx.listener(move |_, _, _, cx| {
                        if let Some(r) = &root {
                            cx.emit(ExplorerEvent::NewTerminal(r.clone()));
                        }
                    })))
                    .child(icon_button("ex-reveal", "icons/external-link.svg", "Show in Finder").on_click(cx.listener(move |_, _, _, cx| {
                        if let Some(r) = &root2 {
                            cx.reveal_path(r);
                        }
                    })))
                    .child(icon_button("ex-collapse", "icons/chevrons-down-up.svg", "Collapse all folders").on_click(cx.listener(|this, _, _, cx| this.collapse_all(cx))))
                    .child(icon_button("ex-refresh", "icons/refresh-cw.svg", "Refresh").on_click(cx.listener(|this, _, _, cx| this.refresh(cx)))),
            ))
            .child(
                uniform_list("tree", self.rows.len(), cx.processor(Self::render_rows))
                    .track_scroll(&self.scroll)
                    .flex_1()
                    .py(px(4.)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::natural_cmp;

    #[test]
    fn natural_order() {
        let mut v = vec!["file10", "File2", "file1", "a", "B"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, vec!["a", "B", "file1", "File2", "file10"]);
    }
}
