//! The minimap: the whole open file as an outline beside its text, off unless Settings → Text editor turns it on. A
//! line is a plain bar with the line's indent and length, never its characters, so it costs two bytes a line and a few
//! hundred rectangles a frame however long the file is. It shows the part on screen and marks the places that stand out
//! in the text (src/marks.rs). A click or a drag goes there.

use std::ops::Range;

use gpui_kit::component::input::{EditorState, RopeExt};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::marks::{Kind, Marks};
use crate::theme::{self, c, ca};

const WIDTH: f32 = 84.;
/// Beside the bars, on both sides.
const PAD: f32 = 6.;
/// A longer line's bar ends here.
const COLUMNS: usize = 120;
const TAB: usize = 4;
/// From one bar to the next, gap included: while the file has room for it, and at the least.
const ROOMY: f32 = 3.;
const TIGHT: f32 = 2.;
/// The part on screen is never drawn smaller, to be seen and grabbed in a long file.
const SMALLEST_VIEW: f32 = 10.;

/// Where a line's text starts and ends, in columns. The same number twice for a blank line.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Bar {
    from: u8,
    to: u8,
}

fn bar(line: &str) -> Bar {
    let (mut column, mut from, mut to) = (0, None, 0);
    for ch in line.chars() {
        if column >= COLUMNS {
            break;
        }
        let next = if ch == '\t' { column + TAB - column % TAB } else { column + 1 };
        if !ch.is_whitespace() {
            from.get_or_insert(column);
            to = next;
        }
        column = next;
    }
    Bar { from: from.unwrap_or(0) as u8, to: to as u8 }
}

fn outline(text: &str) -> Vec<Bar> {
    text.split('\n').map(bar).collect()
}

/// How a file's lines share the minimap's height. Every line has a row while there is room; in a longer file a row
/// stands for several, so the whole file always fits.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Scale {
    lines: usize,
    rows: usize,
    pitch: f32,
}

impl Scale {
    fn new(lines: usize, height: f32) -> Scale {
        let lines = lines.max(1);
        let pitch = if lines as f32 * ROOMY <= height { ROOMY } else { TIGHT };
        Scale { lines, rows: lines.min((height / pitch) as usize).max(1), pitch }
    }

    fn lines_of(&self, row: usize) -> Range<usize> {
        row * self.lines / self.rows..(row + 1) * self.lines / self.rows
    }

    /// How far down `line` is.
    fn y(&self, line: f32) -> f32 {
        line / self.lines as f32 * self.rows as f32 * self.pitch
    }

    fn line_at(&self, y: f32) -> f32 {
        y / self.pitch / self.rows as f32 * self.lines as f32
    }

    /// The bar of each row: for several lines, their average, so dense and airy parts still look different.
    fn bars(&self, lines: &[Bar]) -> Vec<Bar> {
        let average = |row| {
            let of = self.lines_of(row);
            let some = lines.get(of.start..of.end.min(lines.len())).unwrap_or_default();
            let (mut from, mut to, mut count) = (0, 0, 0);
            for line in some.iter().filter(|line| line.to > line.from) {
                (from, to, count) = (from + line.from as usize, to + line.to as usize, count + 1);
            }
            let mean = |sum: usize| sum.checked_div(count).unwrap_or(0) as u8;
            Bar { from: mean(from), to: mean(to) }
        };
        (0..self.rows).map(average).collect()
    }
}

pub struct Minimap {
    state: Entity<EditorState>,
    marks: Entity<Marks>,
    lines: Vec<Bar>,
    /// The version of the text `lines` is of.
    read: Option<usize>,
    reading: Option<Task<()>>,
    /// The bars as last drawn: they stay while the text and the height do.
    bars: Option<(Scale, Vec<Bar>)>,
    /// While it is dragged: how many lines below the top of the part on screen the pointer holds it.
    held: Option<f32>,
    bounds: Bounds<Pixels>,
}

impl Minimap {
    pub fn new(state: Entity<EditorState>, marks: Entity<Marks>) -> Self {
        Minimap { state, marks, lines: vec![], read: None, reading: None, bars: None, held: None, bounds: Bounds::default() }
    }

    pub fn is_of(&self, state: &Entity<EditorState>) -> bool {
        self.state == *state
    }

    /// Read the text again if it changed. One reading at a time: edits made meanwhile are in the next one.
    fn read_text(&mut self, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let version = state.display_map().version();
        if self.reading.is_some() || self.read == Some(version) {
            return;
        }
        let text = state.text().clone();
        let work = cx.background_spawn(async move { outline(&text.to_string()) });
        self.reading = Some(cx.spawn(async move |this, cx| {
            let lines = work.await;
            let _ = this.update(cx, |this, cx| {
                (this.lines, this.read, this.reading, this.bars) = (lines, Some(version), None, None);
                cx.notify();
            });
        }));
    }

