//! A login shell on a Unix pty. The system says which folder it is in and what it has in front.

use std::collections::HashMap;
use std::os::fd::{AsRawFd, OwnedFd};
use std::path::{Path, PathBuf};

use alacritty_terminal::event::WindowSize;
use alacritty_terminal::tty::{self, Pty};

use super::Prompt;
use crate::procinfo;

pub fn default_shell() -> String {
    std::env::var("SHELL").ok().filter(|s| Path::new(s).exists()).unwrap_or_else(|| "/bin/zsh".into())
}

/// Whether the shell takes a backslash for a slash.
pub fn takes_backslashes() -> bool {
    false
}

pub struct Shell {
    pid: u32,
    /// A duplicate of the pty's controlling side, to ask which program is in the foreground.
    controller: OwnedFd,
    name: String,
}

impl Shell {
    pub fn start(folder: &Path, size: WindowSize, mut env: HashMap<String, String>, _: Prompt) -> anyhow::Result<(Pty, Shell)> {
        if std::env::var_os("LANG").is_none() {
            env.insert("LANG".to_string(), "en_US.UTF-8".to_string());
        }
        let shell = default_shell();
        let options = tty::Options {
            // A login shell, like Terminal.app, so profiles and PATH are set up.
            shell: Some(tty::Shell::new(shell.clone(), vec!["-l".to_string()])),
            working_directory: Some(folder.to_path_buf()),
            drain_on_exit: false,
            env,
        };
        let pty = tty::new(&options, size, 0)?;
        let controller: OwnedFd = pty.file().try_clone()?.into();
        let shell = Shell { pid: pty.child().id(), controller, name: crate::paths::file_name(Path::new(&shell)) };
        Ok((pty, shell))
    }

    /// Bytes are on their way to it. The system knows what comes of them.
    pub fn typed(&self, _: &[u8]) {}

    /// The shell's current folder.
    pub fn cwd(&self) -> Option<PathBuf> {
        procinfo::cwd(self.pid)
    }

    /// The program running in the foreground, or None when the shell is at its prompt.
    pub fn foreground(&self) -> Option<String> {
        let name = procinfo::process_name(self.group()?)?;
        let name = name.trim_start_matches('-').to_string();
        (name != self.name && name != "login").then_some(name)
    }

    /// The processes in the foreground, the one that leads them first. None when the shell is at its prompt.
    pub fn foreground_pids(&self) -> Vec<u32> {
        let Some(group) = self.group().filter(|group| *group != self.pid) else { return vec![] };
        let mut pids = procinfo::group_pids(group);
        pids.sort_by_key(|pid| *pid != group);
        pids
    }

    /// Whether typing reaches a program. Unlike `foreground`, this sees one run by a script in the shell's own language.
    pub fn runs_program(&self) -> bool {
        let other = |group| group != self.pid && procinfo::group_names(group).iter().any(|n| n.trim_start_matches('-') != self.name);
        self.foreground().is_some() || self.group().is_some_and(other)
    }

    /// Ctrl+L, which clears the screen.
    pub fn clearing(&self) -> &'static [u8] {
        b"\x0c"
    }

    fn group(&self) -> Option<u32> {
        procinfo::foreground_group(self.controller.as_raw_fd())
    }
}
