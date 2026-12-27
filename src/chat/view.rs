//! Draws a terminal's agent as a chat, in the terminal's place: what the user said on the right, what the agent says
//! and does on the left, and a field to write in. It holds nothing the agent needs, and what is written in the field is kept
//! by the terminal when the chat is closed (`Draft`).

mod picker;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui_kit::base::TextSelection;
use gpui_kit::component::input::{Copy, Escape, IndentInline, InputEvent, MoveDown, MoveUp, Textarea, TextareaState};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::text::{TextView, TextViewState};
use gpui_kit::prelude::*;
use gpui_kit::*;

use picker::{MenuKey, Picker};

use super::rows::{self, Changed, Done, Row, Went};
use super::transcript::{Item, Kind, Step};
use super::{
    Batch,
    codex::Looked,
    find::{self, Agent},
    has_grown,
    prompt::same,
    read_apart,
};
use crate::explorer::DraggedPath;
use crate::markdown::{self, Target};
use crate::settings::Settings;
use crate::system;
use crate::terminal::status::Status;
use crate::terminal::view::{TerminalEvent, TerminalView, asking};
use crate::theme::{self, c, ca};
use crate::{paths, ui};

/// While the agent prints, how often its conversation is looked at. When it is quiet, nothing looks.
const EVERY: Duration = Duration::from_millis(300);
/// While it works, how often the dots that say so move on.
const BEAT: Duration = Duration::from_millis(500);
/// The widest the conversation gets, and the least space beside it.
const COLUMN: f32 = 780.;
const MARGIN: f32 = 22.;
/// How far off the screen rows are drawn, and how many beyond that are kept.
const AHEAD: Pixels = px(500.);
const KEPT: usize = 6;
/// A prompt longer than this, in lines or characters, is cut until it is asked for.
const LONG: (usize, usize) = (14, 1_400);
/// The most of the chat the terminal's piece takes, and the height of the line above it.
const PIECE: f32 = 0.45;
const HEAD: f32 = 32.;
/// The most messages shown that the agent hasn't taken up yet.
const SENT: usize = 3;
/// The most changed files a turn lists until all are asked for, and then: every one listed is drawn.
const FILES: usize = 6;
const ALL_FILES: usize = 200;

/// What is written and not sent.
#[derive(Clone, Default)]
pub struct Draft {
    pub text: String,
    pub pictures: usize,
}

pub struct ChatView {
    agent: Agent,
    terminal: WeakEntity<TerminalView>,
    input: Entity<TextareaState>,
    /// Has the keyboard after a click in the conversation, to copy from it.
    page: FocusHandle,
    list: ListState,
    rows: Vec<Row>,
    /// Steps under way.
    begun: Vec<Step>,
    /// The model that answers. None until that is known, as in a conversation just begun.
    model: Option<String>,
    picker: Picker,
    /// The Markdown of the replies near the screen, by their row.
    near: HashMap<usize, Vec<Entity<TextViewState>>>,
    /// The rows drawn since they were last freed.
    drawn: Vec<usize>,
    files: Vec<Changed>,
    show_files: bool,
    /// The conversation shown, and how far its file is read.
    id: Option<String>,
    read: Option<(PathBuf, u64)>,
    cut: bool,
    /// It has been looked for at least once.
    looked: bool,
    /// Claude asks something, by its own file: a Claude Code too old to report it to the terminal still says so there.
    asks: bool,
    /// Its prompt is open, though it may have told the terminal that it waits for the user.
    open: bool,
    /// Pictures pasted for the next message. The agent has them already, in its own prompt.
    pictures: usize,
    /// Sent, and not in the conversation yet: the agent takes a message up once it is done with the one before.
    sent: Vec<String>,
    /// The terminal's piece was asked for.
    peek: bool,
    /// It was by a command, which may show a menu there. Once the agent goes on it is of no more use.
    peek_once: bool,
    /// It was on screen when the chat was last drawn.
    peeked: bool,
    /// The message being typed for the agent is a command.
    command: bool,
    /// To do once the chat is drawn, which has the window: give the keyboard to the terminal's piece, and put back a
    /// message that couldn't be sent.
    to_piece: bool,
    back: Option<String>,
    problem: Option<SharedString>,
    /// Something may have been added since the last look.
    due: bool,
    looking: Option<Task<()>>,
    /// Moves the dots that say the agent is working, while they are on screen.
    beating: Option<Task<()>>,
    beat: usize,
    _input: Subscription,
}

impl Focusable for ChatView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.focus_handle(cx)
    }
}

