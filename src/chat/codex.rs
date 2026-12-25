//! Finds the Codex running in a terminal and the conversation it saves. Nothing Codex writes says which of its processes
//! is in which conversation. One that works by itself holds a lock on its own; but by default a server in the background
//! does the work for every terminal, and holds them all. Then it is the one that has what the terminal shows.

pub mod commands;
pub mod transcript;

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{self, BufRead, BufReader, Cursor, Read};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use ruzstd::decoding::StreamingDecoder;
use serde_json::Value;

use super::find::{Agent, Running};
use super::past::Past;
use super::transcript::{Lines, read};
use crate::procinfo::{self, Start};

/// The variable that gives Codex another folder than ~/.codex for its files.
const FOLDER: &str = "CODEX_HOME";
/// What `codex` does with these words isn't a conversation in the terminal.
const OTHER_USES: [&str; 26] = [
    "agents",
    "exec",
    "e",
    "review",
    "login",
    "logout",
    "mcp",
    "plugin",
    "app-server",
    "remote-control",
    "app",
    "completion",
    "update",
    "doctor",
    "sandbox",
    "debug",
    "execpolicy",
    "queue",
    "archive",
    "unarchive",
    "delete",
    "migrate-rollouts",
    "exec-server",
    "features",
    "mcp-server",
    "apply",
];
/// Codex packs a conversation that nothing was added to for some days, and unpacks it when something is.
const PACKED: &str = "zst";
/// How much of the end of a conversation is looked through for what was last said, more each time it isn't found. What a
/// command printed can be long.
const ENDS: [u64; 3] = [128 * 1024, 1024 * 1024, 8 * 1024 * 1024];
/// The most conversations compared with the screen.
const COMPARED: usize = 24;
/// Letters of an answer that have to be on the screen to know its conversation by, and to leave the one known when
/// nothing the user said is in sight: a file or a command's output may have a line of another conversation.
const ENOUGH: usize = 12;
const SURE: usize = 36;
/// The most compared of one line, which may be cut on the screen.
const LINE: usize = 60;
/// The most conversations listed to go back to, and the most looked at for them. The terminal has them all.
const LISTED: usize = 60;
const LOOKED_AT: usize = 400;
/// How far into a conversation its first message is looked for.
const START: usize = 60;

pub fn is_running(pid: u32) -> bool {
    started(pid).is_some()
}

/// How this process was started, when it is a Codex to talk to.
fn started(pid: u32) -> Option<Start> {
    let codex = |name: &String| name == "codex" || name.starts_with("codex-");
    procinfo::process_name(pid).filter(codex)?;
    procinfo::start(pid).filter(|start| talks(&start.args))
}

/// Whether Codex was started for a conversation, by its arguments.
fn talks(args: &[String]) -> bool {
    !args.iter().skip(1).any(|arg| OTHER_USES.contains(&arg.as_str()))
}

pub fn running(pid: u32) -> Option<Running> {
    let home = started(pid)?.vars.into_iter().find(|(name, home)| name == FOLDER && !home.is_empty());
    Some(Running {
        agent: Agent::Codex,
        pid,
        folder: procinfo::cwd(pid)?,
        saved: home.map_or_else(|| crate::paths::home().join(".codex"), |(_, home)| home.into()),
        id: String::new(),
        file: None,
        // It tells the terminal, and nobody else.
        waiting: false,
        busy: false,
        idle: false,
    })
}

/// `running` with its conversation, which is empty when nothing was said in it yet.
pub fn conversation(running: Running, screen: &str, known: Option<&str>, looked: &mut Looked) -> Running {
    let held = held(&procinfo::open_files(running.pid));
    let id = match &held[..] {
        [id] => id.clone(),
        _ => by_screen(&running, held, screen, known.filter(|id| !id.is_empty()), looked).unwrap_or_default(),
    };
    Running { file: file_of(&running.saved, &id), id, ..running }
}

