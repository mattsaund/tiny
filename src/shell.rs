//! A shell in a pane: the terminal built into tiny.
//!
//! A pseudo-terminal runs the shell (yours from `$SHELL`, or PowerShell on
//! Windows) in the project's folder, a thread reads what it writes, and a
//! terminal emulator, `vt100`, keeps the screen that writing draws, which
//! `ui` paints into the pane. Keys typed into the pane go back to the shell
//! spelled the way a terminal spells them, see [`bytes_for`].
//!
//! # Answering questions
//!
//! A program can ask its terminal things, and some wait for the answer
//! before going on: where the cursor is (Windows' ConPTY asks that before
//! it draws anything at all), what kind of terminal this is, and what is
//! behind the text, which is whatever is behind tiny's. The emulator does not
//! answer for itself, so [`Answers`] does.
//!
//! # Saying it is somewhere else
//!
//! tiny's own terminal is kitty, or iTerm2, or Windows Terminal, and says so
//! in variables the shell would inherit. A program that believed them would
//! speak kitty's graphics or iTerm2's escapes to an emulator that knows
//! neither, so those are taken away, and `TERM` says what this is: an xterm,
//! more or less.
//!
//! # Not waiting for it
//!
//! Until 0.9.7 a program that printed faster than the emulator reads, as `yes`
//! does, was taken in to the last of it before tiny did anything else, and what
//! was still to come took ever more memory. It waits for tiny now, once it is
//! [`AHEAD`] of it, and tiny draws and looks at the keys after every [`TURN`]. The
//! other way around, a long paste into a program that does not read kept tiny
//! until it did. So there is a thread to hand over what is typed as well.

use std::io::{ErrorKind, Read, Write};
use std::num::NonZeroU16;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEventKind};

use crate::config::{self, Rgb, Shades};
use crate::pty::Pty;

/// How far back the screen is kept, in lines, for the wheel to scroll to.
const SCROLLBACK: usize = 5000;

/// How many bytes a program can have printed before it has to wait for tiny to take
/// them in: more than there is time for between two looks at it, or it would be
/// slower here than it has to be.
const AHEAD: usize = 1024 * 1024;

/// How long is spent on taking them in before the screen is drawn again: a frame.
const TURN: Duration = Duration::from_millis(16);

/// How many of them in one turn are worth waiting for more in the same one.
const A_LOT: usize = 64 * 1024;

/// How many bytes of what is typed are handed over in one go. A terminal of the Hurd
/// throws away all that nobody has read yet once that comes to 8 KB, and with it most
/// of a paste. There it is less at a time, with a moment for the program to read it.
const AT_ONCE: usize = if cfg!(target_os = "hurd") {
    4096
} else {
    usize::MAX
};

/// How many bytes a program can leave unread before its questions are no longer
/// answered. One that asks without end and never reads would fill the memory with
/// the answers.
const UNREAD: usize = 64 * 1024;

/// The variables tiny's own terminal sets that are not true of this one, see
/// the module docs.
const OTHER_TERMINALS: &[&str] = &[
    "TERM_PROGRAM",
    "TERM_PROGRAM_VERSION",
    "WT_SESSION",
    "WT_PROFILE_ID",
    "KITTY_WINDOW_ID",
    "KITTY_PID",
    "KITTY_PUBLIC_KEY",
    "WEZTERM_PANE",
    "WEZTERM_EXECUTABLE",
    "WEZTERM_UNIX_SOCKET",
    "KONSOLE_VERSION",
    "KONSOLE_DBUS_SESSION",
    "VTE_VERSION",
    "ALACRITTY_WINDOW_ID",
    "ALACRITTY_SOCKET",
    "GHOSTTY_RESOURCES_DIR",
    "ITERM_SESSION_ID",
    "ITERM_PROFILE",
    "LC_TERMINAL",
    "LC_TERMINAL_VERSION",
    "TERMINAL_EMULATOR",
    "ConEmuANSI",
    "COLUMNS",
    "LINES",
];

/// One shell, running.
pub struct Shell {
    pty: Pty,
    parser: vt100::Parser<Answers>,
    /// What the shell wrote, and the thread reading it.
    written: Arc<Mutex<Vec<u8>>>,
    reader: JoinHandle<()>,
    /// What of it is being taken in, how much of that has been, and the last two
    /// bytes that were.
    taking: Vec<u8>,
    taken: usize,
    before: [u8; 2],
    /// What was typed that is not handed over yet, and the thread that does it.
    typed: Arc<Mutex<Vec<u8>>>,
    typist: JoinHandle<()>,
    /// Rows and columns, whether the pseudo-terminal is still to be told of them, and
    /// how many bytes have come from it, see [`Shell::tell_size`].
    size: (u16, u16),
    untold: bool,
    heard: usize,
    /// There was more of what it wrote than there was time for, the last time.
    pub behind: bool,
    /// The shell has exited.
    pub done: bool,
}