impl ChatView {
    pub fn new(agent: Agent, terminal: WeakEntity<TerminalView>, draft: Draft, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hint = format!("Message {}, or / for its commands", agent.name());
        let input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 10).submit_on_enter(true).placeholder(hint));
        input.update(cx, |input, cx| input.set_value(draft.text, window, cx));
        let _input = cx.subscribe_in(&input, window, |this, _, e: &InputEvent, window, cx| match e {
            InputEvent::PressEnter { shift: false, .. } => this.send(window, cx),
            InputEvent::Change => {
                this.problem = None;
                this.wrote(cx);
            }
            _ => {}
        });
        ChatView {
            agent,
            terminal,
            input,
            page: cx.focus_handle(),
            list: ListState::new(0, ListAlignment::Bottom, AHEAD),
            rows: vec![],
            begun: vec![],
            model: None,
            picker: Picker::new(agent),
            near: HashMap::new(),
            drawn: vec![],
            files: vec![],
            show_files: false,
            id: None,
            read: None,
            cut: false,
            looked: false,
            asks: false,
            open: false,
            pictures: draft.pictures,
            sent: vec![],
            peek: false,
            peek_once: false,
            peeked: false,
            command: false,
            to_piece: false,
            back: None,
            problem: None,
            due: false,
            looking: None,
            beating: None,
            beat: 0,
            _input,
        }
    }

    pub fn draft(&self, cx: &App) -> Draft {
        Draft { text: self.back.clone().unwrap_or_else(|| self.input.read(cx).value().to_string()), pictures: self.pictures }
    }

    /// Whether what is typed goes to the field or the conversation. The terminal's piece is the terminal's own.
    pub fn has_keyboard(&self, window: &Window, cx: &App) -> bool {
        self.input.focus_handle(cx).is_focused(window) || self.page.is_focused(window)
    }

    // ---------- following the conversation ----------

    /// Look for what is new, now and until the terminal has been quiet for a moment: the agent may save a reply just after
    /// it has drawn it.
    pub fn look(&mut self, cx: &mut Context<Self>) {
        self.due = true;
        if self.looking.is_some() {
            return;
        }
        self.looking = Some(cx.spawn(async move |this, cx| {
            let (mut quiet, mut busy, mut looked) = (0, false, Looked::default());
            while quiet < 3 {
                let Ok(Some((seen, working, id, read))) = this.update(cx, |this, cx| {
                    quiet = if std::mem::take(&mut this.due) { 0 } else { quiet + 1 };
                    let terminal = this.terminal.upgrade()?;
                    let terminal = terminal.read(cx);
                    Some((terminal.seen(), terminal.status == Status::Working, this.id.clone(), this.read.clone()))
                }) else {
                    break;
                };
                let background = cx.background_spawn(async move {
                    let running = find::running(&seen.pids).map(|running| running.conversation(&seen.screen, id.as_deref(), &mut looked));
                    let found = running.map(|running| {
                        // Another file is read from its own start.
                        let at = read.filter(|(file, _)| running.file.as_ref() == Some(file)).map(|(_, at)| at);
                        let batch = running.file.as_ref().filter(|file| has_grown(file, at)).and_then(|file| read_apart(running.agent, file, at));
                        (running, batch)
                    });
                    (found, looked)
                });
                let found;
                (found, looked) = background.await;
                busy = working || found.as_ref().is_some_and(|(running, _)| running.busy || running.waiting);
                if this.update(cx, |this, cx| this.found(found, cx)).is_err() {
                    break;
                }
                cx.background_executor().timer(EVERY).await;
            }
            let _ = this.update(cx, |this, cx| {
                this.looking = None;
                // Printed while the last of it was being read.
                if this.due {
                    this.look(cx);
                } else if !busy {
                    this.settle(cx);
                }
            });
        }));
    }

    /// The agent is at rest, so nothing it was sent is still to come: a menu's command isn't saved, and a message still in
    /// its prompt wasn't taken.
    fn settle(&mut self, cx: &mut Context<Self>) {
        let (saying, held) = self.terminal.upgrade().map_or((false, false), |t| (t.read(cx).is_saying(), t.read(cx).holds_message()));
        if saying || self.sent.is_empty() {
            return;
        }
        let last = self.sent.pop().filter(|_| held);
        self.sent.clear();
        if let Some(text) = last {
            self.give_back(text, format!("{} didn't take this message. Send it again.", self.agent.name()), cx);
        }
        cx.notify();
    }

    fn give_back(&mut self, text: String, why: String, cx: &mut Context<Self>) {
        // Unless something else has been written since.
        if self.input.read(cx).value().trim().is_empty() {
            self.back = Some(text);
        }
        self.problem = Some(why.into());
    }

    fn found(&mut self, found: Option<(find::Running, Option<Batch>)>, cx: &mut Context<Self>) {
        let first = !std::mem::replace(&mut self.looked, true);
        let Some((running, batch)) = found else {
            if first {
                cx.notify();
            }
            return;
        };
        let open = self.terminal.upgrade().is_some_and(|terminal| terminal.read(cx).prompt_is_open(&running));
        let mut changed = first || self.asks != running.waiting || self.open != open;
        self.open = open;
        // Answered, or its menu closed: neither that nor what was said about it is of use any more.
        if std::mem::replace(&mut self.asks, running.waiting) && !running.waiting {
            self.end_command();
            // Not another reason, which may have come since.
            let asking = asking(self.agent);
            self.problem.take_if(|why| why.as_ref() == asking);
        }
        if self.id.as_ref() != Some(&running.id) {
            let before = self.id.replace(running.id);
            self.read = None;
            // The first message makes the conversation: it isn't one of another.
            if before.is_none_or(|id| !id.is_empty()) {
                self.sent.clear();
                self.end_command();
            }
            self.clear();
            changed = true;
        }
        if let Some(batch) = batch {
            if batch.afresh {
                self.clear();
                self.cut = batch.cut;
            }
            self.read = running.file.map(|file| (file, batch.at));
            changed |= !batch.items.is_empty();
            self.add(batch.items);
        }
        if changed {
            cx.notify();
        }
    }

    fn clear(&mut self) {
        self.rows.clear();
        self.begun.clear();
        self.near.clear();
        self.drawn.clear();
        self.files.clear();
        self.list.reset(0);
        self.cut = false;
    }

    fn add(&mut self, items: Vec<Item>) {
        for item in &items {
            if let Item::Prompt { text, .. } = item
                && let Some(ix) = self.sent.iter().position(|sent| same(sent, text))
            {
                self.sent.remove(ix);
            }
            if let Item::Model(name) = item {
                self.model = Some(name.clone());
            }
        }
        if items.iter().any(|item| matches!(item, Item::Reply { .. } | Item::Step(_) | Item::Note(_))) {
            self.end_command();
        }
        rows::begin(&mut self.begun, &items);
        let before = self.rows.len();
        let (from, gone) = rows::add(&mut self.rows, items);
        let near = std::mem::take(&mut self.near).into_iter();
        self.near = near.filter_map(|(ix, states)| Some((ix.checked_sub(gone)?, states))).filter(|(ix, _)| *ix < from).collect();
        // The rows left of those before, and of them the ones that are as they were.
        let left = before.saturating_sub(gone);
        let kept = from.min(left);
        self.list.splice(0..before - left, 0);
        self.list.splice(kept..left, self.rows.len().saturating_sub(kept));
        self.files = rows::changed(&self.rows);
    }

    /// The agent goes on, so what a command showed on the terminal's piece is over.
    fn end_command(&mut self) {
        if std::mem::take(&mut self.peek_once) {
            self.peek = false;
        }
    }

    // ---------- what the user does ----------

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pick(window, cx) {
            return;
        }
        let text = self.input.read(cx).value().trim().to_string();
        if text.is_empty() && self.pictures == 0 {
            // With nothing to send, Return goes to what the agent asks.
            self.to_piece = self.shows_terminal(self.status(cx));
            return cx.notify();
        }
        let command = text.starts_with('/');
        if self.say(text, command, cx) {
            self.input.update(cx, |input, cx| input.set_value("", window, cx));
            self.wrote(cx);
        }
    }

    /// Have the agent told this. `command` when it may show a menu of its own for it. Whether that goes well, `said` is told.
    fn say(&mut self, text: String, command: bool, cx: &mut Context<Self>) -> bool {
        let said = self.terminal.update(cx, |terminal, cx| terminal.say(&text, cx)).unwrap_or_else(|_| Err("This terminal is closed.".into()));
        let sent = said.is_ok();
        self.problem = said.err().map(SharedString::from);
        if sent {
            self.command = command;
            self.sent.push(text);
            self.pictures = 0;
            self.list.scroll_to_end();
        }
        cx.notify();
        sent
    }

    /// How sending the last message went.
    pub fn said(&mut self, outcome: Result<(), String>, cx: &mut Context<Self>) {
        match outcome {
            // Many commands answer with a menu, which is only on the terminal's screen.
            Ok(()) if self.command => {
                self.peek_once |= !self.peek;
                (self.peek, self.to_piece) = (true, true);
            }
            Ok(()) => {}
            Err(why) => {
                if let Some(text) = self.sent.pop() {
                    self.give_back(text, why, cx);
                }
            }
        }
        self.look(cx);
        cx.notify();
    }

    /// ⌘V with something other than text. True when that is dealt with here.
    fn paste(&mut self, item: &ClipboardItem, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let files = item.entries().iter().find_map(|e| if let ClipboardEntry::ExternalPaths(files) = e { Some(files.paths().to_vec()) } else { None });
        if let Some(files) = files {
            self.drop_paths(&files, window, cx);
            return true;
        }
        let picture = item.text().is_none() && item.entries().iter().any(|e| matches!(e, ClipboardEntry::Image(_)));
        if picture {
            let pasted = self.terminal.update(cx, |terminal, _| terminal.paste_picture()).unwrap_or_else(|_| Err("This terminal is closed.".into()));
            match pasted {
                Ok(()) => self.pictures += 1,
                Err(why) => self.problem = Some(why.into()),
            }
            cx.notify();
        }
        picture
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        let _ = self.terminal.update(cx, |terminal, _| terminal.stop_agent());
    }

    /// Files dropped on the chat: their paths, after what is written.
    fn drop_paths(&mut self, dropped: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        let written = self.input.read(cx).value().to_string();
        let space = if written.is_empty() || written.ends_with(char::is_whitespace) { "" } else { " " };
        let text = format!("{written}{space}{}", paths::drop_text(dropped, cfg!(windows)));
        self.input.update(cx, |input, cx| input.set_value(text, window, cx));
        window.focus(&self.input.focus_handle(cx), cx);
    }

    fn copy(&mut self, _: &Copy, window: &mut Window, cx: &mut Context<Self>) {
        let text = TextSelection::selected_text(window, cx);
        if !text.trim().is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(text.trim().to_string()));
        }
    }

    fn tell(&self, event: TerminalEvent, cx: &mut Context<Self>) {
        let _ = self.terminal.update(cx, |_, cx| cx.emit(event));
    }

    fn follow(&mut self, url: &str, cx: &mut Context<Self>) {
        let folder = self.folder(cx);
        let (path, line) = file_link(url);
        match markdown::target(&folder, &path) {
            Target::Web => cx.open_url(url),
            Target::File(path) if path.is_file() => self.tell(TerminalEvent::OpenFile { path, line, column: None }, cx),
            Target::File(path) => self.tell(TerminalEvent::Notice(format!("There is no file {}.", rows::short(&path, &folder))), cx),
            Target::Heading(_) | Target::Nothing => {}
        }
    }

    /// The folder of the terminal, which the agent's paths are shown from.
    fn folder(&self, cx: &App) -> PathBuf {
        self.terminal.upgrade().map(|t| t.read(cx).info.cwd.clone()).unwrap_or_default()
    }

    // ---------- drawing ----------

    fn status(&self, cx: &App) -> Status {
        let status = self.terminal.upgrade().map_or(Status::Idle, |t| t.read(cx).status);
        match status {
            _ if self.asks => Status::Waiting,
            Status::Waiting if self.open => Status::Idle,
            status => status,
        }
    }

    /// Whether a piece of the terminal is shown, while its program reports `status`.
    pub fn shows_terminal(&self, status: Status) -> bool {
        self.peek || self.asks || status == Status::Waiting && !self.open
    }

    fn row(&mut self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        self.drawn.push(ix);
        let Some(row) = self.rows.get(ix) else { return div().into_any_element() };
        let row = match row {
            Row::Prompt { text, pictures, open, .. } => self.prompt(ix, text, *pictures, *open, cx),
            Row::Reply { text, blocks } => {
                let (text, blocks) = (text.clone(), blocks.clone());
                self.reply(ix, text, blocks, cx)
            }
            Row::Steps { steps, open } => self.steps(ix, steps, *open, cx),
            Row::Files { files, open } => self.turn_files(ix, files, *open, cx),
            Row::Note(text) => note(text.clone()),
        };
        div().pt(px(if ix == 0 { 18. } else { 14. })).child(row).into_any_element()
    }

    /// What the user said, at the right.
    fn prompt(&self, ix: usize, text: &str, pictures: usize, open: bool, cx: &mut Context<Self>) -> AnyElement {
        let cut = if open { None } else { cut(text) };
        let long = open || cut.is_some();
        let whole = text.to_string();
        let more = div()
            .id(("chat-more", ix))
            .text_size(px(12.))
            .text_color(c(theme::MUTED))
            .hover(|s| s.text_color(c(theme::TEXT)))
            .child(if open { "Show less" } else { "Show all" })
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(Row::Prompt { open, .. }) = this.rows.get_mut(ix) {
                    *open = !*open;
                    this.list.splice(ix..ix + 1, 1);
                    cx.notify();
                }
            }));
        let bubble = bubble().child(cut.unwrap_or_else(|| whole.clone())).when(long, |d| d.child(more)).when(pictures > 0, |d| {
            d.child(div().text_size(px(12.)).text_color(c(theme::MUTED)).child(if pictures == 1 { "1 picture".into() } else { format!("{pictures} pictures") }))
        });
        let group = SharedString::from(format!("chat-prompt-{ix}"));
        let copy = div().invisible().group_hover(group.clone(), |s| s.visible()).child(copy_button(("chat-copy", ix), "Copy message", whole));
        div().group(group).w_full().flex().justify_end().items_end().gap(px(4.)).child(copy).child(bubble).into_any_element()
    }

    /// What the agent said, formatted, at the left.
    fn reply(&mut self, ix: usize, text: String, blocks: Option<Vec<markdown::Block>>, cx: &mut Context<Self>) -> AnyElement {
        let body = match blocks {
            Some(blocks) => {
                let states = self.near.entry(ix).or_insert_with(|| blocks.iter().map(|b| cx.new(|cx| TextViewState::markdown(&b.source, cx))).collect());
                let states = states.clone();
                let this = cx.weak_entity();
                let views = blocks.into_iter().zip(states).enumerate().map(move |(n, (block, state))| {
                    let this = this.clone();
                    let view = TextView::new(&state)
                        // Nothing is fetched or loaded for a reply: its other pictures are their descriptions already.
                        .image_source(|_| ImageSource::from(|_: &mut Window, _: &mut App| Some(Err(ImageCacheError::Asset("not drawn".into())))))
                        .code_block_actions(|code, _, _| copy_button("chat-copy-code", "Copy code", code.code().to_string()))
                        .on_link_click(move |url, event, _, cx| {
                            if !event.is_right_click() {
                                let _ = this.update(cx, |this, cx| this.follow(url, cx));
                            }
                        });
                    div().when(n > 0, |d| d.pt(px(block.above))).child(view)
                });
                div().children(views)
            }
            // The Markdown parser can't take it.
            None => div().child(text.clone()),
        };
        let copy = div().flex().pt(px(4.)).child(copy_button(("chat-copy", ix), "Copy reply", text));
        div().w_full().min_w_0().line_height(relative(1.55)).child(body).child(copy).into_any_element()
    }

    fn steps(&self, ix: usize, steps: &[Done], open: bool, cx: &mut Context<Self>) -> AnyElement {
        let shown: Vec<(usize, &Done)> = rows::shown(steps, open).collect();
        let hidden = steps.len() - shown.len();
        let folder = self.folder(cx);
        let toggle = (hidden > 0 || (open && steps.len() > 3)).then(|| {
            step_row(("chat-steps", ix))
                .child(ui::icon(if open { "icons/chevron-down.svg" } else { "icons/chevron-right.svg" }, 13.))
                .child(if open { "Fewer steps".to_string() } else { format!("{hidden} more {}", if hidden == 1 { "step" } else { "steps" }) })
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(Row::Steps { open, .. }) = this.rows.get_mut(ix) {
                        *open = !*open;
                        this.list.splice(ix..ix + 1, 1);
                        cx.notify();
                    }
                }))
        });
        let live = rows::live(&self.rows).filter(|_| self.status(cx) == Status::Working).map(|(_, done)| done.step.id.clone());
        let rows = shown.into_iter().map(|(n, done)| self.step((ix, n), done, open, live.as_ref() == Some(&done.step.id), &folder, cx));
        div().w_full().flex().flex_col().gap(px(1.)).pl(px(10.)).border_l_2().border_color(c(theme::LINE)).children(toggle).children(rows).into_any_element()
    }

    fn step(&self, (ix, n): (usize, usize), done: &Done, open: bool, live: bool, folder: &Path, cx: &mut Context<Self>) -> AnyElement {
        let step = &done.step;
        let what = step.file.as_ref().map_or_else(|| step.what.clone(), |file| rows::short(file, folder));
        // An edit of the one file it names, or how many files a command changed.
        let edit = done.edits.first().filter(|_| step.file.is_some());
        let many = if edit.is_none() { done.edits.len() } else { 0 };
        let row = step_row(SharedString::from(format!("chat-step-{ix}-{n}")))
            .child(div().flex_none().child(if live { step.now.clone() } else { step.verb.clone() }))
            .child(div().min_w_0().truncate().text_color(c(theme::TEXT_SOFT)).child(what))
            .children(edit.and_then(|edit| edit.line).map(|line| div().flex_none().child(format!("line {line}"))))
            .children(edit.and_then(|edit| edit.lines).map(counts))
            .when(many > 0, |d| d.child(div().flex_none().child(files_changed(many))))
            .when(done.went == Went::Wrong, |d| d.child(div().flex_none().text_color(c(theme::RED)).child("failed")));
        let row = match (&step.file, edit) {
            (Some(path), Some(edit)) => {
                let (path, line) = (path.clone(), edit.line.unwrap_or(1));
                let tip = format!("Show what changed in {}", paths::file_name(&path));
                row.tooltip(ui::tooltip(tip)).on_click(cx.listener(move |this, _, _, cx| this.tell(TerminalEvent::OpenChange { path: path.clone(), line }, cx)))
            }
            (Some(path), None) => {
                let path = path.clone();
                row.on_click(cx.listener(move |this, _, _, cx| this.tell(TerminalEvent::OpenFile { path: path.clone(), line: None, column: None }, cx)))
            }
            _ => row,
        };
        let family = cx.global::<Settings>().mono_family.clone();
        let detail = step.detail.clone().filter(|_| open).map(|detail| {
            div()
                .flex()
                .items_start()
                .gap(px(4.))
                .my(px(3.))
                .px(px(10.))
                .py(px(6.))
                .rounded(px(6.))
                .bg(c(theme::RAIL))
                .child(div().flex_1().min_w_0().font_family(family).text_size(px(12.)).text_color(c(theme::TEXT_SOFT)).child(detail.clone()))
                .child(copy_button(SharedString::from(format!("chat-copy-step-{ix}-{n}")), "Copy command", detail))
        });
        div().w_full().min_w_0().child(row).children(detail).into_any_element()
    }

    /// The files changed in a turn, at its end.
    fn turn_files(&self, ix: usize, files: &[Changed], open: bool, cx: &mut Context<Self>) -> AnyElement {
        let folder = self.folder(cx);
        let hidden = files.len().saturating_sub(if open { ALL_FILES } else { FILES });
        let head = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .h(px(34.))
            .px(px(12.))
            .bg(c(theme::RAIL))
            .text_size(px(13.))
            .child(div().font_weight(FontWeight::SEMIBOLD).text_color(c(theme::TEXT_STRONG)).child(files_changed(files.len())))
            .children(rows::total(files).map(counts));
        let rows = files[..files.len() - hidden].iter().enumerate().map(|(n, file)| self.file(format!("chat-file-{ix}-{n}"), file, &folder, cx));
        let rows: Vec<AnyElement> = rows.collect();
        let more = (files.len() > FILES).then(|| {
            step_row(("chat-files-more", ix)).child(if open { "Show fewer".to_string() } else { format!("Show {hidden} more") }).on_click(cx.listener(
                move |this, _, _, cx| {
                    if let Some(Row::Files { open, .. }) = this.rows.get_mut(ix) {
                        *open = !*open;
                        this.list.splice(ix..ix + 1, 1);
                        cx.notify();
                    }
                },
            ))
        });
        let left_out = (open && hidden > 0).then(|| note(format!("{hidden} more aren't listed here. The Git panel has them.")));
        let rows = div().flex().flex_col().p(px(6.)).children(rows).children(left_out).children(more);
        let card = div().w_full().min_w_0().rounded(px(10.)).overflow_hidden().border_1().border_color(c(theme::LINE_STRONG)).bg(c(theme::SURFACE));
        card.child(head).child(rows).into_any_element()
    }

    /// One changed file: its name, where it is, and where it changed. A click shows what changed.
    fn file(&self, id: String, file: &Changed, folder: &Path, cx: &mut Context<Self>) -> AnyElement {
        let (icon, color) = match file.kind {
            Kind::Changed => ("icons/file-pen-line.svg", theme::AMBER),
            Kind::Created => ("icons/file-plus.svg", theme::GREEN),
            Kind::Deleted => ("icons/file.svg", theme::RED),
        };
        let at = match file.kind {
            Kind::Changed => file.line.map(|line| format!("line {line}")),
            Kind::Created => Some("new".into()),
            Kind::Deleted => Some("deleted".into()),
        };
        let name = paths::file_name(&file.path);
        let place = file.path.parent().filter(|parent| *parent != folder).map(|parent| rows::short(parent, folder));
        let (path, line) = (file.path.clone(), file.line.unwrap_or(1));
        step_row(SharedString::from(id))
            .h(px(28.))
            .gap(px(8.))
            .text_size(px(13.))
            .tooltip(ui::tooltip(format!("Show what changed in {name}")))
            .child(ui::icon(icon, 14.).flex_none().text_color(c(color)))
            .child(div().flex_none().max_w(relative(0.6)).truncate().text_color(c(theme::TEXT)).child(name))
            .child(div().flex_1().min_w_0().truncate().text_size(px(12.)).children(place))
            .children(at.map(|at| div().flex_none().text_size(px(12.)).child(at)))
            .children(file.lines.map(counts))
            .on_click(cx.listener(move |this, _, _, cx| this.tell(TerminalEvent::OpenChange { path: path.clone(), line }, cx)))
            .into_any_element()
    }

    /// The files changed in all of the conversation, above the field: how many, and each when they are asked for. Not
    /// while the conversation ends with just these.
    fn all_files(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.files.is_empty() || !rows::more_than_last(&self.rows) {
            return None;
        }
        let head = step_row("chat-files")
            .h(px(30.))
            .text_color(c(theme::TEXT))
            .child(ui::icon(if self.show_files { "icons/chevron-down.svg" } else { "icons/chevron-right.svg" }, 13.))
            .child(format!("{} in this conversation", files_changed(self.files.len())))
            .children(rows::total(&self.files).map(counts))
            .on_click(cx.listener(|this, _, _, cx| {
                this.show_files = !this.show_files;
                cx.notify();
            }));
        let folder = self.folder(cx);
        let rows = self.files.iter().enumerate().take(if self.show_files { ALL_FILES } else { 0 });
        let rows: Vec<AnyElement> = rows.map(|(n, file)| self.file(format!("chat-file-{n}"), file, &folder, cx)).collect();
        let list = div().id("chat-file-list").max_h(px(180.)).overflow_y_scroll().children(rows);
        Some(div().pb(px(6.)).child(head).child(list).into_any_element())
    }

    /// That the agent is working, and at what, under the last that was said. Something always moves there while it does.
    fn working(&self, status: Status, cx: &App) -> Option<(String, Option<String>)> {
        match status {
            Status::Working => {
                let folder = self.folder(cx);
                let step = self.begun.last().or_else(|| Some(&rows::live(&self.rows)?.1.step));
                Some((format!("{} is working", self.agent.name()), step.map(|step| rows::doing(step, &folder))))
            }
            Status::Waiting => None,
            _ => (!self.sent.is_empty()).then(|| ("Sending".into(), None)),
        }
    }

    fn working_line(&mut self, status: Status, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (said, at) = self.working(status, cx)?;
        self.move_on(cx);
        let dots = (0..3).map(|n| div().size(px(6.)).rounded_full().bg(ca(theme::AMBER, if self.beat % 3 == n { 1. } else { 0.3 })));
        let worked = self.terminal.upgrade().and_then(|t| t.read(cx).worked()).filter(|_| status == Status::Working);
        let line = div()
            .id("chat-working")
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(2.))
            .pb(px(12.))
            .text_size(px(13.5))
            .child(div().flex().flex_none().gap(px(4.)).children(dots))
            .child(div().flex_none().font_weight(FontWeight::MEDIUM).text_color(c(theme::TEXT)).child(said))
            .children(at.map(|at| div().min_w_0().truncate().text_color(c(theme::MUTED)).child(at)))
            .children(worked.map(|worked| div().flex_none().text_size(px(12.)).text_color(c(theme::MUTED)).child(rows::took(worked.as_secs()))));
        Some(line.into_any_element())
    }

    /// Goes on by itself for as long as there is something to say and the chat is on screen. Drawing it again starts it
    /// again.
    fn move_on(&mut self, cx: &mut Context<Self>) {
        if self.beating.is_some() {
            return;
        }
        self.beating = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(BEAT).await;
                let on = this.update(cx, |this, cx| {
                    let seen = this.terminal.upgrade().is_some_and(|t| t.read(cx).is_visible());
                    let on = seen && this.working(this.status(cx), cx).is_some();
                    if on {
                        this.beat += 1;
                    } else {
                        this.beating = None;
                    }
                    cx.notify();
                    on
                });
                if !on.unwrap_or(false) {
                    break;
                }
            }
        }));
    }

    /// The end of the terminal's screen, to answer in what the agent asks there.
    fn piece(&self, asked: bool, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (screen, height) = self.terminal.update(cx, |terminal, cx| terminal.piece(window, cx)).ok()?;
        let here = self.terminal.upgrade().is_some_and(|t| t.read(cx).screen_focus().is_focused(window));
        let title = match (asked, here) {
            (true, true) => " is asking. Answer with the arrow keys and Return.",
            (true, false) => " is asking. Click here to answer, or press Return in the empty field below.",
            (false, _) => "'s terminal",
        };
        let title = format!("{}{title}", self.agent.name());
        let hide = ui::small_button("chat-piece-hide", "Hide").on_click(cx.listener(|this, _, window, cx| {
            (this.peek, this.peek_once) = (false, false);
            window.focus(&this.input.focus_handle(cx), cx);
            cx.notify();
        }));
        let head = div().flex().flex_none().items_center().justify_between().h(px(HEAD)).px(px(12.)).bg(c(theme::RAIL)).text_size(px(12.5));
        let head = head.child(title).when(!asked, |d| d.child(hide));
        let head = head.id("chat-piece-head").on_click(cx.listener(|this, _, _, cx| {
            this.to_piece = true;
            cx.notify();
        }));
        let edge = if asked { theme::ORANGE } else { theme::LINE };
        Some(
            div()
                .flex()
                .flex_col()
                .flex_none()
                .h(height + px(HEAD))
                .max_h(relative(PIECE))
                .border_t_1()
                .border_color(c(edge))
                .child(head)
                .child(div().flex_1().min_h_0().child(screen))
                .into_any_element(),
        )
    }

    /// The field to write in, with what there is to know for that under it.
    fn composer(&self, status: Status, cx: &mut Context<Self>) -> AnyElement {
        let asked = self.shows_terminal(status) && !self.peek || status == Status::Waiting;
        let working = status == Status::Working;
        let doing: SharedString = match status {
            _ if self.problem.is_some() => self.problem.clone().unwrap_or_default(),
            _ if asked => "Waiting for your answer".into(),
            _ if self.pictures > 0 => match self.pictures {
                1 => "1 picture goes with the next message".into(),
                n => format!("{n} pictures go with the next message").into(),
            },
            _ => self.command_hint(cx).map_or(system::SENDS.into(), SharedString::from),
        };
        let doing = div().flex_1().min_w_0().truncate().text_color(c(if self.problem.is_some() { theme::RED } else { theme::MUTED })).child(doing);
        let peek = (!asked && !self.peek).then(|| {
            ui::small_button("chat-peek", "Show terminal").tooltip(ui::tooltip(format!("Show the end of {}'s terminal here", self.agent.name()))).on_click(
                cx.listener(|this, _, _, cx| {
                    this.peek = true;
                    // Someone in the middle of a message goes on with it.
                    this.to_piece = this.input.read(cx).value().is_empty();
                    cx.notify();
                }),
            )
        });
        let stop = working.then(|| {
            ui::small_button("chat-stop", "Stop")
                .tooltip(ui::tooltip(format!("Stop {}, as Escape does", self.agent.name())))
                .on_click(cx.listener(|this, _, _, cx| this.stop(cx)))
        });
        let send = ui::small_button("chat-send", "Send")
            .bg(c(theme::AMBER))
            .text_color(c(theme::ON_AMBER))
            .on_click(cx.listener(|this, _, window, cx| this.send(window, cx)));
        let pasting = cx.weak_entity();
        let field = div().rounded(px(10.)).border_1().border_color(c(theme::LINE_STRONG)).bg(c(theme::SURFACE)).px(px(4.)).pt(px(4.)).pb(px(6.));
        let foot = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(8.))
            .text_size(px(12.))
            // That it works is said above, where the conversation goes on.
            .children(ui::status_dots(crate::terminal::status::Tally::of([status].into_iter().filter(|_| !working))));
        let field = field
            .child(
                Textarea::new(&self.input)
                    .appearance(false)
                    .bordered(false)
                    .on_paste(move |item, window, cx| pasting.update(cx, |this, cx| this.paste(item, window, cx)).unwrap_or(false)),
            )
            .child(foot.child(self.model_button(cx)).child(doing).children(peek).children(stop).child(send));
        // The field would move its own cursor with these.
        let key = |key: MenuKey, cx: &mut Context<Self>| {
            let this = cx.weak_entity();
            move |window: &mut Window, cx: &mut App| {
                if this.update(cx, |this, cx| this.menu_key(key, window, cx)).unwrap_or(false) {
                    cx.stop_propagation();
                }
            }
        };
        let (up, down) = (key(MenuKey::Up, cx), key(MenuKey::Down, cx));
        let (complete, close) = (key(MenuKey::Complete, cx), key(MenuKey::Close, cx));
        div()
            .relative()
            .capture_action(move |_: &MoveUp, window, cx| up(window, cx))
            .capture_action(move |_: &MoveDown, window, cx| down(window, cx))
            .capture_action(move |_: &IndentInline, window, cx| complete(window, cx))
            .capture_action(move |_: &Escape, window, cx| close(window, cx))
            .children(self.menu_above(cx))
            .child(field)
            .into_any_element()
    }

    /// Free the Markdown of rows far from those drawn last. (The list doesn't say where it is while it is at its end.)
    fn keep_near(&mut self) {
        let drawn = std::mem::take(&mut self.drawn);
        if let (Some(first), Some(last)) = (drawn.iter().min(), drawn.iter().max()) {
            let keep = first.saturating_sub(KEPT)..=last + KEPT;
            self.near.retain(|ix, _| keep.contains(ix));
        }
    }

    /// What a test checks.
    pub fn test_state(&self, cx: &App) -> serde_json::Value {
        let told = |f: &Changed| {
            let lines = f.lines.map(|(added, removed)| format!(" +{added} -{removed}")).unwrap_or_default();
            format!("{}:{}{lines} {:?}", f.path.display(), f.line.unwrap_or(0), f.kind)
        };
        let rows: Vec<serde_json::Value> = self
            .rows
            .iter()
            .map(|row| match row {
                Row::Prompt { text, pictures, .. } => serde_json::json!({"prompt": text, "pictures": pictures}),
                Row::Reply { text, blocks } => serde_json::json!({"reply": text, "blocks": blocks.as_ref().map(Vec::len)}),
                Row::Steps { steps, open } => {
                    let steps: Vec<String> = steps
                        .iter()
                        .map(|d| match d.went {
                            Went::On => format!("{} {} …", d.step.verb, d.step.what),
                            Went::Wrong => format!("{} {} failed", d.step.verb, d.step.what),
                            Went::Well => format!("{} {}", d.step.verb, d.step.what),
                        })
                        .collect();
                    serde_json::json!({"steps": steps, "open": open})
                }
                Row::Files { files, open } => serde_json::json!({"files": files.iter().map(told).collect::<Vec<_>>(), "open": open}),
                Row::Note(text) => serde_json::json!({"note": text}),
            })
            .collect();
        serde_json::json!({
            "rows": rows, "near": self.near.len(), "drawn": self.drawn.len(),
            "files": self.files.iter().map(told).collect::<Vec<_>>(), "allFiles": !self.files.is_empty() && rows::more_than_last(&self.rows),
            "working": self.working(self.status(cx), cx).map(|(said, at)| at.map_or(said.clone(), |at| format!("{said}: {at}"))), "beat": self.beat, "beating": self.beating.is_some(),
            "status": format!("{:?}", self.status(cx)), "terminal": self.shows_terminal(self.status(cx)), "sent": self.sent, "cut": self.cut,
            "menu": self.menu_state(cx), "model": self.model,
            "problem": self.problem, "draft": self.back, "written": self.input.read(cx).value().to_string(), "looking": self.looking.is_some(), "conversation": self.id,
        })
    }

    /// What a test does: text fields don't get the keys it sends.
    pub fn test_op(&mut self, req: &serde_json::Value, window: &mut Window, cx: &mut Context<Self>) {
        let value = req["value"].as_str().unwrap_or("").to_string();
        match req["op"].as_str().unwrap_or("") {
            "write" => {
                self.input.update(cx, |input, cx| input.set_value(value, window, cx));
                self.wrote(cx);
            }
            "models" => self.show_models(window, cx),
            "key" => {
                let key = match value.as_str() {
                    "up" => MenuKey::Up,
                    "down" => MenuKey::Down,
                    "tab" => MenuKey::Complete,
                    _ => MenuKey::Close,
                };
                self.menu_key(key, window, cx);
            }
            "send" => self.send(window, cx),
            "stop" => self.stop(cx),
            "follow" => self.follow(&value, cx),
            "files" => self.show_files = value != "off",
            "peek" => self.peek = value != "off",
            "open_change" => {
                if let Some(file) = self.files.get(req["index"].as_u64().unwrap_or(0) as usize) {
                    self.tell(TerminalEvent::OpenChange { path: file.path.clone(), line: file.line.unwrap_or(1) }, cx);
                }
            }
            _ => {}
        }
        cx.notify();
    }
}

