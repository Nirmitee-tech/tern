//! Split panes: several of a project's terminals on screen at once. The splits (`splits::Node`, saved in
//! `Workspace::splits`) are one list for the window, not one for each project: they name terminals, so they stay as they
//! are when a project is grouped, moved or opened in a workspace. What shows is the split the active terminal is in, with
//! the panes of the tabs there are. So a task in Focus Mode shows only its own terminals, and the others are back in
//! their panes when it ends.

use super::*;
use crate::splits::{self, Axis, Dir, Node, Rect};

/// Thickness of the part of a divider that can be dragged.
const DIVIDER: f32 = 5.;

impl WorkspaceView {
    fn active_id(&self, cx: &App) -> Option<String> {
        self.active.and_then(|i| self.terminals.get(i)).map(|t| t.read(cx).state.id.clone())
    }

    /// The active terminal's split, with the panes of the tabs on screen. None when it shows alone.
    pub(super) fn shown_split(&self, cx: &App) -> Option<Node> {
        let active = self.active_id(cx)?;
        let tree = self.ws.splits.iter().find(|t| t.contains(&active))?;
        let tabs: Vec<&str> = self.shown_members(cx).into_iter().map(|i| self.terminals[i].read(cx).state.id.as_str()).collect();
        tree.only(&mut |id| tabs.contains(&id)).filter(|t| t.is_split() && t.contains(&active))
    }

    /// Ids of the terminals on screen: each pane's, or the active one alone.
    pub(super) fn on_screen(&self, cx: &App) -> Vec<String> {
        match self.shown_split(cx).filter(|_| !self.maximized) {
            Some(tree) => tree.leaves().into_iter().map(String::from).collect(),
            None => self.active_id(cx).into_iter().collect(),
        }
    }

    /// Only the terminals on screen draw and count as looked at.
    pub(super) fn sync_visible(&self, cx: &mut Context<Self>) {
        let shown = self.on_screen(cx);
        for t in &self.terminals {
            let visible = shown.contains(&t.read(cx).state.id);
            t.update(cx, |t, cx| t.set_visible(visible, cx));
        }
    }

    /// `ix` is about to be the active terminal. Maximized holds only within the split it was pressed in.
    pub(super) fn leave_maximized(&mut self, ix: usize, cx: &App) {
        let stays = self.maximized && self.shown_split(cx).is_some_and(|t| t.contains(&self.terminals[ix].read(cx).state.id));
        self.maximized = stays;
    }

    /// Split the pane you're in, or the terminal shown alone: a new terminal in the same folder goes to its right or
    /// below it.
    pub(super) fn split(&mut self, axis: Axis, cx: &mut Context<Self>) {
        // Not behind the card that adds a task.
        let Some(at) = self.active_id(cx).filter(|_| self.task_form.is_none()) else { return };
        let dir = self.current_dir(cx);
        let group = self.shown_project(cx).flatten();
        let new = self.new_terminal_in(dir, group, cx).read(cx).state.id.clone();
        splits::put_beside(&mut self.ws.splits, &at, axis, &new);
        self.maximized = false;
    }

