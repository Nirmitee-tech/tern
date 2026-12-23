//! What Tern says about itself: what is new in the version that runs, what a bug report needs to know, and where to
//! send one (Settings > About Tern, and the line under the project list).
//!
//! What's new is compiled in, from assets/whats-new.md, which each release writes (scripts/whats-new.mjs). So it is
//! always this build's, it shows offline, and Tern asks GitHub for nothing.

use gpui_kit::App;
use serde_json::{Value, json};

use crate::update::current;

pub const REPOSITORY: &str = "https://github.com/Nirmitee-tech/tern";
pub const RELEASES: &str = "https://github.com/Nirmitee-tech/tern/releases";
/// GitHub's page to choose an issue template on.
const NEW_ISSUE: &str = "https://github.com/Nirmitee-tech/tern/issues/new/choose";

const WHATS_NEW: &str = include_str!("../assets/whats-new.md");

/// Some of what is new: "New", "Improved" or "Fixed", and the changes under it.
#[derive(Debug, PartialEq)]
pub struct Part {
    pub heading: &'static str,
    pub changes: Vec<&'static str>,
}

/// What is new in this version; empty when this build came without notes of its own.
pub fn whats_new() -> Vec<Part> {
    notes(WHATS_NEW, current())
}

/// The notes in `text` ("# version", then "## heading"s with "- change"s), unless they are another version's.
fn notes(text: &'static str, version: &str) -> Vec<Part> {
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    if lines.next().and_then(|l| l.strip_prefix("# ")) != Some(version) {
        return vec![];
    }
    let mut parts: Vec<Part> = vec![];
    for line in lines {
        if let Some(heading) = line.strip_prefix("## ") {
            parts.push(Part { heading, changes: vec![] });
        } else if let (Some(change), Some(part)) = (line.strip_prefix("- "), parts.last_mut()) {
            part.changes.push(change);
        }
    }
    parts.retain(|p| !p.changes.is_empty());
    parts
}

/// What a bug report needs to know, and nothing of yours: "Tern 0.8.0, macOS 15.2, Apple M3 Pro".
pub fn details() -> String {
    format!("Tern {}, {}", current(), crate::procinfo::system())
}

/// Open GitHub's new issue page, where you choose a template and write the report.
pub fn report_issue(cx: &mut App) {
    crate::browser::open_page(NEW_ISSUE, cx);
}

/// For tests.
pub fn test_state() -> Value {
    let parts: Vec<Value> = whats_new().iter().map(|p| json!({"heading": p.heading, "changes": p.changes})).collect();
    json!({"version": current(), "details": details(), "whatsNew": parts})
}

#[cfg(test)]
mod tests {
    use super::{Part, WHATS_NEW, details, notes};

    const TEXT: &str = "# 1.2.0\n\n## New\n\n- One thing\n- `Another` thing\n\n## Improved\n\n## Fixed\n\n- A bug\n";

    #[test]
    fn reads_the_notes_of_this_version() {
        let expected = vec![Part { heading: "New", changes: vec!["One thing", "`Another` thing"] }, Part { heading: "Fixed", changes: vec!["A bug"] }];
        assert_eq!(notes(TEXT, "1.2.0"), expected, "a heading with nothing under it is left out");
    }

    #[test]
    fn has_none_for_another_version() {
        assert_eq!(notes(TEXT, "1.2.1"), vec![], "notes left from an older release");
        assert_eq!(notes(TEXT, "1.2"), vec![]);
        assert_eq!(notes("", "1.2.0"), vec![]);
        assert_eq!(notes("# 1.2.0\n", "1.2.0"), vec![], "a release with nothing to tell");
        assert_eq!(notes("- A change with no heading\n", "1.2.0"), vec![]);
    }

    #[test]
    fn the_file_is_one_the_app_can_read() {
        let version = WHATS_NEW.lines().next().and_then(|l| l.strip_prefix("# ")).expect("a version on the first line");
        assert!(!notes(WHATS_NEW, version).is_empty());
    }

    #[test]
    fn details_name_the_versions_and_nothing_of_yours() {
        let details = details();
        assert!(details.starts_with(&format!("Tern {}, ", env!("CARGO_PKG_VERSION"))), "{details}");
        for private in [std::env::var("USER"), std::env::var("HOME")].into_iter().flatten().filter(|p| !p.is_empty()) {
            assert!(!details.contains(&private), "{details}");
        }
        #[cfg(target_os = "macos")]
        assert!(details.contains("macOS "), "{details}");
    }
}
