//! Waiting for a key, a click, or the window to change size.
//!
//! `crossterm` reads them. The waiting is done here, everywhere but on
//! Windows, because of how it reads by default on the other systems. It is
//! told once when something arrives. If two things arrive together, or more
//! than it takes in one go, it handles the first and then waits to be told
//! again, which happens when the next key is pressed. So a key pressed just as
//! the window changed size did nothing until the one after it, and a paste of
//! more than a kilobyte stopped there, in any terminal that does not mark
//! where a paste begins and ends. The consoles are such terminals.
//!
//! Its other way of reading, `use-dev-tty` in Cargo.toml, looks at what is
//! there instead, and nothing is lost. But given no time at all it does not
//! look, and the last millisecond of any other wait it spends looking over and
//! over. So here it is given only a moment to say what it has, and the rest of
//! the wait is the system's to do, asleep.

use std::io;
use std::time::Duration;

use crossterm::event;

/// Whether there is an event to read, waiting up to `wait` for one.
#[cfg(not(unix))]
pub fn poll(wait: Duration) -> io::Result<bool> {
    event::poll(wait)
}

/// Whether something has been typed that nobody has read. Asked in the middle
/// of other work, to stop it for whoever is typing.
#[cfg(not(unix))]
pub fn waiting() -> bool {
    event::poll(Duration::ZERO).unwrap_or(false)
}

#[cfg(unix)]
pub use self::unix::{poll, waiting};

#[cfg(unix)]
mod unix {
    use super::*;
    use std::fs::File;
    use std::io::{IsTerminal, Read};
    use std::os::fd::{AsRawFd, RawFd};
    use std::os::unix::net::UnixStream;
    use std::sync::OnceLock;
    use std::time::Instant;

    use filedescriptor::{Error, POLLHUP, POLLIN, pollfd};
    use signal_hook::consts::SIGWINCH;

    /// How long `crossterm` may take over what has been typed, once there is
    /// something. It takes no longer than it needs, unless what came is the
    /// beginning of a sequence and the rest is still on its way.
    const ENOUGH: Duration = Duration::from_millis(10);

    /// Whether there is an event to read, waiting up to `wait` for one.
    pub fn poll(wait: Duration) -> io::Result<bool> {
        // Quiet before asking, so that only what comes after it wakes.
        if let Some(mut resized) = resized() {
            while matches!(resized.read(&mut [0; 64]), Ok(1..)) {}
        }
        // One it had already read beside another, the window's new size, or
        // what has been typed since.
        if event::poll(moment())? {
            return Ok(true);
        }
        if wait.is_zero() || !typed(wait)? {
            return Ok(false);
        }
        event::poll(ENOUGH)
    }

    /// Whether something has been typed that nobody has read. Asked in the
    /// middle of other work, to stop it for whoever is typing, so it costs one
    /// call to the system.
    pub fn waiting() -> bool {
        typed(Duration::ZERO).unwrap_or(false)
    }

    /// Sleep until something is typed, or the window changes size. `false` when
    /// neither has happened after `wait`, and an error when there is nobody left
    /// to type: waiting for them would be forever.
    fn typed(wait: Duration) -> io::Result<bool> {
        let watch = |fd| pollfd {
            fd,
            events: POLLIN,
            revents: 0,
        };
        let terminal = watch(terminal());
        let mut both = [
            terminal,
            resized().map_or(terminal, |pipe| watch(pipe.as_raw_fd())),
        ];
        match filedescriptor::poll(&mut both, Some(wait)) {
            Ok(_) if both[0].revents & POLLHUP != 0 => {
                Err(io::Error::other("the terminal is gone"))
            }
            Ok(ready) => Ok(ready > 0),
            Err(Error::Poll(e) | Error::Io(e)) if e.kind() == io::ErrorKind::Interrupted => {
                Ok(true)
            }
            Err(e) => Err(io::Error::other(e)),
        }
    }

    /// Where the keys come from, which is where `crossterm` reads them:
    /// standard input, or the terminal itself where that is something else.
    fn terminal() -> RawFd {
        static TERMINAL: OnceLock<Option<File>> = OnceLock::new();
        let opened = TERMINAL.get_or_init(|| {
            let stdin = io::stdin();
            (!stdin.is_terminal())
                .then(|| File::open("/dev/tty").ok())
                .flatten()
        });
        opened.as_ref().map_or(0, |tty| tty.as_raw_fd())
    }

    /// Where there is something to read each time the window has changed size.
    /// A signal says so, but it wakes only the thread the system picks for it,
    /// and not one that is just about to fall asleep. `crossterm` has such a
    /// pipe too, and keeps it to itself. It was first, which is how it comes to
    /// know the new size by the time this one wakes anybody.
    fn resized() -> Option<&'static UnixStream> {
        static RESIZED: OnceLock<Option<UnixStream>> = OnceLock::new();
        let made = RESIZED.get_or_init(|| {
            moment();
            let (here, there) = UnixStream::pair().ok()?;
            here.set_nonblocking(true).ok()?;
            there.set_nonblocking(true).ok()?;
            signal_hook::low_level::pipe::register(SIGWINCH, there).ok()?;
            Some(here)
        });
        made.as_ref()
    }

    /// How long `crossterm` is given to say what it has. It checks the clock a
    /// few times before it looks at anything, so this is many times what that
    /// takes on the machine at hand, however slow: given less, it would never
    /// look. And all of it is spent whenever there is nothing, which is once
    /// for every frame, so it is no more than it has to be.
    fn moment() -> Duration {
        static MOMENT: OnceLock<Duration> = OnceLock::new();
        *MOMENT.get_or_init(|| {
            // The first time it is asked, it sets itself up.
            let _ = event::poll(Duration::ZERO);
            let began = Instant::now();
            for _ in 0..4 {
                let _ = event::poll(Duration::ZERO);
            }
            (began.elapsed() * 3).clamp(Duration::from_micros(5), ENOUGH)
        })
    }
}
