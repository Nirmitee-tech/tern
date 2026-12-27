//! What Windows tells about processes: the list of them, and what each keeps of its own start in its memory.

use std::ffi::{OsString, c_void};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows_sys::Wdk::System::Threading::{NtQueryInformationProcess, ProcessBasicInformation};
use windows_sys::Win32::Foundation::{INVALID_HANDLE_VALUE, LocalFree};
use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS};
use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_BASIC_INFORMATION, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ, QueryFullProcessImageNameW,
};
use windows_sys::Win32::UI::Shell::CommandLineToArgvW;

use super::Start;

/// How long one list of processes serves every terminal: reading it takes milliseconds.
const FRESH: Duration = Duration::from_millis(250);
/// The most of another process's memory read at once, so a broken size can't ask for gigabytes.
const MOST: usize = 1024 * 1024;

/// `ProcessConsoleHostProcess`, which windows-sys has no name for.
const CONSOLE_HOST: i32 = 49;

#[derive(Clone, Debug, PartialEq)]
pub struct Process {
    pub pid: u32,
    parent: u32,
    /// Without its .exe.
    pub name: String,
}

/// The processes `pid` started and those they started, the latest one's first. Soon after `since` the list is read anew.
pub fn started_by(pid: u32, since: Option<Instant>) -> Vec<Process> {
    static LIST: Mutex<Option<(Instant, Arc<Vec<Process>>)>> = Mutex::new(None);
    let mut list = LIST.lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    let fresh = |at: &Instant| now.duration_since(*at) < FRESH && since.is_none_or(|since| *at > since + FRESH);
    let all = match list.as_ref().filter(|(at, _)| fresh(at)) {
        Some((_, all)) => all.clone(),
        None => list.insert((now, Arc::new(processes()))).1.clone(),
    };
    drop(list);
    below(pid, &adopted(pid, &all, console), draws_windows)
}

/// Git's bash may leave a program without its parent: one in the shell's console is taken as started by the shell.
fn adopted(shell: u32, all: &[Process], console: impl Fn(u32) -> Option<usize>) -> Vec<Process> {
    let ours = console(shell);
    let left = |p: &Process| p.pid != shell && all.iter().all(|other| other.pid != p.parent) && ours.is_some() && console(p.pid) == ours;
    all.iter().map(|p| Process { parent: if left(p) { shell } else { p.parent }, ..p.clone() }).collect()
}

/// The process that runs the console a program is in.
fn console(pid: u32) -> Option<usize> {
    let process = open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
    let mut host = 0usize;
    let size = size_of::<usize>() as u32;
    // SAFETY: `host` is the number this asks to fill in, and `size` its size.
    let status = unsafe { NtQueryInformationProcess(process.as_raw_handle(), CONSOLE_HOST, (&raw mut host).cast(), size, std::ptr::null_mut()) };
    // The lowest bits say something else.
    Some(host & !3).filter(|host| status >= 0 && *host != 0)
}

/// The program in front among `all`, then what it runs, past batch files, bash's copies of itself and programs with `windows`.
fn below(shell: u32, all: &[Process], windows: impl Fn(u32) -> bool) -> Vec<Process> {
    // Windows lists the latest last.
    let children = |pid: u32| all.iter().rev().filter(move |p| p.parent == pid && p.pid != pid && p.name != "conhost");
    let Some(mut first) = children(shell).find(|p| !windows(p.pid)) else { return vec![] };
    for _ in 0..4 {
        match children(first.pid).next().filter(|_| ["cmd", "bash"].iter().any(|shell| first.name.eq_ignore_ascii_case(shell))) {
            Some(next) => first = next,
            None => break,
        }
    }
    let mut found = vec![first.clone()];
    let mut at = 0;
    while let Some(pid) = found.get(at).map(|p| p.pid) {
        // A process may outlive its parent, whose number then goes to another: never twice.
        let new: Vec<Process> = children(pid).filter(|p| found.iter().all(|f| f.pid != p.pid)).cloned().collect();
        found.extend(new);
        at += 1;
    }
    found
}

