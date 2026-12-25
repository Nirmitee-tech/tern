//! What the chat's menus offer: for Claude Code its commands and models. They differ by its version, the account, the plugins
//! and the folder, so the program that runs in the terminal is asked, as a process of its own in which nothing is said.

use std::cmp::Reverse;
use std::path::Path;
use std::process::Command as Process;
use std::time::Duration;

use serde_json::Value;

use super::codex;
use super::find::Agent;
use crate::format::run_with_timeout;
use crate::procinfo;

/// Without the user's hooks and MCP servers, which would be started for nothing, and without saving a conversation.
const ASKED: [&str; 10] = [
    "-p",
    "--input-format",
    "stream-json",
    "--output-format",
    "stream-json",
    "--verbose",
    "--no-session-persistence",
    "--strict-mcp-config",
    "--settings",
    r#"{"disableAllHooks":true}"#,
];
const QUESTION: &[u8] = b"{\"type\":\"control_request\",\"request_id\":\"tern\",\"request\":{\"subtype\":\"initialize\"}}\n";
const TOO_LONG: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Command {
    pub name: String,
    /// What may follow it, as Claude Code writes that: "[on|off]", "<instructions>".
    pub hint: String,
    pub about: String,
    pub aliases: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    /// What /model takes: "opus".
    pub value: String,
    pub name: String,
    pub about: String,
    /// The one it stands for: "Opus 5.6". Its name may be only "Opus".
    pub is: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    pub commands: Vec<Command>,
    pub models: Vec<Model>,
}

/// Those people use most, first, and those that only work in a terminal, which Claude Code leaves out of its answer.
const KNOWN: [(&str, &str); 38] = [
    ("clear", "Start a new conversation. This one stays in /resume"),
    ("compact", "Summarize the conversation so far, to make room"),
    ("model", "Choose the model"),
    ("resume", "Go back to an earlier conversation"),
    ("effort", "Choose how much Claude thinks"),
    ("context", "Show what fills the context"),
    ("usage", "Show what was used of your plan"),
    ("rewind", "Restore earlier code, conversation, or both"),
    ("memory", "Edit CLAUDE.md files and memory settings"),
    ("init", "Make a CLAUDE.md file for this project"),
    ("plan", "Turn on plan mode or view the plan"),
    ("permissions", "Manage what Claude may do without asking"),
    ("mcp", "Manage MCP servers"),
    ("config", "Open settings"),
    ("add-dir", "Add a working directory"),
    ("branch", "Create a branch of the conversation at this point"),
    ("btw", "Ask a side question without interrupting Claude"),
    ("cd", "Move this session to a new working directory"),
    ("changelog", "View release notes"),
    ("copy", "Copy the last response to the clipboard"),
    ("diff", "Show the uncommitted changes"),
    ("exit", "End Claude Code"),
    ("export", "Export the conversation to a file or the clipboard"),
    ("feedback", "Send feedback to Anthropic or report a bug"),
    ("fork", "Copy the conversation into a new background session"),
    ("help", "Show help and available commands"),
    ("hooks", "View hook configurations for tool events"),
    ("ide", "Manage IDE integrations and show status"),
    ("keybindings", "Open your keyboard shortcuts file"),
    ("login", "Sign in with your Anthropic account"),
    ("logout", "Sign out from your Anthropic account"),
    ("plugin", "Manage Claude Code plugins"),
    ("sandbox", "Set up the sandbox that commands run in"),
    ("skills", "List available skills"),
    ("status", "Show version, account, model and MCP servers"),
    ("statusline", "Set up the status line"),
    ("tasks", "View and manage this session's background work"),
    ("theme", "Change the theme"),
];
/// The names that stand for the newest model of a kind in every version.
const MODELS: [(&str, &str); 4] = [("default", "Default"), ("opus", "Opus"), ("sonnet", "Sonnet"), ("haiku", "Haiku")];

impl Offer {
    /// What there is to offer before the agent has answered, and when it doesn't.
    pub fn usual(agent: Agent) -> Self {
        if agent == Agent::Codex {
            return codex::commands::usual();
        }
        let models = MODELS.map(|(value, name)| Model { value: value.into(), name: name.into(), about: String::new(), is: String::new() });
        Offer { commands: with_known(vec![]), models: models.into() }
    }

