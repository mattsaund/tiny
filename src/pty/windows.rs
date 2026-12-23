//! The terminal on Windows, a ConPTY, see [`super`]. Windows has had it since
//! October 2018.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString, c_void};
use std::io::{self, PipeReader, PipeWriter};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::ExitStatusExt;
use std::process::{Command, ExitStatus};
use std::ptr::{null, null_mut};
use std::sync::OnceLock;

use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0};
use windows_sys::Win32::Security::TOKEN_QUERY;
use windows_sys::Win32::System::Console::{
    COORD, HPCON, PSEUDOCONSOLE_INHERIT_CURSOR, SetConsoleCtrlHandler,
};
use windows_sys::Win32::System::Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::System::Threading::{
    CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess, GetExitCodeProcess,
    InitializeProcThreadAttributeList, OpenProcessToken, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE,
    PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOEXW, TerminateProcess,
    UpdateProcThreadAttribute, WaitForSingleObject,
};

/// Windows' functions for it. They are asked for rather than linked to: a
/// program that links to one keeps from starting at all on a Windows from
/// before it.
struct Functions {
    create: unsafe extern "system" fn(COORD, HANDLE, HANDLE, u32, *mut HPCON) -> i32,
    resize: unsafe extern "system" fn(HPCON, COORD) -> i32,
    close: unsafe extern "system" fn(HPCON),
}

/// Those of this Windows, if it has them.
fn functions() -> Option<&'static Functions> {
    static FOUND: OnceLock<Option<Functions>> = OnceLock::new();
    FOUND
        .get_or_init(|| {
            // SAFETY: the names end in a zero, the library is in every program
            // Windows runs for as long as it runs, and each function is given
            // the shape Windows documents for it.
            unsafe {
                let kernel = GetModuleHandleW(windows_sys::w!("kernel32.dll"));
                if kernel.is_null() {
                    return None;
                }
                let find = |name: windows_sys::core::PCSTR| GetProcAddress(kernel, name);
                Some(Functions {
                    create: std::mem::transmute::<
                        unsafe extern "system" fn() -> isize,
                        unsafe extern "system" fn(COORD, HANDLE, HANDLE, u32, *mut HPCON) -> i32,
                    >(find(windows_sys::s!("CreatePseudoConsole"))?),
                    resize: std::mem::transmute::<
                        unsafe extern "system" fn() -> isize,
                        unsafe extern "system" fn(HPCON, COORD) -> i32,
                    >(find(windows_sys::s!("ResizePseudoConsole"))?),
                    close: std::mem::transmute::<
                        unsafe extern "system" fn() -> isize,
                        unsafe extern "system" fn(HPCON),
                    >(find(windows_sys::s!("ClosePseudoConsole"))?),
                })
            }
        })
        .as_ref()
}

/// Whether this Windows can do it at all.
pub fn exists() -> bool {
    functions().is_some()
}

/// A program in a terminal of its own.
pub struct Pty {
    // First, so that it is closed before the pipes are.
    console: Console,
    /// What the program writes, and the keys it reads.
    output: PipeReader,
    input: PipeWriter,
    process: OwnedHandle,
}

impl Pty {
    /// Start `command` in a terminal `rows` by `cols`.
    pub fn start(command: Command, rows: u16, cols: u16) -> io::Result<Self> {
        let functions = functions().ok_or(io::ErrorKind::Unsupported)?;
        let (typed, input) = io::pipe()?;
        let (output, written) = io::pipe()?;
        // Starting where the cursor is, so it asks where that is, see `shell`;
        // and two that Windows does not document and Windows Terminal uses:
        // lines stay as they are when the size changes, and keys may come
        // spelled with all that Windows knows about them.
        const RESIZE_QUIRK: u32 = 2;
        const WIN32_INPUT_MODE: u32 = 4;
        let flags = PSEUDOCONSOLE_INHERIT_CURSOR | RESIZE_QUIRK | WIN32_INPUT_MODE;
        let mut console: HPCON = 0;
        // SAFETY: both ends are open here, and Windows keeps copies of its own.
        said(unsafe {
            (functions.create)(
                coord(rows, cols),
                typed.as_raw_handle(),
                written.as_raw_handle(),
                flags,
                &mut console,
            )
        })?;
        let console = Console { console, functions };
        let process = run(&command, console.console)?;
        Ok(Self {
            console,
            output,
            input,
            process,
        })
    }

    /// What the program writes.
    pub fn reader(&self) -> io::Result<PipeReader> {
        self.output.try_clone()
    }

    /// The keyboard.
    pub fn writer(&self) -> io::Result<PipeWriter> {
        self.input.try_clone()
    }

