//! What the chat's menus offer for Codex: its commands, which it tells nobody, and the models it last heard of.

use std::path::Path;

use serde_json::Value;

use crate::chat::commands::{Command, Model, Offer};

/// Those people use most, first, with what may follow them. Not those that only change how the terminal looks.
const KNOWN: [(&str, &str, &str); 36] = [
    ("new", "", "Start a new conversation. This one stays in /resume"),
    ("compact", "", "Summarize the conversation so far, to make room"),
    ("model", "", "Choose the model and how much it thinks"),
    ("resume", "", "Go back to an earlier conversation"),
    ("review", "<instructions>", "Review the current changes and find issues"),
    ("permissions", "", "Choose what Codex may do without asking"),
    ("status", "", "Show the model, what Codex may do and what was used"),
    ("usage", "", "Show what was used of your plan"),
    ("plan", "<what to plan>", "Switch to Plan mode"),
    ("init", "", "Make an AGENTS.md file for this project"),
    ("diff", "", "Show the uncommitted changes, also of new files"),
    ("fork", "", "Copy the conversation into a new one"),
    ("goal", "<goal>", "Set or view the goal of a long task"),
    ("side", "<question>", "Ask something beside the conversation"),
    ("worktree", "", "Start or go on in a new worktree"),
    ("agents", "", "Open the list of agents"),
    ("skills", "", "Use skills to do specific tasks better"),
    ("mcp", "", "List the tools of MCP servers"),
    ("apps", "", "Manage apps"),
    ("plugins", "", "Browse plugins"),
    ("hooks", "", "View and manage hooks"),
    ("memories", "", "Choose what Codex remembers"),
    ("rename", "<name>", "Rename the conversation"),
    ("archive", "", "Archive this conversation"),
    ("copy", "", "Copy the last answer"),
    ("export", "<file>", "Export the conversation as Markdown"),
    ("ps", "", "List the commands that run in the background"),
    ("stop", "", "Stop the commands that run in the background"),
    ("cd", "<folder>", "Move to another folder"),
    ("config", "", "Change Codex's settings"),
    ("experimental", "", "Turn experimental features on or off"),
    ("import", "", "Take over the setup and recent chats of Claude Code"),
    ("daemon", "", "Manage Codex's server in the background"),
    ("feedback", "", "Send feedback to OpenAI"),
    ("logout", "", "Sign out"),
    ("quit", "", "End Codex"),
];

pub fn usual() -> Offer {
    let command = |(name, hint, about): (&str, &str, &str)| Command { name: name.into(), hint: hint.into(), about: about.into(), ..Default::default() };
    Offer { commands: KNOWN.map(command).into(), models: vec![] }
}

/// With the models Codex can use here, from the list it keeps in its own folder.
pub fn offer(home: &Path) -> Option<Offer> {
    let list = std::fs::read_to_string(home.join("models_cache.json")).ok()?;
    Some(Offer { models: models(&list), ..usual() })
}

fn models(list: &str) -> Vec<Model> {
    let v = serde_json::from_str::<Value>(list).unwrap_or_default();
    let text = |v: &Value, key: &str| v[key].as_str().unwrap_or_default().trim().to_string();
    let model = |v: &Value| {
        let value = text(v, "slug");
        Model { name: text(v, "display_name"), about: text(v, "description"), is: model_name(&value), value }
    };
    let shown = v["models"].as_array().into_iter().flatten().filter(|v| v["visibility"] == "list").map(model);
    shown.filter(|model| !model.value.is_empty() && !model.value.contains(char::is_whitespace) && !model.name.is_empty()).collect()
}

/// A model as people know it: "GPT-6.2-Sol" for "gpt-6.2-sol".
pub fn model_name(id: &str) -> String {
    let id = id.rsplit('/').next().unwrap_or(id);
    let word = |word: &str| match word {
        "gpt" => "GPT".to_string(),
        _ => word.chars().take(1).flat_map(char::to_uppercase).chain(word.chars().skip(1)).collect(),
    };
    id.split('-').map(word).collect::<Vec<_>>().join("-")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn models_codex_knows() {
        let list = r#"{"models":[
            {"slug":"gpt-6.2-sol","display_name":"GPT-6.2-Sol","description":"Fast.","visibility":"list","more":[1]},
            {"slug":"codex-auto-review","display_name":"Codex Auto Review","visibility":"hide"},
            {"slug":"gpt 7; ls","display_name":"Odd","visibility":"list"},
            {"slug":"","display_name":"Odd","visibility":"list"}]}"#;
        assert_eq!(models(list), [Model { value: "gpt-6.2-sol".into(), name: "GPT-6.2-Sol".into(), about: "Fast.".into(), is: "GPT-6.2-Sol".into() }]);
        assert_eq!((models(""), models("{\"models\":3}")), (vec![], vec![]));
        assert_eq!(["gpt-6.2-sol", "openai/gpt-5", "o3", ""].map(model_name), ["GPT-6.2-Sol", "GPT-5", "O3", ""]);
        assert_eq!(usual().fitting("mo").first().map(|command| command.name.as_str()), Some("model"));
    }
}
