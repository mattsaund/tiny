//! What is typed, clicked and pasted, and the window changing size.
//!
//! On Windows the system says which key was pressed, and `crossterm` asks it, but
//! for a few things that have to be looked at more closely, see `windows`.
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
//!
//! # A paste, or typing
//!
//! A terminal marks where a paste begins and where it ends. The consoles do not, nor
//! does Windows, whichever terminal it is in: there a paste is keys like any other.
//! But Enter begins a line as far in as the one before it, and Tab is spaces, and a
//! paste has its own of both. Every line of it went in further than the last.
//!
//! What gives it away is that all of it is there at once, [quicker](QUICK) than anybody
//! types, and that is enough where it makes a difference.
//!
//! # The terminal's colors
//!
//! A terminal answers the same way it types, so what it is asked is asked from
//! here: what is behind the text, and what its dark gray is. Nobody waits for the
//! answers to these: tiny draws, and draws again if it turns out to matter. A
//! question everybody answers is asked after them, so that it is known when
//! nothing more is to come. With an answer still under way when tiny leaves, the
//! shell would find it typed at its prompt.
//!
//! There can be more than one such end to wait for. tmux says that its colors
//! have changed the first time it is told to say when they do, and is asked again
//! while it still has the first question to answer. GNU screen has no colors, and
//! hands the whole question to the terminal around it if it is told to. Where that
//! may be one that would show it, GNU screen itself is asked. It passes on what is
//! about its colors, since version 4.7, and answers the rest on the spot. tmux from
//! before version 3.4 hands on what is wrapped up for it, but keeps to itself what
//! kind of terminal the one around it says it is. So that one is asked last whether
//! all is well with it.

use std::collections::VecDeque;
use std::io;
use std::time::Duration;

use crossterm::event::{Event, KeyCode, KeyModifiers};

use crate::config::Question;

#[cfg_attr(windows, allow(dead_code))]
mod decode;
#[cfg(any(windows, test))]
mod strokes;
#[cfg(windows)]
mod windows;

#[cfg(unix)]
pub use self::unix::{ask_shades, cursor, hear_out, poll, read, read_as, shades, waiting};
#[cfg(windows)]
pub use self::windows::{ask_shades, cursor, hear_out, poll, read, read_as, shades, waiting};

/// How a terminal is asked what is behind the text, as much of the rest as it can
/// be asked, and to say so when any of it changes, which the newest of them do.
/// What it is itself comes last, see the module docs. On Windows the one that
/// would say so is not asked to, as it is only listened to until it has answered.
fn spelled(question: Question) -> String {
    let (background, dark_gray, kind) = ("\x1b]11;?\x07", "\x1b]4;8;?\x07", "\x1b[c");
    let changes = if cfg!(unix) { "\x1b[?2031h" } else { "" };
    match question {
        Question::Nothing => String::new(),
        Question::All => format!("{background}{dark_gray}{changes}{kind}"),
        Question::Around => format!("\x1bP{background}{dark_gray}{kind}\x1b\\"),
        Question::Tmux => format!("{background}{changes}{kind}"),
        Question::AroundTmux => {
            [background, dark_gray, "\x1b[5n"]
                .map(|asked| format!("\x1bPtmux;\x1b{asked}\x1b\\"))
                .concat()
                + kind
        }
        // Which of the two it is, said more exactly.
        Question::Screen => format!("{background}\x1b[>c{kind}"),
    }
}

/// How long after it was asked an answer is still waited for by a tiny that is
/// leaving.
const LAST: Duration = Duration::from_secs(1);

/// How long the rest of a key is waited for, when what there is could be one
/// already. It is there at once on every system but DragonFly, whose terminals
/// take it a byte at a time. With the disk busy there, the next byte took longer
/// than 25 ms about once in a thousand keys, and longer than 100 once in fifteen
/// thousand. So there it gets as long as Vim gives it everywhere.
const SOON: Duration = Duration::from_millis(if cfg!(target_os = "dragonfly") {
    100
} else {
    25
});

