//! The conversation Claude Code saves as it works: a file with one JSON value on each line, only ever added to. The
//! format isn't an official one, so a line that isn't understood is left out, never an error.

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::commands::model_name;
use crate::markdown::Block;

/// How much of the end of a file is read at first: these files grow past 100 MB.
pub const TAIL: u64 = 4 * 1024 * 1024;
/// The most of a command, or another step's detail, that is kept, in characters.
pub const DETAIL: usize = 2_000;
/// The longest answer of a command that is shown.
const ANSWER: usize = 200;

/// A piece of a conversation, as the chat shows it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Item {
    Prompt {
        id: String,
        parent: Option<String>,
        text: String,
        pictures: usize,
    },
    /// `blocks` are the text's Markdown, or None when it can only be shown as it is written.
    Reply {
        text: String,
        blocks: Option<Vec<Block>>,
    },
    Step(Step),
    /// A step has begun. It is saved as a `Step` only once it is over.
    Started(Step),
    /// How the step with this id went.
    Outcome {
        id: String,
        failed: bool,
        edits: Vec<Edit>,
    },
    /// The step with this id, which had begun, is over. What came of it is said by others.
    Over(String),
    /// The conversation was taken back to before its last so many prompts.
    Back(usize),
    Note(String),
    /// The model that answers from here on, by the name people know.
    Model(String),
}

/// Something the agent did, such as running a command.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Step {
    pub id: String,
    /// "Ran", "Read", "Edited".
    pub verb: String,
    /// The same while it goes on: "Running", "Reading", "Editing".
    pub now: String,
    pub what: String,
    /// The whole command, when `what` is only what the agent says it is for.
    pub detail: Option<String>,
    pub file: Option<PathBuf>,
}

/// What a step changed in a file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Edit {
    pub path: PathBuf,
    /// The first line that changed. Not known of a file that only a command changed, nor are `lines`.
    pub line: Option<u32>,
    /// How many lines were added and removed.
    pub lines: Option<(usize, usize)>,
    pub kind: Kind,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Kind {
    #[default]
    Changed,
    Created,
    Deleted,
}

/// What a line doesn't say itself of the files that were changed.
pub trait Elsewhere {
    /// By an agent that this one started, by its id: it is saved in a file of its own.
    fn by_agent(&self, agent: &str) -> Vec<Edit>;
    /// By a command, by its step's id, that ended at this time in this folder.
    fn by_command(&self, step: &str, ended: u64, folder: &Path) -> Vec<Edit>;
    /// By this command, that ran between two moments in this folder.
    fn between(&self, command: &str, from: u64, to: u64, folder: &Path) -> Vec<Edit>;
}

/// What a line of the file adds to the chat: most add nothing.
pub fn items(line: &str, elsewhere: &dyn Elsewhere) -> Vec<Item> {
    let Ok(v) = serde_json::from_str::<Value>(line) else { return vec![] };
    // A subagent's own conversation, and what Claude Code tells the model rather than the user.
    if v["isSidechain"] == true || v["isMeta"] == true || v["isCompactSummary"] == true {
        return vec![];
    }
    match v["type"].as_str() {
        Some("assistant") => assistant(&v),
        Some("user") => user(&v, elsewhere),
        Some("attachment") if v["attachment"]["type"] == "model" => {
            v["attachment"]["identity"]["marketingName"].as_str().map(|name| Item::Model(name.into())).into_iter().collect()
        }
        Some("attachment") => queued(&v, elsewhere),
        Some("call-started") => vec![Item::Started(step(&v["toolUseId"], &v))],
        Some("system") if v["subtype"] == "local_command" => said(&v["content"], &v),
        Some("system") if v["subtype"] == "compact_boundary" => vec![Item::Note("Earlier messages were summarized to make room.".into())],
        _ => vec![],
    }
}

fn assistant(v: &Value) -> Vec<Item> {
    let content = v["message"]["content"].as_array().into_iter().flatten();
    // Claude Code's own words, such as an error, are saved as by "<synthetic>".
    let model = v["message"]["model"].as_str().filter(|id| !id.starts_with('<')).map(|id| Item::Model(model_name(id)));
    let said: Vec<Item> = content
        .filter_map(|part| match part["type"].as_str()? {
            "text" => {
                let text = part["text"].as_str()?.trim();
                // What Claude Code fills in when a conversation is gone back to.
                if model.is_none() && text == "No response requested." {
                    return None;
                }
                // An error from the API is saved as if Claude had said it.
                let item = if v["isApiErrorMessage"] == true { Item::Note(text.into()) } else { Item::Reply { text: text.into(), blocks: None } };
                (!text.is_empty()).then_some(item)
            }
            "tool_use" => Some(Item::Step(step(&part["id"], part))),
            _ => None,
        })
        .collect();
    model.into_iter().chain(said).collect()
}

