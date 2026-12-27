//! The conversation Codex saves as it works: a file with one JSON value on each line, only ever added to. The format
//! isn't an official one, so a line that isn't understood is left out, never an error. There are two of them. Since late
//! 2026 each thing that was said or done is saved whole once it is over (`paged`); before that, and in conversations that
//! go back to then, there is only what was said and which tools the model asked for.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::commands::model_name;
use crate::chat::transcript::{DETAIL, Edit, Elsewhere, Item, Kind, Step, without_marks};

/// Codex puts what it knows from an editor before the message, and this between them.
const REQUEST: &str = "## My request for Codex:";

/// Whether the file this is the first line of has each thing whole.
pub fn is_paged(first: &str) -> bool {
    serde_json::from_str::<Value>(first).is_ok_and(|v| v["payload"]["history_mode"] == "paginated")
}

/// What a line of the file adds to the chat: most add nothing.
pub fn items(line: &str, paged: bool, elsewhere: &dyn Elsewhere) -> Vec<Item> {
    let Ok(v) = serde_json::from_str::<Value>(line) else { return vec![] };
    let p = &v["payload"];
    match (v["type"].as_str(), p["type"].as_str()) {
        (Some("turn_context"), _) => model(&p["model"]),
        (Some("event_msg"), Some("thread_settings_applied")) => model(&p["thread_settings"]["model"]),
        (Some("event_msg"), Some("item_completed")) => whole(p, elsewhere),
        (Some("event_msg"), Some(kind)) => event(kind, p),
        (Some("response_item"), Some(kind)) => asked_for(kind, p, paged),
        _ => vec![],
    }
}

/// Who said what in a line, when that is what it has: true for the user.
pub fn said(line: &str) -> Option<(bool, String)> {
    // Most lines are long, and something else.
    ["UserMessage", "AgentMessage", "user_message", "agent_message"].iter().any(|kind| line.contains(kind)).then_some(())?;
    items(line, true, &Nowhere).into_iter().find_map(|item| match item {
        Item::Prompt { text, .. } => Some((true, text)),
        Item::Reply { text, .. } => Some((false, text)),
        _ => None,
    })
}

struct Nowhere;

impl Elsewhere for Nowhere {
    fn by_agent(&self, _: &str) -> Vec<Edit> {
        vec![]
    }
    fn by_command(&self, _: &str, _: u64, _: &Path) -> Vec<Edit> {
        vec![]
    }
    fn between(&self, _: &str, _: u64, _: u64, _: &Path) -> Vec<Edit> {
        vec![]
    }
}

fn model(id: &Value) -> Vec<Item> {
    id.as_str().filter(|id| !id.is_empty()).map(|id| Item::Model(model_name(id))).into_iter().collect()
}

fn event(kind: &str, p: &Value) -> Vec<Item> {
    let count = |key: &str| p[key].as_array().map_or(0, Vec::len);
    match kind {
        "user_message" => prompt(p["message"].as_str().unwrap_or_default(), count("images") + count("local_images"), &Value::Null),
        "agent_message" => reply(p["message"].as_str().unwrap_or_default().into()),
        "turn_aborted" if p["reason"] == "interrupted" => vec![Item::Note("Stopped.".into())],
        // It ended with an error, such as a limit that is reached.
        "task_complete" | "turn_complete" => p["error"]["message"].as_str().map(|why| Item::Note(why.trim().into())).into_iter().collect(),
        "thread_rolled_back" => p["num_turns"].as_u64().map(|turns| Item::Back(turns as usize)).into_iter().collect(),
        "context_compacted" => vec![summarized()],
        "patch_apply_end" => outcome(&p["call_id"], p["success"] == false, edits(&p["changes"])),
        "exited_review_mode" => reply(review(&p["review_output"])),
        _ => vec![],
    }
}

fn summarized() -> Item {
    Item::Note("Earlier messages were summarized to make room.".into())
}

