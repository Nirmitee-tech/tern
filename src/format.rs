//! Format Document: runs the formatter a file's type uses (rustfmt, prettier, ruff, gofmt, …) on the
//! editor's text, or on the part selected, and returns the result. Tern uses the project's own formatter
//! (such as `node_modules/.bin/prettier`) or one on the PATH your login shell sets, since an app opened from
//! the Dock starts with only the system's folders on its PATH. It bundles none, except for JSON, which it can
//! indent itself when there is no prettier. Text with no file type is formatted as one of `FORMATS`.

use std::io::{Read, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// Longest a formatter may run before it is stopped.
const TIMEOUT: Duration = Duration::from_secs(20);

/// A formatter Tern knows: the program, its arguments (`{path}` stands for the file's path) and how to
/// install it, for the message when it is missing.
#[derive(Debug, PartialEq)]
pub struct Tool {
    pub name: &'static str,
    pub args: Vec<String>,
    pub install: &'static str,
}

/// What text can be formatted as when its file's type doesn't say, as the list offers it.
#[derive(Debug, PartialEq)]
pub struct Format {
    pub name: &'static str,
    /// The endings of its files. The first is given to text that has no file of this type, since formatters
    /// go by the file's name.
    exts: &'static [&'static str],
}

const JSON: Format = Format { name: "JSON", exts: &["json", "jsonc", "json5"] };
const HTML: Format = Format { name: "HTML", exts: &["html", "htm"] };
const XML: Format = Format { name: "XML", exts: &["xml", "xsd", "xsl", "xslt", "plist", "rss", "atom"] };
const YAML: Format = Format { name: "YAML", exts: &["yaml", "yml"] };
const JAVASCRIPT: Format = Format { name: "JavaScript", exts: &["js", "mjs", "cjs", "jsx"] };
const PYTHON: Format = Format { name: "Python", exts: &["py", "pyi"] };
const SHELL: Format = Format { name: "Shell", exts: &["sh", "bash", "zsh"] };
const TOML: Format = Format { name: "TOML", exts: &["toml"] };

/// Every format the list offers, in its order.
pub const FORMATS: [Format; 15] = [
    JSON,
    JAVASCRIPT,
    Format { name: "TypeScript", exts: &["ts", "tsx", "mts", "cts"] },
    HTML,
    Format { name: "CSS", exts: &["css", "scss", "less"] },
    XML,
    YAML,
    PYTHON,
    Format { name: "Markdown", exts: &["md", "mdx", "markdown"] },
    Format { name: "Rust", exts: &["rs"] },
    Format { name: "Go", exts: &["go"] },
    SHELL,
    TOML,
    Format { name: "C", exts: &["c", "h"] },
    Format { name: "C++", exts: &["cpp", "cc", "cxx", "hpp", "hh"] },
];