fn user(v: &Value, elsewhere: &dyn Elsewhere) -> Vec<Item> {
    let outcomes = outcomes(v, elsewhere);
    if !outcomes.is_empty() {
        return outcomes;
    }
    let content = &v["message"]["content"];
    // Messages from background tasks and other sessions come as the user's too, and say where they are from.
    if v["origin"]["kind"].as_str().is_some_and(|kind| kind != "human") {
        return content.as_str().and_then(|text| ended(text, elsewhere)).into_iter().collect();
    }
    said(content, v)
}

fn outcomes(v: &Value, elsewhere: &dyn Elsewhere) -> Vec<Item> {
    let parts = v["message"]["content"].as_array().into_iter().flatten();
    let result = &v["toolUseResult"];
    parts
        .filter(|part| part["type"] == "tool_result")
        .filter_map(|part| {
            let id = part["tool_use_id"].as_str()?;
            let by_command = || Some(elsewhere.by_command(id, millis(&v["timestamp"])?, Path::new(v["cwd"].as_str()?)));
            let edits = match result["agentId"].as_str() {
                // One started in the background is only begun: that it is done comes later (`ended`).
                Some(_) if result["isAsync"] == true => vec![],
                Some(agent) => elsewhere.by_agent(agent),
                None => edits(result).or_else(by_command).unwrap_or_default(),
            };
            Some(Item::Outcome { id: id.into(), failed: part["is_error"] == true, edits })
        })
        .collect()
}

/// An agent in the background is done. Claude is told so in a text, as it is of a command's end, which has no agent.
fn ended(text: &str, elsewhere: &dyn Elsewhere) -> Option<Item> {
    let text = between(text, "<task-notification>", "</task-notification>")?;
    let edits = elsewhere.by_agent(between(text, "<task-id>", "</task-id>")?.trim());
    let id = between(text, "<tool-use-id>", "</tool-use-id>")?.trim().into();
    (!edits.is_empty()).then_some(Item::Outcome { id, failed: false, edits })
}

/// What an agent changed, from the lines of its own file. One that it started in turn has a file beside it.
pub fn edits_in(lines: &Lines, elsewhere: &dyn Elsewhere) -> Vec<Edit> {
    let read = |line: &String| serde_json::from_str::<Value>(line).map(|v| outcomes(&v, elsewhere)).unwrap_or_default();
    let edits = |item| if let Item::Outcome { edits, .. } = item { edits } else { vec![] };
    lines.lines.iter().flat_map(|(_, line)| read(line)).flat_map(edits).collect()
}

/// When a step began, and its command, from the lines of the file that name it. It is noted when it begins, after the
/// user allowed it; else what is known is when Claude asked for it.
pub fn began<'a>(lines: impl Iterator<Item = &'a str>, id: &str) -> Option<(u64, String)> {
    let mut asked = None;
    for v in lines.filter(|line| line.contains(id)).filter_map(|line| serde_json::from_str::<Value>(line).ok()) {
        let command = |part: &Value| Some((millis(&v["timestamp"])?, part["input"]["command"].as_str()?.to_string()));
        if v["type"] == "call-started" && v["toolUseId"] == id {
            return command(&v);
        }
        let mut parts = v["message"]["content"].as_array().into_iter().flatten();
        asked = asked.or_else(|| command(parts.find(|part| part["type"] == "tool_use" && part["id"] == id)?));
    }
    asked
}

/// A time as it is saved, "2026-12-25T04:52:13.704Z", in milliseconds since 1970.
fn millis(time: &Value) -> Option<u64> {
    let time = time.as_str()?.strip_suffix('Z')?;
    let numbers: Vec<u64> = time.split(['-', 'T', ':', '.']).map(|n| n.parse().ok()).collect::<Option<_>>()?;
    let [year, month @ 1..=12, day, hour, minute, second, ms] = numbers[..] else { return None };
    // Counted from March, so that a leap day comes last in its year.
    let (y, m) = if month > 2 { (year, month - 3) } else { (year.checked_sub(1)?, month + 9) };
    let days = (y * 365 + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + day).checked_sub(719_469)?;
    Some((((days * 24 + hour) * 60 + minute) * 60 + second) * 1000 + ms)
}

