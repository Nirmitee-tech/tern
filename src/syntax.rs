//! An open file's syntax tree: its colours, the blocks that fold, and the ones a line is in. The editor draws and
//! folds from what it is given here. Its own adapter keeps the tree to itself and folds from whichever part of the tree
//! starts on a line, which in Python is the rest of a function and in YAML the rest of the file (docs/history.md).
//!
//! Trees are walked with a cursor, never by a function calling itself, as in src/definition.

use std::cell::{Ref, RefCell};
use std::ops::{Range, RangeInclusive};
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::highlighter::{LanguageRegistry, SyntaxHighlighter};
use gpui_kit::component::input::{EditorState, FoldRange, HighlightStyleResolver, InputEdit, InputHighlighter, InputHighlighterFactory, Rope, RopeExt};
use gpui_kit::*;
use tree_sitter::{Node, Point, Tree};

/// How long the window may wait for an edit to be read. Almost every edit takes less, in a long file too, since only
/// what it changed is read again.
const AT_ONCE: Duration = Duration::from_millis(2);
/// The rest is read away from the window, once the typing pauses for this long.
const PAUSE: Duration = Duration::from_millis(150);

/// Lines that belong together: an object, a function, a loop.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Block {
    /// The line that stays when it is folded.
    pub start: usize,
    /// The first line after the ones inside it: the one that closes it, if it has one.
    pub end: usize,
    /// Its first line says where you are: `class Shop {`, `"payer": {`. Not a call over several lines, nor a lone `{`.
    pub scope: bool,
}

/// The syntax tree of one open file, shared by the editor and what is drawn over it. Empty for plain text.
#[derive(Clone, Default)]
pub struct Syntax(Rc<RefCell<Option<SyntaxHighlighter>>>);

impl Syntax {
    /// For the editor to colour and fold with.
    pub fn factory(&self) -> InputHighlighterFactory {
        let syntax = self.clone();
        Rc::new(move |language| {
            let known = LanguageRegistry::singleton().language(language).is_some_and(|config| config.language.is_some());
            *syntax.0.borrow_mut() = known.then(|| SyntaxHighlighter::new(language));
            known.then(|| Box::new(Reader { syntax: syntax.clone(), reading: Rc::default() }) as Box<dyn InputHighlighter>)
        })
    }

    fn tree(&self) -> Option<Ref<'_, SyntaxHighlighter>> {
        Ref::filter_map(self.0.borrow(), Option::as_ref).ok()
    }

    /// The blocks that say where `line` is, outermost first. One that starts on it counts.
    pub fn scopes_at(&self, line: usize) -> Vec<Block> {
        let blocks = self.tree().map(|read| blocks_in(&read, line..=line)).unwrap_or_default();
        blocks.into_iter().filter(|block| block.scope && block.start <= line && line < block.end).collect()
    }

    /// The colours of some of the text.
    pub fn colors(&self, range: &Range<usize>, theme: &dyn HighlightStyleResolver) -> Vec<(Range<usize>, HighlightStyle)> {
        self.tree().map(|read| read.styles(range, theme)).unwrap_or_default()
    }

    fn folds(&self, rows: RangeInclusive<usize>) -> Vec<FoldRange> {
        self.tree().map(|read| folds(&read, rows)).unwrap_or_default()
    }
}

/// The blocks that touch these lines, in the order they start.
fn blocks_in(read: &SyntaxHighlighter, rows: RangeInclusive<usize>) -> Vec<Block> {
    read.tree().map(|tree| blocks(tree, read.text(), is_code(read.language()), rows)).unwrap_or_default()
}

fn folds(read: &SyntaxHighlighter, rows: RangeInclusive<usize>) -> Vec<FoldRange> {
    blocks_in(read, rows).into_iter().map(|block| FoldRange::new(block.start, block.end)).collect()
}

/// Keeps the tree in step with the text.
struct Reader {
    syntax: Syntax,
    reading: Rc<RefCell<Option<Reading>>>,
}

/// A whole file being read away from the window.
struct Reading {
    /// What it is to end with, and how many edits there were since it began.
    text: Rope,
    edits: usize,
    _task: Task<()>,
}

