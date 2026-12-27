//! The Windows side of an update, with curl and tar, which Windows has had since 2018. A program that runs can be renamed.

use std::path::{Path, PathBuf};
use std::process::Stdio;

use windows_sys::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};

use super::{Release, parse_checksum, run, user_agent};
use crate::{launch, process};

/// Has Tern.exe at its top. Chocolatey's package takes the same file.
pub const ASSET: &str = "Tern-windows-x64.zip";
/// Settings says it of a Tern that doesn't update itself.
pub const NOT_INSTALLED: &str =
    "This Tern doesn't update itself: it is a development build, or Chocolatey installed it and updates it with choco upgrade tern.";
const PROGRAM: &str = "Tern.exe";
/// What the program that was replaced is called until the next start, when it can be deleted.
const OLD: &str = "tern-old";

/// None for a development build, and for one Chocolatey installed: it wouldn't know of the new version.
pub fn installed_app() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let development = exe.ancestors().take(6).any(|dir| dir.join("Cargo.toml").exists());
    let chocolatey = exe.components().any(|part| part.as_os_str().eq_ignore_ascii_case("chocolatey"));
    (!development && !chocolatey).then_some(exe)
}

/// Delete what the last update replaced, which couldn't be while it ran.
pub fn tidy(app: &Path) {
    let _ = std::fs::remove_file(app.with_extension(OLD));
}

/// Start `app` (the updated Tern), which waits for this process to end.
pub fn open_after_exit(app: &Path) {
    let pid = std::process::id().to_string();
    let spawned = process::command(app).args([launch::AFTER, &pid]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    if let Err(e) = spawned {
        eprintln!("tern: could not reopen after the update: {e}");
    }
}

/// Windows' own copy, whatever else is on the PATH.
pub fn tool(name: &str) -> String {
    let system = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    format!(r"{system}\System32\{name}.exe")
}

/// Download `release`, check it and put it in place of `app`. It is unpacked next to it, so both renames stay on one disk.
pub fn download_and_replace(release: &Release, app: &Path) -> Result<(), String> {
    let parent = app.parent().ok_or("The app has no folder.")?;
    let stage = parent.join(format!(".tern-update-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&stage);
    std::fs::create_dir_all(&stage).map_err(|e| format!("Can't write to {}: {e}", parent.display()))?;
    let result = fetch_into(&stage, release).and_then(|new| swap(&new, app));
    let _ = std::fs::remove_dir_all(&stage);
    result
}

fn fetch_into(stage: &Path, release: &Release) -> Result<PathBuf, String> {
    let (curl, ua) = (tool("curl"), user_agent());
    let zip = stage.join(ASSET);
    let zip_s = zip.to_string_lossy();
    run(&curl, &["-fsSL", "--max-time", "900", "-A", &ua, "-o", &zip_s, &release.zip]).map_err(|e| format!("Download failed ({e})."))?;
    let sha_url = release.sha256.as_deref().ok_or("The release has no checksum file, so it can't be checked.")?;
    let expected =
        parse_checksum(&run(&curl, &["-fsSL", "--max-time", "60", "-A", &ua, sha_url])?).ok_or("The release's checksum file is not a SHA-256 checksum.")?;
    let bytes = std::fs::read(&zip).map_err(|e| format!("Couldn't checksum the download: {e}"))?;
    if sha256(&bytes).ok_or("Couldn't checksum the download.")? != expected {
        return Err("The download doesn't match the release's checksum.".into());
    }
    run(&tool("tar"), &["-xf", &zip_s, "-C", &stage.to_string_lossy()])?;
    let new = stage.join(PROGRAM);
    if !new.is_file() {
        return Err("The download has no app in it.".into());
    }
    // It is what the release says by now, so it can be run to ask its version.
    let version = run(&new.to_string_lossy(), &[launch::VERSION])?;
    let version = version.trim();
    if version != release.version {
        return Err(format!("The download is version {version}, not {}.", release.version));
    }
    Ok(new)
}

fn swap(new: &Path, app: &Path) -> Result<(), String> {
    tidy(app);
    let old = app.with_extension(OLD);
    std::fs::rename(app, &old).map_err(|e| format!("Can't replace {}: {e}", app.display()))?;
    if let Err(e) = std::fs::rename(new, app) {
        let _ = std::fs::rename(&old, app);
        return Err(format!("Can't replace {}: {e}", app.display()));
    }
    Ok(())
}

/// Lower-case, as `parse_checksum` gives it.
fn sha256(bytes: &[u8]) -> Option<String> {
    let mut hash = [0u8; 32];
    let len = u32::try_from(bytes.len()).ok()?;
    // SAFETY: each pointer comes with the length of what it points to, and there is no key.
    let status = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, std::ptr::null(), 0, bytes.as_ptr(), len, hash.as_mut_ptr(), hash.len() as u32) };
    (status == 0).then(|| hash.iter().map(|byte| format!("{byte:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksums() {
        assert_eq!(sha256(b"abc").as_deref(), Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"));
    }

    #[test]
    fn puts_the_new_program_in_place_twice() {
        let dir = std::env::temp_dir().join(format!("tern-swap-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (app, new) = (dir.join(PROGRAM), dir.join("new.exe"));
        std::fs::write(&app, "1").unwrap();
        for version in ["2", "3"] {
            std::fs::write(&new, version).unwrap();
            swap(&new, &app).unwrap();
            assert_eq!(std::fs::read_to_string(&app).unwrap(), version);
        }
        assert!(swap(&new, &app).is_err(), "there is no new one");
        assert_eq!(std::fs::read_to_string(&app).unwrap(), "3", "and the one there was is back");
        tidy(&app);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