/// What the user said while Claude worked, which it took up in the middle of that.
fn queued(v: &Value, elsewhere: &dyn Elsewhere) -> Vec<Item> {
    let queued = &v["attachment"];
    let by_user = queued["origin"]["kind"].as_str().is_none_or(|kind| kind == "human");
    // Background tasks tell Claude that they are done in the same way.
    if queued["type"] == "queued_command" && !by_user {
        return queued["prompt"].as_str().and_then(|text| ended(text, elsewhere)).into_iter().collect();
    }
    if queued["type"] != "queued_command" || !by_user || !matches!(queued["commandMode"].as_str(), None | Some("prompt" | "bash")) {
        return vec![];
    }
    said(&queued["prompt"], v)
}

fn said(content: &Value, v: &Value) -> Vec<Item> {
    let parts = || content.as_array().into_iter().flatten();
    let text = match content.as_str() {
        Some(text) => text.to_string(),
        None => parts().filter_map(|part| part["text"].as_str()).collect::<Vec<_>>().join("\n"),
    };
    let pictures = parts().filter(|part| part["type"] == "image").count();
    if text.starts_with("[Request interrupted") {
        return vec![Item::Note("Stopped.".into())];
    }
    if let Some(result) = between(&text, "<local-command-stdout>", "</local-command-stdout>") {
        return answered(result);
    }
    let text = if pictures > 0 { without_marks(&text) } else { text };
    let Some(text) = prompt_text(&text).filter(|text| !text.is_empty() || pictures > 0) else { return vec![] };
    let id = |key: &str| v[key].as_str().map(String::from);
    vec![Item::Prompt { id: id("uuid").unwrap_or_default(), parent: id("parentUuid"), text, pictures }]
}

/// What a command of Claude Code's said, if that is short, such as which model is set. A long answer, as of /context, is
/// drawn for the terminal.
fn answered(result: &str) -> Vec<Item> {
    let mut plain = String::new();
    let mut parts = result.split("\x1b[");
    plain.push_str(parts.next().unwrap_or_default());
    // Each begins with a colour, up to its "m".
    parts.for_each(|part| plain.push_str(part.split_once('m').map_or(part, |(_, rest)| rest)));
    let text = plain.replace('`', "");
    let text = text.trim();
    if text.is_empty() || text == "(no content)" || text.contains('\n') || text.chars().count() > ANSWER {
        return vec![];
    }
    let model =
        text.strip_prefix("Set model to ").map(|rest| [" and ", " for ", " with ", " ("].iter().fold(rest, |name, end| name.split(end).next().unwrap_or(name)));
    model.map(|name| Item::Model(name.trim().into())).into_iter().chain([Item::Note(text.into())]).collect()
}

/// What the user wrote, without the tags Claude Code puts around it. None for what it only noted there.
fn prompt_text(text: &str) -> Option<String> {
    let text = text.trim();
    if let Some(command) = between(text, "<command-name>", "</command-name>") {
        let args = between(text, "<command-args>", "</command-args>").unwrap_or_default();
        return Some(format!("/{} {}", command.trim().trim_start_matches('/'), args.trim()).trim().into());
    }
    if ["<local-command", "<system-reminder", "<task-notification", "<bash-stdout", "<bash-stderr"].iter().any(|tag| text.starts_with(tag)) {
        return None;
    }
    if let Some(command) = between(text, "<bash-input>", "</bash-input>") {
        return Some(format!("! {}", command.trim()));
    }
    let lines = text.lines().filter(|line| !is_paste_tag(line.trim()));
    Some(lines.collect::<Vec<_>>().join("\n").trim().into())
}

/// Claude Code writes `[Image #1]` where a picture was pasted.
pub fn without_marks(text: &str) -> String {
    let mut parts = text.split("[Image #");
    let first = parts.next().unwrap_or_default().to_string();
    parts.fold(first, |text, part| match part.split_once(']') {
        Some((number, rest)) if !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()) => text + rest,
        _ => text + "[Image #" + part,
    })
}

fn is_paste_tag(line: &str) -> bool {
    (line.starts_with("<pasted_content ") || line.starts_with("</pasted_content ")) && line.ends_with('>')
}

fn between<'a>(text: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let (_, rest) = text.split_once(open)?;
    Some(rest.split_once(close)?.0)
}

