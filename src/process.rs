//! Starting the programs Tern runs unseen, such as git and formatters, and finding them.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};

/// A program that runs unseen: Windows would open a console window for each one.
#[cfg(windows)]
pub fn command(program: impl AsRef<OsStr>) -> Command {
    use std::os::windows::process::CommandExt;
    let mut command = Command::new(program);
    command.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    command
}

#[cfg(not(windows))]
pub fn command(program: impl AsRef<OsStr>) -> Command {
    Command::new(program)
}

/// Stop a program that takes too long. On Windows it may be a batch file, and what that runs would go on.
pub fn stop(child: &mut Child) {
    if cfg!(windows) {
        let _ = command("taskkill").args(["/t", "/f", "/pid", &child.id().to_string()]).output();
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// The program called `name` in the first of these folders that has it.
pub fn find<P: AsRef<Path>>(name: &str, dirs: impl IntoIterator<Item = P>) -> Option<PathBuf> {
    dirs.into_iter().find_map(|dir| in_folder(dir.as_ref(), name))
}

#[cfg(unix)]
fn in_folder(dir: &Path, name: &str) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join(name);
    std::fs::metadata(&path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0).then_some(path)
}

/// npm installs its programs as .cmd files, next to a script for other shells that has no extension.
#[cfg(windows)]
fn in_folder(dir: &Path, name: &str) -> Option<PathBuf> {
    ["exe", "cmd", "bat"].iter().map(|kind| dir.join(format!("{name}.{kind}"))).find(|path| path.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_a_program_in_the_first_folder_that_has_it() {
        let top = std::env::temp_dir().join(format!("tern-process-{}", std::process::id()));
        let file = if cfg!(windows) { "tool.cmd" } else { "tool" };
        for dir in ["empty", "one", "two"] {
            std::fs::create_dir_all(top.join(dir)).unwrap();
        }
        for dir in ["one", "two"] {
            std::fs::write(top.join(dir).join(file), "").unwrap();
            #[cfg(unix)]
            std::fs::set_permissions(top.join(dir).join(file), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        }
        std::fs::write(top.join("empty/tool.txt"), "").unwrap();
        let dirs = ["empty", "one", "two"].map(|dir| top.join(dir));
        assert_eq!(find("tool", &dirs), Some(top.join("one").join(file)));
        assert_eq!(find("other", &dirs), None);
        std::fs::remove_dir_all(&top).unwrap();
    }
}