impl Render for ChatView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let status = self.status(cx);
        let asked = status == Status::Waiting;
        let peeks = self.shows_terminal(status);
        if let Some(text) = self.back.take() {
            self.input.update(cx, |input, cx| input.set_value(text, window, cx));
        }
        // The keyboard never goes to what the agent asks by itself: someone writing would answer it with their Return. It
        // comes back to the field by itself once that is answered.
        let ended = std::mem::replace(&mut self.peeked, peeks) && !peeks;
        let to_piece = std::mem::take(&mut self.to_piece) && peeks && self.input.read(cx).value().is_empty();
        if let Some(screen) = self.terminal.upgrade().filter(|_| ended || to_piece).map(|t| t.read(cx).screen_focus()) {
            if to_piece {
                window.focus(&screen, cx);
            } else if screen.is_focused(window) {
                window.focus(&self.input.focus_handle(cx), cx);
            }
        }
        if self.page.contains_focused(window, cx) && !self.page.is_focused(window) {
            window.focus(&self.page, cx);
        }
        self.keep_near();
        let empty = self.rows.is_empty() && self.sent.is_empty();
        let (this, list) = (cx.entity(), self.list.clone());
        let page = div()
            .flex_1()
            .min_h_0()
            .relative()
            .pb(px(10.))
            .track_focus(&self.page)
            // The component's name for text that can be copied: ⌘C is bound in it.
            .key_context("TextView")
            .on_action(cx.listener(Self::copy))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| this.close_models(cx)))
            .vertical_scrollbar(&self.list);
        let page = if empty {
            let text = if self.looked {
                format!("Nothing has been said yet. Ask {} something below.", self.agent.name())
            } else {
                "Reading the conversation…".into()
            };
            page.flex().items_center().justify_center().p(px(24.)).text_color(c(theme::MUTED)).child(text)
        } else {
            page.child(container_query(move |size, _, _| {
                gpui_kit::list(list, move |ix, _, cx| this.update(cx, |this, cx| this.row(ix, cx))).size_full().px(side(size.width))
            }))
        };
        let cut = self.cut.then(|| note("Earlier messages aren't shown here. The terminal has them.".into()).into_any_element());
        // What the agent hasn't taken up yet stays in sight, above the field.
        let sent = self.sent.iter().skip(self.sent.len().saturating_sub(SENT)).map(|text| {
            let text = cut_short(text);
            div()
                .flex()
                .justify_end()
                .items_center()
                .gap(px(8.))
                .pb(px(8.))
                .child(div().text_size(px(12.)).text_color(c(theme::MUTED)).child("Sent"))
                .child(bubble().opacity(0.6).child(text))
        });
        let sent: Vec<Div> = sent.collect();
        let working = self.working_line(status, cx);
        let files = self.all_files(cx);
        let composer = self.composer(status, cx);
        let foot = div().w_full().flex().justify_center().px(px(MARGIN)).pt(px(8.)).pb(px(12.));
        let foot = foot.child(div().w_full().max_w(px(COLUMN)).children(sent).children(working).children(files).child(composer));
        let piece = if peeks { self.piece(asked, window, cx) } else { None };
        div()
            .id("chat")
            .key_context("Chat")
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(c(theme::BG))
            .text_color(c(theme::TEXT))
            .text_size(px(14.))
            .on_drop(cx.listener(|this, p: &DraggedPath, window, cx| this.drop_paths(std::slice::from_ref(&p.0), window, cx)))
            .on_drop(cx.listener(|this, p: &ExternalPaths, window, cx| this.drop_paths(p.paths(), window, cx)))
            .children(cut)
            .child(page)
            .children(piece)
            .child(foot)
            .children(ui::drop_light(cx))
    }
}