impl Reader {
    /// `edits` led to `text`, each given with the text right after it.
    fn follow(&mut self, edits: &[(InputEdit, Rope)], text: &Rope, cx: &mut Context<EditorState>) {
        let mut syntax = self.syntax.0.borrow_mut();
        let Some(syntax) = syntax.as_mut() else { return };
        // The file is being read whole, and that ends with this text. Until then the tree only moves with the edits: a
        // parser that ran out of time goes on from there the next time, in a text that is no longer the same.
        if let Some(reading) = self.reading.borrow_mut().as_mut() {
            for (edit, after) in edits {
                syntax.edit_tree(Some(tree_edit(edit)), after);
            }
            (reading.text, reading.edits) = (text.clone(), reading.edits + 1);
            return;
        }
        let (last, before) = match edits.split_last() {
            Some(((last, _), before)) => (Some(tree_edit(last)), before),
            None => (None, edits),
        };
        for (edit, after) in before {
            syntax.edit_tree(Some(tree_edit(edit)), after);
        }
        let opened = syntax.tree().is_none();
        if !syntax.update(last, text, Some(AT_ONCE)) {
            let task = self.read_whole(opened, cx);
            *self.reading.borrow_mut() = Some(Reading { text: text.clone(), edits: 0, _task: task });
        }
    }

    fn read_whole(&self, opened: bool, cx: &mut Context<EditorState>) -> Task<()> {
        let (syntax, reading) = (self.syntax.clone(), self.reading.clone());
        cx.spawn(async move |state, cx| {
            let edits = || reading.borrow().as_ref().map(|reading| reading.edits);
            // Nothing to show yet when a file has just been opened: no wait then.
            let mut wait = !opened;
            loop {
                let before = edits();
                if std::mem::replace(&mut wait, true) {
                    cx.background_executor().timer(PAUSE).await;
                }
                if edits() != before {
                    continue;
                }
                let Some(text) = reading.borrow().as_ref().map(|reading| reading.text.clone()) else { return };
                let Some(language) = syntax.tree().map(|read| read.language().clone()) else { return };
                let whole = cx.background_spawn(async move {
                    let mut read = SyntaxHighlighter::new(&language);
                    read.update(None, &text, None);
                    let folds = folds(&read, 0..=usize::MAX);
                    (read, folds)
                });
                let (whole, folds) = whole.await;
                if edits() != before {
                    continue;
                }
                *syntax.0.borrow_mut() = Some(whole);
                let _ = state.update(cx, |state, cx| state.apply_highlighter_fold_candidates(folds, cx));
                break;
            }
            // Last, as it holds this very task, which ends here.
            let done = reading.borrow_mut().take();
            if let Some(Reading { _task, .. }) = done {
                _task.detach();
            }
        })
    }
}

impl Drop for Reader {
    /// The tab closed: the reading holds on to what holds it, and would go on to its end.
    fn drop(&mut self) {
        let reading = self.reading.borrow_mut().take();
        drop(reading);
    }
}

impl InputHighlighter for Reader {
    fn language(&self) -> SharedString {
        self.syntax.tree().map(|read| read.language().clone()).unwrap_or_default()
    }

    fn update(&mut self, edit: Option<InputEdit>, text: &Rope, _: bool, _: &mut Window, cx: &mut Context<EditorState>) {
        let edit = edit.map(|edit| (edit, text.clone()));
        self.follow(edit.as_slice(), text, cx);
    }

    fn update_batch(&mut self, edits: &[(InputEdit, Rope)], _: bool, _: &mut Window, cx: &mut Context<EditorState>) {
        if let Some((_, text)) = edits.last() {
            self.follow(edits, text, cx);
        }
    }

    fn styles(&self, range: &Range<usize>, theme: &dyn HighlightStyleResolver) -> Vec<(Range<usize>, HighlightStyle)> {
        self.syntax.colors(range, theme)
    }

    fn fold_ranges(&self, _: &Rope) -> Vec<FoldRange> {
        self.syntax.folds(0..=usize::MAX)
    }

    fn fold_ranges_for_edit(&self, range: Range<usize>, text: &Rope) -> Vec<FoldRange> {
        let row = |offset: usize| text.offset_to_point(offset.min(text.len())).row;
        self.syntax.folds(row(range.start)..=row(range.end))
    }
}

fn tree_edit(edit: &InputEdit) -> tree_sitter::InputEdit {
    let at = |point: gpui_kit::component::input::Point| Point::new(point.row, point.column);
    tree_sitter::InputEdit {
        start_byte: edit.start_byte,
        old_end_byte: edit.old_end_byte,
        new_end_byte: edit.new_end_byte,
        start_position: at(edit.start_position),
        old_end_position: at(edit.old_end_position),
        new_end_position: at(edit.new_end_position),
    }
}

/// A language with functions, where many things take several lines without being a place of their own.
fn is_code(language: &str) -> bool {
    matches!(language, "rust" | "typescript" | "tsx" | "javascript" | "go" | "python")
}

/// The last line with something of `node` on it. One that ends with its line break ends at the start of the next.
fn last_row(node: Node) -> usize {
    let (start, end) = (node.start_position().row, node.end_position());
    if end.column == 0 && end.row > start { end.row - 1 } else { end.row }
}

