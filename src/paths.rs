//! Path helpers: shortening paths for display, resolving what you typed.

use std::path::{Component, Path, PathBuf};

pub fn home() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"))
}

/// Replace the home folder prefix with `~`.
pub fn tildify(p: &Path, home: &Path) -> String {
    if p == home {
        return "~".into();
    }
    match p.strip_prefix(home) {
        Ok(rest) if !home.as_os_str().is_empty() => format!("~/{}", rest.display()),
        _ => p.display().to_string(),
    }
}

/// Shorten every folder except the last `keep` to its first letter: `~/D/C/terminal/src`.
pub fn abbreviate(p: &Path, home: &Path, keep: usize) -> String {
    let t = tildify(p, home);
    let parts: Vec<&str> = t.split('/').collect();
    if parts.len() <= keep + 1 {
        return t;
    }
    let cut = parts.len() - keep;
    let mut out: Vec<String> = parts[..cut]
        .iter()
        .enumerate()
        .map(|(i, s)| {
            if i == 0 && (*s == "~" || s.is_empty()) {
                (*s).to_string()
            } else if let Some(rest) = s.strip_prefix('.') {
                format!(".{}", rest.chars().next().map(String::from).unwrap_or_default())
            } else {
                s.chars().next().map(String::from).unwrap_or_default()
            }
        })
        .collect();
    out.extend(parts[cut..].iter().map(|s| (*s).to_string()));
    out.join("/")
}

pub fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string())
}

/// Resolve `target` against `base`, handling `~`, `.` and `..`, without touching the disk.
pub fn resolve(base: &Path, target: &str, home: &Path) -> PathBuf {
    let joined = if target == "~" {
        home.to_path_buf()
    } else if let Some(rest) = target.strip_prefix("~/") {
        home.join(rest)
    } else if target.starts_with('/') {
        PathBuf::from(target)
    } else {
        base.join(target)
    };
    let mut out = PathBuf::from("/");
    for c in joined.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(s) => out.push(s),
            _ => {}
        }
    }
    out
}

/// Paths as a shell (or Claude Code) reads them when they are dropped on a terminal: each one with a
/// backslash before characters the shell would treat specially, as Terminal.app does, separated by spaces
/// and followed by a space.
pub fn drop_text(paths: &[PathBuf]) -> String {
    let mut out = String::new();
    for p in paths {
        for ch in p.to_string_lossy().chars() {
            if !(ch.is_alphanumeric() || "/._-+,@%:=".contains(ch)) {
                out.push('\\');
            }
            out.push(ch);
        }
        out.push(' ');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropped_paths_are_escaped_for_the_shell() {
        let paths = [PathBuf::from("/Users/me/Screen Shot (2).png"), PathBuf::from("/tmp/it's&$x;~/café.rs")];
        assert_eq!(drop_text(&paths), "/Users/me/Screen\\ Shot\\ \\(2\\).png /tmp/it\\'s\\&\\$x\\;\\~/café.rs ");
        assert_eq!(drop_text(&[PathBuf::from("/a/b-c_d.e")]), "/a/b-c_d.e ");
    }

    fn home() -> PathBuf {
        PathBuf::from("/Users/me")
    }

    #[test]
    fn tildify_and_abbreviate() {
        let h = home();
        assert_eq!(tildify(Path::new("/Users/me"), &h), "~");
        assert_eq!(tildify(Path::new("/Users/me/code"), &h), "~/code");
        assert_eq!(tildify(Path::new("/Users/meow"), &h), "/Users/meow");
        assert_eq!(abbreviate(Path::new("/Users/me/Developer/Contribute/terminal/src"), &h, 2), "~/D/C/terminal/src");
        assert_eq!(abbreviate(Path::new("/Users/me/code"), &h, 2), "~/code");
        assert_eq!(abbreviate(Path::new("/Users/me/.config/nvim/lua"), &h, 2), "~/.c/nvim/lua");
        assert_eq!(abbreviate(Path::new("/usr/local/lib/node"), &h, 2), "/u/l/lib/node");
    }

    #[test]
    fn resolve_paths() {
        let h = home();
        let b = Path::new("/a/b");
        assert_eq!(resolve(b, "c.txt", &h), PathBuf::from("/a/b/c.txt"));
        assert_eq!(resolve(b, "./c.txt", &h), PathBuf::from("/a/b/c.txt"));
        assert_eq!(resolve(b, "../c.txt", &h), PathBuf::from("/a/c.txt"));
        assert_eq!(resolve(b, "/x/y", &h), PathBuf::from("/x/y"));
        assert_eq!(resolve(b, "~/x", &h), PathBuf::from("/Users/me/x"));
    }
}
