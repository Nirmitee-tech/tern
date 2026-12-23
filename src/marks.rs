//! What stands out in an open file's text: the other uses of the word at the cursor (or of the text selected), or
//! Find's matches while Find is open. The editor draws them and moves them along with edits. Where they are is worked
//! out here, and again only when the text, the cursor or the search has changed. The minimap marks them too.

use std::ops::Range;
use std::rc::Rc;

use gpui_kit::component::input::{EditorState, RangeDecoration, RangeDecorationCollection, RangeDecorationStyle, Rope};
use gpui_kit::component::theme::Theme;
use gpui_kit::*;
use memchr::memmem;

use crate::theme::{self, c, ca};

/// Longer than this is not a name, nor a few words selected to see where else they are (bytes).
const LONGEST: usize = 200;
/// Uses looked for in one file. A single letter selected in a file of 10 MB has a million.
const MOST: usize = 100_000;
/// Places drawn in the text at once, the nearest ones: the editor goes through them all on each edit.
const DRAWN: usize = 10_000;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Kind {
    /// The word at the cursor, or the selected text, wherever it is in the file.
    #[default]
    Uses,
    /// What Find found.
    Find,
}

pub struct Marks {
    kind: Kind,
    /// In the order they are in the text, as bytes of it.
    places: Rc<Vec<Range<usize>>>,
    /// Which of Find's matches it is at.
    current: Option<usize>,
    /// What `places` are the uses of.
    wanted: Option<Wanted>,
    /// The text's version and the selection last looked at: the editor tells of every change, a scroll too.
    seen: Option<(usize, Range<usize>)>,
    /// The cursor has been put somewhere. It starts at the top of a file, where nobody asked about the first word.
    placed: bool,
    /// The window is in front. Only then does the editor lay its grey over Find's matches.
    in_front: bool,
    looking: Task<()>,
    fills: RangeDecorationCollection,
    frame: RangeDecorationCollection,
    _watching: [Subscription; 2],
}

impl Marks {
    pub fn new(state: &Entity<EditorState>, cx: &mut Context<Self>) -> Self {
        let (fills, frame) =
            state.update(cx, |state, cx| (state.create_range_decorations_collection(vec![], cx), state.create_range_decorations_collection(vec![], cx)));
        let follow = cx.observe(state, |this: &mut Self, state, cx| this.follow(&state, cx));
        // The colours went out with the marks.
        let recolor = cx.observe_global::<Theme>(|this: &mut Self, cx| {
            if !this.places.is_empty() {
                this.draw(cx);
            }
        });
        Marks {
            kind: Kind::Uses,
            places: Rc::default(),
            current: None,
            wanted: None,
            seen: None,
            placed: false,
            in_front: false,
            looking: Task::ready(()),
            fills,
            frame,
            _watching: [follow, recolor],
        }
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    pub fn places(&self) -> &[Range<usize>] {
        &self.places
    }

    /// The match Find is at.
    pub fn current(&self) -> Option<&Range<usize>> {
        self.places.get(self.current?)
    }

    /// The window it is drawn in came to the front, or went behind another.
    pub fn set_in_front(&mut self, in_front: bool, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.in_front, in_front) != in_front && self.kind == Kind::Find {
            self.draw(cx);
        }
    }