/// What the emulator does not do itself, see the module docs.
#[derive(Default)]
struct Answers {
    /// Replies waiting to be written back to the shell.
    replies: Vec<u8>,
    /// The title the shell gave its window, which names the pane.
    title: Option<String>,
    /// What is known of the colors tiny is drawn in.
    shades: Shades,
}

impl Answers {
    fn reply(&mut self, answer: &[u8]) {
        if self.replies.len() < UNREAD {
            self.replies.extend_from_slice(answer);
        }
    }
}

impl vt100::Callbacks for Answers {
    fn unhandled_csi(
        &mut self,
        screen: &mut vt100::Screen,
        first: Option<u8>,
        _second: Option<u8>,
        params: &[&[u16]],
        c: char,
    ) {
        let n = params.first().and_then(|p| p.first()).copied();
        match (first, c, n) {
            // Where the cursor is.
            (None, 'n', Some(6)) => {
                let (row, col) = screen.cursor_position();
                self.reply(format!("\x1b[{};{}R", row + 1, col + 1).as_bytes());
            }
            // Whether all is well.
            (None, 'n', Some(5)) => self.reply(b"\x1b[0n"),
            // What kind of terminal: a VT220 with color, as xterm says.
            (None, 'c', None | Some(0)) => self.reply(b"\x1b[?62;22c"),
            (Some(b'>'), 'c', _) => self.reply(b"\x1b[>0;0;0c"),
            _ => {}
        }
    }

    fn set_window_title(&mut self, _: &mut vt100::Screen, title: &[u8]) {
        let title = String::from_utf8_lossy(title).trim().to_string();
        self.title = (!title.is_empty()).then_some(title);
    }

    fn unhandled_osc(&mut self, _: &mut vt100::Screen, params: &[&[u8]]) {
        let (about, color) = match params {
            [b"11", b"?"] => ("11", self.shades.background),
            [b"4", b"8", b"?"] => ("4;8", self.shades.dark_gray),
            _ => return,
        };
        if let Some(Rgb(r, g, b)) = color {
            // As xterm says it, each part in four digits.
            let color = format!("rgb:{r:02x}{r:02x}/{g:02x}{g:02x}/{b:02x}{b:02x}");
            self.reply(format!("\x1b]{about};{color}\x07").as_bytes());
        }
    }
}

/// Hand `bytes` to the emulator, which was given the two `before` them last.
///
/// All as they are, but for one: U+FE0F makes the character before it an emoji, and
/// some twice as wide by that, `\u{26a0}` for one. If that is in the last column, the
/// emulator takes it to the next line. Where it has to scroll for that, it leaves
/// half of it behind, and ends the program once something is drawn over that. So
/// there it is U+FE0E, by which the character stays as it is. The two differ in the
/// last of their three bytes.
fn show(parser: &mut vt100::Parser<Answers>, before: &mut [u8; 2], bytes: &[u8]) {
    const EMOJI: u8 = 0x8f;
    const TEXT: u8 = 0x8e;
    let mut give = |parser: &mut vt100::Parser<Answers>, bytes: &[u8]| {
        parser.process(bytes);
        for &byte in &bytes[bytes.len().saturating_sub(2)..] {
            *before = [before[1], byte];
        }
        *before == [0xef, 0xb8]
    };
    let mut rest = bytes;
    while rest.contains(&EMOJI) {
        let at = rest.iter().position(|&byte| byte == EMOJI).unwrap_or(0);
        let begun = give(parser, &rest[..at]);
        let edge = begun && narrow_at_the_edge(parser.screen());
        give(parser, &[if edge { TEXT } else { EMOJI }]);
        rest = &rest[at + 1..];
    }
    give(parser, rest);
}

/// Whether the last character was drawn in the last column, and only in that.
fn narrow_at_the_edge(screen: &vt100::Screen) -> bool {
    let ((row, col), (_, width)) = (screen.cursor_position(), screen.size());
    // Scrolled back, the cell there is another one.
    let wide = screen.scrollback() == 0
        && screen
            .cell(row, width.get() - 1)
            .is_some_and(vt100::Cell::is_wide_continuation);
    col >= width.get() && !wide
}