/// How soon after a key nobody gets to the next, over and over: one that is held down
/// comes every thirty milliseconds or so. What was typed while tiny was busy is there
/// at once as well, but it took longer than that.
const QUICK: Duration = Duration::from_millis(15);

/// The character `event` types into a text, if it does.
fn character(event: &Event) -> Option<char> {
    let Event::Key(key) = event else {
        return None;
    };
    match key.code {
        KeyCode::Enter if !key.modifiers.contains(KeyModifiers::ALT) => Some('\n'),
        // The end of a line, where it is what it is in a file.
        KeyCode::Char('j') if key.modifiers == KeyModifiers::CONTROL => Some('\n'),
        KeyCode::Tab if key.modifiers.is_empty() => Some('\t'),
        KeyCode::Char(c) if (key.modifiers - KeyModifiers::SHIFT).is_empty() => Some(c),
        _ => None,
    }
}

/// Whether the text that `events` begin with has been pasted, if it came within
/// `over` and nothing says so, see the module docs. What goes `into_text` is one if a
/// line ends in it or it has a tab. Anywhere else a last Enter is what runs a command,
/// which a script can type as quickly, so there it takes a line after that.
fn pasted(events: &VecDeque<Event>, over: Duration, into_text: bool) -> bool {
    // Two keys can be hit together.
    const TWO: usize = 2;
    if events.len() <= TWO {
        return false;
    }
    let text: String = events.iter().map_while(character).collect();
    let more = text.chars().count().saturating_sub(TWO);
    over < QUICK * more as u32
        && if into_text {
            text.contains(['\n', '\t'])
        } else {
            text.trim_matches('\n').contains('\n')
        }
}

/// The paste that the events of `reader` begin with, all of it. What has not come yet
/// is waited for [a moment](SOON) at a time.
fn all_of<R>(
    reader: &mut R,
    events: fn(&mut R) -> &mut VecDeque<Event>,
    poll: fn(&mut R, Duration) -> io::Result<bool>,
) -> io::Result<Event> {
    let mut text = String::new();
    while let Some(c) = events(reader).front().and_then(character) {
        text.push(c);
        events(reader).pop_front();
        if events(reader).is_empty() {
            poll(reader, SOON)?;
        }
    }
    Ok(Event::Paste(text))
}

/// How long after an Esc a letter is still Alt with that letter.
#[cfg_attr(not(unix), allow(dead_code))]
const TOGETHER: Duration = Duration::from_millis(25);

#[cfg(unix)]
mod unix {
    use super::decode::{ESC, PASTE, PASTED, Said, decode, text, unfinished};
    use super::*;
    use crate::config::{Host, Shades};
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

    /// Whether there is an event to read, waiting up to `wait` for one. Not
    /// that long when the terminal says what its colors are, see [`shades`].
    pub fn poll(wait: Duration) -> io::Result<bool> {
        reader(|r| r.poll(wait))
    }

    /// Ask the terminal what its colors are, see [`shades`], as far as it can be
    /// asked.
    pub fn ask_shades(question: Question) {
        let _ = reader(|r| {
            r.question = question;
            r.ask(&mut io::stdout())
        });
    }

    /// What it has said of them since the last time somebody wanted to know, if
    /// it has.
    pub fn shades() -> Option<Shades> {
        reader(|r| Ok(r.shades.take())).ok().flatten()
    }

    /// Wait for the end of what the terminal was asked, for as long as that can
    /// still be under way. What is typed meanwhile is lost.
    pub fn hear_out() {
        let _ = reader(|r| r.hear_out(&mut io::stdout()));
    }

