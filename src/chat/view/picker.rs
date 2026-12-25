//! The menus above the chat's field: the agent's commands once a message starts with a slash, and what some of them take: a
//! model, a conversation to go back to, an effort. What is picked there is typed for the agent as its own command.

use std::rc::Rc;

use super::*;
use crate::chat::commands::{self, Offer, Wanted};
use crate::chat::past::Past;
use crate::store::{now_ms, time_ago};

/// How high an entry is, and how many show without scrolling.
const ROW: f32 = 30.;
const SHOWN: usize = 9;

pub struct Picker {
    offer: Offer,
    /// The agent was asked what it offers. The task is there until it answers.
    asked: bool,
    asking: Option<Task<()>>,
    /// The conversations to go back to. None until they were looked for, which is each time /resume is written.
    past: Option<Vec<Past>>,
    looking: Option<Task<()>>,
    /// The models are shown, by their button, whatever is written.
    models: bool,
    /// Closed with Escape, until something else is written.
    shut: bool,
    /// The entry Return takes.
    at: usize,
    scroll: UniformListScrollHandle,
}

impl Picker {
    pub fn new(agent: Agent) -> Self {
        let scroll = UniformListScrollHandle::new();
        Picker { offer: Offer::usual(agent), asked: false, asking: None, past: None, looking: None, models: false, shut: false, at: 0, scroll }
    }
}

struct Entry {
    label: String,
    /// What may follow a command.
    hint: String,
    about: String,
    /// It is what is chosen now.
    now: bool,
    does: Does,
}

enum Does {
    /// Goes on in the field, with this written.
    Write(String),
    /// Has the agent do this.
    Send(String),
}

impl ChatView {
    fn written(&self, cx: &App) -> String {
        self.input.read(cx).value().to_string()
    }

    fn menu(&self, cx: &App) -> Vec<Entry> {
        if self.picker.models {
            return self.models("");
        }
        if self.picker.shut {
            return vec![];
        }
        let offer = &self.picker.offer;
        match commands::wanted(&self.written(cx)) {
            None => vec![],
            Some(Wanted::Command(typed)) => {
                let entry = |command: &commands::Command| Entry {
                    label: format!("/{}", command.name),
                    hint: command.hint.clone(),
                    about: command.about.clone(),
                    now: false,
                    does: Does::Write(format!("/{} ", command.name)),
                };
                offer.fitting(typed).into_iter().map(entry).collect()
            }
            Some(Wanted::After("model", typed)) => self.models(typed),
            Some(Wanted::After("resume" | "continue", typed)) => self.conversations(typed),
            Some(Wanted::After(name, typed)) => self.choices(name, typed),
        }
    }

    fn models(&self, typed: &str) -> Vec<Entry> {
        let typed = typed.to_lowercase();
        let fits = |model: &&commands::Model| model.name.to_lowercase().contains(&typed) || model.value.contains(&typed);
        let entry = |model: &commands::Model| Entry {
            label: model.name.clone(),
            hint: String::new(),
            about: model.about.clone(),
            // The default is one of the others.
            now: self.model.as_ref() == Some(&model.is) && model.value != "default",
            does: Does::Send(format!("/model {}", model.value)),
        };
        // The rest of what Codex's own menu has; Claude Code has a command for it. Not once a model is being named, or
        // Return would leave that out while the models aren't known yet.
        let all = (self.agent == Agent::Codex && typed.is_empty()).then(|| Entry {
            label: "Choose how much it thinks in the terminal".into(),
            hint: String::new(),
            about: String::new(),
            now: false,
            does: Does::Send("/model".into()),
        });
        self.picker.offer.models.iter().filter(fits).map(entry).chain(all).collect()
    }

    fn conversations(&self, typed: &str) -> Vec<Entry> {
        let (typed, now) = (typed.to_lowercase(), now_ms());
        let past = self.picker.past.iter().flatten().filter(|past| past.title.to_lowercase().contains(&typed) || past.id == typed);
        let entry = |past: &Past| Entry {
            label: past.title.clone(),
            hint: String::new(),
            about: time_ago(past.at, now),
            now: false,
            does: Does::Send(format!("/resume {}", past.id)),
        };
        // An id written out may be of one that isn't listed, and is sent as it is.
        let id = typed.len() == 36 && typed.chars().all(|c| c.is_ascii_hexdigit() || c == '-');
        let all = (!id).then(|| Entry {
            label: "Show all in the terminal".into(),
            hint: String::new(),
            about: "Also those of other folders".into(),
            now: false,
            does: Does::Send("/resume".into()),
        });
        past.map(entry).chain(all).collect()
    }

