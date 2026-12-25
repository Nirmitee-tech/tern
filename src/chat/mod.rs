//! The chat: another way to see the Claude Code or the Codex running in a terminal. It runs on in there, and knows
//! nothing of this. What was said is read from the conversation it saves (`transcript.rs` and `codex/transcript.rs`,
//! found by `find.rs`), and what is written here is typed into its terminal (`TerminalView::say`). So a terminal can be
//! switched to its chat and back at any moment.

pub mod codex;
pub mod commands;
pub mod find;
pub mod past;
pub mod prompt;
pub mod rows;
pub mod touched;
pub mod transcript;
pub mod view;

use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::fs::File;
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::format::run_with_timeout;
use crate::markdown;
use find::Agent;
use touched::Files;
use transcript::{Edit, Elsewhere, Item, Lines, TAIL};

/// The argument that makes this program read a conversation instead of opening windows.
pub const READ: &str = "--read-chat";
/// One reading of the last part of a long conversation takes well under a second.
const TOO_LONG: Duration = Duration::from_secs(15);
/// Replies in one reading that the Markdown parser may fail on before the rest waits for the next one.
const TRIES: usize = 10;
/// How deep agents started by agents are followed.
const DEEP: usize = 3;

/// Which replies are taken as they are written, without reading their Markdown.
#[derive(Clone, Copy, PartialEq)]
enum Plain {
    None,
    /// The first: the parser failed on it.
    First,
    All,
}

impl Plain {
    const ALL: [(Plain, &str); 3] = [(Plain::None, "none"), (Plain::First, "first"), (Plain::All, "all")];

    fn name(self) -> &'static str {
        Self::ALL.iter().find(|(p, _)| *p == self).map_or("none", |(_, name)| name)
    }
}

/// What the reading process says after each line that adds something, and at its start and end.
#[derive(Serialize, Deserialize)]
struct Read {
    /// How far into the file this is.
    end: u64,
    items: Vec<Item>,
}

/// What was added to a conversation since it was last read.
#[derive(Debug, Default, PartialEq)]
pub struct Batch {
    pub items: Vec<Item>,
    /// Where to go on next time.
    pub at: u64,
    /// This is all there is to show: the file is new, or was replaced by another.
    pub afresh: bool,
    /// The conversation has an earlier part, which isn't read.
    pub cut: bool,
}

/// Read what a conversation has after `from`, in a process of its own: the Markdown parser panics on some texts, which
/// in a release build would end Tern and every terminal with it (see `markdown::read_apart`), and the memory that
/// reading takes is given back when the process ends. None when it can't be read at all.
pub fn read_apart(agent: Agent, file: &Path, from: Option<u64>) -> Option<Batch> {
    let mut batch = Batch { at: from.unwrap_or(0), ..Default::default() };
    let (known, mut from, mut plain) = (from.is_some(), from, Plain::None);
    for _ in 0..TRIES {
        let mut reader = Command::new(std::env::current_exe().ok()?);
        reader.arg(READ).arg(agent.name()).arg(file).arg(from.map_or("tail".into(), |at| at.to_string())).arg(plain.name());
        let Ok((whole, said, _)) = run_with_timeout(&mut reader, b"", TOO_LONG) else {
            if plain == Plain::All {
                return None;
            }
            plain = Plain::All;
            continue;
        };
        let mut moved = false;
        for (n, read) in said.lines().filter_map(|line| serde_json::from_str::<Read>(line).ok()).enumerate() {
            // Where it began: not where it was asked to, when the file is shorter than that.
            if n == 0 && from != Some(read.end) {
                batch = Batch { afresh: true, cut: read.end > 0, ..Default::default() };
            }
            moved |= from != Some(read.end);
            from = Some(read.end);
            batch.at = read.end;
            batch.items.extend(read.items);
        }
        if whole {
            return Some(batch);
        }
        plain = match plain {
            // It fails on another reply of the same line, or on something else.
            Plain::First if !moved => Plain::All,
            Plain::All if !moved => break,
            _ => Plain::First,
        };
    }
    (known || batch.afresh).then_some(batch)
}

/// What that process does.
pub fn read_here() {
    // Rather than abort, which macOS would report as a crash of Tern.
    std::panic::set_hook(Box::new(|_| std::process::exit(1)));
    if read_out().is_none() {
        std::process::exit(1);
    }
}

/// The changed files of each folder that commands ran in.
type Folders = RefCell<HashMap<PathBuf, Rc<Files>>>;

