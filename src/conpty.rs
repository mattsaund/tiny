//! A terminal for a shell to run in on Windows: a ConPTY, which Windows has had
//! since October 2018.
//!
//! Everywhere else `portable-pty` opens the terminal. It can open this one too,
//! and the rest of it is used here as it is, but its way of calling Windows has
//! two faults:
//!
//! - It calls Windows' functions the way C's are called. With 64 bits that is
//!   the same. With 32 it is not, and the first call crashes the program.
//! - Before it uses the ConPTY in Windows it looks for a `conpty.dll`, also in
//!   the folder the program was started in. For tiny that is a project, which
//!   may be somebody else's, and opening a terminal there must not run a file
//!   out of it.
//!
//! The tests in `tests/terminals.rs` run tiny in one of these as well.

use std::ffi::{OsStr, c_void};
use std::io::{self, PipeReader, PipeWriter, Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle};
use std::ptr::{null, null_mut};
use std::sync::{Arc, Mutex, OnceLock};

use anyhow::{Context, Result, anyhow, ensure};
use portable_pty::{
    Child, ChildKiller, CommandBuilder, ExitStatus, MasterPty, PtyPair, PtySize, PtySystem,
    SlavePty,
};
use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0};
use windows_sys::Win32::System::Console::{COORD, HPCON, PSEUDOCONSOLE_INHERIT_CURSOR};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::System::Threading::{
    CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, GetProcessId, INFINITE,
    InitializeProcThreadAttributeList, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, PROCESS_INFORMATION,
    STARTF_USESTDHANDLES, STARTUPINFOEXW, TerminateProcess, UpdateProcThreadAttribute,
    WaitForSingleObject,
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

/// Windows' own way to open a terminal, in the place of the one in
/// `portable-pty`.
pub struct ConPty;

impl PtySystem for ConPty {
    fn openpty(&self, size: PtySize) -> Result<PtyPair> {
        let functions = functions().ok_or_else(|| anyhow!("this Windows has no ConPTY"))?;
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
        let result = unsafe {
            (functions.create)(
                coord(size),
                typed.as_raw_handle(),
                written.as_raw_handle(),
                flags,
                &mut console,
            )
        };
        ensure!(result == 0, "ConPTY said {result:#010x}");
        let console = Arc::new(Console { console, functions });
        Ok(PtyPair {
            slave: Box::new(Inside(Arc::clone(&console))),
            master: Box::new(Outside {
                console,
                output,
                input: Mutex::new(Some(input)),
                size: Mutex::new(size),
            }),
        })
    }
}

fn coord(size: PtySize) -> COORD {
    let most = |n: u16| i16::try_from(n).unwrap_or(i16::MAX);
    COORD {
        X: most(size.cols),
        Y: most(size.rows),
    }
}

/// The ConPTY, closed with the last that holds it, which ends what runs in it.
struct Console {
    console: HPCON,
    functions: &'static Functions,
}

impl Drop for Console {
    fn drop(&mut self) {
        // SAFETY: opened in `openpty`, and closed only here.
        unsafe { (self.functions.close)(self.console) }
    }
}

/// The side tiny has: what the programs in it write, and the keys they read.
struct Outside {
    // First, so that it is closed before the pipes are.
    console: Arc<Console>,
    output: PipeReader,
    input: Mutex<Option<PipeWriter>>,
    size: Mutex<PtySize>,
}

impl MasterPty for Outside {
    fn resize(&self, size: PtySize) -> Result<()> {
        // SAFETY: open for as long as `self` is.
        let result = unsafe { (self.console.functions.resize)(self.console.console, coord(size)) };
        ensure!(result == 0, "ConPTY said {result:#010x}");
        *self.size.lock().expect("nothing panics with it held") = size;
        Ok(())
    }

    fn get_size(&self) -> Result<PtySize> {
        Ok(*self.size.lock().expect("nothing panics with it held"))
    }

    fn try_clone_reader(&self) -> Result<Box<dyn Read + Send>> {
        Ok(Box::new(self.output.try_clone()?))
    }

    fn take_writer(&self) -> Result<Box<dyn Write + Send>> {
        let input = self
            .input
            .lock()
            .expect("nothing panics with it held")
            .take();
        Ok(Box::new(
            input.context("there is one writer, and it is taken")?,
        ))
    }
}

/// The side the programs have.
struct Inside(Arc<Console>);

impl SlavePty for Inside {
    fn spawn_command(&self, command: CommandBuilder) -> Result<Box<dyn Child + Send + Sync>> {
        let shell = command.get_shell();
        let (program, args) = match command.get_argv().split_first() {
            Some((program, args)) => (program.as_os_str(), args),
            None => (OsStr::new(&shell), &[][..]),
        };
        let mut line = Vec::new();
        quote(program, &mut line);
        for arg in args {
            line.push(u16::from(b' '));
            quote(arg, &mut line);
        }
        line.push(0);
        let program = zero_ended(program);
        let folder = command.get_cwd().map(|folder| zero_ended(folder));
        let mut variables = Vec::new();
        for (name, value) in command.iter_full_env_as_str() {
            variables.extend(zero_ended(OsStr::new(&format!("{name}={value}"))));
        }
        variables.push(0);

        // SAFETY: every pointer below is to something that lives until the
        // call it is handed to is over, which for the list of attributes is
        // until it is deleted, at the end. Every string ends in a zero, and
        // the variables in two.
        unsafe {
            // The program is started in the ConPTY by an attribute, in a list
            // of one whose length Windows has to be asked for.
            let mut length = 0;
            InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut length);
            let mut list = vec![0usize; length.div_ceil(size_of::<usize>())];
            let list = list.as_mut_ptr().cast::<c_void>();
            if InitializeProcThreadAttributeList(list, 1, 0, &mut length) == 0 {
                return Err(io::Error::last_os_error().into());
            }
            let mut startup: STARTUPINFOEXW = std::mem::zeroed();
            startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
            // No input or output of its own, or it would get tiny's where that
            // is a file or a pipe, and write there instead.
            startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
            startup.StartupInfo.hStdInput = INVALID_HANDLE_VALUE;
            startup.StartupInfo.hStdOutput = INVALID_HANDLE_VALUE;
            startup.StartupInfo.hStdError = INVALID_HANDLE_VALUE;
            startup.lpAttributeList = list;
            let mut started: PROCESS_INFORMATION = std::mem::zeroed();
            let done = UpdateProcThreadAttribute(
                list,
                0,
                PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
                self.0.console as *const c_void,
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
                return Err(error.into());
            }
            drop(OwnedHandle::from_raw_handle(started.hThread));
            Ok(Box::new(Process(OwnedHandle::from_raw_handle(
                started.hProcess,
            ))))
        }
    }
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

/// A program running in a ConPTY.
#[derive(Debug)]
struct Process(OwnedHandle);

impl Process {
    /// Wait up to `milliseconds` for it to end, and say how it did.
    fn ended_within(&self, milliseconds: u32) -> io::Result<Option<ExitStatus>> {
        // SAFETY: the handle is open for as long as `self` is.
        unsafe {
            if WaitForSingleObject(self.0.as_raw_handle(), milliseconds) != WAIT_OBJECT_0 {
                return Ok(None);
            }
            let mut code = 0;
            if GetExitCodeProcess(self.0.as_raw_handle(), &mut code) == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(Some(ExitStatus::with_exit_code(code)))
        }
    }
}

impl Child for Process {
    fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        self.ended_within(0)
    }

    fn wait(&mut self) -> io::Result<ExitStatus> {
        self.ended_within(INFINITE)?
            .ok_or_else(io::Error::last_os_error)
    }

    fn process_id(&self) -> Option<u32> {
        // SAFETY: as above.
        let id = unsafe { GetProcessId(self.0.as_raw_handle()) };
        (id != 0).then_some(id)
    }

    fn as_raw_handle(&self) -> Option<RawHandle> {
        Some(self.0.as_raw_handle())
    }
}

impl ChildKiller for Process {
    fn kill(&mut self) -> io::Result<()> {
        // SAFETY: as above.
        match unsafe { TerminateProcess(self.0.as_raw_handle(), 1) } {
            0 => Err(io::Error::last_os_error()),
            _ => Ok(()),
        }
    }

    fn clone_killer(&self) -> Box<dyn ChildKiller + Send + Sync> {
        Box::new(Process(
            self.0
                .try_clone()
                .expect("a handle to a process can be copied"),
        ))
    }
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
}