fn step(id: &Value, part: &Value) -> Step {
    let name = part["name"].as_str().unwrap_or("A tool");
    let input = |key: &str| part["input"][key].as_str().map(str::trim).filter(|s| !s.is_empty());
    let first = |keys: &[&str]| keys.iter().find_map(|key| input(key)).unwrap_or_default().to_string();
    let file = ["file_path", "notebook_path"].iter().find_map(|key| input(key)).map(PathBuf::from);
    let (verb, now, what) = match name {
        "Bash" => ("Ran", "Running", first(&["description", "command"])),
        "Read" => ("Read", "Reading", first(&["file_path"])),
        "Edit" | "MultiEdit" | "NotebookEdit" => ("Edited", "Editing", first(&["file_path", "notebook_path"])),
        "Write" => ("Wrote", "Writing", first(&["file_path"])),
        "Grep" | "Glob" => ("Searched for", "Searching for", first(&["pattern"])),
        "WebSearch" => ("Searched the web for", "Searching the web for", first(&["query"])),
        "WebFetch" => ("Read", "Reading", first(&["url"])),
        "Agent" | "Task" => ("Started an agent:", "Waiting for an agent:", first(&["description"])),
        "Skill" => ("Used the skill", "Using the skill", first(&["skill"])),
        "TodoWrite" | "TaskCreate" | "TaskUpdate" => ("Updated", "Updating", "its task list".into()),
        "AskUserQuestion" => ("Asked", "Asking", part["input"]["questions"][0]["question"].as_str().unwrap_or("a question").into()),
        "ExitPlanMode" => ("Finished", "Finishing", "its plan".into()),
        // A tool of an MCP server: mcp__server__tool.
        _ => match name.strip_prefix("mcp__").and_then(|rest| rest.split_once("__")) {
            Some((server, tool)) => ("Used", "Using", format!("{} from {}", tool.replace('_', " "), server.replace('_', " "))),
            None => ("Used", "Using", name.into()),
        },
    };
    let detail = input("command").map(|command| command.chars().take(DETAIL).collect());
    let what = what.lines().next().unwrap_or_default().into();
    Step { id: id.as_str().unwrap_or_default().into(), verb: verb.into(), now: now.into(), what, detail, file }
}

/// What a step changed, from what is saved with its result: an edit, or a command that wrote files. None for a command
/// when it isn't said there. (One that failed has only a text.)
fn edits(result: &Value) -> Option<Vec<Edit>> {
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    if let (Some(path), Some(hunks)) = (result["filePath"].as_str(), result["structuredPatch"].as_array()) {
        // A new file has no patch, only its text.
        if hunks.is_empty() && result["type"] == "create" {
            let added = result["content"].as_str().unwrap_or_default().lines().count();
            return Some(vec![Edit { path: path.into(), line: Some(1), lines: Some((added, 0)), kind: Kind::Created }]);
        }
        return Some(if hunks.is_empty() { vec![] } else { vec![patched(path, hunks, Kind::Changed)] });
    }
    if let Some(path) = result["notebook_path"].as_str() {
        let failed = result["error"].as_str().is_some_and(|error| !error.is_empty());
        return Some(if failed { vec![] } else { vec![Edit { path: path.into(), line: None, lines: None, kind: Kind::Changed }] });
    }
    let diff = &result["bashEditDiff"];
    if diff.is_null() {
        // In the background it goes on, for hours if it is a server: what is changed meanwhile isn't by it.
        let command = result.is_string() || (!result["stdout"].is_null() && result["backgroundTaskId"].is_null());
        return (!command).then(Vec::new);
    }
    let shown: Vec<Edit> = list(&diff["files"])
        .iter()
        .filter_map(|file| {
            let kind = match () {
                _ if file["deleted"] == true => Kind::Deleted,
                _ if file["created"] == true => Kind::Created,
                _ => Kind::Changed,
            };
            Some(patched(file["filePath"].as_str()?, &list(&file["hunks"]), kind))
        })
        .collect();
    // Of the files of one command only the first few come with their lines, but all are named.
    let created = list(&diff["createdFiles"]);
    let named = list(&diff["changedFiles"]);
    let others = named.iter().filter_map(|name| {
        let path = PathBuf::from(name.as_str()?);
        let kind = if created.contains(name) { Kind::Created } else { Kind::Changed };
        (!shown.iter().any(|edit| edit.path == path)).then_some(Edit { path, line: None, lines: None, kind })
    });
    let others: Vec<Edit> = others.collect();
    Some(shown.into_iter().chain(others).collect())
}

fn patched(path: &str, hunks: &[Value], kind: Kind) -> Edit {
    let (mut first, mut plus, mut minus) = (0, 0, 0);
    for hunk in hunks {
        let mut line = hunk["newStart"].as_u64().unwrap_or(1) as u32;
        for text in hunk["lines"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            let (added, removed) = (text.starts_with('+'), text.starts_with('-'));
            if (added || removed) && first == 0 {
                first = line;
            }
            plus += added as usize;
            minus += removed as usize;
            // "\ No newline at end of file" is no line of it.
            line += (!removed && !text.starts_with('\\')) as u32;
        }
    }
    Edit { path: path.into(), line: Some(first.max(1)), lines: Some((plus, minus)), kind }
}

/// Whole lines of a file, each with where it ends.
pub struct Lines {
    /// Where reading began: past 0, the conversation has an earlier part.
    pub start: u64,
    pub lines: Vec<(u64, String)>,
}

