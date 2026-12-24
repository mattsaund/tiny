//! The terminal where there is a C library to ask for one, see [`super`].

use std::fs::File;
use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, ExitStatus};
use std::ptr::null_mut;
use std::time::Duration;

/// A program in a terminal of its own.
pub struct Pty {
    /// tiny's side of the terminal.
    ours: File,
    child: Child,
}

impl Pty {
    /// Start `command` in a terminal `rows` by `cols`.
    ///
    /// Not from two threads at once: some of the C libraries name the new
    /// terminal in memory that all threads share.
    pub fn start(mut command: Command, rows: u16, cols: u16) -> io::Result<Self> {
        let (ours, theirs) = open(rows, cols)?;
        // What /dev/tty is there, which would still be the one tiny is in.
        #[cfg(target_os = "redox")]
        command.env("TTY", name_of(&theirs)?);
        command
            .stdin(theirs.try_clone()?)
            .stdout(theirs.try_clone()?)
            .stderr(theirs);
        // SAFETY: it only makes calls that are fine in a program that is about
        // to become another one, as none of them takes memory or a lock.
        unsafe { command.pre_exec(settle_in) };
        let child = command.spawn()?;
        // `command` goes here, and its copies of the program's side with it.
        // They would keep the terminal open after the program is gone, and
        // whoever reads from it would wait for ever.
        Ok(Self {
            ours: ours.into(),
            child,
        })
    }

    /// What the program writes, until it is over. How that is said differs: it
    /// may be the end, or an error.
    pub fn reader(&self) -> io::Result<Ours> {
        self.ours.try_clone().map(Ours)
    }

    /// The keyboard.
    pub fn writer(&self) -> io::Result<Ours> {
        self.ours.try_clone().map(Ours)
    }

    /// Make it `rows` by `cols`, which the program is told of.
    pub fn resize(&self, rows: u16, cols: u16) -> io::Result<()> {
        let size = measure(rows, cols);
        // SAFETY: what this takes is the size that is there to read.
        match unsafe { libc::ioctl(self.ours.as_raw_fd(), libc::TIOCSWINSZ as _, &size) } {
            -1 => Err(io::Error::last_os_error()),
            _ => Ok(()),
        }
    }

    /// How the program ended, once it has.
    pub fn ended(&mut self) -> io::Result<Option<ExitStatus>> {
        self.child.try_wait()
    }

    /// Tell the program that its terminal is gone, as closing a window does, and
    /// stop it if it has not ended by itself a moment later.
    pub fn kill(&mut self) -> io::Result<()> {
        // Looked at first: once it has ended and been asked about, its number
        // may be another program's.
        if self.ended()?.is_some() {
            return Ok(());
        }
        // SAFETY: this takes any numbers, and the program's is still its own.
        unsafe { libc::kill(self.child.id() as libc::pid_t, libc::SIGHUP) };
        for wait in [0, 50, 50, 50, 50] {
            std::thread::sleep(Duration::from_millis(wait));
            if self.ended()?.is_some() {
                return Ok(());
            }
        }
        self.child.kill()
    }
}

/// Whether it is tiny that waits until there is something to read or room for more,
/// and not the system.
///
/// Where NetBSD waits for room, the end of what was written is lost: up to 100 bytes,
/// which it takes for written as soon as it has begun with them. And Linux waits for it
/// for ever once the program is gone. Nowhere else: that there is nothing yet is what
/// Redox answers when the program is gone.
const WAITS: bool = cfg!(any(
    target_os = "netbsd",
    target_os = "linux",
    target_os = "android"
));

/// tiny's side of the terminal, to read from or to write to.
pub struct Ours(File);

impl Ours {
    /// Wait for `event`, up to `most` thousandths of a second, or for as long as it
    /// takes if that is less than none. What there was, which can be that the program
    /// is gone.
    fn wait_for(&self, event: libc::c_short, most: libc::c_int) -> io::Result<libc::c_short> {
        let mut side = libc::pollfd {
            fd: self.0.as_raw_fd(),
            events: event,
            revents: 0,
        };
        // SAFETY: it is told that there is one of these, and takes any time.
        if unsafe { libc::poll(&mut side, 1, most) } == -1 {
            let error = io::Error::last_os_error();
            if error.kind() != ErrorKind::Interrupted {
                return Err(error);
            }
        }
        Ok(side.revents)
    }
}

impl Read for Ours {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            match self.0.read(buf) {
                Err(e) if WAITS && e.kind() == ErrorKind::WouldBlock => {
                    self.wait_for(libc::POLLIN, -1)?;
                }
                read => return read,
            }
        }
    }
}

