//! What is typed, clicked and pasted, and the window changing size.
//!
//! On Windows the system says which key was pressed, and `crossterm` asks it, but
//! for a few that an older one has to be read more closely for, see `older`.
//! Everywhere else a terminal sends bytes, an arrow as three or more of them,
//! and tiny reads those itself. What they spell is for `decode` to say, and this
//! is the waiting and the reading.
//!
//! # Why not `crossterm`'s reading there
//!
//! It is right about most terminals most of the time, which is not all of them.
//!
//! - It takes an Esc with nothing after it, yet, for the Esc key. Some systems
//!   hand over a key a byte at a time (DragonFly does, and a slow serial line),
//!   and an arrow became Esc and two letters.
//! - It is told once when something arrives, reads a kilobyte, and waits to be
//!   told again. A longer paste stopped there until the next key, and a key
//!   pressed as the window changed size could wait for the one after it.
//! - It reads UTF-8 and nothing else. A letter with an accent from a terminal
//!   older than that is one byte, which it took for the beginning of something,
//!   and the next key or two for the rest.
//!
//! # Esc, or the beginning of something
//!
//! The Esc key and the first byte of an arrow are the same byte. What tells them
//! apart is whether more comes, and a terminal sends all of a key at once, so it
//! is enough to wait [a moment](SOON): too short to notice after Esc, and long
//! enough for the slowest line. What can only be half of something, as most of a
//! click is, gets a second.

use std::io;
use std::time::Duration;

use crossterm::event::Event;

use crate::config::Host;

#[cfg(unix)]
mod decode;
#[cfg(windows)]
mod older;

#[cfg(unix)]
pub use self::unix::{cursor, poll, read, read_as, waiting};

#[cfg(not(unix))]
pub use self::system::{cursor, poll, read, read_as, waiting};

/// How long the rest of a key is waited for, when what there is could be one
/// already. It is there at once on every system but DragonFly, whose terminals
/// take it a byte at a time. With the disk busy there, the next byte took longer
/// than 25 ms about once in a thousand keys, and longer than 100 once in fifteen
/// thousand. So there it gets as long as Vim gives it everywhere.
#[cfg_attr(not(unix), allow(dead_code))]
const SOON: Duration = Duration::from_millis(if cfg!(target_os = "dragonfly") {
    100
} else {
    25
});

/// How long after an Esc a letter is still Alt with that letter.
#[cfg_attr(not(unix), allow(dead_code))]
const TOGETHER: Duration = Duration::from_millis(25);

/// Where the system itself says what was typed.
#[cfg(not(unix))]
mod system {
    use super::*;
    use crossterm::event;
    #[cfg(windows)]
    use std::sync::atomic::Ordering;

    /// Whether there is an event to read, waiting up to `wait` for one.
    pub fn poll(wait: Duration) -> io::Result<bool> {
        #[cfg(windows)]
        if older::HERE.load(Ordering::Relaxed) {
            return older::poll(wait);
        }
        event::poll(wait)
    }

    /// The next event.
    pub fn read() -> io::Result<Event> {
        #[cfg(windows)]
        if older::HERE.load(Ordering::Relaxed) {
            return older::read();
        }
        event::read()
    }

    /// Whether something has been typed that nobody has read.
    pub fn waiting() -> bool {
        poll(Duration::ZERO).unwrap_or(false)
    }

    /// Where the cursor is, its column and its row counted from 0.
    pub fn cursor() -> Option<(u16, u16)> {
        crossterm::cursor::position().ok()
    }

    /// Nothing is spelled here, but not every key is known by the same means.
    pub fn read_as(_host: Host) {
        #[cfg(windows)]
        older::HERE.store(
            _host.console == Some(crate::config::Console::OldWindows),
            Ordering::Relaxed,
        );
    }
}

#[cfg(unix)]
mod unix {
    use super::decode::{ESC, PASTE, PASTED, Said, decode, text, unfinished};
    use super::*;
    use std::collections::VecDeque;
    use std::fs::File;
    use std::io::{IsTerminal, Read, Write};
    use std::os::fd::{AsFd, AsRawFd};
    use std::os::unix::net::UnixStream;
    use std::sync::{Mutex, PoisonError};
    use std::time::Instant;

    use filedescriptor::{Error, POLLHUP, POLLIN, pollfd};
    use signal_hook::consts::SIGWINCH;