    /// The next event, however long it takes to come. Whether what is typed now goes
    /// `into_text` is for [`pasted`].
    pub fn read(into_text: bool) -> io::Result<Event> {
        reader(|r| r.read(into_text))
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
        /// When there was last nothing to read.
        quiet: Instant,
        /// Where the terminal has said the cursor is.
        cursor: Option<(u16, u16)>,
        /// What it has said its colors are, until somebody hears of it.
        shades: Option<Shades>,
        /// What it can be asked about them, when it last was, and how many ends
        /// of answers are still to come.
        question: Question,
        asked: Option<Instant>,
        open: u8,
        /// Whether tiny is on its way out, and has nothing more to ask.
        leaving: bool,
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
                quiet: Instant::now(),
                cursor: None,
                shades: None,
                question: Question::Nothing,
                asked: None,
                open: 0,
                leaving: false,
                #[cfg(target_os = "redox")]
                size: None,
            })
        }

        fn ask(&mut self, out: &mut impl Write) -> io::Result<()> {
            out.write_all(spelled(self.question).as_bytes())?;
            out.flush()?;
            self.asked = Some(Instant::now());
            // Those that do not keep to the order have two of them.
            let two = matches!(self.question, Question::Screen | Question::AroundTmux);
            let ends = 1 + u8::from(two);
            self.open = self.open.saturating_add(ends);
            Ok(())
        }

        /// See the function by the same name. What was asked longer ago has been
        /// answered or never will be.
        fn hear_out(&mut self, out: &mut impl Write) -> io::Result<()> {
            if self.asked.is_none_or(|at| at.elapsed() >= LAST) {
                return Ok(());
            }
            // It may be just about to say that its colors have changed. So that is
            // called off, and after the answer to one more question there is
            // nothing.
            self.leaving = true;
            out.write_all(b"\x1b[?2031l\x1b[c")?;
            out.flush()?;
            self.open = self.open.saturating_add(1);
            let until = Instant::now() + LAST;
            while self.open > 0 {
                let left = until.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    break;
                }
                self.take_in(left)?;
            }
            Ok(())
        }

        fn poll(&mut self, wait: Duration) -> io::Result<bool> {
            let until = Instant::now() + wait;
            loop {
                if !self.events.is_empty() {
                    return Ok(true);
                }
                if self.shades.is_some() {
                    return Ok(false);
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

        /// See the function by the same name. Every terminal but a console says itself
        /// what is a paste.
        fn read(&mut self, into_text: bool) -> io::Result<Event> {
            loop {
                if self.host.console.is_some()
                    && pasted(&self.events, self.quiet.elapsed(), into_text)
                {
                    return all_of(self, |r| &mut r.events, Self::poll);
                }
                if let Some(event) = self.events.pop_front() {
                    return Ok(event);
                }
                self.poll(Duration::from_secs(60))?;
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
            let asked = Instant::now();
            let (typed, resized) = self.arrived(wait)?;
            // What had to be waited for was not there before.
            if !typed || asked.elapsed() > Duration::from_millis(1) {
                self.quiet = Instant::now();
            }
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
                            && !matches!(some[0], b'[' | b'O' | b']')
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
                Said::Shades(said) => {
                    if self.question == Question::Screen && said.background.is_some() {
                        self.open = self.open.saturating_sub(1);
                    }
                    self.shades = Some(said.or(self.shades.unwrap_or_default()));
                }
                Said::Screen { passes_on } => {
                    self.shades.get_or_insert_default().screen = true;
                    if !passes_on {
                        self.open = self.open.saturating_sub(1);
                    }
                }
                Said::Kind => self.open = self.open.saturating_sub(1),
                Said::Repainted if !self.leaving => _ = self.ask(&mut io::stdout()),
                Said::Repainted | Said::Nothing => {}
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
        use crate::config::Rgb;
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
            let mut keyboard = typing.join().unwrap();
            // A line ends in one as kitty, xterm or Windows has it.
            for end in ["\n", "\r", "\r\n"] {
                let lines = format!("\x1b[200~one{end}  two{end}{end}three\x1b[201~");
                keyboard.write_all(lines.as_bytes()).unwrap();
                let pasted = Event::Paste("one\n  two\n\nthree".into());
                assert_eq!(next(&mut reader), pasted);
            }
            // One that is cut off is what there was of it.
            keyboard.write_all(b"\x1b[200~half of").unwrap();
            assert_eq!(next(&mut reader), Event::Paste("half of".into()));
        }

        #[test]
        fn what_the_colors_are_is_heard_whenever_it_is_said() {
            let (mut reader, mut terminal) = pair(LONG);
            let mut asked = Vec::new();
            let color = |n| Some(Rgb(n, n, n));
            reader.question = Question::All;
            reader.ask(&mut asked).unwrap();
            assert!(asked.starts_with(b"\x1b]11;?"));
            assert!(asked.ends_with(b"\x1b[c"), "what everybody answers, last");
            // Between two keys, and a byte at a time.
            for byte in b"a\x1b]11;rgb:ffff/ffff/ffff\x07b" {
                terminal.write_all(&[*byte]).unwrap();
                let _ = reader.poll(Duration::ZERO).unwrap();
            }
            assert_eq!(next(&mut reader), key(KeyCode::Char('a')));
            assert_eq!(next(&mut reader), key(KeyCode::Char('b')));
            // It wakes whoever is waiting for a key, who may be a while.
            assert!(!reader.poll(LONG).unwrap());
            let said = reader.shades.take().unwrap();
            assert_eq!((said.background, said.dark_gray), (color(255), None));
            assert!(!reader.poll(Duration::ZERO).unwrap());
            assert_eq!(reader.open, 1, "there may be more to come");
            terminal.write_all(b"\x1b[?62c").unwrap();
            assert!(!reader.poll(Duration::ZERO).unwrap());
            assert_eq!(reader.open, 0);
            // Long after, for somebody who has turned the light on.
            terminal
                .write_all(b"\x1b]11;rgb:0/0/0\x1b\\\x1b]4;8;rgb:5/5/5\x1b\\")
                .unwrap();
            assert!(!reader.poll(LONG).unwrap());
            let said = reader.shades.unwrap();
            assert_eq!((said.background, said.dark_gray), (color(0), color(85)));
        }

        /// What `terminal` is told once tiny leaves, and what is still there to
        /// read when it has. It answers with `last` after all that `answers` has.
        fn left_by(question: Question, answers: &[&[u8]], last: &[u8]) -> (Vec<u8>, usize) {
            let (mut reader, mut terminal) = pair(LONG);
            reader.question = question;
            reader.ask(&mut Vec::new()).unwrap();
            let mut told = Vec::new();
            std::thread::scope(|s| {
                s.spawn(|| {
                    for answer in answers.iter().chain([&last]) {
                        std::thread::sleep(Duration::from_millis(20));
                        terminal.write_all(answer).unwrap();
                    }
                });
                reader.hear_out(&mut told).unwrap();
            });
            let mut left = 0;
            while reader.take_in(Duration::ZERO).unwrap() {
                left += 1;
            }
            (told, left)
        }

        #[test]
        fn everything_that_was_asked_is_heard_before_tiny_is_gone() {
            let (color, kind) = (b"\x1b]11;rgb:0/0/0\x07", b"\x1b[?1;2c");
            let (told, left) = left_by(Question::All, &[color, kind], kind);
            assert_eq!(told, b"\x1b[?2031l\x1b[c");
            assert_eq!(left, 0);
            // tmux, which says that its colors have changed as well. It is not
            // asked what they are now.
            let changed = b"\x1b[?997;1n";
            let (told, left) = left_by(Question::Tmux, &[color, kind, changed], kind);
            assert_eq!(told, b"\x1b[?2031l\x1b[c");
            assert_eq!(left, 0);
            // GNU screen, which is quick to say what it is, and slow with the rest.
            let screen = b"\x1b[>83;40900;0c";
            let (_, left) = left_by(Question::Screen, &[screen, kind, kind], color);
            assert_eq!(left, 0);
            // What is around it is asked by way of it, and takes longer than it
            // does itself.
            let (_, left) = left_by(Question::Around, &[kind, color], kind);
            assert_eq!(left, 0);
            // Nor is an older tmux the one that takes the longest.
            let well = b"\x1b[0n";
            let (_, left) = left_by(Question::AroundTmux, &[kind, kind, color], well);
            assert_eq!(left, 0);
            // One from before it passed a question on has nothing more to say.
            let begun = Instant::now();
            let screen = b"\x1b[>83;40003;0c";
            let (_, left) = left_by(Question::Screen, &[screen, kind], kind);
            assert!(left == 0 && begun.elapsed() < LAST);
        }

        #[test]
        fn a_question_that_is_asked_again_has_two_ends() {
            let (mut reader, mut terminal) = pair(LONG);
            reader.question = Question::Tmux;
            reader.ask(&mut Vec::new()).unwrap();
            terminal.write_all(b"\x1b[?997;1n").unwrap();
            assert!(!reader.poll(Duration::ZERO).unwrap());
            assert_eq!(reader.open, 2);
            terminal.write_all(b"\x1b[?1;2c").unwrap();
            assert!(!reader.poll(Duration::ZERO).unwrap());
            assert_eq!(reader.open, 1);
        }

        #[test]
        fn what_was_asked_long_ago_is_not_waited_for() {
            let (mut reader, _terminal) = pair(LONG);
            let mut told = Vec::new();
            reader.hear_out(&mut told).unwrap();
            assert!(told.is_empty(), "nothing ever was");
            reader.ask(&mut Vec::new()).unwrap();
            reader.asked = Instant::now().checked_sub(LAST);
            let begun = Instant::now();
            reader.hear_out(&mut told).unwrap();
            assert!(told.is_empty() && begun.elapsed() < LAST / 2);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::KeyEvent;

    /// The keys that type `text`.
    fn keys(text: &str) -> VecDeque<Event> {
        let code = |c| match c {
            '\n' => KeyCode::Enter,
            '\t' => KeyCode::Tab,
            c => KeyCode::Char(c),
        };
        text.chars()
            .map(|c| Event::Key(KeyEvent::new(code(c), KeyModifiers::NONE)))
            .collect()
    }

    #[test]
    fn what_is_typed_too_quickly_has_been_pasted() {
        let at_once = Duration::from_millis(1);
        for (text, over, into_text, is_one) in [
            ("one\n  two\n", at_once, true, true),
            ("one\n  two\n", at_once, false, true),
            // Where typing it comes to the same.
            ("one, and two", at_once, true, false),
            // A line, and a command that a script types.
            ("  one line\n", at_once, true, true),
            ("*open one.md\n", at_once, false, false),
            ("\n\n*open one", at_once, false, false),
            ("one\ttwo\tthree", at_once, true, true),
            ("one\ttwo\tthree", at_once, false, false),
            // The end of a block, and two keys hit together.
            ("}\n\n", at_once, true, true),
            ("}\n", at_once, true, false),
            // What somebody can type while tiny is busy, or holding a key down.
            ("a\n  b", Duration::from_millis(100), true, false),
            ("one\n  two\n", Duration::from_millis(200), true, false),
            ("\n\n\n\n\n\n\n\n", Duration::from_millis(250), true, false),
            ("one\n  two\n", Duration::MAX, true, false),
        ] {
            assert_eq!(pasted(&keys(text), over, into_text), is_one, "{text:?}");
        }
        // Only as far as it is text.
        let mut keys = keys("one, two");
        keys.push_back(Event::Resize(80, 24));
        keys.extend(super::tests::keys("a\nb"));
        assert!(!pasted(&keys, at_once, true));
    }

    #[test]
    fn a_paste_goes_on_for_as_long_as_there_is_more_of_it() {
        let mut coming = vec![keys("four"), keys(" five\n"), keys("one\ntwo ")];
        let mut events = coming.pop().unwrap();
        let left = Event::Key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));
        coming[0].push_back(left.clone());
        let mut reader = (events.split_off(0), coming);
        let all = all_of(
            &mut reader,
            |(events, _)| events,
            |(events, coming), _| {
                events.extend(coming.pop().into_iter().flatten());
                Ok(!events.is_empty())
            },
        );
        assert_eq!(all.unwrap(), Event::Paste("one\ntwo  five\nfour".into()));
        assert_eq!(reader.0, [left]);
    }
}
