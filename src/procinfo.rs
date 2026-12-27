//! What a terminal's shell is doing: its current folder and the program in the foreground.
//! On macOS these are direct system calls, so nothing is spawned (the Electron version ran `lsof`).

use std::path::PathBuf;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;

#[cfg(target_os = "macos")]
pub fn cwd(pid: u32) -> Option<PathBuf> {
    use std::ffi::CStr;
    let mut info: libc::proc_vnodepathinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_vnodepathinfo>() as i32;
    let n = unsafe { libc::proc_pidinfo(pid as i32, libc::PROC_PIDVNODEPATHINFO, 0, &mut info as *mut _ as *mut libc::c_void, size) };
    if n != size {
        return None;
    }
    let raw = unsafe { CStr::from_ptr(info.pvi_cdir.vip_path.as_ptr() as *const libc::c_char) };
    let path = PathBuf::from(raw.to_string_lossy().into_owned());
    path.is_absolute().then_some(path)
}

#[cfg(all(unix, not(target_os = "macos")))]
pub fn cwd(pid: u32) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{pid}/cwd")).ok()
}

/// The process group in the foreground of the terminal whose controlling side is `fd`.
#[cfg(unix)]
pub fn foreground_group(fd: std::os::fd::RawFd) -> Option<u32> {
    let pgrp = unsafe { libc::tcgetpgrp(fd) };
    (pgrp > 0).then_some(pgrp as u32)
}

/// The processes in a process group.
#[cfg(target_os = "macos")]
pub fn group_pids(group: u32) -> Vec<u32> {
    // More than a group at a terminal holds; what doesn't fit is left out.
    let mut pids = [0 as libc::pid_t; 256];
    let n = unsafe { libc::proc_listpgrppids(group as i32, pids.as_mut_ptr() as *mut libc::c_void, std::mem::size_of_val(&pids) as i32) };
    pids.iter().take(n.max(0) as usize).filter(|pid| **pid > 0).map(|pid| *pid as u32).collect()
}

#[cfg(all(unix, not(target_os = "macos")))]
pub fn group_pids(group: u32) -> Vec<u32> {
    vec![group]
}

/// The names of the programs in a process group.
#[cfg(unix)]
pub fn group_names(group: u32) -> Vec<String> {
    group_pids(group).into_iter().filter_map(process_name).collect()
}

#[cfg(target_os = "macos")]
pub fn process_name(pid: u32) -> Option<String> {
    let mut buf = [0u8; 256];
    let n = unsafe { libc::proc_name(pid as i32, buf.as_mut_ptr() as *mut libc::c_void, buf.len() as u32) };
    (n > 0).then(|| String::from_utf8_lossy(&buf[..n as usize]).into_owned())
}

#[cfg(all(unix, not(target_os = "macos")))]
pub fn process_name(pid: u32) -> Option<String> {
    std::fs::read_to_string(format!("/proc/{pid}/comm")).ok().map(|s| s.trim().to_string())
}

/// The files a process has open. None of another user's.
#[cfg(target_os = "macos")]
pub fn open_files(pid: u32) -> Vec<PathBuf> {
    /// `vnode_fdinfowithpath` of sys/proc_info.h, which the libc crate leaves out.
    #[repr(C)]
    struct Opened {
        /// Its flags, status, place, type and guard.
        about: [u32; 6],
        file: libc::vnode_info_path,
    }
    const WITH_PATH: i32 = 2;
    // More than a program has open at a terminal; what doesn't fit is left out.
    let mut open = vec![libc::proc_fdinfo { proc_fd: 0, proc_fdtype: 0 }; 1024];
    let size = std::mem::size_of_val(&open[..]) as i32;
    let n = unsafe { libc::proc_pidinfo(pid as i32, libc::PROC_PIDLISTFDS, 0, open.as_mut_ptr() as *mut libc::c_void, size) };
    open.truncate(n.max(0) as usize / std::mem::size_of::<libc::proc_fdinfo>());
    let path = |fd: &libc::proc_fdinfo| {
        let mut opened: Opened = unsafe { std::mem::zeroed() };
        let size = std::mem::size_of::<Opened>() as i32;
        let n = unsafe { libc::proc_pidfdinfo(pid as i32, fd.proc_fd, WITH_PATH, &mut opened as *mut _ as *mut libc::c_void, size) };
        let raw = (n == size).then(|| unsafe { std::ffi::CStr::from_ptr(opened.file.vip_path.as_ptr() as *const libc::c_char) })?;
        Some(PathBuf::from(raw.to_str().ok()?)).filter(|path| path.is_absolute())
    };
    open.iter().filter(|fd| fd.proc_fdtype == libc::PROX_FDTYPE_VNODE as u32).filter_map(path).collect()
}

#[cfg(all(unix, not(target_os = "macos")))]
pub fn open_files(pid: u32) -> Vec<PathBuf> {
    let open = std::fs::read_dir(format!("/proc/{pid}/fd")).into_iter().flatten().flatten();
    open.filter_map(|fd| std::fs::read_link(fd.path()).ok()).filter(|path| path.is_absolute()).collect()
}

/// How a process was started.
#[derive(Debug, Default, PartialEq)]
pub struct Start {
    pub program: PathBuf,
    /// The first is the program's name, as it was called.
    pub args: Vec<String>,
    pub vars: Vec<(String, String)>,
}

/// A variable a process was started with. None for another user's process, and for macOS's own programs.
pub fn env_var(pid: u32, name: &str) -> Option<String> {
    start(pid)?.vars.into_iter().find(|(key, _)| key == name).map(|(_, value)| value)
}

