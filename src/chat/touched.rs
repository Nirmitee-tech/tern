//! Which files a command changed, when Claude Code doesn't say (it does only in some of its modes): those that differ
//! from the last commit, or in a folder without git all of them, and that were last touched while the command ran.

use std::cell::OnceCell;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::transcript::{Edit, Kind};
use crate::{git, paths};

/// The most files looked at in a folder without git, and the most said of one command.
const LOOKED_AT: usize = 20_000;
const MOST: usize = 200;
/// How long the looking may take. In a huge folder the chat goes on without it, rather than wait and show nothing new.
const LONGEST: Duration = Duration::from_secs(3);

/// The files of a folder that may have been changed, looked up once and only when they are asked for.
pub struct Files {
    folder: PathBuf,
    files: OnceCell<Vec<File>>,
}

struct File {
    path: PathBuf,
    /// When it was last touched, in milliseconds. Of one that is gone, when something last came to or left its folder.
    at: u64,
    kind: Kind,
}

impl Files {
    pub fn of(folder: PathBuf) -> Self {
        Files { folder, files: OnceCell::new() }
    }

    /// What `command` changed between two moments.
    pub fn changed(&self, command: &str, from: u64, to: u64) -> Vec<Edit> {
        let files = self.files.get_or_init(|| in_time(&self.folder, look, LONGEST));
        let by_it = files.iter().filter(|file| (from..=to).contains(&file.at) && (file.kind != Kind::Deleted || removes(command, &self.folder, &file.path)));
        by_it.take(MOST).map(|file| Edit { path: file.path.clone(), line: None, lines: None, kind: file.kind }).collect()
    }
}

/// The words that remove or move files. PowerShell and cmd don't mind how they are written.
const REMOVES: &[&str] = &["rm", "mv", "unlink", "remove", "rmtree"];
const REMOVES_ON_WINDOWS: &[&str] = &["del", "erase", "move", "ren", "rename", "rd", "rmdir", "ri", "mi"];

/// Whether a command that ran in `folder` may have removed or moved this file, which is gone. That something left its
/// folder then says too little: the file may have been gone before. So the command has to name it, or a folder it was in.
fn removes(command: &str, folder: &Path, file: &Path) -> bool {
    let there = |word: &str| REMOVES_ON_WINDOWS.iter().chain(REMOVES).any(|known| word.eq_ignore_ascii_case(known));
    let removes = command.split(|c: char| !c.is_ascii_alphanumeric()).any(|word| if cfg!(windows) { there(word) } else { REMOVES.contains(&word) });
    let names = |part: &std::ffi::OsStr| part.to_str().is_some_and(|name| command.contains(name));
    removes && (command.contains('*') || file.strip_prefix(folder).unwrap_or(file).iter().any(names))
}

/// This process ends soon, and what is still looking ends with it.
fn in_time(folder: &Path, look: fn(&Path) -> Vec<File>, longest: Duration) -> Vec<File> {
    let (found, files) = mpsc::channel();
    let folder = folder.to_path_buf();
    std::thread::spawn(move || found.send(look(&folder)));
    files.recv_timeout(longest).unwrap_or_default()
}

fn look(folder: &Path) -> Vec<File> {
    if let Some(status) = git::head(folder).0.and_then(|root| git::status(&root)) {
        let file = |f: &git::FileStatus| {
            let path = paths::in_root(&status.root, &f.path);
            let kind = if f.kind == git::Kind::Untracked || f.index == git::Code::Added { Kind::Created } else { Kind::Changed };
            touched(&path).map(|at| File { path: path.clone(), at, kind }).or_else(|| gone(&path))
        };
        // Moved, git may name both as one.
        let before = status.files.iter().filter_map(|f| gone(&paths::in_root(&status.root, f.orig_path.as_ref()?)));
        return status.files.iter().filter_map(file).chain(before).collect();
    }
    // Everything the user has is too much to look at.
    if folder == paths::home() {
        return vec![];
    }
    let walk = ignore::WalkBuilder::new(folder).hidden(false).require_git(false).filter_entry(|e| e.file_name() != ".git").build();
    let files = walk.flatten().take(LOOKED_AT).filter(|entry| entry.file_type().is_some_and(|t| t.is_file()));
    files.filter_map(|entry| Some(File { at: touched(entry.path())?, path: entry.into_path(), kind: Kind::Changed })).collect()
}

/// Moving a file leaves the time of its contents as it was, but not this one.
#[cfg(unix)]
fn touched(path: &Path) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    let file = path.symlink_metadata().ok()?;
    Some(file.ctime() as u64 * 1000 + file.ctime_nsec() as u64 / 1_000_000)
}