fn prompt(text: &str, pictures: usize, id: &Value) -> Vec<Item> {
    let text = text.rsplit_once(REQUEST).filter(|(before, _)| before.trim_start().starts_with('#')).map_or(text, |(_, text)| text);
    let text = if pictures > 0 { without_marks(text) } else { text.into() };
    let text = text.trim();
    let id = id.as_str().unwrap_or_default().into();
    if text.is_empty() && pictures == 0 { vec![] } else { vec![Item::Prompt { id, parent: None, text: text.into(), pictures }] }
}

fn reply(text: String) -> Vec<Item> {
    if text.trim().is_empty() { vec![] } else { vec![Item::Reply { text, blocks: None }] }
}

fn outcome(id: &Value, failed: bool, edits: Vec<Edit>) -> Vec<Item> {
    vec![Item::Outcome { id: id.as_str().unwrap_or_default().into(), failed, edits }]
}

// ---------- things that are over ----------

fn whole(p: &Value, elsewhere: &dyn Elsewhere) -> Vec<Item> {
    let item = &p["item"];
    let text = |key: &str| item[key].as_str().unwrap_or_default();
    let parts = || item["content"].as_array().into_iter().flatten();
    let texts = || parts().filter_map(|part| part["text"].as_str()).collect::<Vec<_>>().join("\n");
    let failed = item["status"].as_str().is_some_and(|status| !["completed", "in_progress", "inProgress"].contains(&status));
    let done = |step: Step, failed: bool, edits: Vec<Edit>| {
        let step = Step { id: text("id").into(), ..step };
        [vec![Item::Step(step)], outcome(&item["id"], failed, edits)].concat()
    };
    match text("type") {
        "UserMessage" => prompt(&texts(), parts().filter(|part| part["type"].as_str().is_some_and(|kind| kind.ends_with("image"))).count(), &item["id"]),
        "AgentMessage" => reply(texts()),
        "Plan" => reply(text("text").into()),
        "ContextCompaction" => vec![summarized()],
        "ExitedReviewMode" => reply(review(&item["review_output"])),
        // Typed by the user, after a !.
        "CommandExecution" if text("source") == "user_shell" => prompt(&format!("! {}", command_line(&item["command"])), 0, &item["id"]),
        "CommandExecution" => {
            let line = command_line(&item["command"]);
            let folder = crate::paths::from_url(text("cwd")).unwrap_or_else(|| text("cwd").into());
            let edits = match (p["started_at_ms"].as_u64(), p["completed_at_ms"].as_u64()) {
                (Some(from), Some(to)) => elsewhere.between(&line, from, to, &folder),
                _ => vec![],
            };
            done(looked(&item["parsed_cmd"], &line).unwrap_or_else(|| ran(&line)), failed || item["exit_code"].as_i64().is_some_and(|code| code != 0), edits)
        }
        "FileChange" => {
            let edits = edits(&item["changes"]);
            let edits = if failed { vec![] } else { edits };
            done(edited(&names(&item["changes"])), failed, edits)
        }
        "McpToolCall" => done(used(text("tool"), Some(text("server"))), failed, vec![]),
        "DynamicToolCall" => done(used(text("tool"), item["namespace"].as_str()), failed, vec![]),
        "WebSearch" => done(step("Searched the web for", "Searching the web for", text("query")), failed, vec![]),
        "ImageView" => {
            let path = crate::paths::from_url(text("path")).unwrap_or_else(|| text("path").into());
            done(Step { file: Some(path.clone()), ..step("Looked at", "Looking at", &path.to_string_lossy()) }, failed, vec![])
        }
        "SubAgentActivity" => {
            let agent = &item["agent_thread_id"];
            match text("kind").to_lowercase().as_str() {
                "started" => vec![Item::Step(Step { id: agent.as_str().unwrap_or_default().into(), ..started_agent(text("agent_path")) })],
                "completed" => outcome(agent, false, elsewhere.by_agent(agent.as_str().unwrap_or_default())),
                "interrupted" => outcome(agent, true, elsewhere.by_agent(agent.as_str().unwrap_or_default())),
                _ => vec![],
            }
        }
        _ => vec![],
    }
}