    /// How long the rest is waited for of what is nothing without it: half a
    /// click, or a paste, which can be a while coming.
    const HALF: Duration = Duration::from_secs(1);

    /// How long a terminal has to answer.
    const ANSWER: Duration = Duration::from_secs(2);

    /// The one reader there is, made the first time anything is asked of it.
    static READER: Mutex<Option<Reader>> = Mutex::new(None);

    fn reader<T>(ask: impl FnOnce(&mut Reader) -> io::Result<T>) -> io::Result<T> {
        let mut reader = READER.lock().unwrap_or_else(PoisonError::into_inner);
        if reader.is_none() {
            *reader = Some(Reader::new(terminal()?)?);
        }
        ask(reader.as_mut().expect("made above"))
    }

    /// Where the keys come from: standard input, or the terminal itself where
    /// that is something else.
    fn terminal() -> io::Result<File> {
        let stdin = io::stdin();
        if stdin.is_terminal() {
            Ok(File::from(stdin.as_fd().try_clone_to_owned()?))
        } else {
            File::open("/dev/tty")
        }
    }

    /// Whether there is an event to read, waiting up to `wait` for one.
    pub fn poll(wait: Duration) -> io::Result<bool> {
        reader(|r| r.poll(wait))
    }

    /// The next event, however long it takes to come.
    pub fn read() -> io::Result<Event> {
        reader(|r| {
            loop {
                if let Some(event) = r.events.pop_front() {
                    return Ok(event);
                }
                r.poll(Duration::from_secs(60))?;
            }
        })
    }

    /// Whether something has been typed that nobody has read. Asked in the
    /// middle of other work, to stop it for whoever is typing, so it costs one
    /// call to the system.
    pub fn waiting() -> bool {
        reader(|r| Ok(!r.events.is_empty() || !r.bytes.is_empty() || r.arrived(Duration::ZERO)?.0))
            .unwrap_or(false)
    }

    /// Ask the terminal where the cursor is: its column and its row, counted
    /// from 0. `None` when it has not said after two seconds. What is typed
    /// meanwhile is kept.
    pub fn cursor() -> Option<(u16, u16)> {
        reader(|r| {
            r.cursor = None;
            let mut out = io::stdout();
            out.write_all(b"\x1b[6n")?;
            out.flush()?;
            let until = Instant::now() + ANSWER;
            loop {
                let left = until.saturating_duration_since(Instant::now());
                if r.cursor.is_some() || left.is_zero() {
                    return Ok(r.cursor.take());
                }
                r.take_in(left)?;
            }
        })
        .ok()
        .flatten()
    }

    /// Read keys as `host` spells them, from here on.
    pub fn read_as(host: Host) {
        let _ = reader(|r| {
            r.host = host;
            Ok(())
        });
    }

    struct Reader {
        terminal: File,
        /// Has something to read each time the window has changed size. A
        /// signal says so, but it wakes only the thread the system picks for
        /// it, and not one that is just about to fall asleep.
        resized: UnixStream,
        host: Host,
        /// How long the rest of a key is waited for: [`SOON`].
        soon: Duration,
        /// What has come and not been made anything of: the beginning of
        /// something, and nearly always nothing.
        bytes: Vec<u8>,
        /// When the last of them came.
        came: Instant,
        /// How many of them have been looked through for the end of a paste.
        looked: usize,
        /// What has been read and not been asked for yet.
        events: VecDeque<Event>,
        /// Where the terminal has said the cursor is.
        cursor: Option<(u16, u16)>,
        /// How large the window was when last looked at, see [`Self::look`].
        #[cfg(target_os = "redox")]
        size: Option<(u16, u16)>,
    }

    impl Reader {
        fn new(terminal: File) -> io::Result<Self> {
            let (resized, tell) = UnixStream::pair()?;
            resized.set_nonblocking(true)?;
            tell.set_nonblocking(true)?;
            signal_hook::low_level::pipe::register(SIGWINCH, tell)?;
            Ok(Self {
                terminal,
                resized,
                host: Host::default(),
                soon: SOON,
                bytes: Vec::new(),
                came: Instant::now(),
                looked: 0,
                events: VecDeque::new(),
                cursor: None,
                #[cfg(target_os = "redox")]
                size: None,
            })
        }

