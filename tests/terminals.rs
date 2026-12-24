//! tiny in a terminal, as near to a real one as a test can get.
//!
//! The rest of the suite draws into ratatui's test backend, which shows what
//! tiny means to put on the screen. These run the binary itself in a
//! pseudo-terminal and read what comes back through a terminal emulator, so
//! they show the rest: that it starts, takes the screen, reads keys spelled
//! the ways terminals spell them, draws at whatever size it is given, follows
//! the window when it changes, and leaves the terminal as it found it.
//!
//! The pseudo-terminal is tiny's own, the one the shell in its pane runs in. On
//! Windows that is a ConPTY, the one Windows Terminal and VS Code are built on,
//! which turns the bytes typed here into the key events a console program reads.
//!
//! # What varies, and why that is enough
//!
//! The terminals people use need a desktop to run, and CI has none. But what
//! tells one terminal from another, to a program, is small: the name it puts
//! in `TERM`, the size of the window, how it spells each key, and the few
//! things an old one or a console does without, which are a [`Kind`]. Those
//! are what change from test to test below. tmux and GNU screen, which are
//! terminals themselves and need no desktop, are run in the CI workflow, on
//! every system it runs but Windows.

use std::io::{Read, Write};
use std::num::NonZeroU16;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[allow(dead_code, unused_imports)]
#[path = "../src/pty/mod.rs"]
mod pty;

use pty::Pty;

/// How long anything may take to appear. Generous on purpose: a debug build
/// on a busy CI machine starts slowly, and a wait that ends early costs
/// nothing.
const PATIENCE: Duration = Duration::from_secs(30);

/// What a terminal does and does not do, of the things they differ in.
#[derive(Clone, Copy)]
struct Kind {
    /// It reads UTF-8. One that does not takes each byte for a character.
    utf8: bool,
    /// It keeps a second screen for programs, and the shell's under it.
    second_screen: bool,
    /// It answers what it is asked.
    answers: bool,
    /// What it says is behind the text, if it knows that question. An older one
    /// does not, and answers the ones after it.
    background: &'static str,
    /// And what it says its dark gray is.
    dark_gray: &'static str,
    /// Which GNU screen it is, if it is one, 4.9 as 40900. It has the colors of the
    /// terminal around it, and those are what `background` and `dark_gray` are.
    screen: u32,
    /// Whether it says that its colors have changed as soon as somebody wants to
    /// know when they do, as tmux does the first time.
    tells: bool,
    /// The system knows how big it is, as it does of a window and does not of
    /// whatever is at the other end of a serial line.
    known_size: bool,
}

impl Kind {
    /// What it says to what `asked` has in it about its colors and about what it
    /// is itself, which every one of them can say.
    fn answers_to(&self, asked: &[u8]) -> String {
        let mut answers = String::new();
        if find(asked, b"\x1b]11;?").is_some() && !self.background.is_empty() {
            answers += &format!("\x1b]11;{}\x07", self.background);
        }
        if find(asked, b"\x1b]4;8;?").is_some() && !self.dark_gray.is_empty() {
            answers += &format!("\x1b]4;8;{}\x07", self.dark_gray);
        }
        if find(asked, b"\x1b[5n").is_some() {
            answers += "\x1b[0n";
        }
        if find(asked, b"\x1b[c").is_some() {
            answers += "\x1b[?62;22c";
        }
        answers
    }
}

fn find(bytes: &[u8], what: &[u8]) -> Option<usize> {
    bytes.windows(what.len()).position(|w| w == what)
}

/// Take what GNU screen hands to the terminal around it out of what it is `said`:
/// what is wrapped up for that one, and since 4.7 what is asked of its background.
/// About any other color it knows nothing.
fn handed_on(said: &mut Vec<u8>, version: u32) -> Vec<u8> {
    let mut on = Vec::new();
    if let (Some(from), Some(to)) = (find(said, b"\x1bP"), find(said, b"\x1b\\")) {
        on.extend(said.drain(from..to + 2));
    }
    for (question, since) in [
        (&b"\x1b]11;?\x07"[..], 40700),
        (b"\x1b]4;8;?\x07", u32::MAX),
    ] {
        if let Some(from) = find(said, question) {
            let question = said.drain(from..from + question.len());
            if version >= since {
                on.extend(question);
            }
        }
    }
    on
}

/// Any of the ones on a desktop.
const MODERN: Kind = Kind {
    utf8: true,
    second_screen: true,
    answers: true,
    background: "",
    dark_gray: "",
    screen: 0,
    tells: false,
    known_size: true,
};

/// Black on white, and one in the colors of the night.
#[cfg(unix)]
const LIGHT: Kind = Kind {
    background: "rgb:ffff/ffff/ffff",
    ..MODERN
};
#[cfg(unix)]
const DARK: Kind = Kind {
    background: "rgb:1e1e/1e1e/2e2e",
    dark_gray: "rgb:5858/5b5b/7070",
    ..MODERN
};

/// Solarized, whose dark gray is what is behind the text.
#[cfg(unix)]
const SOLARIZED: Kind = Kind {
    background: "rgb:0000/2b2b/3636",
    dark_gray: "rgb:0000/2b2b/3636",
    ..MODERN
};

/// The two that are a terminal in another.
#[cfg(unix)]
const TMUX: Kind = Kind {
    tells: true,
    ..DARK
};
#[cfg(unix)]
const SCREEN: Kind = Kind {
    screen: 40900,
    ..DARK
};
/// The one every Mac has, which is from 2006.
#[cfg(unix)]
const APPLES_SCREEN: Kind = Kind {
    screen: 40003,
    ..DARK
};

/// OpenBSD's console and NetBSD's, found to be so on the real ones.
#[cfg(unix)]
const WSCONS: Kind = Kind {
    utf8: false,
    second_screen: false,
    ..MODERN
};

/// DragonFly's, which does not answer either.
#[cfg(unix)]
const SYSCONS: Kind = Kind {
    answers: false,
    ..WSCONS
};

/// Sun's, which learned UTF-8 on illumos, and is taken to have only there.
#[cfg(unix)]
const SUN: Kind = Kind {
    utf8: cfg!(target_os = "illumos"),
    ..SYSCONS
};

/// A terminal that reads bytes, as far as [`vt100`] cannot play one: each byte
/// past ASCII is a character of its own, and the VT100's line drawing turns
/// letters into lines while it is on.
#[derive(Default)]
struct Bytes {
    /// The sequence being read, until it is whole.
    sequence: Vec<u8>,
    lines: bool,
}

impl Bytes {
    /// What such a terminal shows for `bytes`, as a terminal that reads UTF-8
    /// would have to be told it.
    fn shown(&mut self, bytes: &[u8]) -> Vec<u8> {
        let mut out = String::new();
        for &b in bytes {
            if b == 0x1b || !self.sequence.is_empty() {
                self.sequence.push(b);
                let whole = match self.sequence[..] {
                    [_] | [_, b'[' | b'('] => false,
                    [_, b'[', .., last] => (0x40..=0x7e).contains(&last),
                    _ => true,
                };
                if whole {
                    match self.sequence[..] {
                        [_, b'(', set] => self.lines = set == b'0',
                        _ => out.extend(self.sequence.iter().map(|&b| char::from(b))),
                    }
                    self.sequence.clear();
                }
                continue;
            }
            let line = "lqkxmjtuwvna"
                .chars()
                .zip("\u{250c}\u{2500}\u{2510}\u{2502}\u{2514}\u{2518}\u{251c}\u{2524}\u{252c}\u{2534}\u{253c}\u{2592}".chars())
                .find(|(letter, _)| self.lines && *letter == char::from(b));
            out.push(line.map_or(char::from(b), |(_, line)| line));
        }
        out.into_bytes()
    }
}

/// The next of what tiny writes, into `buf`: how much it is, and nothing once that is
/// over.
///
/// NetBSD looks after it has copied the bytes whether there is still a program at the
/// other side. If that has ended in the meantime it says there was an error, but the
/// last of what the program wrote is in `buf`, and nowhere else.
fn read(from: &mut impl Read, buf: &mut [u8]) -> Option<usize> {
    buf.fill(0);
    match from.read(buf) {
        Ok(n) => Some(n).filter(|&n| n > 0),
        Err(_) => buf.iter().rposition(|&b| b != 0).map(|last| last + 1),
    }
}

/// `bytes` without `cut`, wherever it is in them.
fn without(bytes: &[u8], cut: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut rest = bytes;
    while let Some(i) = rest.windows(cut.len()).position(|w| w == cut) {
        out.extend_from_slice(&rest[..i]);
        rest = &rest[i + cut.len()..];
    }
    out.extend_from_slice(rest);
    out
}

/// One tiny, running in a terminal of its own, on a small project of its own.
struct Tiny {
    pty: Pty,
    /// Shared with the reader, which answers what the program asks the
    /// terminal, as a terminal does.
    keys: Arc<Mutex<Box<dyn Write + Send>>>,
    screen: Arc<Mutex<vt100::Parser>>,
    /// Everything tiny wrote to it, as it wrote it.
    #[cfg(unix)]
    written: Arc<Mutex<Vec<u8>>>,
    reader: Option<JoinHandle<()>>,
    project: tempfile::TempDir,
    /// Where its config lives, so nobody's real one is read or written.
    _config: tempfile::TempDir,
}

/// Held while a terminal is opened and a program started in it, so that the
/// tests, which run side by side, do it one at a time. Two of the C library's
/// functions behind that answer in memory every thread shares: on Alpine two at
/// once crashed the lot, and on FreeBSD two tests got the same terminal.
static STARTING: Mutex<()> = Mutex::new(());

fn nz(n: u16) -> NonZeroU16 {
    NonZeroU16::new(n.max(1)).expect("at least one")
}

