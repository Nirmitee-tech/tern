//! What a terminal's shell is doing: its current folder and the program in the foreground.
//! On macOS these are direct system calls, so nothing is spawned (the Electron version ran `lsof`).

use std::path::PathBuf;

#[cfg(target_os = "macos")]
pub fn cwd(pid: u32) -> Option<PathBuf> {
    use std::ffi::CStr;
    let mut info: libc::proc_vnodepathinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_vnodepathinfo>() as i32;
    let n = unsafe {
        libc::proc_pidinfo(pid as i32, libc::PROC_PIDVNODEPATHINFO, 0, &mut info as *mut _ as *mut libc::c_void, size)
    };
    if n != size {
        return None;
    }
    let raw = unsafe { CStr::from_ptr(info.pvi_cdir.vip_path.as_ptr() as *const libc::c_char) };
    let path = PathBuf::from(raw.to_string_lossy().into_owned());
    path.is_absolute().then_some(path)
}

#[cfg(not(target_os = "macos"))]
pub fn cwd(pid: u32) -> Option<PathBuf> {
    // Linux; Windows terminals report their folder through the shell instead (OSC 7).
    std::fs::read_link(format!("/proc/{pid}/cwd")).ok()
}

/// Name of the process group in the foreground of the terminal whose controlling side is `fd`.
#[cfg(unix)]
pub fn foreground_name(fd: std::os::fd::RawFd) -> Option<String> {
    let pgrp = unsafe { libc::tcgetpgrp(fd) };
    if pgrp <= 0 {
        return None;
    }
    process_name(pgrp as u32)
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

#[cfg(test)]
mod tests {
    #[test]
    fn reads_own_folder() {
        let me = std::process::id();
        assert_eq!(super::cwd(me), std::env::current_dir().ok());
        assert!(super::process_name(me).is_some());
    }
}