/// Whether `node` is something of its own, not the list of what is inside something else. Such a list starts where the
/// first thing in it does, on a line that is that thing's.
fn is_own(node: Node) -> bool {
    // The class or function under a decorator has its own line.
    if node.child(0).is_some_and(|first| first.kind() == "decorator") {
        return false;
    }
    match node.kind() {
        // Python's has the statements alone; others start with their bracket.
        "block" => node.child(0).is_none_or(|first| !first.is_named()),
        "document" | "block_node" | "block_mapping" | "block_sequence" | "list" | "paragraph" | "text" | "jsx_text" => false,
        _ => node.is_named() && !node.is_error(),
    }
}

/// The blocks that touch `rows`, one a line at most, in the order they start.
fn blocks(tree: &Tree, text: &Rope, code: bool, rows: RangeInclusive<usize>) -> Vec<Block> {
    let mut found = vec![];
    // Straight to the first part that reaches the rows: a long list has thousands before it.
    let from = Point::new(rows.start().saturating_sub(1), 0);
    let mut seen = None;
    let mut cursor = tree.walk();
    loop {
        let node = cursor.node();
        let (start, last) = (node.start_position().row, last_row(node));
        if start > *rows.end() {
            return found;
        }
        // The line after it counts as its own: the editor takes a block there for one that the edit touched.
        if last > start && last + 1 >= *rows.start() {
            if cursor.depth() > 0 && seen != Some(start) && is_own(node) {
                seen = Some(start);
                found.extend(block_at(node, text, code));
            }
            if cursor.goto_first_child_for_point(from).is_some() {
                continue;
            }
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return found;
            }
        }
    }
}

/// The block that starts on the line `outer` does, `outer` being the first thing there that goes on after it.
fn block_at(outer: Node, text: &Rope, code: bool) -> Option<Block> {
    let start = outer.start_position().row;
    // The tree may be behind the text, while a long file is read again.
    let rows = text.lines_len();
    if start >= rows {
        return None;
    }
    let first = text.slice_line(start).to_string();
    let head = first.trim_end();
    let bracket = head.ends_with(['{', '[']).then(|| head.len() - 1);
    let (mut last, mut has_body, mut opens) = (last_row(outer), false, false);
    let mut cursor = outer.walk();
    'line: loop {
        let node = cursor.node();
        if node.start_position().row == start && last_row(node) > start {
            // A bracket left open at the end of the line is what you see close: `} else {` closes the `if`.
            if node.is_named() && Some(node.start_position().column) == bracket {
                (last, opens) = (last_row(node), true);
                break;
            }
            // Without one the names of a function's arguments may have lines of their own, and go with it.
            let body = node.child_by_field_name("body").or_else(|| node.child_by_field_name("consequence")).map(last_row);
            if let Some(body) = body.filter(|body| *body > start && !has_body) {
                (last, has_body) = (body, true);
            }
            if cursor.goto_first_child() {
                continue;
            }
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                break 'line;
            }
        }
    }
    last = last.min(rows - 1);
    while last > start && text.slice_line(last).chars().all(char::is_whitespace) {
        last -= 1;
    }
    let closed = closes(outer.kind(), head, &text.slice_line(last).to_string());
    let end = if closed { last } else { last + 1 };
    // `) -> usize {` ends what a line above it says.
    let named = head.chars().any(char::is_alphanumeric) && !head.trim_start().starts_with(')') && !outer.kind().contains("comment");
    let scope = named && (!code || opens || has_body || head.ends_with(':'));
    (end > start + 1).then_some(Block { start, end, scope })
}

/// Whether `last` only closes what `first` opened, and stays when that is folded. One further in closes something inside.
fn closes(kind: &str, first: &str, last: &str) -> bool {
    let indent = |line: &str| line.len() - line.trim_start().len();
    let end = last.trim();
    match kind {
        // These end where the next one starts.
        "section" | "table" | "table_array_element" => false,
        "fenced_code_block" => end.starts_with("```") || end.starts_with("~~~"),
        _ if kind.contains("comment") => end == "*/" || end == "-->",
        _ => indent(last) <= indent(first) && (end.starts_with([')', ']', '}']) || end.starts_with("</") || matches!(end, "/>" | ">" | "fi" | "done" | "esac")),
    }
}

#[cfg(test)]
mod tests {
    use super::{Block, blocks, is_code};
    use gpui_kit::component::highlighter::SyntaxHighlighter;
    use gpui_kit::component::input::{Rope, RopeExt};

    fn read(language: &str, text: &str) -> Vec<Block> {
        let text = Rope::from(text);
        let mut syntax = SyntaxHighlighter::new(language);
        assert!(syntax.update(None, &text, None), "{language} is read");
        blocks(syntax.tree().expect("a tree"), &text, is_code(language), 0..=usize::MAX)
    }