    /// What can follow any other command, when the agent says which words can.
    fn choices(&self, name: &str, typed: &str) -> Vec<Entry> {
        let Some(command) = self.picker.offer.command(name) else { return vec![] };
        let entry = |label: String, about: &str, does| Entry { label, hint: String::new(), about: about.into(), now: false, does };
        let choices = commands::choices(&command.hint);
        let alone = (typed.is_empty() && !choices.is_empty() && command.hint.starts_with('['))
            .then(|| entry(format!("/{name}"), "With none of these", Does::Send(format!("/{name}"))));
        let choices = choices.into_iter().filter(|(word, _)| word.starts_with(&typed.to_lowercase()));
        let choice = |(word, whole): (String, bool)| {
            let does = if whole { Does::Send(format!("/{name} {word}")) } else { Does::Write(format!("/{name} {word} ")) };
            entry(word, "", does)
        };
        alone.into_iter().chain(choices.map(choice)).collect()
    }

    /// Whether a menu follows once this command is written.
    fn goes_on(&self, name: &str) -> bool {
        ["model", "resume", "continue"].contains(&name) || self.picker.offer.command(name).is_some_and(|command| !commands::choices(&command.hint).is_empty())
    }

    /// What the agent says may follow the command being written, while there is no menu for that.
    pub(super) fn command_hint(&self, cx: &App) -> Option<String> {
        let text = self.written(cx);
        let Some(Wanted::After(name, _)) = commands::wanted(&text) else { return None };
        let command = self.picker.offer.command(name).filter(|command| !command.hint.is_empty() && !self.goes_on(name))?;
        Some(format!("/{} {}", command.name, command.hint))
    }

    /// Something else is written in the field.
    pub(super) fn wrote(&mut self, cx: &mut Context<Self>) {
        (self.picker.at, self.picker.shut, self.picker.models) = (0, false, false);
        self.picker.scroll.scroll_to_item(0, ScrollStrategy::Top);
        let text = self.written(cx);
        let wanted = commands::wanted(&text);
        if wanted.is_some() {
            self.ask(cx);
        }
        if matches!(wanted, Some(Wanted::After("resume" | "continue", _))) {
            self.look_back(cx);
        } else {
            (self.picker.past, self.picker.looking) = (None, None);
        }
        cx.notify();
    }