    fn scale(&self, cx: &App) -> Scale {
        Scale::new(self.state.read(cx).text().lines_len(), f32::from(self.bounds.size.height))
    }

    /// The part on screen: from which line to which, and from where to where down the minimap.
    fn view(&self, scale: Scale, cx: &App) -> (Range<usize>, Range<f32>) {
        let lines = self.state.read(cx).visible_row_range().unwrap_or_default();
        let (top, bottom) = (scale.y(lines.start as f32), scale.y(lines.end.min(scale.lines) as f32));
        let height = (bottom - top).max(SMALLEST_VIEW);
        let top = top.min(scale.rows as f32 * scale.pitch - height).max(0.);
        (lines, top..top + height)
    }

    /// The rows with something marked in their lines.
    fn marked(&self, scale: Scale, places: &[Range<usize>], cx: &App) -> Vec<usize> {
        if places.is_empty() {
            return vec![];
        }
        let text = self.state.read(cx).text();
        let start_of = |line: usize| if line < scale.lines { text.line_start_offset(line) } else { text.len() + 1 };
        let has_one = |row: &usize| {
            let lines = scale.lines_of(*row);
            let (start, end) = (start_of(lines.start), start_of(lines.end));
            places.get(places.partition_point(|place| place.start < start)).is_some_and(|place| place.start < end)
        };
        (0..scale.rows).filter(has_one).collect()
    }

    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.bounds = bounds;
        let scale = self.scale(cx);
        let bars = match self.bars.take() {
            Some((of, bars)) if of == scale => bars,
            _ => scale.bars(&self.lines),
        };
        let (left, width) = (bounds.left() + px(PAD), bounds.size.width - px(2. * PAD));
        let mut draw =
            |x: Pixels, y: f32, w: Pixels, h: f32, color| window.paint_quad(fill(Bounds::new(point(x, bounds.top() + px(y)), size(w, px(h))), color));

        let (_, view) = self.view(scale, cx);
        draw(bounds.left(), view.start, bounds.size.width, view.end - view.start, ca(theme::OVERLAY, if theme::is_dark() { 0.07 } else { 0.06 }));
        let marks = self.marks.read(cx);
        let color = match marks.kind() {
            Kind::Uses => theme::BLUE,
            Kind::Find => theme::YELLOW,
        };
        let mut marked = self.marked(scale, marks.places(), cx).into_iter().peekable();
        let column = width / COLUMNS as f32;
        for (row, bar) in bars.iter().enumerate() {
            let y = row as f32 * scale.pitch;
            // A marked line's own bar is in the colour, over a paler one all the way across: a short line is seen too.
            let mark = marked.next_if_eq(&row).is_some();
            if mark {
                draw(left, y, width, 2., ca(color, 0.4));
            }
            if bar.to > bar.from {
                let ink = if mark { c(color) } else { ca(theme::MUTED, 0.45) };
                draw(left + column * bar.from as f32, y, (column * (bar.to - bar.from) as f32).max(px(1.)), if mark { 2. } else { scale.pitch - 1. }, ink);
            }
        }
        // From edge to edge, to be told from the rest.
        for row in marks.current().map(|place| self.marked(scale, std::slice::from_ref(place), cx)).unwrap_or_default() {
            draw(bounds.left(), row as f32 * scale.pitch - 1., bounds.size.width, 4., c(theme::YELLOW));
        }
        self.bars = Some((scale, bars));
    }

    fn press(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // The keyboard stays where it is.
        window.prevent_default();
        cx.stop_propagation();
        let scale = self.scale(cx);
        let y = f32::from(e.position.y - self.bounds.top());
        let (lines, view) = self.view(scale, cx);
        // The part on screen is taken hold of where it is; anywhere else goes to the middle of the screen.
        self.held = Some(if view.contains(&y) { scale.line_at(y) - lines.start as f32 } else { lines.len() as f32 / 2. });
        if !view.contains(&y) {
            self.go(y, cx);
        }
    }

    fn drag(&mut self, e: &MouseMoveEvent, cx: &mut Context<Self>) {
        if self.held.is_none() {
            return;
        }
        // Let go outside the window.
        if e.pressed_button != Some(MouseButton::Left) {
            self.held = None;
            return;
        }
        self.go(f32::from(e.position.y - self.bounds.top()), cx);
    }

    /// Scroll the file so that the line at `y` is under the pointer that holds it.
    fn go(&mut self, y: f32, cx: &mut Context<Self>) {
        let top = (self.scale(cx).line_at(y) - self.held.unwrap_or(0.)).max(0.);
        self.state.update(cx, |state, cx| {
            let Some(line_height) = state.line_height() else { return };
            // A wrapped line takes several rows of the text, and a folded one none.
            let row = state.display_map().buffer_line_to_display_row(top as usize) as f64 + f64::from(top.fract());
            state.set_scroll_y_f64(-row * f64::from(f32::from(line_height)), cx);
        });
    }

    fn wheel(&mut self, e: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        self.state.update(cx, |state, cx| {
            let Some(line_height) = state.line_height() else { return };
            state.scroll_by_y_f64(f64::from(f32::from(e.delta.pixel_delta(line_height).y)), cx);
        });
    }

    /// What it shows, as last drawn (tests).
    pub fn test_state(&self, cx: &App) -> serde_json::Value {
        let scale = self.scale(cx);
        let (lines, view) = self.view(scale, cx);
        let marks = self.marks.read(cx);
        serde_json::json!({
            "x": f32::from(self.bounds.left()), "y": f32::from(self.bounds.top()), "w": f32::from(self.bounds.size.width), "h": f32::from(self.bounds.size.height),
            "lines": self.lines.len(), "rows": scale.rows, "pitch": scale.pitch, "bars": self.bars.as_ref().map_or(0, |(_, bars)| bars.len()),
            "shown": [lines.start, lines.end], "view": [view.start, view.end], "marked": self.marked(scale, marks.places(), cx),
        })
    }
}