    /// The blocks as `first-last` lines from 1, where `last` is the first one still there when it is folded. One that
    /// says where you are has a `*`.
    fn of(language: &str, text: &str) -> String {
        let all = read(language, text);
        all.iter().map(|b| format!("{}-{}{}", b.start + 1, b.end + 1, if b.scope { "*" } else { "" })).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn json_folds_objects_and_lists_and_keeps_what_closes_them() {
        assert_eq!(of("json", "{\n  \"a\": {\n    \"b\": [\n      1\n    ],\n    \"c\": {}\n  }\n}\n"), "1-8 2-7* 3-5*");
        // One in a list says nothing of where it is.
        assert_eq!(of("json", "{\n  \"a\": [\n    {\n      \"b\": 1\n    }\n  ]\n}"), "1-7 2-6* 3-5");
    }

    #[test]
    fn python_folds_what_a_line_starts_and_not_the_rest_of_a_body() {
        let shop = "class Shop:\n    \"\"\"Sells.\"\"\"\n    def total(self):\n        if self:\n            a = 1\n            b = 2\n        else:\n            a = 3\n        return a\n\n    def other(self):\n        return f(\n            1,\n        )\n\nx = 1\n";
        // `other` hides its last bracket, which closes the call.
        assert_eq!(of("python", shop), "1-15* 3-10* 4-7* 7-9* 11-15* 12-14");
    }

    #[test]
    fn a_decorator_leaves_the_line_to_what_is_under_it() {
        assert_eq!(of("python", "@cached\ndef total():\n    a = 1\n    return a\n"), "2-5*");
        assert_eq!(of("typescript", "@Injectable()\nclass Shop {\n  a = 1\n  b = 2\n}\n"), "2-5*");
    }

    #[test]
    fn rust_folds_bodies_and_only_places_say_where_you_are() {
        let shop = "/// One.\n/// Two.\nimpl Shop {\n    fn total(\n        &self,\n    ) -> usize {\n        call(\n            1,\n        );\n        match self {\n            _ => 1,\n        }\n    }\n}\n";
        assert_eq!(of("rust", shop), "3-14* 4-13* 6-13 7-9 10-12*");
    }

    #[test]
    fn typescript_folds_each_branch_up_to_the_next() {
        let text = "function a() {\n  if (b) {\n    c()\n  } else {\n    d()\n  }\n}\n";
        assert_eq!(of("typescript", text), "1-7* 2-4* 4-6*");
    }

    #[test]
    fn yaml_folds_a_key_up_to_the_next() {
        assert_eq!(
            of("yaml", "version: 3\nservices:\n  web:\n    image: x\n    ports:\n      - 80\n  db:\n    image: y\nvolumes: {}\n"),
            "2-9* 3-7* 5-7* 7-9*"
        );
    }

    #[test]
    fn sections_hide_all_that_is_in_them() {
        assert_eq!(of("markdown", "# One\n\n## Two\n\n```js\na()\n```\n\n# Three\n\nend\n"), "1-8* 3-8* 5-7* 9-12*");
        assert_eq!(of("toml", "[package]\nlist = [\n  1,\n]\n\n[deps]\na = 1\n"), "1-5* 2-4* 6-8*");
    }

    #[test]
    fn markup_keeps_the_closing_tag() {
        assert_eq!(of("html", "<html>\n  <body>\n    <p>\n      x\n    </p>\n  </body>\n</html>\n"), "1-7* 2-6* 3-5*");
    }

    #[test]
    fn some_lines_get_the_blocks_that_touch_them() {
        let text = Rope::from(format!("[\n{}\n]", vec!["  {\n    \"a\": 1\n  }"; 50].join(",\n")));
        let mut syntax = SyntaxHighlighter::new("json");
        syntax.update(None, &text, None);
        let (tree, all) = (syntax.tree().expect("a tree"), blocks(syntax.tree().expect("a tree"), &text, false, 0..=usize::MAX));
        assert_eq!(all.len(), 51);
        for row in 0..text.lines_len() {
            let touching: Vec<Block> = all.iter().filter(|b| b.start <= row && row < b.end).copied().collect();
            let some = blocks(tree, &text, false, row..=row);
            assert!(touching.iter().all(|b| some.contains(b)), "line {row}: {some:?}");
            assert!(some.iter().all(|b| all.contains(b)) && some.len() <= 3, "line {row}: {some:?}");
        }
    }

    #[test]
    fn a_very_deep_file_is_read() {
        let deep = format!("{}1{}", "[\n".repeat(20_000), "\n]".repeat(20_000));
        assert_eq!(read("json", &deep).len(), 20_000);
    }
}