/// A command as it was written: Codex has the user's shell run it.
fn command_line(command: &Value) -> String {
    let words: Vec<&str> = match command {
        Value::String(line) => vec![line],
        _ => command.as_array().into_iter().flatten().filter_map(Value::as_str).collect(),
    };
    match words[..] {
        [_, how, line] if how.starts_with('-') && how.ends_with('c') => line.into(),
        _ => words.join(" "),
    }
}

fn step(verb: &str, now: &str, what: &str) -> Step {
    Step { verb: verb.into(), now: now.into(), what: what.trim().lines().next().unwrap_or_default().into(), ..Default::default() }
}

fn ran(line: &str) -> Step {
    Step { detail: Some(line.chars().take(DETAIL).collect()), ..step("Ran", "Running", line) }
}

/// A command that only looked at files is told of by what it looked at.
fn looked(parsed: &Value, line: &str) -> Option<Step> {
    let parsed = parsed.as_array().filter(|parsed| !parsed.is_empty())?;
    let all = |kind: &str, key: &str| {
        let of = |part: &Value| (part["type"] == kind).then(|| part[key].as_str().filter(|text| !text.is_empty()).map(String::from))?;
        parsed.iter().map(of).collect::<Option<Vec<_>>>().map(|texts| texts.join(", "))
    };
    let step = all("read", "name")
        .map(|names| step("Read", "Reading", &names))
        .or_else(|| all("search", "query").map(|query| step("Searched for", "Searching for", &query)));
    Some(Step { detail: Some(line.chars().take(DETAIL).collect()), ..step? })
}

fn edited(paths: &[PathBuf]) -> Step {
    let step = |what: &str| step("Edited", "Editing", what);
    match paths {
        [] => step("files"),
        [path] => Step { file: Some(path.clone()), ..step(&path.to_string_lossy()) },
        _ => step(&format!("{} files", paths.len())),
    }
}

fn used(tool: &str, server: Option<&str>) -> Step {
    let from = server.filter(|server| !server.is_empty()).map(|server| format!(" from {}", server.replace('_', " ")));
    step("Used", "Using", &format!("{}{}", tool.replace('_', " "), from.unwrap_or_default()))
}

fn started_agent(name: &str) -> Step {
    step("Started an agent:", "Waiting for an agent:", name.trim_matches('/').rsplit('/').next().unwrap_or_default())
}

/// The findings of /review.
fn review(output: &Value) -> String {
    let text = |v: &Value| v.as_str().unwrap_or_default().trim().to_string();
    let finding = |finding: &Value| {
        let place = &finding["code_location"];
        let (path, line) = (text(&place["absolute_file_path"]), place["line_range"]["start"].as_u64().unwrap_or(1));
        let name = Path::new(&path).file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        format!("**{}**\n\n[{name}:{line}](<{path}#L{line}>)\n\n{}", text(&finding["title"]), text(&finding["body"]))
    };
    let findings = output["findings"].as_array().into_iter().flatten().map(finding);
    std::iter::once(text(&output["overall_explanation"])).chain(findings).filter(|part| !part.is_empty()).collect::<Vec<_>>().join("\n\n")
}

fn names(changes: &Value) -> Vec<PathBuf> {
    changes.as_object().into_iter().flatten().map(|(path, _)| path.into()).collect()
}

/// What was changed in files, by their paths.
fn edits(changes: &Value) -> Vec<Edit> {
    let one = |(path, change): (&String, &Value)| {
        let lines = |key: &str| change[key].as_str().unwrap_or_default().lines().count();
        let edit = |path: &str, lines, kind| Edit { path: path.into(), line: Some(1), lines: Some(lines), kind };
        match (change["type"].as_str(), change["move_path"].as_str()) {
            (Some("add"), _) => vec![edit(path, (lines("content"), 0), Kind::Created)],
            (Some("delete"), _) => vec![edit(path, (0, lines("content")), Kind::Deleted)],
            (Some("update"), to) => {
                let (line, lines) = differs(change["unified_diff"].as_str().unwrap_or_default());
                let now = Edit { line: Some(line), ..edit(to.unwrap_or(path), lines, Kind::Changed) };
                let before = to.map(|_| Edit { lines: Some((0, 0)), ..edit(path, (0, 0), Kind::Deleted) });
                before.into_iter().chain([now]).collect()
            }
            _ => vec![],
        }
    };
    changes.as_object().into_iter().flatten().flat_map(one).collect()
}