    fn write(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| {
            let end = text.len();
            input.set_value(text, window, cx);
            input.set_selected_range(end..end, cx);
        });
        self.wrote(cx);
    }

    /// Ask the agent what it offers, once for as long as the chat is open: a plugin may come or go in between.
    fn ask(&mut self, cx: &mut Context<Self>) {
        let Some(terminal) = self.terminal.upgrade().filter(|_| !std::mem::replace(&mut self.picker.asked, true)) else { return };
        let pids = terminal.read(cx).agent_pids();
        self.picker.asking = Some(cx.spawn(async move |this, cx| {
            let asked = cx.background_spawn(async move { find::running(&pids)?.offer() });
            let offer = asked.await;
            let _ = this.update(cx, |this, cx| {
                this.picker.asking = None;
                if let Some(offer) = offer {
                    // The entry that was gone to stays the one Return takes.
                    let at = this.menu(cx).into_iter().nth(this.picker.at).filter(|_| this.picker.at > 0);
                    this.picker.offer = offer;
                    let entries = this.menu(cx);
                    let same = at.and_then(|at| entries.iter().position(|entry| entry.label == at.label));
                    this.picker.at = same.or_else(|| entries.iter().position(|entry| entry.now)).unwrap_or(0);
                }
                cx.notify();
            });
        }));
    }

    fn look_back(&mut self, cx: &mut Context<Self>) {
        let Some(terminal) = self.terminal.upgrade().filter(|_| self.picker.past.is_none() && self.picker.looking.is_none()) else { return };
        let (pids, now) = (terminal.read(cx).agent_pids(), self.id.clone().unwrap_or_default());
        self.picker.looking = Some(cx.spawn(async move |this, cx| {
            let found = cx.background_spawn(async move { Some(find::running(&pids)?.past(&now)) });
            let found = found.await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                (this.picker.past, this.picker.looking) = (Some(found), None);
                this.picker.at = 0;
                cx.notify();
            });
        }));
    }

    /// The models, by their button. A second click closes them.
    pub(super) fn show_models(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.picker.models = !self.picker.models;
        self.picker.at = self.models("").iter().position(|entry| entry.now).unwrap_or(0);
        self.picker.scroll.scroll_to_item(self.picker.at, ScrollStrategy::Center);
        self.ask(cx);
        window.focus(&self.input.focus_handle(cx), cx);
        cx.notify();
    }

    pub(super) fn close_models(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.picker.models) {
            cx.notify();
        }
    }

    /// Take the entry the menu is at, as Return does. False without a menu, and for a command that is written already and
    /// takes nothing from one: it is sent like any message.
    pub(super) fn pick(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(entry) = self.menu(cx).into_iter().nth(self.picker.at) else { return false };
        let text = self.written(cx);
        // By any of its names.
        let whole = |name: &str| self.picker.at == 0 && self.picker.offer.command(name).is_some() && !self.goes_on(name);
        match entry.does {
            Does::Write(_) if matches!(commands::wanted(&text), Some(Wanted::Command(name)) if whole(name)) => return false,
            Does::Write(text) => self.write(text, window, cx),
            Does::Send(_) if self.pictures > 0 => {
                self.problem = Some(format!("Send the pictures first. They are in {}'s prompt already.", self.agent.name()).into());
                cx.notify();
            }
            Does::Send(text) => {
                self.close_models(cx);
                // Without a choice the agent may show a menu of its own, on the terminal.
                let menu = !text.contains(' ');
                if self.say(text, menu, cx) && self.written(cx).starts_with('/') {
                    self.write(String::new(), window, cx);
                }
            }
        }
        true
    }

    /// The keys that are the menu's while it is open. False for any other, and when there is none.
    pub(super) fn menu_key(&mut self, key: MenuKey, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let entries = self.menu(cx);
        let Some(last) = entries.len().checked_sub(1) else { return false };
        match key {
            MenuKey::Up => self.picker.at = self.picker.at.checked_sub(1).unwrap_or(last),
            MenuKey::Down => self.picker.at = if self.picker.at < last { self.picker.at + 1 } else { 0 },
            MenuKey::Close => (self.picker.shut, self.picker.models) = (!self.picker.models, false),
            // Only writes what Return would have the agent do.
            MenuKey::Complete => match entries.into_iter().nth(self.picker.at).map(|entry| entry.does) {
                Some(Does::Write(text) | Does::Send(text)) => self.write(text, window, cx),
                None => {}
            },
        }
        self.picker.scroll.scroll_to_item(self.picker.at, ScrollStrategy::Nearest);
        cx.notify();
        true
    }

    /// What there is to know about the menu that is open.
    fn menu_note(&self, cx: &App) -> &'static str {
        let models = match self.agent {
            Agent::Claude => "Also the default for new conversations, as with /model in the terminal",
            Agent::Codex => "For this conversation",
        };
        match commands::wanted(&self.written(cx)) {
            _ if self.picker.models => models,
            Some(Wanted::After("model", _)) => models,
            Some(Wanted::After("resume" | "continue", _)) => match &self.picker.past {
                None => "Looking for the conversations of this folder…",
                Some(past) if past.is_empty() => "This folder has no other conversation",
                Some(_) => "Goes on with that conversation in this terminal",
            },
            Some(Wanted::Command(_)) if self.picker.asking.is_some() => "Asking for the rest of its commands…",
            _ => "↑ and ↓ move, Return or Tab picks, Escape closes",
        }
    }

    /// Over the end of the conversation, which stays where it is.
    pub(super) fn menu_above(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let entries = Rc::new(self.menu(cx));
        let at = self.picker.at;
        let height = ROW * entries.len().min(SHOWN) as f32;
        let count = Some(entries.len()).filter(|count| *count > 0)?;
        let list = uniform_list(
            "chat-menu-list",
            count,
            cx.processor(move |_, range: std::ops::Range<usize>, _, cx| {
                range.filter_map(|ix| Some(Self::menu_entry(ix, entries.get(ix)?, ix == at, cx))).collect::<Vec<_>>()
            }),
        );
        let note = div().px(px(12.)).py(px(6.)).border_t_1().border_color(c(theme::LINE)).text_size(px(12.)).text_color(c(theme::MUTED));
        let menu = div()
            .id("chat-menu")
            .occlude()
            .absolute()
            .bottom_full()
            .left_0()
            .right_0()
            .mb(px(6.))
            .rounded(px(10.))
            .border_1()
            .border_color(c(theme::LINE_STRONG))
            .bg(c(theme::SURFACE))
            .shadow_lg()
            .overflow_hidden()
            .child(div().p(px(4.)).child(list.track_scroll(&self.picker.scroll).h(px(height))))
            .child(note.child(self.menu_note(cx)));
        Some(deferred(menu).into_any_element())
    }

    fn menu_entry(ix: usize, entry: &Entry, at: bool, cx: &mut Context<Self>) -> AnyElement {
        let small = |text: &str, token| div().text_size(px(12.)).text_color(c(token)).child(text.to_string());
        let about = Some(&entry.about).filter(|text| !text.is_empty()).map(|text| small(text, theme::MUTED).flex_1().min_w_0().truncate());
        let hint = Some(&entry.hint).filter(|text| !text.is_empty()).map(|text| small(text, theme::FAINT).flex_none().max_w(px(180.)).truncate());
        div()
            .id(("chat-menu-entry", ix))
            .h(px(ROW))
            .w_full()
            .px(px(8.))
            .flex()
            .items_center()
            .gap(px(10.))
            .rounded(px(6.))
            .cursor_pointer()
            .map(|row| if at { row.bg(c(theme::RAISED)) } else { row.hover(|s| s.bg(c(theme::HOVER))) })
            .child(div().flex_none().max_w(relative(0.7)).truncate().text_size(px(13.)).text_color(c(theme::TEXT_STRONG)).child(entry.label.clone()))
            .children(hint)
            .children(about)
            .children(entry.now.then(|| small("Now", theme::AMBER).flex_none()))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.picker.at = ix;
                this.send(window, cx);
                window.focus(&this.input.focus_handle(cx), cx);
            }))
            .into_any_element()
    }

    /// Which model answers, and a way to another.
    pub(super) fn model_button(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let name = self.model.clone().unwrap_or_else(|| "Model".into());
        div()
            .id("chat-model")
            .flex()
            .flex_none()
            .items_center()
            .gap(px(4.))
            .px(px(7.))
            .py(px(2.))
            .rounded(px(6.))
            .text_color(c(theme::TEXT_SOFT))
            .when(self.picker.models, |button| button.bg(c(theme::RAISED)))
            .hover(|s| s.bg(c(theme::RAISED)).text_color(c(theme::TEXT)))
            .child(name)
            .child(ui::icon("icons/chevron-down.svg", 12.))
            .tooltip(ui::tooltip("Choose the model"))
            .on_click(cx.listener(|this, _, window, cx| this.show_models(window, cx)))
    }

    pub(super) fn menu_state(&self, cx: &App) -> serde_json::Value {
        let entries = self.menu(cx);
        let told =
            |entry: &Entry| [&entry.label, &entry.hint, &entry.about].into_iter().filter(|text| !text.is_empty()).cloned().collect::<Vec<_>>().join(" | ");
        serde_json::json!({
            "entries": entries.iter().map(told).collect::<Vec<_>>(), "at": entries.get(self.picker.at).map(told), "now": entries.iter().find(|entry| entry.now).map(told),
            "note": self.menu_note(cx), "hint": self.command_hint(cx), "asked": self.picker.asked && self.picker.asking.is_none(),
        })
    }
}

#[derive(Clone, Copy)]
pub enum MenuKey {
    Up,
    Down,
    Complete,
    Close,
}
