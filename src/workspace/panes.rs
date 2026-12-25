//! Tabs that hold several terminals. A tab is one terminal, or a split (`splits::Split`, saved in `Workspace::splits`):
//! its terminals' panes next to each other, and a list of them at the right, each a tab within the tab. Dragging one from
//! the list to the tab bar gives it a tab of its own, and dragging a tab into the list adds it.
//!
//! The splits are one list for the window, not one for each project: they name terminals, so they stay as they are when a
//! project is grouped, moved or opened in a workspace. What shows of one is the terminals that are on screen as tabs. So
//! a task in Focus Mode shows only its own, and the others are back in their panes when it ends.

use super::*;
use crate::splits::{self, Split};

/// Thickness of the part of a divider that can be dragged.
const DIVIDER: f32 = 5.;
/// The most of a tab's room its list of terminals takes, however wide it was dragged in a wider window.
pub(super) const LIST_MOST: f32 = 0.5;

impl WorkspaceView {
    fn id_at(&self, ix: usize, cx: &App) -> String {
        self.terminals[ix].read(cx).state.id.clone()
    }

    pub(super) fn active_id(&self, cx: &App) -> Option<String> {
        self.active.filter(|ix| *ix < self.terminals.len()).map(|ix| self.id_at(ix, cx))
    }

    pub(super) fn split_of(&self, id: &str) -> Option<&Split> {
        self.ws.splits.iter().find(|s| s.contains(id))
    }

    /// The tabs on screen, each with its terminals in the order of their panes. A tab is where the first of its
    /// terminals is in the list.
    pub(super) fn tabs(&self, cx: &App) -> Vec<Vec<usize>> {
        let mut left = self.shown_members(cx);
        let mut tabs = vec![];
        while let Some(&ix) = left.first() {
            let tab: Vec<usize> = match self.split_of(&self.id_at(ix, cx)) {
                Some(split) => split.ids().filter_map(|id| self.term_ix(id, cx)).filter(|i| left.contains(i)).collect(),
                None => vec![ix],
            };
            left.retain(|i| *i != ix && !tab.contains(i));
            tabs.push(tab);
        }
        tabs
    }

    /// The terminal a tab shows when it is picked: the one last typed in, else its first.
    pub(super) fn tab_shows(&self, tab: &[usize], cx: &App) -> Option<usize> {
        let first = *tab.first()?;
        let last = self.split_of(&self.id_at(first, cx)).and_then(|s| self.term_ix(&s.last, cx));
        Some(last.filter(|ix| tab.contains(ix)).unwrap_or(first))
    }

    /// What a tab is called: the name given to it, else its first terminal's.
    pub(super) fn tab_label(&self, tab: &[usize], cx: &App) -> String {
        let Some(&first) = tab.first() else { return String::new() };
        let named = self.split_of(&self.id_at(first, cx)).filter(|_| tab.len() > 1).and_then(|s| s.name.clone());
        named.unwrap_or_else(|| self.terminals[first].read(cx).tab_name())
    }

    /// The active terminal's split, with the terminals on screen as tabs. None when it has a tab of its own.
    pub(super) fn shown_split(&self, cx: &App) -> Option<Split> {
        let active = self.active_id(cx)?;
        let split = self.split_of(&active)?;
        let shown: Vec<String> = self.shown_members(cx).into_iter().map(|i| self.id_at(i, cx)).collect();
        split.only(|id| shown.iter().any(|s| s == id)).filter(|s| s.contains(&active))
    }