    /// The commands that fit what is typed after the slash, the best first.
    pub fn fitting(&self, typed: &str) -> Vec<&Command> {
        let mut found: Vec<_> = self.commands.iter().filter_map(|command| Some((fit(&typed.to_lowercase(), command)?, command))).collect();
        found.sort_by_key(|(fit, _)| Reverse(*fit));
        found.into_iter().map(|(_, command)| command).collect()
    }

    pub fn command(&self, name: &str) -> Option<&Command> {
        self.commands.iter().find(|command| command.name == name || command.aliases.iter().any(|alias| alias == name))
    }

    fn answered(said: &str) -> Option<Self> {
        let mut answers = said.lines().filter_map(|line| serde_json::from_str::<Value>(line).ok());
        let answer = answers.find(|v| v["type"] == "control_response")?;
        let answer = &answer["response"]["response"];
        let text = |v: &Value, key: &str| v[key].as_str().unwrap_or_default().trim().to_string();
        let command = |v: &Value| {
            let short = text(v, "menuDescription");
            let about = if short.is_empty() { text(v, "description") } else { short };
            let aliases = v["aliases"].as_array().into_iter().flatten().filter_map(|alias| alias.as_str().map(String::from)).collect();
            Command { name: text(v, "name"), hint: text(v, "argumentHint"), about: about.lines().next().unwrap_or_default().into(), aliases }
        };
        // Some are there only to say that they are gone, or for Claude Code itself.
        let of_use = |command: &Command| {
            let gone = ["(removed)", "Renamed to"].iter().any(|start| command.about.starts_with(start));
            !gone && command.name.starts_with(|c: char| c.is_ascii_alphanumeric()) && !command.name.contains(char::is_whitespace)
        };
        let commands = answer["commands"].as_array()?.iter().map(command).filter(of_use).collect();
        let model = |v: &Value| Model {
            value: text(v, "value"),
            name: text(v, "displayName"),
            about: text(v, "description"),
            is: model_name(&text(v, "resolvedModel")),
        };
        let named = |model: &Model| !model.value.is_empty() && !model.value.contains(char::is_whitespace) && !model.name.is_empty();
        let models: Vec<Model> = answer["models"].as_array().into_iter().flatten().map(model).filter(named).collect();
        Some(Offer { commands: with_known(commands), models: if models.is_empty() { Offer::usual(Agent::Claude).models } else { models } })
    }
}

/// The known ones first, each as Claude Code tells of it if it does. Then the others by name, those of plugins last.
fn with_known(mut said: Vec<Command>) -> Vec<Command> {
    let known = KNOWN.map(|(name, about)| match said.iter().position(|command| command.name == name) {
        Some(ix) => said.swap_remove(ix),
        None => Command { name: name.into(), about: about.into(), ..Default::default() },
    });
    said.sort_by(|a, b| (a.name.contains(':'), &a.name).cmp(&(b.name.contains(':'), &b.name)));
    said.dedup_by(|a, b| a.name == b.name);
    known.into_iter().chain(said).collect()
}

fn fit(typed: &str, command: &Command) -> Option<u8> {
    let starts = |name: &str| name.starts_with(typed);
    match command.name.to_lowercase() {
        name if name == typed => Some(5),
        name if starts(&name) => Some(4),
        _ if command.aliases.iter().any(|alias| starts(alias)) => Some(3),
        name if name.split([':', '-', '_']).any(starts) => Some(2),
        name if name.contains(typed) => Some(1),
        _ => None,
    }
}

/// Ask the Claude Code that runs as `pid` what it offers in `folder`. It takes a second or so, and memory while it does,
/// so only once someone wants to know. None when it can't be asked, as with an old version.
pub fn ask(pid: u32, folder: &Path) -> Option<Offer> {
    let start = procinfo::start(pid)?;
    let mut claude = Process::new(start.program.is_absolute().then_some(&start.program)?);
    // As a script, it is what Node.js was given to run.
    if start.program.file_name().is_some_and(|name| ["node", "bun"].iter().any(|runs| name == *runs)) {
        claude.arg(start.args.get(1)?);
    }
    claude.args(ASKED).current_dir(folder).env_clear().envs(start.vars);
    let (_, said, _) = run_with_timeout(&mut claude, QUESTION, TOO_LONG).ok()?;
    Offer::answered(&said)
}