fn side(width: Pixels) -> Pixels {
    ((width - px(COLUMN)) / 2.).max(px(MARGIN))
}

fn bubble() -> Div {
    div()
        .max_w(relative(0.8))
        .min_w_0()
        .px(px(14.))
        .py(px(9.))
        .rounded(px(14.))
        .bg(c(theme::RAISED))
        .text_color(c(theme::TEXT_STRONG))
        .line_height(relative(1.5))
}

fn note(text: String) -> AnyElement {
    div().w_full().flex().justify_center().py(px(4.)).text_size(px(12.)).text_color(c(theme::MUTED)).child(text).into_any_element()
}

fn step_row(id: impl Into<ElementId>) -> Stateful<Div> {
    div()
        .id(id)
        .w_full()
        .min_w_0()
        .flex()
        .items_center()
        .gap(px(6.))
        .h(px(24.))
        .px(px(6.))
        .rounded(px(5.))
        .text_size(px(12.5))
        .text_color(c(theme::MUTED))
        .hover(|s| s.bg(c(theme::HOVER)))
}

fn files_changed(count: usize) -> String {
    if count == 1 { "1 file changed".into() } else { format!("{count} files changed") }
}

fn counts((added, removed): (usize, usize)) -> Div {
    let count = |sign: &str, n: usize, color| (n > 0).then(|| div().text_color(c(color)).child(format!("{sign}{n}")));
    div().flex().flex_none().gap(px(5.)).children(count("+", added, theme::GREEN)).children(count("−", removed, theme::RED))
}