    /// Ids of the terminals on screen: each pane's, or the active one alone.
    pub(super) fn on_screen(&self, cx: &App) -> Vec<String> {
        match self.shown_split(cx) {
            Some(split) => split.ids().map(String::from).collect(),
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

    /// A new terminal in the same folder and the same tab, after the one you're in; in a workspace whose file
    /// says so, where that one started.
    pub(super) fn split(&mut self, cx: &mut Context<Self>) {
        // Not behind the card that adds a task.
        let Some(at) = self.active_id(cx).filter(|_| self.task_form.is_none()) else { return };
        let group = self.shown_project(cx).flatten();
        let there = self.section_of(&group).and_then(|sid| self.ws.sections.iter().find(|s| s.id == sid)).is_some_and(|s| s.terminals.split_there);
        let started = self.active.filter(|_| there).and_then(|i| self.terminals.get(i)).map(|t| t.read(cx).state.project.clone());
        let dir = started.unwrap_or_else(|| self.current_dir(cx));
        let new = self.new_terminal_in(dir, group, cx).read(cx).state.id.clone();
        splits::put_beside(&mut self.ws.splits, &at, &new, true);
    }

    /// Put terminals in the tab of `at`, next to its pane, and go to the first of them.
    pub(super) fn join_tab(&mut self, ids: Vec<String>, at: &str, side: Side, cx: &mut Context<Self>) {
        let mut beside = (at.to_string(), side != Side::Before);
        for id in &ids {
            splits::put_beside(&mut self.ws.splits, &beside.0, id, beside.1);
            beside = (id.clone(), true);
        }
        if let Some(id) = ids.into_iter().next() {
            self.show_later(id, cx);
        }
    }

    /// From a tab's menu: its terminals join the tab on screen.
    pub(super) fn join_shown_tab(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(at) = self.shown_split(cx).and_then(|s| s.ids().last().map(String::from)).or_else(|| self.active_id(cx)) else { return };
        let ids = self.tab_ids(id);
        if self.term_ix(id, cx).is_some_and(|ix| self.shown_members(cx).contains(&ix)) && !ids.contains(&at) {
            self.join_tab(ids, &at, Side::After, cx);
        }
    }

    /// Ids of every terminal in the tab of `id`, also those a task in Focus Mode leaves out.
    pub(super) fn tab_ids(&self, id: &str) -> Vec<String> {
        self.split_of(id).map_or_else(|| vec![id.to_string()], |s| s.ids().map(String::from).collect())
    }

    /// Where the tab of `id` is in the list of terminals.
    pub(super) fn tab_start(&self, id: &str, cx: &App) -> Option<usize> {
        self.tab_ids(id).iter().filter_map(|id| self.term_ix(id, cx)).min()
    }

    /// Give a terminal a tab of its own, just after the one it was in, and show it.
    pub(super) fn own_tab(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(at) = self.tab_ids(id).into_iter().find(|other| other != id) else { return };
        self.leave_tab(id, &at, Side::After, cx);
        self.after_group_change(cx);
    }

    /// Take a terminal out of its tab, to just before or after the one of `at`, which was in it too.
    pub(super) fn leave_tab(&mut self, id: &str, at: &str, side: Side, cx: &mut Context<Self>) {
        splits::close(&mut self.ws.splits, id);
        if let Some(ix) = self.term_ix(id, cx) {
            let to = self.tab_start(at, cx).map(|i| (i, side != Side::Before));
            self.apply_order(arrange::move_to(self.terminals.len(), &[ix], to));
        }
        self.show_later(id.to_string(), cx);
    }

    /// Show a terminal once the current update is over.
    pub(super) fn show_later(&self, id: String, cx: &mut Context<Self>) {
        self.later(cx, move |this, window, cx| {
            if let Some(ix) = this.term_ix(&id, cx) {
                this.activate(ix, window, cx);
            }
        });
    }

    /// Go to the pane after the one you're in, or before it.
    pub(super) fn step_pane(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(at), Some(split)) = (self.active_id(cx), self.shown_split(cx)) else { return };
        if let Some(ix) = split.step(&at, by).and_then(|id| self.term_ix(id, cx)) {
            self.activate(ix, window, cx);
        }
    }

    /// Make the pane of a terminal on screen the one you're in.
    pub(super) fn enter_pane(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ix) = self.term_ix(id, cx).filter(|ix| self.active != Some(*ix)) {
            self.activate(ix, window, cx);
        }
    }

