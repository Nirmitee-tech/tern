//! What macOS does by itself when Tern is started again: the one that runs comes forward and opens the files.

use std::ffi::OsString;
use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::PathBuf;
use std::time::Duration;

use serde_json::json;
use windows_sys::Win32::Foundation::ERROR_PIPE_BUSY;
use windows_sys::Win32::Storage::FileSystem::SECURITY_IDENTIFICATION;
use windows_sys::Win32::System::Pipes::{GetNamedPipeServerProcessId, WaitNamedPipeW};
use windows_sys::Win32::System::Threading::{INFINITE, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
use windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;

/// Started by an update, with the number of the Tern to wait for.
pub const AFTER: &str = "--after";
/// Prints this build's version, for the updater to compare.
pub const VERSION: &str = "--version";
/// How long the Tern that runs may take.
const PATIENCE: Duration = Duration::from_secs(5);

/// The files and folders to open in this Tern. None when it has nothing more to do.
pub fn begin() -> Option<Vec<PathBuf>> {
    let mut args: Vec<OsString> = std::env::args_os().skip(1).collect();
    if args.first().is_some_and(|arg| arg == VERSION) {
        println!("{}", crate::update::current());
        return None;
    }
    if args.first().is_some_and(|arg| arg == AFTER) {
        if let Some(pid) = args.get(1).and_then(|pid| pid.to_str()?.parse().ok()) {
            wait_for(pid);
        }
        args.drain(..args.len().min(2));
    }
    let paths: Vec<PathBuf> = args.iter().filter_map(|arg| std::path::absolute(arg).ok()).collect();
    match connect().and_then(|running| Some((server_of(&running)?, running))) {
        Some((pid, running)) => {
            hand_over(running, pid, &paths);
            None
        }
        None => Some(paths),
    }
}

/// However long it takes: going on earlier, this Tern would hand over to the one that is closing, and none would be left.
fn wait_for(pid: u32) {
    // SAFETY: the handle is ours to close, and waiting on it only reads.
    unsafe {
        let process = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if !process.is_null() {
            let process = OwnedHandle::from_raw_handle(process);
            WaitForSingleObject(process.as_raw_handle(), INFINITE);
        }
    }
}

/// The Tern that runs with the same data folder, if one does.
fn connect() -> Option<File> {
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::OpenOptionsExt;
    let pipe = crate::control::socket_path();
    // Whoever answers may learn who asks, and no more.
    let open = || File::options().read(true).write(true).security_qos_flags(SECURITY_IDENTIFICATION).open(&pipe);
    match open() {
        Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => {
            let name: Vec<u16> = pipe.as_os_str().encode_wide().chain([0]).collect();
            // SAFETY: the name ends in a zero.
            unsafe { WaitNamedPipeW(name.as_ptr(), PATIENCE.as_millis() as u32) };
            open().ok()
        }
        running => running.ok(),
    }
}

/// The Tern at the other end. None when another user made a pipe of this name, which anyone on the computer can.
fn server_of(running: &File) -> Option<u32> {
    let mut pid = 0;
    // SAFETY: a plain call on an open pipe.
    let told = unsafe { GetNamedPipeServerProcessId(running.as_raw_handle(), &mut pid) } != 0;
    Some(pid).filter(|pid| told && crate::control::pipe::is_own(*pid))
}

fn hand_over(mut running: File, pid: u32, paths: &[PathBuf]) {
    // SAFETY: a plain call. Without it, Windows would only flash the other Tern's button.
    unsafe { AllowSetForegroundWindow(pid) };
    let request = json!({"cmd": "launch", "paths": paths.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>(), "close": true});
    if writeln!(running, "{request}").is_ok() {
        // Until it has answered it may still need this program's leave to come forward.
        let (done, answered) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = BufReader::new(running).read_line(&mut String::new());
            let _ = done.send(());
        });
        let _ = answered.recv_timeout(PATIENCE);
    }
}
