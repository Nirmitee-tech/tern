//! What is written in an agent's own prompt, read from the terminal's screen. A message typed for it goes after
//! whatever is there, and only what shows up there may be sent with a Return: anything else on the screen, such as a
//! menu, would take that Return for an answer.

use icu_normalizer::ComposingNormalizerBorrowed;

use super::find::Agent;

/// A line of the screen.
#[derive(Debug, Default)]
pub struct Line {
    pub all: String,
    /// The same with spaces for what is drawn faint: hints, such as what to try in an empty prompt.
    pub written: String,
}

/// The prompt, where it is on the screen.
#[derive(Debug, PartialEq)]
pub struct Prompt {
    /// Its first line. What was said is above it.
    pub top: usize,
    /// Empty when only a hint is there. A command to the shell keeps its mark, "!": with nothing after it yet, what is
    /// typed would still be one.
    pub text: String,
    /// It is taller than the room the agent gives it: `text` is only what shows, which is the end after typing.
    pub cut: bool,
}

/// None when the prompt isn't on the screen. `cursor` is the line it is in, when it shows.
pub fn find(agent: Agent, screen: &[Line], cursor: Option<usize>) -> Option<Prompt> {
    match agent {
        Agent::Claude => claude(screen),
        Agent::Codex => codex(screen, cursor?),
    }
}

/// It is between the last two lines drawn across the screen, after a mark: "❯", or "!" for a command to the shell. When
/// it is cut, the mark may be out of sight, and its edges say how much is.
fn claude(screen: &[Line]) -> Option<Prompt> {
    let mut edges = screen.iter().enumerate().rev().filter_map(|(ix, line)| Some((ix, edge(line)?)));
    let (bottom, below) = edges.next()?;
    // A line drawn in the message itself is set in.
    let (top, above) = edges.find(|(_, edge)| edge.indent == below.indent)?;
    let mut lines = screen.get(top + 1..bottom)?.iter();
    let first = lines.next().filter(|line| above.hides || line.all.trim_start().starts_with(['❯', '!']))?;
    Some(Prompt { top: top + 1, text: text(first, '❯', lines), cut: above.hides || below.hides })
}

struct Edge {
    indent: usize,
    /// Some of the prompt is out of sight behind it: "─── ↑ 7 more ─────".
    hides: bool,
}

fn edge(line: &Line) -> Option<Edge> {
    let drawn = line.all.trim_start();
    let more = || {
        let count = drawn.strip_prefix("─── ")?.strip_prefix(['↑', '↓'])?.strip_prefix(' ')?;
        count.trim_start_matches(|ch: char| ch.is_ascii_digit()).strip_prefix(" more ─")
    };
    let hides = more().is_some();
    let across = drawn.chars().take(10).filter(|ch| *ch == '─').count() == 10;
    (hides || across).then(|| Edge { indent: line.all.len() - drawn.len(), hides })
}

/// What shows of a prompt that is taller than the screen, as Claude Code's is when it doesn't use the whole screen: its
/// top edge and its mark are gone. The end of an answer above a question looks the same, so this is a prompt only when it
/// is known what should be in it.
fn off_the_top(screen: &[Line]) -> Option<String> {
    let bottom = screen.iter().rposition(|line| edge(line).is_some_and(|edge| edge.indent == 0))?;
    let lines = screen.get(..bottom)?;
    let set_in = lines.iter().all(|line| line.all.trim().is_empty() || line.all.starts_with("  "));
    set_in.then(|| lines.iter().map(|line| line.written.trim()).collect::<Vec<_>>().join("\n"))
}

/// Whether this message is what is in the prompt, as far as it shows. `prompt` is what was found on the screen.
pub fn holds(agent: Agent, screen: &[Line], prompt: Option<&Prompt>, message: &str) -> bool {
    match prompt {
        Some(prompt) if prompt.cut => is_end(message, &prompt.text),
        Some(prompt) => !prompt.text.is_empty() && same(message, &prompt.text),
        None => agent == Agent::Claude && off_the_top(screen).is_some_and(|shown| is_end(message, &shown)),
    }
}

/// Whether the message ends with what shows. Spaces don't count: a long word is broken where the line ends. Letters that
/// aren't plain ones may be missing: Claude Code counts an emoji or a word in Hindi narrower than the terminal draws it,
/// and writes what comes next over its end.
fn is_end(message: &str, shown: &str) -> bool {
    let letters = |text: &str| {
        let joined = ComposingNormalizerBorrowed::new_nfc().normalize(text);
        joined.chars().filter(|ch| !ch.is_whitespace() && !ch.is_control()).collect::<Vec<_>>()
    };
    let (message, shown) = (letters(message), letters(shown));
    let mut left = message.iter().rev();
    !shown.is_empty() && shown.iter().rev().all(|ch| left.find(|next| *next == ch || next.is_ascii()) == Some(ch))
}

