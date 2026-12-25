//! The conversations a folder has saved, to go back to: what /resume lists in the terminal.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::time::UNIX_EPOCH;

use serde_json::Value;

/// The most listed. The terminal has them all.
const MOST: usize = 60;
/// How much of the end of a file is read for its title, which Claude Code saves again with each turn.
const END: u64 = 256 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub struct Past {
    pub id: String,
    pub title: String,
    /// When something was last said in it, in milliseconds since 1970.
    pub at: u64,
}

/// The conversations saved in a folder of Claude Code's, the last one first, without the one that goes on now.
pub fn saved(folder: &Path, now: &str) -> Vec<Past> {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten().filter_map(|entry| {
        let id = entry.file_name().to_str()?.strip_suffix(".jsonl")?.to_string();
        // It is typed into the terminal.
        let plain = !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
        let at = entry.metadata().ok()?.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_millis() as u64;
        (plain && id != now).then(|| (at, id, entry.path()))
    });
    let mut files: Vec<_> = files.collect();
    files.sort_by(|a, b| b.cmp(a));
    files.into_iter().filter_map(|(at, id, path)| Some(Past { title: title(&end(&path)?)?, id, at })).take(MOST).collect()
}

fn end(path: &Path) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let length = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(length.saturating_sub(END))).ok()?;
    let mut end = vec![];
    file.take(END).read_to_end(&mut end).ok()?;
    Some(String::from_utf8_lossy(&end).into_owned())
}

/// The name the user gave it, else the one Claude Code did, else what was last asked. None when nothing was.
fn title(end: &str) -> Option<String> {
    let last = |kind: &str, key: &str| {
        // Only the lines that may be it: others are long.
        let lines = end.lines().rev().filter(|line| line.contains(kind)).filter_map(|line| serde_json::from_str::<Value>(line).ok());
        let mut titles = lines.filter(|v| v["type"] == kind).filter_map(|v| v[key].as_str().map(|text| text.split_whitespace().collect::<Vec<_>>().join(" ")));
        titles.find(|title| !title.is_empty())
    };
    last("custom-title", "customTitle").or_else(|| last("ai-title", "aiTitle")).or_else(|| last("last-prompt", "lastPrompt"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};

    #[test]
    fn conversations_of_a_folder() {
        let folder = std::env::temp_dir().join(format!("tern-past-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("a1").join("subagents")).unwrap();
        let long = format!("{{\"type\":\"user\",\"text\":\"{}\"}}\n", "é".repeat(END as usize / 2 + 1));
        let save = |name: &str, age: u64, text: &str| {
            std::fs::write(folder.join(name), text).unwrap();
            File::options().write(true).open(folder.join(name)).unwrap().set_modified(SystemTime::now() - Duration::from_secs(age)).unwrap();
        };
        save(
            "a1.jsonl",
            50,
            "{\"type\":\"ai-title\",\"aiTitle\":\"First\"}\n{\"type\":\"ai-title\",\"aiTitle\":\"Fix the login\"}\n{\"type\":\"last-prompt\",\"lastPrompt\":\"x\"}\n",
        );
        save("a2.jsonl", 10, "{\"type\":\"custom-title\",\"customTitle\":\"My talk\"}\n{\"type\":\"ai-title\",\"aiTitle\":\"Other\"}\n");
        save("a3.jsonl", 30, &format!("{long}{{\"type\":\"last-prompt\",\"lastPrompt\":\"and\\n  now?\"}}\n"));
        save("now.jsonl", 1, "{\"type\":\"ai-title\",\"aiTitle\":\"This one\"}\n");
        save("empty.jsonl", 2, "{\"type\":\"mode\",\"mode\":\"normal\"}\nnot JSON about an ai-title\n");
        save("b c.jsonl", 3, "{\"type\":\"ai-title\",\"aiTitle\":\"Not an id\"}\n");
        save("notes.txt", 4, "");
        let found = saved(&folder, "now");
        let found: Vec<_> = found.iter().map(|past| (past.id.as_str(), past.title.as_str())).collect();
        assert_eq!(found, [("a2", "My talk"), ("a3", "and now?"), ("a1", "Fix the login")]);
        assert_eq!(saved(&folder.join("none"), "now"), []);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