/// What the start of a message asks a menu for.
#[derive(Debug, PartialEq)]
pub enum Wanted<'a> {
    /// A command, of which this much is typed.
    Command(&'a str),
    /// What follows this command, of which this much is typed.
    After(&'a str, &'a str),
}

pub fn wanted(text: &str) -> Option<Wanted<'_>> {
    let text = text.strip_prefix('/')?;
    match text.split_once(char::is_whitespace) {
        None => Some(Wanted::Command(text)),
        Some((_, rest)) if rest.contains('\n') => None,
        Some((name, rest)) => Some(Wanted::After(name, rest.trim())),
    }
}

/// The words that can follow a command, when its hint is nothing but those: "<low|high|ultracode [on|off]>". False for
/// one that needs more after it.
pub fn choices(hint: &str) -> Vec<(String, bool)> {
    let within = |open: char, close: char| hint.strip_prefix(open)?.strip_suffix(close);
    let Some(inside) = within('<', '>').or_else(|| within('[', ']')) else { return vec![] };
    let mut depth = 0;
    let parts = inside.split(|c| {
        depth += matches!(c, '<' | '[') as i32 - matches!(c, '>' | ']') as i32;
        c == '|' && depth == 0
    });
    let word = |part: &str| {
        let (word, more) = part.trim().split_once(' ').unwrap_or((part.trim(), ""));
        (word.to_string(), !more.starts_with('<'))
    };
    let words: Vec<_> = parts.map(word).collect();
    let plain = |word: &str| !word.is_empty() && word.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    if words.len() > 1 && words.iter().all(|(word, _)| plain(word)) { words } else { vec![] }
}

