//! Searching a project for file names and for text inside files. Skips what git ignores (also outside a
//! git repository), the `.git` folder, binary files and files over 1 MB. Matching ignores letter case.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use ignore::WalkState;

/// Most file names and lines returned; past this the search stops and `truncated` is set.
pub const MAX_FILES: usize = 200;
pub const MAX_LINES: usize = 1_000;
const MAX_FILE_BYTES: u64 = 1 << 20;
/// Longest line text kept for display, in characters.
const PREVIEW_CHARS: usize = 160;

#[derive(Default, Debug)]
pub struct Found {
    /// Files whose name contains the query.
    pub files: Vec<PathBuf>,
    /// Lines containing the query, sorted by file and line.
    pub lines: Vec<LineHit>,
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LineHit {
    pub path: PathBuf,
    /// 1-based line number.
    pub line: u32,
    /// The line, without leading spaces, shortened around the match when long.
    pub text: String,
    /// Where the match is in `text`, in bytes.
    pub hit: Range<usize>,
}

/// Searches `root` on several threads (like ripgrep), then sorts what was found by path. Text inside
/// files is searched only for queries of two characters or more. Returns early (with what was found so
/// far) once `cancel` is set.
pub fn search(root: &Path, query: &str, cancel: &AtomicBool) -> Found {
    let needle = query.to_lowercase();
    if needle.is_empty() {
        return Found::default();
    }
    // Text is compared with ASCII letters folded, so other letters must match exactly.
    let ascii = query.to_ascii_lowercase().into_bytes();
    let finder = memchr::memmem::Finder::new(&ascii);
    let search_text_too = needle.chars().count() >= 2;
    let files = Mutex::new(Vec::new());
    let lines = Mutex::new(Vec::new());
    let line_count = AtomicUsize::new(0);
    let truncated = AtomicBool::new(false);
    let walk = ignore::WalkBuilder::new(root)
        .hidden(false)
        .require_git(false)
        .filter_entry(|e| e.file_name() != ".git")
        .build_parallel();
    walk.run(|| {
        let (needle, finder, files, lines, line_count, truncated) = (&needle, &finder, &files, &lines, &line_count, &truncated);
        Box::new(move |entry| {
            if cancel.load(Ordering::Relaxed) || truncated.load(Ordering::Relaxed) {
                return WalkState::Quit;
            }
            let Ok(entry) = entry else { return WalkState::Continue };
            if !entry.file_type().is_some_and(|t| t.is_file()) || entry.file_name() == ".DS_Store" {
                return WalkState::Continue;
            }
            let path = entry.path();
            if entry.file_name().to_string_lossy().to_lowercase().contains(needle.as_str()) {
                let mut files = files.lock().unwrap();
                if files.len() < MAX_FILES {
                    files.push(path.to_path_buf());
                }
            }
            if !search_text_too || entry.metadata().map_or(true, |m| m.len() > MAX_FILE_BYTES) {
                return WalkState::Continue;
            }
            let Ok(bytes) = std::fs::read(path) else { return WalkState::Continue };
            if bytes[..bytes.len().min(8000)].contains(&0) {
                return WalkState::Continue; // binary
            }
            let mut mine = vec![];
            search_text(path, &bytes, finder, &mut mine);
            if mine.is_empty() {
                return WalkState::Continue;
            }
            if line_count.fetch_add(mine.len(), Ordering::Relaxed) + mine.len() >= MAX_LINES {
                truncated.store(true, Ordering::Relaxed);
            }
            lines.lock().unwrap().extend(mine);
            WalkState::Continue
        })
    });
    let mut files = files.into_inner().unwrap();
    let mut lines = lines.into_inner().unwrap();
    files.sort();
    lines.sort_by(|a: &LineHit, b| a.path.cmp(&b.path).then(a.line.cmp(&b.line)));
    lines.truncate(MAX_LINES);
    Found { files, lines, truncated: truncated.into_inner() }
}

/// Adds one hit per matching line of `bytes`. Returns true once `MAX_LINES` is reached.
fn search_text(path: &Path, bytes: &[u8], finder: &memchr::memmem::Finder, out: &mut Vec<LineHit>) -> bool {
    let lower = bytes.to_ascii_lowercase();
    let (mut line_no, mut counted_to, mut next_line_start) = (1u32, 0usize, 0usize);
    for at in finder.find_iter(&lower) {
        if at < next_line_start {
            continue; // another match on a line already listed
        }
        line_no += memchr::memchr_iter(b'\n', &bytes[counted_to..at]).count() as u32;
        counted_to = at;
        let start = memchr::memrchr(b'\n', &bytes[..at]).map_or(0, |i| i + 1);
        let end = memchr::memchr(b'\n', &bytes[at..]).map_or(bytes.len(), |i| at + i);
        next_line_start = end + 1;
        out.push(preview(path, line_no, &bytes[start..end], at - start, finder.needle().len()));
        if out.len() >= MAX_LINES {
            return true;
        }
    }
    false
}

fn preview(path: &Path, line: u32, raw: &[u8], at: usize, len: usize) -> LineHit {
    let lossy = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    let (before, hit, after) = (lossy(&raw[..at]), lossy(&raw[at..at + len]), lossy(&raw[at + len..]));
    let (before, after) = (before.trim_start(), after.trim_end_matches('\r'));
    let (b_chars, a_chars) = (before.chars().count(), after.chars().count());
    // Room around the match: up to a third before it, more when the text after it is short.
    let room = PREVIEW_CHARS.saturating_sub(hit.chars().count());
    let keep_b = b_chars.min((room / 3).max(room.saturating_sub(a_chars)));
    let keep_a = a_chars.min(room - keep_b);
    let before = if b_chars > keep_b {
        format!("…{}", before.chars().skip(b_chars - keep_b.saturating_sub(1)).collect::<String>())
    } else {
        before.to_string()
    };
    let after = if a_chars > keep_a { format!("{}…", after.chars().take(keep_a.saturating_sub(1)).collect::<String>()) } else { after.to_string() };
    let text = format!("{before}{hit}{after}");
    LineHit { path: path.to_path_buf(), line, hit: before.len()..before.len() + hit.len(), text }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn project() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tern-search-{}-{}", std::process::id(), crate::store::new_id()));
        for d in ["src", "node_modules/pkg", ".git", "docs"] {
            fs::create_dir_all(dir.join(d)).unwrap();
        }
        fs::write(dir.join(".gitignore"), "node_modules/\n*.log\n").unwrap();
        fs::write(dir.join("src/main.rs"), "fn main() {\n    let total = 1;\n    println!(\"{total} {TOTAL}\");\n}\n").unwrap();
        fs::write(dir.join("src/Totals.rs"), "// nothing here\n").unwrap();
        fs::write(dir.join("docs/notes.md"), "Total cost\r\nline two\r\n").unwrap();
        fs::write(dir.join("node_modules/pkg/total.js"), "total").unwrap();
        fs::write(dir.join("build.log"), "total").unwrap();
        fs::write(dir.join(".git/total"), "total").unwrap();
        fs::write(dir.join("image.bin"), b"total\0\0").unwrap();
        dir
    }

