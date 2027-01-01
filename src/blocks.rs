//! Folding, and the lines you are inside. While a file is scrolled, the first line of every block around the text on
//! screen stays at the top of the editor: the class, then the method. The editor folds and draws the arrows; what it is
//! told to fold, and what a line is in, come from src/syntax.rs.

use std::ops::Range;
use std::rc::Rc;

use gpui_kit::base::input::EditorScrollbarContext;
use gpui_kit::base::{Scrollbar, ScrollbarAxis, ScrollbarHandle};
use gpui_kit::component::input::{EditorState, Position, RopeExt};
use gpui_kit::component::theme::Theme;
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::syntax::{Block, Syntax};
use crate::theme::{self, c, ca};

/// Of a line at the top, no more is drawn (bytes). One in a generated file can have thousands.
const LONGEST: usize = 500;
/// From a line number to the text: the editor's column for the arrows and its gap.
const ARROWS: f32 = 24.;

/// A line kept at the top.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pin {
    line: usize,
    /// How much of a row it has moved up, as the end of its block pushes it out.
    up: f64,
}

/// What is kept at the top with the text scrolled down `top` rows: a place of its own for each, outermost first, until
/// the text in the next place is in nothing more. A line moves there from its own row, so nothing jumps. `line_at` and
/// `row_of` tell lines from rows, which wrapped and folded lines make two things.
fn pins(top: f64, most: usize, line_at: impl Fn(usize) -> usize, row_of: impl Fn(usize) -> usize, scopes_at: impl Fn(usize) -> Vec<Block>) -> Vec<Pin> {
    let mut pins: Vec<Pin> = vec![];
    while pins.len() < most {
        let place = top + pins.len() as f64;
        let scrolled_off = |block: &Block| (row_of(block.start) as f64) < place && pins.last().is_none_or(|pin| block.start > pin.line);
        let Some(block) = scopes_at(line_at(place as usize)).into_iter().find(scrolled_off) else { break };
        let up = (place + 1. - row_of(block.end) as f64).max(0.);
        pins.push(Pin { line: block.start, up });
        if up > 0. {
            break;
        }
    }
    pins
}

/// The blocks of one open file: folding them, and the lines at the top.
pub struct Blocks {
    state: Entity<EditorState>,
    syntax: Syntax,
    /// The selection last seen, and Find's match with the version of the text it was in: the editor tells of every
    /// change, a scroll too.
    selected: Range<usize>,
    found: Option<(usize, Range<usize>)>,
    /// The mouse button is down over the text.
    pressed: bool,
    /// The whole editor, up to its edges.
    area: Bounds<Pixels>,
    /// The lines at the top as last drawn, and where.
    pins: Vec<Pin>,
    bounds: Bounds<Pixels>,
    _watching: [Subscription; 2],
}

impl Blocks {
    pub fn new(state: &Entity<EditorState>, syntax: Syntax, cx: &mut Context<Self>) -> Self {
        let follow = cx.observe(state, |this: &mut Self, _, cx| this.follow(cx));
        let recolor = cx.observe_global::<Theme>(|this: &mut Self, cx| this.show_folds(cx));
        let this = Blocks {
            state: state.clone(),
            syntax,
            selected: state.read(cx).selected_range(),
            found: None,
            pressed: false,
            area: Bounds::default(),
            pins: vec![],
            bounds: Bounds::default(),
            _watching: [follow, recolor],
        };
        this.show_folds(cx);
        // The editor draws its scroll bar over its text, and the lines at the top go between the two: to the edge, as
        // a long line does, without covering the bar.
        let blocks = cx.weak_entity();
        state.update(cx, |state, _| {
            state.set_scrollbar_renderer(Some(Rc::new(move |bar, _, cx| {
                let pins = blocks.update(cx, |this, cx| this.lay_out(&bar, cx)).ok().flatten();
                let bar = if bar.axis() == ScrollbarAxis::Vertical { Scrollbar::vertical(&bar) } else { Scrollbar::new(&bar) }.placement(bar.placement());
                div().size_full().children(pins).child(bar).into_any_element()
            })));
        });
        this
    }

