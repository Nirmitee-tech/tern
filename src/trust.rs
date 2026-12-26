//! Whether git may run in a folder. A repository's own settings (`.git/config`) can name programs that git starts while
//! it only reads, such as a filter during `git status`, and Tern reads as soon as a folder is shown. An unpacked archive
//! brings settings that someone else wrote. So where they name a program, git waits until the user has agreed to it.
//! Most repositories name none, and nothing is asked there.
//!
//! The user's own settings (`~/.gitconfig`) are theirs, and count as agreed to. So do a repository's hooks: git runs
//! them for a commit, a pull or a push, which the user asks for, and many projects set some up.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::{git, paths, store};

/// A program that a repository's settings name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Program {
    /// The setting, such as `filter.tidy.clean`.
    pub key: String,
    pub value: String,
}

impl Program {
    /// Its value as text to read before agreeing to it: nothing in it hides, and what is cut off is counted.
    pub fn shown(&self) -> String {
        const MOST: usize = 400;
        let hidden = |ch: char| ch.is_control() || matches!(ch, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}');
        let mut text: String = self.value.chars().take(MOST).flat_map(|ch| if hidden(ch) { ch.escape_unicode().collect() } else { vec![ch] }).collect();
        let more = self.value.chars().count().saturating_sub(MOST);
        if more > 0 {
            text.push_str(&format!("… and {more} more characters"));
        }
        text
    }
}

/// What the settings of the repository `dir` is in name and the user hasn't agreed to; nothing outside a repository.
/// None when git can't read the settings.
pub fn held(dir: &Path) -> Option<Vec<Program>> {
    let mut found = programs(dir)?;
    if !found.is_empty() {
        let place = place(dir);
        with_agreed(|agreed| {
            let known = agreed.get(&place).map(Vec::as_slice).unwrap_or_default();
            found.retain(|p| !known.contains(p));
        });
    }
    Some(found)
}

/// The user agreed to these programs in this repository. Another one in its settings, or a changed one, is asked about
/// again.
pub fn agree(dir: &Path, programs: &[Program]) -> std::io::Result<()> {
    let place = place(dir);
    with_agreed(|agreed| {
        let known = agreed.entry(place).or_default();
        for program in programs {
            if !known.contains(program) {
                known.push(program.clone());
            }
        }
        save(agreed)
    })
}

/// What the user agreed to, by repository.
type Agreed = BTreeMap<PathBuf, Vec<Program>>;

/// `f` with what the user agreed to, read from its file the first time.
fn with_agreed<R>(f: impl FnOnce(&mut Agreed) -> R) -> R {
    static AGREED: Mutex<Option<Agreed>> = Mutex::new(None);
    let mut agreed = AGREED.lock().unwrap_or_else(|e| e.into_inner());
    f(agreed.get_or_insert_with(|| std::fs::read(file()).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default()))
}

fn file() -> PathBuf {
    if cfg!(test) {
        return std::env::temp_dir().join(format!("tern-trusted-{}.json", std::process::id()));
    }
    store::data_dir().join("trusted.json")
}

/// Written for the user alone: a setting can hold a password.
fn save(agreed: &Agreed) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let file = file();
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = file.with_extension("json.tmp");
    let _ = std::fs::remove_file(&tmp);
    let mut out = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp)?;
    out.write_all(&serde_json::to_vec_pretty(agreed)?)?;
    std::fs::rename(&tmp, &file)
}

/// The folder a repository keeps its settings in, which its linked worktrees share.
fn place(dir: &Path) -> PathBuf {
    let git_dir = paths::repository_of(dir).and_then(git::git_dir).unwrap_or_else(|| dir.to_path_buf());
    let shared = std::fs::read_to_string(git_dir.join("commondir")).map(|to| git_dir.join(to.trim())).unwrap_or(git_dir);
    shared.canonicalize().unwrap_or(shared)
}

/// The programs that the repository's own settings name, and those of files they include.
fn programs(dir: &Path) -> Option<Vec<Program>> {
    let out = git::command(dir).args(["config", "--list", "--show-scope", "--includes", "-z"]).output().ok()?;
    out.status.success().then(|| parse(&String::from_utf8_lossy(&out.stdout)))
}

/// `git config --list --show-scope -z`: where a setting comes from, then its key and value with a line break between.
fn parse(out: &str) -> Vec<Program> {
    let fields: Vec<&str> = out.split('\0').collect();
    let (settings, _) = fields.as_chunks::<2>();
    let mut found = vec![];
    for [scope, setting] in settings {
        let (key, value) = setting.split_once('\n').unwrap_or((setting, ""));
        let program = Program { key: key.to_string(), value: value.to_string() };
        if matches!(*scope, "local" | "worktree") && names_a_program(key, value) && !found.contains(&program) {
            found.push(program);
        }
    }
    found
}