fn processes() -> Vec<Process> {
    let mut found = vec![];
    // SAFETY: the snapshot is closed when `list` goes, and `entry` says its own size as the calls ask.
    unsafe {
        let list = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if list == INVALID_HANDLE_VALUE {
            return found;
        }
        let list = OwnedHandle::from_raw_handle(list);
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(list.as_raw_handle(), &mut entry);
        while more != 0 {
            found.push(Process { pid: entry.th32ProcessID, parent: entry.th32ParentProcessID, name: plain(&text(&entry.szExeFile)) });
            more = Process32NextW(list.as_raw_handle(), &mut entry);
        }
    }
    found
}

/// Up to the zero that ends it.
fn text(wide: &[u16]) -> String {
    String::from_utf16_lossy(wide.split(|c| *c == 0).next().unwrap_or_default())
}

fn plain(file: &str) -> String {
    let end = file.len().saturating_sub(4);
    let exe = file.get(end..).is_some_and(|end| end.eq_ignore_ascii_case(".exe"));
    file.get(..end).filter(|_| exe).unwrap_or(file).to_string()
}

fn open(pid: u32, access: u32) -> Option<OwnedHandle> {
    // SAFETY: a handle that is given is ours to close.
    unsafe {
        let process = OpenProcess(access, 0, pid);
        (!process.is_null()).then(|| OwnedHandle::from_raw_handle(process))
    }
}

pub fn process_name(pid: u32) -> Option<String> {
    program(&open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?)?.file_name()?.to_str().map(plain)
}

fn program(process: &OwnedHandle) -> Option<PathBuf> {
    let mut path = [0u16; 1024];
    let mut len = path.len() as u32;
    // SAFETY: `len` is the room there is in `path`, and then what was written.
    let told = unsafe { QueryFullProcessImageNameW(process.as_raw_handle(), PROCESS_NAME_WIN32, path.as_mut_ptr(), &mut len) } != 0;
    told.then(|| PathBuf::from(OsString::from_wide(path.get(..len as usize).unwrap_or_default())))
}

/// `UNICODE_STRING`: a text in the memory of the process.
#[repr(C)]
#[derive(Clone, Copy)]
struct Text {
    bytes: u16,
    room: u16,
    at: usize,
}

/// `RTL_USER_PROCESS_PARAMETERS` of a 64-bit process, which has kept these places since Windows Vista.
#[repr(C)]
#[derive(Clone, Copy)]
struct Parameters {
    before: [usize; 7],
    folder: Text,
    folder_handle: usize,
    libraries: Text,
    program: Text,
    line: Text,
    vars: usize,
    between: [usize; 109],
    vars_bytes: usize,
}

/// Where a 64-bit process's own block (its PEB) says where its parameters are.
const PARAMETERS: usize = 0x20;

/// And where it says what the program is made for: windows (2), or a console (3).
const SUBSYSTEM: usize = 0x128;

const _: () = {
    assert!(std::mem::offset_of!(Parameters, folder) == 0x38);
    assert!(std::mem::offset_of!(Parameters, line) == 0x70);
    assert!(std::mem::offset_of!(Parameters, vars_bytes) == 0x3f0);
};

struct Memory(OwnedHandle);

impl Memory {
    fn of(pid: u32) -> Option<Memory> {
        open(pid, PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ).map(Memory)
    }

    fn read<T: Copy>(&self, at: usize, count: usize) -> Option<Vec<T>> {
        let bytes = count.checked_mul(size_of::<T>()).filter(|bytes| *bytes <= MOST && at != 0)?;
        let mut into = Vec::<T>::with_capacity(count);
        // SAFETY: `into` has room for `bytes`, all of which are written when the call succeeds; T is plain numbers.
        unsafe {
            let read = ReadProcessMemory(self.0.as_raw_handle(), at as *const c_void, into.as_mut_ptr().cast(), bytes, std::ptr::null_mut());
            if read == 0 {
                return None;
            }
            into.set_len(count);
        }
        Some(into)
    }

    fn one<T: Copy>(&self, at: usize) -> Option<T> {
        self.read(at, 1)?.first().copied()
    }