/// It has no edges, and a question's first answer has the same mark, "›". But the cursor shows only where something can be
/// written: it is in the lines set in under the mark. A question can have such a field too, and says on its last line
/// which keys answer it.
fn codex(screen: &[Line], cursor: usize) -> Option<Prompt> {
    let set_in = |line: &Line| line.all.trim().is_empty() || line.all.starts_with("  ");
    let top = screen.get(..=cursor)?.iter().rposition(|line| !set_in(line))?;
    let first = screen.get(top).filter(|line| line.all.starts_with(['›', '!']))?;
    let below = screen.get(top + 1..)?;
    // The line under the prompt itself may have such words too, in the conversation's name. But that isn't its first part.
    let last = below.iter().rfind(|line| !line.all.trim().is_empty()).map(|line| line.all.to_lowercase()).unwrap_or_default();
    let keys = last.split(['|', '·']).next().unwrap_or_default().trim().trim_start_matches("press ");
    if ["enter ", "esc ", "tab to add ", "tab or esc "].iter().any(|key| keys.starts_with(key)) || keys.contains(" to submit") {
        return None;
    }
    // Up to the empty line that ends it. One in the text itself is above the cursor, unless that was moved.
    let lines = below.iter().enumerate().take_while(|(n, line)| top + 1 + n <= cursor || !line.all.trim().is_empty());
    Some(Prompt { top, text: text(first, '›', lines.map(|(_, line)| line)), cut: false })
}