/// A model as people know it: "Opus 5.6" for "claude-opus-5-6". A date at its end says nothing to them.
pub fn model_name(id: &str) -> String {
    let id = id.rsplit('/').next().unwrap_or(id);
    let Some(rest) = id.split_once("claude-").map(|(_, rest)| rest) else { return id.into() };
    let is_number = |part: &&str| part.len() < 4 && part.bytes().all(|b| b.is_ascii_digit());
    let (numbers, words): (Vec<&str>, Vec<&str>) = rest.split(['-', '@', '[']).filter(|part| part.len() < 8).partition(is_number);
    let word = words.first().copied().unwrap_or_default();
    let name = word.chars().take(1).flat_map(char::to_uppercase).chain(word.chars().skip(1)).collect::<String>();
    [name, numbers.join(".")].join(" ").trim().into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn answer() -> String {
        let commands = json!([
            {"name": "superpowers:writing-plans", "description": "Plans", "argumentHint": ""},
            {"name": "graphify", "description": "Any input\nto a graph", "argumentHint": ""},
            {"name": "code-review", "description": "Review the current diff, or a PR number", "menuDescription": "Review the current diff", "aliases": ["review"]},
            {"name": "effort", "description": "Set the effort", "argumentHint": "<low|high>"},
            {"name": "agents", "description": "(removed) Ask Claude"},
            {"name": "__remote-workflow", "description": "Run it"},
            {"name": "extra-usage", "description": "Renamed to /usage-credits"},
        ]);
        let models = json!([{"value": "default", "displayName": "Default (recommended)", "description": "Opus 5.6"}, {"value": "haiku", "displayName": "Haiku", "resolvedModel": "claude-haiku-5-5"}, {"value": ""}]);
        let said = json!({"type": "control_response", "response": {"subtype": "success", "response": {"commands": commands, "models": models, "account": {"email": "x"}}}});
        format!("{}\nnot JSON\n{said}\n", json!({"type": "system"}))
    }

    #[test]
    fn what_claude_code_answers() {
        let offer = Offer::answered(&answer()).unwrap();
        let names: Vec<&str> = offer.commands.iter().map(|command| command.name.as_str()).collect();
        assert_eq!(names[..5], ["clear", "compact", "model", "resume", "effort"]);
        assert_eq!(names[KNOWN.len()..], ["code-review", "graphify", "superpowers:writing-plans"]);
        let of = |name: &str| offer.command(name).map(|command| (command.about.as_str(), command.hint.as_str()));
        assert_eq!(of("effort"), Some(("Set the effort", "<low|high>")), "as it tells of it itself");
        assert_eq!((of("graphify"), of("review")), (Some(("Any input", "")), Some(("Review the current diff", ""))));
        let models: Vec<_> = offer.models.iter().map(|model| (model.value.as_str(), model.name.as_str(), model.is.as_str())).collect();
        assert_eq!(models, [("default", "Default (recommended)", ""), ("haiku", "Haiku", "Haiku 5.5")]);
        assert_eq!(Offer::answered("{\"type\":\"control_response\",\"response\":{\"subtype\":\"error\"}}\n"), None);
        assert_eq!(Offer::answered(""), None);
        let usual = Offer::usual(Agent::Claude);
        assert_eq!((usual.commands.len(), usual.models.len()), (KNOWN.len(), MODELS.len()));
    }

    #[test]
    fn commands_that_fit() {
        let offer = Offer::answered(&answer()).unwrap();
        let fitting = |typed: &str| offer.fitting(typed).into_iter().take(3).map(|command| command.name.clone()).collect::<Vec<_>>();
        assert_eq!(fitting(""), ["clear", "compact", "model"]);
        assert_eq!(fitting("mo"), ["model", "memory"], "what starts with it, then what has it");
        assert_eq!(fitting("RESUME"), ["resume"]);
        assert_eq!(fitting("revi"), ["code-review"], "by another name of it");
        assert_eq!(fitting("plan"), ["plan", "superpowers:writing-plans"]);
        assert_eq!(fitting("usr/bin"), [""; 0]);
    }

    #[test]
    fn what_a_message_asks_for() {
        assert_eq!(wanted("/"), Some(Wanted::Command("")));
        assert_eq!(wanted("/mo"), Some(Wanted::Command("mo")));
        assert_eq!(wanted("/model "), Some(Wanted::After("model", "")));
        assert_eq!(wanted("/resume the login "), Some(Wanted::After("resume", "the login")));
        for text in ["", "model", " /model", "say /model", "/compact keep\nthis"] {
            assert_eq!(wanted(text), None, "{text:?}");
        }
    }

    #[test]
    fn choices_in_a_hint() {
        let of = |hint: &str| choices(hint).into_iter().map(|(word, whole)| if whole { word } else { word + " …" }).collect::<Vec<_>>();
        assert_eq!(of("<low|medium|ultracode [on|off]>"), ["low", "medium", "ultracode"]);
        assert_eq!(of("[on|off]"), ["on", "off"]);
        assert_eq!(of("[yesterday | today | blockers]"), ["yesterday", "today", "blockers"]);
        assert_eq!(of("[add <name>|list]"), ["add …", "list"]);
        for hint in ["", "<model>", "[name]", "key=value", "[low|max] [--fix] [<pr#>|<path>]", "[<server>|all]", "[<PR URL, diff>]", "<a|b", "[]"] {
            assert_eq!(of(hint), [""; 0], "{hint}");
        }
    }

    #[test]
    fn names_of_models() {
        let names = [
            ("claude-opus-5-6", "Opus 5.6"),
            ("claude-haiku-4-5-20251001", "Haiku 4.5"),
            ("claude-sonnet-5", "Sonnet 5"),
            ("us.anthropic.claude-opus-4-8-v1:0", "Opus 4.8"),
            ("claude-opus-5-6[1m]", "Opus 5.6"),
            ("claude-3-5-sonnet-20241022", "Sonnet 3.5"),
            ("my-model", "my-model"),
            ("claude-", ""),
        ];
        for (id, name) in names {
            assert_eq!(model_name(id), name, "{id}");
        }
    }
}