/// What is on its way from one thread to another. One that ended badly while it had
/// it did it no harm.
fn lock(bytes: &Mutex<Vec<u8>>) -> MutexGuard<'_, Vec<u8>> {
    bytes.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Read what a shell writes into `written`, until it is over or nobody has that any
/// more. With enough in there it is left to the shell, which then has to wait, until
/// somebody takes it and says so.
fn read(mut from: impl Read, written: &Weak<Mutex<Vec<u8>>>) {
    let mut buf = [0u8; 16 * 1024];
    while let Ok(n @ 1..) = from.read(&mut buf) {
        loop {
            let Some(written) = written.upgrade() else {
                // Windows still has to get rid of the rest, or it never lets go of
                // the terminal.
                while cfg!(windows) && from.read(&mut buf).is_ok_and(|n| n > 0) {}
                return;
            };
            let mut written = lock(&written);
            if written.len() < AHEAD {
                written.extend_from_slice(&buf[..n]);
                break;
            }
            drop(written);
            thread::park();
        }
    }
}

/// Hand over what is `typed` to a shell, as it comes, until nobody has that any
/// more.
fn hand_over(typed: &Weak<Mutex<Vec<u8>>>, mut to: impl Write) {
    while let Some(waiting) = typed.upgrade() {
        let bytes = std::mem::take(&mut *lock(&waiting));
        drop(waiting);
        if bytes.is_empty() {
            thread::park();
        }
        let mut rest = &bytes[..];
        while !rest.is_empty() {
            // The program may never read it, and then the pane is closed.
            if typed.strong_count() == 0 {
                return;
            }
            let some = rest.get(..AT_ONCE).unwrap_or(rest);
            match to.write(some) {
                Ok(n @ 1..) => rest = &rest[n..],
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                _ => return,
            }
            if cfg!(target_os = "hurd") {
                thread::sleep(Duration::from_millis(1));
            }
        }
    }
}

fn nonzero(n: u16) -> NonZeroU16 {
    NonZeroU16::new(n.max(1)).unwrap_or(NonZeroU16::MIN)
}

/// Held while a shell is found and started in a terminal of its own, so that it
/// is one at a time. Two of the C library's functions behind that answer in
/// memory every thread shares. Where `SHELL` is not set, as in a container, one
/// looks it up in the password file, and on Alpine two at once crashed. On
/// FreeBSD the other names the new terminal, and two at once got the same one.
/// tiny starts shells from one thread; its tests do from many.
static STARTING: Mutex<()> = Mutex::new(());

