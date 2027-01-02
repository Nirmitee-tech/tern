//! VS Code workspace files (`app.code-workspace`): the folders one lists, which Tern shows together
//! as a workspace. Tern reads these files and never writes them.

use serde_json::Value;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::paths;
use crate::store::{Group, Section, TerminalStart, Workspace, new_id, workspace_key};
use crate::theme;

#[derive(Debug, Clone, PartialEq)]
pub struct Folder {
    pub path: PathBuf,
    pub name: String,
    /// The git repository `path` is inside, which the panels show for it. None when it is one itself.
    pub repository: Option<PathBuf>,
}

/// What Tern takes from a workspace file.
#[derive(Debug, Clone, PartialEq)]
pub struct CodeWorkspace {
    /// The file's name without its extension.
    pub name: String,
    pub folders: Vec<Folder>,
    /// Folders the file lists that could not be used, as the file writes them.
    pub missing: Vec<String>,
    /// Where those on this Mac would be: they may be on a drive that isn't connected now.
    pub absent: Vec<PathBuf>,
    pub terminals: TerminalStart,
}

/// What a workspace and the folders its panels show are called: a folder's name in the file, not its name on
/// disk, as in the list on the left.
#[derive(Debug, Clone, PartialEq)]
pub struct Names {
    pub workspace: String,
    pub folders: Vec<(PathBuf, String)>,
}

impl Names {
    pub fn of(&self, folder: &Path) -> String {
        self.folders.iter().find(|(f, _)| f == folder).map_or_else(|| paths::file_name(folder), |(_, name)| name.clone())
    }
}

/// A workspace file, by its extension.
pub fn is_file(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("code-workspace"))
}

/// Read a workspace file. The error is for the person who opened it.
pub fn read(file: &Path) -> Result<CodeWorkspace, String> {
    let text = std::fs::read_to_string(file).map_err(|_| format!("Could not read {}", paths::file_name(file)))?;
    let mut found = parse(&text, file, &Path::is_dir)?;
    for f in &mut found.folders {
        f.repository = paths::repository_of(&f.path).filter(|top| *top != f.path).map(PathBuf::from);
    }
    Ok(found)
}

/// The folders `text` lists, with paths relative to `file`'s folder. `is_dir` asks the disk.
pub fn parse(text: &str, file: &Path, is_dir: &dyn Fn(&Path) -> bool) -> Result<CodeWorkspace, String> {
    let shown = paths::file_name(file);
    let root = serde_json::from_str::<Value>(&plain_json(text)).ok().filter(Value::is_object).ok_or(format!("{shown} is not a workspace file"))?;
    let base = file.parent().unwrap_or(Path::new("/"));
    let home = paths::home();
    let mut folders: Vec<Folder> = vec![];
    let mut missing: Vec<String> = vec![];
    let mut absent: Vec<PathBuf> = vec![];
    for entry in root["folders"].as_array().into_iter().flatten() {
        let Some(written) = entry["path"].as_str() else {
            // A folder on another machine.
            missing.extend(entry["uri"].as_str().map(String::from));
            continue;
        };
        let path = paths::resolve(base, written, &home);
        if !is_dir(&path) {
            missing.push(written.to_string());
            absent.push(path);
        } else if !folders.iter().any(|f| f.path == path) {
            let name = entry["name"].as_str().map(str::trim).filter(|n| !n.is_empty());
            folders.push(Folder { name: name.map_or_else(|| paths::file_name(&path), String::from), path, repository: None });
        }
    }
    if folders.is_empty() {
        return Err(format!("{shown} lists no folder that exists"));
    }
    let name = file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or(shown);
    let terminals = terminal_start(&root["settings"], &folders, &home, is_dir);
    Ok(CodeWorkspace { name, folders, missing, absent, terminals })
}

/// Where the file's settings start terminals. VS Code reads a path from the folder a terminal is for, so one
/// that comes out different for each (`src`, `${workspaceFolder}`) names no one place, and `..` may.
fn terminal_start(settings: &Value, folders: &[Folder], home: &Path, is_dir: &dyn Fn(&Path) -> bool) -> TerminalStart {
    let written = settings["terminal.integrated.cwd"].as_str().map(str::trim).filter(|w| !w.is_empty());
    let folder = written.and_then(|written| {
        let from = |f: &Folder| Some(paths::resolve(&f.path, &expand(written, f, folders, home)?, home));
        let mut starts = folders.iter().map(from);
        let first = starts.next()??;
        (starts.all(|s| s.as_ref() == Some(&first)) && is_dir(&first)).then_some(first)
    });
    let split_there = matches!(settings["terminal.integrated.splitCwd"].as_str(), Some("initial" | "workspaceRoot"));
    TerminalStart { folder, split_there }
}