    /// Have a folded line tinted, with what it hides as dots after it.
    fn show_folds(&self, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            state.set_fold_background(Some(ca(theme::BLUE, 0.1)), cx);
            let dots = || div().ml(px(6.)).px(px(5.)).rounded(px(4.)).bg(ca(theme::OVERLAY, 0.1)).text_color(c(theme::MUTED)).line_height(relative(1.1));
            state.set_fold_placeholder_renderer(Some(Rc::new(move |_| dots().hover(|s| s.text_color(c(theme::TEXT))).child("⋯").into_any_element())), cx);
        });
    }

    // ---------- keeping the cursor in sight ----------

    /// The editor changed: its text, cursor, search, folds, or only its scroll position.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let map = state.display_map();
        let (selected, cursor, version) = (state.selected_range(), state.cursor(), map.version());
        let find = state.search_session();
        let found = find.matcher.current().filter(|_| find.is_active()).and_then(|ix| find.matcher.matched_ranges().get(ix).cloned());
        let hidden = map.is_buffer_line_hidden(state.text().offset_to_point(cursor).row);

        let moved = std::mem::replace(&mut self.selected, selected.clone()) != selected;
        let was = std::mem::replace(&mut self.found, found.clone().map(|found| (version, found)));
        // With an edit Find's match is only somewhere else, and nobody asked to go there.
        let edited = was.as_ref().is_some_and(|(then, _)| *then != version);
        match found.filter(|found| !edited && was.is_none_or(|(_, was)| was != *found)) {
            Some(found) => self.show(found.start, cx),
            // Under the mouse the text stays put: each scroll would put another line there, to be selected in turn.
            None if moved && !self.pressed => self.show(cursor, cx),
            // Folded with the cursor inside: it goes to the line that stays.
            None if hidden => self.leave_fold(cursor, cx),
            None => {}
        }
    }

    fn leave_fold(&self, cursor: usize, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            let line = state.text().offset_to_point(cursor).row;
            let around = state.display_map().folded_ranges().iter().find(|fold| fold.start_line < line && line < fold.end_line);
            if let Some(stays) = around.map(|fold| state.text().line_end_offset(fold.start_line)) {
                state.set_selected_range(stays..stays, cx);
            }
        });
    }

    /// Have the line at `offset` on screen: unfolded, and not under the lines at the top.
    fn show(&self, offset: usize, cx: &mut Context<Self>) {
        let line = self.state.read(cx).text().offset_to_point(offset).row;
        let unfolded = self.state.update(cx, |state, cx| state.unfold_at(Position::new(line as u32, 0), cx));
        let Some((top, rows)) = self.view(cx) else { return };
        let row = self.state.read(cx).display_map().buffer_line_to_display_row(line);
        let above = self.places_above(row, rows, cx);
        let to = if (row as f64) < top + above as f64 {
            row.saturating_sub(above) as f64
        } else if !unfolded {
            return;
        } else if row as f64 + 2. > top + rows {
            (row as f64 - rows / 2.).max(0.)
        } else {
            // The editor means to go to where the line was while it was folded.
            top
        };
        self.state.update(cx, |state, cx| {
            let Some(height) = state.line_height() else { return };
            state.set_scroll_y_f64(-to * f64::from(f32::from(height)), cx);
        });
    }

    /// How many lines are kept above `row` when it is the first one under them.
    fn places_above(&self, row: usize, rows: f64, cx: &App) -> usize {
        let most = (rows / 3.) as usize;
        (0..most).find(|above| self.pins_at(row.saturating_sub(*above) as f64, rows, cx).len() <= *above).unwrap_or(most)
    }

    // ---------- the lines at the top ----------

    /// How many rows the text is scrolled down, and how many fit.
    fn view(&self, cx: &App) -> Option<(f64, f64)> {
        let state = self.state.read(cx);
        let height = f64::from(f32::from(state.line_height()?));
        let rows = f64::from(f32::from(state.input_bounds().size.height)) / height;
        (height > 0.).then(|| ((-state.scroll_y_f64() / height).max(0.), rows))
    }

    fn pins_at(&self, top: f64, rows: f64, cx: &App) -> Vec<Pin> {
        let map = self.state.read(cx).display_map();
        let (lines, count) = (map.buffer_line_count(), map.display_row_count());
        let line_at = |row: usize| map.display_row_to_buffer_line(row.min(count.saturating_sub(1)));
        let row_of = |line: usize| if line < lines { map.buffer_line_to_display_row(line) } else { count };
        pins(top, (rows / 3.) as usize, line_at, row_of, |line| self.syntax.scopes_at(line))
    }

    /// Whether `at` is over the lines at the top, and not the text under them.
    pub fn covers(&self, at: Point<Pixels>) -> bool {
        !self.pins.is_empty() && self.bounds.contains(&at)
    }

    /// The lines at the top for the text as this same frame has laid it out. `bar` is where its scroll bar goes.
    fn lay_out(&mut self, bar: &EditorScrollbarContext, cx: &mut Context<Self>) -> Option<Div> {
        self.pins = match self.view(cx) {
            Some((top, rows)) if top > 0. => self.pins_at(top, rows, cx),
            _ => vec![],
        };
        let last = self.pins.last()?;
        let state = self.state.read(cx);
        let (height, text_left) = (state.line_height()?, state.text_origin_offset()?);
        let (text, area, bar) = (state.input_bounds(), self.area, bar.viewport_bounds());
        // Down from the edge, or from Find's panel: the text shows through above its first line too.
        let pad = text.top() - bar.top();
        let tall = pad + height * (self.pins.len() as f32 - last.up as f32);
        self.bounds = Bounds::new(point(area.left(), bar.top()), size(area.size.width, tall));

        let (left, scrolled) = (text.left() - area.left() + text_left, state.scroll_offset().x);
        let theme = Theme::global(cx);
        let row = |(place, pin): (usize, &Pin)| {
            let start = state.text().line_start_offset(pin.line);
            let (line, colors) = self.line(start, state.text().slice_line(pin.line).chars(), &*theme.highlight_theme);
            div()
                .id(("pin", pin.line))
                .absolute()
                .top(pad + height * (place as f32 - pin.up as f32))
                .left_0()
                .w_full()
                .h(height)
                .bg(c(theme::BG))
                .hover(|s| s.bg(c(theme::ACTIVE_LINE)))
                .cursor_pointer()
                .child(div().absolute().left_0().w(left - px(ARROWS)).text_right().text_color(c(theme::MUTED)).child((pin.line + 1).to_string()))
                .child(
                    div()
                        .absolute()
                        .left(left)
                        .right_0()
                        .h_full()
                        .overflow_hidden()
                        .child(div().absolute().left(scrolled).whitespace_nowrap().child(StyledText::new(line).with_highlights(colors))),
                )
                .on_click(cx.listener({
                    let line = pin.line;
                    move |this, _, window, cx| this.go(line, window, cx)
                }))
        };
        // The one being pushed out goes under the one above it.
        let rows: Vec<_> = self.pins.iter().enumerate().rev().map(row).collect();
        let drawn = div()
            .id("pins")
            .absolute()
            .left(area.left() - bar.left())
            .top_0()
            .w(area.size.width)
            .h(tall)
            .overflow_hidden()
            .bg(c(theme::BG))
            .border_b_1()
            .border_color(c(theme::LINE))
            .font_family(theme.mono_font_family.clone())
            .text_size(theme.mono_font_size)
            .line_height(height)
            .text_color(c(theme::TEXT))
            .block_mouse_except_scroll()
            .children(rows);
        Some(div().absolute().size_full().child(drawn))
    }

    /// A line as it is drawn, tabs as the editor shows them, and its colours. `start` is where it is in the text.
    fn line(
        &self,
        start: usize,
        chars: impl Iterator<Item = char>,
        theme: &dyn gpui_kit::component::input::HighlightStyleResolver,
    ) -> (String, Vec<(Range<usize>, HighlightStyle)>) {
        // Where each byte of the line went, as a tab becomes several.
        let (mut line, mut column, mut place) = (String::new(), 0, vec![]);
        for ch in chars.take_while(|ch| !matches!(ch, '\r' | '\n')) {
            if place.len() >= LONGEST {
                break;
            }
            place.extend(std::iter::repeat_n(line.len(), ch.len_utf8()));
            let wide = if ch == '\t' { TAB - column % TAB } else { 1 };
            if ch == '\t' {
                line.extend(std::iter::repeat_n(' ', wide))
            } else {
                line.push(ch)
            }
            column += wide;
        }
        place.push(line.len());
        let colors = self.syntax.colors(&(start..start + place.len() - 1), theme);
        let at = |offset: usize| offset.checked_sub(start).and_then(|byte| place.get(byte)).copied();
        let colors = colors.into_iter().filter_map(|(range, style)| Some((at(range.start)?..at(range.end)?, style))).filter(|(range, _)| !range.is_empty());
        (line.clone(), colors.collect())
    }

    /// Put the cursor at the start of what is on `line`.
    fn go(&mut self, line: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            let column = state.text().slice_line(line).chars().take_while(|ch| ch.is_whitespace()).count();
            state.set_cursor_position(Position::new(line as u32, column as u32), window, cx);
        });
    }

    // ---------- folding from the keyboard ----------

    /// Fold the block the cursor is in, and with it folded the one around that.
    pub fn fold(&self, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            let line = state.cursor_position().line as usize;
            let map = state.display_map();
            let around = state.fold_candidates().iter().filter(|fold| fold.start_line <= line && line < fold.end_line && !map.is_folded_at(fold.start_line));
            if let Some(start) = around.map(|fold| fold.start_line).max() {
                state.set_folded(start, true, cx);
            }
        });
    }

    /// Unfold the line the cursor is on.
    pub fn unfold(&self, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            state.set_folded(state.cursor_position().line as usize, false, cx);
        });
    }

    /// Fold every block but one that is the whole file, such as the outermost `{` of a JSON file: that would leave
    /// nothing to look at.
    pub fn fold_all(&self, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            state.fold_all(cx);
            let text = state.text();
            let blank = |line: &usize| text.slice_line(*line).chars().all(char::is_whitespace);
            let first = (0..text.lines_len()).find(|line| !blank(line));
            let last = (0..text.lines_len()).rev().find(|line| !blank(line));
            let whole =
                state.fold_candidates().first().filter(|fold| Some(fold.start_line) == first && Some(fold.end_line) >= last).map(|fold| fold.start_line);
            if let Some(line) = whole {
                state.set_folded(line, false, cx);
            }
        });
    }

    pub fn unfold_all(&self, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| state.unfold_all(cx));
    }

    /// What can be folded, what is, and the lines at the top as last drawn (tests). Lines count from 1.
    pub fn test_state(&self, cx: &App) -> serde_json::Value {
        let state = self.state.read(cx);
        let folds = |folds: &[gpui_kit::component::input::FoldRange]| folds.iter().map(|fold| [fold.start_line + 1, fold.end_line + 1]).collect::<Vec<_>>();
        let (x, y) = (f32::from(self.bounds.left()), f32::from(self.bounds.top()));
        serde_json::json!({
            "blocks": folds(state.fold_candidates()), "folded": folds(state.display_map().folded_ranges()),
            "pinned": self.pins.iter().map(|pin| pin.line + 1).collect::<Vec<_>>(),
            "x": x, "y": y, "w": f32::from(self.bounds.size.width), "h": if self.pins.is_empty() { 0. } else { f32::from(self.bounds.size.height) },
            "textRight": f32::from(state.input_bounds().right()), "top": self.view(cx).map(|(top, _)| top), "rows": self.view(cx).map(|(_, rows)| rows),
        })
    }
}

