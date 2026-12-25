//! Which agent runs in a terminal, and which saved conversation is its. Claude Code keeps a small file for each of its
//! running processes, named after the process, that says which conversation it is in. Codex has none (`codex.rs`).

use std::path::{Path, PathBuf};

use serde::Deserialize;

use super::codex;
use super::commands::{self, Offer};
use super::past::{self, Past};

/// A program that can be shown as a chat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Agent {
    Claude,
    Codex,
}

impl Agent {
    pub const ALL: [Agent; 2] = [Agent::Claude, Agent::Codex];

    pub fn name(self) -> &'static str {
        match self {
            Agent::Claude => "Claude",
            Agent::Codex => "Codex",
        }
    }

    /// The whole name of the program.
    pub fn program(self) -> &'static str {
        match self {
            Agent::Claude => "Claude Code",
            Agent::Codex => "Codex",
        }
    }
}

/// The agent running in a terminal.
#[derive(Clone, Debug, PartialEq)]
pub struct Running {
    pub agent: Agent,
    pub pid: u32,
    /// The folder it began in.
    pub folder: PathBuf,
    /// Where Claude Code saves the conversations of that folder. Codex's own folder, which has those of all.
    pub saved: PathBuf,
    /// Its conversation, which /clear and /resume change. Of Codex it is empty until `conversation` has looked for it,
    /// and when nothing has been said yet.
    pub id: String,
    /// Where that is saved. None until something has been asked in it.
    pub file: Option<PathBuf>,
    /// It asks something on the terminal's screen, such as a permission, or shows a menu there.
    pub waiting: bool,
    pub busy: bool,
    /// It says that it is at rest. An old Claude Code says nothing.
    pub idle: bool,
}

impl Running {
    /// With the conversation it is in, when that takes looking at what is on its screen. `known` is the one it was in.
    pub fn conversation(self, screen: &str, known: Option<&str>, looked: &mut codex::Looked) -> Self {
        match self.agent {
            Agent::Claude => self,
            Agent::Codex => codex::conversation(self, screen, known, looked),
        }
    }

    /// What its menus offer. None when it can't be asked.
    pub fn offer(&self) -> Option<Offer> {
        match self.agent {
            Agent::Claude => commands::ask(self.pid, &self.folder),
            Agent::Codex => codex::commands::offer(&self.saved),
        }
    }

    /// The other conversations of its folder, the last one first.
    pub fn past(&self, now: &str) -> Vec<Past> {
        match self.agent {
            Agent::Claude => past::saved(&self.saved, now),
            Agent::Codex => codex::past(&self.saved, &self.folder, now),
        }
    }
}

/// The agent among these processes. `closely` also finds one with its files in a folder that Tern doesn't know of.
pub fn agent(pids: &[u32], closely: bool) -> Option<Agent> {
    let claude = |closely| home(pids, closely).map(|_| Agent::Claude);
    let codex = || pids.iter().any(|pid| codex::is_running(*pid)).then_some(Agent::Codex);
    // What takes the closer look comes last.
    claude(false).or_else(codex).or_else(|| claude(closely))
}