fn extension(path: &Path) -> String {
    path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

impl Format {
    fn covers(&self, file: &Path) -> bool {
        self.exts.contains(&extension(file).as_str())
    }

    /// The name to give a formatter for text of this format in `file`: the file's own, or one beside it with this
    /// format's ending, so that the project's formatter and settings are found either way.
    pub fn path_for(&self, file: &Path) -> PathBuf {
        if self.covers(file) {
            return file.to_path_buf();
        }
        file.with_extension(self.exts.first().copied().unwrap_or_default())
    }
}

/// Which of `FORMATS` the list starts on for text of `file`: the file's type, else what the text looks like.
pub fn likely(file: &Path, text: &str) -> usize {
    let guess = guess(text);
    FORMATS.iter().position(|f| f.covers(file)).or_else(|| FORMATS.iter().position(|f| Some(f) == guess.as_ref())).unwrap_or(0)
}

/// What text looks like from how it begins. Only the formats that give themselves away there.
fn guess(text: &str) -> Option<Format> {
    /// Tags a piece of HTML begins with; any other is taken for XML.
    const HTML_TAGS: [&str; 24] = [
        "a", "article", "body", "button", "div", "footer", "form", "h1", "h2", "head", "header", "html", "img", "input", "li", "main", "nav", "ol", "p",
        "script", "section", "span", "table", "ul",
    ];
    let text = text.trim_start();
    let first = text.lines().next().unwrap_or_default().trim_end();
    if let Some(program) = first.strip_prefix("#!") {
        let runs = |names: &[&str]| names.iter().any(|n| program.contains(n));
        return if runs(&["python"]) {
            Some(PYTHON)
        } else if runs(&["node", "deno", "bun"]) {
            Some(JAVASCRIPT)
        } else if runs(&["sh"]) {
            Some(SHELL)
        } else {
            None
        };
    }
    if let Some(rest) = text.strip_prefix('<') {
        let tag: String = rest.chars().take_while(|c| !c.is_whitespace() && !matches!(c, '>' | '/')).collect::<String>().to_lowercase();
        return Some(if tag == "!doctype" && first.to_lowercase().contains("html") || HTML_TAGS.contains(&tag.as_str()) { HTML } else { XML });
    }
    // `[package]` and `[[bin]]` head a table in TOML; a JSON list holds values.
    let heading = first.trim_start_matches('[').trim_end_matches(']');
    if first.starts_with('[') && first.ends_with(']') && !heading.is_empty() && heading.chars().all(|c| c.is_alphanumeric() || "-_.".contains(c)) {
        let value = heading.parse::<f64>().is_ok() || matches!(heading, "true" | "false" | "null");
        return Some(if value { JSON } else { TOML });
    }
    if text.starts_with(['{', '[']) {
        return Some(JSON);
    }
    (first == "---").then_some(YAML)
}

/// The formatters for a file, best first, or none for a type Tern doesn't format.
pub fn tools_for(path: &Path) -> Vec<Tool> {
    let p = path.to_string_lossy().to_string();
    let tool = |name, args: &[&str], install| Tool { name, args: args.iter().map(|a| a.replace("{path}", &p)).collect(), install };
    match extension(path).as_str() {
        "rs" => {
            // A file in no crate has no edition: a recent one reads `async` code, which 2015's doesn't.
            let edition = rust_edition(path).unwrap_or_else(|| "2021".into());
            vec![tool("rustfmt", &["--edition", &edition], "rustup component add rustfmt")]
        }
        "js" | "mjs" | "cjs" | "jsx" | "ts" | "mts" | "cts" | "tsx" | "json" | "jsonc" | "json5" | "css" | "scss" | "less" | "html" | "htm" | "vue"
        | "svelte" | "md" | "mdx" | "markdown" | "yaml" | "yml" | "graphql" | "gql" => {
            vec![tool("prettier", &["--stdin-filepath", "{path}"], "npm install --save-dev prettier (in the project)")]
        }
        "py" | "pyi" => vec![
            tool("ruff", &["format", "--stdin-filename", "{path}", "-"], "pip install ruff, or brew install ruff"),
            tool("black", &["--quiet", "--stdin-filename", "{path}", "-"], "pip install black"),
        ],
        "go" => vec![tool("gofmt", &[], "brew install go")],
        "sh" | "bash" | "zsh" => vec![tool("shfmt", &["--filename", "{path}"], "brew install shfmt")],
        "toml" => vec![tool("taplo", &["fmt", "-"], "brew install taplo")],
        "c" | "h" | "cc" | "cpp" | "cxx" | "hpp" | "hh" | "m" | "mm" => {
            vec![tool("clang-format", &["--assume-filename={path}"], "brew install clang-format")]
        }
        // Part of macOS. `--nonet`: a document can name files on the web, and formatting must not fetch them.
        "xml" | "xsd" | "xsl" | "xslt" | "plist" | "rss" | "atom" => {
            vec![tool(XMLLINT, &["--nonet", "--encode", "UTF-8", "--format", "-"], "brew install libxml2")]
        }
        _ => vec![],
    }
}

/// The Rust edition of the crate a file belongs to, from the nearest Cargo.toml: rustfmt reading from
/// stdin would otherwise parse it as 2015 Rust.
fn rust_edition(path: &Path) -> Option<String> {
    for dir in path.ancestors().skip(1) {
        let Ok(text) = std::fs::read_to_string(dir.join("Cargo.toml")) else { continue };
        let set = text.lines().map(str::trim).find_map(|l| l.strip_prefix("edition")?.trim_start().strip_prefix('=')?.split('"').nth(1).map(String::from));
        if set.is_some() {
            return set;
        }
        // `edition.workspace = true` leaves it to the workspace's Cargo.toml further up.
        if text.contains("[package]") && !text.contains("edition") {
            return Some("2015".into());
        }
    }
    None
}

/// The folders to look for a formatter in: the project's `node_modules/.bin` folders nearest the file
/// first, then the PATH of your login shell, then the usual install folders.
fn search_dirs(file: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = file.ancestors().skip(1).map(|d| d.join("node_modules/.bin")).collect();
    dirs.extend(user_path().iter().cloned());
    dirs
}

/// Your login shell's PATH, read once (it takes a moment), with the usual install folders added.
fn user_path() -> &'static Vec<PathBuf> {
    static PATH: OnceLock<Vec<PathBuf>> = OnceLock::new();
    PATH.get_or_init(|| {
        let mut dirs: Vec<PathBuf> = vec![];
        let shell = std::env::var("SHELL").ok().filter(|s| Path::new(s).exists()).unwrap_or_else(|| "/bin/zsh".into());
        let marker = "__TERN_PATH__";
        // The marker skips anything the shell's startup files print first.
        let out = run_with_timeout(Command::new(shell).args(["-l", "-c", &format!("printf '{marker}%s' \"$PATH\"")]), b"", Duration::from_secs(3))
            .ok()
            .and_then(|(ok, out, _)| ok.then_some(out))
            .unwrap_or_default();
        if let Some((_, path)) = out.rsplit_once(marker) {
            dirs.extend(std::env::split_paths(path.trim()));
        }
        if let Some(path) = std::env::var_os("PATH") {
            dirs.extend(std::env::split_paths(&path));
        }
        let home = crate::paths::home();
        for d in [".cargo/bin", ".local/bin", "go/bin", ".bun/bin", ".deno/bin"] {
            dirs.push(home.join(d));
        }
        dirs.extend(["/opt/homebrew/bin", "/opt/homebrew/opt/rustup/bin", "/usr/local/bin", "/usr/local/go/bin"].map(PathBuf::from));
        let mut seen = std::collections::HashSet::new();
        dirs.retain(|d| seen.insert(d.clone()));
        dirs
    })
}

