//! Path helpers: shortening paths for display, resolving what you typed.

use std::path::{Component, MAIN_SEPARATOR, Path, PathBuf};

/// Where paths begin, for want of anything better.
const ROOT: &str = if cfg!(windows) { r"C:\" } else { "/" };

pub fn home() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from(ROOT))
}

/// Replace the home folder prefix with `~`.
pub fn tildify(p: &Path, home: &Path) -> String {
    if p == home {
        return "~".into();
    }
    match p.strip_prefix(home) {
        Ok(rest) if !home.as_os_str().is_empty() => format!("~{MAIN_SEPARATOR}{}", rest.display()),
        _ => p.display().to_string(),
    }
}

/// Shorten every folder except the last `keep` to its first letter: `~/D/C/terminal/src`.
pub fn abbreviate(p: &Path, home: &Path, keep: usize) -> String {
    let t = tildify(p, home);
    let parts: Vec<&str> = t.split(MAIN_SEPARATOR).collect();
    if parts.len() <= keep + 1 {
        return t;
    }
    let cut = parts.len() - keep;
    let mut out: Vec<String> = parts[..cut]
        .iter()
        .enumerate()
        .map(|(i, s)| {
            if i == 0 && (*s == "~" || s.is_empty() || s.ends_with(':')) {
                (*s).to_string()
            } else if let Some(rest) = s.strip_prefix('.') {
                format!(".{}", rest.chars().next().map(String::from).unwrap_or_default())
            } else {
                s.chars().next().map(String::from).unwrap_or_default()
            }
        })
        .collect();
    out.extend(parts[cut..].iter().map(|s| (*s).to_string()));
    out.join(std::path::MAIN_SEPARATOR_STR)
}

pub fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string())
}

/// `path` as seen from the one of `folders` it is in (the innermost, if one holds another). None when
/// it is in none of them.
pub fn relative<'a>(path: &'a Path, folders: &[PathBuf]) -> Option<&'a Path> {
    folders.iter().filter_map(|f| path.strip_prefix(f).ok()).min_by_key(|rest| rest.components().count())
}

/// Resolve `target` against `base`, handling `~`, `.` and `..`, without touching the disk.
pub fn resolve(base: &Path, target: &str, home: &Path) -> PathBuf {
    let own = target.strip_prefix('~').and_then(|rest| if rest.is_empty() { Some(rest) } else { rest.strip_prefix(std::path::is_separator) });
    let joined = match own {
        Some(rest) => home.join(rest),
        // Git's bash writes a drive as a folder: /c/Users.
        None => match from_windows_shell(target).filter(|_| cfg!(windows)) {
            Some(path) => PathBuf::from(path),
            None => base.join(target),
        },
    };
    let mut out = PathBuf::new();
    for c in joined.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            // On Windows a path begins with its drive.
            _ => out.push(c),
        }
    }
    out
}

/// A path with the separators of this system: git and imports write `/` on Windows too.
pub fn native(path: PathBuf) -> PathBuf {
    if cfg!(windows) { path.components().collect() } else { path }
}

/// The file `name` of a repository or project in `root`. Such names have `/` in them on every system, as git's do.
pub fn in_root(root: &Path, name: &str) -> PathBuf {
    native(root.join(name))
}

/// The other way around: how git and the palette name a file by its path in the root.
pub fn slashed(path: &Path) -> String {
    let name = path.to_string_lossy();
    if cfg!(windows) { name.replace('\\', "/") } else { name.into_owned() }
}