    /// Make it `rows` by `cols`, which the program is told of.
    pub fn resize(&self, rows: u16, cols: u16) -> io::Result<()> {
        // SAFETY: open for as long as `self` is.
        said(unsafe { (self.console.functions.resize)(self.console.console, coord(rows, cols)) })
    }

    /// How the program ended, once it has.
    pub fn ended(&mut self) -> io::Result<Option<ExitStatus>> {
        // SAFETY: the handle is open for as long as `self` is.
        unsafe {
            if WaitForSingleObject(self.process.as_raw_handle(), 0) != WAIT_OBJECT_0 {
                return Ok(None);
            }
            let mut code = 0;
            if GetExitCodeProcess(self.process.as_raw_handle(), &mut code) == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(Some(ExitStatus::from_raw(code)))
        }
    }

    /// Stop the program. What it has started goes with the terminal.
    pub fn kill(&mut self) -> io::Result<()> {
        // SAFETY: as above.
        match unsafe { TerminateProcess(self.process.as_raw_handle(), 1) } {
            0 => Err(io::Error::last_os_error()),
            _ => Ok(()),
        }
    }
}

/// What a ConPTY's function answered, zero being that it went well.
fn said(result: i32) -> io::Result<()> {
    match result {
        0 => Ok(()),
        _ => Err(io::Error::other(format!("ConPTY said {result:#010x}"))),
    }
}

fn coord(rows: u16, cols: u16) -> COORD {
    let most = |n: u16| i16::try_from(n).unwrap_or(i16::MAX);
    COORD {
        X: most(cols),
        Y: most(rows),
    }
}

/// The ConPTY. Closing it ends what still runs in it, which has up to five seconds for
/// that. Windows waits for it, and so does the thread it is closed in, but nobody else.
struct Console {
    console: HPCON,
    functions: &'static Functions,
}

impl Drop for Console {
    fn drop(&mut self) {
        let (console, functions) = (self.console, self.functions);
        // SAFETY: opened in `start`, and closed only here.
        let close = move || unsafe { (functions.close)(console) };
        let _ = std::thread::Builder::new().spawn(close);
    }
}

/// Start `command` in the ConPTY `console`.
fn run(command: &Command, console: HPCON) -> io::Result<OwnedHandle> {
    let program = command.get_program();
    let mut line = Vec::new();
    quote(program, &mut line);
    for arg in command.get_args() {
        line.push(u16::from(b' '));
        quote(arg, &mut line);
    }
    line.push(0);
    let program = zero_ended(program);
    let folder = command
        .get_current_dir()
        .map(|folder| zero_ended(folder.as_os_str()));
    let mut variables = variables();
    for (name, value) in command.get_envs() {
        match value {
            Some(value) => variables.insert(Name(name.to_owned()), value.to_owned()),
            None => variables.remove(&Name(name.to_owned())),
        };
    }
    let variables: Vec<u16> = variables
        .iter()
        .flat_map(|(Name(name), value)| {
            let name = name.encode_wide().chain([u16::from(b'=')]);
            name.chain(zero_ended(value))
        })
        .chain([0])
        .collect();

    // SAFETY: every pointer below is to something that lives until the call it
    // is handed to is over, which for the list of attributes is until it is
    // deleted, at the end. Every string ends in a zero, and the variables in
    // two.
    unsafe {
        // The program is started in the ConPTY by an attribute, in a list of
        // one whose length Windows has to be asked for.
        let mut length = 0;
        InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut length);
        let mut list = vec![0usize; length.div_ceil(size_of::<usize>())];
        let list = list.as_mut_ptr().cast::<c_void>();
        if InitializeProcThreadAttributeList(list, 1, 0, &mut length) == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut startup: STARTUPINFOEXW = std::mem::zeroed();
        startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        // No input or output of its own, or it would get tiny's where that is a
        // file or a pipe, and write there instead.
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        startup.StartupInfo.hStdInput = INVALID_HANDLE_VALUE;
        startup.StartupInfo.hStdOutput = INVALID_HANDLE_VALUE;
        startup.StartupInfo.hStdError = INVALID_HANDLE_VALUE;
        startup.lpAttributeList = list;
        // Ctrl+C can be turned off for a program, as `start /b` does it, and is off
        // for all that this one starts, then. In a terminal nobody could stop anything
        // like that. This turns it on again.
        SetConsoleCtrlHandler(None, 0);
        let mut started: PROCESS_INFORMATION = std::mem::zeroed();
        let done = UpdateProcThreadAttribute(
            list,
            0,
            PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
            console as *const c_void,
            size_of::<HPCON>(),
            null_mut(),
            null(),
        ) != 0
            && CreateProcessW(
                program.as_ptr(),
                line.as_mut_ptr(),
                null(),
                null(),
                0,
                EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
                variables.as_ptr().cast(),
                folder.as_ref().map_or(null(), |folder| folder.as_ptr()),
                (&raw const startup).cast(),
                &mut started,
            ) != 0;
        // Asked for before anything else could change it.
        let error = io::Error::last_os_error();
        DeleteProcThreadAttributeList(list);
        if !done {
            return Err(error);
        }
        drop(OwnedHandle::from_raw_handle(started.hThread));
        Ok(OwnedHandle::from_raw_handle(started.hProcess))
    }
}