#[cfg(target_os = "macos")]
pub fn start(pid: u32) -> Option<Start> {
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid as i32];
    // The most a program's arguments and variables take together.
    let mut buf = vec![0u8; 1024 * 1024];
    let mut len = buf.len();
    let failed = unsafe { libc::sysctl(mib.as_mut_ptr(), 3, buf.as_mut_ptr() as *mut libc::c_void, &mut len, std::ptr::null_mut(), 0) } != 0;
    if failed { None } else { start_in(buf.get(..len)?) }
}

/// Reads what macOS keeps of a program's start: how many arguments, the program's path, zeros up to an even address, the
/// arguments, then the variables, each ended by a zero.
#[cfg(target_os = "macos")]
fn start_in(started: &[u8]) -> Option<Start> {
    let (count, rest) = started.split_first_chunk::<4>()?;
    let (program, rest) = rest.split_at(rest.iter().position(|b| *b == 0)?);
    let rest = rest.get(rest.iter().position(|b| *b != 0)?..)?;
    let count = usize::try_from(i32::from_ne_bytes(*count)).ok()?;
    let texts = || rest.split(|b| *b == 0);
    let args = texts().take(count).map(|text| String::from_utf8_lossy(text).into_owned()).collect();
    let vars = texts().skip(count).take_while(|text| !text.is_empty()).filter_map(variable).collect();
    Some(Start { program: PathBuf::from(std::str::from_utf8(program).ok()?), args, vars })
}

#[cfg(unix)]
fn variable(text: &[u8]) -> Option<(String, String)> {
    std::str::from_utf8(text).ok()?.split_once('=').map(|(name, value)| (name.into(), value.into()))
}

#[cfg(all(unix, not(target_os = "macos")))]
pub fn start(pid: u32) -> Option<Start> {
    let read = |what: &str| std::fs::read(format!("/proc/{pid}/{what}")).ok();
    let args = read("cmdline")?.split(|b| *b == 0).filter(|text| !text.is_empty()).map(|text| String::from_utf8_lossy(text).into_owned()).collect();
    let vars = read("environ")?.split(|b| *b == 0).filter_map(variable).collect();
    Some(Start { program: std::fs::read_link(format!("/proc/{pid}/exe")).ok()?, args, vars })
}

/// The system and its chip: "macOS 15.2, Apple M3 Pro".
#[cfg(target_os = "macos")]
pub fn system() -> String {
    let version = sysctl(c"kern.osproductversion").map_or("macOS".into(), |v| format!("macOS {v}"));
    [Some(version), sysctl(c"machdep.cpu.brand_string")].into_iter().flatten().collect::<Vec<_>>().join(", ")
}

#[cfg(all(unix, not(target_os = "macos")))]
pub fn system() -> String {
    format!("{} ({})", std::env::consts::OS, std::env::consts::ARCH)
}

/// A value the system keeps as text.
#[cfg(target_os = "macos")]
fn sysctl(name: &std::ffi::CStr) -> Option<String> {
    let mut buf = [0u8; 256];
    let mut len = buf.len();
    let failed = unsafe { libc::sysctlbyname(name.as_ptr(), buf.as_mut_ptr() as *mut libc::c_void, &mut len, std::ptr::null_mut(), 0) } != 0;
    let text = std::ffi::CStr::from_bytes_until_nul(&buf).ok()?.to_string_lossy().trim().to_string();
    (!failed && !text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_own_folder() {
        let me = std::process::id();
        assert_eq!(super::cwd(me), std::env::current_dir().ok());
        assert!(super::process_name(me).is_some());
    }

    #[cfg(unix)]
    #[test]
    fn reads_the_files_a_process_has_open() {
        let path = std::env::temp_dir().canonicalize().unwrap().join(format!("tern-open-{}", std::process::id()));
        let open = || super::open_files(std::process::id()).contains(&path);
        let file = std::fs::File::create(&path).unwrap();
        assert!(open());
        drop(file);
        assert!(!open());
        std::fs::remove_file(&path).unwrap();
        assert!(super::open_files(u32::MAX).is_empty());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn reads_a_variable_of_a_process() {
        let me = std::process::id();
        assert_eq!(super::env_var(me, "PATH"), std::env::var("PATH").ok());
        assert_eq!(super::env_var(me, "TERN_NOT_SET"), None);
        let started = [&2i32.to_ne_bytes()[..], b"/bin/x\0\0\0x\0A=arg\0A=1\0B=2=3\0\0C=4\0"].concat();
        let start = super::start_in(&started).unwrap();
        assert_eq!((start.program.to_str(), &start.args[..]), (Some("/bin/x"), &["x".to_string(), "A=arg".into()][..]));
        assert_eq!(start.vars, [("A".to_string(), "1".to_string()), ("B".into(), "2=3".into())]);
        assert!((0..started.len()).all(|n| super::start_in(&started[..n]).is_none_or(|start| start.vars.len() < 3)));
        let own = super::start(me).unwrap();
        assert_eq!((own.args.len(), own.program.is_file()), (std::env::args().count(), true));
    }

    #[cfg(unix)]
    #[test]
    fn reads_the_programs_in_a_group() {
        use std::os::unix::process::CommandExt;
        let mut script = std::process::Command::new("/bin/sh").args(["-c", "sleep 30; true"]).process_group(0).spawn().unwrap();
        // The script starts its program a moment after it starts itself.
        let names = (0..100).find_map(|_| {
            std::thread::sleep(std::time::Duration::from_millis(20));
            Some(super::group_names(script.id())).filter(|n| n.iter().any(|n| n == "sleep"))
        });
        unsafe { libc::killpg(script.id() as i32, libc::SIGKILL) };
        script.wait().unwrap();
        assert!(names.is_some_and(|n| n.len() == 2), "the shell and what it runs");
    }
}