    #[test]
    fn finds_names_and_lines_ignoring_case_and_ignored_files() {
        let dir = project();
        let f = search(&dir, "total", &AtomicBool::new(false));
        let names: Vec<_> = f.files.iter().map(|p| p.strip_prefix(&dir).unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, vec!["src/Totals.rs"]);
        let lines: Vec<_> = f.lines.iter().map(|h| (h.path.strip_prefix(&dir).unwrap().to_string_lossy().into_owned(), h.line, h.text.clone())).collect();
        assert_eq!(
            lines,
            vec![
                ("docs/notes.md".into(), 1, "Total cost".into()),
                ("src/main.rs".into(), 2, "let total = 1;".into()),
                ("src/main.rs".into(), 3, "println!(\"{total} {TOTAL}\");".into()),
            ]
        );
        assert_eq!(&f.lines[1].text[f.lines[1].hit.clone()], "total");
        assert!(!f.truncated);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn one_letter_searches_names_only() {
        let dir = project();
        let f = search(&dir, "M", &AtomicBool::new(false));
        assert!(f.files.iter().any(|p| p.ends_with("src/main.rs")));
        assert!(f.lines.is_empty());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn long_lines_are_shortened_around_the_match() {
        let line = format!("{}needle{}", "a".repeat(300), "b".repeat(300));
        let mut out = vec![];
        search_text(Path::new("x"), line.as_bytes(), &memchr::memmem::Finder::new(b"needle"), &mut out);
        let h = &out[0];
        assert!(h.text.chars().count() <= PREVIEW_CHARS, "{}", h.text.chars().count());
        assert!(h.text.starts_with('…') && h.text.ends_with('…'));
        assert_eq!(&h.text[h.hit.clone()], "needle");
    }

    /// Timing on a real folder: TERN_SEARCH_DIR=… cargo test --release search::tests::timing -- --ignored --nocapture
    #[test]
    #[ignore]
    fn timing() {
        let dir = PathBuf::from(std::env::var("TERN_SEARCH_DIR").expect("TERN_SEARCH_DIR"));
        for q in ["function", "TODO", "zzqqxx-nothing"] {
            let t = std::time::Instant::now();
            let f = search(&dir, q, &AtomicBool::new(false));
            let files: std::collections::HashSet<_> = f.lines.iter().map(|h| &h.path).collect();
            println!("{q}: {:?}, {} names, {} lines in {} files, truncated {}", t.elapsed(), f.files.len(), f.lines.len(), files.len(), f.truncated);
        }
    }

    #[test]
    fn stops_when_cancelled() {
        let dir = project();
        let f = search(&dir, "total", &AtomicBool::new(true));
        assert!(f.files.is_empty() && f.lines.is_empty());
        fs::remove_dir_all(dir).unwrap();
    }
}