/// Everything a terminal says about itself, which tiny reads to decide
/// what to draw with: none of it is taken from the terminal running the
/// tests, or what tiny draws would depend on where they run. Nor is the
/// desktop, whose clipboard belongs to whoever is running them.
const TERMINAL_VARIABLES: &[&str] = &[
    "DISPLAY",
    "WAYLAND_DISPLAY",
    "TERM",
    "COLORTERM",
    "TERM_PROGRAM",
    "NO_COLOR",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "WT_SESSION",
    "TMUX",
    "STY",
    "KITTY_WINDOW_ID",
    "WEZTERM_PANE",
    "KONSOLE_VERSION",
    "VTE_VERSION",
    "ALACRITTY_WINDOW_ID",
    "GHOSTTY_RESOURCES_DIR",
    "TERMINOLOGY",
    "ZED_TERM",
    "TERMINAL_EMULATOR",
    "ConEmuANSI",
    "COLORFGBG",
];

impl Tiny {
    /// tiny in a modern terminal called `term`, `cols` wide and `rows` high:
    /// UTF-8, and on Windows, Windows Terminal rather than the bare console.
    fn start(term: &str, cols: u16, rows: u16) -> Self {
        let mut env = vec![("TERM", term), ("LANG", "en_US.UTF-8")];
        if cfg!(windows) {
            env.push(("WT_SESSION", "tests"));
        }
        Self::start_in(cols, rows, &env)
    }

    /// tiny in a terminal that says exactly `env` about itself.
    fn start_in(cols: u16, rows: u16, env: &[(&str, &str)]) -> Self {
        Self::start_through(&[], MODERN, cols, rows, env)
    }

    /// The same in a terminal of some other `kind`. Windows only has the one:
    /// its ConPTY is always between tiny and whatever is drawn on.
    #[cfg(unix)]
    fn start_on(kind: Kind, cols: u16, rows: u16, env: &[(&str, &str)]) -> Self {
        Self::start_through(&[], kind, cols, rows, env)
    }