/// The name of a variable, which Windows reads the same in capitals or not, and
/// wants them in the order of.
struct Name(OsString);

impl Name {
    fn folded(&self) -> String {
        self.0.to_string_lossy().to_uppercase()
    }
}

impl PartialEq for Name {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for Name {}

impl PartialOrd for Name {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Name {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.folded().cmp(&other.folded())
    }
}

/// tiny's variables, with Windows' own settings for them as they are by now. The
/// PATH is the one tiny was started with, and then what is only on Windows': an
/// environment that was activated before stays so, and what has been installed
/// since is found.
fn variables() -> BTreeMap<Name, OsString> {
    let mut all: BTreeMap<_, _> = std::env::vars_os()
        .map(|(name, value)| (Name(name), value))
        .collect();
    // SAFETY: what is asked for is written where it is asked to be, and what
    // comes back is read up to the empty string it ends in, and then given
    // back.
    unsafe {
        let mut token: HANDLE = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return all;
        }
        let token = OwnedHandle::from_raw_handle(token);
        let mut block = null_mut();
        if CreateEnvironmentBlock(&mut block, token.as_raw_handle(), 1) == 0 {
            return all;
        }
        let mut at = block.cast::<u16>().cast_const();
        loop {
            let length = (0..).take_while(|&i| *at.add(i) != 0).count();
            if length == 0 {
                break;
            }
            let line = std::slice::from_raw_parts(at, length);
            // Not the first character, with which Windows begins the names of
            // some of its own.
            if let Some(equals) = line.iter().skip(1).position(|&c| c == u16::from(b'=')) {
                let (name, value) = line.split_at(equals + 1);
                let (name, value) = (OsString::from_wide(name), OsString::from_wide(&value[1..]));
                all.insert(Name(name), value);
            }
            at = at.add(length + 1);
        }
        DestroyEnvironmentBlock(block);
    }
    all
}

/// `text` as Windows takes it: in UTF-16, with a zero at the end.
fn zero_ended(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain([0]).collect()
}

/// Add `arg` to a command `line`, in quotes, the way programs take the line
/// apart again: a quote in it has a backslash before it, and so does every
/// backslash that is right before a quote.
fn quote(arg: &OsStr, line: &mut Vec<u16>) {
    const QUOTE: u16 = b'"' as u16;
    const BACKSLASH: u16 = b'\\' as u16;
    line.push(QUOTE);
    let mut backslashes = 0;
    for unit in arg.encode_wide() {
        if unit == BACKSLASH {
            backslashes += 1;
        } else {
            if unit == QUOTE {
                line.extend(std::iter::repeat_n(BACKSLASH, backslashes + 1));
            }
            backslashes = 0;
        }
        line.push(unit);
    }
    // Before the closing quote as well, which has none of its own.
    line.extend(std::iter::repeat_n(BACKSLASH, backslashes));
    line.push(QUOTE);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_finds_the_arguments_it_was_given() {
        for (arg, line) in [
            (r"C:\my notes\tiny.exe", r#""C:\my notes\tiny.exe""#),
            ("", r#""""#),
            (r"C:\my notes\", r#""C:\my notes\\""#),
            (r#"say "hi""#, r#""say \"hi\"""#),
            (r#"a\"b"#, r#""a\\\"b""#),
        ] {
            let mut quoted = Vec::new();
            quote(OsStr::new(arg), &mut quoted);
            assert_eq!(String::from_utf16(&quoted).unwrap(), line, "{arg}");
        }
    }

    #[test]
    fn a_new_terminal_has_the_variables_tiny_has() {
        let all = variables();
        for name in ["PATH", "SystemRoot", "windir", "TEMP"] {
            let value = all.get(&Name(name.into()));
            assert!(value.is_some_and(|v| !v.is_empty()), "{name}: {value:?}");
        }
    }
}
