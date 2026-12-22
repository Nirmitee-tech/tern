//! Focus Mode: a few tasks in place of the projects. A task is a title, a note on where it stands, one project and
//! the terminals of it that the task needs. Showing one shows its project, with only those terminals as tabs; Files,
//! Git and the editor stay the project's own. The other terminals run on with no tab, and all of them are back when
//! Focus Mode ends. What is saved is `store::Focus`.

use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{IndentInline, Input, InputEvent, InputState, OutdentInline, Textarea, TextareaState};
use gpui_kit::component::radio::Radio;

use super::*;

/// Asks for what is hardest to pick up again after working on something else: where it stood.
const NOTE_HINT: &str = "Where you stopped, and what comes next";

/// The card that adds a task, or changes one.
pub(super) struct TaskForm {
    /// The task being changed, by id; None for a new one.
    task: Option<String>,
    title: Entity<InputState>,
    note: Entity<TextareaState>,
    /// The project picked, if one is yet (None inside: the terminals in no group).
    project: Option<Option<String>>,
    /// Ids of the terminals ticked.
    terminals: Vec<String>,
    _subs: [Subscription; 2],
}

impl TaskForm {
    /// Put the keyboard in the title, unless it is in one of the card's texts already.
    pub(super) fn take_keyboard(&self, window: &mut Window, cx: &mut App) {
        let title = self.title.focus_handle(cx);
        if !title.is_focused(window) && !self.note.focus_handle(cx).is_focused(window) {
            window.focus(&title, cx);
        }
    }
}

impl WorkspaceView {
    // ---------- the session ----------