fn find_program(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    dirs.iter().map(|d| d.join(name)).find(|p| std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0))
}

/// Runs a program with `input` on its stdin: whether it succeeded, its stdout and its stderr. Stopped
/// after `timeout`.
pub fn run_with_timeout(cmd: &mut Command, input: &[u8], timeout: Duration) -> Result<(bool, String, String), String> {
    let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
    // Written and read on threads, so a large file can't fill a pipe and stall both sides.
    let mut stdin = child.stdin.take();
    let input = input.to_vec();
    let writer = std::thread::spawn(move || {
        if let Some(s) = stdin.as_mut() {
            let _ = s.write_all(&input);
        }
    });
    let read = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(mut p) = pipe {
                let _ = p.read_to_end(&mut buf);
            }
            String::from_utf8_lossy(&buf).into_owned()
        })
    };
    let out = read(child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let err = read(child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            break status;
        }
        if start.elapsed() > timeout {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("it took longer than {} seconds", timeout.as_secs()));
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let _ = writer.join();
    Ok((status.success(), out.join().unwrap_or_default(), err.join().unwrap_or_default()))
}

/// What formats each of `FORMATS` beside `file`, for the list. Looks for the programs on disk, and the first time
/// asks the login shell for its PATH: not for the main thread.
pub fn available(file: &Path) -> Vec<String> {
    let dirs = search_dirs(file);
    let what = |format: &Format| {
        let path = format.path_for(file);
        let tools = tools_for(&path);
        match (tools.iter().find(|t| find_program(t.name, &dirs).is_some()), tools.first()) {
            (Some(found), _) => found.name.to_string(),
            (None, _) if indents_itself(&path) => "Built in".to_string(),
            (None, first) => format!("{} isn't installed", first.map(|t| t.name).unwrap_or_default()),
        }
    };
    FORMATS.iter().map(what).collect()
}