    /// Close every terminal in a tab, after asking.
    pub(super) fn close_tab_of(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.tab_ids(id);
        // In Focus Mode a task closes only its own.
        let shown = self.shown_members(cx);
        let members: Vec<Entity<TerminalView>> =
            ids.iter().filter_map(|id| self.term_ix(id, cx)).filter(|ix| shown.contains(ix)).map(|ix| self.terminals[ix].clone()).collect();
        let message = format!("Close this tab and its {} terminals?", members.len());
        let answer = window.prompt(PromptLevel::Warning, &message, Some(&ended(&members, cx)), &["Close", "Cancel"], cx);
        cx.spawn_in(window, async move |this, cx| {
            if answer.await == Ok(0) {
                let _ = this.update(cx, |this, cx| this.remove_terminals(&members, cx));
            }
        })
        .detach();
    }

    pub(super) fn start_rename_split(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.tabs(cx).into_iter().find(|t| t.iter().any(|&ix| self.id_at(ix, cx) == id)).map(|t| self.tab_label(&t, cx)) else { return };
        let input = self.rename_input(name, window, cx);
        self.rename = Some(Rename::Split(id.to_string(), input));
        cx.notify();
    }

    /// Name the tab of `id`. No name, or its first terminal's, goes back to following that terminal's.
    pub(super) fn name_split(&mut self, id: &str, name: String, cx: &App) {
        let auto = self.split_of(id).and_then(|s| self.term_ix(s.ids().next()?, cx)).map(|ix| self.terminals[ix].read(cx).tab_name());
        if let Some(split) = self.ws.splits.iter_mut().find(|s| s.contains(id)) {
            split.name = (!name.is_empty() && Some(&name) != auto.as_ref()).then_some(name);
        }
    }

    // ---------- drawing ----------

    /// The panes of a tab, side by side, and the list of its terminals on the right.
    pub(super) fn render_split(&mut self, split: &Split, cx: &mut Context<Self>) -> AnyElement {
        let whole: f32 = split.panes.iter().map(|p| p.share).sum();
        let mut panes: Vec<AnyElement> = vec![];
        for (i, pane) in split.panes.iter().enumerate() {
            if i > 0 {
                panes.push(self.pane_divider(&split.panes[i - 1], &pane.id, whole, cx));
            }
            panes.push(self.render_pane(&pane.id, pane.share / whole * split.panes.len() as f32, cx));
        }
        let bounds = self.split_bounds.clone();
        let panes = div()
            .relative()
            .flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(canvas(move |b, _, _| bounds.set(b), |_, _, _, _| {}).absolute().size_full())
            .children(panes);
        let list = self.render_list(split, cx);
        let edge = ui::splitter("split-subtabs").bg(c(theme::RAIL));
        let edge = edge.on_mouse_down(MouseButton::Left, cx.listener(|this, e, window, cx| this.start_drag("subtabs", e, window, cx)));
        div().size_full().flex().child(panes).child(edge).child(list).into_any_element()
    }

    /// The line between two panes, dragged to share their room out differently. `whole` is what the shares add up to.
    fn pane_divider(&self, before: &splits::Pane, after: &str, whole: f32, cx: &mut Context<Self>) -> AnyElement {
        let (a, b, share) = (before.id.clone(), after.to_string(), before.share);
        let bounds = self.split_bounds.clone();
        div()
            .id(SharedString::from(format!("pane-divider-{a}-{b}")))
            .flex_none()
            .flex()
            .justify_center()
            .w(px(DIVIDER))
            .h_full()
            .cursor(CursorStyle::ResizeLeftRight)
            .hover(|d| d.bg(theme::ca(theme::AMBER, 0.25)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, _, _| {
                    let width = bounds.get().size.width;
                    if width > px(1.) {
                        this.drag = Some(Drag::Pane { a: a.clone(), b: b.clone(), x0: f32::from(e.position.x), share, each: whole / f32::from(width) });
                    }
                }),
            )
            .child(div().bg(c(theme::LINE)).w(px(1.)).h_full())
            .into_any_element()
    }