fn copy_button(id: impl Into<ElementId>, label: &'static str, text: String) -> Stateful<Div> {
    ui::icon_button(id, "icons/copy.svg", label).size(px(24.)).active(|s| s.bg(ca(theme::AMBER, 0.3))).on_click(move |_, _, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        cx.stop_propagation();
    })
}

/// The start of a text too long to show at once, or None for one that isn't.
fn cut(text: &str) -> Option<String> {
    let (lines, chars) = LONG;
    let by_lines = text.match_indices('\n').nth(lines - 1).map(|(at, _)| at);
    let by_chars = text.char_indices().nth(chars).map(|(at, _)| at);
    let at = by_lines.into_iter().chain(by_chars).min()?;
    Some(format!("{}…", text[..at].trim_end()))
}

fn cut_short(text: &str) -> String {
    let line = text.lines().next().unwrap_or_default();
    if line.len() == text.len() && line.chars().count() <= 200 { line.into() } else { format!("{}…", line.chars().take(200).collect::<String>().trim_end()) }
}

/// The file and line of a link as agents write them: `src/a.rs#L42`, `src/a.rs:42`.
fn file_link(url: &str) -> (String, Option<u32>) {
    if url.contains("://") {
        return (url.into(), None);
    }
    let number = |text: &str| text.split(|ch: char| !ch.is_ascii_digit()).next()?.parse::<u32>().ok().filter(|n| *n > 0);
    let by_heading = url.split_once("#L").and_then(|(path, line)| Some((path.to_string(), Some(number(line)?))));
    let by_colon = || url.split_once(':').and_then(|(path, line)| Some((path.to_string(), Some(number(line)?))));
    by_heading.or_else(by_colon).unwrap_or_else(|| (url.into(), None))
}