/// `written` with VS Code's variables filled in for a terminal of `folder`; None with one Tern can't fill in.
fn expand(written: &str, folder: &Folder, folders: &[Folder], home: &Path) -> Option<String> {
    let mut out = String::new();
    let mut rest = written;
    while let Some((before, after)) = rest.split_once("${") {
        let (name, after) = after.split_once('}')?;
        out.push_str(before);
        out.push_str(&match name.split_once(':') {
            None if name == "workspaceFolder" => folder.path.to_string_lossy().into_owned(),
            None if name == "userHome" => home.to_string_lossy().into_owned(),
            Some(("workspaceFolder", name)) => folders.iter().find(|f| f.name == name)?.path.to_string_lossy().into_owned(),
            Some(("env", name)) => std::env::var(name).ok()?,
            _ => return None,
        });
        rest = after;
    }
    out.push_str(rest);
    Some(out)
}

/// Add the workspace to a window, at the end of its list: a section named after the file, with a
/// project for each folder. Returns the section's id.
pub fn add_to(ws: &mut Workspace, file: &Path, cw: &CodeWorkspace) -> String {
    let sid = new_id();
    ws.sections.push(Section {
        id: sid.clone(),
        name: cw.name.clone(),
        color: Some(theme::next_group_color(&ws.used_colors())),
        collapsed: false,
        file: Some(file.to_path_buf()),
        terminals: cw.terminals.clone(),
        section: None,
    });
    ws.groups.extend(cw.folders.iter().map(|folder| project(&sid, folder)));
    sid
}

/// A new window that holds only this workspace, with no terminal yet: where the first one starts may have to
/// be asked, in the window.
pub fn new_window(file: &Path, cw: &CodeWorkspace) -> Workspace {
    let first = cw.folders.first().map_or_else(paths::home, |f| f.path.clone());
    let mut ws = Workspace { name: cw.name.clone(), terminals: vec![], active_terminal_id: None, ..Workspace::new(&first) };
    let sid = add_to(&mut ws, file, cw);
    ws.shown = Some(workspace_key(&sid));
    ws
}

/// Match the section's projects to the folders its file lists now, in the file's order; those listed
/// but not there now come last. A project of the list on a folder that is new in the file joins the
/// workspace, as one that left it does when it is back. A folder no longer listed goes; in `live` (the groups with a terminal)
/// it stays, as a project of its own after the workspace (in the section that is in), so nothing running is closed. Names given
/// here are kept. Returns whether anything changed.
pub fn sync(ws: &mut Workspace, sid: &str, cw: &CodeWorkspace, live: &HashSet<String>) -> bool {
    let before = (ws.groups.clone(), ws.loose_at);
    let heading = ws.heading_of(sid).map(String::from);
    let section = ws.sections.iter_mut().find(|s| s.id == sid);
    let started = section.map(|s| std::mem::replace(&mut s.terminals, cw.terminals.clone()));
    let mut used = ws.used_colors();
    // The list, with the terminals in no group (None) where they come.
    let mut list: Vec<Option<Group>> = std::mem::take(&mut ws.groups).into_iter().map(Some).collect();
    list.insert(ws.loose_at.min(list.len()), None);
    let of_section = |g: &Option<Group>| g.as_ref().is_some_and(|g| g.section.as_deref() == Some(sid));
    let mut at = list.iter().position(of_section).unwrap_or(list.len());
    let mut old: Vec<Group> = list.extract_if(.., |g| of_section(g)).flatten().collect();
    // The workspace's own terminals are in no folder of the file.
    let mut now: Vec<Group> = old.extract_if(.., |g| g.is_own()).collect();
    for folder in &cw.folders {
        // Called what the file calls it: with no row of its own in the list, it can't be renamed in Tern.
        let placed = |g: Group| Group { name: folder.name.clone(), section: Some(sid.to_string()), root: folder.repository.clone(), color: None, ..g };
        // Listed before; or it left the file and kept its terminals, or is a project of the list already.
        let free = |g: &Option<Group>| g.as_ref().is_some_and(|g| (g.section.is_none() || g.section == heading) && g.folder == folder.path);
        if let Some(i) = old.iter().position(|g| g.folder == folder.path) {
            now.push(placed(old.remove(i)));
        } else if let Some(i) = list.iter().position(free) {
            now.extend(list.remove(i).map(placed));
            at -= (i < at) as usize;
        } else {
            now.push(project(sid, folder));
        }
    }
    now.extend(old.extract_if(.., |g| cw.absent.contains(&g.folder)));
    old.retain(|g| live.contains(&g.id));
    // A project of its own has a colour of its own.
    let left = old.into_iter().map(|g| {
        let color = Some(theme::next_group_color(&used));
        used.push(color.clone());
        Group { section: heading.clone(), color, ..g }
    });
    list.splice(at..at, now.into_iter().chain(left).map(Some));
    ws.loose_at = list.iter().position(Option::is_none).unwrap_or(list.len());
    ws.groups = list.into_iter().flatten().collect();
    before != (ws.groups.clone(), ws.loose_at) || started.is_some_and(|s| s != cw.terminals)
}