    /// A pane with its terminal. The one you're in has a line in the accent around it; every pane has the line's room, so
    /// moving between them resizes none.
    fn render_pane(&self, id: &str, share: f32, cx: &mut Context<Self>) -> AnyElement {
        let Some(ix) = self.term_ix(id, cx) else { return div().into_any_element() };
        let (active, pane) = (self.active == Some(ix), id.to_string());
        div()
            .id(SharedString::from(format!("pane-{id}")))
            .flex_1()
            .flex_grow(share)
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

    /// The list of a tab's terminals, each a tab within the tab.
    fn render_list(&mut self, split: &Split, cx: &mut Context<Self>) -> AnyElement {
        let members: Vec<usize> = split.ids().filter_map(|id| self.term_ix(id, cx)).collect();
        self.pane_rows = members.iter().map(|&ix| Target::Pane(self.id_at(ix, cx))).collect();
        let rows: Vec<AnyElement> = members.into_iter().map(|ix| self.pane_row(ix, cx)).collect();
        div()
            .relative()
            .flex_none()
            .w(px(self.ws.layout.subtabs_width))
            .max_w(relative(LIST_MOST))
            .h_full()
            .bg(c(theme::RAIL))
            .on_drag_move(cx.listener(|this, e: &DragMoveEvent<Dragged>, _, cx| this.drag_over(Bar::Panes, e, cx)))
            .on_drop(cx.listener(|this, dragged: &Dragged, _, cx| {
                let at = this.pane_drop.take();
                this.drop_dragged(dragged.clone(), at, cx);
            }))
            .child(div().id("pane-list").track_scroll(&self.pane_scroll).size_full().flex().flex_col().gap(px(3.)).p(px(5.)).overflow_y_scroll().children(rows))
            .child(bindings::layer(Scope::TerminalTabs, |_, _| {}))
            .into_any_element()
    }

    fn pane_row(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let weak = cx.entity().downgrade();
        let id = self.id_at(ix, cx);
        let tab = div().id(SharedString::from(format!("subtab-{id}"))).w_full().h(px(27.)).pl(px(10.)).pr(px(4.));
        let side = mark(&self.pane_drop, &Target::Pane(id.clone()));
        let (menu_id, active) = (id.clone(), self.active == Some(ix));
        let label = self.terminals[ix].read(cx).tab_name();
        let renaming = matches!(&self.rename, Some(Rename::Terminal(rid, _)) if *rid == id);
        let tab = self
            .terminal_tab(tab, ix, active, None, cx)
            // The one you're in, as the shown tab is marked, but at its side.
            .when(active, |d| d.child(div().absolute().left_0().top(px(6.)).bottom(px(6.)).w(px(2.)).rounded(px(1.)).bg(c(theme::AMBER))))
            .when(!renaming, |d| d.on_drag(Dragged::Pane(id), move |_, at, _, cx| cx.new(|_| ui::DragLabel::new(label.clone(), at))));
        drop_mark(tab, side, false).context_menu(move |m, w, cx| terminal_menu(weak.clone(), menu_id.clone(), m, w, cx)).into_any_element()
    }

    /// At the tab bar's end, with a terminal on screen: one more in this tab.
    pub(super) fn split_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.active?;
        let button = ui::icon_button("tab-split", "icons/columns-2.svg", bindings::tip("Split terminal", "splitTerminal", cx));
        Some(button.on_click(cx.listener(|this, _, _, cx| this.split(cx))).into_any_element())
    }