fn text<'a>(first: &Line, mark: char, more: impl Iterator<Item = &'a Line>) -> String {
    let first = first.written.trim_start().trim_start_matches(mark).trim();
    let text = std::iter::once(first).chain(more.map(|line| line.written.trim())).collect::<Vec<_>>().join("\n");
    text.trim().into()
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

    /// A screen, with what is faint between « and ».
    fn screen(text: &str) -> Vec<Line> {
        let line = |line: &str| {
            let mut faint = false;
            let mut read = Line::default();
            for ch in line.chars() {
                match ch {
                    '«' => faint = true,
                    '»' => faint = false,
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
        let prompt =
            |inside: &str| claude(&screen(&format!("❯ said before\n{EDGE}\na table\n{EDGE}\n{inside}\n{EDGE}\n  ⏸ manual mode on\n"))).map(|found| found.text);
        assert_eq!(prompt("❯\u{a0}«Try \"fix lint errors\"»").as_deref(), Some(""));
        assert_eq!(prompt("❯").as_deref(), Some(""));
        assert_eq!(prompt("❯\u{a0}half a prompt").as_deref(), Some("half a prompt"));
        assert_eq!(prompt("❯\u{a0}one\n\n  two").as_deref(), Some("one\n\ntwo"));
        assert_eq!((prompt("! ls").as_deref(), prompt("!").as_deref()), (Some("! ls"), Some("!")), "a command to the shell");
        assert_eq!(prompt("❯\u{a0}[Image #1]").as_deref(), Some("[Image #1]"));
    }

    #[test]
    fn another_screen_has_no_prompt() {
        for text in ["", "$ ls", EDGE, &format!("{EDGE}\n{EDGE}"), &format!("{EDGE}\n Do you want to?\n ❯ 1. Yes\n{EDGE}"), &format!("❯ text\n{EDGE}")] {
            assert_eq!(claude(&screen(text)), None, "{text}");
        }
    }

    #[test]
    fn a_line_drawn_in_the_message_is_not_an_edge() {
        let found = claude(&screen(&format!("{EDGE}\n❯\u{a0}one\n  {EDGE}\n  two\n{EDGE}\n  ⏸ manual mode on")));
        assert_eq!(found, Some(Prompt { top: 1, text: format!("one\n{EDGE}\ntwo"), cut: false }));
    }

    #[test]
    fn a_prompt_that_is_cut_shows_the_end_of_the_message() {
        let message = "one\n\ntwo\nthree averylongword\n four";
        let holds = |text: &str, message: &str| {
            let screen = screen(text);
            holds(Agent::Claude, &screen, claude(&screen).as_ref(), message)
        };
        // Claude Code on the whole screen scrolls it.
        let scrolled = format!("❯ said before\n  more\n─── ↑ 12 more ─────\n  two\n  three averylong\n  word\n   four\n{EDGE}\n  ⏸ manual mode on");
        assert_eq!(claude(&screen(&scrolled)), Some(Prompt { top: 3, text: "two\nthree averylong\nword\nfour".into(), cut: true }));
        assert!(holds(&scrolled, message));
        assert!(!holds(&scrolled, "one\ntwo") && !holds(&scrolled, &format!("{message} five")), "another message");
        let moved = "─── ↑ 2 more ─────\n  two\n─── ↓ 2 more ─────\n  ⏸ manual mode on";
        assert!(claude(&screen(moved)).is_some_and(|found| found.cut) && !holds(moved, message), "the end is out of sight");
        // Else it grows past the top of the screen.
        let grown = format!("  two\n  three averylong\n  word\n   four\n{EDGE}\n  ⏸ manual mode on");
        assert_eq!(claude(&screen(&grown)), None, "an answer above a question looks the same");
        assert!(holds(&grown, message));
        assert!(!holds(&grown, "one\ntwo") && !holds(&format!("⏺ said\n{grown}"), message));
        assert!(!holds(&format!("\n{EDGE}"), message), "nothing shows");
        // What the agent wrote over, and an accent it joined to its letter.
        let ends = |shown: &str| is_end("a 👩‍💻 b\nहिन्दी में cafe\u{301} 2", shown);
        assert!(ends("👩 b\nहिन् में café 2") && ends("b\nहिन्दी में café 2"));
        assert!(!ends("में cafe 2") && !ends("हिन्दी café") && !ends("x café 2") && !ends("मैं café 2"));
        // One that isn't cut is the whole message.
        let whole = |inside: &str| format!("{EDGE}\n❯\u{a0}{inside}\n{EDGE}");
        assert!(holds(&whole("two\n  three"), "two\nthree") && !holds(&whole("three"), "two\nthree") && !holds(&whole(""), ""));
    }

    #[test]
    fn reads_what_is_in_codexs_prompt() {
        // The cursor is where ▏ is.
        let find = |text: &str| {
            let cursor = text.lines().position(|line| line.contains('▏'));
            find(Agent::Codex, &screen(&text.replace('▏', "")), cursor)
        };
        let foot = "\n\n  gpt-6.2-sol low · /p · Fix the login\n  ← for agents · ? for shortcuts";
        let prompt = |inside: &str| find(&format!("› said before\n\n• Answer\n  more\n\n{inside}{foot}")).map(|found| (found.top, found.text));
        assert_eq!(prompt("› ▏«Ask Codex to do anything»"), Some((5, "".into())));
        assert_eq!(prompt("› half a prompt▏"), Some((5, "half a prompt".into())));
        assert_eq!(prompt("› one\n\n    two▏"), Some((5, "one\n\ntwo".into())));
        assert_eq!(prompt("› one▏\n  two"), Some((5, "one\ntwo".into())), "the cursor moved up");
        assert_eq!((prompt("! ls▏"), prompt("! ▏")), (Some((5, "! ls".into())), Some((5, "!".into()))));
        // No cursor, or one that is somewhere else.
        let asks = "› said before\n\n  Would you like to run the following command?\n\n› 1. Yes, proceed (y)\n  2. No (esc)\n\n  Press enter to confirm or esc to cancel";
        assert_eq!(find(asks), None);
        assert_eq!(find(&asks.replace("(esc)", "(esc)▏")), None, "a question with a field");
        assert_eq!(find("  Select Model\n› 1. GPT ▏\n  2. GPT\n  enter select · esc back"), None);
        let field = "  Which one?\n  1. This\n› 2. That\n\n  › a note▏\n\n";
        for keys in ["tab to add notes | enter to submit answer", "⌃j to submit answer | f12 to interrupt", "enter to submit | esc to cancel"] {
            assert_eq!(find(&format!("{field}  {keys}")), None, "{keys}");
        }
        // Words like those of a question, in the message and in the conversation's name.
        assert_eq!(prompt("› say\n  press enter to go on, or esc to stop▏"), Some((5, "say\npress enter to go on, or esc to stop".into())));
        for name in ["Fix enter to submit", "press enter to go on or esc to stop"] {
            assert_eq!(find(&format!("› ▏\n\n  gpt · /p · {name}")), Some(Prompt { top: 0, text: "".into(), cut: false }), "{name}");
        }
        assert_eq!(find(&format!("› said before\n\n• Answer▏{foot}")), None);
        assert_eq!((find("$ ls▏"), find("")), (None, None));
        assert_eq!(super::find(Agent::Codex, &screen("› "), Some(7)), None, "below the screen");
    }

    #[test]
    fn a_message_is_known_again() {
        assert!(same("Fix it\n\n\tplease ", "Fix it\n\n    please"));
        assert!(same("!ls -l", "! ls -l"));
        assert!(!same("Fix it", "Fix that"));
    }
}