#[cfg(test)]
mod tests {
    use super::{cut, cut_short, file_link};

    #[test]
    fn links_to_lines_of_files() {
        let to = |path: &str, line| (path.to_string(), line);
        assert_eq!(file_link("src/a.rs#L42"), to("src/a.rs", Some(42)));
        assert_eq!(file_link("src/a.rs#L42-L51"), to("src/a.rs", Some(42)));
        assert_eq!(file_link("src/a.rs:7:3"), to("src/a.rs", Some(7)));
        assert_eq!(file_link("src/a.rs"), to("src/a.rs", None));
        assert_eq!(file_link("https://a.b:80/c#L3"), to("https://a.b:80/c#L3", None));
        assert_eq!(file_link("mailto:a@b.c"), to("mailto:a@b.c", None));
    }

    #[test]
    fn long_messages_are_cut() {
        assert_eq!(cut("short\ntext"), None);
        assert_eq!(cut(&"é".repeat(1_400)), None);
        assert_eq!(cut(&"é".repeat(1_401)), Some(format!("{}…", "é".repeat(1_400))));
        let lines: Vec<String> = (1..=20).map(|n| n.to_string()).collect();
        assert_eq!(cut(&lines.join("\n")).map(|t| t.lines().count()), Some(14));
        assert_eq!((cut_short("one"), cut_short("one\ntwo")), ("one".to_string(), "one…".to_string()));
    }
}