/// The lines after `from`, or those in the last part of the file, of this size. The last line may be half written: it is
/// left for the next time, when it is whole.
pub fn read(file: &mut (impl Read + Seek), from: Option<u64>, last: u64) -> std::io::Result<Lines> {
    let len = file.seek(SeekFrom::End(0))?;
    let from = from.filter(|from| *from <= len);
    let at = from.unwrap_or(len.saturating_sub(last));
    file.seek(SeekFrom::Start(at))?;
    let mut bytes = vec![];
    file.take(len - at).read_to_end(&mut bytes)?;
    // Begun in the middle of a line: that one is left out.
    let skip = if from.is_none() && at > 0 { memchr::memchr(b'\n', &bytes).map_or(bytes.len(), |i| i + 1) } else { 0 };
    let start = at + skip as u64;
    let mut end = start;
    let whole = bytes[skip..].split_inclusive(|b| *b == b'\n').filter(|line| line.ends_with(b"\n"));
    let lines = whole.map(|line| {
        end += line.len() as u64;
        (end, String::from_utf8_lossy(line).into_owned())
    });
    let lines = lines.collect();
    Ok(Lines { start, lines })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs::File;
    use std::io::Write;

    fn of(v: Value) -> Vec<Item> {
        items(&v.to_string(), &Known)
    }

    /// The agent "a1" changed a file, and so did the command "c1".
    struct Known;
    impl Elsewhere for Known {
        fn by_agent(&self, agent: &str) -> Vec<Edit> {
            if agent == "a1" { vec![edit("/a.rs", 3, Some((1, 0)), Kind::Changed)] } else { vec![] }
        }
        fn by_command(&self, step: &str, ended: u64, folder: &Path) -> Vec<Edit> {
            if step == "c1" { vec![edit(&format!("{}/{ended}", folder.display()), 0, None, Kind::Changed)] } else { vec![] }
        }
        fn between(&self, _: &str, _: u64, _: u64, _: &Path) -> Vec<Edit> {
            vec![]
        }
    }

    fn edit(path: &str, line: u32, lines: Option<(usize, usize)>, kind: Kind) -> Edit {
        Edit { path: path.into(), line: (line > 0).then_some(line), lines, kind }
    }

    fn prompt(text: &str) -> Vec<Item> {
        of(json!({"type": "user", "uuid": "u", "parentUuid": "p", "message": {"content": text}}))
    }

    fn says(text: &str) -> Vec<Item> {
        vec![Item::Prompt { id: "u".into(), parent: Some("p".into()), text: text.into(), pictures: 0 }]
    }

    #[test]
    fn prompts_as_the_user_wrote_them() {
        assert_eq!(prompt("Fix it\n\nplease"), says("Fix it\n\nplease"));
        assert_eq!(prompt("\n\n<pasted_content id=\"2b5e\">\nlong\ntext\n</pasted_content id=\"2b5e\">"), says("long\ntext"));
        assert_eq!(
            prompt("<command-name>/model</command-name>\n<command-message>model</command-message>\n<command-args>opus</command-args>"),
            says("/model opus")
        );
        assert_eq!(prompt("<command-message>init</command-message>\n<command-name>/init</command-name>"), says("/init"));
        assert_eq!(prompt("<bash-input>ls</bash-input>"), says("! ls"));
        assert_eq!(prompt("Why is <div> here?"), says("Why is <div> here?"), "other tags are the user's");
        let picture =
            json!({"type": "user", "uuid": "u", "message": {"content": [{"type": "text", "text": "[Image #1] Look"}, {"type": "image", "source": {}}]}});
        assert_eq!(of(picture), [Item::Prompt { id: "u".into(), parent: None, text: "Look".into(), pictures: 1 }]);
    }

    #[test]
    fn what_the_user_did_not_write_is_left_out() {
        for text in [
            "<local-command-stdout>(no content)</local-command-stdout>",
            "<local-command-stdout>a\nb</local-command-stdout>",
            "<local-command-caveat>x</local-command-caveat>",
            "<system-reminder>x</system-reminder>",
            "<bash-stdout>a</bash-stdout>",
            "  ",
        ] {
            assert_eq!(prompt(text), [], "{text}");
        }
        let with = |key: &str, value: Value| {
            let mut v = json!({"type": "user", "uuid": "u", "message": {"content": "hello"}});
            v[key] = value;
            of(v)
        };
        assert_eq!(with("isMeta", json!(true)), []);
        assert_eq!(with("isSidechain", json!(true)), []);
        assert_eq!(with("isCompactSummary", json!(true)), []);
        assert_eq!(with("origin", json!({"kind": "task-notification"})), []);
        assert_eq!(with("origin", json!({"kind": "human"})).len(), 1);
        assert_eq!(prompt("[Request interrupted by user for tool use]"), [Item::Note("Stopped.".into())]);
        assert!(["", "{", "[]", "null", "{\"type\":\"user\"}", "{\"type\":\"assistant\",\"message\":3}"].iter().all(|line| items(line, &Known).is_empty()));
    }

    #[test]
    fn prompts_taken_up_while_claude_worked() {
        let queued = |origin: &str, mode: &str, prompt: Value| {
            of(json!({"type": "attachment", "uuid": "u", "parentUuid": "p", "attachment":
                {"type": "queued_command", "prompt": prompt, "commandMode": mode, "origin": {"kind": origin}}}))
        };
        assert_eq!(queued("human", "prompt", json!("Also this")), says("Also this"));
        assert_eq!(queued("human", "prompt", json!([{"type": "text", "text": "Also this"}])), says("Also this"));
        assert_eq!(queued("task-notification", "task-notification", json!("<task-notification>")), []);
        assert_eq!(of(json!({"type": "attachment", "attachment": {"type": "todo_reminder", "prompt": "x"}})), []);
    }

    #[test]
    fn replies_and_steps() {
        let reply = json!({"type": "assistant", "message": {"content": [
            {"type": "thinking", "thinking": "hm"},
            {"type": "text", "text": "\n# Done\n"},
            {"type": "tool_use", "id": "t1", "name": "Bash", "input": {"command": "cargo test\n--all", "description": "Run the tests"}},
        ]}});
        let ran = Step {
            id: "t1".into(),
            verb: "Ran".into(),
            now: "Running".into(),
            what: "Run the tests".into(),
            detail: Some("cargo test\n--all".into()),
            file: None,
        };
        assert_eq!(of(reply), [Item::Reply { text: "# Done".into(), blocks: None }, Item::Step(ran)]);
        let named = |name: &str, input: Value| {
            let s = step(&json!("t"), &json!({"name": name, "input": input}));
            format!("{} {}", s.verb, s.what)
        };
        assert_eq!(named("Edit", json!({"file_path": "/a/b.rs"})), "Edited /a/b.rs");
        assert_eq!(named("mcp__claude_ai_Gmail__search_threads", json!({})), "Used search threads from claude ai Gmail");
        assert_eq!(named("AskUserQuestion", json!({"questions": [{"question": "Which one?"}]})), "Asked Which one?");
        assert_eq!(named("SomethingNew", json!({"x": 1})), "Used SomethingNew");
        let error = json!({"type": "assistant", "isApiErrorMessage": true, "message": {"content": [{"type": "text", "text": "Overloaded"}]}});
        assert_eq!(of(error), [Item::Note("Overloaded".into())]);
    }

    #[test]
    fn where_an_edit_changed_its_file() {
        let result = |result: Value, error: bool| {
            of(json!({"type": "user", "toolUseResult": result, "message": {"content": [{"type": "tool_result", "tool_use_id": "t1", "is_error": error}]}}))
        };
        let outcome = |failed, edits| vec![Item::Outcome { id: "t1".into(), failed, edits }];
        let patch = json!({"filePath": "/a.rs", "structuredPatch": [
            {"newStart": 40, "lines": [" a", " b", "-c", "+d", "+e", " f"]},
            {"newStart": 90, "lines": [" x", "-y", "\\ No newline at end of file"]},
        ]});
        assert_eq!(result(patch, false), outcome(false, vec![edit("/a.rs", 42, Some((2, 2)), Kind::Changed)]));
        let new = json!({"type": "create", "filePath": "/b.rs", "structuredPatch": [], "content": "a\nb\nc\n"});
        assert_eq!(result(new, false), outcome(false, vec![edit("/b.rs", 1, Some((3, 0)), Kind::Created)]));
        assert_eq!(result(json!({"type": "update", "filePath": "/b.rs", "structuredPatch": []}), false), outcome(false, vec![]), "written as it was");
        let cell = |error: &str| json!({"notebook_path": "/n.ipynb", "error": error});
        assert_eq!(result(cell(""), false), outcome(false, vec![edit("/n.ipynb", 0, None, Kind::Changed)]));
        assert_eq!(result(cell("no such cell"), false), outcome(false, vec![]));
        assert_eq!(result(json!({"stdout": "ok"}), false), outcome(false, vec![]));
        assert_eq!(result(json!("Error: no"), true), outcome(true, vec![]));
        // A command, which may write files and then fail.
        let ran = json!({"stdout": "", "bashEditDiff": {"moreFiles": 2, "files": [
            {"filePath": "/a.rs", "hunks": [{"newStart": 7, "lines": ["-x", "+y"]}]},
            {"filePath": "/new.rs", "created": true, "hunks": [{"newStart": 1, "lines": ["+y"]}]},
            {"filePath": "/old.rs", "deleted": true, "hunks": [{"newStart": 1, "lines": ["-x", "-y"]}]},
        ], "changedFiles": ["/a.rs", "/new.rs", "/old.rs", "/c.rs", "/d.rs"], "createdFiles": ["/new.rs", "/d.rs"]}});
        let all = vec![
            edit("/a.rs", 7, Some((1, 1)), Kind::Changed),
            edit("/new.rs", 1, Some((1, 0)), Kind::Created),
            edit("/old.rs", 1, Some((0, 2)), Kind::Deleted),
            edit("/c.rs", 0, None, Kind::Changed),
            edit("/d.rs", 0, None, Kind::Created),
        ];
        assert_eq!(result(ran.clone(), false), outcome(false, all.clone()));
        assert_eq!(result(ran, true), outcome(true, all));
        let none = json!({"bashEditDiff": {"files": [], "moreFiles": 0, "shared": true}});
        assert_eq!(result(none, false), outcome(false, vec![]));
    }

    #[test]
    fn which_model_answers() {
        let set = |text: &str| of(json!({"type": "user", "message": {"content": format!("<local-command-stdout>{text}</local-command-stdout>")}}));
        let told = |name: &str, text: &str| vec![Item::Model(name.into()), Item::Note(text.into())];
        let saved = "Set model to Haiku 5.5 and saved as your default for new sessions";
        assert_eq!(set("Set model to `Haiku 5.5` and saved as your default for new sessions"), told("Haiku 5.5", saved));
        assert_eq!(set("Set model to \x1b[1mHaiku 5.5\x1b[22m and saved as your default for new sessions"), told("Haiku 5.5", saved));
        assert_eq!(set("Set model to `Opus 5.6` for this session only with `high` effort")[0], Item::Model("Opus 5.6".into()));
        assert_eq!(set("Kept model as `Opus 5.6`"), [Item::Note("Kept model as Opus 5.6".into())]);
        let system = |content: &str| of(json!({"type": "system", "subtype": "local_command", "content": content}));
        assert_eq!(system("<local-command-stdout>Session renamed to: My talk</local-command-stdout>"), [Item::Note("Session renamed to: My talk".into())]);
        let said = |model: &str| of(json!({"type": "assistant", "message": {"model": model, "content": []}}));
        let filled =
            |model: &str| of(json!({"type": "assistant", "message": {"model": model, "content": [{"type": "text", "text": "No response requested."}]}}));
        assert_eq!((filled("<synthetic>").len(), filled("claude-opus-5-6").len()), (0, 2));
        assert_eq!((said("claude-opus-5-6"), said("<synthetic>")), (vec![Item::Model("Opus 5.6".into())], vec![]));
        assert_eq!(
            of(json!({"type": "attachment", "attachment": {"type": "model", "identity": {"marketingName": "Fable 5.2"}}})),
            [Item::Model("Fable 5.2".into())]
        );
    }

    #[test]
    fn what_commands_changed_that_do_not_say() {
        let result = |id: &str, result: Value| {
            let part = json!({"type": "tool_result", "tool_use_id": id});
            match &of(json!({"type": "user", "timestamp": "1970-01-01T00:00:07.005Z", "cwd": "/p", "toolUseResult": result, "message": {"content": [part]}}))[..]
            {
                [Item::Outcome { edits, .. }] => edits.clone(),
                other => panic!("{other:?}"),
            }
        };
        let touched = [edit("/p/7005", 0, None, Kind::Changed)];
        assert_eq!(result("c1", json!({"stdout": "ok"})), touched);
        assert_eq!(result("c1", json!("Error: Exit code 1")), touched, "one that failed");
        assert_eq!(result("c1", json!({"stdout": "", "backgroundTaskId": "b1"})), [], "one in the background goes on");
        assert_eq!(result("c1", json!({"stdout": "", "bashEditDiff": {"files": []}})), [], "it is said that it changed none");
        assert_eq!(result("c1", json!({"type": "text", "file": {}})), [], "not a command");
    }

    #[test]
    fn when_a_command_began() {
        let asked = json!({"type": "assistant", "timestamp": "1970-01-01T00:00:01.000Z", "message": {"content": [{"type": "text"}, {"type": "tool_use", "id": "t1", "input": {"command": "ls"}}]}});
        let started = json!({"type": "call-started", "timestamp": "1970-01-01T00:00:05.000Z", "toolUseId": "t1", "name": "Bash", "input": {"command": "ls"}});
        let lines = [asked.to_string(), "{".into(), started.to_string()];
        let of = |id: &str, n: usize| began(lines[..n].iter().map(String::as_str), id);
        assert_eq!((of("t1", 3), of("t1", 1), of("t2", 3)), (Some((5000, "ls".into())), Some((1000, "ls".into())), None));
        let begun = Step { id: "t1".into(), verb: "Ran".into(), now: "Running".into(), what: "ls".into(), detail: Some("ls".into()), file: None };
        assert_eq!(items(&started.to_string(), &Known), [Item::Started(begun)]);
        let at = |text: &str| millis(&json!(text));
        assert_eq!(at("2026-12-25T04:52:13.704Z"), Some(1_798_174_333_704));
        assert_eq!(at("2024-02-29T00:00:00.000Z"), Some(1_709_164_800_000));
        assert_eq!(at("2024-03-01T00:00:00.000Z"), Some(1_709_251_200_000));
        assert!(["", "Z", "2026-13-01T00:00:00.000Z", "2026-12-25", "0000-01-01T00:00:00.000Z"].iter().all(|text| at(text).is_none()));
    }

    #[test]
    fn what_agents_changed() {
        let changed = |id: &str| Known.by_agent(id);
        let result = |result: Value| json!({"type": "user", "toolUseResult": result, "message": {"content": [{"type": "tool_result", "tool_use_id": "t1"}]}});
        let outcome = |edits| vec![Item::Outcome { id: "t1".into(), failed: false, edits }];
        assert_eq!(of(result(json!({"status": "completed", "agentId": "a1"}))), outcome(changed("a1")));
        assert_eq!(of(result(json!({"status": "async_launched", "isAsync": true, "agentId": "a1"}))), outcome(vec![]), "it has only begun");
        let told =
            |id: &str| format!("<task-notification>\n<task-id>{id}</task-id>\n<tool-use-id>t1</tool-use-id>\n<status>completed</status>\n</task-notification>");
        let origin = json!({"kind": "task-notification"});
        assert_eq!(of(json!({"type": "user", "origin": origin, "message": {"content": told("a1")}})), outcome(changed("a1")));
        assert_eq!(of(json!({"type": "user", "origin": origin, "message": {"content": told("b2")}})), [], "a command's end, or an agent that only read");
        let queued = json!({"type": "queued_command", "commandMode": "task-notification", "prompt": told("a1"), "origin": origin});
        assert_eq!(of(json!({"type": "attachment", "attachment": queued})), outcome(changed("a1")), "told while Claude works");
        // An agent's own file is one conversation on the side, with those of the agents it started.
        let mut line = result(json!({"filePath": "/b.rs", "structuredPatch": [{"newStart": 1, "lines": ["+x"]}]}));
        line["isSidechain"] = json!(true);
        let lines = [line.to_string(), "{".into(), result(json!({"agentId": "a1"})).to_string()].map(|line| (0, line)).to_vec();
        let both = [edit("/b.rs", 1, Some((1, 0)), Kind::Changed), changed("a1").remove(0)];
        assert_eq!(edits_in(&Lines { start: 0, lines }, &Known), both);
    }

    #[test]
    fn reads_whole_lines_once() {
        let path = std::env::temp_dir().join(format!("tern-transcript-{}", std::process::id()));
        let texts = |lines: &Lines| lines.lines.iter().map(|(_, l)| l.trim_end().to_string()).collect::<Vec<_>>();
        std::fs::write(&path, "one\ntwo\nthr").unwrap();
        let mut file = File::open(&path).unwrap();
        let first = read(&mut file, None, TAIL).unwrap();
        assert_eq!((first.start, texts(&first)), (0, vec!["one".to_string(), "two".into()]), "the last line is only half written");
        let at = first.lines.last().map(|(end, _)| *end);
        std::fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(b"ee\n").unwrap();
        assert_eq!(texts(&read(&mut file, at, TAIL).unwrap()), ["three"], "and comes whole the next time");
        assert_eq!(read(&mut file, Some(14), TAIL).unwrap().lines.len(), 0);
        // A long file is begun in the middle, at the next line. One that got shorter is begun again.
        std::fs::write(&path, format!("{}\nlast\n", "x".repeat(TAIL as usize + 10))).unwrap();
        let tail = read(&mut file, None, TAIL).unwrap();
        assert_eq!((tail.start, texts(&tail)), (TAIL + 11, vec!["last".to_string()]));
        std::fs::write(&path, "new\n").unwrap();
        assert_eq!(texts(&read(&mut file, Some(500), TAIL).unwrap()), ["new"]);
        std::fs::remove_file(&path).unwrap();
    }
}
