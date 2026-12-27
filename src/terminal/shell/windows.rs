//! PowerShell, cmd or bash on a Windows pseudoconsole. Its prompt says the folder, and the list of processes what it runs.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use alacritty_terminal::event::WindowSize;
use alacritty_terminal::tty::{self, Pty};

use super::Prompt;
use crate::process;
use crate::procinfo::{self, Process};

/// Run after your profile: your prompt stays as it is, and also says the folder, as Windows Terminal's does (OSC 9;9).
const POWERSHELL: &str = "$global:TernPrompt = $function:prompt; \
    function global:prompt { & $global:TernPrompt; \
    $Host.UI.Write([string][char]27 + ']9;9;' + $ExecutionContext.SessionState.Path.CurrentFileSystemLocation.ProviderPath + [char]7) }";
/// The same for cmd, where $e is Escape and $P the folder.
const CMD: &str = r"$e]9;9;$P$e\";
/// Git's bash calls some folders by names of its own, such as /tmp, but also tells what they are to Windows.
const BASH: &str = r#"printf '\e]9;9;%s\a' "$(pwd -W 2>/dev/null || pwd)""#;

/// Your $SHELL if it is set to a program, else PowerShell 7, the PowerShell of Windows, or cmd.
pub fn default_shell() -> PathBuf {
    let var = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|path| path.is_absolute());
    let own = || var("SHELL").filter(|path| path.is_file());
    let seven = || {
        let path = std::env::var_os("PATH").unwrap_or_default();
        process::find("pwsh", std::env::split_paths(&path)).or_else(|| process::find("pwsh", [var("ProgramFiles")?.join(r"PowerShell\7")]))
    };
    let usual = || process::find("powershell", [var("SystemRoot")?.join(r"System32\WindowsPowerShell\v1.0")]);
    own().or_else(seven).or_else(usual).or_else(|| var("ComSpec")).unwrap_or_else(|| "cmd.exe".into())
}

/// The shell's name without .exe, in lower case.
fn name_of(program: &Path) -> String {
    program.file_stem().unwrap_or_default().to_string_lossy().to_ascii_lowercase()
}

/// Whether the shell takes a backslash for a slash, as PowerShell and cmd do. Git's bash and its like escape with it.
pub fn takes_backslashes() -> bool {
    static TAKES: OnceLock<bool> = OnceLock::new();
    *TAKES.get_or_init(|| !["bash", "sh", "dash", "zsh", "fish"].contains(&name_of(&default_shell()).as_str()))
}

pub struct Shell {
    pid: u32,
    prompt: Prompt,
    /// It also prints its prompt before each line of a batch file, so that doesn't say that it waits.
    is_cmd: bool,
}

impl Shell {
    pub fn start(folder: &Path, size: WindowSize, mut env: HashMap<String, String>, prompt: Prompt) -> anyhow::Result<(Pty, Shell)> {
        let program = default_shell();
        let name = name_of(&program);
        let args: &[&str] = match name.as_str() {
            "pwsh" | "powershell" => &["-NoLogo", "-NoExit", "-Command", POWERSHELL],
            "cmd" => {
                let own = std::env::var("PROMPT").unwrap_or_else(|_| "$P$G".into());
                env.insert("PROMPT".to_string(), format!("{CMD}{own}"));
                &[]
            }
            "bash" => {
                env.insert("PROMPT_COMMAND".to_string(), BASH.to_string());
                &["--login", "-i"]
            }
            _ => &[],
        };
        let options = tty::Options {
            // The engine passes the program on as it is, and most are in "Program Files".
            shell: Some(tty::Shell::new(format!("\"{}\"", program.display()), args.iter().map(|arg| arg.to_string()).collect())),
            working_directory: Some(folder.to_path_buf()),
            drain_on_exit: false,
            escape_args: true,
            env,
        };
        let pty = tty::new(&options, size, 0)?;
        let pid = pty.child_watcher().pid().map_or(0, u32::from);
        Ok((pty, Shell { pid, prompt, is_cmd: name == "cmd" }))
    }

    /// Bytes are on their way to it: a Return may run something.
    pub fn typed(&self, bytes: &[u8]) {
        if bytes.contains(&b'\r') {
            self.prompt.entered();
        }
    }

    /// The shell's current folder: what its prompt said, or for a shell that says nothing, what Windows does.
    pub fn cwd(&self) -> Option<PathBuf> {
        self.prompt.folder().or_else(|| procinfo::cwd(self.pid))
    }

    /// The program running in the foreground, or None when the shell is at its prompt.
    pub fn foreground(&self) -> Option<String> {
        self.running().into_iter().next().map(|process| process.name)
    }

    /// The processes in the foreground, the one that leads them first. None when the shell is at its prompt.
    pub fn foreground_pids(&self) -> Vec<u32> {
        self.running().into_iter().map(|process| process.pid).collect()
    }

    /// Whether typing reaches a program rather than a shell's prompt.
    pub fn runs_program(&self) -> bool {
        self.foreground().is_some()
    }

    /// What clears the screen. cmd has no key for it, only a command, after Escape for what is typed.
    pub fn clearing(&self) -> &'static [u8] {
        if self.is_cmd && !self.runs_program() { b"\x1bcls\r" } else { b"\x0c" }
    }

    /// A shell that surely waits isn't looked into.
    fn running(&self) -> Vec<Process> {
        let (waits, entered) = self.prompt.waits();
        if waits && !self.is_cmd || self.pid == 0 { vec![] } else { procinfo::started_by(self.pid, entered) }
    }
}