/// A project of the section `sid` for one of the file's folders. Its colour is the section's.
fn project(sid: &str, folder: &Folder) -> Group {
    Group { id: new_id(), name: folder.name.clone(), color: None, section: Some(sid.to_string()), folder: folder.path.clone(), root: folder.repository.clone() }
}

/// What to say about the folders a workspace file lists that could not be used; None when all could.
pub fn missing_text(file: &Path, cw: &CodeWorkspace) -> Option<String> {
    let shown = paths::file_name(file);
    match cw.missing.len() {
        0 => None,
        1 => Some(format!("1 folder of {shown} was not found: {}", cw.missing[0])),
        n => Some(format!("{n} folders of {shown} were not found: {}", cw.missing.join(", "))),
    }
}

/// The one of `files` that is `file` spelled another way: through a symlink, or in other letter case.
pub fn same_file(file: &Path, files: &[PathBuf]) -> Option<PathBuf> {
    let real = file.canonicalize().ok()?;
    files.iter().find(|f| f.canonicalize().is_ok_and(|f| f == real)).cloned()
}

/// When the file was last written; None when it can't be asked.
pub fn modified(file: &Path) -> Option<SystemTime> {
    std::fs::metadata(file).and_then(|m| m.modified()).ok()
}

/// `text` as plain JSON: without the comments and trailing commas VS Code allows in these files.
fn plain_json(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.trim_start_matches('\u{feff}').chars().peekable();
    // A comma is written once what follows it turns out not to close a list or an object.
    let mut comma = false;
    while let Some(ch) = chars.next() {
        match ch {
            '/' if chars.peek() == Some(&'/') => while chars.next_if(|c| *c != '\n').is_some() {},
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                let mut last = ' ';
                for c in chars.by_ref() {
                    if last == '*' && c == '/' {
                        break;
                    }
                    last = c;
                }
            }
            c if c.is_whitespace() => out.push(c),
            c => {
                if comma && !matches!(c, '}' | ']') {
                    out.push(',');
                }
                comma = c == ',';
                if !comma {
                    out.push(c);
                }
                if c == '"' {
                    let mut escaped = false;
                    for c in chars.by_ref() {
                        out.push(c);
                        if c == '"' && !escaped {
                            break;
                        }
                        escaped = c == '\\' && !escaped;
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{CodeWorkspace, Folder, Names, add_to, is_file, new_window, parse, read, sync};
    use crate::store::{Group, TerminalStart, Workspace, workspace_key};
    use std::collections::HashSet;
    use std::path::{Path, PathBuf};

    const FILE: &str = "/w/app.code-workspace";

    fn on_disk(p: &Path) -> bool {
        ["/w/frontend", "/shared/backend"].contains(&p.to_str().unwrap_or(""))
    }

    /// serde_json counts its depth anew inside a value of this name, which older versions had no limit for: a small
    /// file then used up the stack, and Tern ended. Background work has a stack this small on macOS.
    #[test]
    fn a_file_nested_without_end_is_refused() {
        let mut text = String::from("1");
        for _ in 0..12 {
            let inner = serde_json::to_string(&text).unwrap();
            text = format!("{}{{\"$serde_json::private::RawValue\":{inner}}}{}", "[".repeat(120), "]".repeat(120));
        }
        let text = format!("{{\"folders\":{text}}}");
        assert!(text.len() < 100_000, "{} bytes", text.len());
        let read = std::thread::Builder::new().stack_size(512 * 1024).spawn(move || parse(&text, Path::new("/a/x.code-workspace"), &|_| true).is_err());
        assert!(read.unwrap().join().unwrap());
    }

    #[test]
    fn reads_folders_past_comments_and_trailing_commas() {
        let text = r#"{
          // two repositories
          "folders": [
            { "name": "Frontend", "path": "frontend", },
            { "path": "../shared/backend" }, /* no name */
            { "path": "missing" },
            { "uri": "vscode-remote://ssh/host/x" },
            { "path": "./frontend/" },
          ],
          "settings": { "a": "http://x//y", "b": "say \"hi\" // still text", },
        }"#;
        let got = parse(text, Path::new(FILE), &on_disk).unwrap();
        assert_eq!(
            got,
            CodeWorkspace {
                name: "app".into(),
                folders: vec![
                    Folder { path: PathBuf::from("/w/frontend"), name: "Frontend".into(), repository: None },
                    Folder { path: PathBuf::from("/shared/backend"), name: "backend".into(), repository: None },
                ],
                missing: vec!["missing".into(), "vscode-remote://ssh/host/x".into()],
                absent: vec!["/w/missing".into()],
                terminals: TerminalStart::default(),
            }
        );
    }

    #[test]
    fn text_in_the_file_is_never_taken_for_a_comment_or_a_trailing_comma() {
        // Names with what would be cut outside a string, a backslash before the closing quote, and a comment
        // between a trailing comma and the bracket it trails.
        let text = "\u{feff}{\"folders\":[{\"name\":\"a, ] /* b */ \\\\\",\"path\":\"frontend\"}, // last\n /* really */ ]}";
        let got = parse(text, Path::new(FILE), &on_disk).unwrap();
        assert_eq!(got.folders[0].name, "a, ] /* b */ \\");
    }

    #[test]
    fn says_what_is_wrong_with_a_file() {
        let file = Path::new(FILE);
        assert_eq!(parse("{ nope", file, &on_disk), Err("app.code-workspace is not a workspace file".into()));
        assert_eq!(parse("[1, 2]", file, &on_disk), Err("app.code-workspace is not a workspace file".into()));
        assert_eq!(parse("", file, &on_disk), Err("app.code-workspace is not a workspace file".into()));
        assert_eq!(parse("{\"folders\":[{\"path\":\"frontend\"},,]}", file, &on_disk), Err("app.code-workspace is not a workspace file".into()));
        assert_eq!(parse(r#"{"folders":[{"path":"gone"}]}"#, file, &on_disk), Err("app.code-workspace lists no folder that exists".into()));
        assert_eq!(parse(r#"{"settings":{}}"#, file, &on_disk), Err("app.code-workspace lists no folder that exists".into()));
        assert_eq!(read(Path::new("/nowhere/app.code-workspace")), Err("Could not read app.code-workspace".into()));
    }

    #[test]
    fn folders_of_one_repository_are_each_kept_with_it() {
        let top = std::env::temp_dir().join(format!("tern-cw-{}", std::process::id()));
        for d in ["mono/.git", "mono/web", "mono/api", "site/.git", "plain"] {
            std::fs::create_dir_all(top.join(d)).unwrap();
        }
        let file = top.join("all.code-workspace");
        std::fs::write(&file, r#"{"folders":[{"path":"mono/web"},{"path":"mono/api"},{"path":"site"},{"path":"plain"}]}"#).unwrap();
        let mono = Some(top.join("mono"));
        let got: Vec<(String, Option<PathBuf>)> = read(&file).unwrap().folders.into_iter().map(|f| (f.name, f.repository)).collect();
        assert_eq!(got, [("web".into(), mono.clone()), ("api".into(), mono), ("site".into(), None), ("plain".into(), None)]);
        let _ = std::fs::remove_dir_all(&top);
    }

    #[test]
    fn knows_a_workspace_file_by_its_extension() {
        assert!(is_file(Path::new("/w/app.code-workspace")) && is_file(Path::new("/w/APP.CODE-WORKSPACE")));
        assert!(!is_file(Path::new("/w/app.workspace")) && !is_file(Path::new("/w/code-workspace")) && !is_file(Path::new("/w/app.json")));
    }

    fn cw(folders: &[(&str, &str)]) -> CodeWorkspace {
        let folder = |(path, name): &(&str, &str)| Folder { path: PathBuf::from(path), name: (*name).into(), repository: None };
        CodeWorkspace {
            name: "app".into(),
            folders: folders.iter().map(folder).collect(),
            missing: vec![],
            absent: vec![],
            terminals: TerminalStart::default(),
        }
    }

    fn listed(ws: &Workspace, sid: &str) -> Vec<String> {
        ws.groups.iter().filter(|g| g.section.as_deref() == Some(sid)).map(|g| format!("{}={}", g.name, g.folder.display())).collect()
    }

    #[test]
    fn a_new_window_holds_the_workspace() {
        let mut two = cw(&[("/w/frontend", "Frontend"), ("/w/backend", "backend")]);
        two.folders[1].repository = Some("/w".into());
        let ws = new_window(Path::new(FILE), &two);
        assert_eq!((ws.name.as_str(), ws.sections.len(), ws.terminals.len()), ("app", 1, 0));
        let sid = ws.sections[0].id.clone();
        assert_eq!((ws.sections[0].name.as_str(), ws.sections[0].file.as_deref()), ("app", Some(Path::new(FILE))));
        assert_eq!(ws.shown, Some(workspace_key(&sid)), "on screen with no terminal");
        assert_eq!(listed(&ws, &sid), ["Frontend=/w/frontend", "backend=/w/backend"]);
        assert_eq!((ws.groups[0].root.clone(), ws.groups[1].root.clone()), (None, Some(PathBuf::from("/w"))));
        assert!(ws.sections[0].color.is_some() && ws.groups.iter().all(|g| g.color.is_none()), "one colour for all of it");
    }

    #[test]
    fn terminals_start_where_the_file_says() {
        let start = |settings: &str| {
            let text = format!(r#"{{"folders":[{{"name":"Frontend","path":"frontend"}},{{"path":"/shared/backend"}}],"settings":{{{settings}}}}}"#);
            let there = |p: &Path| on_disk(p) || ["/w", "/shared/backend/api"].contains(&p.to_str().unwrap_or(""));
            parse(&text, Path::new(FILE), &there).unwrap().terminals
        };
        let cwd = |written: &str| start(&format!(r#""terminal.integrated.cwd":"{written}""#)).folder;
        assert_eq!(cwd("/w"), Some("/w".into()), "the folder the file is in, which is none of its folders");
        assert_eq!(cwd("${workspaceFolder:backend}/api"), Some("/shared/backend/api".into()));
        assert_eq!(cwd("${workspaceFolder:Frontend}/.."), Some("/w".into()));
        // Another place for each folder, one that isn't there, and what Tern can't fill in: ask.
        for written in ["${workspaceFolder}", ".", "..", "/gone", "${workspaceFolder:nope}", "${command:pick}", "${broken", "  "] {
            assert_eq!(cwd(written), None, "{written}");
        }
        assert_eq!(start(""), TerminalStart::default());
        assert!(start(r#""terminal.integrated.splitCwd":"initial""#).split_there && !start(r#""terminal.integrated.splitCwd":"inherited""#).split_there);
        // Folders side by side have one parent, so there `..` is one place, as in VS Code.
        let text = r#"{"folders":[{"path":"a"},{"path":"b"}],"settings":{"terminal.integrated.cwd":".."}}"#;
        assert_eq!(parse(text, Path::new(FILE), &|_| true).unwrap().terminals.folder, Some("/w".into()));
    }

    #[test]
    fn panels_name_folders_as_the_file_does() {
        let names = Names { workspace: "app".into(), folders: vec![("/w/frontend".into(), "Frontend".into())] };
        assert_eq!((names.of(Path::new("/w/frontend")), names.of(Path::new("/w/other"))), ("Frontend".into(), "other".into()));
    }

    #[test]
    fn a_workspaces_own_terminals_stay_with_it() {
        let mut ws = Workspace::new(Path::new("/p/site"));
        let sid = add_to(&mut ws, Path::new(FILE), &cw(&[("/w/frontend", "frontend")]));
        let own = Group { id: sid.clone(), name: "app".into(), color: None, section: Some(sid.clone()), folder: "/w".into(), root: None };
        assert!(own.is_own() && !ws.groups[0].is_own());
        ws.groups.insert(0, own);
        let live: HashSet<String> = [sid.clone()].into();
        assert!(sync(&mut ws, &sid, &cw(&[("/w/backend", "backend")]), &live));
        assert_eq!(listed(&ws, &sid), ["app=/w", "backend=/w/backend"], "no folder of the file, and not taken out for that");
        // Only the settings changed.
        let mut moved = cw(&[("/w/backend", "backend")]);
        moved.terminals.folder = Some("/w".into());
        assert!(sync(&mut ws, &sid, &moved, &live) && !sync(&mut ws, &sid, &moved, &live));
        assert_eq!(ws.sections[0].terminals.folder.as_deref(), Some(Path::new("/w")));
    }

    #[test]
    fn a_workspace_follows_its_file() {
        let mut ws = Workspace::new(Path::new("/p/site"));
        let sid = add_to(&mut ws, Path::new(FILE), &cw(&[("/w/frontend", "frontend"), ("/w/backend", "backend"), ("/w/old", "old")]));
        let last = add_to(&mut ws, Path::new("/w/b.code-workspace"), &cw(&[("/w/frontend", "other")]));
        // The folder the window was opened on, its terminals in no group, comes after the first workspace.
        ws.loose_at = 3;
        let id_of = |ws: &Workspace, name: &str| ws.groups.iter().find(|g| g.name == name).map(|g| g.id.clone()).unwrap_or_default();
        let live: HashSet<String> = [id_of(&ws, "backend")].into();
        let now = cw(&[("/w/api", "api"), ("/w/frontend", "Renamed")]);
        assert!(sync(&mut ws, &sid, &now, &live));
        assert_eq!(listed(&ws, &sid), ["api=/w/api", "Renamed=/w/frontend"], "the file's folders, in its order, with the names it gives them");
        let order: Vec<&str> = ws.groups.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(order, ["api", "Renamed", "backend", "other"], "a folder with a terminal stays, as a project after the workspace; one without goes");
        assert_eq!(ws.groups[2].section, None);
        let colors: HashSet<Option<&str>> = [&ws.groups[0], &ws.groups[2], &ws.groups[3]].into_iter().map(|g| ws.color_of(g)).collect();
        assert!(colors.len() == 3 && !colors.contains(&None), "it gets a colour of its own, unlike both workspaces' ({colors:?})");
        assert_eq!(ws.loose_at, 3, "still before the second workspace");
        assert_eq!(listed(&ws, &last), ["other=/w/frontend"], "another workspace's project on the same folder is its own");
        assert!(!sync(&mut ws, &sid, &now, &live), "nothing to do the second time");
        // Back in the file (another branch was checked out and left), it is the project that stayed.
        let again = cw(&[("/w/api", "api"), ("/w/frontend", "Renamed"), ("/w/backend", "backend")]);
        assert!(sync(&mut ws, &sid, &again, &live));
        assert_eq!(listed(&ws, &sid), ["api=/w/api", "Renamed=/w/frontend", "backend=/w/backend"]);
        assert!(live.contains(&id_of(&ws, "backend")) && ws.groups.len() == 4, "with its terminals, not a second one");
        assert_eq!(ws.groups[2].color, None, "in the workspace's colour again");
        assert!(sync(&mut ws, &sid, &now, &live));
        // A folder still listed that isn't there, on a drive not connected now, keeps its project.
        let unplugged = CodeWorkspace { absent: vec!["/w/frontend".into()], ..cw(&[("/w/api", "api")]) };
        assert!(!sync(&mut ws, &sid, &unplugged, &live));
        assert_eq!(listed(&ws, &sid), ["api=/w/api", "Renamed=/w/frontend"]);
    }

    #[test]
    fn a_folder_that_leaves_a_workspace_in_a_section_stays_in_the_section() {
        let mut ws = Workspace::new(Path::new("/p/site"));
        let both = cw(&[("/w/frontend", "frontend"), ("/w/backend", "backend")]);
        let sid = add_to(&mut ws, Path::new(FILE), &both);
        ws.sections[0].section = Some("heading".into());
        let live: HashSet<String> = [ws.groups[1].id.clone()].into();
        assert!(sync(&mut ws, &sid, &cw(&[("/w/frontend", "frontend")]), &live));
        assert_eq!((ws.groups[1].name.as_str(), ws.groups[1].section.as_deref()), ("backend", Some("heading")), "beside the workspace, as in the list");
        assert!(sync(&mut ws, &sid, &both, &live));
        assert_eq!(listed(&ws, &sid), ["frontend=/w/frontend", "backend=/w/backend"], "back in the file, it is the workspace's again");
    }
}