/// The editor's own.
const TAB: usize = 2;

impl Render for Blocks {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        // Under the editor, and so laid out before it.
        canvas(
            {
                let this = this.clone();
                move |area, _, cx| this.update(cx, |this, _| this.area = area)
            },
            move |area, _, window, _| {
                let (pressed, released) = (this.downgrade(), this.downgrade());
                window.on_mouse_event(move |e: &MouseDownEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture && area.contains(&e.position) {
                        let _ = pressed.update(cx, |this, _| this.pressed = true);
                    }
                });
                window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        let _ = released.update(cx, |this, _| this.pressed = false);
                    }
                });
            },
        )
        .absolute()
        .inset_0()
    }
}

#[cfg(test)]
mod tests {
    use super::{Pin, pins};
    use crate::syntax::Block;

    /// What is at the top of a file of these blocks, as `line` or `line^how far up`, with the text `top` rows down.
    /// `folded` lines have no row.
    fn at(top: f64, most: usize, scopes: &[(usize, usize)], folded: std::ops::Range<usize>) -> String {
        let row_of = |line: usize| if line < folded.start { line } else { line.max(folded.end) - folded.len() };
        let line_at = |row: usize| if row < folded.start { row } else { row + folded.len() };
        let scopes_at =
            |line: usize| scopes.iter().filter(|(start, end)| *start <= line && line < *end).map(|&(start, end)| Block { start, end, scope: true }).collect();
        let text = |pin: Pin| if pin.up > 0. { format!("{}^{}", pin.line, pin.up) } else { pin.line.to_string() };
        pins(top, most, line_at, row_of, scopes_at).into_iter().map(text).collect::<Vec<_>>().join(" ")
    }