    fn text(&self, text: Text) -> Option<Vec<u16>> {
        if text.bytes == 0 { Some(vec![]) } else { self.read(text.at, text.bytes as usize / 2) }
    }

    fn block(&self) -> Option<usize> {
        // SAFETY: all zeros is a value of it, and the call is told its size.
        let about = unsafe {
            let mut about: PROCESS_BASIC_INFORMATION = std::mem::zeroed();
            let size = size_of::<PROCESS_BASIC_INFORMATION>() as u32;
            let status = NtQueryInformationProcess(self.0.as_raw_handle(), ProcessBasicInformation, (&raw mut about).cast(), size, std::ptr::null_mut());
            (status >= 0).then_some(about)?
        };
        Some(about.PebBaseAddress as usize)
    }

    fn parameters(&self) -> Option<Parameters> {
        self.one(self.one::<usize>(self.block()? + PARAMETERS)?)
    }
}

/// Whether a program is one with windows rather than one for a console. One that can't be asked runs as someone else.
fn draws_windows(pid: u32) -> bool {
    Memory::of(pid).and_then(|memory| memory.one::<u32>(memory.block()? + SUBSYSTEM)) == Some(2)
}

/// The folder a process is in. PowerShell stays in the one it started in, whatever `cd` says.
pub fn cwd(pid: u32) -> Option<PathBuf> {
    let memory = Memory::of(pid)?;
    let folder = PathBuf::from(OsString::from_wide(&memory.text(memory.parameters()?.folder)?));
    // It ends in a backslash there.
    folder.is_absolute().then(|| folder.components().collect())
}

pub fn start(pid: u32) -> Option<Start> {
    let memory = Memory::of(pid)?;
    let parameters = memory.parameters()?;
    let vars = memory.read::<u16>(parameters.vars, parameters.vars_bytes / 2)?;
    // Windows keeps the folder of each drive among them, as "=C:=C:\Users".
    let vars = vars.split(|c| *c == 0).take_while(|var| !var.is_empty()).filter_map(|var| {
        let var = String::from_utf16_lossy(var);
        var.split_once('=').filter(|(name, _)| !name.is_empty()).map(|(name, value)| (name.into(), value.into()))
    });
    Some(Start { program: program(&memory.0)?, args: arguments(&memory.text(parameters.line)?), vars: vars.collect() })
}

fn arguments(line: &[u16]) -> Vec<String> {
    // Of an empty line Windows makes the name of this program.
    if line.is_empty() {
        return vec![];
    }
    let line: Vec<u16> = line.iter().copied().chain([0]).collect();
    let mut count = 0;
    // SAFETY: `line` ends in a zero, and the list has `count` texts that do too, until it is freed.
    unsafe {
        let list = CommandLineToArgvW(line.as_ptr(), &mut count);
        if list.is_null() {
            return vec![];
        }
        let texts = std::slice::from_raw_parts(list, count.max(0) as usize);
        let args = texts.iter().map(|text| {
            let len = (0..).take_while(|i| *text.add(*i) != 0).count();
            String::from_utf16_lossy(std::slice::from_raw_parts(*text, len))
        });
        let args = args.collect();
        LocalFree(list.cast());
        args
    }
}

/// Windows tells this to administrators only.
pub fn open_files(_: u32) -> Vec<PathBuf> {
    vec![]
}