pub fn running(pids: &[u32]) -> Option<Running> {
    let claude = |closely| claude(&home(pids, closely)?, pids);
    let codex = || pids.iter().find_map(|pid| codex::running(*pid));
    claude(false).or_else(codex).or_else(|| claude(true))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionFile {
    session_id: String,
    cwd: PathBuf,
    #[serde(default)]
    status: String,
}

/// The variable that gives Claude Code another folder than ~/.claude for its files.
const FOLDER: &str = "CLAUDE_CONFIG_DIR";
/// The most processes of a terminal asked for that variable. Claude Code runs as one, or behind a script or two.
const ASKED: usize = 8;

/// Claude Code's own folder, for the one among these processes. None when there is none. It may have been given a folder
/// that Tern, opened from the Dock, knows nothing of; `closely` asks the processes for it.
fn home(pids: &[u32], closely: bool) -> Option<PathBuf> {
    let usual = std::env::var_os(FOLDER).map_or_else(|| crate::paths::home().join(".claude"), PathBuf::from);
    if is_running(&usual, pids) {
        return Some(usual);
    }
    let own = |pid: &u32| crate::procinfo::env_var(*pid, FOLDER).map(PathBuf::from).filter(|home| is_running(home, &[*pid]));
    pids.iter().take(ASKED).filter(|_| closely).find_map(own)
}

fn session_file(home: &Path, pid: u32) -> PathBuf {
    home.join("sessions").join(format!("{pid}.json"))
}

/// Whether one of these processes is a Claude Code that is ready to talk: it isn't while it asks whether to trust a
/// folder.
fn is_running(home: &Path, pids: &[u32]) -> bool {
    pids.iter().any(|pid| session_file(home, *pid).is_file())
}

/// The Claude Code among these processes.
fn claude(home: &Path, pids: &[u32]) -> Option<Running> {
    let read = |pid: &u32| Some((*pid, serde_json::from_str::<SessionFile>(&std::fs::read_to_string(session_file(home, *pid)).ok()?).ok()?));
    let (pid, session) = pids.iter().find_map(read)?;
    // It names a file, so nothing but the letters, digits and hyphens it is made of.
    if session.session_id.is_empty() || !session.session_id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return None;
    }
    let name = format!("{}.jsonl", session.session_id);
    let projects = home.join("projects");
    let folder: String = session.cwd.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    // A conversation stays in the folder it began in, also when Claude moves to another.
    let elsewhere = || std::fs::read_dir(&projects).ok()?.flatten().map(|dir| dir.path().join(&name)).find(|file| file.is_file());
    let saved = projects.join(folder);
    let file = Some(saved.join(&name)).filter(|file| file.is_file()).or_else(elsewhere);
    Some(Running {
        agent: Agent::Claude,
        pid,
        folder: session.cwd,
        saved,
        id: session.session_id,
        file,
        waiting: session.status == "waiting",
        busy: session.status == "busy",
        idle: session.status == "idle",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_conversation_of_a_process() {
        let home = std::env::temp_dir().join(format!("tern-find-{}", std::process::id()));
        let write = |path: &str, text: &str| {
            let path = home.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        let session = |id: &str, status: &str| format!(r#"{{"pid":7,"sessionId":"{id}","cwd":"/Users/me/my.app","status":"{status}","more":[1]}}"#);
        write("sessions/7.json", &session("aa-1", "idle"));
        assert!(is_running(&home, &[3, 7]) && !is_running(&home, &[3]));
        assert_eq!(claude(&home, &[3]), None, "another program");
        let saved = home.join("projects/-Users-me-my-app");
        let now = |id: &str, waiting| {
            Some(Running {
                agent: Agent::Claude,
                pid: 7,
                folder: "/Users/me/my.app".into(),
                saved: saved.clone(),
                id: id.into(),
                file: None,
                waiting,
                busy: false,
                idle: !waiting,
            })
        };
        assert_eq!(claude(&home, &[3, 7]), now("aa-1", false), "nothing asked yet");
        write("projects/-Users-me-other/aa-1.jsonl", "");
        assert_eq!(claude(&home, &[7]).unwrap().file, Some(home.join("projects/-Users-me-other/aa-1.jsonl")), "Claude moved to another folder");
        write("projects/-Users-me-my-app/aa-1.jsonl", "");
        assert_eq!(claude(&home, &[7]).unwrap().file, Some(home.join("projects/-Users-me-my-app/aa-1.jsonl")));
        write("sessions/7.json", &session("bb-2", "waiting"));
        assert_eq!(claude(&home, &[7]), now("bb-2", true), "after /clear");
        for broken in ["", "{", &session("../../etc/x", "idle"), &session("", "idle")] {
            write("sessions/7.json", broken);
            assert_eq!(claude(&home, &[7]), None, "{broken}");
        }
        std::fs::remove_dir_all(&home).unwrap();
    }
}