    /// From a tab's menu: its terminal goes beside the one you're in, leaving the pane it had. On the tab you're in, a
    /// new one does.
    pub(super) fn split_with(&mut self, axis: Axis, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(at), Some(ix)) = (self.active_id(cx), self.term_ix(id, cx)) else { return };
        if at == id {
            return self.split(axis, cx);
        }
        if self.shown_members(cx).contains(&ix) {
            splits::put_beside(&mut self.ws.splits, &at, axis, id);
            self.maximized = false;
            self.activate(ix, window, cx);
        }
    }

    /// Show the pane you're in alone, or all its split's panes again.
    pub(super) fn toggle_maximize(&mut self, cx: &mut Context<Self>) {
        self.maximized = !self.maximized && self.shown_split(cx).is_some();
        self.sync_visible(cx);
        cx.notify();
    }

    /// Move to the pane next to the one you're in.
    pub(super) fn focus_pane(&mut self, dir: Dir, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(at), Some(tree)) = (self.active_id(cx), self.shown_split(cx).filter(|_| !self.maximized)) else { return };
        if let Some(ix) = tree.neighbour(&at, dir).and_then(|id| self.term_ix(id, cx)) {
            self.activate(ix, window, cx);
        }
    }

    // ---------- drawing ----------

    /// The panes, each with its terminal. The one you're in has a line in the accent around it; every pane has the line's
    /// room, so moving between them resizes none.
    pub(super) fn render_split(&self, tree: &Node, cx: &mut Context<Self>) -> AnyElement {
        let bounds = self.split_bounds.clone();
        div()
            .size_full()
            .relative()
            .child(canvas(move |b, _, _| bounds.set(b), |_, _, _, _| {}).absolute().size_full())
            .child(self.render_node(tree, Rect::WHOLE, cx))
            .into_any_element()
    }

    /// A part of the split on screen, whose place in the whole is `area`.
    fn render_node(&self, node: &Node, area: Rect, cx: &mut Context<Self>) -> AnyElement {
        let split = match node {
            Node::Pane(id) => return self.render_pane(id, cx),
            Node::Split(split) => split,
        };
        let (axis, ratio) = (split.axis, split.ratio);
        let right = axis == Axis::Right;
        let (one, two) = area.parts(axis, ratio);
        // The panes on each side of the divider, which name it.
        let side = |part: &Node| part.leaves().first().map(|id| id.to_string()).unwrap_or_default();
        let (a, b) = (side(&split.first), side(&split.second));
        let bounds = self.split_bounds.clone();
        let divider = div()
            .id(SharedString::from(format!("pane-divider-{a}-{b}")))
            .flex_none()
            .flex()
            .justify_center()
            .items_center()
            .map(|d| {
                if right { d.w(px(DIVIDER)).h_full().cursor(CursorStyle::ResizeLeftRight) } else { d.h(px(DIVIDER)).w_full().cursor(CursorStyle::ResizeUpDown) }
            })
            .hover(|d| d.bg(theme::ca(theme::AMBER, 0.25)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, _, _| {
                    let whole = bounds.get().size;
                    let (start, total) = if right { (e.position.x, whole.width * area.w) } else { (e.position.y, whole.height * area.h) };
                    if total > px(1.) {
                        this.drag = Some(Drag::Pane { a: a.clone(), b: b.clone(), axis, start: f32::from(start), r0: ratio, total: f32::from(total) });
                    }
                }),
            )
            .child(div().bg(c(theme::LINE)).map(|d| if right { d.w(px(1.)).h_full() } else { d.h(px(1.)).w_full() }));
        let part = |d: Div| d.min_w_0().min_h_0().overflow_hidden();
        div()
            .size_full()
            .flex()
            .when(!right, |d| d.flex_col())
            .child(part(div().flex_none()).map(|d| if right { d.h_full().w(relative(ratio)) } else { d.w_full().h(relative(ratio)) }).child(self.render_node(
                &split.first,
                one,
                cx,
            )))
            .child(divider)
            .child(part(div().flex_1()).child(self.render_node(&split.second, two, cx)))
            .into_any_element()
    }

    fn render_pane(&self, id: &str, cx: &mut Context<Self>) -> AnyElement {
        let Some(ix) = self.term_ix(id, cx) else { return div().into_any_element() };
        let (active, pane) = (self.active == Some(ix), id.to_string());
        div()
            .id(SharedString::from(format!("pane-{id}")))
            .size_full()
            .min_w(px(80.))
            .min_h(px(48.))
            .overflow_hidden()
            .border_1()
            .border_color(if active { theme::ca(theme::AMBER, 0.7) } else { Hsla::transparent_black() })
            // Before the terminal hears the click, which it may take for a selection, a link or a mouse binding.
            .capture_any_mouse_down(cx.listener(move |this, _: &MouseDownEvent, window, cx| this.enter_pane(&pane, window, cx)))
            .child(self.terminals[ix].clone())
            .into_any_element()
    }

    /// Make the pane of a terminal on screen the one you're in.
    pub(super) fn enter_pane(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ix) = self.term_ix(id, cx).filter(|ix| self.active != Some(*ix)) {
            self.activate(ix, window, cx);
        }
    }

    /// At the tab bar's end, with a terminal on screen: split it right or down, and while it is split, show its pane alone
    /// or all of them again.
    pub(super) fn split_buttons(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if self.active.is_none() {
            return vec![];
        }
        let button = |id: &'static str, icon: &'static str, tip: &str, command: &str, run: fn(&mut Self, &mut Context<Self>), cx: &mut Context<Self>| {
            ui::icon_button(id, icon, bindings::tip(tip, command, cx)).on_click(cx.listener(move |this, _, _, cx| run(this, cx))).into_any_element()
        };
        let mut buttons = vec![
            button("tab-split-right", "icons/columns-2.svg", "Split right", "splitRight", |this, cx| this.split(Axis::Right, cx), cx),
            button("tab-split-down", "icons/rows-2.svg", "Split down", "splitDown", |this, cx| this.split(Axis::Down, cx), cx),
        ];
        if self.shown_split(cx).is_some() {
            let (icon, tip) = if self.maximized { ("icons/minimize-2.svg", "Show all panes") } else { ("icons/maximize-2.svg", "Maximize pane") };
            buttons.push(button("tab-maximize", icon, tip, "maximizePane", |this, cx| this.toggle_maximize(cx), cx));
        }
        buttons
    }

    /// The split on screen, every split, and whether one pane is maximized (for tests).
    pub(super) fn test_splits(&self, cx: &App) -> serde_json::Value {
        serde_json::json!({"tree": self.shown_split(cx), "all": self.ws.splits, "maximized": self.maximized, "onScreen": self.on_screen(cx)})
    }
}
