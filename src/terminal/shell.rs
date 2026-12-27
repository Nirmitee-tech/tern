//! The shell a terminal runs: which one it is, the folder it is in and the program it has in front.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
#[cfg(any(windows, test))]
use std::time::Instant;

#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub use unix::*;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;

/// What a shell's prompt said, left by the thread that reads the terminal. Only a Windows shell is asked to say it.
#[derive(Clone, Default)]
pub struct Prompt(Arc<Mutex<Said>>);

#[derive(Default)]
struct Said {
    folder: Option<PathBuf>,
    state: State,
    #[cfg(any(windows, test))]
    entered: Option<Instant>,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum State {
    /// Something may be running, such as your profile.
    #[default]
    Runs,
    /// And Return was typed meanwhile, for that program or for the shell's next prompt.
    RunsAndTyped,
    /// The prompt is shown, but the shell may be running what was typed ahead.
    Unsure,
    Waits,
}

impl Prompt {
    /// The shell shows its prompt, in this folder.
    pub fn shown(&self, folder: PathBuf) {
        let Ok(mut said) = self.0.lock() else { return };
        said.folder = Some(folder);
        said.state = if said.state == State::RunsAndTyped { State::Unsure } else { State::Waits };
    }
}

#[cfg(any(windows, test))]
impl Prompt {
    /// Return was typed: until the next prompt a program may be running.
    pub fn entered(&self) {
        let Ok(mut said) = self.0.lock() else { return };
        said.state = if matches!(said.state, State::Unsure | State::Waits) { State::Runs } else { State::RunsAndTyped };
        said.entered = Some(Instant::now());
    }

    pub fn folder(&self) -> Option<PathBuf> {
        self.0.lock().ok()?.folder.clone()
    }

    /// Whether the shell surely runs nothing, and when it was last given something to run.
    pub fn waits(&self) -> (bool, Option<Instant>) {
        self.0.lock().map(|said| (said.state == State::Waits, said.entered)).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_prompt_tells_whether_the_shell_waits() {
        let prompt = Prompt::default();
        assert_eq!((prompt.waits().0, prompt.folder()), (false, None), "it has said nothing yet");
        prompt.shown("/a".into());
        assert_eq!((prompt.waits().0, prompt.folder()), (true, Some("/a".into())));
        prompt.entered();
        assert!(!prompt.waits().0);
        prompt.shown("/b".into());
        assert_eq!((prompt.waits().0, prompt.folder()), (true, Some("/b".into())));
    }

    #[test]
    fn a_command_typed_ahead_runs_at_the_next_prompt() {
        let prompt = Prompt::default();
        // While the profile loads.
        prompt.entered();
        prompt.shown("/a".into());
        assert!(!prompt.waits().0, "the shell runs it now");
        prompt.shown("/a".into());
        assert!(prompt.waits().0, "and is done");
    }

    #[test]
    fn a_return_for_a_program_is_forgotten_by_the_next_command() {
        let prompt = Prompt::default();
        prompt.shown("/a".into());
        // Python is started, reads a line, and ends.
        prompt.entered();
        prompt.entered();
        prompt.shown("/a".into());
        assert!(!prompt.waits().0, "that line may have been typed ahead");
        prompt.entered();
        prompt.shown("/a".into());
        assert!(prompt.waits().0);
    }
}