        fn poll(&mut self, wait: Duration) -> io::Result<bool> {
            let until = Instant::now() + wait;
            loop {
                if !self.events.is_empty() {
                    return Ok(true);
                }
                // Something begun is given a while to be finished.
                let settled = (!self.bytes.is_empty()).then(|| self.came + self.patience());
                let next = settled.map_or(until, |at| at.min(until));
                if self.take_in(next.saturating_duration_since(Instant::now()))? {
                    continue;
                }
                // Decided only now that nothing more is there. The time may
                // have gone on drawing a frame, with the rest of the key come
                // meanwhile and nobody looking.
                let now = Instant::now();
                if settled.is_some_and(|at| at <= now) {
                    self.settle();
                } else if now >= until {
                    #[cfg(target_os = "redox")]
                    if self.look() {
                        continue;
                    }
                    return Ok(false);
                }
            }
        }

        /// Whether the window has another size than before, which is an event
        /// then. On Redox it gets one and no program is told, so this asks
        /// whenever nothing else is going on, twice a second.
        #[cfg(target_os = "redox")]
        fn look(&mut self) -> bool {
            let Ok(size) = crossterm::terminal::size() else {
                return false;
            };
            let before = self.size.replace(size);
            let changed = before.is_some_and(|before| before != size);
            if changed {
                self.events.push_back(Event::Resize(size.0, size.1));
            }
            changed
        }

        /// Sleep until something comes, up to `wait`, and take it in. Whether
        /// anything did.
        fn take_in(&mut self, wait: Duration) -> io::Result<bool> {
            let (typed, resized) = self.arrived(wait)?;
            if resized {
                while matches!(self.resized.read(&mut [0; 64]), Ok(1..)) {}
                let (width, height) = crossterm::terminal::size().unwrap_or_default();
                self.events.push_back(Event::Resize(width, height));
            }
            if typed {
                let mut some = [0; 4096];
                match self.terminal.read(&mut some) {
                    Ok(0) => return Err(gone()),
                    Ok(n) => {
                        // Esc, and a while later another key. So late, only
                        // what goes on as an arrow does is the rest of one.
                        if self.bytes == [ESC]
                            && self.came.elapsed() > TOGETHER
                            && !matches!(some[0], b'[' | b'O')
                        {
                            self.settle();
                        }
                        self.bytes.extend_from_slice(&some[..n]);
                        self.came = Instant::now();
                        self.understand();
                    }
                    Err(e)
                        if matches!(
                            e.kind(),
                            io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock
                        ) =>
                    {
                        return Ok(resized);
                    }
                    Err(e) => return Err(e),
                }
            }
            Ok(typed || resized)
        }

        /// Whether something has been typed, and whether the window has changed
        /// size, after sleeping up to `wait` for either. An error when there is
        /// nobody left to type: waiting for them would be forever.
        fn arrived(&self, wait: Duration) -> io::Result<(bool, bool)> {
            let watch = |fd| pollfd {
                fd,
                events: POLLIN,
                revents: 0,
            };
            let mut both = [
                watch(self.terminal.as_raw_fd()),
                watch(self.resized.as_raw_fd()),
            ];
            // It counts in thousandths of a second and drops what is left over,
            // which would be spent asking again and again.
            let wait = Duration::from_millis(wait.as_micros().div_ceil(1000) as u64);
            match filedescriptor::poll(&mut both, Some(wait)) {
                Ok(_) => {}
                Err(Error::Poll(e) | Error::Io(e)) if e.kind() == io::ErrorKind::Interrupted => {
                    return Ok((false, false));
                }
                Err(e) => return Err(io::Error::other(e)),
            }
            let [terminal, resized] = both.map(|fd| fd.revents);
            if terminal & POLLHUP != 0 {
                return Err(gone());
            }
            Ok((terminal != 0, resized != 0))
        }

        /// Make events of what has come, as far as it goes.
        fn understand(&mut self) {
            let mut at = 0;
            while at < self.bytes.len() {
                let rest = &self.bytes[at..];
                if rest.starts_with(PASTE) {
                    let Some(len) = self.pasted(at) else {
                        break;
                    };
                    self.paste(at + PASTE.len()..at + len - PASTED.len());
                    at += len;
                    continue;
                }
                let Some((said, len)) = decode(rest, &self.host) else {
                    break;
                };
                self.say(said);
                at += len;
            }
            self.bytes.drain(..at);
            self.looked = self.looked.saturating_sub(at);
        }