    /// The editor changed: its text, cursor, search, or only its scroll position.
    fn follow(&mut self, state: &Entity<EditorState>, cx: &mut Context<Self>) {
        let editor = state.read(cx);
        let find = editor.search_session();
        if find.is_active() {
            let (places, current) = (find.matcher.matched_ranges(), find.matcher.current());
            if self.kind != Kind::Find || !Rc::ptr_eq(&places, &self.places) || current != self.current {
                self.looking = Task::ready(());
                (self.seen, self.wanted) = (None, None);
                self.set(Kind::Find, places, current, cx);
            }
            return;
        }
        let (version, selected) = (editor.display_map().version(), editor.selected_range());
        self.placed |= selected != (0..0);
        let same_text = self.seen.as_ref().is_some_and(|(v, _)| *v == version);
        if same_text && self.seen.as_ref().is_some_and(|(_, s)| *s == selected) {
            return;
        }
        let wanted = if self.placed { wanted(editor.text(), &selected) } else { None };
        self.seen = Some((version, selected));
        // Moved along the word, or to another use of it.
        if same_text && wanted == self.wanted {
            return;
        }
        self.wanted = wanted.clone();
        let Some(wanted) = wanted else {
            self.looking = Task::ready(());
            return self.set(Kind::Uses, Rc::default(), None, cx);
        };
        let text = editor.text().clone();
        let work = cx.background_spawn(async move { uses(&text.to_string(), &wanted) });
        self.looking = cx.spawn(async move |this, cx| {
            let places = work.await;
            let _ = this.update(cx, |this, cx| this.set(Kind::Uses, Rc::new(places), None, cx));
        });
    }

    fn set(&mut self, kind: Kind, places: Rc<Vec<Range<usize>>>, current: Option<usize>, cx: &mut Context<Self>) {
        let nothing = places.is_empty() && self.places.is_empty();
        (self.kind, self.places, self.current) = (kind, places, current);
        if !nothing {
            self.draw(cx);
            cx.notify();
        }
    }

    fn draw(&self, cx: &mut Context<Self>) {
        let (color, at) = match self.kind {
            Kind::Uses => {
                let cursor = self.seen.as_ref().map_or(0, |(_, selected)| selected.start);
                (ca(theme::BLUE, 0.24), self.places.partition_point(|place| place.end < cursor))
            }
            Kind::Find => (if self.in_front { theme::under_match() } else { c(theme::MATCH) }, self.current.unwrap_or(0)),
        };
        let mark = |place: &Range<usize>, style, color| RangeDecoration::new(place.clone()).with_style(style).with_color(color);
        let near = near(self.places.len(), at, DRAWN);
        self.fills.set(self.places[near].iter().map(|place| mark(place, RangeDecorationStyle::Fill, color)).collect(), cx);
        self.frame.set(self.current().map(|place| mark(place, RangeDecorationStyle::Frame, c(theme::YELLOW))).into_iter().collect(), cx);
    }

    /// What is marked in the text now, and how many of them the editor was given to draw (tests).
    pub fn test_state(&self, cx: &App) -> serde_json::Value {
        serde_json::json!({
            "kind": if self.kind == Kind::Find { "find" } else { "uses" },
            "count": self.places.len(), "places": self.places.iter().take(20).map(|r| [r.start, r.end]).collect::<Vec<_>>(),
            "current": self.current, "drawn": self.fills.get_ranges(cx).len(), "framed": self.frame.get_ranges(cx).first().map(|r| [r.start, r.end]),
        })
    }
}

/// Text to look for in the file.
#[derive(Clone, Debug, PartialEq)]
struct Wanted {
    text: String,
    /// Only where it is a word of its own, not part of a longer one.
    whole: bool,
}

/// What the cursor is on, or what is selected within a line. None when there is nothing to look for.
fn wanted(text: &Rope, selected: &Range<usize>) -> Option<Wanted> {
    let word = word_at(text, selected.start);
    if selected.is_empty() {
        return Some(Wanted { text: text.slice(word?).to_string(), whole: true });
    }
    if selected.len() > LONGEST {
        return None;
    }
    let picked = text.slice(selected.clone()).to_string();
    let on_a_line = !picked.contains('\n') && !picked.trim().is_empty();
    on_a_line.then(|| Wanted { text: picked, whole: word.as_ref() == Some(selected) })
}