/// The conversations among the files a process has open: their locks, or in an older Codex they themselves.
fn held(open: &[PathBuf]) -> Vec<String> {
    let name = |path: &PathBuf| path.file_name()?.to_str().map(String::from);
    let names = || open.iter().filter_map(name);
    let locks: HashSet<String> = names().filter_map(|name| Some(plain(name.strip_suffix(".lock")?)?.to_string())).collect();
    if locks.is_empty() {
        names().filter_map(|name| Some(id_in(&name)?.to_string())).collect::<HashSet<_>>().into_iter().collect()
    } else {
        locks.into_iter().collect()
    }
}

/// An id names a file, and is typed into the terminal. So nothing but what it is made of, a UUID.
fn plain(id: &str) -> Option<&str> {
    (id.len() == 36 && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-')).then_some(id)
}

/// The conversation of a file's name: rollout-2026-12-25T13-36-57-<id>.jsonl, with another id after it once it was taken
/// back to an earlier point, and .zst when it is packed.
fn id_in(name: &str) -> Option<&str> {
    let name = name.strip_suffix(PACKED).and_then(|name| name.strip_suffix('.')).unwrap_or(name);
    let ids = name.strip_prefix("rollout-")?.strip_suffix(".jsonl")?.get(20..)?;
    plain(ids.split_once('_').map_or(ids, |(id, _)| id))
}

/// Where a conversation is saved. None until something was said.
pub fn file_of(home: &Path, id: &str) -> Option<PathBuf> {
    files_of(home, &[id.into()]).remove(id)
}

/// Where conversations are saved: in a folder for the day each began, which its id says.
fn files_of(home: &Path, ids: &[String]) -> HashMap<String, PathBuf> {
    let began = |id: &String| Some(u64::from_str_radix(plain(id)?.replace('-', "").get(..12)?, 16).ok()? / 1000 / 86_400);
    // The day is that of the clock on the wall, which may be the one before or after.
    let days: HashSet<u64> = ids.iter().filter_map(began).flat_map(|day| day.saturating_sub(1)..=day + 1).collect();
    let mut files: HashMap<String, (SystemTime, PathBuf)> = HashMap::new();
    for day in days {
        let (year, month, day) = date(day);
        for entry in std::fs::read_dir(home.join(format!("sessions/{year:04}/{month:02}/{day:02}"))).into_iter().flatten().flatten() {
            let name = entry.file_name();
            let Some(id) = name.to_str().and_then(id_in).filter(|id| ids.iter().any(|wanted| wanted == id)) else { continue };
            // One taken back has several, and one just unpacked may have two of the same time.
            let at = entry.metadata().and_then(|m| m.modified()).unwrap_or(UNIX_EPOCH);
            let newer = |(than, path): &(SystemTime, PathBuf)| (at, !is_packed(&entry.path())) > (*than, !is_packed(path));
            if files.get(id).is_none_or(newer) {
                files.insert(id.into(), (at, entry.path()));
            }
        }
    }
    files.into_iter().map(|(id, (_, path))| (id, path)).collect()
}

pub fn is_packed(file: &Path) -> bool {
    file.extension().is_some_and(|kind| kind == PACKED)
}

/// A conversation from its start.
pub fn open(file: &Path) -> io::Result<Box<dyn BufRead>> {
    let saved = BufReader::new(File::open(file)?);
    if !is_packed(file) {
        return Ok(Box::new(saved));
    }
    Ok(Box::new(BufReader::new(StreamingDecoder::new(saved).map_err(io::Error::other)?)))
}

/// The lines after `from`, or the last ones: in a packed file always those, as nothing is added to it.
pub fn lines(file: &Path, from: Option<u64>, last: u64) -> io::Result<Lines> {
    if !is_packed(file) {
        return read(&mut File::open(file)?, from, last);
    }
    let (mut saved, mut text) = (open(file)?, vec![]);
    while saved.by_ref().take(last).read_to_end(&mut text)? > 0 {
        // Twice as much as is wanted, so that it still shows whether there is more before.
        let before = (text.len() as u64).saturating_sub(2 * last);
        text.drain(..before as usize);
    }
    read(&mut Cursor::new(text), None, last)
}

/// The date of a day counted from 1970.
fn date(days: u64) -> (u64, u64, u64) {
    // Counted from March, so that a leap day comes last in its year.
    let days = days + 719_468;
    let (era, day) = (days / 146_097, days % 146_097);
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let (day, month) = (day - (153 * month + 2) / 5 + 1, if month < 10 { month + 3 } else { month - 9 });
    (era * 400 + year + (month <= 2) as u64, month, day)
}

// ---------- by what is on the screen ----------

/// What a terminal shows of its conversation, as letters only: how it is spaced and wrapped, and the marks of its
/// Markdown, differ from what is saved.
struct Shown {
    letters: String,
    /// The last thing the user said that is in sight: its first paragraph, and all up to what comes after it.
    said: Option<(String, String)>,
    /// Something was answered to that.
    answered: bool,
    /// A conversation has just begun: there is only what Codex says of itself.
    fresh: bool,
}

/// What was last said in a conversation that is saved.
#[derive(Debug, Default, PartialEq)]
struct Last {
    said: String,
    /// The lines of what was answered to it that are long enough to be known by.
    answers: Vec<String>,
    folder: Option<PathBuf>,
    /// How much of the file was read for this.
    read: u64,
}

/// What was last said in the conversations looked at, by their files. Only what is added to them is read again.
#[derive(Default)]
pub struct Looked(HashMap<PathBuf, Last>);

fn letters(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

fn start(text: &str) -> &str {
    text.char_indices().nth(LINE).map_or(text, |(end, _)| &text[..end])
}

impl Shown {
    /// `screen` is what is above the prompt.
    fn of(screen: &str) -> Self {
        let lines: Vec<&str> = screen.lines().collect();
        let at = lines.iter().rposition(|line| line.starts_with('›'));
        let said = at.map(|at| {
            let set_in = |line: &&&str| line.is_empty() || line.starts_with("  ");
            let all: Vec<&str> = std::iter::once(&lines[at]).chain(lines[at + 1..].iter().take_while(set_in)).copied().collect();
            let paragraph: Vec<&str> = all.iter().copied().take_while(|line| !line.is_empty()).collect();
            (letters(&paragraph.concat()), letters(&all.concat()))
        });
        let marked = lines.iter().any(|line| line.starts_with(['•', '■', '✗', '▸']));
        let answered = lines.iter().skip(at.unwrap_or(0)).any(|line| line.starts_with('•'));
        Shown { letters: letters(screen), fresh: said.is_none() && !marked && screen.contains("OpenAI Codex"), said, answered }
    }

    /// Whether this is what was last said by the user. What Codex does shows under it, set in like its other paragraphs.
    fn follows(&self, last: &Last) -> bool {
        let is = |(paragraph, all): &(String, String)| *paragraph == last.said || last.said.len() >= paragraph.len() && all.starts_with(start(&last.said));
        !last.said.is_empty() && self.said.as_ref().is_some_and(is)
    }

    /// How many letters of the answers are in sight.
    fn has(&self, last: &Last) -> usize {
        last.answers.iter().filter(|line| self.letters.contains(line.as_str())).map(String::len).sum()
    }
}

impl Last {
    fn add(&mut self, lines: Lines) {
        self.read = lines.lines.last().map_or(lines.start, |(end, _)| *end);
        for (_, line) in &lines.lines {
            if line.contains("\"turn_context\"") {
                let folder = serde_json::from_str::<Value>(line).ok().and_then(|v| v["payload"]["cwd"].as_str().map(PathBuf::from));
                self.folder = folder.or(self.folder.take());
            }
            match transcript::said(line) {
                Some((true, text)) => (self.said, self.answers) = (letters(&text), vec![]),
                Some((false, text)) => {
                    let lines = text.lines().map(|line| start(&letters(line)).to_string());
                    self.answers.extend(lines.filter(|line| line.len() >= ENOUGH));
                }
                None => {}
            }
        }
    }
}

impl Looked {
    fn last(&mut self, file: &Path) -> Option<&Last> {
        let length = file.metadata().ok()?.len();
        let mut last = self.0.remove(file).filter(|last| is_packed(file) || last.read <= length).unwrap_or_default();
        if last.read == 0 {
            for end in ENDS {
                let lines = lines(file, None, end).ok()?;
                let whole = lines.start == 0;
                last = Last::default();
                last.add(lines);
                if whole || !last.said.is_empty() {
                    break;
                }
            }
        } else if last.read < length && !is_packed(file) {
            last.add(lines(file, Some(last.read), 0).ok()?);
        }
        Some(self.0.entry(file.into()).or_insert(last))
    }
}

/// The conversation that has what is on the screen: among those `held` by the process, or by any when it holds none.
fn by_screen(running: &Running, held: Vec<String>, screen: &str, known: Option<&str>, looked: &mut Looked) -> Option<String> {
    let shown = Shown::of(screen);
    if shown.fresh {
        return None;
    }
    // Mostly it is still the one it was.
    if let Some(last) = known.and_then(|id| file_of(&running.saved, id)).and_then(|file| looked.last(&file)) {
        let (follows, has) = (shown.follows(last), shown.has(last));
        if has > 0 && (follows || shown.said.is_none()) || follows && last.answers.is_empty() && !shown.answered {
            return known.map(String::from);
        }
    }
    let locks = || std::fs::read_dir(running.saved.join("thread-writer-locks")).into_iter().flatten().flatten();
    let locked = || locks().filter_map(|entry| Some(plain(entry.file_name().to_str()?.strip_suffix(".lock")?)?.to_string())).collect();
    let mut ids: Vec<String> = if held.is_empty() { locked() } else { held };
    ids.extend(known.map(String::from));
    let mut files: Vec<_> = files_of(&running.saved, &ids).into_iter().map(|(id, file)| (modified(&file), id, file)).collect();
    files.sort_by(|a, b| b.cmp(a));
    let mut fits = |(at, id, file): (u64, String, PathBuf)| {
        let last = looked.last(&file)?;
        let (is_known, has) = (known == Some(&id), shown.has(last));
        // The same words, said in another conversation, have another answer. One just said has none yet.
        let its_answer = has > 0 || last.answers.is_empty();
        let fits = if shown.said.is_some() { shown.follows(last) && (its_answer || is_known || shown.answered) } else { has > 0 };
        // The same may have been said in several: then it is the one known, that of this folder, or the last one used.
        fits.then_some(((its_answer, has, is_known, last.folder.as_ref() == Some(&running.folder), at), id))
    };
    // The one known stays unless another has what is on the screen. Behind a question or a long output it says nothing.
    match (files.into_iter().take(COMPARED).filter_map(&mut fits).max(), known) {
        (Some(((_, has, ..), _)), Some(known)) if shown.said.is_none() && has < SURE => Some(known.into()),
        (Some((_, id)), _) => Some(id),
        (None, known) => known.map(String::from),
    }
}

fn modified(file: &Path) -> u64 {
    let at = file.metadata().and_then(|m| m.modified()).unwrap_or(UNIX_EPOCH);
    at.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |at| at.as_millis() as u64)
}

// ---------- those to go back to ----------

/// The conversations of a folder, the last one first, without the one that goes on now.
pub fn past(home: &Path, folder: &Path, now: &str) -> Vec<Past> {
    let names = names(home);
    let mut files: Vec<PathBuf> = vec![];
    // Folders for the year, the month and the day, the last ones first.
    let inside = |folder: PathBuf| {
        let mut inside: Vec<PathBuf> = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path()).collect();
        inside.sort_by_key(|path| Reverse(path.file_name().map(|name| name.to_os_string())));
        inside
    };
    for day in inside(home.join("sessions")).into_iter().flat_map(inside).flat_map(inside) {
        files.extend(inside(day));
        if files.len() >= LOOKED_AT {
            break;
        }
    }
    let one = |file: PathBuf| {
        let id = id_in(file.file_name()?.to_str()?)?.to_string();
        let first = (id != now).then(|| first_said(&file, folder))??;
        let title = names.get(&id).cloned().unwrap_or(first);
        Some(Past { title, at: modified(&file), id })
    };
    let mut past: Vec<Past> = files.into_iter().take(LOOKED_AT).filter_map(one).collect();
    past.sort_by_key(|past| Reverse(past.at));
    // One that was taken back has a file for each time.
    let mut seen = HashSet::new();
    past.retain(|past| seen.insert(past.id.clone()));
    past.truncate(LISTED);
    past
}