/// Finds what was changed in a conversation, or in that of an agent, where its lines don't say.
struct Changes<'a> {
    agent: Agent,
    file: &'a Path,
    /// The one shown. Each agent that Claude starts has a file in a folder beside it.
    conversation: &'a Path,
    folders: &'a Folders,
    deep: usize,
    /// The end of the file, read when it is needed: a step may have begun before what is new in it.
    text: OnceCell<String>,
}

impl Elsewhere for Changes<'_> {
    fn by_agent(&self, agent: &str) -> Vec<Edit> {
        // It names a file.
        if self.deep == 0 || agent.is_empty() || !agent.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return vec![];
        }
        let file = match self.agent {
            Agent::Claude => Some(self.conversation.with_extension("").join("subagents").join(format!("agent-{agent}.jsonl"))),
            // Beside all others, in its day's folder.
            Agent::Codex => self.conversation.ancestors().nth(5).and_then(|home| codex::file_of(home, agent)),
        };
        let Some(file) = file else { return vec![] };
        let changes = Changes { file: &file, deep: self.deep - 1, text: OnceCell::new(), ..*self };
        let Ok(lines) = lines_of(self.agent, &file, None) else { return vec![] };
        match self.agent {
            Agent::Claude => transcript::edits_in(&lines, &changes),
            Agent::Codex => codex::transcript::edits_in(lines.lines.iter().map(|(_, line)| line.as_str()), &changes),
        }
    }

    fn by_command(&self, step: &str, ended: u64, folder: &Path) -> Vec<Edit> {
        let text = self
            .text
            .get_or_init(|| lines_of(self.agent, self.file, None).map(|lines| lines.lines.into_iter().map(|(_, line)| line).collect()).unwrap_or_default());
        let Some((from, command)) = transcript::began(text.lines(), step) else { return vec![] };
        self.between(&command, from, ended, folder)
    }

    fn between(&self, command: &str, from: u64, to: u64, folder: &Path) -> Vec<Edit> {
        let files = self.folders.borrow_mut().entry(folder.into()).or_insert_with(|| Rc::new(Files::of(folder.into()))).clone();
        files.changed(command, from, to)
    }
}

fn lines_of(agent: Agent, file: &Path, from: Option<u64>) -> std::io::Result<Lines> {
    match agent {
        Agent::Claude => transcript::read(&mut File::open(file)?, from, TAIL),
        Agent::Codex => codex::lines(file, from, TAIL),
    }
}

/// Whether a conversation has more than what was read up to `at`.
pub fn has_grown(file: &Path, at: Option<u64>) -> bool {
    at.is_none() || !codex::is_packed(file) && std::fs::metadata(file).is_ok_and(|m| Some(m.len()) != at)
}

fn read_out() -> Option<()> {
    let mut args = std::env::args_os().skip(2);
    let agent = args.next().and_then(|arg| Agent::ALL.into_iter().find(|agent| arg == agent.name()))?;
    let path = PathBuf::from(args.next()?);
    let from = args.next()?.to_str()?.parse().ok();
    let mut plain = args.next().and_then(|arg| Plain::ALL.iter().find(|(_, name)| arg == *name).map(|(p, _)| *p))?;
    let read = lines_of(agent, &path, from).ok()?;
    let folders = Folders::default();
    let paged = agent == Agent::Codex && codex::open(&path).ok()?.lines().next().is_some_and(|line| line.is_ok_and(|line| codex::transcript::is_paged(&line)));
    let changes = Changes { agent, file: &path, conversation: &path, folders: &folders, deep: DEEP, text: OnceCell::new() };
    // Each line goes out as it is ready, so what came before a reply the parser fails on isn't lost.
    let say = |end: u64, items: Vec<Item>| {
        println!("{}", serde_json::to_string(&Read { end, items }).ok()?);
        Some(())
    };
    say(read.start, vec![])?;
    let mut end = read.start;
    for (line_end, line) in read.lines {
        end = line_end;
        let mut items = match agent {
            Agent::Claude => transcript::items(&line, &changes),
            Agent::Codex => codex::transcript::items(&line, paged, &changes),
        };
        for item in &mut items {
            let Item::Reply { text, blocks } = item else { continue };
            if plain == Plain::None {
                *blocks = markdown::blocks(text);
            } else if plain == Plain::First {
                plain = Plain::None;
            }
        }
        if !items.is_empty() {
            say(end, items)?;
        }
    }
    say(end, vec![])
}