/// Formats `text` as the type `file` has. `what` is how messages call it: the file's name, or `SELECTION`.
/// Returns the formatted text and the formatter's name, or a message that says why not.
pub fn format(file: &Path, what: &str, text: &str) -> Result<(String, &'static str), String> {
    let kind = FORMATS.iter().find(|f| f.covers(file)).map(|f| f.name);
    let tools = tools_for(file);
    let Some(first) = tools.first() else { return Err(format!("Tern has no formatter for {what}.")) };
    let dirs = search_dirs(file);
    let Some((tool, program)) = tools.iter().find_map(|t| find_program(t.name, &dirs).map(|p| (t, p))) else {
        if indents_itself(file) {
            return format_json(text).map(|out| (out, "Tern's own formatter")).map_err(|e| format!("{} {e}", opening(what)));
        }
        return Err(format!("{} is formatted with {}, which isn't installed. Install it with: {}", kind.unwrap_or(what), first.name, first.install));
    };
    let path = std::env::join_paths(user_path()).unwrap_or_default();
    let dir = file.parent().filter(|d| d.is_dir()).map(Path::to_path_buf).unwrap_or_else(crate::paths::home);
    let mut cmd = Command::new(&program);
    cmd.args(&tool.args).current_dir(dir).env("PATH", path);
    let (declaration, input) = if tool.name == XMLLINT { split_declaration(text) } else { ("", text) };
    let (ok, out, err) = run_with_timeout(&mut cmd, input.as_bytes(), TIMEOUT).map_err(|e| format!("{} couldn't format {what}: {e}", tool.name))?;
    if !ok || (out.is_empty() && !text.is_empty()) {
        return Err(format!("{} couldn't format {what}:\n{}", tool.name, reason(tool.name, &err)));
    }
    if tool.name == XMLLINT {
        // It always writes a declaration: the text keeps the one it had, or none.
        let body = split_declaration(&out).1.trim_start();
        let out = if declaration.is_empty() { body.to_string() } else { format!("{declaration}\n{body}") };
        return Ok((out, tool.name));
    }
    Ok((out, tool.name))
}

/// Formats the part of `text` in `range` as the type `file` has, and returns what takes its place. Space around
/// the part stays, and its lines keep the indentation of the line it begins on.
pub fn format_part(file: &Path, what: &str, text: &str, range: Range<usize>) -> Result<(String, &'static str), String> {
    let part = text.get(range.clone()).unwrap_or_default();
    let core = part.trim();
    let (before, after) = (&part[..part.len() - part.trim_start().len()], &part[part.trim_end().len()..]);
    let at = range.start + before.len();
    let line = text.get(..at).and_then(|t| t.rsplit('\n').next()).unwrap_or_default();
    let indent = &line[..line.len() - line.trim_start().len()];
    // A line further left may be inside a text over several lines, which indenting would change: then no line is
    // moved. JSON has no such texts.
    let blank = |l: &str| l.trim().is_empty();
    let moves = extension(file) == "json" || core.lines().skip(1).all(|l| blank(l) || l.starts_with(indent));
    let each_line = |text: &str, change: &dyn Fn(&str) -> String| {
        let lines = text.split('\n').enumerate().map(|(i, l)| if i == 0 || blank(l) || !moves { l.to_string() } else { change(l) });
        lines.collect::<Vec<_>>().join("\n")
    };
    let input = each_line(core, &|l| l.strip_prefix(indent).unwrap_or(l).to_string());
    let (out, tool) = format(file, what, &input)?;
    let out = each_line(out.trim_end(), &|l| format!("{indent}{l}"));
    Ok((format!("{before}{out}{after}"), tool))
}

/// The lines of a formatter's errors worth showing. One can quote the line it stopped at, which in compressed text
/// is all of it.
fn reason(tool: &str, err: &str) -> String {
    const WIDEST: usize = 200;
    let lines = err.lines().map(str::trim).filter(|l| !l.is_empty());
    let cut = |l: &str| if l.chars().count() > WIDEST { l.chars().take(WIDEST).chain(['…']).collect() } else { l.to_string() };
    let shown: Vec<String> = if tool == XMLLINT {
        // "-:3: parser error : …", then the line and a mark under the place.
        lines.take(1).map(|l| cut(&l.replacen("-:", "line ", 1).replacen(" parser error :", "", 1))).collect()
    } else {
        lines.take(4).map(cut).collect()
    };
    if shown.is_empty() { "it stopped with an error".to_string() } else { shown.join("\n") }
}

/// What messages call the part selected.
pub const SELECTION: &str = "the selection";