/// The first line that a unified diff changes, and how many lines it adds and removes.
fn differs(diff: &str) -> (u32, (usize, usize)) {
    let (mut line, mut first, mut added, mut removed) = (1, None, 0, 0);
    for text in diff.lines() {
        if let Some(at) = text.strip_prefix("@@ ").and_then(|text| text.split_once('+')).and_then(|(_, at)| at.split([',', ' ']).next()?.parse::<u32>().ok()) {
            line = at;
            continue;
        }
        let (plus, minus) = (text.starts_with('+'), text.starts_with('-'));
        if plus || minus {
            first = first.or(Some(line));
        }
        added += plus as usize;
        removed += minus as usize;
        // "\ No newline at end of file" is no line of it.
        line += (!minus && !text.starts_with('\\')) as u32;
    }
    (first.unwrap_or(1).max(1), (added, removed))
}

// ---------- things the model asks for ----------

/// A tool the model calls, which is saved as it begins, and what comes back to it.
fn asked_for(kind: &str, p: &Value, paged: bool) -> Vec<Item> {
    let id = p["call_id"].as_str().unwrap_or_default().to_string();
    match kind {
        "function_call" | "custom_tool_call" | "local_shell_call" => {
            let step = calling(kind, p);
            step.map(|step| Step { id, ..step }).map(|step| if paged { Item::Started(step) } else { Item::Step(step) }).into_iter().collect()
        }
        // What was done comes as a whole thing of its own.
        "function_call_output" | "custom_tool_call_output" if paged => vec![Item::Over(id)],
        "function_call_output" | "custom_tool_call_output" => outcome(&p["call_id"], went_wrong(&p["output"]), vec![]),
        _ => vec![],
    }
}

/// Whether an answer of the old format tells of a failure: it is a text, or JSON in one.
fn went_wrong(output: &Value) -> bool {
    let Some(text) = output.as_str() else { return output["success"] == false };
    if let Ok(v) = serde_json::from_str::<Value>(text)
        && let Some(code) = v["metadata"]["exit_code"].as_i64()
    {
        return code != 0;
    }
    let code = |line: &str| ["Exit code: ", "Process exited with code "].iter().find_map(|start| line.strip_prefix(start)?.trim().parse::<i64>().ok());
    text.lines().take(6).find_map(code).is_some_and(|code| code != 0)
}

fn calling(kind: &str, p: &Value) -> Option<Step> {
    if kind == "local_shell_call" {
        return Some(ran(&command_line(&p["action"]["command"])));
    }
    let name = p["name"].as_str().unwrap_or_default();
    if kind == "custom_tool_call" {
        let input = p["input"].as_str().unwrap_or_default();
        // A script, which calls the others.
        return if name == "exec" { script(input) } else { tool(name, &Value::Null, input) };
    }
    let args = p["arguments"].as_str().unwrap_or_default();
    tool(name, &serde_json::from_str(args).unwrap_or_default(), args)
}