/// The names of conversations, by their ids. A name given later comes later.
fn names(home: &Path) -> HashMap<String, String> {
    let index = std::fs::read_to_string(home.join("session_index.jsonl")).unwrap_or_default();
    let named = |line: &str| {
        let v = serde_json::from_str::<Value>(line).ok()?;
        Some((v["id"].as_str()?.to_string(), one_line(v["thread_name"].as_str()?)?))
    };
    index.lines().filter_map(named).collect()
}

/// What was said first in a conversation of this folder. None for one of another, and for that of an agent.
fn first_said(file: &Path, folder: &Path) -> Option<String> {
    let mut lines = open(file).ok()?.lines();
    let about = serde_json::from_str::<Value>(&lines.next()?.ok()?).ok()?;
    let about = &about["payload"];
    let by_user = about["parent_thread_id"].is_null() && about["source"].is_string();
    if !by_user || about["cwd"].as_str().map(Path::new) != Some(folder) {
        return None;
    }
    lines.take(START).map_while(Result::ok).find_map(|line| transcript::said(&line).filter(|(by_user, _)| *by_user)).and_then(|(_, text)| one_line(&text))
}

fn one_line(text: &str) -> Option<String> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let short: String = text.chars().take(200).collect();
    (!short.is_empty()).then_some(short)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::os::unix::fs::FileExt;

    const A: &str = "01a2ac3d-15f1-7951-a707-15d5f7094a8b";
    const B: &str = "01a2ac3e-01cb-7663-8856-4b3da2dda7f4";

    /// Files of Codex's own, in a folder that goes when this does.
    struct Home(PathBuf);

    impl Home {
        fn new(name: &str) -> Self {
            let home = Home(std::env::temp_dir().join(format!("tern-codex-{name}-{}", std::process::id())));
            std::fs::create_dir_all(home.0.join("thread-writer-locks")).unwrap();
            home
        }

        /// A conversation: what was said in turn, first by the user.
        fn save(&self, id: &str, folder: &str, said: &[&str]) {
            let line = |kind: &str, payload: Value| json!({"type": kind, "payload": payload}).to_string() + "\n";
            let mut text = line("session_meta", json!({"id": id, "cwd": folder, "source": "cli"})) + &line("turn_context", json!({"cwd": folder}));
            for (n, said) in said.iter().enumerate() {
                let item = if n % 2 == 0 {
                    json!({"type": "UserMessage", "content": [{"type": "text", "text": said}]})
                } else {
                    json!({"type": "AgentMessage", "content": [{"type": "Text", "text": said}]})
                };
                text += &line("event_msg", json!({"type": "item_completed", "item": item}));
            }
            let day = self.0.join("sessions/2026/12/25");
            std::fs::create_dir_all(&day).unwrap();
            std::fs::write(day.join(format!("rollout-2026-12-25T13-36-57-{id}.jsonl")), text).unwrap();
            std::fs::write(self.0.join(format!("thread-writer-locks/{id}.lock")), "").unwrap();
        }

        fn found(&self, screen: &str, known: Option<&str>) -> Option<String> {
            let running = Running {
                agent: Agent::Codex,
                pid: 0,
                folder: "/p".into(),
                saved: self.0.clone(),
                id: String::new(),
                file: None,
                waiting: false,
                busy: false,
                idle: false,
            };
            by_screen(&running, vec![], screen, known, &mut Looked::default())
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn started_to_talk() {
        let talks = |line: &str| talks(&line.split(' ').map(String::from).collect::<Vec<_>>());
        for line in ["codex", "codex resume --last", "codex -m gpt-6.2-sol", "codex fork", "codex fix-the-login"] {
            assert!(talks(line), "{line}");
        }
        for line in ["codex exec hello", "codex app-server --listen unix://", "codex login", "codex -c a=b mcp list"] {
            assert!(!talks(line), "{line}");
        }
    }

    #[test]
    fn ids_and_dates() {
        assert_eq!([date(0), date(20_812), date(11_016), date(20_454)], [(1970, 1, 1), (2026, 12, 25), (2000, 2, 29), (2026, 1, 1)]);
        assert_eq!(id_in(&format!("rollout-2026-12-25T13-36-57-{A}.jsonl")), Some(A));
        assert_eq!(id_in(&format!("rollout-2026-12-25T13-36-57-{A}_{B}.jsonl")), Some(A));
        assert_eq!(id_in(&format!("rollout-2026-12-25T13-36-57-{A}.jsonl.zst")), Some(A));
        for other in ["rollout-2026-12-25T13-36-57-../../../../../../../../../../../../../etc.jsonl", "rollout-é.jsonl", "notes.jsonl", ""] {
            assert_eq!(id_in(other), None, "{other}");
        }
        let open = |names: &[String]| {
            let mut held = held(&names.iter().map(PathBuf::from).collect::<Vec<_>>());
            held.sort();
            held
        };
        let (lock, file) = (format!("/h/thread-writer-locks/{A}.lock"), format!("/h/sessions/2026/12/25/rollout-2026-12-25T13-36-57-{B}.jsonl"));
        assert_eq!(open(&[lock, file.clone(), "/h/thread-writer-locks/.coordination.lock".into()]), [A], "a lock says it best");
        assert_eq!(open(&[file, "/dev/null".into()]), [B]);
    }

    #[test]
    fn the_file_of_a_conversation() {
        let home = Home::new("file");
        assert_eq!(file_of(&home.0, A), None, "nothing said yet");
        home.save(A, "/p", &["hello"]);
        let file = home.0.join(format!("sessions/2026/12/25/rollout-2026-12-25T13-36-57-{A}.jsonl"));
        assert_eq!(file_of(&home.0, A).as_ref(), Some(&file));
        assert_eq!((file_of(&home.0, B), file_of(&home.0, ""), file_of(&home.0, "../x"), file_of(&home.0, &"-".repeat(36))), (None, None, None, None));
    }

    #[test]
    fn known_by_what_is_on_the_screen() {
        let home = Home::new("screen");
        let head = "╭──╮\n│ >_ OpenAI Codex (v0.179.0) │\n╰──╯\n";
        home.save(A, "/p", &["Fix the login,\nplease", "I **fixed** the `login` for you.\n\n| A | B |"]);
        home.save(B, "/other", &["Write a poem", "Here is one about the sea and the sky."]);
        let a = format!("{head}› Fix the login,\n  please\n\n• I fixed the login for you.\n");
        assert_eq!(home.found(&a, None).as_deref(), Some(A));
        assert_eq!(home.found(&a, Some(B)).as_deref(), Some(A), "after /resume");
        assert_eq!(home.found("› Write a poem\n", Some(B)).as_deref(), Some(B));
        assert_eq!(home.found("› Write a poem about it\n", None), None, "one that only begins like it");
        // The question is out of sight.
        assert_eq!(home.found("  Here is one about\n  the sea and the sky.\n", None).as_deref(), Some(B));
        assert_eq!(home.found("  Ran cargo test\n", None), None);
        assert_eq!(home.found("  Ran cargo test\n", Some(A)).as_deref(), Some(A), "nothing that says otherwise");
        // Sent, and not saved yet.
        assert_eq!(home.found("› Something else\n", Some(A)).as_deref(), Some(A));
        assert_eq!(home.found("› Something else\n", None), None);
        assert_eq!(home.found(head, Some(A)), None, "after /new");
        assert_eq!(home.found("", None), None);
        // The same in both: that of the folder, until more is said.
        home.save(B, "/other", &["hi", "Hello! What can I do for you?"]);
        home.save(A, "/p", &["hi", "Hello! What can I do for you?"]);
        assert_eq!(home.found("› hi\n\n• Hello! What can I do for you?\n", None).as_deref(), Some(A));
        home.save(B, "/other", &["hi", "Hello! What can I do for you?", "Tell me more"]);
        assert_eq!(home.found("› hi\n\n• Hello! What can I do for you?\n\n› Tell me more\n", Some(A)).as_deref(), Some(B));
    }

    #[test]
    fn the_same_words_in_two_conversations() {
        let home = Home::new("same");
        let (long, other) = ("I looked at the whole of the login page and fixed it.", "The logout is done now, and has a test of its own.");
        home.save(A, "/p", &["go on", long]);
        home.save(B, "/p", &["go on", other]);
        assert_eq!(home.found(&format!("› go on\n\n• {other}\n"), Some(A)).as_deref(), Some(B), "after /resume");
        assert_eq!(home.found(&format!("› go on\n\n• {long}\n"), Some(A)).as_deref(), Some(A));
        // Just said, and not saved yet: those that were answered aren't it.
        assert_eq!(home.found("› go on\n\n    ▸ Running ls\n", None), None);
        assert_eq!(home.found("› go on\n", Some(A)).as_deref(), Some(A), "saved a moment before it is drawn");
        home.save(B, "/p", &["go on", other, "go on"]);
        assert_eq!(home.found("› go on\n", None).as_deref(), Some(B));
        // An answer whose words aren't on the screen as they are saved, such as a link's.
        assert_eq!(home.found("› go on\n\n• something else\n", None).as_deref(), Some(B));
        // What the user said is out of sight.
        home.save(B, "/p", &["go on", other]);
        assert_eq!(home.found(&format!("  {other}\n"), Some(A)).as_deref(), Some(B), "after /resume, a long answer");
        home.save(B, "/p", &["go on", "The logout is done"]);
        assert_eq!(home.found("  The logout is done\n", Some(A)).as_deref(), Some(A), "too little to be sure");
    }

    #[test]
    fn a_conversation_with_much_printed_in_it() {
        let home = Home::new("long");
        home.save(A, "/p", &["Print it all"]);
        let file = file_of(&home.0, A).unwrap();
        let add = |text: String| std::io::Write::write_all(&mut std::fs::File::options().append(true).open(&file).unwrap(), text.as_bytes()).unwrap();
        for _ in 0..30 {
            add(format!("{{\"printed\":\"{}\"}}\n", "x".repeat(50_000)));
        }
        assert_eq!(home.found("› Print it all\n", None).as_deref(), Some(A));
        // Only what is added is read again.
        let mut looked = Looked::default();
        assert_eq!(looked.last(&file).map(|last| last.said.as_str()), Some("printitall"));
        std::fs::File::options().write(true).open(&file).unwrap().write_all_at(b"{}", 0).unwrap();
        let said = json!({"type": "event_msg", "payload": {"type": "agent_message", "message": "There it is, all of it"}}).to_string();
        add(said[..20].into());
        assert_eq!(looked.last(&file).map(|last| last.answers.len()), Some(0), "half a line");
        add(format!("{}\n", &said[20..]));
        let last = looked.last(&file).unwrap();
        assert_eq!((last.said.as_str(), &last.answers[..], last.read), ("printitall", &["thereitisallofit".to_string()][..], file.metadata().unwrap().len()));
        // Another file in its place.
        home.save(A, "/p", &["New"]);
        assert_eq!(looked.last(&file).map(|last| last.said.as_str()), Some("new"));
    }

    #[test]
    fn a_packed_conversation() {
        let home = Home::new("packed");
        home.save(A, "/p", &["Fix the login", "I fixed the login for you."]);
        let file = file_of(&home.0, A).unwrap();
        let (text, packed) = (std::fs::read(&file).unwrap(), PathBuf::from(format!("{}.zst", file.display())));
        std::fs::write(&packed, ruzstd::encoding::compress_to_vec(&text[..], ruzstd::encoding::CompressionLevel::Fastest)).unwrap();
        std::fs::remove_file(&file).unwrap();
        assert_eq!(file_of(&home.0, A).as_ref(), Some(&packed));
        assert_eq!(home.found("› Fix the login\n\n• I fixed the login for you.\n", None).as_deref(), Some(A));
        assert_eq!(past(&home.0, Path::new("/p"), "").into_iter().map(|past| past.title).collect::<Vec<_>>(), ["Fix the login"]);
        let all = lines(&packed, Some(9), 1 << 20).unwrap();
        assert_eq!((all.start, all.lines.last().map(|(end, _)| *end)), (0, Some(text.len() as u64)), "whole, wherever it is read from");
        let last = lines(&packed, None, 200).unwrap();
        assert!(last.start > 0 && last.lines.len() < all.lines.len(), "there is more before");
        // Unpacked again, both are there for a moment.
        std::fs::write(&file, &text).unwrap();
        std::fs::File::options().write(true).open(&file).unwrap().set_modified(packed.metadata().unwrap().modified().unwrap()).unwrap();
        assert_eq!(file_of(&home.0, A).as_ref(), Some(&file));
        // A damaged one is as good as none.
        std::fs::remove_file(&file).unwrap();
        std::fs::write(&packed, &std::fs::read(&packed).unwrap()[..40]).unwrap();
        assert!(home.found("› Fix the login\n", None).is_none() && past(&home.0, Path::new("/p"), "").is_empty());
    }

    #[test]
    fn a_message_of_several_paragraphs() {
        let last = |said: &str| Last { said: letters(said), ..Default::default() };
        let shown = Shown::of("› first line\n\n    third line\n\n   ▸ Running ls\n");
        assert!(shown.follows(&last("first line\n\n  third line")) && !shown.follows(&last("first")) && !shown.follows(&last("")));
        assert!(!Shown::of("› first\n").follows(&last("first line\n\nthird line")));
    }

    #[test]
    fn conversations_of_a_folder() {
        let home = Home::new("past");
        home.save(A, "/p", &["Fix the\nlogin", "Done"]);
        home.save(B, "/p", &["Write a poem"]);
        home.save("01a2ac3f-01cb-7663-8856-4b3da2dda7f4", "/other", &["Not here"]);
        home.save("01a2ac40-01cb-7663-8856-4b3da2dda7f4", "/p", &[]);
        let titles = |now: &str| {
            let mut titles: Vec<_> = past(&home.0, Path::new("/p"), now).into_iter().map(|past| (past.id, past.title)).collect();
            titles.sort();
            titles
        };
        assert_eq!(titles(""), [(A.to_string(), "Fix the login".to_string()), (B.into(), "Write a poem".into())]);
        let name = |id: &str, name: &str| json!({"id": id, "thread_name": name, "updated_at": "x"}).to_string() + "\n";
        std::fs::write(home.0.join("session_index.jsonl"), name(B, "Poem") + "half a li\n" + &name(B, "A poem of the sea")).unwrap();
        assert_eq!(titles(A), [(B.to_string(), "A poem of the sea".to_string())]);
        assert_eq!(past(&home.0.join("none"), Path::new("/p"), ""), []);
    }
}