/// Whether git may start a program because of this setting, in one of the commands Tern runs. Left out are settings for
/// commands it never runs (aliases, merge tools), those `git.rs` overrides (editors, `diff.external`), and hooks' folder.
fn names_a_program(key: &str, value: &str) -> bool {
    let value = value.trim();
    let Some((section, rest)) = key.split_once('.') else { return false };
    let (sub, name) = rest.rsplit_once('.').map_or(("", rest), |(sub, name)| (sub, name));
    if value.is_empty() {
        return false;
    }
    match (section, name) {
        // Yes or no is about git's own watcher.
        ("core", "fsmonitor") => !["true", "yes", "on", "1", "false", "no", "off", "0"].contains(&value.to_lowercase().as_str()),
        ("core", "sshcommand" | "askpass" | "gitproxy" | "alternaterefscommand") => true,
        // A plain name, such as `osxkeychain`, is one of git's own helpers; anything else goes to a shell.
        ("credential", "helper") => !value.chars().all(|ch| ch.is_ascii_alphanumeric() || " -_=.".contains(ch)),
        ("diff", "textconv") | ("merge", "driver") | ("hook", "command") | ("gc", "recentobjectshook") => true,
        ("filter", "clean" | "smudge" | "process") => !LFS.contains(&value),
        ("gpg", "program" | "defaultkeycommand") => true,
        // Git LFS runs these from its own filter.
        ("lfs", "clean" | "smudge") => sub.starts_with("extension."),
        ("lfs", "path") => sub.starts_with("customtransfer."),
        // An address such as `ext::<command>` runs a command, once this allows it.
        ("protocol", "allow") => (sub.is_empty() || sub == "ext") && value != "never",
        ("remote", "uploadpack" | "receivepack") => true,
        ("submodule", "update") => value.starts_with('!'),
        _ => false,
    }
}

/// What `git lfs install --local` writes, in many repositories.
const LFS: [&str; 5] =
    ["git-lfs clean -- %f", "git-lfs smudge -- %f", "git-lfs smudge --skip -- %f", "git-lfs filter-process", "git-lfs filter-process --skip"];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_programs_from_other_settings() {
        for (key, value) in [
            ("core.fsmonitor", "touch x; false"),
            ("core.fsmonitor", ".git/hooks/watch"),
            ("core.sshcommand", "ssh -i key"),
            ("credential.helper", "!f() { echo password=x; }; f"),
            ("credential.helper", "store; touch x"),
            ("credential.https://example.com.helper", "/tmp/x"),
            ("diff.word.textconv", "x"),
            ("filter.a.b.clean", "x"),
            ("filter.lfs.clean", "git-lfs clean -- %f; x"),
            ("filter.x.process", "x"),
            ("gpg.program", "x"),
            ("gpg.ssh.program", "x"),
            ("hook.x.command", "x"),
            ("lfs.extension.x.clean", "x"),
            ("lfs.customtransfer.x.path", "x"),
            ("merge.x.driver", "x"),
            ("protocol.allow", "always"),
            ("protocol.ext.allow", "always"),
            ("remote.origin.uploadpack", "x"),
            ("submodule.x.update", "!x"),
        ] {
            assert!(names_a_program(key, value), "{key} = {value}");
        }
        for (key, value) in [
            ("core.fsmonitor", "true"),
            ("core.fsmonitor", "False"),
            ("core.hookspath", ".husky/_"),
            ("core.editor", "code --wait"),
            ("credential.helper", "osxkeychain"),
            ("credential.helper", "cache --timeout=3600"),
            ("credential.helper", ""),
            ("alias.st", "!git status"),
            ("diff.word.xfuncname", "x"),
            ("filter.lfs.clean", "git-lfs clean -- %f"),
            ("filter.lfs.smudge", "git-lfs smudge -- %f"),
            ("filter.lfs.process", "git-lfs filter-process"),
            ("filter.lfs.required", "true"),
            ("lfs.https://example.com/info/lfs.access", "basic"),
            ("protocol.file.allow", "always"),
            ("remote.origin.url", "git@example.com:a/b.git"),
            ("submodule.x.update", "rebase"),
            ("user.email", "t@t"),
        ] {
            assert!(!names_a_program(key, value), "{key} = {value}");
        }
    }

    #[test]
    fn shows_all_there_is_to_a_program() {
        let shown = |value: &str| Program { key: "filter.x.clean".into(), value: value.into() }.shown();
        assert_eq!(shown("tidy --quiet %f"), "tidy --quiet %f");
        assert_eq!(shown("tidy\n\u{202e}rm"), "tidy\\u{a}\\u{202e}rm");
        assert_eq!(shown(&format!("tidy{}; rm", " ".repeat(500))), format!("tidy{}… and 108 more characters", " ".repeat(396)));
    }

    #[test]
    fn reads_only_the_repositorys_own_settings() {
        let out = "global\0filter.a.clean\nmine\0local\0core.bare\nfalse\0local\0filter.b.clean\nline one\nline two\0local\0filter.c.required\0worktree\0gpg.program\nx\0command\0gpg.program\ny\0";
        let program = |key: &str, value: &str| Program { key: key.into(), value: value.into() };
        assert_eq!(parse(out), vec![program("filter.b.clean", "line one\nline two"), program("gpg.program", "x")]);
        assert_eq!(parse(""), vec![]);
    }
}