    pub(super) fn toggle_focus_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_settings(cx);
        self.rename = None;
        self.rail_drop = None;
        if self.ws.focus.on {
            self.task_form = None;
            // Read first: with no terminal on screen, it is the task's project.
            let project = self.shown_project(cx);
            self.ws.focus.end();
            match (self.active, project) {
                (Some(ix), _) => self.activate(ix, window, cx),
                (None, Some(project)) => self.select_project(project, window, cx),
                (None, None) => self.show_active(window, cx),
            }
        } else {
            let owner = self.shown_owner(cx);
            self.ws.focus.begin();
            self.show_empty(owner, window, cx);
        }
    }

    /// Take up the tasks of the last session again.
    fn bring_back_tasks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ws.focus.bring_back();
        // Projects closed since took their tasks' terminals along.
        let gone: Vec<String> = self.ws.focus.tasks.iter().filter(|t| self.group(&Some(t.project.clone())).is_none()).map(|t| t.id.clone()).collect();
        gone.iter().for_each(|id| self.ws.focus.remove(id));
        self.show_task(window, cx);
    }

    /// How many of the last session's tasks can be brought back.
    fn tasks_to_bring_back(&self) -> usize {
        self.ws.focus.ended.iter().filter(|t| self.group(&Some(t.project.clone())).is_some()).count()
    }

    // ---------- the task on screen ----------

    /// Positions of a task's terminals.
    pub(super) fn task_members(&self, task: &FocusTask, cx: &App) -> Vec<usize> {
        (0..self.terminals.len()).filter(|&i| in_task(task, &self.terminals[i].read(cx).state)).collect()
    }

    /// The terminal on screen is the shown task's, or there is none and the task has none either.
    pub(super) fn is_on_task(&self, cx: &App) -> bool {
        let members = self.shown_members(cx);
        self.active.map_or(members.is_empty(), |ix| members.contains(&ix))
    }

    /// Show the task on screen at the terminal it showed last, or with none open, its project.
    pub(super) fn show_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let members = self.shown_members(cx);
        let recent = self.ws.focus.shown_task().and_then(|t| t.recent.as_ref()).and_then(|id| self.term_ix(id, cx)).filter(|ix| members.contains(ix));
        match recent.or(members.first().copied()) {
            Some(ix) => self.activate(ix, window, cx),
            None => {
                let project = self.ws.focus.shown_task().map(|t| Some(t.project.clone()));
                let owner = project.map_or_else(|| self.shown_owner(cx), |p| self.owner_of(&p));
                self.show_empty(owner, window, cx);
            }
        }
    }

    /// Make the task that has this terminal the one on screen: the shown one if it does, else the first. Returns
    /// whether one has it.
    pub(super) fn show_task_of(&mut self, ix: usize, cx: &App) -> bool {
        let Some(terminal) = self.terminals.get(ix).map(|t| &t.read(cx).state) else { return false };
        let focus = &mut self.ws.focus;
        let found = focus.shown_task().into_iter().chain(&focus.tasks).find(|t| in_task(t, terminal)).map(|t| t.id.clone());
        let Some(id) = found else { return false };
        focus.show(&id);
        if let Some(task) = focus.task_mut(&id) {
            task.recent = Some(terminal.id.clone());
        }
        true
    }

    pub(super) fn select_task(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        // Not behind the card: the keyboard would leave it.
        if self.task_form.is_some() {
            return;
        }
        self.leave_settings(cx);
        if self.ws.focus.show(id) {
            self.show_task(window, cx);
        }
    }

    /// Back to the task shown before this one, as ⌘Tab does between apps.
    pub(super) fn switch_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.ws.focus.switch_to().map(String::from) {
            Some(id) => self.select_task(&id, window, cx),
            None if self.ws.focus.on => self.show_notice("There is no other task to switch to.", false, cx),
            None => self.show_notice(bindings::tip("Tasks are part of Focus Mode. Turn it on first", "focusMode", cx), false, cx),
        }
    }

    fn remove_task(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.ws.focus.remove(id);
        self.show_task(window, cx);
    }

    /// A terminal just opened in the shown task's project is one of the task's.
    pub(super) fn join_task(&mut self, term: &Entity<TerminalView>, cx: &App) {
        let st = &term.read(cx).state;
        let Some(id) = self.ws.focus.shown_task().filter(|t| st.group.as_ref() == Some(&t.project)).map(|t| t.id.clone()) else { return };
        if let Some(task) = self.ws.focus.task_mut(&id) {
            task.terminals.push(st.id.clone());
        }
    }

    // ---------- adding and changing a task ----------

    /// Ask for a new task, turning Focus Mode on if it is off. Its project isn't guessed, unless there is only one.
    pub(super) fn add_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Asked for again, it keeps what is typed.
        if self.task_form.is_some() {
            return;
        }
        if !self.ws.focus.on {
            self.toggle_focus_mode(window, cx);
        }
        self.open_form(None, window, cx);
        if let [only] = self.projects(cx).as_slice() {
            self.pick_project(only.clone(), cx);
        }
    }

    /// A terminal no task has was asked for (a folder dropped on Tern, a new project): offer a task with it.
    pub(super) fn offer_task(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some((project, id)) = self.terminals.get(ix).map(|t| &t.read(cx).state).map(|st| (st.group.clone(), st.id.clone())) else { return };
        if self.task_form.as_ref().is_none_or(|f| f.task.is_some()) {
            self.open_form(None, window, cx);
        }
        if let Some(form) = &mut self.task_form {
            form.project = Some(project);
            form.terminals = vec![id];
        }
        self.sync_shown(window, cx);
        self.save(cx);
    }

    fn edit_task(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(task) = self.ws.focus.task(id).cloned() else { return };
        self.open_form(Some(&task), window, cx);
    }

    fn open_form(&mut self, task: Option<&FocusTask>, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_settings(cx);
        self.rename = None;
        let (title, note) = task.map(|t| (t.title.clone(), t.description.clone())).unwrap_or_default();
        let title = cx.new(|cx| InputState::new(window, cx).placeholder("Fix the slow search").default_value(title));
        let note = cx.new(|cx| note_input(note, window, cx));
        let _subs = [
            cx.subscribe_in(&title, window, |this, _, e: &InputEvent, window, cx| match e {
                InputEvent::PressEnter { .. } => this.save_task(window, cx),
                InputEvent::Change => cx.notify(),
                _ => {}
            }),
            cx.subscribe_in(&note, window, |this, _, e: &InputEvent, window, cx| {
                if matches!(e, InputEvent::PressEnter { shift: false, .. }) {
                    this.save_task(window, cx);
                }
            }),
        ];
        title.update(cx, |s, cx| s.focus(window, cx));
        self.task_form = Some(TaskForm {
            task: task.map(|t| t.id.clone()),
            title,
            note,
            project: task.map(|t| Some(t.project.clone())),
            terminals: task.map(|t| t.terminals.clone()).unwrap_or_default(),
            _subs,
        });
        cx.notify();
    }

    pub(super) fn close_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.task_form.take().is_some() {
            self.focus_active(window, cx);
            cx.notify();
        }
    }

    /// Pick the project in the card. One with a single terminal has nothing to choose, so it is ticked.
    fn pick_project(&mut self, project: Option<String>, cx: &mut Context<Self>) {
        let only = match self.project_members(&project, cx).as_slice() {
            [ix] => vec![self.terminals[*ix].read(cx).state.id.clone()],
            _ => vec![],
        };
        if let Some(form) = self.task_form.as_mut().filter(|f| f.project.as_ref() != Some(&project)) {
            form.project = Some(project);
            form.terminals = only;
            cx.notify();
        }
    }

    fn tick_terminal(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(form) = &mut self.task_form {
            match form.terminals.iter().position(|t| t == id) {
                Some(at) => drop(form.terminals.remove(at)),
                None => form.terminals.push(id.to_string()),
            }
            cx.notify();
        }
    }

    /// A new terminal in the card's project, ticked. It isn't shown before the task is.
    pub(super) fn new_form_terminal(&mut self, cx: &mut Context<Self>) {
        let Some(project) = self.task_form.as_ref().and_then(|f| f.project.clone()) else { return };
        let (dir, folder, at) = self.next_terminal(&project, cx);
        let term = self.open_terminal(dir, folder, project, at, cx);
        self.opened_for_form(&term, cx);
    }

    fn pick_form_folder(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("Open".into()) });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picked.await
                && let Some(dir) = paths.into_iter().next()
            {
                let _ = this.update(cx, |this, cx| this.open_form_folder(dir, cx));
            }
        })
        .detach();
    }

    /// Pick the project a folder is open as in the card, or open it as one first, with a terminal.
    fn open_form_folder(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        let open = self.folder_tab(&dir, cx).map(|ix| self.terminals[ix].read(cx).state.group.clone());
        if let Some(project) = open.or_else(|| self.empty_project_at(&dir).map(Some)) {
            return self.pick_project(project, cx);
        }
        let gid = self.create_group(paths::file_name(&dir), dir.clone());
        let term = self.open_terminal(dir, None, Some(gid), self.terminals.len(), cx);
        self.opened_for_form(&term, cx);
    }

    /// Tick a terminal opened from the card, in its project.
    fn opened_for_form(&mut self, term: &Entity<TerminalView>, cx: &mut Context<Self>) {
        let (project, id) = {
            let st = &term.read(cx).state;
            (Some(st.group.clone()), st.id.clone())
        };
        if let Some(form) = &mut self.task_form {
            if form.project != project {
                form.project = project;
                form.terminals.clear();
            }
            form.terminals.push(id);
        }
        self.later(cx, |this, window, cx| this.sync_shown(window, cx));
        self.save(cx);
        cx.notify();
    }

    /// The ticked terminals that are still open in the card's project.
    fn form_terminals(&self, form: &TaskForm, cx: &App) -> Vec<String> {
        let Some(project) = &form.project else { return vec![] };
        let open = self.project_members(project, cx).into_iter().map(|i| self.terminals[i].read(cx).state.id.clone());
        open.filter(|id| form.terminals.contains(id)).collect()
    }

    /// What the card still needs. A task whose terminals were closed can be changed without picking others.
    fn form_needs(&self, form: &TaskForm, cx: &App) -> Option<&'static str> {
        if form.title.read(cx).value().trim().is_empty() {
            Some("Name the task.")
        } else if form.project.is_none() {
            Some("Choose a project.")
        } else if form.task.is_none() && self.form_terminals(form, cx).is_empty() {
            Some("Select a terminal.")
        } else {
            None
        }
    }

    /// Add the card's task and show it, or change the one it was opened for.
    fn save_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.task_form.take() else { return };
        if self.form_needs(&form, cx).is_some() {
            self.task_form = Some(form);
            return;
        }
        let title = form.title.read(cx).value().trim().to_string();
        let description = form.note.read(cx).value().trim().to_string();
        let terminals = self.form_terminals(&form, cx);
        match form.task.as_ref().map(|id| self.ws.focus.task_mut(id)) {
            Some(Some(task)) => {
                task.title = title;
                task.description = description;
                task.terminals = terminals;
            }
            // Removed while the card was open.
            Some(None) => {}
            None => {
                // The terminals in no group become a project of their own, as they do when the last of them closes: a
                // task needs one that stays the same.
                let Some(project) = form.project.flatten().or_else(|| self.keep_loose(cx)) else { return };
                let task = FocusTask { id: new_id(), title, description, project, terminals, recent: None };
                let id = task.id.clone();
                self.ws.focus.tasks.push(task);
                self.ws.focus.show(&id);
            }
        }
        // The terminal on screen may be one just left out.
        match self.is_on_task(cx) {
            true => self.show_active(window, cx),
            false => self.show_task(window, cx),
        }
    }

    fn start_rename_task(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(title) = self.ws.focus.task(id).map(|t| t.title.clone()) else { return };
        let input = self.rename_input(title, window, cx);
        self.rename = Some(Rename::Task(id.to_string(), input));
        cx.notify();
    }

    fn start_edit_note(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(note) = self.ws.focus.task(id).map(|t| t.description.clone()) else { return };
        let input = cx.new(|cx| note_input(note, window, cx));
        input.update(cx, |s, cx| s.focus(window, cx));
        self._subs.push(cx.subscribe_in(&input, window, |this, _, e: &InputEvent, window, cx| match e {
            InputEvent::PressEnter { shift: false, .. } | InputEvent::Blur => this.finish_rename(window, cx),
            _ => {}
        }));
        self.rename = Some(Rename::TaskNote(id.to_string(), input));
        cx.notify();
    }

    // ---------- drawing ----------

    /// Turns Focus Mode on and off, beside the settings button.
    pub(super) fn focus_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let on = self.ws.focus.on;
        let tip = bindings::tip(if on { "Leave Focus Mode" } else { "Focus Mode: only the tasks you are on" }, "focusMode", cx);
        div()
            .id("rail-focus")
            .size(px(26.))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .rounded(px(6.))
            .when(on, |d| d.bg(c(theme::RAISED)))
            .hover(|s| s.bg(c(theme::RAISED)))
            .child(ui::icon("icons/focus.svg", 16.).text_color(if on { c(theme::AMBER) } else { c(theme::MUTED) }))
            .tooltip(ui::tooltip(tip))
            .on_click(cx.listener(|this, _, window, cx| this.toggle_focus_mode(window, cx)))
            .into_any_element()
    }

    /// The tasks as the collapsed list's squares and ⌘1…⌘9 take them, each in its project's colour.
    pub(super) fn task_entries(&self, cx: &App) -> Vec<RailEntry> {
        let entry = |task: &FocusTask| {
            let members = self.task_members(task, cx);
            RailEntry {
                target: Target::Task(task.id.clone()),
                name: task.title.clone(),
                color: self.task_group(task).and_then(|g| g.color.as_deref()).and_then(theme::tab_color),
                active: self.ws.focus.shown.as_ref() == Some(&task.id),
                count: members.len(),
                tally: self.tally(&members, cx),
            }
        };
        self.ws.focus.tasks.iter().map(entry).collect()
    }

    fn task_group(&self, task: &FocusTask) -> Option<&Group> {
        self.ws.groups.iter().find(|g| g.id == task.project)
    }

    /// The list on the left in Focus Mode: the tasks, and under them the button for another.
    pub(super) fn render_task_rail(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let tasks = self.ws.focus.tasks.clone();
        self.rail_rows = tasks.iter().map(|t| Target::Task(t.id.clone())).collect();
        let rows: Vec<AnyElement> = tasks.iter().enumerate().map(|(n, t)| self.task_item(t, n, cx)).collect();
        let add = div()
            .id("add-task")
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
            .on_click(cx.listener(|this, _, window, cx| this.add_task(window, cx)))
            .child(ui::icon("icons/plus.svg", 16.))
            .child("Add task");
        div()
            .w(px(self.ws.layout.rail_width))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .bg(c(theme::RAIL))
            .child(div().id("rail-list").track_scroll(&self.rail_scroll).flex_1().min_h_0().overflow_y_scroll().p(px(6.)).children(rows))
            .children(crate::update::banner(cx).map(|card| card.mx(px(6.)).mb(px(6.))))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(4.))
                    .p(px(8.))
                    .border_t_1()
                    .border_color(c(theme::LINE))
                    .child(add)
                    .child(self.focus_button(cx))
                    .child(self.settings_button(cx)),
            )
            .relative()
            .child(bindings::layer(Scope::Projects, |_, _| {}))
            .into_any_element()
    }

    /// A task in the list: its project, its title, and up to two lines on where it stands. The dots are its terminals',
    /// so one that waits for an answer shows while another task is on screen. The shown task's note is edited by a
    /// click on it, any title by a double-click, as a project's name is.
    fn task_item(&self, task: &FocusTask, n: usize, cx: &mut Context<Self>) -> AnyElement {
        let active = self.ws.focus.shown.as_ref() == Some(&task.id);
        let members = self.task_members(task, cx);
        let tally = self.tally(&members, cx);
        let group = self.task_group(task);
        let id = task.id.clone();
        let title: AnyElement = match &self.rename {
            Some(Rename::Task(rid, input)) if *rid == id => Input::new(input).small().into_any_element(),
            _ => div()
                .line_clamp(2)
                .text_ellipsis()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if active { c(theme::TEXT_STRONG) } else { c(theme::TEXT_SOFT) })
                .child(task.title.clone())
                .into_any_element(),
        };
        let note: Option<AnyElement> = match &self.rename {
            Some(Rename::TaskNote(rid, input)) if *rid == id => Some(Textarea::new(input).text_size(px(12.)).into_any_element()),
            _ if task.description.is_empty() && !active => None,
            _ => {
                let empty = task.description.is_empty();
                let text = if empty { NOTE_HINT.to_string() } else { task.description.clone() };
                let note_id = id.clone();
                let line = div()
                    .id(SharedString::from(format!("task-note-{id}")))
                    .line_clamp(2)
                    .text_ellipsis()
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .text_color(if empty { c(theme::FAINT) } else { c(theme::MUTED) })
                    .when(active, |d| {
                        d.hover(|s| s.text_color(c(theme::TEXT))).on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.start_edit_note(&note_id, window, cx);
                        }))
                    });
                Some(line.child(text).into_any_element())
            }
        };
        let (click_id, more_id, menu_id) = (id.clone(), id.clone(), id.clone());
        let (weak, more_weak) = (cx.entity().downgrade(), cx.entity().downgrade());
        let head = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .min_w_0()
            // Room for the menu button.
            .mr(px(20.))
            .text_size(px(11.5))
            .text_color(c(theme::MUTED))
            .child(swatch(group.and_then(|g| g.color.as_deref())).size(px(8.)))
            .child(div().min_w_0().truncate().child(group.map(|g| g.name.clone()).unwrap_or_default()))
            .children(ui::status_dots(tally))
            .child(div().flex_none().text_color(c(theme::FAINT)).child(if members.is_empty() { "no terminal".into() } else { members.len().to_string() }));
        let key = nth_key("project", n, cx);
        div()
            .id(SharedString::from(format!("task-{id}")))
            .relative()
            .flex()
            .flex_col()
            .gap(px(3.))
            .pl(px(13.))
            .pr(px(10.))
            .py(px(9.))
            .mb(px(3.))
            .rounded(px(7.))
            .when(active, |d| d.bg(c(theme::RAISED)).child(div().absolute().left_0().top(px(9.)).bottom(px(9.)).w(px(3.)).rounded(px(2.)).bg(c(theme::AMBER))))
            .when(!active, |d| d.hover(|s| s.bg(c(theme::HOVER))).tooltip(ui::tooltip(tally.add_to(format!("{}{key}", task.title)))))
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| match e.click_count() >= 2 {
                true => this.start_rename_task(&click_id, window, cx),
                false => this.select_task(&click_id, window, cx),
            }))
            .child(head)
            .child(title)
            .children(note)
            .child(
                div().absolute().top(px(6.)).right(px(5.)).child(
                    Button::new(SharedString::from(format!("task-more-{id}")))
                        .icon(IconName::Ellipsis)
                        .ghost()
                        .xsmall()
                        .tooltip("More")
                        .dropdown_menu(move |m, _, _| task_menu(&more_weak, &more_id, m)),
                ),
            )
            .context_menu(move |m, _, _| task_menu(&weak, &menu_id, m))
            .into_any_element()
    }

    /// The tasks in the bar along the top, where the projects are when they are there: each its title, with its project
    /// and note in the tooltip.
    pub(super) fn task_chips(&self, cx: &mut Context<Self>) -> Vec<(Target, AnyElement)> {
        let tasks = self.ws.focus.tasks.clone();
        tasks.iter().enumerate().map(|(n, t)| (Target::Task(t.id.clone()), self.task_chip(t, n, cx))).collect()
    }

    fn task_chip(&self, task: &FocusTask, n: usize, cx: &mut Context<Self>) -> AnyElement {
        let active = self.ws.focus.shown.as_ref() == Some(&task.id);
        let members = self.task_members(task, cx);
        let tally = self.tally(&members, cx);
        let group = self.task_group(task);
        let id = task.id.clone();
        let title: AnyElement = match &self.rename {
            Some(Rename::Task(rid, input)) if *rid == id => div().w(px(180.)).child(Input::new(input).xsmall()).into_any_element(),
            _ => div()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::MEDIUM)
                .text_color(if active { c(theme::TEXT) } else { c(theme::TEXT_SOFT) })
                .child(task.title.clone())
                .into_any_element(),
        };
        let project = group.map(|g| g.name.clone()).unwrap_or_default();
        let note = if task.description.is_empty() { String::new() } else { format!("  ·  {}", task.description) };
        let tip = tally.add_to(format!("{project}{}{note}", nth_key("project", n, cx)));
        let (click_id, more_id, menu_id) = (id.clone(), id.clone(), id.clone());
        let (weak, more_weak) = (cx.entity().downgrade(), cx.entity().downgrade());
        div()
            .id(SharedString::from(format!("task-{id}")))
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(7.))
            .h(px(28.))
            .max_w(px(300.))
            .pl(px(10.))
            .pr(px(3.))
            .rounded(px(7.))
            .when(active, |d| {
                d.bg(c(theme::RAISED)).child(div().absolute().left(px(10.)).right(px(10.)).bottom_0().h(px(2.)).rounded(px(1.)).bg(c(theme::AMBER)))
            })
            .when(!active, |d| d.hover(|s| s.bg(c(theme::HOVER))))
            .tooltip(ui::tooltip(tip))
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| match e.click_count() >= 2 {
                true => this.start_rename_task(&click_id, window, cx),
                false => this.select_task(&click_id, window, cx),
            }))
            .child(swatch(group.and_then(|g| g.color.as_deref())))
            .child(title)
            .children(ui::status_dots(tally))
            .child(
                Button::new(SharedString::from(format!("task-more-{id}")))
                    .icon(IconName::Ellipsis)
                    .ghost()
                    .xsmall()
                    .tooltip("More")
                    .dropdown_menu(move |m, _, _| task_menu(&more_weak, &more_id, m)),
            )
            .context_menu(move |m, _, _| task_menu(&weak, &menu_id, m))
            .into_any_element()
    }

    /// The screen with no terminal on it: how to start with no task yet, or a way to give a task a terminal again.
    pub(super) fn render_empty_task(&self, cx: &mut Context<Self>) -> AnyElement {
        let line = |text: String| div().max_w(px(380.)).text_center().text_color(c(theme::MUTED)).child(text);
        let buttons = div().mt(px(18.)).flex().flex_wrap().justify_center().gap(px(8.));
        let (words, buttons) = match self.ws.focus.shown_task() {
            Some(task) => {
                let id = task.id.clone();
                let new = ui::text_button("task-new-terminal", "New terminal")
                    .on_click(cx.listener(|this, _, window, cx| this.on_new_terminal(&NewTerminal, window, cx)));
                let choose =
                    ui::text_button("task-choose", "Choose terminals…").on_click(cx.listener(move |this, _, window, cx| this.edit_task(&id, window, cx)));
                (line(self.empty_text(cx).unwrap_or_default()), buttons.child(new).child(choose))
            }
            None => {
                let add = ui::text_button("empty-add-task", "Add task").on_click(cx.listener(|this, _, window, cx| this.add_task(window, cx)));
                let back = Some(self.tasks_to_bring_back()).filter(|n| *n > 0).map(|n| {
                    let label = if n == 1 { "Bring back the last task".to_string() } else { format!("Bring back the last {n} tasks") };
                    ui::text_button("empty-bring-back", label).on_click(cx.listener(|this, _, window, cx| this.bring_back_tasks(window, cx)))
                });
                let words = "Add the tasks you are on now. Each shows only the terminals you pick for it. The others keep running.";
                (line(words.into()), buttons.child(add).children(back))
            }
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .p(px(24.))
            .child(ui::wordmark(30., cx).text_color(c(theme::FAINT)))
            .child(words.mt(px(14.)))
            .child(buttons)
            .into_any_element()
    }

    /// The card, over the window.
    pub(super) fn render_task_form(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let form = self.task_form.as_ref()?;
        let label = |text: &'static str| div().text_size(px(12.)).text_color(c(theme::MUTED)).child(text);
        let field = || div().flex().flex_col().gap(px(6.));
        let needs = self.form_needs(form, cx);
        let save = div()
            .id("task-save")
            .px(px(12.))
            .py(px(6.))
            .rounded(px(7.))
            .border_1()
            .border_color(c(theme::AMBER))
            .bg(c(theme::AMBER))
            .text_color(c(theme::ON_AMBER))
            .font_weight(FontWeight::MEDIUM)
            .when(needs.is_some(), |d| d.opacity(0.4))
            .when(needs.is_none(), |d| d.hover(|s| s.bg(c(theme::AMBER_HOVER))).on_click(cx.listener(|this, _, window, cx| this.save_task(window, cx))))
            .child(if form.task.is_some() { "Save" } else { "Add task" });
        let card = div()
            .id("task-card")
            .w(px(460.))
            .max_h_full()
            .flex()
            .flex_col()
            .gap(px(14.))
            .p(px(20.))
            .rounded(px(12.))
            .border_1()
            .border_color(c(theme::LINE_STRONG))
            .bg(c(theme::RAISED))
            .shadow_lg()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                if e.keystroke.key == "escape" {
                    cx.stop_propagation();
                    this.close_form(window, cx);
                }
            }))
            // Tab goes on to the next field from the note too, which would take it as text.
            .capture_action(|_: &IndentInline, window, cx| {
                cx.stop_propagation();
                window.focus_next(cx);
            })
            .capture_action(|_: &OutdentInline, window, cx| {
                cx.stop_propagation();
                window.focus_prev(cx);
            })
            .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).text_color(c(theme::TEXT_STRONG)).child(if form.task.is_some() {
                "Edit task"
            } else {
                "Add task"
            }))
            .child(field().child(label("Task")).child(Input::new(&form.title)))
            .child(field().child(label("Description")).child(Textarea::new(&form.note)))
            .child(field().child(label("Project")).child(self.form_projects(form, cx)))
            .children(form.project.as_ref().map(|p| field().child(label("Terminals")).child(self.form_checks(form, p, cx))))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().flex_1().text_size(px(12.5)).text_color(c(theme::MUTED)).children(needs))
                    .child(ui::text_button("task-cancel", "Cancel").on_click(cx.listener(|this, _, window, cx| this.close_form(window, cx))))
                    .child(save),
            );
        Some(
            div()
                .id("task-backdrop")
                .absolute()
                .inset_0()
                .flex()
                .justify_center()
                .items_start()
                .pt(px(72.))
                .pb(px(24.))
                .bg(hsla(0., 0., 0., 0.35))
                .occlude()
                .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| this.close_form(window, cx)))
                .child(card)
                .into_any_element(),
        )
    }

    /// The projects to pick one from, and a folder that isn't open yet. A task that exists keeps its project.
    fn form_projects(&self, form: &TaskForm, cx: &mut Context<Self>) -> AnyElement {
        let home = paths::home();
        let row = |project: &Option<String>, cx: &App| {
            let color = self.group(project).and_then(|g| g.color.clone());
            let folder = self.project_place(project, cx).map(|(cwd, _)| paths::abbreviate(&cwd, &home, 2)).unwrap_or_default();
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .min_w_0()
                .child(swatch(color.as_deref()))
                .child(div().flex_none().max_w(px(180.)).truncate().text_color(c(theme::TEXT)).child(self.project_name(project, cx)))
                .child(div().min_w_0().truncate().text_size(px(12.)).text_color(c(theme::FAINT)).child(folder))
        };
        if let (Some(_), Some(project)) = (&form.task, &form.project) {
            return row(project, cx).into_any_element();
        }
        let projects = self.projects(cx);
        let choices: Vec<AnyElement> = projects
            .iter()
            .enumerate()
            .map(|(n, project)| {
                let pick = project.clone();
                Radio::new(("task-project", n))
                    .checked(form.project.as_ref() == Some(project))
                    .accessibility_label(self.project_name(project, cx))
                    .on_click(cx.listener(move |this, _: &bool, _, cx| this.pick_project(pick.clone(), cx)))
                    .child(row(project, cx))
                    .into_any_element()
            })
            .collect();
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(div().id("task-projects").flex().flex_col().gap(px(8.)).max_h(px(150.)).overflow_y_scroll().children(choices))
            .child(link_button("task-open-folder", "icons/folder-open.svg", "Open folder…").on_click(cx.listener(|this, _, _, cx| this.pick_form_folder(cx))))
            .into_any_element()
    }

    /// The picked project's terminals by name, to tick the task's, and one more.
    fn form_checks(&self, form: &TaskForm, project: &Option<String>, cx: &mut Context<Self>) -> AnyElement {
        let members = self.project_members(project, cx);
        let checks: Vec<AnyElement> = members
            .iter()
            .map(|&ix| {
                let t = self.terminals[ix].read(cx);
                let (id, name) = (t.state.id.clone(), t.tab_name());
                Checkbox::new(SharedString::from(format!("task-terminal-{id}")))
                    .checked(form.terminals.contains(&id))
                    .accessibility_label(name.clone())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .min_w_0()
                            .child(div().min_w_0().truncate().text_color(c(theme::TEXT)).child(name))
                            .children(t.info.process.clone().map(|p| div().flex_none().text_size(px(11.5)).text_color(c(theme::AMBER)).child(p))),
                    )
                    .on_click(cx.listener(move |this, _: &bool, _, cx| this.tick_terminal(&id, cx)))
                    .into_any_element()
            })
            .collect();
        let none = members.is_empty().then(|| div().text_size(px(12.5)).text_color(c(theme::FAINT)).child("No terminal is open in this project."));
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .children(none)
            .child(div().id("task-terminals").flex().flex_col().gap(px(8.)).max_h(px(170.)).overflow_y_scroll().children(checks))
            .child(link_button("task-form-terminal", "icons/plus.svg", "New terminal").on_click(cx.listener(|this, _, _, cx| this.new_form_terminal(cx))))
            .into_any_element()
    }

    // ---------- tests ----------

    /// Focus Mode as the list and the card show it.
    pub(super) fn test_focus(&self, cx: &App) -> serde_json::Value {
        let names = |members: Vec<usize>| members.into_iter().map(|i| self.terminals[i].read(cx).tab_name()).collect::<Vec<_>>();
        let tasks = self.ws.focus.tasks.iter().map(|t| {
            serde_json::json!({
                "title": t.title, "description": t.description, "project": self.task_group(t).map(|g| g.name.clone()),
                "terminals": names(self.task_members(t, cx)), "shown": self.ws.focus.shown.as_ref() == Some(&t.id),
            })
        });
        let form = self.task_form.as_ref().map(|f| {
            let listed = f.project.as_ref().map(|p| self.project_members(p, cx)).unwrap_or_default();
            let ticked = listed.iter().copied().filter(|&i| f.terminals.contains(&self.terminals[i].read(cx).state.id)).collect();
            serde_json::json!({
                "title": f.title.read(cx).value().to_string(), "description": f.note.read(cx).value().to_string(),
                "project": f.project.as_ref().map(|p| self.project_name(p, cx)), "projects": self.projects(cx).iter().map(|p| self.project_name(p, cx)).collect::<Vec<_>>(),
                "listed": names(listed), "ticked": names(ticked), "needs": self.form_needs(f, cx), "new": f.task.is_none(),
            })
        });
        serde_json::json!({"on": self.ws.focus.on, "tasks": tasks.collect::<Vec<_>>(), "canBringBack": self.tasks_to_bring_back(), "form": form})
    }

    /// Focus Mode as its buttons, rows and card drive it: "toggle", "switch", "bring_back"; "add" opens the card;
    /// "select", "edit", "rename", "note" and "remove" a task by `index`. In the card or a field being edited:
    /// "title" and "description" (text); "project" and "terminal" (by name), "new_terminal", "open_folder" (path),
    /// "save", "cancel".
    pub(super) fn test_focus_op(&mut self, req: &serde_json::Value, window: &mut Window, cx: &mut Context<Self>) -> serde_json::Value {
        let value = req["value"].as_str().unwrap_or("").to_string();
        let task = self.ws.focus.tasks.get(req["index"].as_u64().unwrap_or(0) as usize).map(|t| t.id.clone()).unwrap_or_default();
        match req["op"].as_str().unwrap_or("") {
            "toggle" => self.toggle_focus_mode(window, cx),
            "switch" => self.switch_task(window, cx),
            "bring_back" => self.bring_back_tasks(window, cx),
            "add" => self.add_task(window, cx),
            "select" => self.select_task(&task, window, cx),
            "edit" => self.edit_task(&task, window, cx),
            "rename" => self.start_rename_task(&task, window, cx),
            "note" => self.start_edit_note(&task, window, cx),
            "remove" => self.remove_task(&task, window, cx),
            "title" => {
                let input = match (&self.task_form, &self.rename) {
                    (Some(form), _) => form.title.clone(),
                    (None, Some(Rename::Task(_, input))) => input.clone(),
                    _ => return serde_json::json!({"error": "no title is being edited"}),
                };
                input.update(cx, |s, cx| s.set_value(value, window, cx));
                cx.notify();
            }
            "description" => {
                let input = match (&self.task_form, &self.rename) {
                    (Some(form), _) => form.note.clone(),
                    (None, Some(Rename::TaskNote(_, input))) => input.clone(),
                    _ => return serde_json::json!({"error": "no description is being edited"}),
                };
                input.update(cx, |s, cx| s.set_value(value, window, cx));
            }
            "project" => match self.projects(cx).into_iter().find(|p| self.project_name(p, cx) == value) {
                Some(project) => self.pick_project(project, cx),
                None => return serde_json::json!({"error": "no such project"}),
            },
            "terminal" => {
                let project = self.task_form.as_ref().and_then(|f| f.project.clone());
                let listed = project.map(|p| self.project_members(&p, cx)).unwrap_or_default();
                match listed.into_iter().map(|i| self.terminals[i].read(cx)).find(|t| t.tab_name() == value).map(|t| t.state.id.clone()) {
                    Some(id) => self.tick_terminal(&id, cx),
                    None => return serde_json::json!({"error": "no such terminal in the card"}),
                }
            }
            "new_terminal" => self.new_form_terminal(cx),
            "open_folder" => self.open_form_folder(PathBuf::from(value), cx),
            "save" => self.save_task(window, cx),
            "cancel" => self.close_form(window, cx),
            _ => return serde_json::json!({"error": "unknown focus op"}),
        }
        serde_json::json!({"ok": true})
    }
}