/// What a tool is asked for. None for one that people needn't know of.
fn tool(name: &str, args: &Value, text: &str) -> Option<Step> {
    let arg = |key: &str| args[key].as_str().unwrap_or_default();
    Some(match name {
        "exec_command" | "shell_command" | "shell" | "container.exec" => {
            let command = ["cmd", "command"].iter().map(|key| command_line(&args[*key])).find(|line| !line.is_empty());
            command.map_or_else(|| step("Ran", "Running", "a command"), |line| ran(&line))
        }
        "apply_patch" => edited(&patched(args["input"].as_str().unwrap_or(text))),
        "update_plan" => step("Updated", "Updating", "its plan"),
        "view_image" => Step { file: Some(arg("path").into()), ..step("Looked at", "Looking at", arg("path")) },
        "spawn_agent" => started_agent(if arg("task_name").is_empty() { arg("message") } else { arg("task_name") }),
        "request_user_input" => step("Asked", "Asking", args["questions"][0]["question"].as_str().unwrap_or("a question")),
        "write_stdin" | "wait" | "wait_agent" | "send_message_to_user_async" | "request_user_input_async" | "" => return None,
        _ => match name.strip_prefix("mcp__").and_then(|rest| rest.split_once("__")) {
            Some((server, tool)) => used(tool, Some(server)),
            None => used(name, None),
        },
    })
}

/// The files a patch is about, by the lines before each part.
fn patched(patch: &str) -> Vec<PathBuf> {
    let file = |line: &str| ["*** Update File: ", "*** Add File: ", "*** Delete File: "].iter().find_map(|start| line.strip_prefix(start)).map(PathBuf::from);
    patch.lines().filter_map(file).collect()
}

/// What a script is at: the first of the tools it calls that says something. They are written like
/// `await tools.exec_command({cmd: "ls"})`.
fn script(js: &str) -> Option<Step> {
    let call = |(at, start): (usize, &str)| {
        let rest = &js[at + start.len()..];
        let (name, args) = rest.split_once('(')?;
        let text = literal(args.trim_start());
        let command = args.split_once("cmd").and_then(|(before, rest)| {
            // Of this call, not of one after it.
            let rest = rest.trim_start_matches(['"', '\'']).trim_start().strip_prefix(':').filter(|_| !before.contains("tools."))?;
            literal(rest.trim_start())
        });
        tool(name.trim(), &serde_json::json!({"cmd": command}), &text.unwrap_or_default())
    };
    js.match_indices("tools.").find_map(call).or_else(|| Some(step("Ran", "Running", "a script")))
}

/// The text of a JavaScript string that begins here.
fn literal(js: &str) -> Option<String> {
    let mut chars = js.chars();
    let quote = chars.next().filter(|c| matches!(c, '"' | '\'' | '`'))?;
    let mut text = String::new();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => match chars.next()? {
                'n' => text.push('\n'),
                't' => text.push('\t'),
                'r' | '\n' => {}
                'u' => {
                    let code: String = chars.by_ref().take(4).collect();
                    text.push(u32::from_str_radix(&code, 16).ok().and_then(char::from_u32).unwrap_or('\u{fffd}'));
                }
                ch => text.push(ch),
            },
            ch if ch == quote => return Some(text),
            ch => text.push(ch),
        }
    }
    None
}