impl Shell {
    /// Start a shell in `folder`, `rows` by `cols`.
    pub fn start(folder: &Path, rows: u16, cols: u16) -> Result<Self> {
        let (rows, cols) = (rows.max(2), cols.max(10));
        #[cfg(windows)]
        anyhow::ensure!(
            crate::pty::exists(),
            "the terminal needs Windows from October 2018 or newer"
        );
        let starting = STARTING.lock();
        let shell = your_shell();
        let mut command = Command::new(&shell);
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            // A dash before its name is how a shell is told that it is the
            // first one, and has everything to set up. Redox looks for the
            // program by that name.
            if !cfg!(target_os = "redox") {
                let name = shell.file_name().unwrap_or(shell.as_os_str());
                command.arg0(format!("-{}", name.to_string_lossy()));
            }
            command.env("SHELL", &shell);
        }
        // At home, if somebody has just deleted the folder.
        if folder.is_dir() {
            command.current_dir(folder);
        } else if let Some(home) = config::home_dir() {
            command.current_dir(home);
        }
        for var in OTHER_TERMINALS {
            command.env_remove(var);
        }
        command.env("TERM", "xterm-256color");
        command.env("COLORTERM", "truecolor");
        let pty = Pty::start(command, rows, cols).context("could not start a shell")?;
        drop(starting);
        let (written, typed) = (Arc::default(), Arc::default());
        let (from, into) = (pty.reader()?, Arc::downgrade(&written));
        let reader = thread::spawn(move || read(from, &into));
        let (keys, to) = (Arc::downgrade(&typed), pty.writer()?);
        let typist = thread::spawn(move || hand_over(&keys, to));
        Ok(Self {
            pty,
            written,
            reader,
            taking: Vec::new(),
            taken: 0,
            before: [0; 2],
            typed,
            typist,
            parser: vt100::Parser::new_with_callbacks(
                nonzero(rows),
                nonzero(cols),
                SCROLLBACK,
                Answers::default(),
            ),
            size: (rows, cols),
            untold: false,
            heard: 0,
            behind: false,
            done: false,
        })
    }

    /// Take in what the shell has written since last asked, as much of it as
    /// there is time for, and notice it exiting. Returns whether there is
    /// anything new to draw. A program that wants to know its colors is told
    /// of the `shades`.
    pub fn poll(&mut self, shades: Shades) -> bool {
        self.parser.callbacks_mut().shades = shades;
        let over = self.reader.is_finished();
        let began = Instant::now();
        let mut read = 0;
        self.behind = true;
        while began.elapsed() < TURN {
            if self.taken == self.taking.len() {
                // The thread goes on in the one that is empty now.
                self.taking.clear();
                self.taken = 0;
                std::mem::swap(&mut self.taking, &mut *lock(&self.written));
                self.reader.thread().unpark();
                if self.taking.is_empty() {
                    if read < A_LOT {
                        self.behind = false;
                        break;
                    }
                    // Who prints that much has more in a moment.
                    thread::sleep(Duration::from_millis(1));
                    continue;
                }
            }
            let rest = &self.taking[self.taken..];
            let piece = &rest[..rest.len().min(4096)];
            show(&mut self.parser, &mut self.before, piece);
            self.taken += piece.len();
            read += piece.len();
        }
        self.heard = self.heard.saturating_add(read);
        self.tell_size();
        let mut news = read > 0;
        if over && !news && !self.done {
            self.done = true;
            news = true;
        }
        let replies = std::mem::take(&mut self.parser.callbacks_mut().replies);
        if !replies.is_empty() && lock(&self.typed).len() < UNREAD {
            self.write(&replies);
        }
        // A ConPTY keeps its end open after the shell has gone, so the reader
        // never sees an end there: the shell itself is asked.
        if !self.done && matches!(self.pty.ended(), Ok(Some(_))) {
            self.done = true;
            news = true;
        }
        news
    }

    /// Send a key to the shell. Back at the bottom, too, if the wheel had
    /// scrolled up: typing is about now.
    pub fn key(&mut self, key: KeyEvent) {
        let screen = self.parser.screen();
        let bytes = bytes_for(key, screen.application_cursor());
        if !bytes.is_empty() {
            self.parser.screen_mut().set_scrollback(0);
            self.write(&bytes);
        }
    }

    /// Hand the program in the terminal a mouse event at `column` and `row`
    /// of its screen, counted from 0, when it asked for the mouse, spelled
    /// the way it asked. Returns whether it asked: one that did not gets
    /// nothing, and the wheel scrolls back through it instead.
    pub fn mouse(
        &mut self,
        kind: MouseEventKind,
        column: u16,
        row: u16,
        mods: KeyModifiers,
    ) -> bool {
        let screen = self.parser.screen();
        let (mode, encoding) = (
            screen.mouse_protocol_mode(),
            screen.mouse_protocol_encoding(),
        );
        if mode == vt100::MouseProtocolMode::None {
            return false;
        }
        if let Some(bytes) = mouse_bytes(mode, encoding, kind, column, row, mods) {
            self.write(&bytes);
        }
        true
    }

    /// Send pasted text, bracketed when the program reading it asked for
    /// that, so it knows a paste from typing.
    pub fn paste(&mut self, text: &str) {
        let mut bytes = Vec::new();
        let bracketed = self.parser.screen().bracketed_paste();
        if bracketed {
            bytes.extend_from_slice(b"\x1b[200~");
        }
        // A terminal sends a line break as Enter, which is a carriage return.
        bytes.extend_from_slice(text.replace("\r\n", "\r").replace('\n', "\r").as_bytes());
        if bracketed {
            bytes.extend_from_slice(b"\x1b[201~");
        }
        self.parser.screen_mut().set_scrollback(0);
        self.write(&bytes);
    }

    fn write(&mut self, bytes: &[u8]) {
        lock(&self.typed).extend_from_slice(bytes);
        self.typist.thread().unpark();
    }

    /// Make the terminal `rows` by `cols`, when that is not what it is.
    pub fn resize(&mut self, rows: u16, cols: u16) {
        let (rows, cols) = (rows.max(2), cols.max(10));
        if self.size == (rows, cols) {
            return;
        }
        self.size = (rows, cols);
        self.parser
            .screen_mut()
            .set_size(nonzero(rows), nonzero(cols));
        self.untold = true;
        self.tell_size();
    }

    /// Whether the shell has been let into its terminal. A ConPTY asks where the cursor
    /// is before it does that, and says nothing else until it is told.
    fn let_in(&self) -> bool {
        cfg!(unix) || self.heard > b"\x1b[6n".len()
    }

    /// Tell the pseudo-terminal of a new size, once there is somebody to hear it. A
    /// ConPTY from before Windows 11 can forget the size it is told until then. The
    /// shell went on drawing for the one it was started with, and left a letter on a
    /// row of its own wherever it broke a line.
    fn tell_size(&mut self) {
        if self.let_in() && std::mem::take(&mut self.untold) {
            let _ = self.pty.resize(self.size.0, self.size.1);
        }
    }

    /// Scroll back through what has gone off the top, or forward again.
    pub fn scroll(&mut self, up: bool, lines: usize) {
        let screen = self.parser.screen_mut();
        let now = screen.scrollback();
        screen.set_scrollback(if up {
            now + lines
        } else {
            now.saturating_sub(lines)
        });
    }

    pub fn screen(&self) -> &vt100::Screen {
        self.parser.screen()
    }

    /// The title the shell set, if it set one.
    pub fn title(&self) -> Option<&str> {
        self.parser.callbacks().title.as_deref()
    }
}