impl Render for Minimap {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.read_text(cx);
        let this = cx.entity();
        div()
            .id("minimap")
            .flex_none()
            .w(px(WIDTH))
            .h_full()
            .border_l_1()
            .border_color(c(theme::LINE))
            .cursor(CursorStyle::Arrow)
            .on_mouse_down(MouseButton::Left, cx.listener(Self::press))
            .on_scroll(cx.listener(Self::wheel))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        this.update(cx, |this, cx| this.paint(bounds, window, cx));
                        // A drag is followed past the minimap's edges, which its own handlers don't hear of.
                        let (moved, released) = (this.downgrade(), this.downgrade());
                        window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                            if phase == DispatchPhase::Bubble {
                                let _ = moved.update(cx, |this, cx| this.drag(e, cx));
                            }
                        });
                        window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                            if phase == DispatchPhase::Bubble {
                                let _ = released.update(cx, |this, _| this.held = None);
                            }
                        });
                    },
                )
                .size_full(),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{Bar, COLUMNS, ROOMY, Scale, TIGHT, bar, outline};

    #[test]
    fn a_bar_is_a_lines_indent_and_length() {
        assert_eq!(bar("fn main() {"), Bar { from: 0, to: 11 });
        assert_eq!(bar("    run();  \r"), Bar { from: 4, to: 10 }, "blanks at the end are not drawn");
        assert_eq!(bar("\t\tx"), Bar { from: 8, to: 9 });
        assert_eq!(bar(" \tx"), Bar { from: 4, to: 5 }, "a tab ends at the next stop");
        assert_eq!(bar("   "), Bar::default());
        assert_eq!(bar(&"x".repeat(5000)), Bar { from: 0, to: COLUMNS as u8 });
        assert_eq!(outline("a\n\nbc\n").len(), 4, "as the editor counts them, with the empty last line");
    }

    #[test]
    fn a_short_file_has_a_row_a_line() {
        let scale = Scale::new(100, 600.);
        assert_eq!((scale.rows, scale.pitch), (100, ROOMY));
        assert_eq!(scale.lines_of(7), 7..8);
        let tighter = Scale::new(250, 600.);
        assert_eq!((tighter.rows, tighter.pitch), (250, TIGHT));
        assert_eq!(Scale::new(0, 0.).rows, 1, "an empty file before it is laid out");
    }

    #[test]
    fn a_long_file_fits_with_every_line_in_a_row() {
        let scale = Scale::new(10_007, 600.);
        assert_eq!((scale.rows, scale.pitch), (300, TIGHT));
        let mut next = 0;
        for row in 0..scale.rows {
            let lines = scale.lines_of(row);
            assert_eq!(lines.start, next);
            next = lines.end;
        }
        assert_eq!(next, 10_007);
        assert_eq!(scale.y(10_007.), 600.);
        assert!((scale.line_at(scale.y(1234.)) - 1234.).abs() < 0.01);
    }

    #[test]
    fn a_row_of_several_lines_is_their_average_without_the_blank_ones() {
        let lines = [Bar { from: 0, to: 20 }, Bar { from: 4, to: 40 }, Bar::default(), Bar::default()];
        let scale = Scale { lines: 4, rows: 2, pitch: TIGHT };
        assert_eq!(scale.bars(&lines), vec![Bar { from: 2, to: 30 }, Bar::default()]);
        assert_eq!(scale.bars(&lines[..1]), vec![Bar { from: 0, to: 20 }, Bar::default()], "lines not read yet are blank");
    }
}