/// The field for a task's description: Enter is done, ⇧Enter a new line.
fn note_input(value: String, window: &mut Window, cx: &mut Context<TextareaState>) -> TextareaState {
    TextareaState::new(window, cx).auto_grow(2, 4).submit_on_enter(true).placeholder(NOTE_HINT).default_value(value)
}

/// A quiet button at the end of a list in the card.
fn link_button(id: &'static str, icon: &'static str, label: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(6.))
        .text_size(px(12.5))
        .text_color(c(theme::MUTED))
        .hover(|s| s.text_color(c(theme::TEXT)))
        .child(ui::icon(icon, 14.))
        .child(label)
}

/// A task's menu.
fn task_menu(ws: &WeakEntity<WorkspaceView>, id: &str, menu: PopupMenu) -> PopupMenu {
    // After the menu has closed, so it does not take the keyboard back from the card or the terminal.
    let item = |label: &'static str, run: fn(&mut WorkspaceView, &str, &mut Window, &mut Context<WorkspaceView>)| {
        let id = id.to_string();
        PopupMenuItem::new(label).on_click(on_ws(ws, move |v, _, cx| {
            let id = id.clone();
            v.later(cx, move |v, window, cx| run(v, &id, window, cx));
        }))
    };
    menu.item(item("Edit task…", |v, id, window, cx| v.edit_task(id, window, cx)))
        .item(item("New terminal", |v, id, window, cx| {
            v.select_task(id, window, cx);
            v.on_new_terminal(&NewTerminal, window, cx);
        }))
        .separator()
        .item(item("Remove task", |v, id, window, cx| v.remove_task(id, window, cx)))
}