/// The system and its chip: "Windows 11 24H2 (26100), Intel(R) Core(TM) i7-1165G7".
pub fn system() -> String {
    const ABOUT: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    let build = registry(ABOUT, "CurrentBuild").unwrap_or_default();
    // Windows 11 calls itself 10 there. Its first build was 22000.
    let name = if build.parse::<u32>().is_ok_and(|build| build >= 22000) { "Windows 11" } else { "Windows 10" };
    let version = [Some(name.to_string()), registry(ABOUT, "DisplayVersion"), Some(format!("({build})"))];
    let version = version.into_iter().flatten().collect::<Vec<_>>().join(" ");
    let chip = registry(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0", "ProcessorNameString");
    [Some(version), chip].into_iter().flatten().collect::<Vec<_>>().join(", ")
}

fn registry(key: &str, name: &str) -> Option<String> {
    let wide = |text: &str| Path::new(text).as_os_str().encode_wide().chain([0]).collect::<Vec<u16>>();
    let mut value = [0u16; 128];
    let mut bytes = size_of_val(&value) as u32;
    // SAFETY: both names end in a zero, and `bytes` is the room there is in `value`.
    let status = unsafe {
        let (key, name) = (wide(key), wide(name));
        RegGetValueW(HKEY_LOCAL_MACHINE, key.as_ptr(), name.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), value.as_mut_ptr().cast(), &mut bytes)
    };
    Some(text(&value).trim().to_string()).filter(|value| status == 0 && !value.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn process(pid: u32, parent: u32, name: &str) -> Process {
        Process { pid, parent, name: name.into() }
    }

    fn names(shell: u32, all: &[Process]) -> Vec<String> {
        below(shell, all, |pid| pid == 7).into_iter().map(|p| p.name).collect()
    }

    #[test]
    fn finds_what_a_shell_runs() {
        let all =
            [process(1, 0, "pwsh"), process(2, 1, "notepad"), process(3, 1, "node"), process(4, 3, "conhost"), process(5, 3, "git"), process(6, 9, "other")];
        assert_eq!(names(1, &all), ["node", "git"], "the latest it started, and not the window left open before");
        assert!(names(5, &all).is_empty());
        let batch = [process(1, 0, "pwsh"), process(2, 1, "cmd"), process(3, 2, "claude"), process(4, 3, "rg")];
        assert_eq!(names(1, &batch), ["claude", "rg"], "a batch file is what it runs");
        let bash = [process(1, 0, "bash"), process(2, 1, "bash"), process(3, 2, "bash"), process(4, 3, "node")];
        assert_eq!(names(1, &bash), ["node"], "Git's bash starts a program from a copy of itself");
        let left_open = [process(1, 0, "pwsh"), process(3, 1, "node"), process(7, 1, "notepad")];
        assert_eq!(names(1, &left_open), ["node"], "one with a window of its own isn't in the terminal");
        let round = [process(1, 2, "a"), process(2, 1, "b")];
        assert_eq!(names(1, &round), ["b", "a"], "a number used again ends too");
    }

    #[test]
    fn finds_a_program_whose_parent_is_gone() {
        let all = [process(1, 0, "bash"), process(2, 1, "bash"), process(3, 99, "node"), process(4, 98, "other")];
        let found = adopted(1, &all, |pid| Some(if pid == 4 { 20 } else { 10 }));
        assert_eq!(names(1, &found), ["node"], "the one in the same console");
        assert!(adopted(1, &all, |_| None) == all, "no console says nothing");
    }

    #[test]
    fn leaves_out_exe() {
        assert_eq!(["node.exe", "Code.EXE", "x", ".exe", "é.exe"].map(plain), ["node", "Code", "x", "", "é"]);
    }

    #[test]
    fn reads_how_a_program_was_started() {
        let mut child = crate::process::command("cmd").args(["/c", "ping -n 30 127.0.0.1 >nul"]).env("TERN_START", "a=b").spawn().unwrap();
        let running = (0..500).find_map(|_| {
            std::thread::sleep(Duration::from_millis(20));
            Some(started_by(child.id(), None)).filter(|all| all.iter().any(|p| p.name.eq_ignore_ascii_case("ping")))
        });
        let started = start(child.id()).unwrap();
        for process in running.iter().flatten() {
            let _ = crate::process::command("taskkill").args(["/f", "/pid", &process.pid.to_string()]).output();
        }
        let _ = child.kill();
        child.wait().unwrap();
        assert!(running.is_some(), "the program it runs is found");
        assert_eq!(started.args.get(1).map(String::as_str), Some("/c"));
        assert!(started.vars.contains(&("TERN_START".into(), "a=b".into())));
        assert!(!draws_windows(std::process::id()), "tests run in a console");
        assert!(process_name(u32::MAX).is_none() && start(u32::MAX).is_none());
    }

    #[test]
    fn names_the_system() {
        assert!(system().starts_with("Windows 1"), "{}", system());
    }
}