/// `what` as a sentence begins with it. A file's name stays as it is.
pub fn opening(what: &str) -> &str {
    if what == SELECTION { "The selection" } else { what }
}

const XMLLINT: &str = "xmllint";

/// An XML text's `<?xml …?>` line, and the rest. xmllint is given only the rest: it would believe the encoding
/// named there, while the editor's text is always UTF-8.
fn split_declaration(text: &str) -> (&str, &str) {
    let text = text.trim_start();
    let end = text.strip_prefix("<?xml").filter(|rest| rest.starts_with(char::is_whitespace)).and_then(|_| text.find("?>"));
    end.map(|end| text.split_at(end + 2)).unwrap_or(("", text))
}

/// Tern can format this file's type with no formatter installed.
fn indents_itself(file: &Path) -> bool {
    extension(file) == "json"
}

/// Longest text the JSON formatter makes: indenting text that nests very deep has no other limit.
const MAX_JSON: usize = 64 * 1024 * 1024;

/// JSON with each value on a line of its own, indented by two spaces. Only the space between the parts changes:
/// keys keep their order, and numbers and texts stay as they are written, which reading them into values would not
/// promise. An error goes on from the name of the text.
fn format_json(text: &str) -> Result<String, String> {
    if let Err(e) = serde_json::from_str::<serde::de::IgnoredAny>(text) {
        let comment = text.lines().nth(e.line().saturating_sub(1)).and_then(|l| l.as_bytes().get(e.column().saturating_sub(1))) == Some(&b'/');
        let hint = if comment { ". JSON with comments needs prettier: npm install --save-dev prettier (in the project)" } else { "" };
        return Err(format!("isn't valid JSON: {e}{hint}"));
    }
    // Known to be valid from here on, so brackets match and a quote ends each text.
    let mut out = String::with_capacity(text.len() * 2);
    let mut depth = 0usize;
    let mut rest = text.trim_start();
    let mut opened = false;
    let new_line = |out: &mut String, depth: usize| {
        out.push('\n');
        out.extend(std::iter::repeat_n("  ", depth));
    };
    while let Some(c) = rest.chars().next() {
        if out.len() > MAX_JSON {
            return Err("nests too deep to indent".into());
        }
        let closes = matches!(c, '}' | ']');
        if closes {
            depth = depth.saturating_sub(1);
        }
        // An empty list or object stays on its line.
        if opened != closes {
            new_line(&mut out, depth);
        }
        opened = matches!(c, '{' | '[');
        let len = match c {
            '"' => text_length(rest),
            '{' | '}' | '[' | ']' | ',' | ':' => 1,
            _ => rest.find(|c: char| c.is_ascii_whitespace() || ",]}".contains(c)).unwrap_or(rest.len()),
        };
        let (part, after) = rest.split_at(len);
        out.push_str(part);
        match c {
            '{' | '[' => depth += 1,
            ',' => new_line(&mut out, depth),
            ':' => out.push(' '),
            _ => {}
        }
        rest = after.trim_start();
    }
    out.push('\n');
    Ok(out)
}