/// What an agent changed, from the lines of its own file.
pub fn edits_in<'a>(lines: impl Iterator<Item = &'a str>, elsewhere: &dyn Elsewhere) -> Vec<Edit> {
    let edits = |item| if let Item::Outcome { edits, .. } = item { edits } else { vec![] };
    lines.flat_map(|line| items(line, true, elsewhere)).flat_map(edits).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Says of every command that it changed one file, and which command that was.
    struct Changes;

    impl Elsewhere for Changes {
        fn by_agent(&self, agent: &str) -> Vec<Edit> {
            vec![Edit { path: agent.into(), line: None, lines: None, kind: Kind::Changed }]
        }
        fn by_command(&self, _: &str, _: u64, _: &Path) -> Vec<Edit> {
            vec![]
        }
        fn between(&self, command: &str, from: u64, to: u64, folder: &Path) -> Vec<Edit> {
            vec![Edit { path: folder.join(command), line: Some((to - from) as u32), lines: None, kind: Kind::Changed }]
        }
    }

    fn read(kind: &str, payload: Value, paged: bool) -> Vec<Item> {
        items(&json!({"timestamp": "2026-12-25T08:07:14.800Z", "type": kind, "payload": payload}).to_string(), paged, &Changes)
    }
    fn whole(item: Value) -> Vec<Item> {
        read("event_msg", json!({"type": "item_completed", "item": item, "started_at_ms": 100, "completed_at_ms": 107}), true)
    }
    /// The step and how it went, in words.
    fn told(items: &[Item]) -> Vec<String> {
        let one = |item: &Item| match item {
            Item::Step(step) => format!("{} {}", step.verb, step.what),
            Item::Started(step) => format!("{} {}", step.now, step.what),
            Item::Outcome { failed, edits, .. } => {
                let edits: Vec<_> =
                    edits.iter().map(|e| format!("{}:{} {:?} {:?}", e.path.display(), e.line.unwrap_or(0), e.lines.unwrap_or_default(), e.kind)).collect();
                format!("{}{}", if *failed { "failed " } else { "" }, edits.join(", "))
            }
            item => format!("{item:?}"),
        };
        items.iter().map(one).collect()
    }

    #[test]
    fn what_was_said() {
        let text = |text: &str| json!({"type": "UserMessage", "id": "u1", "content": [{"type": "text", "text": text, "text_elements": []}]});
        let said = |text: &str, pictures| vec![Item::Prompt { id: "u1".into(), parent: None, text: text.into(), pictures }];
        assert_eq!(whole(text(" Fix it\n\nplease ")), said("Fix it\n\nplease", 0));
        assert_eq!(whole(text("# Context from my IDE setup:\n\n## Open tabs:\n- a.rs\n\n## My request for Codex:\nFix it")), said("Fix it", 0));
        assert_eq!(whole(text("Explain ## My request for Codex: here")), said("Explain ## My request for Codex: here", 0));
        assert_eq!(whole(text("")), []);
        let picture =
            json!({"type": "UserMessage", "id": "u1", "content": [{"type": "local_image", "path": "/a.png"}, {"type": "text", "text": "[Image #1] Look"}]});
        assert_eq!(whole(picture), said("Look", 1));
        let reply = |text: &str| vec![Item::Reply { text: text.into(), blocks: None }];
        assert_eq!(whole(json!({"type": "AgentMessage", "content": [{"type": "Text", "text": "## Done"}], "phase": "commentary"})), reply("## Done"));
        assert_eq!(whole(json!({"type": "Plan", "text": "1. Look"})), reply("1. Look"));
        assert_eq!(read("event_msg", json!({"type": "agent_message", "message": "Old"}), false), reply("Old"));
        let old = json!({"type": "user_message", "message": "Look", "images": [], "local_images": ["/a.png"]});
        assert_eq!(read("event_msg", old, false), [Item::Prompt { id: String::new(), parent: None, text: "Look".into(), pictures: 1 }]);
        // The same again, for the model.
        assert_eq!(read("response_item", json!({"type": "message", "role": "user", "content": [{"type": "input_text", "text": "Fix it"}]}), true), []);
        assert_eq!(whole(json!({"type": "Reasoning", "summary_text": ["x"]})), []);
        let line = |v: Value| json!({"type": "event_msg", "payload": v}).to_string();
        assert_eq!(super::said(&line(json!({"type": "item_completed", "item": text("Hi")}))), Some((true, "Hi".into())));
        assert_eq!(super::said(&line(json!({"type": "agent_message", "message": "Yo"}))), Some((false, "Yo".into())));
        assert_eq!((super::said("not JSON about a UserMessage"), super::said("{}")), (None, None));
        let findings =
            json!([{"title": "Bug", "body": "It fails.", "code_location": {"absolute_file_path": "/p/a b.rs", "line_range": {"start": 4, "end": 6}}}]);
        let review = whole(json!({"type": "ExitedReviewMode", "review_output": {"findings": findings, "overall_explanation": "One bug."}}));
        assert_eq!(review, reply("One bug.\n\n**Bug**\n\n[a b.rs:4](</p/a b.rs#L4>)\n\nIt fails."));
    }

    #[test]
    fn what_was_done() {
        let (url, folder) = if cfg!(windows) { ("file:///C:/my%20app", r"C:\my app\") } else { ("file:///my%20app", "/my app/") };
        let ran = |command: &str, parsed: Value, code: i32| json!({"type": "CommandExecution", "id": "c", "command": ["/bin/zsh", "-lc", command], "cwd": url, "parsed_cmd": parsed, "status": if code == 0 { "completed" } else { "failed" }, "exit_code": code});
        let unknown = json!([{"type": "unknown", "cmd": "x"}]);
        assert_eq!(
            told(&whole(ran("cargo test\ncargo run", unknown.clone(), 0))),
            ["Ran cargo test".to_string(), format!("{folder}cargo test\ncargo run:7 (0, 0) Changed")]
        );
        assert!(told(&whole(ran("false", unknown, 1)))[1].starts_with("failed "));
        let by_user =
            json!({"type": "CommandExecution", "id": "c", "command": ["/bin/zsh", "-lc", "ls"], "source": "user_shell", "status": "completed", "exit_code": 0});
        assert_eq!(whole(by_user), [Item::Prompt { id: "c".into(), parent: None, text: "! ls".into(), pictures: 0 }]);
        let looked = |parsed| told(&whole(ran("x", parsed, 0))).remove(0);
        assert_eq!(looked(json!([{"type": "read", "name": "a.rs"}, {"type": "read", "name": "b.rs"}])), "Read a.rs, b.rs");
        assert_eq!(looked(json!([{"type": "search", "query": "fn main", "path": null}])), "Searched for fn main");
        assert_eq!(looked(json!([{"type": "read", "name": "a.rs"}, {"type": "unknown", "cmd": "make"}])), "Ran x");
        let changes = json!({
            "/p/a.rs": {"type": "update", "unified_diff": "@@ -10,3 +12,4 @@\n first\n-hello\n+hello there\n+and more\n last\n", "move_path": null},
            "/p/b.rs": {"type": "add", "content": "one\ntwo\n"},
            "/p/c.rs": {"type": "delete", "content": "one\n"},
            "/p/d.rs": {"type": "update", "unified_diff": "", "move_path": "/p/e.rs"},
        });
        let edits = "/p/a.rs:13 (2, 1) Changed, /p/b.rs:1 (2, 0) Created, /p/c.rs:1 (0, 1) Deleted, /p/d.rs:1 (0, 0) Deleted, /p/e.rs:1 (0, 0) Changed";
        assert_eq!(told(&whole(json!({"type": "FileChange", "id": "c", "changes": changes, "status": "completed"}))), ["Edited 4 files", edits]);
        assert_eq!(
            told(&whole(json!({"type": "FileChange", "id": "c", "changes": {"/p/a.rs": {"type": "add"}}, "status": "declined"}))),
            ["Edited /p/a.rs", "failed "]
        );
        assert_eq!(
            told(&whole(json!({"type": "McpToolCall", "id": "c", "server": "claude_docs", "tool": "read_page", "status": "completed"})))[0],
            "Used read page from claude docs"
        );
        assert_eq!(told(&whole(json!({"type": "WebSearch", "id": "c", "query": "gpui"}))), ["Searched the web for gpui", ""]);
        let agent = |kind: &str| whole(json!({"type": "SubAgentActivity", "id": "c", "kind": kind, "agent_thread_id": "t9", "agent_path": "/root/fix_login"}));
        assert_eq!((told(&agent("started")), told(&agent("completed"))), (vec!["Started an agent: fix_login".into()], vec!["t9:0 (0, 0) Changed".to_string()]));
        assert_eq!(told(&read("event_msg", json!({"type": "turn_aborted", "reason": "interrupted"}), true)), ["Note(\"Stopped.\")"]);
        assert_eq!(read("event_msg", json!({"type": "turn_aborted", "reason": "replaced"}), true), []);
        assert_eq!(
            told(&read("event_msg", json!({"type": "task_complete", "error": {"message": "Usage limit reached."}}), true)),
            ["Note(\"Usage limit reached.\")"]
        );
        assert_eq!(read("event_msg", json!({"type": "task_complete", "last_agent_message": "x"}), true), []);
        assert_eq!(read("event_msg", json!({"type": "thread_rolled_back", "num_turns": 2}), false), [Item::Back(2)]);
        assert_eq!(read("turn_context", json!({"model": "gpt-6.2-sol"}), true), [Item::Model("GPT-6.2-Sol".into())]);
        assert_eq!(read("event_msg", json!({"type": "thread_settings_applied", "thread_settings": {"model": "o3"}}), true), [Item::Model("O3".into())]);
    }

    #[test]
    fn what_it_is_at() {
        let script = |js: &str| told(&read("response_item", json!({"type": "custom_tool_call", "name": "exec", "call_id": "c", "input": js}), true));
        assert_eq!(
            script(r#"const r = await tools.exec_command({cmd: "cargo test -- \"a b\"\nls", workdir: "."}); text(r.output)"#),
            ["Running cargo test -- \"a b\""]
        );
        assert_eq!(script("await Promise.all([tools.exec_command({ 'cmd': 'ls -l' }), tools.exec_command({cmd: `pwd`})])"), ["Running ls -l"]);
        assert_eq!(script("const c = 'ls'; await tools.exec_command({cmd: c}); await tools.exec_command({cmd: 'pwd'})"), ["Running a command"]);
        assert_eq!(script(r#"await tools.apply_patch("*** Begin Patch\n*** Update File: src/a.rs\n@@\n-a\n+b\n*** End Patch")"#), ["Editing src/a.rs"]);
        assert_eq!(script("await tools.write_stdin({session_id: 1}); await tools.mcp__docs__find_page({})"), ["Using find page from docs"]);
        for odd in ["text(1 + 1)", "tools.", "tools.exec_command", "tools.exec_command({cmd: \"é\\", ""] {
            assert_eq!(script(odd).len(), 1, "{odd}");
        }
        assert_eq!(script("text(1)"), ["Running a script"]);
        let call = |name: &str, args: Value, paged| {
            told(&read("response_item", json!({"type": "function_call", "name": name, "call_id": "c", "arguments": args.to_string()}), paged))
        };
        assert_eq!(call("exec_command", json!({"cmd": "sleep 4"}), true), ["Running sleep 4"]);
        assert_eq!(call("write_stdin", json!({"chars": ""}), true), [""; 0]);
        assert_eq!(read("response_item", json!({"type": "function_call_output", "call_id": "c", "output": "x"}), true), [Item::Over("c".into())]);
        // The old format has nothing else about it.
        assert_eq!(call("shell", json!({"command": ["bash", "-lc", "ls"]}), false), ["Ran ls"]);
        let answered = |output: &str| told(&read("response_item", json!({"type": "function_call_output", "call_id": "c", "output": output}), false));
        assert_eq!(answered("Exit code: 0\nWall time: 1 seconds\nOutput:\nExit code: 9"), [""]);
        assert_eq!(answered("Chunk ID: 3\nWall time: 3.9 seconds\nProcess exited with code 2\nOutput:"), ["failed "]);
        assert_eq!(answered("{\"output\":\"\",\"metadata\":{\"exit_code\":1}}"), ["failed "]);
        let patch = json!({"type": "patch_apply_end", "call_id": "c", "success": true, "changes": {"/p/b.rs": {"type": "add", "content": "one\n"}}});
        assert_eq!(told(&read("event_msg", patch, false)), ["/p/b.rs:1 (1, 0) Created"]);
    }

    #[test]
    fn lines_that_are_something_else() {
        for line in [
            "",
            "{",
            "[]",
            "null",
            "{\"type\":\"event_msg\"}",
            "{\"type\":\"response_item\",\"payload\":{\"type\":\"function_call\"}}",
            "{\"id\":\"x\",\"timestamp\":\"y\"}",
        ] {
            assert_eq!(items(line, true, &Changes), [], "{line}");
        }
        assert!(
            is_paged(r#"{"type":"session_meta","payload":{"history_mode":"paginated"}}"#)
                && !is_paged(r#"{"payload":{"history_mode":"legacy"}}"#)
                && !is_paged("")
        );
    }
}