/// A folder as a shell on Windows says it: `C:\Users\me`, bash's `/c/Users/me`, or either in a `file://` URL.
pub fn from_windows_shell(said: &str) -> Option<String> {
    let url = said.strip_prefix("file://").and_then(|rest| rest.get(rest.find('/')?..));
    let said = url.map_or_else(|| said.to_string(), percent_decoded);
    if said.starts_with(r"\\") {
        return Some(said);
    }
    let path = said.strip_prefix('/').unwrap_or(&said);
    let mut chars = path.chars();
    let drive = chars.next().filter(char::is_ascii_alphabetic)?;
    let rest = match chars.as_str().strip_prefix(':') {
        Some(rest) => rest,
        // Only bash's has a slash before the drive and no colon after it.
        None => said.starts_with('/').then_some(chars.as_str())?,
    };
    if !(rest.is_empty() || rest.starts_with(['/', '\\'])) {
        return None;
    }
    let rest = rest.replace('/', r"\");
    Some(format!("{}:{}", drive.to_ascii_uppercase(), if rest.is_empty() { r"\" } else { &rest }))
}

/// `%20` as the character it stands for.
pub fn percent_decoded(text: &str) -> String {
    let mut out = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((&b, after)) = rest.split_first() {
        let byte = after.get(..2).filter(|_| b == b'%').and_then(|hex| u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok());
        out.push(byte.unwrap_or(b));
        rest = if byte.is_some() { &after[2..] } else { after };
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The file or folder a `file://` URL names; None for any other URL.
pub fn from_url(url: &str) -> Option<PathBuf> {
    let path = url::Url::parse(url).ok().filter(|u| u.scheme() == "file")?.to_file_path().ok()?;
    // A folder's URL ends with a slash, which would be saved with the project's folder.
    Some(path.components().collect())
}

/// The folder to open for a file with no workspace open: the git repository it is in, else its own folder.
pub fn project_of(file: &Path) -> Option<&Path> {
    let folder = file.parent()?;
    Some(repository_of(folder).unwrap_or(folder))
}

/// The git repository `dir` is in, or is.
pub fn repository_of(dir: &Path) -> Option<&Path> {
    dir.ancestors().find(|d| d.join(".git").exists())
}

/// Paths as a shell (or Claude Code) reads them when they are dropped on a terminal, each followed by a space.
/// `as_windows` is for PowerShell, cmd and programs on Windows; its bash wants slashes, and backslashes only to escape.
pub fn drop_text(paths: &[PathBuf], as_windows: bool) -> String {
    let text = |path: &PathBuf| if as_windows { quoted(&path.to_string_lossy()) } else { escaped(&slashed(path)) };
    paths.iter().map(|path| text(path) + " ").collect()
}

/// With a backslash before characters the shell would treat specially, as Terminal.app does.
fn escaped(path: &str) -> String {
    let mut out = String::new();
    for ch in path.chars() {
        if !(ch.is_alphanumeric() || "/._-+,@%:=".contains(ch)) {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

/// In quotes when PowerShell or cmd would split it. Only PowerShell reads a `$`, and not in single quotes.
fn quoted(path: &str) -> String {
    if path.contains(['$', '`']) {
        format!("'{}'", path.replace('\'', "''"))
    } else if path.chars().all(|ch| ch.is_alphanumeric() || r"\/._-+:~".contains(ch)) {
        path.to_string()
    } else {
        // A name can't have one of these in it on Windows.
        format!("\"{path}\"")
    }
}

/// The temporary folder by its full name: Windows may shorten it, as in `C:\Users\RUNNER~1`, but git and shells don't.
#[cfg(test)]
pub fn temp() -> PathBuf {
    let full = std::env::temp_dir().canonicalize().unwrap();
    full.to_str().and_then(|path| path.strip_prefix(r"\\?\")).map(PathBuf::from).unwrap_or(full)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_repository_a_folder_is_in() {
        let top = std::env::temp_dir().join(format!("tern-repository-{}", std::process::id()));
        let inner = top.join("mono/packages/web");
        std::fs::create_dir_all(&inner).unwrap();
        std::fs::create_dir_all(top.join("mono/.git")).unwrap();
        assert_eq!(repository_of(&inner), Some(top.join("mono").as_path()));
        assert_eq!(repository_of(&top.join("mono")), Some(top.join("mono").as_path()));
        let _ = std::fs::remove_dir_all(&top);
    }

    #[test]
    fn dropped_paths_are_escaped_for_the_shell() {
        assert_eq!(escaped("/Users/me/Screen Shot (2).png"), "/Users/me/Screen\\ Shot\\ \\(2\\).png");
        assert_eq!(escaped("/tmp/it's&$x;~/café.rs"), "/tmp/it\\'s\\&\\$x\\;\\~/café.rs");
        assert_eq!(drop_text(&["/a/b-c_d.e".into(), "/a/c".into()], false), "/a/b-c_d.e /a/c ");
    }

    #[test]
    fn dropped_paths_are_quoted_for_powershell_and_cmd() {
        assert_eq!(quoted(r"C:\Users\me\café-1.rs"), r"C:\Users\me\café-1.rs");
        assert_eq!(quoted(r"C:\Program Files\a (2).png"), "\"C:\\Program Files\\a (2).png\"");
        assert_eq!(quoted(r"C:\it's\$x.rs"), r"'C:\it''s\$x.rs'");
    }

    #[test]
    fn reads_the_folder_a_windows_shell_says() {
        let read = |said| from_windows_shell(said);
        for said in [r"C:\Users\me", "C:/Users/me", "/c/Users/me", "/C:/Users/me", "file:///C:/Users/me", "file://PC/c/Users/me"] {
            assert_eq!(read(said).as_deref(), Some(r"C:\Users\me"), "{said}");
        }
        assert_eq!(read("file:///d:/My%20Code/caf%C3%A9").as_deref(), Some(r"D:\My Code\café"));
        assert_eq!(read("/c").as_deref(), Some(r"C:\"));
        assert_eq!(read(r"D:\").as_deref(), Some(r"D:\"));
        assert_eq!(read(r"\\server\share\a").as_deref(), Some(r"\\server\share\a"));
        for other in ["", "/", "/home/me", "file://wsl/home/me", "~/code", "c/Users", "src", "C:notes"] {
            assert_eq!(read(other), None, "{other}");
        }
    }

    #[test]
    #[cfg(windows)]
    fn dropped_paths_are_written_for_each_shell() {
        let dropped = [r"C:\Users\me\a b.txt".into(), r"C:\x.md".into()];
        assert_eq!(drop_text(&dropped, true), "\"C:\\Users\\me\\a b.txt\" C:\\x.md ");
        assert_eq!(drop_text(&dropped, false), "C:/Users/me/a\\ b.txt C:/x.md ", "for Git's bash");
    }

    #[test]
    #[cfg(windows)]
    fn file_urls_become_windows_paths() {
        let path = |url| from_url(url).map(|p| p.display().to_string());
        assert_eq!(path("file:///C:/Users/me/a%20b.md").as_deref(), Some(r"C:\Users\me\a b.md"));
        assert_eq!(path("https://example.com/a.md"), None);
        assert_eq!(in_root(Path::new(r"C:\src"), "app/a.rs").display().to_string(), r"C:\src\app\a.rs");
        assert_eq!(slashed(Path::new(r"app\a.rs")), "app/a.rs");
    }

    #[test]
    #[cfg(unix)]
    fn file_urls_become_paths() {
        let path = |url| from_url(url).map(|p| p.display().to_string());
        assert_eq!(path("file:///Users/me/notes.md").as_deref(), Some("/Users/me/notes.md"));
        assert_eq!(path("file:///tmp/caf%C3%A9%20%E6%97%A5%E6%9C%AC%20100%25%20%231.txt").as_deref(), Some("/tmp/café 日本 100% #1.txt"));
        assert_eq!(path("file://localhost/etc/hosts").as_deref(), Some("/etc/hosts"));
        assert_eq!(path("file:///Users/me/code/").as_deref(), Some("/Users/me/code"), "a folder's slash is not kept");
        assert_eq!(path("file:///").as_deref(), Some("/"));
        for other in ["https://example.com/a.md", "tern://open", "/Users/me/notes.md", "file://server/share/a.md", ""] {
            assert_eq!(path(other), None, "{other}");
        }
    }

    #[test]
    fn a_files_project_is_its_repository_or_its_folder() {
        let dir = std::env::temp_dir().join(format!("tern-paths-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("repo/.git")).unwrap();
        std::fs::create_dir_all(dir.join("repo/src/deep")).unwrap();
        assert_eq!(project_of(&dir.join("repo/src/deep/a.rs")), Some(dir.join("repo").as_path()));
        assert_eq!(project_of(&dir.join("repo/a.rs")), Some(dir.join("repo").as_path()));
        assert_eq!(project_of(&dir.join("notes.txt")), Some(dir.as_path()));
        assert_eq!(project_of(Path::new("/")), None);
        std::fs::remove_dir_all(dir).ok();
    }

    fn home() -> PathBuf {
        PathBuf::from("/Users/me")
    }

    #[test]
    fn tildify_and_abbreviate() {
        let h = home();
        let tildify = |path: &Path, home: &Path| slashed(super::tildify(path, home).as_ref());
        let abbreviate = |path: &Path, home: &Path, keep| slashed(super::abbreviate(&native(path.into()), home, keep).as_ref());
        assert_eq!(tildify(Path::new("/Users/me"), &h), "~");
        assert_eq!(tildify(Path::new("/Users/me/code"), &h), "~/code");
        assert_eq!(tildify(Path::new("/Users/meow"), &h), "/Users/meow");
        assert_eq!(abbreviate(Path::new("/Users/me/Developer/Contribute/terminal/src"), &h, 2), "~/D/C/terminal/src");
        assert_eq!(abbreviate(Path::new("/Users/me/code"), &h, 2), "~/code");
        assert_eq!(abbreviate(Path::new("/Users/me/.config/nvim/lua"), &h, 2), "~/.c/nvim/lua");
        assert_eq!(abbreviate(Path::new("/usr/local/lib/node"), &h, 2), "/u/l/lib/node");
    }

    #[test]
    fn relative_to_the_innermost_folder() {
        let folders = [PathBuf::from("/code/shop"), PathBuf::from("/code/shop/web"), PathBuf::from("/code/blog")];
        assert_eq!(relative(Path::new("/code/shop/api/main.rs"), &folders), Some(Path::new("api/main.rs")));
        assert_eq!(relative(Path::new("/code/shop/web/src/app.ts"), &folders), Some(Path::new("src/app.ts")));
        assert_eq!(relative(Path::new("/code/shop/website.md"), &folders), Some(Path::new("website.md")), "a longer name is not inside");
        assert_eq!(relative(Path::new("/code/notes.md"), &folders), None);
        assert_eq!(relative(Path::new("/code/shop/api/main.rs"), &[]), None);
    }

    #[test]
    fn resolve_paths() {
        let h = home();
        let b = Path::new("/a/b");
        assert_eq!(resolve(b, "c.txt", &h), PathBuf::from("/a/b/c.txt"));
        assert_eq!(resolve(b, "./c.txt", &h), PathBuf::from("/a/b/c.txt"));
        assert_eq!(resolve(b, "../c.txt", &h), PathBuf::from("/a/c.txt"));
        assert_eq!(resolve(b, "/etc/y", &h), PathBuf::from("/etc/y"));
        assert_eq!(resolve(b, "~/x", &h), PathBuf::from("/Users/me/x"));
    }
}