/// How long the JSON text `s` begins with is, with its quotes.
fn text_length(s: &str) -> usize {
    let mut escaped = false;
    for (i, b) in s.bytes().enumerate().skip(1) {
        match b {
            _ if escaped => escaped = false,
            b'\\' => escaped = true,
            b'"' => return i + 1,
            _ => {}
        }
    }
    s.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_a_formatter_by_file_type() {
        let names = |p: &str| tools_for(Path::new(p)).iter().map(|t| t.name).collect::<Vec<_>>();
        assert_eq!(names("/a/b.tsx"), ["prettier"]);
        assert_eq!(names("/a/README.MD"), ["prettier"], "the extension's case doesn't matter");
        assert_eq!(names("/a/x.py"), ["ruff", "black"], "ruff first, black if it is missing");
        assert_eq!(names("/a/x.go"), ["gofmt"]);
        assert_eq!(names("/a/x.toml"), ["taplo"]);
        assert!(names("/a/x.xyz").is_empty() && names("/a/Makefile").is_empty());
        assert_eq!(tools_for(Path::new("/a/b.ts"))[0].args, ["--stdin-filepath", "/a/b.ts"], "prettier finds the project's settings from the path");
    }

    #[test]
    fn rustfmt_gets_the_crates_edition() {
        let dir = std::env::temp_dir().join(format!("tern-format-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("Cargo.toml"), "[package]\nname = \"x\"\nedition = \"2024\"\n").unwrap();
        assert_eq!(tools_for(&dir.join("src/main.rs"))[0].args, ["--edition", "2024"]);
        std::fs::write(dir.join("Cargo.toml"), "[package]\nname = \"x\"\n").unwrap();
        assert_eq!(tools_for(&dir.join("src/main.rs"))[0].args, ["--edition", "2015"], "Cargo's default");
        // A crate in a workspace that sets the edition for all of them.
        std::fs::create_dir_all(dir.join("crates/a/src")).unwrap();
        std::fs::write(dir.join("Cargo.toml"), "[workspace]\n[workspace.package]\nedition = \"2021\"\n").unwrap();
        std::fs::write(dir.join("crates/a/Cargo.toml"), "[package]\nname = \"a\"\nedition.workspace = true\n").unwrap();
        assert_eq!(tools_for(&dir.join("crates/a/src/lib.rs"))[0].args, ["--edition", "2021"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_in_no_crate_is_read_as_recent_rust() {
        assert_eq!(tools_for(Path::new("/nowhere/Untitled-1.rs"))[0].args, ["--edition", "2021"]);
    }

    #[test]
    fn every_format_listed_has_a_formatter() {
        for f in &FORMATS {
            let path = f.path_for(Path::new("/a/Untitled-1"));
            assert!(!tools_for(&path).is_empty(), "{}", f.name);
            assert!(f.exts.iter().all(|e| !tools_for(Path::new(&format!("/a/b.{e}"))).is_empty()), "{}", f.name);
        }
    }

    #[test]
    fn a_format_keeps_the_files_own_name_when_it_fits() {
        let path = |name: &str, file: &str| FORMATS.iter().find(|f| f.name == name).unwrap().path_for(Path::new(file)).display().to_string();
        assert_eq!(path("TypeScript", "/a/b.tsx"), "/a/b.tsx", "JSX is only read in a .tsx file");
        assert_eq!(path("JSON", "/a/notes.md"), "/a/notes.json");
        assert_eq!(path("YAML", "/a/Untitled-1"), "/a/Untitled-1.yaml");
    }

    #[test]
    fn guesses_a_format_from_how_text_begins() {
        let name = |text: &str| guess(text).map(|f| f.name);
        for (text, format) in [
            ("{\"a\":1}", "JSON"),
            ("\n  [1,2]", "JSON"),
            ("[]", "JSON"),
            ("[12]", "JSON"),
            ("[true]", "JSON"),
            ("[\"a\"]", "JSON"),
            ("[package]\nname = \"x\"", "TOML"),
            ("[[bin]]", "TOML"),
            ("<?xml version=\"1.0\"?><a/>", "XML"),
            ("<note><to>x</to></note>", "XML"),
            ("<!DOCTYPE plist PUBLIC \"x\">", "XML"),
            ("<!doctype html><p>", "HTML"),
            ("<div class=\"a\">", "HTML"),
            ("<br/><p>x</p>", "XML"),
            ("---\na: 1", "YAML"),
            ("#!/usr/bin/env python3\n", "Python"),
            ("#!/bin/zsh\n", "Shell"),
            ("#!/usr/bin/env node\n", "JavaScript"),
        ] {
            assert_eq!(name(text), Some(format), "{text}");
        }
        assert_eq!(name("hello"), None);
        assert_eq!(name(""), None);
        let listed = |file: &str, text: &str| FORMATS[likely(Path::new(file), text)].name;
        assert_eq!(listed("/a/b.py", "{\"a\":1}"), "Python", "the file's type comes before what the text looks like");
        assert_eq!(listed("/a/Untitled-1", "<a/>"), "HTML");
        assert_eq!(listed("/a/Untitled-1", "hello"), "JSON", "the first, when nothing tells");
    }

    #[test]
    fn indents_json_and_changes_nothing_else() {
        let text = r#"{"name":"Ada","age":30,"skills":["Rust","Go"],"none":{},"empty":[ ],"active":true}"#;
        let want = "{\n  \"name\": \"Ada\",\n  \"age\": 30,\n  \"skills\": [\n    \"Rust\",\n    \"Go\"\n  ],\n  \"none\": {},\n  \"empty\": [],\n  \"active\": true\n}\n";
        assert_eq!(format_json(text).unwrap(), want);
        assert_eq!(format_json(want).unwrap(), want, "formatted again, it stays the same");
        // What reading into values and writing them again would change.
        let odd = r#"{"z":1.0,"a":12345678901234567890123,"z":1e5,"s":"\u00e9 {\"x\": [1,2]} \\","t":"a , b : c"}"#;
        let out = format_json(odd).unwrap();
        for kept in ["\"z\": 1.0", "12345678901234567890123", "\"z\": 1e5", r#""\u00e9 {\"x\": [1,2]} \\""#, "\"a , b : c\""] {
            assert!(out.contains(kept), "{kept} in {out}");
        }
        assert_eq!(format_json(" 12 ").unwrap(), "12\n");
        assert_eq!(format_json("[[],[{}]]").unwrap(), "[\n  [],\n  [\n    {}\n  ]\n]\n");
        assert_eq!(format_json("{\r\n\"a\" : 1\r\n}").unwrap(), "{\n  \"a\": 1\n}\n");
    }

    #[test]
    fn says_where_json_is_wrong() {
        let err = format_json("{\"a\":1,\n\"b\" 2}").unwrap_err();
        assert!(err.contains("line 2") && !err.contains("prettier"), "{err}");
        assert!(format_json("{\"a\":1} {\"b\":2}").is_err() && format_json("").is_err() && format_json("{\"a\":01}").is_err());
        let err = format_json("{\n  // a comment\n  \"a\": 1\n}").unwrap_err();
        assert!(err.contains("line 2") && err.contains("needs prettier"), "{err}");
    }

    #[test]
    fn json_that_nests_without_end_is_refused() {
        let deep = 200_000;
        let text = format!("{}{}", "[".repeat(deep), "]".repeat(deep));
        assert_eq!(format_json(&text).unwrap_err(), "nests too deep to indent");
    }

    #[test]
    fn formats_only_the_part_selected() {
        // JSON by Tern itself, whatever is installed here.
        let part = |text: &str, from: &str, to: &str| {
            let range = text.find(from).unwrap()..text.find(to).unwrap() + to.len();
            let out = format_part(Path::new("/nowhere/x.json"), SELECTION, text, range.clone());
            out.map(|(out, _)| format!("{}{out}{}", &text[..range.start], &text[range.end..]))
        };
        if find_program("prettier", &search_dirs(Path::new("/nowhere/x.json"))).is_none() {
            assert_eq!(part("Before\n  {\"a\":1}  \nafter", "  {", "}  ").unwrap(), "Before\n  {\n    \"a\": 1\n  }  \nafter", "space around it stays");
            assert_eq!(part("    let x = {\"a\":[1]};", "{", "}").unwrap(), "    let x = {\n      \"a\": [\n        1\n      ]\n    };");
            let err = part("x {\"a\" 1} y", "{", "}").unwrap_err();
            assert!(err.starts_with("The selection isn't valid JSON: expected"), "{err}");
        }
    }

    #[test]
    fn xml_keeps_its_declaration_and_letters() {
        let file = Path::new("/nowhere/x.xml");
        let out = |text: &str| format(file, "x.xml", text);
        assert_eq!(out("<a><b>é</b><c/></a>").unwrap(), ("<a>\n  <b>é</b>\n  <c/>\n</a>\n".into(), "xmllint"), "none is added");
        let declared = "<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?><a><b>é</b></a>";
        assert_eq!(out(declared).unwrap().0, "<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?>\n<a>\n  <b>é</b>\n</a>\n");
        assert_eq!(out("<a>\n<b>x</a>").unwrap_err().lines().nth(1).map(|l| l.starts_with("line 2: ")), Some(true), "{:?}", out("<a>\n<b>x</a>"));
    }

    #[test]
    fn a_long_line_in_an_error_is_cut() {
        let long = reason("prettier", &format!("[error] Unexpected token\n> 1 | {}\n", "x".repeat(5000)));
        assert!(long.starts_with("[error] Unexpected token\n> 1 | xxx") && long.chars().count() < 250);
        assert_eq!(reason("prettier", ""), "it stopped with an error");
    }
}
