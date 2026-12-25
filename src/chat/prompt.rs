//! What is written in Claude Code's own prompt, read from the terminal's screen. A message typed for it goes after
//! whatever is there, and only what shows up there may be sent with a Return: anything else on the screen, such as a
//! menu, would take that Return for an answer.

/// A line of the screen.
#[derive(Debug, Default)]
pub struct Line {
    pub all: String,
    /// The same with spaces for what is drawn faint: hints, such as what to try in an empty prompt.
    pub written: String,
}

/// The text in the prompt: empty when only a hint is there, None when the prompt isn't on the screen. It is between the
/// last two lines drawn across the screen, after a mark: "❯", or "!" for a command to the shell.
pub fn written(screen: &[Line]) -> Option<String> {
    let across = |line: &Line| line.all.trim_start().chars().take(10).filter(|ch| *ch == '─').count() == 10;
    let mut edges = screen.iter().enumerate().rev().filter(|(_, line)| across(line)).map(|(ix, _)| ix);
    let (bottom, top) = (edges.next()?, edges.next()?);
    let mut lines = screen.get(top + 1..bottom)?.iter();
    let first = lines.next().filter(|line| line.all.trim_start().starts_with(['❯', '!']))?;
    let first = first.written.trim_start().trim_start_matches(['❯', '!']).trim();
    let text = std::iter::once(first).chain(lines.map(|line| line.written.trim())).collect::<Vec<_>>().join("\n");
    Some(text.trim().into())
}

/// Whether two texts are one message: typing it, and the width of the screen, change its spaces and line breaks.
pub fn same(one: &str, other: &str) -> bool {
    // A command to the shell is saved, and shown, with a space after its mark.
    let words = |text: &str| text.trim_start().trim_start_matches('!').split_whitespace().map(String::from).collect::<Vec<_>>();
    words(one) == words(other)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A screen, with what is faint between ‹ and ›.
    fn screen(text: &str) -> Vec<Line> {
        let line = |line: &str| {
            let mut faint = false;
            let mut read = Line::default();
            for ch in line.chars() {
                match ch {
                    '‹' => faint = true,
                    '›' => faint = false,
                    ch => {
                        read.all.push(ch);
                        read.written.push(if faint { ' ' } else { ch });
                    }
                }
            }
            read
        };
        text.lines().map(line).collect()
    }

    const EDGE: &str = "────────────────────";

    #[test]
    fn reads_what_is_in_the_prompt() {
        let prompt = |inside: &str| written(&screen(&format!("❯ said before\n{EDGE}\na table\n{EDGE}\n{inside}\n{EDGE}\n  ⏸ manual mode on\n")));
        assert_eq!(prompt("❯\u{a0}‹Try \"fix lint errors\"›").as_deref(), Some(""));
        assert_eq!(prompt("❯").as_deref(), Some(""));
        assert_eq!(prompt("❯\u{a0}half a prompt").as_deref(), Some("half a prompt"));
        assert_eq!(prompt("❯\u{a0}one\n\n  two").as_deref(), Some("one\n\ntwo"));
        assert_eq!(prompt("! ls").as_deref(), Some("ls"));
        assert_eq!(prompt("❯\u{a0}[Image #1]").as_deref(), Some("[Image #1]"));
    }

    #[test]
    fn another_screen_has_no_prompt() {
        for text in ["", "$ ls", EDGE, &format!("{EDGE}\n{EDGE}"), &format!("{EDGE}\n Do you want to?\n ❯ 1. Yes\n{EDGE}"), &format!("❯ text\n{EDGE}")] {
            assert_eq!(written(&screen(text)), None, "{text}");
        }
    }

    #[test]
    fn a_message_is_known_again() {
        assert!(same("Fix it\n\n\tplease ", "Fix it\n\n    please"));
        assert!(same("!ls -l", "! ls -l"));
        assert!(!same("Fix it", "Fix that"));
    }
}