    /// At the tab bar's end while an agent that can be shown as a chat runs in the terminal you're in: the terminal, or
    /// its chat.
    pub(super) fn chat_switch(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let terminal = self.terminals.get(self.active?)?.read(cx);
        let on = terminal.chat().is_some();
        let agent = terminal.agent()?;
        let side = |id: &'static str, icon: &'static str, label: &'static str, chosen: bool| {
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(5.))
                .h(px(22.))
                .px(px(8.))
                .rounded(px(5.))
                .text_size(px(12.))
                .text_color(c(if chosen { theme::TEXT } else { theme::MUTED }))
                .when(chosen, |d| d.bg(c(theme::RAISED)))
                .child(ui::icon(icon, 13.).text_color(c(if chosen { theme::AMBER } else { theme::MUTED })))
                .child(label)
        };
        let switch = div()
            .id("chat-switch")
            .flex()
            .flex_none()
            .items_center()
            .p(px(1.))
            .rounded(px(7.))
            .border_1()
            .border_color(c(theme::LINE_STRONG))
            .hover(|s| s.border_color(c(theme::BORDER_HOVER)))
            .tooltip(ui::tooltip(bindings::tip(if on { "Show the terminal".into() } else { format!("Show {} as a chat", agent.program()) }, "toggleChat", cx)))
            .child(side("chat-switch-terminal", "icons/terminal.svg", "Terminal", !on))
            .child(side("chat-switch-chat", "icons/message-square.svg", "Chat", on));
        Some(switch.on_click(cx.listener(|this, _, window, cx| this.toggle_chat(window, cx))).into_any_element())
    }

    pub(super) fn toggle_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(terminal) = self.active.and_then(|ix| self.terminals.get(ix)).cloned() else { return };
        self.leave_settings(cx);
        terminal.update(cx, |t, cx| t.toggle_chat(window, cx));
        if terminal.read(cx).chat().is_some() {
            // It would lie over the field to write in.
            self.notice = None;
        } else if terminal.read(cx).agent().is_none() {
            self.show_notice("A chat needs Claude Code or Codex running in this terminal. Start it with: claude or codex", true, cx);
        }
        window.focus(&terminal.focus_handle(cx), cx);
        cx.notify();
    }

    /// The split on screen and every split, as the terminals in each, and the list's rows (for tests).
    pub(super) fn test_splits(&self, cx: &App) -> serde_json::Value {
        let shown = self.shown_split(cx);
        let rows = if shown.is_some() { self.test_rects(&self.pane_rows, &self.pane_scroll, cx) } else { serde_json::json!([]) };
        serde_json::json!({
            "shown": shown.as_ref().map(|s| s.ids().collect::<Vec<_>>()).unwrap_or_default(),
            "shares": shown.as_ref().map(|s| s.panes.iter().map(|p| p.share).collect::<Vec<_>>()).unwrap_or_default(),
            "all": self.ws.splits.iter().map(|s| s.ids().collect::<Vec<_>>()).collect::<Vec<_>>(),
            "onScreen": self.on_screen(cx), "rows": rows,
        })
    }
}

/// A tab's menu when it holds several terminals. Each of those has its own in the list.
pub(super) fn split_menu(ws: WeakEntity<WorkspaceView>, id: String, menu: PopupMenu, cx: &App) -> PopupMenu {
    let on_screen = ws.upgrade().is_some_and(|v| v.read(cx).on_screen(cx).contains(&id));
    let i = id.clone();
    let menu = menu.item(PopupMenuItem::new("Rename…").on_click(on_ws(&ws, move |v, w, cx| v.start_rename_split(&i, w, cx))));
    let i = id.clone();
    let menu = if on_screen {
        menu.item(PopupMenuItem::new("Split terminal").on_click(on_ws(&ws, |v, _, cx| v.split(cx))))
    } else {
        menu.item(PopupMenuItem::new("Move into the shown tab").on_click(on_ws(&ws, move |v, _, cx| v.join_shown_tab(&i, cx))))
    };
    menu.separator().item(PopupMenuItem::new("Close tab").on_click(on_ws(&ws, move |v, w, cx| v.close_tab_of(&id, w, cx))))
}
