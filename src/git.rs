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
    let out = git(root).args(["status", "--porcelain=v2", "--branch", "-z", "--untracked-files=all"]).output().ok()?;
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

// ---------- history ----------

/// A label on a commit: a local or remote branch, or a tag.
#[derive(Debug, Clone, PartialEq)]
pub enum RefLabel {
    /// A local branch; `head` when it is the checked-out one.
    Branch {
        name: String,
        head: bool,
    },
    Remote(String),
    Tag(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Commit {
    pub hash: String,
    pub parents: Vec<String>,
    pub refs: Vec<RefLabel>,
    /// The checked-out commit (also when detached).
    pub is_head: bool,
    pub author: String,
    /// Seconds since the Unix epoch.
    pub time: i64,
    pub subject: String,
}

const LOG_FORMAT: &str = "--format=%H%x1f%P%x1f%D%x1f%an%x1f%at%x1f%s%x1e";

/// Parse `git log` output written with `LOG_FORMAT`.
pub fn parse_log(out: &str) -> Vec<Commit> {
    out.split('\x1e')
        .filter_map(|rec| {
            let rec = rec.trim_start_matches('\n');
            let mut f = rec.split('\x1f');
            let hash = f.next().filter(|h| !h.is_empty())?.to_string();
            let parents = f.next()?.split_whitespace().map(String::from).collect();
            let (refs, is_head) = parse_decorations(f.next()?);
            let author = f.next()?.to_string();
            let time = f.next()?.parse().unwrap_or(0);
            let subject = f.next().unwrap_or("").to_string();
            Some(Commit { hash, parents, refs, is_head, author, time, subject })
        })
        .collect()
}

/// Full decorations (`git log --decorate=full`), such as
/// `HEAD -> refs/heads/main, refs/remotes/origin/main, refs/remotes/origin/HEAD, tag: refs/tags/v1`,
/// into labels, and whether HEAD is here.
fn parse_decorations(d: &str) -> (Vec<RefLabel>, bool) {
    let mut refs = vec![];
    let mut head = false;
    for part in d.split(", ").map(str::trim).filter(|p| !p.is_empty()) {
        let (part, is_head) = match part.strip_prefix("HEAD -> ") {
            Some(rest) => (rest, true),
            None => (part, false),
        };
        head |= is_head || part == "HEAD";
        if let Some(name) = part.strip_prefix("refs/heads/") {
            refs.push(RefLabel::Branch { name: name.to_string(), head: is_head });
        } else if let Some(tag) = part.strip_prefix("tag: refs/tags/") {
            refs.push(RefLabel::Tag(tag.to_string()));
        } else if let Some(name) = part.strip_prefix("refs/remotes/") {
            // origin/HEAD only says which branch the remote defaults to.
            if !name.ends_with("/HEAD") {
                refs.push(RefLabel::Remote(name.to_string()));
            }
        }
    }
    // A remote branch at the same commit as its local branch adds nothing: keep the local one.
    let locals: Vec<String> = refs.iter().filter_map(|r| if let RefLabel::Branch { name, .. } = r { Some(name.clone()) } else { None }).collect();
    refs.retain(|r| !matches!(r, RefLabel::Remote(name) if name.split_once('/').is_some_and(|(_, b)| locals.iter().any(|l| l == b))));
    // The checked-out branch first, then other local branches, tags and remote branches.
    refs.sort_by_key(|r| match r {
        RefLabel::Branch { head: true, .. } => 0,
        RefLabel::Branch { .. } => 1,
        RefLabel::Tag(_) => 2,
        RefLabel::Remote(_) => 3,
    });
    (refs, head)
}

/// The newest `limit` commits of every branch, remote branch and tag (and a detached HEAD), newest
/// first, children before their parents.
pub fn log(root: &Path, limit: usize) -> Vec<Commit> {
    let n = format!("-n{limit}");
    let run = |head: bool| {
        let mut c = git(root);
        c.args(["log", "--topo-order", "--decorate=full", "--branches", "--remotes", "--tags", &n, LOG_FORMAT]);
        if head {
            c.arg("HEAD");
        }
        c.output().ok().filter(|o| o.status.success())
    };
    // HEAD fails in a repository without commits; then show what the branches have, if anything.
    let out = run(true).or_else(|| run(false));
    out.map(|o| parse_log(&String::from_utf8_lossy(&o.stdout))).unwrap_or_default()
}

/// One line segment of the commit graph within a row. Columns are lanes; `y` is 0 at the top of the
/// row, 1 in the middle (where commits sit) and 2 at the bottom.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Segment {
    pub from: (usize, u8),
    pub to: (usize, u8),
    pub color: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GraphRow {
    /// The lane the commit sits in, and its colour index.
    pub col: usize,
    pub color: usize,
    pub segments: Vec<Segment>,
    /// Lanes still running below this commit, with their colours (to draw under rows inserted after it).
    pub below: Vec<(usize, usize)>,
    pub width: usize,
}

/// Lays commits out in lanes: each lane waits for a commit; a commit takes the lane(s) waiting for
/// it, then its first parent continues in its lane and other parents get lanes of their own.
pub fn graph(commits: &[Commit]) -> Vec<GraphRow> {
    let mut lanes: Vec<Option<(String, usize)>> = vec![];
    let mut next_color = 0;
    let mut rows = Vec::with_capacity(commits.len());
    for c in commits {
        let mut segments = vec![];
        let mine: Vec<usize> = (0..lanes.len()).filter(|&i| lanes[i].as_ref().is_some_and(|(h, _)| *h == c.hash)).collect();
        let (col, color) = match mine.first() {
            Some(&i) => (i, lanes[i].as_ref().unwrap().1),
            None => {
                let i = lanes.iter().position(Option::is_none).unwrap_or(lanes.len());
                if i == lanes.len() {
                    lanes.push(None);
                }
                next_color += 1;
                (i, next_color - 1)
            }
        };
        // Lanes passing by, and lanes that end here.
        for (i, lane) in lanes.iter().enumerate() {
            match lane {
                Some((_, lc)) if mine.contains(&i) => segments.push(Segment { from: (i, 0), to: (col, 1), color: *lc }),
                Some((_, lc)) => segments.push(Segment { from: (i, 0), to: (i, 2), color: *lc }),
                None => {}
            }
        }
        for &i in &mine {
            lanes[i] = None;
        }
        for (k, p) in c.parents.iter().enumerate() {
            if k == 0 {
                lanes[col] = Some((p.clone(), color));
                segments.push(Segment { from: (col, 1), to: (col, 2), color });
                continue;
            }
            // A merge: join a lane already waiting for this parent, or start one.
            let target = match lanes.iter().position(|l| l.as_ref().is_some_and(|(h, _)| h == p)) {
                Some(j) => j,
                None => {
                    let j = lanes.iter().position(Option::is_none).unwrap_or(lanes.len());
                    if j == lanes.len() {
                        lanes.push(None);
                    }
                    lanes[j] = Some((p.clone(), next_color));
                    next_color += 1;
                    j
                }
            };
            let lc = lanes[target].as_ref().unwrap().1;
            segments.push(Segment { from: (col, 1), to: (target, 2), color: lc });
        }
        while lanes.last().is_some_and(Option::is_none) {
            lanes.pop();
        }
        let below = lanes.iter().enumerate().filter_map(|(i, l)| l.as_ref().map(|(_, lc)| (i, *lc))).collect();
        let width = segments.iter().map(|s| s.from.0.max(s.to.0) + 1).max().unwrap_or(1).max(col + 1);
        rows.push(GraphRow { col, color, segments, below, width });
    }
    rows
}

/// Files a commit changed, compared with its first parent (everything, for the first commit).
pub fn commit_files(root: &Path, commit: &Commit) -> Vec<FileStatus> {
    let mut c = git(root);
    match commit.parents.first() {
        Some(parent) => c.args(["diff", "--name-status", "-z", "-M", parent, &commit.hash]),
        None => c.args(["diff-tree", "-r", "--root", "--no-commit-id", "--name-status", "-z", "-M", &commit.hash]),
    };
    let Some(out) = c.output().ok().filter(|o| o.status.success()) else { return vec![] };
    parse_name_status(&String::from_utf8_lossy(&out.stdout))
}

/// `git diff --name-status -z`: a status, then the path (two paths for renames and copies).
fn parse_name_status(out: &str) -> Vec<FileStatus> {
    let mut files = vec![];
    let mut it = out.split('\0').filter(|s| !s.is_empty());
    while let Some(st) = it.next() {
        let code = Code::from_char(st.chars().next().unwrap_or('M'));
        let (orig_path, path) = if matches!(code, Code::Renamed | Code::Copied) {
            (it.next().map(String::from), it.next().unwrap_or_default().to_string())
        } else {
            (None, it.next().unwrap_or_default().to_string())
        };
        files.push(FileStatus { path, orig_path, index: code, worktree: Code::Unchanged, kind: Kind::Tracked });
    }
    files
}

/// Unified diff of one file in a commit, against the commit's first parent.
pub fn commit_diff(root: &Path, hash: &str, parent: Option<&str>, file: &FileStatus) -> Option<String> {
    let mut c = git(root);
    match parent {
        Some(p) => c.args(["diff", "--no-color", "--no-ext-diff", "-M", p, hash]),
        None => c.args(["show", "--no-color", "--no-ext-diff", "--format=", hash]),
    };
    c.arg("--");
    if let Some(orig) = &file.orig_path {
        c.arg(orig);
    }
    c.arg(&file.path);
    let out = c.output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

// ---------- branches ----------

#[derive(Debug, Clone, PartialEq)]
pub struct Branch {
    /// `main`, or `origin/feature` for a remote branch.
    pub name: String,
    pub remote: bool,
    pub current: bool,
}

/// Local branches, then remote branches that have no local branch of the same name; each most
/// recently committed first.
pub fn branches(root: &Path) -> Vec<Branch> {
    let out =
        git(root).args(["for-each-ref", "--sort=-committerdate", "--format=%(refname)%00%(refname:short)%00%(HEAD)", "refs/heads", "refs/remotes"]).output();
    let Some(out) = out.ok().filter(|o| o.status.success()) else { return vec![] };
    parse_branches(&String::from_utf8_lossy(&out.stdout))
}

fn parse_branches(out: &str) -> Vec<Branch> {
    let mut local = vec![];
    let mut remote = vec![];
    for line in out.lines() {
        let mut f = line.split('\0');
        let (Some(full), Some(short)) = (f.next(), f.next()) else { continue };
        let current = f.next() == Some("*");
        if full.starts_with("refs/heads/") {
            local.push(Branch { name: short.to_string(), remote: false, current });
        } else if full.starts_with("refs/remotes/") && !full.ends_with("/HEAD") && short.contains('/') {
            remote.push(Branch { name: short.to_string(), remote: true, current: false });
        }
    }
    remote.retain(|r| {
        let bare = r.name.split_once('/').map_or(r.name.as_str(), |(_, b)| b);
        !local.iter().any(|l| l.name == bare)
    });
    local.extend(remote);
    local
}

/// Switches to a branch; a remote branch gets a local branch that tracks it. On failure, git's
/// message.
pub fn switch(root: &Path, branch: &Branch) -> Result<(), String> {
    let mut c = Command::new("git");
    c.arg("-C").arg(root).env("LC_ALL", "C");
    if branch.remote {
        let local = branch.name.split_once('/').map_or(branch.name.as_str(), |(_, b)| b);
        c.args(["switch", "-c", local, "--track", &branch.name]);
    } else {
        c.args(["switch", &branch.name]);
    }
    let out = c.output().map_err(|e| format!("Couldn't run git: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    let msg = String::from_utf8_lossy(&out.stderr);
    let lines: Vec<&str> = msg.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    Err(if lines.is_empty() { "git couldn't switch branches.".to_string() } else { lines.join("\n") })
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

    #[test]
    fn parses_log_records_and_labels() {
        let out = "a1\x1fb1 c1\x1frefs/remotes/origin/main, refs/remotes/origin/dev, HEAD -> refs/heads/main, refs/heads/feature/login, refs/remotes/origin/HEAD, tag: refs/tags/v1\x1fAda\x1f1700000000\x1fMerge feature\x1e\nb1\x1f\x1f\x1fBo\x1f1690000000\x1fFirst\x1e\n";
        let log = parse_log(out);
        assert_eq!(log.len(), 2);
        assert_eq!(log[0].parents, vec!["b1", "c1"]);
        assert!(log[0].is_head && !log[1].is_head);
        assert_eq!(
            log[0].refs,
            vec![
                RefLabel::Branch { name: "main".into(), head: true },
                RefLabel::Branch { name: "feature/login".into(), head: false },
                RefLabel::Tag("v1".into()),
                RefLabel::Remote("origin/dev".into()),
            ]
        );
        assert_eq!((log[1].subject.as_str(), log[1].author.as_str(), log[1].time), ("First", "Bo", 1690000000));
        assert!(parse_decorations("HEAD").1);
    }

    fn commit(hash: &str, parents: &[&str]) -> Commit {
        Commit {
            hash: hash.into(),
            parents: parents.iter().map(|p| p.to_string()).collect(),
            refs: vec![],
            is_head: false,
            author: String::new(),
            time: 0,
            subject: String::new(),
        }
    }

    #[test]
    fn lays_out_a_branch_and_its_merge() {
        // m merges f into b; f and b both come from a.
        let log = [commit("m", &["b", "f"]), commit("f", &["a"]), commit("b", &["a"]), commit("a", &[])];
        let g = graph(&log);
        assert_eq!(g.iter().map(|r| r.col).collect::<Vec<_>>(), vec![0, 1, 0, 0]);
        // The merge sends a line to a new lane for f.
        assert!(g[0].segments.contains(&Segment { from: (0, 1), to: (1, 2), color: 1 }));
        // While f is drawn, the main lane passes by.
        assert!(g[1].segments.contains(&Segment { from: (0, 0), to: (0, 2), color: 0 }));
        // At a, both lanes come together.
        assert!(g[3].segments.contains(&Segment { from: (0, 0), to: (0, 1), color: 0 }));
        assert!(g[3].segments.contains(&Segment { from: (1, 0), to: (0, 1), color: 1 }));
        assert!(g[3].below.is_empty());
        assert_eq!(g[0].width, 2);
    }

    #[test]
    fn unrelated_tips_get_their_own_lanes() {
        let g = graph(&[commit("x", &["a"]), commit("y", &["a"]), commit("a", &[])]);
        assert_eq!((g[0].col, g[1].col, g[2].col), (0, 1, 0));
        assert_ne!(g[0].color, g[1].color);
        assert_eq!(g[1].below, vec![(0, 0), (1, 1)]);
    }

    #[test]
    fn parses_branches_and_hides_remotes_with_a_local_branch() {
        let out = "refs/heads/feature\0feature\0 \nrefs/heads/main\0main\0*\nrefs/remotes/origin/HEAD\0origin\0 \nrefs/remotes/origin/main\0origin/main\0 \nrefs/remotes/origin/fix\0origin/fix\0 \n";
        let b = parse_branches(out);
        assert_eq!(
            b,
            vec![
                Branch { name: "feature".into(), remote: false, current: false },
                Branch { name: "main".into(), remote: false, current: true },
                Branch { name: "origin/fix".into(), remote: true, current: false },
            ]
        );
    }

    #[test]
    fn parses_name_status_with_renames() {
        let f = parse_name_status("M\0src/a.rs\0R100\0old.rs\0new.rs\0A\0b c.txt\0");
        assert_eq!(
            f.iter().map(|f| (f.index, f.path.as_str(), f.orig_path.as_deref())).collect::<Vec<_>>(),
            vec![(Code::Modified, "src/a.rs", None), (Code::Renamed, "new.rs", Some("old.rs")), (Code::Added, "b c.txt", None),]
        );
    }

    /// Lane use on a real repository: TERN_GIT_DIR=… cargo test --release git::tests::lanes -- --ignored --nocapture
    #[test]
    #[ignore]
    fn lanes() {
        let dir = PathBuf::from(std::env::var("TERN_GIT_DIR").expect("TERN_GIT_DIR"));
        let log = log(&dir, 300);
        let g = graph(&log);
        let widest = g.iter().map(|r| r.width).max().unwrap_or(0);
        let past = g.iter().filter(|r| r.col >= 10).count();
        let head = g.iter().zip(&log).find(|(_, c)| c.is_head).map(|(r, _)| r.col);
        println!("{} commits, widest {widest} lanes, {past} commits in lane 10 or later, HEAD in lane {head:?}", log.len());
    }
}