    /// A class on line 2 up to 40, a method on 5 up to 20 with a loop on 6 up to 18, and another on 22 up to 38.
    const SHOP: [(usize, usize); 4] = [(2, 40), (5, 20), (6, 18), (22, 38)];

    #[test]
    fn a_line_stays_once_its_own_row_would_go() {
        assert_eq!(at(1., 9, &SHOP, 0..0), "");
        assert_eq!(at(2., 9, &SHOP, 0..0), "", "still in its own row");
        assert_eq!(at(2.5, 9, &SHOP, 0..0), "2");
        assert_eq!(at(4., 9, &SHOP, 0..0), "2", "the method is just under the class");
        assert_eq!(at(4.5, 9, &SHOP, 0..0), "2 5 6");
        assert_eq!(at(10., 9, &SHOP, 0..0), "2 5 6");
    }

    #[test]
    fn the_end_of_a_block_pushes_its_line_out() {
        assert_eq!(at(15., 9, &SHOP, 0..0), "2 5 6");
        assert_eq!(at(15.5, 9, &SHOP, 0..0), "2 5 6^0.5");
        assert_eq!(at(16., 9, &SHOP, 0..0), "2 5");
        assert_eq!(at(18.25, 9, &SHOP, 0..0), "2 5^0.25");
        assert_eq!(at(19., 9, &SHOP, 0..0), "2");
        assert_eq!(at(21.5, 9, &SHOP, 0..0), "2 22", "the next method takes the place");
        assert_eq!(at(45., 9, &SHOP, 0..0), "");
    }

    #[test]
    fn there_are_never_more_than_fit() {
        let deep: Vec<(usize, usize)> = (0..30).map(|i| (i, 200 - i)).collect();
        assert_eq!(at(50., 4, &deep, 0..0), "0 1 2 3", "the outermost stay");
        assert_eq!(at(50., 0, &deep, 0..0), "", "in an editor of a few rows");
    }

    #[test]
    fn folded_lines_take_no_room() {
        // The loop's inside is folded: line 18 comes right after 6.
        assert_eq!(at(4.5, 9, &SHOP, 7..18), "2 5 6^0.5", "the loop's line is drawn where it is anyway");
        assert_eq!(at(5.5, 9, &SHOP, 7..18), "2 5");
    }
}