impl Drop for Shell {
    /// The shell goes with its pane, and with tiny.
    fn drop(&mut self) {
        // Both threads end once what they work on is gone. The one that reads has
        // to hear of it before anything here waits for the terminal to be over.
        self.written = Arc::default();
        self.reader.thread().unpark();
        self.typed = Arc::default();
        self.typist.thread().unpark();
        // It would go on waiting for that, and never end.
        if !self.let_in() {
            let _ = self
                .pty
                .writer()
                .and_then(|mut to| to.write_all(b"\x1b[1;1R"));
        }
        let _ = self.pty.kill();
    }
}

/// The shell to run: the one `SHELL` names, or the password file has for you, or
/// the one there always is.
#[cfg(unix)]
fn your_shell() -> PathBuf {
    let runs = |shell: &PathBuf| {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(shell).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    let named = std::env::var_os("SHELL").map(PathBuf::from);
    named
        .filter(runs)
        .or_else(|| shell_on_file().filter(runs))
        .unwrap_or_else(|| "/bin/sh".into())
}

/// What the password file says your shell is.
#[cfg(unix)]
fn shell_on_file() -> Option<PathBuf> {
    use std::ffi::{CStr, OsStr};
    use std::os::unix::ffi::OsStrExt;
    // SAFETY: the C library's own functions. What they point at is theirs to
    // change with the next question, which is only asked with `STARTING` held,
    // and is copied before that.
    unsafe {
        let entry = libc::getpwuid(libc::getuid());
        if entry.is_null() || (*entry).pw_shell.is_null() {
            return None;
        }
        let shell = CStr::from_ptr((*entry).pw_shell);
        Some(OsStr::from_bytes(shell.to_bytes()).into())
    }
}

/// The shell to run: PowerShell when there is one, and the system's if not.
#[cfg(windows)]
fn your_shell() -> PathBuf {
    ["pwsh.exe", "powershell.exe"]
        .into_iter()
        .find_map(on_path)
        .or_else(|| std::env::var_os("ComSpec").map(PathBuf::from))
        .unwrap_or_else(|| "cmd.exe".into())
}

/// Where the program called `name` is on the PATH, in a folder it names in full.
/// One that it does not, an empty one above all, is in the folder tiny is run
/// in, where a program called `pwsh.exe` is not the shell.
#[cfg(windows)]
fn on_path(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .filter(|folder| folder.is_absolute())
        .map(|folder| folder.join(name))
        .find(|file| file.is_file())
}

/// The bytes a terminal sends for `key`: what the shell, and whatever runs
/// in it, expects to read. `app_cursor` is the arrows' other spelling, which
/// a full-screen program asks for.
pub fn bytes_for(key: KeyEvent, app_cursor: bool) -> Vec<u8> {
    let mods = key.modifiers;
    let ctrl = mods.contains(KeyModifiers::CONTROL);
    let alt = mods.contains(KeyModifiers::ALT);
    let shift = mods.contains(KeyModifiers::SHIFT);
    // The number xterm adds to a key's spelling for its modifiers.
    let m = 1 + u8::from(shift) + 2 * u8::from(alt) + 4 * u8::from(ctrl);
    let mut out = Vec::new();
    let csi = |end: &str| -> Vec<u8> {
        if m > 1 {
            format!("\x1b[1;{m}{end}").into_bytes()
        } else if app_cursor && "ABCDHF".contains(end) {
            format!("\x1bO{end}").into_bytes()
        } else {
            format!("\x1b[{end}").into_bytes()
        }
    };
    let tilde = |n: u8| -> Vec<u8> {
        if m > 1 {
            format!("\x1b[{n};{m}~").into_bytes()
        } else {
            format!("\x1b[{n}~").into_bytes()
        }
    };
    match key.code {
        KeyCode::Char(c) => {
            if alt {
                out.push(0x1b);
            }
            if ctrl {
                match control(c) {
                    Some(b) => out.push(b),
                    None => out.extend_from_slice(c.to_string().as_bytes()),
                }
            } else {
                out.extend_from_slice(c.to_string().as_bytes());
            }
        }
        KeyCode::Enter => {
            if alt {
                out.push(0x1b);
            }
            out.push(b'\r');
        }
        KeyCode::Tab => out.push(b'\t'),
        KeyCode::BackTab => out.extend_from_slice(b"\x1b[Z"),
        KeyCode::Backspace => {
            if alt {
                out.push(0x1b);
            }
            out.push(if ctrl { 0x08 } else { 0x7f });
        }
        KeyCode::Esc => out.push(0x1b),
        KeyCode::Up => out = csi("A"),
        KeyCode::Down => out = csi("B"),
        KeyCode::Right => out = csi("C"),
        KeyCode::Left => out = csi("D"),
        KeyCode::Home => out = csi("H"),
        KeyCode::End => out = csi("F"),
        KeyCode::Insert => out = tilde(2),
        KeyCode::Delete => out = tilde(3),
        KeyCode::PageUp => out = tilde(5),
        KeyCode::PageDown => out = tilde(6),
        KeyCode::F(n @ 1..=4) => {
            let end = ["P", "Q", "R", "S"][usize::from(n - 1)];
            out = if m > 1 {
                format!("\x1b[1;{m}{end}").into_bytes()
            } else {
                format!("\x1bO{end}").into_bytes()
            };
        }
        KeyCode::F(n @ 5..=12) => {
            let code = [15, 17, 18, 19, 20, 21, 23, 24][usize::from(n - 5)];
            out = tilde(code);
        }
        _ => {}
    }
    out
}

/// What a terminal sends for a mouse event, in the `mode` and `encoding`
/// the program reading it asked for, or nothing when the mode does not
/// report that kind of event.
fn mouse_bytes(
    mode: vt100::MouseProtocolMode,
    encoding: vt100::MouseProtocolEncoding,
    kind: MouseEventKind,
    column: u16,
    row: u16,
    mods: KeyModifiers,
) -> Option<Vec<u8>> {
    use vt100::{MouseProtocolEncoding, MouseProtocolMode};
    let button = |b: MouseButton| match b {
        MouseButton::Left => 0u8,
        MouseButton::Middle => 1,
        MouseButton::Right => 2,
    };
    // Which button (a motion is 32 more), and whether it went down.
    let (code, down) = match kind {
        MouseEventKind::Down(b) if mode != MouseProtocolMode::None => (button(b), true),
        MouseEventKind::Up(b) if mode != MouseProtocolMode::Press => (button(b), false),
        MouseEventKind::Drag(b)
            if matches!(
                mode,
                MouseProtocolMode::ButtonMotion | MouseProtocolMode::AnyMotion
            ) =>
        {
            (button(b) + 32, true)
        }
        MouseEventKind::Moved if mode == MouseProtocolMode::AnyMotion => (35, true),
        MouseEventKind::ScrollUp => (64, true),
        MouseEventKind::ScrollDown => (65, true),
        _ => return None,
    };
    let code =
        code + if mods.contains(KeyModifiers::SHIFT) {
            4
        } else {
            0
        } + if mods.contains(KeyModifiers::ALT) {
            8
        } else {
            0
        } + if mods.contains(KeyModifiers::CONTROL) {
            16
        } else {
            0
        };
    let (x, y) = (u32::from(column) + 1, u32::from(row) + 1);
    if encoding == MouseProtocolEncoding::Sgr {
        let end = if down { 'M' } else { 'm' };
        return Some(format!("\x1b[<{code};{x};{y}{end}").into_bytes());
    }
    // The older spellings have no release of a button by name: a release
    // is button 3.
    let code = if down { code } else { (code & !3) | 3 };
    let mut out = b"\x1b[M".to_vec();
    for n in [u32::from(code) + 32, x + 32, y + 32] {
        if encoding == MouseProtocolEncoding::Utf8 {
            let c = char::from_u32(n).unwrap_or(' ');
            out.extend_from_slice(c.to_string().as_bytes());
        } else {
            out.push(n.min(255) as u8);
        }
    }
    Some(out)
}

/// The control character Ctrl and `c` make, when it makes one.
fn control(c: char) -> Option<u8> {
    match c {
        'a'..='z' => Some(c as u8 - b'a' + 1),
        'A'..='Z' => Some(c as u8 - b'A' + 1),
        ' ' | '@' | '2' => Some(0),
        '[' | '3' => Some(0x1b),
        '\\' | '4' => Some(0x1c),
        ']' | '5' => Some(0x1d),
        '^' | '6' => Some(0x1e),
        '_' | '7' | '/' => Some(0x1f),
        '?' | '8' => Some(0x7f),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, modifiers)
    }

    #[test]
    fn keys_are_spelled_as_a_terminal_spells_them() {
        let none = KeyModifiers::NONE;
        let ctrl = KeyModifiers::CONTROL;
        let alt = KeyModifiers::ALT;
        for (k, want) in [
            (key(KeyCode::Char('a'), none), &b"a"[..]),
            (key(KeyCode::Char('é'), none), "é".as_bytes()),
            (key(KeyCode::Char('c'), ctrl), b"\x03"),
            (key(KeyCode::Char('b'), alt), b"\x1bb"),
            (key(KeyCode::Enter, none), b"\r"),
            (key(KeyCode::Backspace, none), b"\x7f"),
            (key(KeyCode::Up, none), b"\x1b[A"),
            (key(KeyCode::Left, ctrl), b"\x1b[1;5D"),
            (key(KeyCode::Delete, none), b"\x1b[3~"),
            (key(KeyCode::PageUp, ctrl), b"\x1b[5;5~"),
            (key(KeyCode::F(1), none), b"\x1bOP"),
            (key(KeyCode::F(5), none), b"\x1b[15~"),
            (key(KeyCode::BackTab, KeyModifiers::SHIFT), b"\x1b[Z"),
        ] {
            assert_eq!(bytes_for(k, false), want, "{k:?}");
        }
        assert_eq!(
            bytes_for(key(KeyCode::Up, none), true),
            b"\x1bOA",
            "what a full-screen program asks for"
        );
    }

    /// Without `stty` a program cannot say that it wants what is typed as it comes,
    /// and what is longer than a line is dropped before anybody has to wait.
    #[cfg(all(unix, not(target_os = "redox")))]
    #[test]
    fn a_paste_that_nobody_reads_goes_with_the_pane() {
        let mut program = Command::new("sh");
        program.args(["-c", "stty raw; echo deaf; sleep 100"]);
        let starting = STARTING.lock();
        let mut pty = Pty::start(program, 24, 80).unwrap();
        drop(starting);
        let (mut from, mut said) = (pty.reader().unwrap(), Vec::new());
        while !said.windows(4).any(|some| some == b"deaf") {
            let mut some = [0; 64];
            let n = from.read(&mut some).unwrap();
            said.extend_from_slice(&some[..n]);
        }
        let typed = Arc::new(Mutex::new(vec![b'x'; 1_000_000]));
        let (keys, to) = (Arc::downgrade(&typed), pty.writer().unwrap());
        let typist = thread::spawn(move || hand_over(&keys, to));
        while !lock(&typed).is_empty() {
            thread::sleep(Duration::from_millis(1));
        }
        drop(typed);
        pty.kill().unwrap();
        let since = Instant::now();
        while !typist.is_finished() {
            assert!(since.elapsed() < Duration::from_secs(10), "still at it");
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[cfg(windows)]
    #[test]
    fn the_shell_is_started_from_a_folder_on_the_path() {
        let shell = on_path("powershell.exe").expect("every Windows has it");
        assert!(shell.is_absolute(), "{shell:?}");
        assert_eq!(on_path("no-shell-is-called-this.exe"), None);
    }

    #[test]
    fn the_mouse_is_spelled_the_way_the_program_asked() {
        use vt100::{MouseProtocolEncoding as E, MouseProtocolMode as M};
        let none = KeyModifiers::NONE;
        let left = MouseButton::Left;
        let spell = |m, e, kind| mouse_bytes(m, e, kind, 4, 2, none);
        assert_eq!(
            spell(M::PressRelease, E::Sgr, MouseEventKind::Down(left)).unwrap(),
            b"\x1b[<0;5;3M"
        );
        assert_eq!(
            spell(M::PressRelease, E::Sgr, MouseEventKind::Up(left)).unwrap(),
            b"\x1b[<0;5;3m"
        );
        assert_eq!(
            spell(M::Press, E::Default, MouseEventKind::Down(left)).unwrap(),
            b"\x1b[M\x20\x25\x23"
        );
        assert_eq!(
            spell(M::PressRelease, E::Default, MouseEventKind::Up(left)).unwrap(),
            b"\x1b[M\x23\x25\x23",
            "a release is button 3"
        );
        assert_eq!(
            spell(M::Press, E::Sgr, MouseEventKind::ScrollDown).unwrap(),
            b"\x1b[<65;5;3M"
        );
        assert_eq!(spell(M::Press, E::Sgr, MouseEventKind::Up(left)), None);
        assert_eq!(
            spell(M::PressRelease, E::Sgr, MouseEventKind::Drag(left)),
            None
        );
        assert_eq!(
            spell(M::ButtonMotion, E::Sgr, MouseEventKind::Drag(left)).unwrap(),
            b"\x1b[<32;5;3M"
        );
    }

    #[test]
    fn an_emoji_at_the_edge_of_the_last_line_is_no_trouble() {
        let drawn = |text: &str, at_once: bool| {
            let mut parser =
                vt100::Parser::new_with_callbacks(nonzero(3), nonzero(10), 9, Answers::default());
            let mut before = [0; 2];
            for piece in text.as_bytes().chunks(if at_once { text.len() } else { 1 }) {
                show(&mut parser, &mut before, piece);
            }
            let rows: Vec<String> = parser.screen().rows(0, 10).collect();
            rows
        };
        for at_once in [true, false] {
            // Over the half of it that was left behind on the line above.
            let text = "\x1b[3;1H123456789\u{26a0}\u{fe0f}\x1b[2;10Hx\x1b[1;10Hy\x1b[3;10Hz";
            assert_eq!(
                drawn(text, at_once),
                ["         y", "         x", "123456789z"]
            );
            let text = "\x1b[3;1H123456789\u{26a0}\u{fe0f}";
            assert_eq!(drawn(text, at_once)[2], "123456789\u{26a0}\u{fe0e}");
            // Anywhere else it is an emoji, and one that is wide already stays it.
            for text in ["12345678\u{26a0}\u{fe0f}", "12345678\u{26a1}\u{fe0f}"] {
                assert_eq!(drawn(text, at_once)[0], text);
            }
        }
    }

    #[test]
    fn questions_a_program_waits_on_are_answered() {
        let mut parser =
            vt100::Parser::new_with_callbacks(nonzero(10), nonzero(40), 0, Answers::default());
        parser.process(b"abc\x1b[6n\x1b[c\x1b]2;~/notes\x07");
        let answers = parser.callbacks();
        assert_eq!(answers.replies, b"\x1b[1;4R\x1b[?62;22c");
        assert_eq!(answers.title.as_deref(), Some("~/notes"));
    }

    #[test]
    fn a_program_that_asks_what_is_behind_it_gets_what_is_behind_tiny() {
        let mut parser =
            vt100::Parser::new_with_callbacks(nonzero(10), nonzero(40), 0, Answers::default());
        parser.process(b"\x1b]11;?\x07");
        assert!(parser.callbacks().replies.is_empty(), "nobody knows");
        parser.callbacks_mut().shades = Shades {
            background: Some(Rgb(253, 246, 227)),
            dark_gray: Some(Rgb(0, 43, 54)),
            ..Shades::default()
        };
        parser.process(b"\x1b]4;8;?\x07\x1b]4;1;?\x07");
        let gray = std::mem::take(&mut parser.callbacks_mut().replies);
        assert_eq!(gray, b"\x1b]4;8;rgb:0000/2b2b/3636\x07");
        parser.process(b"\x1b]11;?\x07\x1b]10;?\x07");
        let said = String::from_utf8(parser.callbacks().replies.clone()).unwrap();
        assert_eq!(said, "\x1b]11;rgb:fdfd/f6f6/e3e3\x07");
        let color = said.trim_start_matches("\x1b]11;").trim_end_matches('\x07');
        assert_eq!(Rgb::said(color), Some(Rgb(253, 246, 227)));
    }
}
