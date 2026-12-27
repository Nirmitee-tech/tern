//! A named pipe that only this user's own programs on this computer can open.

use std::ffi::c_void;
use std::fs::File;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;

use windows_sys::Win32::Foundation::{ERROR_PIPE_CONNECTED, HANDLE, INVALID_HANDLE_VALUE, LocalFree};
use windows_sys::Win32::Security::Authorization::{ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
use windows_sys::Win32::Security::{GetTokenInformation, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser};
use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION};

/// Room for requests and answers on their way.
const ROOM: u32 = 64 * 1024;

/// The programs that connect, one after another.
pub struct Pipe {
    name: Vec<u16>,
    access: Access,
    /// Made ahead, so there is always one to connect to.
    next: Option<File>,
}

impl Pipe {
    /// Fails when another program has a pipe of this name.
    pub fn listen(name: &Path) -> io::Result<Pipe> {
        let mut pipe = Pipe { name: wide(name.as_os_str()), access: Access::of_this_user()?, next: None };
        pipe.next = Some(pipe.instance(FILE_FLAG_FIRST_PIPE_INSTANCE)?);
        Ok(pipe)
    }

    fn instance(&self, first: u32) -> io::Result<File> {
        let security = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: self.access.0, bInheritHandle: 0 };
        let mode = PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS;
        // SAFETY: the name ends in a zero, and the handle is ours to close.
        unsafe {
            let pipe = CreateNamedPipeW(self.name.as_ptr(), PIPE_ACCESS_DUPLEX | first, mode, PIPE_UNLIMITED_INSTANCES, ROOM, ROOM, 0, &security);
            if pipe == INVALID_HANDLE_VALUE { Err(io::Error::last_os_error()) } else { Ok(File::from_raw_handle(pipe)) }
        }
    }
}

impl Iterator for Pipe {
    type Item = File;

    fn next(&mut self) -> Option<File> {
        loop {
            let pipe = self.next.take().or_else(|| self.instance(0).ok())?;
            // SAFETY: a plain call on an open handle, which waits until a program connects.
            let connected = unsafe { ConnectNamedPipe(pipe.as_raw_handle(), std::ptr::null_mut()) } != 0;
            // One may have connected between making the pipe and waiting on it.
            if connected || io::Error::last_os_error().raw_os_error() == Some(ERROR_PIPE_CONNECTED as i32) {
                self.next = self.instance(0).ok();
                return Some(pipe);
            }
        }
    }
}

/// Who may open the pipe, as Windows wants it (a security descriptor).
struct Access(*mut c_void);

// SAFETY: it is memory of our own that nothing changes.
unsafe impl Send for Access {}

impl Access {
    fn of_this_user() -> io::Result<Access> {
        // All access to this user, and none to anyone else.
        let rule = wide(format!("D:P(A;;GA;;;{})", this_user()?).as_ref());
        let mut access = std::ptr::null_mut();
        // SAFETY: the rule ends in a zero, and `access` is freed when this is dropped.
        let made = unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(rule.as_ptr(), SDDL_REVISION_1, &mut access, std::ptr::null_mut()) } != 0;
        if made { Ok(Access(access)) } else { Err(io::Error::last_os_error()) }
    }
}

impl Drop for Access {
    fn drop(&mut self) {
        // SAFETY: Windows made it with LocalAlloc, and nothing else frees it.
        unsafe { LocalFree(self.0) };
    }
}

/// Whether a process is this user's own. One that may not be asked isn't.
pub fn is_own(pid: u32) -> bool {
    // SAFETY: the handle is closed when it is dropped.
    let user = unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return false;
        }
        user_of(OwnedHandle::from_raw_handle(process).as_raw_handle())
    };
    user.ok().zip(this_user().ok()).is_some_and(|(theirs, own)| theirs == own)
}

fn this_user() -> io::Result<String> {
    // SAFETY: a handle that stands for this process, and needs no closing.
    user_of(unsafe { GetCurrentProcess() })
}

/// The id (SID) of the user who runs a process, as text.
fn user_of(process: HANDLE) -> io::Result<String> {
    // More than a TOKEN_USER and the longest id take, aligned as they need.
    let mut about = [0usize; 32];
    // SAFETY: each call gets the sizes of what it fills in, and the text is freed once it is copied.
    unsafe {
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(process, TOKEN_QUERY, &mut token) == 0 {
            return Err(io::Error::last_os_error());
        }
        let token = OwnedHandle::from_raw_handle(token);
        let mut len = 0;
        if GetTokenInformation(token.as_raw_handle(), TokenUser, about.as_mut_ptr().cast(), size_of_val(&about) as u32, &mut len) == 0 {
            return Err(io::Error::last_os_error());
        }
        let user = (*about.as_ptr().cast::<TOKEN_USER>()).User.Sid;
        let mut text = std::ptr::null_mut();
        if ConvertSidToStringSidW(user, &mut text) == 0 {
            return Err(io::Error::last_os_error());
        }
        let len = (0..).take_while(|i| *text.add(*i) != 0).count();
        let id = String::from_utf16_lossy(std::slice::from_raw_parts(text, len));
        LocalFree(text.cast());
        Ok(id)
    }
}

fn wide(text: &std::ffi::OsStr) -> Vec<u16> {
    text.encode_wide().chain([0]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};

    #[test]
    fn knows_its_own_processes() {
        assert!(is_own(std::process::id()));
        assert!(!is_own(u32::MAX), "no such process");
    }

    #[test]
    fn answers_each_program_that_connects() {
        let name = format!(r"\\?\pipe\tern-test-{}", std::process::id());
        let mut pipe = Pipe::listen(name.as_ref()).unwrap();
        assert!(Pipe::listen(name.as_ref()).is_err(), "a name can't be taken twice");
        let server = std::thread::spawn(move || {
            for stream in pipe.by_ref().take(2) {
                let mut line = String::new();
                BufReader::new(&stream).read_line(&mut line).unwrap();
                (&stream).write_all(line.to_uppercase().as_bytes()).unwrap();
            }
        });
        for word in ["one\n", "two\n"] {
            let mut client = File::options().read(true).write(true).open(&name).unwrap();
            client.write_all(word.as_bytes()).unwrap();
            let mut said = String::new();
            BufReader::new(client).read_line(&mut said).unwrap();
            assert_eq!(said, word.to_uppercase());
        }
        server.join().unwrap();
    }
}
