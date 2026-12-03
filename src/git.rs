//! Reading git: repository root and branch for a folder, `git status`, and diffs.
//! Read-only calls set GIT_OPTIONAL_LOCKS=0 so they never block a commit running in a terminal.

use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Code {
    Unchanged,
    Modified,
    TypeChanged,
    Added,
    Deleted,
    Renamed,
    Copied,
    Conflict,
    Untracked,
}

impl Code {
    fn from_char(c: char) -> Self {
        match c {
            'M' => Code::Modified,
            'T' => Code::TypeChanged,
            'A' => Code::Added,
            'D' => Code::Deleted,
            'R' => Code::Renamed,
            'C' => Code::Copied,
            'U' => Code::Conflict,
            '?' => Code::Untracked,
            _ => Code::Unchanged,
        }
    }

    pub fn letter(self) -> &'static str {
        match self {
            Code::Modified | Code::TypeChanged => "M",
            Code::Added => "A",
            Code::Deleted => "D",
            Code::Renamed => "R",
            Code::Copied => "C",
            Code::Conflict => "U",
            Code::Untracked => "N",
            Code::Unchanged => " ",
        }
    }

    pub fn describe(self) -> &'static str {
        match self {
            Code::Modified => "Modified",
            Code::TypeChanged => "Type changed",
            Code::Added => "Added",
            Code::Deleted => "Deleted",
            Code::Renamed => "Renamed",
            Code::Copied => "Copied",
            Code::Conflict => "Conflict",
            Code::Untracked => "New file",
            Code::Unchanged => "Unchanged",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Tracked,
    Untracked,
    Conflict,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FileStatus {
    /// Relative to the repository root, with forward slashes.
    pub path: String,
    pub orig_path: Option<String>,
    pub index: Code,
    pub worktree: Code,
    pub kind: Kind,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Status {
    pub root: PathBuf,
    pub branch: Option<String>,
    pub detached: bool,
    pub commit: Option<String>,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub files: Vec<FileStatus>,
}

/// Parse `git status --porcelain=v2 --branch -z`. Records are NUL-separated; a rename or copy
/// record ('2') is followed by its original path.
pub fn parse_porcelain_v2(output: &str, root: &Path) -> Status {
    let mut s = Status { root: root.to_path_buf(), ..Default::default() };
    let mut records = output.split('\0');
    while let Some(rec) = records.next() {
        if rec.is_empty() {
            continue;
        }
        if let Some(header) = rec.strip_prefix("# ") {
            let (key, val) = header.split_once(' ').unwrap_or((header, ""));
            match key {
                "branch.oid" => s.commit = (val != "(initial)").then(|| val.to_string()),
                "branch.head" if val == "(detached)" => s.detached = true,
                "branch.head" => s.branch = Some(val.to_string()),
                "branch.upstream" => s.upstream = Some(val.to_string()),
                "branch.ab" => {
                    let mut it = val.split(' ');
                    s.ahead = it.next().and_then(|a| a.strip_prefix('+')).and_then(|n| n.parse().ok()).unwrap_or(0);
                    s.behind = it.next().and_then(|b| b.strip_prefix('-')).and_then(|n| n.parse().ok()).unwrap_or(0);
                }
                _ => {}
            }
            continue;
        }
        let fields: Vec<&str> = rec.split(' ').collect();
        let xy = |i: usize| -> (Code, Code) {
            let mut c = fields.get(i).copied().unwrap_or("..").chars();
            (Code::from_char(c.next().unwrap_or('.')), Code::from_char(c.next().unwrap_or('.')))
        };
        let rest = |from: usize| fields.get(from..).map(|f| f.join(" ")).unwrap_or_default();
        match rec.as_bytes()[0] {
            b'1' => {
                let (index, worktree) = xy(1);
                s.files.push(FileStatus { path: rest(8), orig_path: None, index, worktree, kind: Kind::Tracked });
            }
            b'2' => {
                let (index, worktree) = xy(1);
                let orig = records.next().map(str::to_string);
                s.files.push(FileStatus { path: rest(9), orig_path: orig, index, worktree, kind: Kind::Tracked });
            }
            b'u' => {
                let (index, worktree) = xy(1);
                s.files.push(FileStatus { path: rest(10), orig_path: None, index, worktree, kind: Kind::Conflict });
            }
            b'?' => s.files.push(FileStatus {
                path: rec[2..].to_string(),
                orig_path: None,
                index: Code::Untracked,
                worktree: Code::Untracked,
                kind: Kind::Untracked,
            }),
            _ => {} // '!' ignored files
        }
    }
    s
}

#[derive(Debug, Default, PartialEq)]
pub struct Groups {
    pub conflicts: Vec<FileStatus>,
    pub staged: Vec<FileStatus>,
    pub changes: Vec<FileStatus>,
    pub untracked: Vec<FileStatus>,
}

/// Split files into the git panel's sections. A file can be both staged and changed.
pub fn group(files: &[FileStatus]) -> Groups {
    let mut g = Groups::default();
    for f in files {
        match f.kind {
            Kind::Conflict => g.conflicts.push(f.clone()),
            Kind::Untracked => g.untracked.push(f.clone()),
            Kind::Tracked => {
                if f.index != Code::Unchanged {
                    g.staged.push(f.clone());
                }
                if f.worktree != Code::Unchanged {
                    g.changes.push(f.clone());
                }
            }
        }
    }
    for list in [&mut g.conflicts, &mut g.staged, &mut g.changes, &mut g.untracked] {
        list.sort_by(|a, b| a.path.cmp(&b.path));
    }
    g
}

fn git(dir: &Path) -> Command {
    let mut c = Command::new("git");
    c.arg("-C").arg(dir).env("GIT_OPTIONAL_LOCKS", "0").env("LC_ALL", "C");
    c
}

/// Repository root and branch (or short commit when detached), in one call.
pub fn head(dir: &Path) -> (Option<PathBuf>, Option<String>) {
    let Ok(out) = git(dir).args(["rev-parse", "--show-toplevel", "--abbrev-ref", "HEAD"]).output() else {
        return (None, None);
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let mut lines = text.lines();
    let root = lines.next().filter(|l| l.starts_with('/')).map(PathBuf::from);
    let Some(root) = root else { return (None, None) };
    if !out.status.success() {
        return (Some(root), None); // a new repository has no commits yet
    }
    match lines.next() {
        Some(name) if !name.is_empty() && name != "HEAD" => (Some(root), Some(name.to_string())),
        _ => {
            let sha = git(dir).args(["rev-parse", "--short", "HEAD"]).output().ok();
            let sha = sha.filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
            (Some(root), sha)
        }
    }
}

pub fn status(root: &Path) -> Option<Status> {
    let out = git(root)
        .args(["status", "--porcelain=v2", "--branch", "-z", "--untracked-files=all"])
        .output()
        .ok()?;
    out.status.success().then(|| parse_porcelain_v2(&String::from_utf8_lossy(&out.stdout), root))
}

/// Unified diff for one file: staged changes (index vs last commit) or unstaged ones
/// (working tree vs index).
pub fn diff(root: &Path, file: &FileStatus, staged: bool) -> Option<String> {
    let mut c = git(root);
    c.args(["diff", "--no-color", "--no-ext-diff", "-M"]);
    if staged {
        c.arg("--cached");
    }
    c.arg("--");
    if let Some(orig) = &file.orig_path {
        c.arg(orig);
    }
    c.arg(&file.path);
    let out = c.output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const NUL: &str = "\0";

    #[test]
    fn parses_branch_headers() {
        let out = ["# branch.oid 1234abcd", "# branch.head main", "# branch.upstream origin/main", "# branch.ab +2 -3", ""].join(NUL);
        let s = parse_porcelain_v2(&out, Path::new("/repo"));
        assert_eq!(s.branch.as_deref(), Some("main"));
        assert_eq!(s.commit.as_deref(), Some("1234abcd"));
        assert_eq!(s.upstream.as_deref(), Some("origin/main"));
        assert_eq!((s.ahead, s.behind), (2, 3));
        assert!(!s.detached);
    }

    #[test]
    fn handles_detached_and_initial() {
        let s = parse_porcelain_v2(&["# branch.oid (initial)", "# branch.head (detached)", ""].join(NUL), Path::new("/r"));
        assert_eq!(s.commit, None);
        assert_eq!(s.branch, None);
        assert!(s.detached);
    }

    #[test]
    fn parses_entries_with_spaces_renames_conflicts_untracked() {
        let out = [
            "# branch.head main",
            "1 .M N... 100644 100644 100644 abc abc src/app file.ts",
            "1 A. N... 000000 100644 100644 000 abc new.txt",
            "2 R. N... 100644 100644 100644 abc abc R100 docs/new name.md",
            "docs/old name.md",
            "u UU N... 100644 100644 100644 100644 a b c conflicted.ts",
            "? untracked dir/file.txt",
            "! ignored.log",
            "",
        ]
        .join(NUL);
        let s = parse_porcelain_v2(&out, Path::new("/r"));
        let got: Vec<_> = s.files.iter().map(|f| (f.path.as_str(), f.orig_path.as_deref(), f.index, f.worktree, f.kind)).collect();
        assert_eq!(
            got,
            vec![
                ("src/app file.ts", None, Code::Unchanged, Code::Modified, Kind::Tracked),
                ("new.txt", None, Code::Added, Code::Unchanged, Kind::Tracked),
                ("docs/new name.md", Some("docs/old name.md"), Code::Renamed, Code::Unchanged, Kind::Tracked),
                ("conflicted.ts", None, Code::Conflict, Code::Conflict, Kind::Conflict),
                ("untracked dir/file.txt", None, Code::Untracked, Code::Untracked, Kind::Untracked),
            ]
        );
    }

    #[test]
    fn groups_files() {
        let s = parse_porcelain_v2(
            &[
                "1 MM N... 100644 100644 100644 a b both.ts",
                "1 .D N... 100644 100644 000000 a b gone.ts",
                "1 A. N... 000000 100644 100644 0 b added.ts",
                "? zz.txt",
                "? aa.txt",
                "u AA N... 1 1 1 1 a b c c.ts",
                "",
            ]
            .join(NUL),
            Path::new("/r"),
        );
        let g = group(&s.files);
        let names = |l: &Vec<FileStatus>| l.iter().map(|f| f.path.clone()).collect::<Vec<_>>();
        assert_eq!(names(&g.staged), vec!["added.ts", "both.ts"]);
        assert_eq!(names(&g.changes), vec!["both.ts", "gone.ts"]);
        assert_eq!(names(&g.untracked), vec!["aa.txt", "zz.txt"]);
        assert_eq!(names(&g.conflicts), vec!["c.ts"]);
    }
}