/// The same on Windows, where Rust doesn't read it yet.
#[cfg(windows)]
fn touched(path: &Path) -> Option<u64> {
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::*;
    /// From 1601, where Windows counts from, to 1970, in milliseconds.
    const SINCE_1601: u64 = 11_644_473_600_000;
    let flags = FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT;
    let file = std::fs::File::options().access_mode(FILE_READ_ATTRIBUTES).custom_flags(flags).open(path).ok()?;
    let mut times = FILE_BASIC_INFO::default();
    let size = size_of::<FILE_BASIC_INFO>() as u32;
    // SAFETY: `times` is what this asks to fill in, and `size` its size.
    let told = unsafe { GetFileInformationByHandleEx(file.as_raw_handle(), FileBasicInfo, (&raw mut times).cast(), size) } != 0;
    (times.ChangeTime as u64 / 10_000).checked_sub(SINCE_1601).filter(|_| told)
}

fn since_1970(time: SystemTime) -> Option<u64> {
    Some(time.duration_since(UNIX_EPOCH).ok()?.as_millis() as u64)
}

fn gone(path: &Path) -> Option<File> {
    let folder = path.ancestors().skip(1).find_map(|folder| folder.metadata().ok()).filter(|_| path.symlink_metadata().is_err())?;
    Some(File { path: path.into(), at: since_1970(folder.modified().ok()?)?, kind: Kind::Deleted })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn now() -> u64 {
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as u64
    }

    /// Git for Windows brings one, next to where it keeps its commands.
    fn shell() -> PathBuf {
        if cfg!(not(windows)) {
            return "/bin/sh".into();
        }
        let out = Command::new("git").arg("--exec-path").output().unwrap();
        Path::new(String::from_utf8_lossy(&out.stdout).trim()).ancestors().nth(3).unwrap().join("bin/sh.exe")
    }

    /// The files changed by a shell command, as "a.txt Changed", after another was changed before it.
    fn run(folder: &Path, command: &str) -> Vec<String> {
        std::fs::write(folder.join("before.txt"), "changed before").unwrap();
        std::thread::sleep(Duration::from_millis(20));
        let from = now();
        assert!(Command::new(shell()).arg("-c").arg(command).current_dir(folder).status().unwrap().success());
        let to = now();
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(folder.join("after.txt"), "changed after").unwrap();
        let name = |edit: Edit| format!("{} {:?}", paths::slashed(edit.path.strip_prefix(folder).unwrap()), edit.kind);
        let mut names: Vec<String> = Files::of(folder.to_path_buf()).changed(command, from, to).into_iter().map(name).collect();
        names.sort();
        names
    }

    #[test]
    fn a_slow_folder_is_given_up() {
        let one = |folder: &Path| vec![File { path: folder.into(), at: 1, kind: Kind::Changed }];
        assert_eq!(in_time(Path::new("/a"), one, Duration::from_secs(5)).len(), 1);
        let slow = |_: &Path| {
            std::thread::sleep(Duration::from_secs(2));
            vec![File { path: "/a".into(), at: 1, kind: Kind::Changed }]
        };
        assert_eq!(in_time(Path::new("/a"), slow, Duration::from_millis(20)).len(), 0);
    }

    #[test]
    fn a_command_that_removes_names_the_file() {
        let removes = |command: &str| super::removes(command, Path::new("/p"), Path::new("/p/src/old.rs"));
        assert!(removes("rm src/old.rs") && removes("mv src/*.rs lib"));
        assert!(!removes("cat src/old.rs") && !removes("rm lib/new.rs"));
        assert_eq!(removes(r"Remove-Item src\old.rs") && removes(r"del src\old.rs"), cfg!(windows));
    }

    #[test]
    fn files_touched_while_a_command_ran() {
        let folder = paths::temp().join(format!("tern-touched-{}", std::process::id()));
        let git = |args: &[&str]| {
            assert!(
                Command::new("git").arg("-C").arg(&folder).args(["-c", "user.name=t", "-c", "user.email=t@t"]).args(args).output().unwrap().status.success()
            )
        };
        std::fs::create_dir_all(folder.join("src")).unwrap();
        for name in ["a.txt", "b.txt", "before.txt", "after.txt", "gone.txt", "src/old.txt", "src/c.txt"] {
            std::fs::write(folder.join(name), format!("{name}\n")).unwrap();
        }
        assert_eq!(run(&folder, "echo x > a.txt; echo x > src/new.txt"), ["a.txt Changed", "src/new.txt Changed"], "without git");
        std::fs::remove_file(folder.join("src/new.txt")).unwrap();
        git(&["init", "-q"]);
        git(&["add", "."]);
        git(&["commit", "-qm", "first"]);
        std::fs::remove_file(folder.join("gone.txt")).unwrap();
        assert_eq!(run(&folder, "echo y >> a.txt; echo x > new.txt; cat b.txt"), ["a.txt Changed", "new.txt Created"], "not one that was gone before");
        assert_eq!(run(&folder, "mv src/old.txt src/moved.txt"), ["src/moved.txt Created", "src/old.txt Deleted"]);
        assert_eq!(run(&folder, "rm -r src"), ["src/c.txt Deleted", "src/old.txt Deleted"]);
        assert_eq!(run(&folder, "true"), [""; 0]);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