        /// What has come is all there is going to be.
        fn settle(&mut self) {
            if self.bytes.starts_with(PASTE) {
                self.paste(PASTE.len()..self.bytes.len());
                self.bytes.clear();
                self.looked = 0;
                return;
            }
            let (said, len) = unfinished(&self.bytes, &self.host);
            self.say(said);
            self.bytes.drain(..len);
            self.understand();
        }

        fn say(&mut self, said: Said) {
            match said {
                Said::Event(event) => self.events.push_back(event),
                Said::Cursor(column, row) => self.cursor = Some((column, row)),
                Said::Nothing => {}
            }
        }

        fn paste(&mut self, range: std::ops::Range<usize>) {
            let pasted = text(&self.bytes[range], &self.host);
            self.events.push_back(Event::Paste(pasted));
        }

        /// How long the paste that begins at `at` is, marks and all, once the
        /// end of it is here. What was looked through is not looked through
        /// again: a paste can be megabytes, and comes in small pieces.
        fn pasted(&mut self, at: usize) -> Option<usize> {
            let from = self.looked.max(at + PASTE.len());
            let found = self.bytes[from..]
                .windows(PASTED.len())
                .position(|w| w == PASTED);
            self.looked = match found {
                Some(_) => 0,
                // The end of it may be cut in two.
                None => (self.bytes.len() + 1 - PASTED.len()).max(from),
            };
            found.map(|i| from + i + PASTED.len() - at)
        }

        /// How long the rest of what has begun is waited for.
        fn patience(&self) -> Duration {
            match unfinished(&self.bytes, &self.host) {
                (Said::Nothing, _) => HALF,
                _ => self.soon,
            }
        }
    }