impl Write for Ours {
    /// As much as there is room for. If there is none, that is waited for a moment, and
    /// then it was interrupted: whoever writes tries again after that, and can see
    /// first whether anybody still wants it.
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        const MOMENT: Duration = Duration::from_millis(100);
        match self.0.write(bytes) {
            Err(e) if WAITS && e.kind() == ErrorKind::WouldBlock => {}
            // How the Linux in Windows says it, the first kind.
            Ok(0) if WAITS && !bytes.is_empty() => std::thread::sleep(MOMENT / 100),
            written => return written,
        }
        // That the program is gone Linux says in no other way to whoever writes.
        match self.wait_for(libc::POLLOUT, MOMENT.as_millis() as _)? & libc::POLLHUP {
            0 => Err(ErrorKind::Interrupted.into()),
            _ => Err(ErrorKind::BrokenPipe.into()),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

fn measure(rows: u16, cols: u16) -> libc::winsize {
    libc::winsize {
        ws_row: rows,
        ws_col: cols,
        ws_xpixel: 0,
        ws_ypixel: 0,
    }
}

/// A new terminal: tiny's side of it, and the program's.
fn open(rows: u16, cols: u16) -> io::Result<(OwnedFd, OwnedFd)> {
    let mut size = measure(rows, cols);
    let (mut ours, mut theirs) = (-1, -1);
    // SAFETY: there is room for the two numbers it answers with, and it takes
    // null for the rest: a name nobody needs, and how the terminal is set, which
    // is how a new one is. The size it only reads, which the C libraries of the
    // BSDs forget to say.
    #[allow(clippy::unnecessary_mut_passed)]
    let opened =
        unsafe { libc::openpty(&mut ours, &mut theirs, null_mut(), null_mut(), &mut size) };
    if opened == -1 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: both have just been opened, and nobody else has them.
    let both = unsafe { (OwnedFd::from_raw_fd(ours), OwnedFd::from_raw_fd(theirs)) };
    // Not for every other program that is started from here.
    for side in [&both.0, &both.1] {
        // SAFETY: this takes any numbers, and the first is open.
        if unsafe { libc::fcntl(side.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) } == -1 {
            return Err(io::Error::last_os_error());
        }
    }
    // SAFETY: this takes any numbers, and the first is open.
    if WAITS && unsafe { libc::fcntl(both.0.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) } == -1 {
        return Err(io::Error::last_os_error());
    }
    // Closing it would wait there until somebody has read what was typed, for 15 seconds
    // and then some, and a program that does not read is a reason to close it.
    #[cfg(any(target_os = "illumos", target_os = "solaris"))]
    {
        let none: libc::c_int = 0;
        // SAFETY: what this takes is the number that is there to read. Where it fails,
        // closing takes longer, and that is all.
        unsafe { libc::ioctl(both.0.as_raw_fd(), libc::I_SETCLTIME, &none) };
    }
    Ok(both)
}

/// What the system calls the terminal that `side` is of.
#[cfg(target_os = "redox")]
fn name_of(side: &OwnedFd) -> io::Result<String> {
    let mut name = [0u8; 256];
    // SAFETY: it is told how much room there is for what it answers.
    match unsafe { libc::ttyname_r(side.as_raw_fd(), name.as_mut_ptr().cast(), name.len()) } {
        0 => {
            let name = name.split(|&b| b == 0).next().unwrap_or_default();
            Ok(String::from_utf8_lossy(name).into_owned())
        }
        _ => Err(io::Error::other("the terminal has no name")),
    }
}

/// What is left to do in the new program before it is one: make the terminal its
/// own, so that Ctrl+C there reaches it and not tiny, and forget which signals
/// tiny was told to ignore.
fn settle_in() -> io::Result<()> {
    // SAFETY: these take any numbers, and `none` is there to be written to.
    unsafe {
        for signal in [
            libc::SIGHUP,
            libc::SIGINT,
            libc::SIGQUIT,
            libc::SIGTERM,
            libc::SIGALRM,
            libc::SIGCHLD,
        ] {
            libc::signal(signal, libc::SIG_DFL);
        }
        let mut none: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut none);
        libc::sigprocmask(libc::SIG_SETMASK, &none, null_mut());
        if libc::setsid() == -1 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) == -1 {
            return Err(io::Error::last_os_error());
        }
        // On Redox that leaves the terminal to a program that is there for no
        // longer than it takes. One that is not in front may not read from it,
        // and a shell ends at once.
        #[cfg(target_os = "redox")]
        libc::tcsetpgrp(0, libc::getpid());
    }
    Ok(())
}