fn in_word(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

/// The word that `offset` is in, or at either end of.
fn word_at(text: &Rope, offset: usize) -> Option<Range<usize>> {
    // One more than a word may have, so that a longer one is seen to be longer without reading it all.
    let length = |chars: &mut dyn Iterator<Item = char>| chars.take_while(|ch| in_word(*ch)).take(LONGEST + 1).map(char::len_utf8).sum::<usize>();
    let before = length(&mut text.chars_at(offset).reversed());
    let after = length(&mut text.chars_at(offset));
    (1..=LONGEST).contains(&(before + after)).then(|| offset - before..offset + after)
}

/// Where `wanted` is in `text`. Nothing when that is only one place, the one asked from.
fn uses(text: &str, wanted: &Wanted) -> Vec<Range<usize>> {
    let own_word =
        |place: &Range<usize>| !text[..place.start].chars().next_back().is_some_and(in_word) && !text[place.end..].chars().next().is_some_and(in_word);
    let mut places: Vec<_> = memmem::find_iter(text.as_bytes(), wanted.text.as_bytes())
        .map(|at| at..at + wanted.text.len())
        .filter(|place| !wanted.whole || own_word(place))
        .take(MOST)
        .collect();
    if places.len() < 2 {
        places.clear();
    }
    places
}

/// The `most` of `len` things around the one at `at`.
fn near(len: usize, at: usize, most: usize) -> Range<usize> {
    let start = at.saturating_sub(most / 2).min(len.saturating_sub(most));
    start..(start + most).min(len)
}

#[cfg(test)]
mod tests {
    use super::{LONGEST, Range, Rope, Wanted, near, uses, wanted, word_at};

    /// The text with the cursor at `|`, or what is between two of them selected.
    fn asked(marked: &str) -> (String, Range<usize>) {
        let start = marked.find('|').expect("a cursor");
        let end = marked.rfind('|').expect("a cursor").saturating_sub(1).max(start);
        (marked.replace('|', ""), start..end)
    }

    fn found(marked: &str) -> Vec<Range<usize>> {
        let (text, selected) = asked(marked);
        wanted(&Rope::from(text.as_str()), &selected).map(|wanted| uses(&text, &wanted)).unwrap_or_default()
    }

    #[test]
    fn the_word_at_the_cursor_is_found_as_a_whole_word() {
        assert_eq!(found("let it|em = items; Item(item)"), vec![4..8, 23..27], "not in `items`, nor `Item`");
        assert_eq!(found("|a_b + a_b2 + a_b"), vec![0..3, 13..16], "before its first letter");
        assert_eq!(found("run() + run|"), vec![0..3, 8..11], "after its last one, at the end of the file");
        assert_eq!(found("né| = né + néo"), vec![0..3, 6..9]);
    }

    #[test]
    fn nothing_is_marked_off_a_word_or_for_a_single_use() {
        assert!(found("one two one |  + one").is_empty());
        assert!(found("one\none\n|").is_empty(), "an empty last line is not on the word above");
        assert!(found("on|ce and again").is_empty(), "nowhere else");
        assert!(found("|").is_empty());
    }

    #[test]
    fn selected_text_is_found_anywhere_and_a_selected_word_only_as_a_word() {
        assert_eq!(found("|item| items item"), vec![0..4, 11..15]);
        assert_eq!(found("|ite|m items"), vec![0..3, 5..8], "part of a word is looked for as it is");
        assert_eq!(found("|a + b|; a + b"), vec![0..5, 7..12]);
        assert!(found("|  |x  x").is_empty(), "blanks");
        assert!(found("|a\nb| a\nb").is_empty(), "more than a line");
    }

    #[test]
    fn a_very_long_word_is_not_a_name() {
        let long = "x".repeat(LONGEST + 1);
        assert_eq!(word_at(&Rope::from(long.as_str()), 5), None);
        assert_eq!(word_at(&Rope::from(long.as_str()), long.len()), None);
        assert_eq!(word_at(&Rope::from(&long[1..]), 5), Some(0..LONGEST));
        assert_eq!(wanted(&Rope::from(format!("{long} {long}").as_str()), &(0..long.len())), None::<Wanted>);
    }

    #[test]
    fn the_nearest_places_are_drawn_when_there_are_too_many() {
        assert_eq!(near(5, 3, 10), 0..5);
        assert_eq!(near(100, 0, 10), 0..10);
        assert_eq!(near(100, 50, 10), 45..55);
        assert_eq!(near(100, 99, 10), 90..100);
        assert_eq!(near(0, 0, 10), 0..0);
    }
}