    fn gone() -> io::Error {
        io::Error::other("the terminal is gone")
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crossterm::event::{
            KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
        };
        use std::os::fd::OwnedFd;

        /// Longer than a test is ever kept waiting by a busy machine.
        const LONG: Duration = Duration::from_secs(30);

        /// A reader that gives the rest of a key `soon` to come, and the
        /// keyboard at the other end.
        fn pair(soon: Duration) -> (Reader, UnixStream) {
            let (terminal, keyboard) = UnixStream::pair().unwrap();
            let mut reader = Reader::new(File::from(OwnedFd::from(terminal))).unwrap();
            reader.soon = soon;
            (reader, keyboard)
        }

        fn key(code: KeyCode) -> Event {
            Event::Key(KeyEvent::new(code, KeyModifiers::NONE))
        }

        fn next(reader: &mut Reader) -> Event {
            assert!(reader.poll(LONG).unwrap(), "nothing came");
            reader.events.pop_front().unwrap()
        }

        #[test]
        fn a_key_that_comes_a_byte_at_a_time_is_one_key() {
            let (mut reader, mut keyboard) = pair(LONG);
            let mut seen = Vec::new();
            // An arrow, a click, the wheel, a letter of two bytes and one of
            // one. Looked for after every byte, which is what it takes for an
            // arrow to be an Esc and two letters.
            for byte in b"\x1b[A\x1b[<0;7;8M\x1b[<65;5;6M\xc3\xa9x" {
                keyboard.write_all(&[*byte]).unwrap();
                while reader.poll(Duration::ZERO).unwrap() {
                    seen.push(reader.events.pop_front().unwrap());
                }
            }
            let mouse = |kind, column, row| {
                Event::Mouse(MouseEvent {
                    kind,
                    column,
                    row,
                    modifiers: KeyModifiers::NONE,
                })
            };
            assert_eq!(
                seen,
                [
                    key(KeyCode::Up),
                    mouse(MouseEventKind::Down(MouseButton::Left), 6, 7),
                    mouse(MouseEventKind::ScrollDown, 4, 5),
                    key(KeyCode::Char('\u{e9}')),
                    key(KeyCode::Char('x')),
                ]
            );
        }

        #[test]
        fn esc_is_the_key_once_nothing_has_come_after_it() {
            let soon = Duration::from_millis(300);
            let (mut reader, mut keyboard) = pair(soon);
            let start = Instant::now();
            keyboard.write_all(b"\x1b").unwrap();
            assert!(!reader.poll(Duration::ZERO).unwrap(), "not yet");
            assert!(
                !reader.bytes.is_empty(),
                "but somebody has pressed something"
            );
            assert_eq!(next(&mut reader), key(KeyCode::Esc));
            assert!(start.elapsed() >= soon);
            // And what comes then is a key of its own.
            keyboard.write_all(b"[A").unwrap();
            assert_eq!(next(&mut reader), key(KeyCode::Char('[')));
            assert!(matches!(next(&mut reader), Event::Key(k) if k.code == KeyCode::Char('A')));
            assert!(!reader.poll(Duration::from_millis(20)).unwrap());
        }

        #[test]
        fn the_rest_of_a_key_counts_if_it_came_while_nobody_looked() {
            let soon = Duration::from_millis(300);
            let (mut reader, mut keyboard) = pair(soon);
            keyboard.write_all(b"\x1b").unwrap();
            assert!(!reader.poll(Duration::ZERO).unwrap());
            keyboard.write_all(b"[A").unwrap();
            // A frame that takes its time.
            std::thread::sleep(soon + Duration::from_millis(50));
            assert_eq!(next(&mut reader), key(KeyCode::Up));
            assert!(!reader.poll(Duration::ZERO).unwrap());
        }

        #[test]
        fn half_a_click_is_waited_for_longer_than_esc_is() {
            let soon = Duration::from_millis(20);
            let (mut reader, mut keyboard) = pair(soon);
            for half in ["\x1b[<65;5", ";6", "M"] {
                assert!(!reader.poll(soon * 4).unwrap(), "before {half:?}");
                keyboard.write_all(half.as_bytes()).unwrap();
            }
            assert!(matches!(next(&mut reader), Event::Mouse(m) if m.row == 5));
            // And given up on in the end, for the key after it to be a key.
            keyboard.write_all(b"\x1b[<65;5").unwrap();
            assert!(!reader.poll(HALF + soon * 4).unwrap());
            keyboard.write_all(b"x").unwrap();
            assert_eq!(next(&mut reader), key(KeyCode::Char('x')));
        }

        #[test]
        fn a_key_some_time_after_esc_is_not_alt_with_it() {
            for (later, then) in [
                ("n", &[key(KeyCode::Esc), key(KeyCode::Char('n'))][..]),
                ("\r", &[key(KeyCode::Esc), key(KeyCode::Enter)]),
                // Esc and an arrow, and then an arrow that took its time.
                ("\x1b[A", &[key(KeyCode::Esc), key(KeyCode::Up)]),
                ("[A", &[key(KeyCode::Up)]),
            ] {
                let (mut reader, mut keyboard) = pair(LONG);
                keyboard.write_all(b"\x1b").unwrap();
                assert!(!reader.poll(Duration::ZERO).unwrap());
                std::thread::sleep(TOGETHER + Duration::from_millis(20));
                keyboard.write_all(later.as_bytes()).unwrap();
                for event in then {
                    assert_eq!(next(&mut reader), *event, "{later:?}");
                }
                assert!(!reader.poll(Duration::ZERO).unwrap(), "{later:?}");
            }
        }

        #[test]
        fn a_paste_arrives_whole_and_as_it_was_however_it_comes() {
            let (mut reader, mut keyboard) = pair(SOON);
            let long = "a line with \u{e9} and \x1b[A in it\n".repeat(9_000);
            // A key before it and one after it, and the end of it cut in two.
            let all =
                format!("a\x1b[200~{long}\x1b[201~b\x1b[200~short\x1b[201~\x1b[200~\x1b[201~");
            let all = all.into_bytes();
            let typing = std::thread::spawn(move || {
                for piece in all.chunks(997) {
                    keyboard.write_all(piece).unwrap();
                }
                keyboard
            });
            assert_eq!(next(&mut reader), key(KeyCode::Char('a')));
            let pasted = next(&mut reader);
            assert!(matches!(&pasted, Event::Paste(text) if *text == long));
            assert_eq!(next(&mut reader), key(KeyCode::Char('b')));
            assert_eq!(next(&mut reader), Event::Paste("short".into()));
            assert_eq!(next(&mut reader), Event::Paste(String::new()));
            assert!(reader.bytes.is_empty());
            // One that is cut off is what there was of it.
            let mut keyboard = typing.join().unwrap();
            keyboard.write_all(b"\x1b[200~half of").unwrap();
            assert_eq!(next(&mut reader), Event::Paste("half of".into()));
        }

        #[test]
        fn a_terminal_that_is_gone_is_not_waited_for() {
            let (mut reader, keyboard) = pair(SOON);
            assert!(!reader.poll(Duration::ZERO).unwrap());
            drop(keyboard);
            assert!(reader.poll(LONG).is_err());
        }
    }
}