    /// tiny started by `through` (a program and its arguments, to which
    /// tiny and its project are added) rather than by the terminal itself:
    /// a multiplexer, say, which is a terminal of its own in between.
    fn start_through(
        through: &[String],
        kind: Kind,
        cols: u16,
        rows: u16,
        env: &[(&str, &str)],
    ) -> Self {
        let project = tempfile::tempdir().unwrap();
        let p = project.path();
        std::fs::create_dir(p.join("src")).unwrap();
        std::fs::write(
            p.join("src/main.rs"),
            "fn main() {\n    println!(\"hi\");\n}\n",
        )
        .unwrap();
        std::fs::write(p.join("notes.md"), "# Notes\n\nfirst line\n").unwrap();
        std::fs::write(p.join("README.md"), "# Hello\n\nThe readme.\n").unwrap();
        std::fs::write(
            p.join("links.md"),
            "# Links\n\nSee [the notes](notes.md) first.\n",
        )
        .unwrap();

        // `XDG_CONFIG_HOME` comes first wherever tiny looks for its config,
        // Windows included. No update check: nothing here should touch the
        // network.
        let config = tempfile::tempdir().unwrap();
        std::fs::create_dir(config.path().join("tiny")).unwrap();
        std::fs::write(
            config.path().join("tiny/tiny.conf"),
            "update_check = false\n",
        )
        .unwrap();

        let tiny = env!("CARGO_BIN_EXE_tiny");
        let mut cmd = match through.split_first() {
            Some((program, args)) => {
                let mut cmd = Command::new(program);
                cmd.args(args);
                cmd.arg(tiny);
                cmd
            }
            None => Command::new(tiny),
        };
        cmd.arg(p);
        cmd.current_dir(p);
        cmd.env("XDG_CONFIG_HOME", config.path());
        for var in TERMINAL_VARIABLES {
            cmd.env_remove(var);
        }
        for (var, value) in env {
            cmd.env(var, value);
        }
        let (known_rows, known_cols) = if kind.known_size {
            (rows, cols)
        } else {
            (0, 0)
        };
        let starting = STARTING.lock();
        let pty = Pty::start(cmd, known_rows, known_cols).unwrap();
        drop(starting);

        let mut parser = vt100::Parser::new(nz(rows), nz(cols), 0);
        if !kind.second_screen {
            // What the shell had on the only one there is.
            parser.process("what was here before\r\n".repeat(rows.into()).as_bytes());
        }
        let screen = Arc::new(Mutex::new(parser));
        let writer: Box<dyn Write + Send> = Box::new(pty.writer().unwrap());
        let keys = Arc::new(Mutex::new(writer));
        let mut from_tiny = pty.reader().unwrap();
        let into = Arc::clone(&screen);
        let answer = Arc::clone(&keys);
        #[cfg(unix)]
        let written = Arc::new(Mutex::new(Vec::new()));
        #[cfg(unix)]
        let write_down = Arc::clone(&written);
        let reader = std::thread::spawn(move || {
            let mut buf = [0u8; 16 * 1024];
            let mut bytes = Bytes::default();
            let mut tells = kind.tells;
            while let Some(n) = read(&mut from_tiny, &mut buf) {
                #[cfg(unix)]
                write_down.lock().unwrap().extend_from_slice(&buf[..n]);
                let mut shown = buf[..n].to_vec();
                if !kind.utf8 {
                    shown = bytes.shown(&shown);
                }
                if !kind.second_screen {
                    shown = without(&without(&shown, b"\x1b[?1049h"), b"\x1b[?1049l");
                }
                let mut parser = into.lock().unwrap();
                parser.process(&shown);
                if !kind.answers {
                    continue;
                }
                let mut said = buf[..n].to_vec();
                let around = match kind.screen {
                    0 => Vec::new(),
                    version => handed_on(&mut said, version),
                };
                let asked = |what: &[u8]| find(&said, what).is_some();
                let mut reply = String::new();
                // Where the cursor is. Windows' ConPTY asks before it shows
                // anything at all, and waits for the answer.
                if asked(b"\x1b[6n") {
                    let (row, col) = parser.screen().cursor_position();
                    reply += &format!("\x1b[{};{}R", row + 1, col + 1);
                }
                if asked(b"\x1b[>c") && kind.screen > 0 {
                    reply += &format!("\x1b[>83;{};0c", kind.screen);
                }
                reply += &kind.answers_to(&said);
                let later = kind.answers_to(&around);
                if !later.is_empty() {
                    let answer = Arc::clone(&answer);
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_millis(100));
                        let _ = answer.lock().unwrap().write_all(later.as_bytes());
                    });
                }
                if asked(b"\x1b[?2031h") && std::mem::take(&mut tells) {
                    reply += "\x1b[?997;1n";
                }
                if !reply.is_empty() {
                    let mut keys = answer.lock().unwrap();
                    let _ = keys.write_all(reply.as_bytes());
                    let _ = keys.flush();
                }
            }
        });
        Self {
            pty,
            keys,
            screen,
            #[cfg(unix)]
            written,
            reader: Some(reader),
            project,
            _config: config,
        }
    }

    /// Type `bytes` the way a terminal would send them.
    fn send(&mut self, bytes: impl AsRef<[u8]>) {
        // A terminal of the Hurd throws away what nobody has read once that comes to
        // 8 KB.
        let hurd = cfg!(target_os = "hurd");
        for some in bytes.as_ref().chunks(if hurd { 4096 } else { usize::MAX }) {
            let mut keys = self.keys.lock().unwrap();
            keys.write_all(some).unwrap();
            keys.flush().unwrap();
            if some.len() == 4096 && hurd {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }

    /// The same a byte at a time, as some systems hand them over. Whether they
    /// came as soon after each other as they do there: a busy machine can keep
    /// a test waiting for longer than tiny waits for the rest of a key.
    #[cfg(unix)]
    fn send_in_pieces(&mut self, bytes: &str) -> bool {
        let mut together = true;
        let mut last = Instant::now();
        for byte in bytes.bytes() {
            self.send([byte]);
            together &= last.elapsed() < Duration::from_millis(15);
            last = Instant::now();
            std::thread::sleep(Duration::from_millis(1));
        }
        together
    }

    /// The screen as text, a line per row.
    fn text(&self) -> String {
        self.screen.lock().unwrap().screen().contents()
    }

    /// One row of the screen, every column of it.
    fn row(&self, n: u16) -> String {
        let parser = self.screen.lock().unwrap();
        let (_, cols) = parser.screen().size();
        parser
            .screen()
            .rows(0, cols.get())
            .nth(n as usize)
            .unwrap_or_default()
    }

    /// Wait for the screen to satisfy `ok`, and say what it showed if it
    /// never does.
    fn wait_until(&self, what: &str, ok: impl Fn(&Self) -> bool) {
        let start = Instant::now();
        while !ok(self) {
            if start.elapsed() > PATIENCE {
                panic!("never saw {what} on:\n{}", self.text());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn wait_for(&self, text: &str) {
        self.wait_until(&format!("{text:?}"), |t| t.text().contains(text));
    }

    /// Whether the screen comes to show `text` within `limit`, for what is
    /// worth knowing but not worth failing over.
    fn shows_within(&self, text: &str, limit: Duration) -> bool {
        let start = Instant::now();
        while start.elapsed() < limit {
            if self.text().contains(text) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }

    /// Where `text` first is on the screen: its column and row, from 0.
    fn find(&self, text: &str) -> Option<(u16, u16)> {
        let rows = self.screen.lock().unwrap().screen().size().0.get();
        (0..rows).find_map(|y| {
            let row = self.row(y);
            row.find(text).map(|i| (row[..i].chars().count() as u16, y))
        })
    }

    /// The mouse, as a terminal reports it once asked to: SGR, counted from
    /// 1. `button` 0 is the left; 32 more is a drag.
    fn mouse(&mut self, button: u8, (x, y): (u16, u16), down: bool) {
        let end = if down { 'M' } else { 'm' };
        self.send(format!("\x1b[<{button};{};{}{end}", x + 1, y + 1));
    }

    fn click(&mut self, at: (u16, u16)) {
        self.mouse(0, at, true);
        self.mouse(0, at, false);
    }

    /// What the pane beside the browser is titled: whatever the browser's
    /// cursor is on, since the pane follows it.
    fn on(&self) -> String {
        let top = self.row(0);
        // Corners in either set of characters tiny draws with.
        let Some((_, after)) = top
            .split_once("\u{2510}\u{250c} ")
            .or_else(|| top.split_once("++ "))
        else {
            return String::new();
        };
        after
            .split([' ', '\u{2500}'])
            .next()
            .unwrap_or("")
            .to_string()
    }

    /// Press a key and wait for the browser's cursor to land somewhere else.
    fn move_off(&mut self, key: &str) -> String {
        let from = self.on();
        self.send(key);
        self.wait_until(&format!("the cursor to leave {from}"), |t| {
            let now = t.on();
            !now.is_empty() && now != from
        });
        self.on()
    }

    /// The window changes size, as when someone drags its corner.
    fn resize(&mut self, cols: u16, rows: u16) {
        self.screen
            .lock()
            .unwrap()
            .screen_mut()
            .set_size(nz(rows), nz(cols));
        self.pty.resize(rows, cols).unwrap();
    }

    /// `Ctrl+Q`, then the terminal as tiny left it, once it has gone.
    fn quit(mut self) -> vt100::Screen {
        self.send("\x11");
        let start = Instant::now();
        let status = loop {
            if let Some(status) = self.pty.ended().unwrap() {
                break status;
            }
            if start.elapsed() > PATIENCE {
                let _ = self.pty.kill();
                panic!("tiny did not quit:\n{}", self.text());
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        assert!(status.success(), "tiny exited {status:?}:\n{}", self.text());
        // Everything it wrote on the way out, before reading the result. A
        // ConPTY keeps its end open until it is closed from this side, so on
        // Windows the reader is not waited for.
        if cfg!(unix)
            && let Some(reader) = self.reader.take()
        {
            let start = Instant::now();
            while !reader.is_finished() && start.elapsed() < PATIENCE {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        self.screen.lock().unwrap().screen().clone()
    }
}

/// The names terminals give themselves in `TERM`: the hardware ones and the
/// consoles, the multiplexers, and the programs on every desktop, with a few
/// nobody has heard of. tiny has to start under all of them.
const TERMS: &[&str] = &[
    "xterm-256color",
    "xterm",
    "xterm-color",
    "xterm-direct",
    "vt100",
    "vt220",
    "vt420",
    "ansi",
    "linux",
    "cons25",
    "wsvt25",
    "pccon",
    "sun-color",
    "screen",
    "screen-256color",
    "tmux-256color",
    "rxvt-unicode-256color",
    "putty",
    "st-256color",
    "konsole-256color",
    "eterm-color",
    "xterm-kitty",
    "xterm-ghostty",
    "alacritty",
    "wezterm",
    "foot",
    "dumb",
    "a-terminal-from-the-future",
];

#[test]
fn it_starts_and_hands_the_terminal_back_under_every_name() {
    // A ConPTY is one terminal whatever `TERM` says, so there it runs once.
    let terms = if cfg!(windows) { &TERMS[..1] } else { TERMS };
    for term in terms {
        let tiny = Tiny::start(term, 100, 30);
        tiny.wait_for("BROWSER");
        tiny.wait_for("README.md");
        let screen = tiny.quit();
        if cfg!(unix) {
            assert!(
                !screen.alternate_screen(),
                "{term}: the shell's screen is back"
            );
            assert!(!screen.hide_cursor(), "{term}: the cursor is shown again");
            assert_eq!(
                screen.mouse_protocol_mode(),
                vt100::MouseProtocolMode::None,
                "{term}: the mouse is the terminal's again"
            );
        }
    }
}

#[test]
fn it_fills_the_window_at_any_size_and_follows_it_when_it_changes() {
    for (cols, rows) in [(40, 12), (80, 24), (200, 60)] {
        let mut tiny = Tiny::start("xterm-256color", cols, rows);
        // Not a file name: at forty columns the browser shortens them.
        tiny.wait_for("BROWSER");
        let filled = |t: &Tiny, cols: u16| {
            let top = t.row(0);
            top.starts_with('\u{250c}')
                && top.ends_with('\u{2510}')
                && top.chars().count() == cols as usize
        };
        tiny.wait_until(&format!("a frame {cols} wide"), |t| filled(t, cols));
        // Wider and taller, then narrower than it started.
        for (wider, taller) in [(cols + 30, rows + 6), (cols - 10, rows - 2)] {
            tiny.resize(wider, taller);
            tiny.wait_until(&format!("a frame {wider} wide"), |t| filled(t, wider));
            tiny.wait_until("the status line on the last row", |t| {
                t.row(taller - 1).contains("KiB") || t.row(taller - 1).contains(" B")
            });
        }
        tiny.quit();
    }
}

#[test]
fn a_window_too_small_to_draw_in_is_survived() {
    let mut tiny = Tiny::start("xterm-256color", 8, 3);
    std::thread::sleep(Duration::from_millis(500));
    // Still answering: grown back, it draws. Not a file name, which the
    // browser of a window this wide shortens.
    tiny.resize(80, 24);
    tiny.wait_for("BROWSER");
    tiny.quit();
}

#[test]
fn the_arrows_work_however_the_terminal_spells_them() {
    let mut tiny = Tiny::start("xterm-256color", 100, 30);
    tiny.wait_for("README.md");
    let root = tiny.on();
    // CSI is what a terminal sends normally, SS3 what it sends once a
    // program has asked for the cursor keys' "application" mode.
    let first = tiny.move_off("\x1b[B");
    let second = tiny.move_off("\x1bOB");
    assert_ne!(first, second);
    assert_eq!(tiny.move_off("\x1bOA"), first);
    assert_eq!(tiny.move_off("\x1b[A"), root);
    tiny.quit();
}

#[cfg(unix)]
#[test]
fn a_key_that_arrives_a_byte_at_a_time_is_one_key() {
    // DragonFly hands them over like that, and so does a slow serial line. An
    // arrow was an Esc, which steps out of the browser, and two letters.
    for _ in 0..20 {
        let mut tiny = Tiny::start("xterm-256color", 100, 30);
        tiny.wait_for("README.md");
        let root = tiny.on();
        let mut together = true;
        for key in ["\x1b[B", "\x1bOB", "\x1b[1;1B", "\x1b[A"] {
            together &= tiny.send_in_pieces(key);
        }
        if !together {
            continue;
        }
        let mut other = Tiny::start("xterm-256color", 100, 30);
        other.wait_for("README.md");
        other.move_off("\x1b[B");
        let third = other.move_off("\x1b[B");
        assert_ne!(third, root);
        tiny.wait_until("the third row", |t| t.on() == third);
        assert!(!tiny.text().contains("arrows pick"), "{}", tiny.text());
        other.quit();
        tiny.quit();
        return;
    }
    eprintln!("this machine was never quick enough to tell");
}

#[test]
fn home_and_end_work_however_the_terminal_spells_them() {
    let mut tiny = Tiny::start("xterm-256color", 100, 30);
    tiny.wait_for("README.md");
    let root = tiny.on();
    // xterm's two spellings, the VT220's, and rxvt's. ConPTY reads the
    // common ones; the others only ever reach a program on Unix.
    let mut pairs = vec![
        ("\x1b[F", "\x1b[H"),
        ("\x1bOF", "\x1bOH"),
        ("\x1b[4~", "\x1b[1~"),
    ];
    if cfg!(unix) {
        pairs.push(("\x1b[8~", "\x1b[7~"));
    }
    let last = tiny.move_off(pairs[0].0);
    assert_eq!(tiny.move_off(pairs[0].1), root);
    for (end, home) in &pairs[1..] {
        assert_eq!(tiny.move_off(end), last, "end as {end:?}");
        assert_eq!(tiny.move_off(home), root, "home as {home:?}");
    }
    tiny.quit();
}

#[test]
fn typing_editing_and_saving_reach_the_file() {
    let mut tiny = Tiny::start("xterm-256color", 100, 30);
    tiny.wait_for("README.md");
    while tiny.on() != "notes.md" {
        tiny.move_off("\x1b[B");
    }
    tiny.send("\r");
    tiny.wait_for("EDIT");
    tiny.send("abcd");
    tiny.wait_for("abcd# Notes");
    // Backspace as nearly every terminal sends it, and as the ones that send
    // Ctrl+H do.
    tiny.send("\x7f");
    tiny.wait_for("abc# Notes");
    if cfg!(unix) {
        tiny.send("\x08");
        tiny.wait_for("ab# Notes");
        tiny.send("c");
    }
    // Tab at the start of the line indents it, and Shift+Tab, as a terminal
    // sends it, takes the indent off again.
    tiny.wait_for("abc# Notes");
    let at = tiny.find("abc# Notes").expect("on the screen");
    tiny.send("\x1b[H\t");
    tiny.wait_until("Tab to indent the line", |t| {
        t.find("abc# Notes")
            .is_some_and(|(x, y)| y == at.1 && x > at.0)
    });
    tiny.send("\x1b[Z");
    tiny.wait_until("Shift+Tab to take the indent off", |t| {
        t.find("abc# Notes") == Some(at)
    });
    tiny.send("\x13");
    tiny.wait_for("Saved");
    let saved = std::fs::read_to_string(tiny.project.path().join("notes.md")).unwrap();
    assert!(saved.starts_with("abc# Notes"), "{saved:?}");
    // Esc on its own, back to the browser: the pane says VIEW again.
    tiny.send("\x1b");
    tiny.wait_for("VIEW");
    tiny.quit();
}

/// tiny where no file can get longer than a few kilobytes, which is to it what a full
/// disk is: 4 of them, or 8 where the shell counts in larger blocks, as a Mac's does.
/// `None` if the system does not keep to that.
#[cfg(unix)]
fn start_without_room() -> Option<Tiny> {
    let limit = "trap '' XFSZ; ulimit -f 8;";
    let td = tempfile::tempdir().unwrap();
    let too_long = format!("{limit} dd if=/dev/zero of=long bs=1024 count=20");
    let _ = Command::new("sh")
        .args(["-c", &too_long])
        .current_dir(td.path())
        .output();
    if std::fs::metadata(td.path().join("long")).map_or(0, |m| m.len()) > 8192 {
        return None;
    }
    let through = ["sh".into(), "-c".into(), format!("{limit} \"$0\" \"$@\"")];
    let env = [("TERM", "xterm-256color"), ("LANG", "en_US.UTF-8")];
    Some(Tiny::start_through(&through, MODERN, 100, 30, &env))
}

#[cfg(unix)]
#[test]
fn a_file_there_is_no_room_for_stays_as_it_was() {
    let Some(mut tiny) = start_without_room() else {
        return;
    };
    let notes = tiny.project.path().join("notes.md");
    let before = std::fs::read_to_string(&notes).unwrap();
    tiny.wait_for("README.md");
    while tiny.on() != "notes.md" {
        tiny.move_off("\x1b[B");
    }
    tiny.send("\r");
    tiny.wait_for("EDIT");
    let lines = "some words on a line\r".repeat(500);
    tiny.send(format!("\x1b[200~{lines}\x1b[201~the end "));
    tiny.wait_for("the end # Notes");
    tiny.send("\x13");
    tiny.wait_for("Save failed");
    assert_eq!(std::fs::read_to_string(&notes).unwrap(), before);
    // It is still there to be saved, and that is still what is said once tiny has
    // looked at the file again.
    std::thread::sleep(Duration::from_millis(1200));
    let text = tiny.text();
    assert!(text.contains("Save failed"), "{text}");
    assert!(text.contains("the end # Notes"), "{text}");

    // The same for every file of a replace, of which there is no other copy. These are
    // longer already than any may get, so only their beginning can be written.
    let long = "a bird sat here\n".repeat(600);
    let files = ["one.md", "two.md"].map(|n| tiny.project.path().join(n));
    for file in &files {
        std::fs::write(file, &long).unwrap();
    }
    tiny.send("\x1b");
    tiny.wait_for("VIEW");
    for word in ["one_that_takes_more_room", "fish"] {
        tiny.send("/");
        tiny.send(format!("*replace bird with {word}\r"));
        tiny.wait_until("how many there are", |t| {
            t.text().contains("1200") && !t.text().contains("could not be")
        });
        tiny.send("y");
        tiny.wait_for("could not be written");
        for file in &files {
            assert_eq!(std::fs::read_to_string(file).unwrap(), long, "{word}");
        }
    }

    // And one that somebody has deleted does not come back as half of what it was.
    std::fs::remove_file(&notes).unwrap();
    tiny.wait_for("your unsaved copy is kept");
    tiny.send("/");
    tiny.send("*save\r");
    tiny.wait_for("1 failed");
    assert!(!notes.exists());
}

#[test]
fn what_the_terminal_pastes_goes_in_as_it_was() {
    let mut tiny = Tiny::start("xterm-256color", 100, 30);
    tiny.wait_for("README.md");
    while tiny.on() != "notes.md" {
        tiny.move_off("\x1b[B");
    }
    tiny.send("\r");
    tiny.wait_for("EDIT");
    // On Windows it is told by how quickly it comes, so tiny has to be done with that.
    for (key, at) in [("\x1b[C", "1:2"), ("\x1b[D", "1:1")] {
        tiny.send(key);
        tiny.wait_for(at);
    }
    // Between its marks, which Windows takes out, and with its lines ended the way most
    // terminals do it.
    let paste = |text: &str| format!("\x1b[200~{}\x1b[201~", text.replace('\n', "\r"));
    let code = "def f():\n    if it:\n\tpass\n\n# \u{e9} \u{1f600} end ";
    tiny.send(paste(code));
    tiny.wait_for("end # Notes");
    let lines = "        a line that is some way in\n".repeat(400);
    tiny.send(paste(&lines));
    tiny.wait_for("405");
    tiny.send("\x13");
    tiny.wait_for("Saved");
    let saved = std::fs::read_to_string(tiny.project.path().join("notes.md")).unwrap();
    assert!(
        saved.starts_with(&format!("{code}{lines}# Notes\n")),
        "{saved:?}"
    );
    tiny.quit();
}

/// The consoles mark nothing, and there it is only quicker than anybody types.
#[cfg(unix)]
#[test]
fn a_paste_on_a_console_goes_in_as_it_was() {
    let mut tiny = Tiny::start("linux", 100, 30);
    tiny.wait_for("README.md");
    while tiny.on() != "notes.md" {
        tiny.move_off("\x1b[B");
    }
    tiny.send("\r");
    tiny.wait_for("EDIT");
    // By hand, a line begins as far in as the one before it.
    for key in ["    ", "x", "\r", "y", "\r"] {
        tiny.send(key);
        std::thread::sleep(Duration::from_millis(50));
    }
    let lines = "    a line\r        and one in it\r\tand a tab\r".repeat(100);
    tiny.send(format!("{lines}and the end "));
    tiny.wait_for("and the end # Notes");
    tiny.send("\x13");
    tiny.wait_for("Saved");
    let saved = std::fs::read_to_string(tiny.project.path().join("notes.md")).unwrap();
    let typed = "    x\n    y\n    ";
    let all = format!("{typed}{}and the end # Notes\n", lines.replace('\r', "\n"));
    assert!(saved.starts_with(&all), "{saved:?}");
    tiny.quit();
}

#[cfg(unix)]
#[test]
fn a_long_paste_the_terminal_does_not_mark_as_one_arrives_whole() {
    // As from a console, or any old one: so many keys, all at once, and more
    // than are read in one go. The rest must not wait for another key.
    let mut tiny = Tiny::start("xterm-256color", 100, 30);
    tiny.wait_for("README.md");
    while tiny.on() != "notes.md" {
        tiny.move_off("\x1b[B");
    }
    tiny.send("\r");
    tiny.wait_for("EDIT");
    let lines = "some words on a line\r".repeat(200);
    tiny.send(format!("{lines}and the end "));
    tiny.wait_for("and the end # Notes");
    tiny.send("\x13");
    tiny.wait_for("Saved");
    let saved = std::fs::read_to_string(tiny.project.path().join("notes.md")).unwrap();
    assert_eq!(saved.matches("some words on a line\n").count(), 200);
    tiny.quit();
}

#[cfg(unix)]
#[test]
fn a_key_pressed_as_the_window_changes_size_is_not_lost() {
    for round in 0..10 {
        let mut tiny = Tiny::start("xterm-256color", 100, 30);
        tiny.wait_for("README.md");
        // Something to be busy with, so that the window's new size and the
        // key after it are both there when tiny looks again.
        tiny.send("\x1b[B");
        tiny.resize(80 + round, 24);
        tiny.quit();
    }
}

#[test]
fn a_click_puts_the_cursor_where_it_lands_and_a_drag_selects() {
    let mut tiny = Tiny::start("xterm-256color", 100, 30);
    tiny.wait_for("README.md");
    // A row of the browser, and a second click opens it.
    tiny.wait_until("the readme in the browser", |t| {
        t.find("README.md").is_some()
    });
    let readme = tiny.find("README.md").unwrap();
    tiny.click(readme);
    tiny.wait_until("the cursor on the readme", |t| t.on() == "README.md");
    tiny.click(readme);
    tiny.wait_for("EDIT");
    // Into the text: the cursor lands on the `r` of `readme`, line 3.
    let the = tiny.find("The readme").expect("the line on screen");
    tiny.click((the.0 + 4, the.1));
    tiny.wait_for("3:5");
    // And a drag from the `T` over `The readme` selects ten characters. The
    // line may have moved: with the cursor in it the paragraph is raw, and
    // the heading above it formatted, which is a row taller.
    let the = tiny.find("The readme").expect("the line on screen");
    tiny.mouse(0, the, true);
    tiny.mouse(32, (the.0 + 5, the.1), true);
    tiny.mouse(32, (the.0 + 10, the.1), true);
    tiny.mouse(0, (the.0 + 10, the.1), false);
    tiny.wait_for("10 selected");
    tiny.quit();
}

#[test]
fn the_wheel_scrolls_code_at_once_with_the_keyboard_in_the_browser() {
    let mut tiny = Tiny::start("xterm-256color", 100, 30);
    tiny.wait_for("README.md");
    let code: String = (1..=200).map(|n| format!("// line {n} here\n")).collect();
    std::fs::write(tiny.project.path().join("long.rs"), code).unwrap();
    tiny.wait_until("the code in the browser", |t| t.find("long.rs").is_some());
    let row = tiny.find("long.rs").unwrap();
    tiny.click(row);
    tiny.wait_for("// line 1 here");
    let top = tiny
        .find("// line 1 here")
        .expect("the first line on screen");
    let line = |n: usize| format!("// line {n} here");
    let shows = |t: &Tiny, n: usize| t.find(&line(n)) == Some(top);

    // SGR's wheel: 65 a notch down and 64 one up.
    let over = (top.0 + 4, top.1 + 10);
    for notch in 1..=3 {
        tiny.mouse(65, over, true);
        tiny.wait_until(&format!("notch {notch}"), |t| shows(t, 1 + notch));
    }
    tiny.mouse(64, over, true);
    tiny.wait_until("a notch back", |t| shows(t, 3));
    // A flick of it, all in a frame or two. The console between here and tiny on
    // Windows Server 2022 reads 256 bytes at a time, and loses what is cut in two
    // there. A notch is twelve of them.
    for _ in 0..19 {
        tiny.mouse(65, over, true);
    }
    tiny.wait_until("every notch of a flick", |t| shows(t, 22));
    assert!(tiny.text().contains("VIEW"), "the keyboard never moved");
    tiny.quit();
}

#[test]
fn a_click_on_a_link_opens_the_note_it_names() {
    let mut tiny = Tiny::start("xterm-256color", 100, 30);
    tiny.wait_for("README.md");
    // Read beside the browser, where the link is drawn as its text.
    while tiny.on() != "links.md" {
        tiny.move_off("\x1b[B");
    }
    tiny.wait_for("See the notes first.");
    let link = tiny.find("the notes").expect("the link on screen");
    tiny.click((link.0 + 2, link.1));
    tiny.wait_until("the notes to open", |t| t.on() == "notes.md");
    tiny.wait_for("first line");
    tiny.quit();
}

#[test]
fn esc_steps_out_to_pick_a_part_and_never_quits() {
    let mut tiny = Tiny::start("xterm-256color", 100, 30);
    tiny.wait_for("README.md");
    while tiny.on() != "README.md" {
        tiny.move_off("\x1b[B");
    }
    // Out of the browser, to pick: the keys for that show, and a second Esc
    // is no exit. Nothing comes of it, so there is nothing to wait for but
    // the time a terminal needs to tell an Esc from the start of an arrow.
    tiny.send("\x1b");
    tiny.wait_for("arrows pick");
    tiny.send("\x1b");
    std::thread::sleep(Duration::from_millis(500));
    // Right picks the pane beside, and Enter goes into the file there.
    tiny.send("\x1b[C");
    tiny.wait_until("the pane picked", |t| t.text().contains("VIEW"));
    tiny.send("\r");
    tiny.wait_for("EDIT");
    tiny.quit();
}

#[test]
fn outside_a_repository_the_git_window_says_so() {
    let mut tiny = Tiny::start("xterm-256color", 100, 30);
    tiny.wait_for("README.md");
    tiny.send("\x07");
    tiny.wait_for("no git repository");
    tiny.send("\x1b");
    tiny.wait_until("the git window to close", |t| {
        !t.text().contains("SOURCE CONTROL")
    });
    tiny.quit();
}

/// Among the keys on the bottom line while the shell has the keyboard, and at
/// no other time.
const IN_THE_SHELL: &str = "exit closes it";

#[test]
fn the_terminal_runs_a_shell_in_the_project() {
    let mut tiny = Tiny::start("xterm-256color", 100, 30);
    tiny.wait_for("README.md");
    tiny.send("\x0f");
    tiny.wait_for(IN_THE_SHELL);
    // A word the shell has to put together, so what shows is its answer and
    // not only what was typed: every shell tiny starts joins quotes the same.
    tiny.send("echo ti\"\"ny\"\"shell\r");
    tiny.wait_for("tinyshell");
    // Ctrl+O hands the keyboard back, and the shell stays.
    out_of_the_shell(&mut tiny);
    assert!(tiny.text().contains("tinyshell"), "{}", tiny.text());
    tiny.send("\x0f");
    tiny.wait_for(IN_THE_SHELL);
    tiny.send("exit\r");
    tiny.wait_for("The shell exited");
    tiny.quit();
}

#[test]
fn quitting_with_the_shell_still_running_takes_it_along() {
    let mut tiny = Tiny::start("xterm-256color", 100, 30);
    tiny.wait_for("README.md");
    tiny.send("\x0f");
    tiny.wait_for(IN_THE_SHELL);
    out_of_the_shell(&mut tiny);
    // Ctrl+Q, and tiny has to be gone, shell and all, within the patience.
    tiny.quit();
}

#[test]
fn quitting_as_the_shell_starts_takes_it_along() {
    let mut tiny = Tiny::start("xterm-256color", 100, 30);
    tiny.wait_for("README.md");
    // Into it and out again. By then a ConPTY has only just asked where the cursor is,
    // and waits to be told.
    tiny.send("\x0f\x0f");
    tiny.quit();
}

/// Starts a program with Ctrl+C turned off, as `start /b` does. Not a test, but what
/// this program does in [`in_a_shell`] when it is given that program and a folder.
#[cfg(windows)]
#[test]
fn starts_without_ctrl_c() {
    use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;

    let args: Vec<_> = std::env::args_os().collect();
    let [.., this, program, folder] = args.as_slice() else {
        return;
    };
    if this == "starts_without_ctrl_c" {
        // SAFETY: it takes whether to ignore Ctrl+C, and nothing to call here.
        unsafe { SetConsoleCtrlHandler(None, 1) };
        let ended = Command::new(program).arg(folder).status().unwrap();
        std::process::exit(ended.code().unwrap_or(1));
    }
}

/// tiny with the keyboard in a shell, on Unix one that is the same everywhere. On
/// Windows it is started with Ctrl+C turned off, which is not to be so in the shell.
fn in_a_shell() -> Tiny {
    let mut env = vec![
        ("TERM", "xterm-256color"),
        ("LANG", "en_US.UTF-8"),
        ("SHELL", "/bin/sh"),
    ];
    let mut through = Vec::new();
    if cfg!(windows) {
        env.push(("WT_SESSION", "tests"));
        let this = std::env::current_exe().unwrap();
        through.push(this.to_string_lossy().into_owned());
        through.extend(["--exact", "--nocapture", "starts_without_ctrl_c"].map(String::from));
    }
    let mut tiny = Tiny::start_through(&through, MODERN, 100, 30, &env);
    tiny.wait_for("README.md");
    tiny.send("\x0f");
    tiny.wait_for(IN_THE_SHELL);
    tiny
}

/// The keyboard back in tiny, with the shell going on.
fn out_of_the_shell(tiny: &mut Tiny) {
    tiny.send("\x0f");
    tiny.wait_until("the keyboard back", |t| !t.text().contains(IN_THE_SHELL));
}

/// It was read to the last of it before a key was looked at, and there is none.
#[test]
fn a_program_that_prints_without_end_does_not_keep_the_keys() {
    let mut tiny = in_a_shell();
    tiny.send(if cfg!(windows) {
        "while (1) { 'without end ' * 300 }\r"
    } else {
        "x='without end '; for i in 1 2 3 4 5 6 7 8; do x=$x$x; done; while :; do echo $x; done\r"
    });
    tiny.wait_for("end without end without end");
    out_of_the_shell(&mut tiny);
    if cfg!(target_os = "redox") {
        // Its terminals tell nobody of Ctrl+C, as of December 2026.
        tiny.quit();
        return;
    }
    tiny.send("\x0f");
    tiny.wait_for(IN_THE_SHELL);
    // Ctrl+C ends it, and what is typed after that is read. Systems and shells throw
    // away what comes before they are done with that, or a part of it, so this is
    // typed until it has come through.
    let start = Instant::now();
    loop {
        tiny.send("\x03");
        std::thread::sleep(Duration::from_millis(200));
        tiny.send("echo it\"\"is\"\"over\r");
        if tiny.shows_within("itisover", Duration::from_secs(2)) {
            break;
        }
        assert!(start.elapsed() < PATIENCE, "it went on:\n{}", tiny.text());
    }
    out_of_the_shell(&mut tiny);
    tiny.quit();
}

/// Before Windows 11 it drew for the size it was started with, as the one the pane got
/// right after that was forgotten. Where it broke a line it left a letter on a row of
/// its own.
#[cfg(windows)]
#[test]
fn the_shell_knows_how_tall_its_pane_is() {
    let mut tiny = in_a_shell();
    tiny.wait_for("PS ");
    // The pane is the last one that begins in the column behind the browser.
    let edge = |y| tiny.row(y).chars().nth(15);
    let top = (0..30).rfind(|&y| edge(y) == Some('\u{250c}')).unwrap();
    let bottom = (top..30).find(|&y| edge(y) == Some('\u{2514}')).unwrap();
    let rows = bottom - top - 1;
    let start = Instant::now();
    loop {
        tiny.send("\"it is $([Console]::WindowHeight) tall\"\r");
        if tiny.shows_within(&format!("it is {rows} tall"), Duration::from_secs(5)) {
            break;
        }
        assert!(start.elapsed() < PATIENCE, "not {rows}:\n{}", tiny.text());
    }
    // A line longer than the pane is wide goes on in the row below.
    tiny.send("'abcdefghij' * 12\r");
    let line = "abcdefghij".repeat(12);
    let (first, rest) = line.split_at(100 - 15 - 2);
    tiny.wait_until("the line and its rest", |t| {
        let is = |y: u16, text: &str| t.row(y).contains(&format!("\u{2502}{text}"));
        (top..bottom).any(|y| is(y, first) && is(y + 1, &format!("{rest} ")))
    });
    out_of_the_shell(&mut tiny);
    tiny.quit();
}

/// Handing it over was waiting for it to be read. On Windows a paste comes as keys,
/// and there is always room for those.
#[cfg(unix)]
#[test]
fn a_long_paste_that_a_program_does_not_read_is_no_trouble() {
    let mut tiny = in_a_shell();
    tiny.send("echo a\"\"sleep; sleep 300\r");
    tiny.wait_for("asleep");
    let paste = "some words\n".repeat(30_000);
    tiny.send(format!("\x1b[200~{paste}\x1b[201~"));
    out_of_the_shell(&mut tiny);
    let since = Instant::now();
    tiny.quit();
    // It was 15 seconds and more on these two, see `open` in src/pty/unix.rs.
    if cfg!(any(target_os = "illumos", target_os = "solaris")) {
        let took = since.elapsed();
        assert!(took < Duration::from_secs(10), "quitting took {took:?}");
    }
}

/// On the Hurd nothing of it did, see `AT_ONCE` in src/shell.rs. On NetBSD the end was
/// missing when the program did not keep up, see `WAITS` in src/pty/unix.rs, and the
/// second one here is for that: what comes before the program has begun to read is a
/// little more than fits. Redox has no `stty`.
#[cfg(all(unix, not(target_os = "redox")))]
#[test]
fn a_long_paste_arrives_whole_in_the_shell() {
    for (first, lines) in [("", 3_000), ("sleep 2; ", 97)] {
        let mut tiny = in_a_shell();
        tiny.send(format!(
            "stty raw -echo; echo rea\"\"dy; {first}cat > pasted.txt\r"
        ));
        tiny.wait_for("ready");
        if first.is_empty() {
            // For `cat` to begin.
            std::thread::sleep(Duration::from_millis(500));
        }
        let paste = "some words\n".repeat(lines);
        tiny.send(format!("\x1b[200~{paste}\x1b[201~"));
        let file = tiny.project.path().join("pasted.txt");
        let pasted = || std::fs::read_to_string(&file).unwrap_or_default();
        // What the shell had asked the terminal may come first, as BusyBox's asks at
        // every prompt.
        let paste = paste.replace('\n', "\r");
        tiny.wait_until("all of it", |_| pasted().ends_with(&paste));
        out_of_the_shell(&mut tiny);
        tiny.quit();
    }
}

#[test]
fn the_function_and_control_keys_open_what_they_should() {
    let mut tiny = Tiny::start("xterm-256color", 100, 30);
    tiny.wait_for("README.md");
    // The help, and Esc to close it.
    let help = "any other key closes";
    if cfg!(windows) {
        // A ConPTY turns what it is sent into key events, and which of the
        // spellings of F1 it knows is its own business. `?` always arrives.
        tiny.send("?");
        tiny.wait_for(help);
        tiny.send("\x1b");
        tiny.wait_until("the help to close", |t| !t.text().contains(help));
        for (spelling, f1) in [("xterm's", "\x1bOP"), ("the VT220's", "\x1b[11~")] {
            tiny.send(f1);
            let opened = tiny.shows_within(help, Duration::from_secs(3));
            eprintln!("F1 spelled {spelling} way through a ConPTY: opened help {opened}");
            if opened {
                tiny.send("\x1b");
                tiny.wait_until("the help to close", |t| !t.text().contains(help));
            }
        }
    } else {
        // Both ways F1 is spelled: SS3 by xterm and most, CSI by the VT220
        // family.
        for f1 in ["\x1bOP", "\x1b[11~"] {
            tiny.send(f1);
            tiny.wait_for(help);
            tiny.send("\x1b");
            tiny.wait_until("the help to close", |t| !t.text().contains(help));
        }
    }
    // Ctrl+W, two panes: two titles beside the browser's.
    tiny.send("\x17");
    tiny.wait_until("two panes", |t| t.row(0).matches('\u{250c}').count() == 3);
    tiny.quit();

    if cfg!(windows) {
        // F1 as Windows Terminal sends it to a ConPTY: a key event written
        // out in full, down and then up. In a ConPTY of its own, since once
        // one has read keys this way a lone Esc waits to be the start of
        // another, so Esc goes the same way.
        let mut tiny = Tiny::start("xterm-256color", 100, 30);
        tiny.wait_for("README.md");
        tiny.send("\x1b[112;59;0;1;0;1_\x1b[112;59;0;0;0;1_");
        tiny.wait_for(help);
        tiny.send("\x1b[27;1;27;1;0;1_\x1b[27;1;27;0;0;1_");
        tiny.wait_until("the help to close", |t| !t.text().contains(help));
        tiny.quit();
    }
}

#[test]
fn wide_characters_and_emoji_keep_the_frame_square() {
    let mut tiny = Tiny::start("xterm-256color", 100, 30);
    std::fs::write(
        tiny.project.path().join("\u{65e5}\u{672c}\u{8a9e}.md"),
        "# \u{1f44d} wide \u{65e5}\u{672c}\n",
    )
    .unwrap();
    tiny.wait_for("\u{65e5}\u{672c}\u{8a9e}.md");
    while tiny.on() != "\u{65e5}\u{672c}\u{8a9e}.md" {
        tiny.move_off("\x1b[B");
    }
    tiny.wait_for("wide");
    // Every row ends where the frame does, however wide what is on it.
    let parser = tiny.screen.lock().unwrap();
    let screen = parser.screen();
    // The rows between the frame's top and bottom edges.
    for row in 1..28 {
        let last = screen
            .cell(row, 99)
            .map(|c| c.contents())
            .unwrap_or_default();
        assert_eq!(
            last,
            "\u{2502}",
            "row {row} ends in the frame:\n{}",
            screen.contents()
        );
    }
    drop(parser);
    tiny.quit();
}

// ---- what it adapts to ----------------------------------------------------

/// Which of its sets of characters tiny is drawing with, once it has drawn:
/// the browser's open folder says.
fn characters(tiny: &Tiny) -> &'static str {
    let marker = |t: &Tiny| t.row(1).chars().nth(1).unwrap_or(' ');
    tiny.wait_until("a folder marker", |t| {
        matches!(marker(t), '\u{25be}' | '\u{25bc}' | 'v')
    });
    match marker(tiny) {
        '\u{25be}' => "unicode",
        '\u{25bc}' => "console",
        _ => "ascii",
    }
}

#[test]
fn it_draws_with_the_characters_the_terminal_has() {
    let utf8 = ("LANG", "en_US.UTF-8");
    let cases: Vec<(Vec<(&str, &str)>, &str)> = if cfg!(windows) {
        vec![
            // The console Windows opens around Command Prompt by itself,
            // which draws from one font, and Windows Terminal.
            (vec![], "console"),
            (vec![("WT_SESSION", "tests")], "unicode"),
        ]
    } else {
        vec![
            (vec![("TERM", "xterm-256color"), utf8], "unicode"),
            (
                vec![("TERM", "xterm-kitty"), ("KITTY_WINDOW_ID", "1"), utf8],
                "unicode",
            ),
            // The Linux console draws from one font too.
            (vec![("TERM", "linux"), utf8], "console"),
            // The locale and the name both say bytes, and the terminal,
            // asked, says otherwise: a container, or a serial line with a
            // modern terminal at the other end of it.
            (vec![("TERM", "xterm-256color"), ("LANG", "C")], "unicode"),
            (vec![("TERM", "vt100")], "unicode"),
            // No terminal at all, by its own account, is not asked anything.
            (vec![("TERM", "dumb"), utf8], "ascii"),
        ]
    };
    for (env, set) in cases {
        let tiny = Tiny::start_in(100, 30, &env);
        assert_eq!(characters(&tiny), set, "{env:?}:\n{}", tiny.text());
        tiny.quit();
    }
}

/// A tiny that shows code in its syntax colors, beside the browser.
#[cfg(unix)]
fn with_code(kind: Kind, env: &[(&str, &str)]) -> Tiny {
    show_code(Tiny::start_on(kind, 100, 30, env))
}

#[cfg(unix)]
fn show_code(mut tiny: Tiny) -> Tiny {
    tiny.wait_for("README.md");
    while tiny.on() != "src" {
        tiny.move_off("\x1b[B");
    }
    tiny.send("\x1b[C");
    while tiny.on() != "main.rs" {
        tiny.move_off("\x1b[B");
    }
    tiny.wait_for("println");
    tiny
}

/// Every color on screen, of the text or behind it.
#[cfg(unix)]
fn colors_of(tiny: &Tiny, color: fn(&vt100::Cell) -> vt100::Color) -> Vec<vt100::Color> {
    let parser = tiny.screen.lock().unwrap();
    let cells = (0..30).flat_map(|row| (0..100).map(move |col| (row, col)));
    cells
        .filter_map(|(row, col)| parser.screen().cell(row, col).map(color))
        .collect()
}

/// Both of them, once code is shown in its syntax colors.
#[cfg(unix)]
fn colors_of_code(kind: Kind, env: &[(&str, &str)]) -> Vec<vt100::Color> {
    let tiny = with_code(kind, env);
    let mut colors = colors_of(&tiny, vt100::Cell::fgcolor);
    colors.extend(colors_of(&tiny, vt100::Cell::bgcolor));
    tiny.quit();
    colors
}

/// How bright the brightest text is, from 0 to 765, of what is in a color that is
/// the same in every terminal.
#[cfg(unix)]
fn brightest(tiny: &Tiny) -> u32 {
    let sum = |color| match color {
        vt100::Color::Rgb(r, g, b) => Some(u32::from(r) + u32::from(g) + u32::from(b)),
        vt100::Color::Idx(n @ 16..=231) => {
            let level = |n: u8| [0, 95, 135, 175, 215, 255][usize::from(n % 6)];
            Some(level((n - 16) / 36) + level((n - 16) / 6) + level(n - 16))
        }
        vt100::Color::Idx(n @ 232..) => Some(3 * (8 + 10 * u32::from(n - 232))),
        _ => None,
    };
    let colors = colors_of(tiny, vt100::Cell::fgcolor).into_iter();
    colors.filter_map(sum).max().expect("code in color")
}

#[cfg(unix)]
#[test]
fn colors_come_down_to_what_the_terminal_shows() {
    use vt100::Color;
    let truecolor = colors_of_code(
        MODERN,
        &[("TERM", "xterm-256color"), ("COLORTERM", "truecolor")],
    );
    assert!(
        truecolor.iter().any(|c| matches!(c, Color::Rgb(..))),
        "code in 24-bit color where the terminal has it"
    );
    let xterm = colors_of_code(MODERN, &[("TERM", "xterm-256color")]);
    assert!(
        xterm.iter().all(|c| !matches!(c, Color::Rgb(..))),
        "the 256 of xterm's palette where it does not"
    );
    assert!(xterm.iter().any(|c| matches!(c, Color::Idx(n) if *n >= 16)));
    let console = colors_of_code(MODERN, &[("TERM", "linux")]);
    assert!(
        console
            .iter()
            .all(|c| matches!(c, Color::Default) || matches!(c, Color::Idx(n) if *n < 16)),
        "the sixteen on a console"
    );
    let asked = colors_of_code(MODERN, &[("TERM", "xterm-256color"), ("NO_COLOR", "1")]);
    assert!(
        asked.iter().all(|c| matches!(c, Color::Default)),
        "none at all when NO_COLOR asks"
    );
}

#[cfg(unix)]
#[test]
fn code_is_dark_on_a_light_terminal() {
    let brightest = |kind, env: &[(&str, &str)]| {
        let tiny = with_code(kind, env);
        let found = brightest(&tiny);
        tiny.quit();
        found
    };
    let kitty = ("TERM", "xterm-kitty");
    assert!(brightest(LIGHT, &[kitty]) < 400);
    assert!(brightest(DARK, &[kitty]) > 550);
    // One that says nothing is taken for a dark one, but for what it has told
    // everybody by a variable.
    assert!(brightest(MODERN, &[kitty]) > 550);
    assert!(brightest(MODERN, &[kitty, ("COLORFGBG", "0;15")]) < 400);
    assert!(brightest(DARK, &[kitty, ("COLORFGBG", "0;15")]) > 550);
}

#[cfg(unix)]
#[test]
fn what_is_around_gnu_screen_is_asked_by_way_of_it() {
    // Of the one every Mac has as well, which is from before it passed on what it
    // was asked.
    for kind in [SCREEN, APPLES_SCREEN] {
        let kind = Kind {
            background: LIGHT.background,
            ..kind
        };
        let tiny = with_code(kind, &[("TERM", "screen.xterm-256color")]);
        tiny.wait_until("dark code on white", |t| brightest(t) < 450);
        tiny.quit();
    }
}

#[cfg(unix)]
#[test]
fn what_is_around_tmux_is_known_in_every_version_of_it() {
    if !installed("tmux") {
        eprintln!("tmux is not installed here, so it is not tested");
        return;
    }
    // Since 3.4 it asks what is behind it as it starts, and tiny is told. Before that
    // tiny asks by way of it, which 3.3 has to be told to let it. The oldest call
    // themselves something with sixteen colors.
    let conf = tempfile::NamedTempFile::new().unwrap();
    let settings = "set-window-option -gq allow-passthrough on
        set-option -g default-terminal screen-256color\n";
    std::fs::write(conf.path(), settings).unwrap();
    let conf = conf.path().to_string_lossy().into_owned();
    let own = Multiplexer(format!("tiny-light-{}", std::process::id()));
    let shell = ["sh", "-c", "echo ready; read go; exec \"$0\" \"$@\""];
    let through: Vec<String> = ["tmux", "-u", "-f", &conf, "-L", &own.0, "new-session"]
        .iter()
        .chain(&shell)
        .map(|word| word.to_string())
        .collect();
    let env = [("TERM", "xterm-256color"), ("LANG", "en_US.UTF-8")];
    let mut tiny = Tiny::start_through(&through, LIGHT, 100, 30, &env);
    tiny.wait_for("ready");
    let long_enough = Instant::now() + Duration::from_secs(3);
    let asked = |tiny: &Tiny| find(&tiny.written.lock().unwrap(), b"\x1b]11;?").is_some();
    while !asked(&tiny) && Instant::now() < long_enough {
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::sleep(Duration::from_millis(200));
    tiny.send("\r");
    let tiny = show_code(tiny);
    tiny.wait_until("dark code on white", |t| brightest(t) < 450);
    tiny.quit();
}

#[cfg(unix)]
#[test]
fn nothing_is_drawn_in_a_dark_gray_that_nobody_can_see() {
    let kitty = &[("TERM", "xterm-kitty")];
    let dark_gray = vt100::Color::Idx(8);
    assert!(colors_of_code(DARK, kitty).contains(&dark_gray));
    assert!(!colors_of_code(SOLARIZED, kitty).contains(&dark_gray));
}

#[cfg(unix)]
#[test]
fn a_question_is_out_of_the_way_before_anything_is_drawn() {
    let tiny = Tiny::start_on(LIGHT, 100, 30, &[("TERM", "xterm-kitty")]);
    let written = Arc::clone(&tiny.written);
    // Gone as soon as it is there, with the answer hardly in.
    tiny.wait_for("BROWSER");
    tiny.quit();
    let written = String::from_utf8_lossy(&written.lock().unwrap()).into_owned();
    let at = |what: &str| written.find(what).unwrap_or_else(|| panic!("no {what:?}"));
    assert!(
        at("\x1b]11;?") < at("\x1b[2J"),
        "cleared off one that shows it"
    );
    assert!(at("\x1b[?2031h") < at("\x1b[?2031l"), "and called off");
}

#[cfg(unix)]
#[test]
fn no_answer_is_left_for_the_shell() {
    // tiny is left before it is there, by a key typed ahead, and the first thing
    // that is typed for the shell then is what somebody types. Redox has no `stty`,
    // without which no key gets there ahead of tiny.
    if !installed("stty") {
        eprintln!("stty is not installed here, so this is not tested");
        return;
    }
    let shell = "stty -ixon -icanon -echo min 1 time 0; printf ready
        dd bs=1 count=1 >/dev/null 2>&1; \"$0\" \"$@\"; printf ' gone'
        printf ', then [%s]' \"$(dd bs=1000 count=1 2>/dev/null | cat -v)\"";
    let shell = ["sh", "-c", shell].map(String::from);
    for (kind, term) in [
        (DARK, "xterm-256color"),
        (TMUX, "tmux-256color"),
        (TMUX, "screen-256color"),
        (SCREEN, "screen"),
        (SCREEN, "screen.xterm-256color"),
        (APPLES_SCREEN, "screen"),
        (APPLES_SCREEN, "screen.xterm-256color"),
        // Here it is only the last question that has an answer.
        (MODERN, "xterm-256color"),
    ] {
        let env = [("TERM", term), ("LANG", "en_US.UTF-8")];
        let mut tiny = Tiny::start_through(&shell, kind, 100, 30, &env);
        tiny.wait_for("ready");
        tiny.send(".\x11");
        tiny.wait_for("gone");
        std::thread::sleep(Duration::from_millis(300));
        tiny.send("!");
        tiny.wait_for("then [");
        tiny.wait_for("then [!]");
    }
}

#[cfg(unix)]
#[test]
fn gnu_screen_is_sent_no_color_it_cannot_keep() {
    // It has what the terminal around it says of itself. At the far end of ssh
    // nothing tells it from tmux but its answer, and in tmux it is all true.
    let env = &[("TERM", "screen-256color"), ("COLORTERM", "truecolor")];
    let any = |kind| {
        let colors = colors_of_code(kind, env);
        colors.iter().any(|c| matches!(c, vt100::Color::Rgb(..)))
    };
    assert!(any(TMUX));
    assert!(!any(SCREEN));
}

// ---- consoles, old terminals and serial lines ---------------------------------

/// Put the browser's cursor on a note with every kind of character in it, and
/// wait for it to be drawn beside.
#[cfg(unix)]
fn show_accents(tiny: &mut Tiny) {
    std::fs::write(
        tiny.project.path().join("acc.md"),
        "# Caf\u{e9}\n\nna\u{ef}ve \u{201c}quotes\u{201d} \u{65e5}\u{672c} \u{2014} end\n",
    )
    .unwrap();
    tiny.wait_for("acc.md");
    while tiny.on() != "acc.md" {
        tiny.move_off("\x1b[B");
    }
    tiny.wait_for("end");
}

/// Every row of the two panes ends in the frame, whatever is on it.
#[cfg(unix)]
fn assert_square(tiny: &Tiny, edge: char) {
    for row in 1..28 {
        let line = tiny.row(row);
        assert_eq!(line.chars().count(), 100, "row {row}: {line:?}");
        assert!(line.ends_with(edge), "row {row}:\n{}", tiny.text());
    }
}

#[cfg(unix)]
#[test]
fn a_terminal_that_reads_bytes_gets_a_character_for_a_character() {
    // By the name OpenBSD's console goes by, and by a modern one's in a locale
    // that says bytes and, this time, means it. Haiku's only say a language.
    let cases = [
        &[("TERM", "vt220")][..],
        &[("TERM", "xterm-256color"), ("LANG", "C")],
    ];
    let said = if cfg!(target_os = "haiku") { 1 } else { 2 };
    for env in &cases[..said] {
        let mut tiny = Tiny::start_on(WSCONS, 100, 30, env);
        tiny.wait_for("README.md");
        show_accents(&mut tiny);
        tiny.wait_for("naive \"quotes\" ? ?  - end");
        tiny.wait_for("Cafe");
        // In the VT100's own lines, which need no UTF-8.
        assert_square(&tiny, '\u{2502}');
        // And what is typed is still what is saved.
        tiny.send("\r");
        tiny.wait_for("EDIT");
        tiny.send("x\x13");
        tiny.wait_for("Saved");
        let saved = std::fs::read_to_string(tiny.project.path().join("acc.md")).unwrap();
        assert!(saved.starts_with("x# Caf\u{e9}\n\nna\u{ef}ve"), "{saved:?}");
        tiny.quit();
    }
}

#[cfg(unix)]
#[test]
fn a_letter_past_ascii_is_typed_in_one_byte_where_that_is_what_comes() {
    // What OpenBSD's console and NetBSD's send for an accent, and for Alt with
    // a letter, which is the same thing there: 0xee is Alt+N, and an i with a
    // hat. It was lost, and took the key after it along.
    let mut tiny = Tiny::start_on(WSCONS, 100, 30, &[("TERM", "vt220")]);
    tiny.wait_for("README.md");
    while tiny.on() != "notes.md" {
        tiny.move_off("\x1b[B");
    }
    tiny.send("\r");
    tiny.wait_for("EDIT");
    tiny.send(b"caf\xe9, \xfcber, \xeele");
    tiny.wait_for("cafe, uber, ile# Notes");
    tiny.send("\x13");
    tiny.wait_for("Saved");
    let saved = std::fs::read_to_string(tiny.project.path().join("notes.md")).unwrap();
    assert!(
        saved.starts_with("caf\u{e9}, \u{fc}ber, \u{ee}le# Notes"),
        "{saved:?}"
    );
    tiny.quit();
}

#[cfg(unix)]
#[test]
fn a_console_is_sent_nothing_it_would_print() {
    // DragonFly's passes over `ESC [ ?` and prints the rest, and Sun's does so
    // with what is for the clipboard. Neither hears a question.
    for (kind, term, never) in [
        (
            SYSCONS,
            "cons25",
            &["\x1b[?", "\x1b]", "\x1bP", "\x1b[6n"][..],
        ),
        (SUN, "sun-color", &["\x1b]", "\x1bP", "\x1b[6n"]),
    ] {
        let mut tiny = Tiny::start_on(kind, 100, 30, &[("TERM", term)]);
        tiny.wait_for("README.md");
        while tiny.on() != "notes.md" {
            tiny.move_off("\x1b[B");
        }
        tiny.send("\r");
        tiny.wait_for("EDIT");
        // A line copied, which a Mac has a program of its own for.
        if !cfg!(target_os = "macos") {
            tiny.send("\x03");
            tiny.wait_for("Copied");
        }
        // Not typing any more, so there is no cursor to show.
        tiny.send("\x1b");
        tiny.wait_for("VIEW");
        if term == "cons25" {
            tiny.wait_until("the cursor out of the way", |t| {
                t.screen.lock().unwrap().screen().cursor_position() == (29, 99)
            });
        }
        let written = Arc::clone(&tiny.written);
        let screen = tiny.quit();
        assert_eq!(screen.contents(), "", "{term}: cleared for the shell");
        let written = String::from_utf8_lossy(&written.lock().unwrap()).into_owned();
        for what in never {
            assert!(!written.contains(what), "{term}: {what:?} in {written:?}");
        }
    }
}

#[cfg(unix)]
#[test]
fn the_keys_of_a_bare_console_do_what_they_say() {
    // Page Down, Page Up, End, Home, Delete and Shift+Tab, as each sends them.
    for (kind, term, [down, up, end, home, delete, back]) in [
        (MODERN, "linux", ["[6~", "[5~", "[4~", "[1~", "[3~", "\t"]),
        (SYSCONS, "cons25", ["[G", "[I", "[F", "[H", "\x7f", "[Z"]),
        (
            SUN,
            "sun-color",
            ["[222z", "[216z", "[220z", "[214z", "\x7f", "[Z"],
        ),
    ] {
        let key = |rest: &str| match rest {
            "\x7f" => rest.to_string(),
            _ => format!("\x1b{rest}"),
        };
        let mut tiny = Tiny::start_on(kind, 100, 30, &[("TERM", term)]);
        tiny.wait_for("README.md");
        let first = tiny.on();
        let last = tiny.move_off(&key(end));
        assert_eq!(tiny.move_off(&key(home)), first, "{term}");
        assert_eq!(tiny.move_off(&key(down)), last, "{term}");
        assert_eq!(tiny.move_off(&key(up)), first, "{term}");
        while tiny.on() != "notes.md" {
            tiny.move_off("\x1b[B");
        }
        tiny.send("\r");
        tiny.wait_for("EDIT");
        tiny.send(key(delete));
        tiny.wait_until("the hash gone", |t| !t.text().contains("# Notes"));
        tiny.send("\tX");
        tiny.wait_for("  X Notes");
        tiny.send(key(back));
        tiny.wait_until("the indent gone", |t| !t.text().contains("  X Notes"));
        tiny.send("\x13");
        tiny.wait_for("Saved");
        let saved = std::fs::read_to_string(tiny.project.path().join("notes.md")).unwrap();
        assert!(saved.starts_with("X Notes\n"), "{term}: {saved:?}");
        tiny.quit();
    }
}

#[cfg(unix)]
#[test]
fn a_terminal_with_one_screen_is_cleared_on_the_way_in_and_out() {
    let mut tiny = Tiny::start_on(WSCONS, 100, 30, &[("TERM", "vt220")]);
    tiny.wait_for("README.md");
    show_accents(&mut tiny);
    assert!(!tiny.text().contains("before"), "{}", tiny.text());
    let screen = tiny.quit();
    assert_eq!(screen.contents(), "", "nothing of tiny's is left on it");
    assert_eq!(
        screen.cursor_position(),
        (0, 0),
        "for the shell to go on from"
    );
    assert!(!screen.hide_cursor());
}

#[cfg(unix)]
#[test]
fn a_serial_line_is_drawn_on_at_the_size_of_what_is_at_its_end() {
    let serial = Kind {
        known_size: false,
        ..MODERN
    };
    let tiny = Tiny::start_on(serial, 100, 30, &[("TERM", "vt220")]);
    tiny.wait_for("README.md");
    tiny.wait_until("the status line on the last row", |t| {
        t.row(29).contains("search")
    });
    assert_eq!(tiny.row(0).chars().count(), 100);
    tiny.quit();
    // With nothing there to say, it is the size they have always been.
    let silent = Kind {
        answers: false,
        ..serial
    };
    let tiny = Tiny::start_on(silent, 100, 30, &[("TERM", "dumb")]);
    tiny.wait_for("BROWSER");
    tiny.wait_until("the status line on the 24th row", |t| {
        t.row(23).contains("search")
    });
    tiny.quit();
}

#[cfg(unix)]
#[test]
fn a_terminal_that_answers_nothing_is_no_trouble() {
    // FreeBSD's console, for one. Neither starting, nor the window changing
    // size, may come to depend on an answer.
    let silent = Kind {
        answers: false,
        ..MODERN
    };
    for env in [
        &[("TERM", "xterm-256color")][..],
        // In doubt, so it is asked, and not waited for for long.
        &[("TERM", "vt220")],
    ] {
        let mut tiny = Tiny::start_on(silent, 100, 30, env);
        tiny.wait_for("README.md");
        tiny.resize(80, 24);
        tiny.wait_until("the status line on the last row", |t| {
            t.row(23).contains("search")
        });
        tiny.quit();
    }
}

#[cfg(unix)]
#[test]
fn a_console_is_sent_no_color_it_would_read_as_something_else() {
    // `38;5;1` is red to a modern terminal and bold to OpenBSD's console. What
    // is sent is looked at here, rather than what comes of it: the emulator
    // these tests read through knows both spellings.
    let colors = colors_of_code(MODERN, &[("TERM", "linux")]);
    assert!(
        colors
            .iter()
            .any(|c| matches!(c, vt100::Color::Idx(n) if *n != 7 && *n != 8)),
        "code is still in color, and not only in grays: {colors:?}"
    );
}

// ---- inside a multiplexer ---------------------------------------------------

/// Whether `program` can be run from here.
#[cfg(unix)]
fn installed(program: &str) -> bool {
    std::process::Command::new(program)
        .arg("-V")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok()
}

/// The name of a tmux or a GNU screen that a test has for itself, and which goes with
/// it, however it ends.
#[cfg(unix)]
struct Multiplexer(String);

#[cfg(unix)]
impl Drop for Multiplexer {
    fn drop(&mut self) {
        let quit: [(&str, &[&str]); 2] = [
            ("tmux", &["-L", &self.0, "kill-server"]),
            ("screen", &["-S", &self.0, "-X", "quit"]),
        ];
        for (program, args) in quit {
            let _ = std::process::Command::new(program)
                .args(args)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
        }
    }
}

#[cfg(unix)]
#[test]
fn it_works_inside_tmux_and_screen() {
    // Each is a terminal of its own, between tiny and the one on screen: it
    // reads what tiny draws and draws it again, translates keys on their way
    // in, and gives tiny a name of its own in `TERM`. Skipped where one is
    // not installed; the CI workflow installs both.
    let own = Multiplexer(format!("tiny-tests-{}", std::process::id()));
    // Without one, screen opens on a page of its own that waits for a key.
    // And Ctrl+S and Ctrl+Q go to the program, not to flow control, the way
    // anyone who uses them inside screen has it set up.
    let rc = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(rc.path(), "startup_message off\ndefflow off\n").unwrap();
    let rc = rc.path().to_string_lossy().into_owned();
    let multiplexers: [(&str, Vec<&str>); 2] = [
        // UTF-8 whatever the locale, no config, a server of its own.
        (
            "tmux",
            vec!["tmux", "-u", "-f", "/dev/null", "-L", &own.0, "new-session"],
        ),
        // UTF-8, a session of its own, and a terminal that leaves Ctrl+S and
        // Ctrl+Q alone too (`stty -ixon`), or it stops at the first Ctrl+S.
        (
            "screen",
            vec![
                "sh",
                "-c",
                "stty -ixon; exec \"$0\" \"$@\"",
                "screen",
                "-U",
                "-fn",
                "-c",
                &rc,
                "-S",
                &own.0,
            ],
        ),
    ];
    for (name, through) in multiplexers {
        if !installed(name) {
            eprintln!("{name} is not installed here, so it is not tested");
            continue;
        }
        let through: Vec<String> = through.iter().map(|s| s.to_string()).collect();
        let mut tiny = Tiny::start_through(
            &through,
            MODERN,
            100,
            30,
            &[("TERM", "xterm-256color"), ("LANG", "en_US.UTF-8")],
        );
        tiny.wait_for("BROWSER");
        tiny.wait_for("README.md");
        while tiny.on() != "notes.md" {
            tiny.move_off("\x1b[B");
        }
        tiny.send("\r");
        tiny.wait_for("EDIT");
        tiny.send("zz");
        tiny.wait_for("zz# Notes");
        tiny.send("\x13");
        tiny.wait_for("Saved");
        let saved = std::fs::read_to_string(tiny.project.path().join("notes.md")).unwrap();
        assert!(saved.starts_with("zz# Notes"), "{name}: {saved:?}");
        tiny.quit();
    }
}
