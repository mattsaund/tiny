//! What tiny is running in, and what that can show.
//!
//! A terminal does not say what it can draw, but it does say what it is, in
//! the variables it sets for the programs it starts, and that is enough to
//! know the rest: a Linux console draws from one font with a few hundred
//! characters in it and has sixteen colors, Windows' own console has every
//! color but no faint text, a `vt100` has no color at all, and kitty and
//! Windows Terminal have everything. [`Host::detect`] reads those variables
//! once, as tiny starts, and the `glyphs` and `colors` settings follow what
//! it found while they are left at `auto`. Either can be set by hand where
//! the guess is wrong.
//!
//! # The best each one can do
//!
//! The aim is not the least every terminal has in common but the most each
//! one can show: every color and every character where they are there, box
//! lines from the old PC character set on a console, ASCII only where a
//! terminal is not reading UTF-8 at all. And what a terminal cannot draw is
//! said another way rather than dropped: faint text is dark gray on a console
//! with no faint, and dark gray is faint on a terminal asked for no color.
//!
//! # Guessing low
//!
//! Where a rule has to guess, it errs toward less. A terminal nothing
//! recognizes gets 256 colors rather than all of them. Too few colors looks a
//! little plain; too many draws code in colors nobody chose, and a character
//! missing from the font turns the frame of the screen into boxes.
//!
//! # What cannot be seen from here
//!
//! Over `ssh` most of these variables stay behind on the machine the terminal
//! is on; `TERM` alone makes the trip. That is the case the rules are built
//! around: `TERM` decides when nothing else has spoken, and says little more
//! than "256 colors" for any modern terminal, which is right.
//!
//! # Consoles
//!
//! The screen a system draws itself, with no desktop and no terminal program,
//! is a terminal with one font, sixteen colors at most, and few of the
//! sequences added since the VT100. Linux's says so in `TERM`. The BSDs' do
//! not: FreeBSD's calls itself `xterm`, OpenBSD's `vt220` and NetBSD's
//! `vt100`, as a real one of those would. What gives them away is the device
//! they are on, see [`Console::find`]. Windows' says nothing at all, and is asked.
//!
//! # Asking
//!
//! Whether a terminal reads UTF-8 matters more than the rest: in one that
//! does not, every character past ASCII arrives as two or three of something
//! else, and the line it is on is pushed out of place. The locale says what
//! programs should write, which is usually the same thing and sometimes not:
//! a container with `LANG=C` is as a rule looked at in a terminal that reads
//! it perfectly well. So where the guess is in doubt, [`Host::ask`] says so,
//! and `screen` asks the terminal itself.

use super::background::{Rgb, Shades};
use super::glyphs::GlyphSet;

/// The `colors` setting: how many colors tiny draws with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Colors {
    /// As many as the terminal turns out to have, see [`Host`].
    #[default]
    Auto,
    /// Any color at all, twenty-four bits of it.
    Truecolor,
    /// The 256 of xterm's palette.
    Ansi256,
    /// The sixteen every color terminal has.
    Ansi16,
    /// None at all. Weight, underline and reverse video still say what
    /// tiny's own colors say, which is how its default look was built.
    None,
}

impl Colors {
    /// As it is written in the config.
    pub fn name(self) -> &'static str {
        match self {
            Colors::Auto => "auto",
            Colors::Truecolor => "truecolor",
            Colors::Ansi256 => "256",
            Colors::Ansi16 => "16",
            Colors::None => "none",
        }
    }

    /// Read a value typed into `*set`, the settings area, or a plugin.
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value.trim().to_ascii_lowercase().as_str() {
            "auto" => Colors::Auto,
            "truecolor" | "24bit" | "24-bit" => Colors::Truecolor,
            "256" => Colors::Ansi256,
            "16" => Colors::Ansi16,
            "none" | "off" | "no" => Colors::None,
            _ => return None,
        })
    }

    /// The setting as this terminal draws it: `auto` is what was found. Where
    /// there is no way to ask for a color past the sixteen, it is never more.
    pub fn resolve(self, host: &Host) -> Self {
        match self {
            Colors::Auto if host.colors == Colors::Truecolor && host.shades.screen => {
                Colors::Ansi256
            }
            Colors::Auto => host.colors,
            Colors::Truecolor | Colors::Ansi256 if host.console == Some(Console::OldWindows) => {
                Colors::Ansi16
            }
            fixed => fixed,
        }
    }
}

/// What the terminal tiny is running in can show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Host {
    /// The characters its fonts can be counted on for. Never `Auto`.
    pub characters: GlyphSet,
    /// How many colors it shows. Never `Auto`.
    pub colors: Colors,
    /// Whether it draws faint text fainter than the rest.
    pub faint: bool,
    /// Whether italics are that. GNU screen shows them the way a selection is,
    /// as terminals did before there were any. So does tmux where it calls
    /// itself `screen`, for whoever counts on it.
    pub italics: bool,
    /// Whether it reads UTF-8. One that does not takes every byte for a
    /// character, so what is past ASCII has to be said in ASCII, or in the
    /// VT100's own lines, see [`crate::text::ascii`].
    pub utf8: bool,
    /// Which of the consoles it is, if it is one, see [`Console`].
    pub console: Option<Console>,
    /// Whether `utf8` is in doubt, and worth asking the terminal about.
    pub ask: bool,
    /// What it can be asked about its colors.
    pub question: Question,
    /// What is known of them.
    pub shades: Shades,
}

impl Default for Host {
    /// A modern terminal: what tiny assumes until it has looked, and what
    /// the tests draw in.
    fn default() -> Self {
        Self {
            characters: GlyphSet::Unicode,
            colors: Colors::Truecolor,
            faint: true,
            italics: true,
            utf8: true,
            console: None,
            ask: false,
            question: Question::Nothing,
            shades: Shades::default(),
        }
    }
}

/// What a terminal can be asked about its colors, see `input`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Question {
    /// Nothing. It is a console, or one that would show the question.
    Nothing,
    /// All there is to ask. A program on a desktop, which says so or takes no
    /// notice.
    All,
    /// The same, of the program on a desktop that is around GNU screen, which hands
    /// it what is meant for it.
    Around,
    /// What is behind the text, which tmux knows. For the rest it has to ask the
    /// terminal around it, and where that has no answer, tmux holds back all it
    /// is asked after that for up to three seconds.
    Tmux,
    /// All there is to ask, of the terminal around a tmux that does not know, as none
    /// did before version 3.4. It hands on what is wrapped up for that.
    AroundTmux,
    /// The same, and what it is itself: GNU screen with who knows what around it, or
    /// tmux under its name. GNU screen passes the question on, and what comes after
    /// that it answers itself, and sooner.
    Screen,
}

/// A screen the system draws itself, rather than a program on a desktop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Console {
    /// Linux's, in every color name and in UTF-8.
    Linux,
    /// FreeBSD's `vt`: UTF-8, and no answer to anything it is asked.
    FreeBsd,
    /// `wscons`, OpenBSD's and NetBSD's: a byte is a character, a bright
    /// color is a bold one, and the lines are the VT100's.
    Wscons,
    /// `syscons`, DragonFly's, which FreeBSD had before `vt`: a byte is a
    /// character, a bright color is a bold one, and its keys are those of
    /// SCO's. What it is asked and does not know, it prints.
    Syscons,
    /// illumos', and Sun's before it. It answers nothing, and prints what is
    /// for the terminal rather than the screen, as the clipboard is.
    Sun,
    /// Windows' own, around Command Prompt or PowerShell when nothing else
    /// is.
    Windows,
    /// The same until 2017: sixteen colors, and escape sequences are no way to
    /// ask for anything, so it is drawn on through the system, see `screen`.
    OldWindows,
}

impl Console {
    /// The console tiny is on, by its name and the device it is: FreeBSD's
    /// and DragonFly's are `ttyv0` to `ttyvf`, OpenBSD's `ttyC0` and on (and
    /// `ttyD0` for a second screen), NetBSD's `ttyE0` and on, and `constty`
    /// for the one it boots on. Only on those systems: elsewhere the same
    /// names are serial ports. The rest are known by a name that nothing else
    /// has, over ssh too.
    fn find(os: &str, term: &str, device: &str) -> Option<Self> {
        let screen = |letters: &str| {
            let mut name = device.strip_prefix("/dev/tty").unwrap_or("").chars();
            matches!(
                (name.next(), name.next(), name.next()),
                (Some(kind), Some(n), None)
                    if letters.contains(kind) && n.is_ascii_alphanumeric()
            )
        };
        match os {
            "freebsd" if screen("v") => Some(Console::FreeBsd),
            "dragonfly" if screen("v") => Some(Console::Syscons),
            "openbsd" if screen("CDEFGH") => Some(Console::Wscons),
            "netbsd" if screen("EFGH") || device == "/dev/constty" => Some(Console::Wscons),
            _ if term == "linux" => Some(Console::Linux),
            _ if term.starts_with("cons25") => Some(Console::Syscons),
            _ if term.starts_with("sun") => Some(Console::Sun),
            _ => None,
        }
    }
}

/// `TERM` names with no color and no characters past ASCII, besides the
/// VT100 and its descendants: the name for no terminal at all, and a few that
/// say what they lack.
const PLAIN: &[&str] = &["dumb", "unknown", "xterm-mono"];

/// How the names of sixteen-color terminals that read one byte as one
/// character begin: the BSD and Solaris consoles, and plain ANSI.
const SIXTEEN_COLOR_BYTES: &[&str] = &[
    "cons25", "wsvt25", "pcvt25", "pccon", "ansi", "pcansi", "sun",
];

/// How the names of terminals without the VT100's line drawing begin, of the
/// ones that might be asked for it. Most that read bytes have it.
const NO_LINES: &[&str] = &[
    "dumb", "unknown", "vt52", "cons25", "ansi", "pcansi", "sun", "eterm", "emacs",
];

/// How the names of terminals with every color begin, for when the name is
/// all that has made the trip, over `ssh`.
const MODERN_TERMS: &[&str] = &[
    "xterm-kitty",
    "xterm-ghostty",
    "ghostty",
    "alacritty",
    "foot",
    "wezterm",
    "contour",
    "rio",
    "iterm",
    "mintty",
    "konsole",
    "gnome",
    "vte",
    "st-",
];

/// Variables that terminals with every color, and fonts that between them
/// have every character, set to say so: Windows Terminal, kitty, WezTerm,
/// Konsole, Alacritty, Ghostty, Terminology, Zed and the JetBrains IDEs.
const MODERN_VARIABLES: &[&str] = &[
    "WT_SESSION",
    "KITTY_WINDOW_ID",
    "WEZTERM_PANE",
    "KONSOLE_VERSION",
    "ALACRITTY_WINDOW_ID",
    "GHOSTTY_RESOURCES_DIR",
    "TERMINOLOGY",
    "ZED_TERM",
    "TERMINAL_EMULATOR",
];

/// The same, said through `TERM_PROGRAM`.
const MODERN_PROGRAMS: &[&str] = &[
    "iTerm.app",
    "vscode",
    "WezTerm",
    "ghostty",
    "mintty",
    "Hyper",
    "Tabby",
    "rio",
    "WarpTerminal",
    "waveterm",
    "zed",
    "contour",
];

/// What there is to tell a terminal by.
pub struct Signs<'a> {
    /// The variables it set, an empty one counting as none.
    pub env: &'a dyn Fn(&str) -> Option<String>,
    /// The system tiny is running on, as `std::env::consts::OS` has it.
    pub os: &'a str,
    /// The device the terminal is: `/dev/pts/3`, `/dev/ttyv0`.
    pub device: &'a str,
    /// Whether it reads UTF-8, once it has been asked and has answered.
    pub utf8: Option<bool>,
    /// Whether it has no lines to draw a frame with, see [`has_no_lines`].
    pub no_lines: bool,
    /// Whether it is a console of Windows' that reads no escape sequences.
    pub no_escapes: bool,
    /// Whether Windows is from before its own console had every color.
    pub sixteen: bool,
}

/// The device standard input, output or error is, whichever is a terminal.
/// Empty on Windows, whose consoles have no name.
fn device() -> String {
    #[cfg(unix)]
    {
        unsafe extern "C" {
            fn ttyname(fd: std::ffi::c_int) -> *const std::ffi::c_char;
        }
        (0..3)
            .find_map(|fd| {
                // SAFETY: the C library's own function, which takes any
                // number and answers null for one that is no terminal. The
                // name it points at is its own to keep, and is copied before
                // anything could ask for another: this is asked while tiny
                // starts, on the only thread there is.
                unsafe {
                    let name = ttyname(fd);
                    (!name.is_null()).then(|| {
                        std::ffi::CStr::from_ptr(name)
                            .to_string_lossy()
                            .into_owned()
                    })
                }
            })
            .unwrap_or_default()
    }
    #[cfg(not(unix))]
    String::new()
}

/// Whether the console called `device` has no lines, not even a VT100's, which
/// it shows as question marks. OpenBSD's does not, on any machine newer than a
/// VGA card: there the system draws the letters itself, from fonts that stop at
/// Latin-1. It says which kind of screen it has.
#[cfg(target_os = "openbsd")]
fn has_no_lines(device: &str) -> bool {
    use std::ffi::{c_int, c_ulong};
    use std::os::fd::AsRawFd;
    unsafe extern "C" {
        fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
    }
    // Both from <dev/wscons/wsconsio.h>. The cards that have a font of their
    // own, with lines in it, are an ISA VGA, a PCI one and an EGA.
    const WSDISPLAYIO_GTYPE: c_ulong = 0x4004_5740;
    const CARDS: [c_int; 3] = [7, 8, 23];
    let mut kind: c_int = 0;
    let said = std::fs::File::open(device).is_ok_and(|console| {
        // SAFETY: what it is asked for is one `int`, and `kind` is that.
        unsafe { ioctl(console.as_raw_fd(), WSDISPLAYIO_GTYPE, &mut kind) == 0 }
    });
    said && !CARDS.contains(&kind)
}

#[cfg(not(target_os = "openbsd"))]
fn has_no_lines(_device: &str) -> bool {
    false
}

/// What tmux says of the pane tiny is in, and of what is around that.
struct Tmux {
    /// The terminal around it, by its name and its device: tmux calls itself the
    /// same thing whatever it is drawn on.
    term: String,
    device: String,
    /// Whether what that terminal answers gets here, see [`Self::read`].
    answers: bool,
}

impl Tmux {
    /// Ask it, which takes a few milliseconds. So only with no desktop in sight, when
    /// it may be drawn on a console, or if it is from before version 3.4, see
    /// [`Question::AroundTmux`]. Which one it is it says since 3.2.
    fn ask() -> Option<Self> {
        let set = |var: &str| std::env::var(var).ok().filter(|v| !v.is_empty());
        let pane = set("TMUX").and(set("TMUX_PANE"))?;
        let version = set("TERM_PROGRAM_VERSION").unwrap_or_default();
        let old = set("TERM_PROGRAM").is_none_or(|name| name != "tmux")
            || ["3.2", "3.3"].iter().any(|old| version.starts_with(old));
        let desktop = set("DISPLAY").or(set("WAYLAND_DISPLAY")).is_some();
        if (desktop || cfg!(target_os = "macos")) && !old {
            return None;
        }
        let out = std::process::Command::new("tmux")
            .args(["display-message", "-p", "-t", &pane, Self::ABOUT])
            .args([";", "list-keys"])
            .stdin(std::process::Stdio::null())
            .output()
            .ok()?;
        Self::read(&String::from_utf8_lossy(&out.stdout))
    }

    /// What it is asked. The four in a row are 1 or 0, and the last of them nothing
    /// before it could be set, in 3.3.
    const ABOUT: &str = "#{client_termname} #{client_tty} \
        #{pane_active}#{pane_synchronized}#{pane_in_mode}#{allow-passthrough} \
        #{prefix} #{prefix2}";

    /// Make sense of what it said to that, and of the keys it has a use for.
    ///
    /// It takes an answer for something typed, and gives it to the pane in front, or to
    /// all of them if they are to get the same. So tiny has to be the one in front. And
    /// none of the keys that an answer has in it, as tmux sees it, may be for tmux:
    /// `Esc ]` is Alt+], and a BEL is Ctrl+G.
    fn read(said: &str) -> Option<Self> {
        let first = said.lines().next()?;
        let mut words = first.split(' ');
        let (term, device, pane) = (words.next()?, words.next()?, words.next()?);
        let its_own = said.lines().filter(|line| line.contains("-T root"));
        let taken = its_own.chain([first]).any(|line| {
            ["M-]", "M-[", "M-\\", "C-g"]
                .iter()
                .any(|key| line.contains(key))
        });
        Some(Self {
            term: term.to_ascii_lowercase(),
            device: device.to_string(),
            answers: matches!(pane, "100" | "1001") && !taken,
        })
    }
}

impl Host {
    /// Whether it can be sent something that is not for the screen, as the
    /// clipboard is. One that cannot prints it.
    pub fn takes_messages(&self) -> bool {
        !matches!(self.console, Some(Console::Syscons | Console::Sun))
    }

    /// Look at the terminal tiny was started in. `utf8` is what it answered
    /// when it was asked, if it has been, see [`Host::ask`].
    pub fn detect(utf8: Option<bool>) -> Self {
        let env = |var: &str| std::env::var(var).ok().filter(|v| !v.is_empty());
        let os = std::env::consts::OS;
        let device = device();
        let mut host = Self::read(&Signs {
            env: &env,
            os,
            device: &device,
            utf8,
            no_lines: has_no_lines(&device),
            #[cfg(windows)]
            no_escapes: !crate::screen::reads_escapes(),
            #[cfg(windows)]
            sixteen: crate::screen::has_sixteen_colors(),
            #[cfg(not(windows))]
            no_escapes: false,
            #[cfg(not(windows))]
            sixteen: false,
        });
        // Windows' own console says what is behind the text without being asked.
        // It does so in any other terminal as well, and there it is not true.
        #[cfg(windows)]
        if let Some(console) = host.console {
            let escapes = console == Console::Windows;
            host.shades = crate::screen::shades(escapes).unwrap_or(host.shades);
        }
        if let Some(tmux) = Tmux::ask() {
            host.draw_inside(&tmux, os);
        }
        host
    }

    /// Suit what is around `tmux`, which is all of the terminal that there is.
    fn draw_inside(&mut self, tmux: &Tmux, os: &str) {
        let no_lines = has_no_lines(&tmux.device);
        let around = Self::read(&Signs {
            env: &|var| (var == "TERM").then(|| tmux.term.clone()),
            os,
            device: &tmux.device,
            utf8: None,
            no_lines,
            no_escapes: false,
            sixteen: false,
        });
        if let Some(console) = around.console {
            self.draw_through(console);
            if no_lines {
                self.characters = GlyphSet::Ascii;
            }
        } else if self.question == Question::Tmux
            && tmux.answers
            && around.question != Question::Nothing
        {
            self.question = Question::AroundTmux;
        }
    }

    /// Inside tmux or GNU screen on a console, the characters and the colors are
    /// still that console's. tmux brings down what it is given, but not well: a
    /// dark gray out of 256 becomes black on black, and a character there is no
    /// way to show, a `_`.
    fn draw_through(&mut self, console: Console) {
        self.characters = GlyphSet::Console;
        if matches!(console, Console::Wscons | Console::Syscons) {
            self.utf8 = false;
            self.characters = GlyphSet::Vt100;
        }
        if self.colors != Colors::None {
            self.colors = Colors::Ansi16;
        }
        self.question = Question::Nothing;
    }

    /// The rules, with everything they go by passed in, so every terminal can
    /// be checked from any machine.
    pub fn read(signs: &Signs) -> Self {
        let env = signs.env;
        let windows = signs.os == "windows";
        let term = env("TERM").unwrap_or_default().to_ascii_lowercase();
        let named = |names: &[&str]| names.iter().any(|n| term.starts_with(n));
        let program = env("TERM_PROGRAM").unwrap_or_default();
        // GNOME Terminal, Tilix, Terminator and the rest of the VTE family
        // have had every color since this version, 0.36.
        let vte = env("VTE_VERSION")
            .and_then(|v| v.parse::<u32>().ok())
            .is_some_and(|v| v >= 3600);
        // Apple's Terminal since the one in macOS 26. The last before it was
        // version 455, with 256 of them.
        let apple = program == "Apple_Terminal";
        let newer_apple = apple
            && env("TERM_PROGRAM_VERSION")
                .and_then(|v| v.split('.').next()?.parse::<u32>().ok())
                .is_some_and(|v| v > 455);
        let modern = vte
            || newer_apple
            || named(MODERN_TERMS)
            || MODERN_VARIABLES.iter().any(|v| env(v).is_some())
            || MODERN_PROGRAMS.contains(&program.as_str());
        let says_truecolor = env("COLORTERM")
            .is_some_and(|c| matches!(c.to_ascii_lowercase().as_str(), "truecolor" | "24bit"))
            || term.ends_with("-direct");
        // GNU screen has the variables of the terminal around it, and not its
        // colors. It takes one that is none of the 256 for something else, or
        // leaves it out. What it sets itself stays behind over ssh, where it
        // says what it is when it is asked.
        let screen = term.starts_with("screen");
        // tmux goes by any name it is told to, so by all of these too.
        let tmux = env("TMUX").is_some() && env("STY").is_none();
        // The name of the terminal around GNU screen, which it puts after its own
        // if the two together are a name the system knows.
        let around = term.strip_prefix("screen.").filter(|_| !tmux);
        let gnu_screen = screen && (env("STY").is_some() || around.is_some());
        // The console Windows opens on its own, around Command Prompt or
        // PowerShell when nothing else is: anything else says what it is
        // (Windows Terminal, VS Code, mintty, ConEmu).
        let own = windows && term.is_empty() && !modern && env("ConEmuANSI").is_none();
        let console = if signs.no_escapes || (own && signs.sixteen) {
            Some(Console::OldWindows)
        } else if own {
            Some(Console::Windows)
        } else {
            Console::find(signs.os, &term, signs.device)
        };
        // Of the terminals on Windows only this one is worth asking anything, as
        // what others say does not get through to tiny. Those started from it
        // have its variable too, and one of their own. It says nothing where it
        // opens in place of Windows' own console, and passes for that.
        let windows_terminal = env("WT_SESSION").is_some()
            && program.is_empty()
            && env("ConEmuANSI").is_none()
            && !MODERN_VARIABLES
                .iter()
                .any(|var| *var != "WT_SESSION" && env(var).is_some());
        // The hardware terminals, `vt52` to `vt520`, with or without a `-w`
        // for the wide ones.
        let hardware = term
            .strip_prefix("vt")
            .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()));
        let plain = PLAIN.contains(&term.as_str()) || hardware;
        let bytes = named(SIXTEEN_COLOR_BYTES);

        let colors = if env("NO_COLOR").is_some() {
            Colors::None
        } else if console == Some(Console::OldWindows) {
            Colors::Ansi16
        } else if says_truecolor || modern {
            if gnu_screen {
                Colors::Ansi256
            } else {
                Colors::Truecolor
            }
        } else if matches!(
            console,
            Some(Console::Linux | Console::FreeBsd | Console::Wscons | Console::Syscons)
        ) {
            // Whatever it calls itself.
            Colors::Ansi16
        } else if plain {
            Colors::None
        } else if bytes {
            Colors::Ansi16
        } else if term.contains("256color") || apple {
            Colors::Ansi256
        } else if windows && term.is_empty() {
            Colors::Truecolor
        } else if term.ends_with("color")
            || matches!(
                term.as_str(),
                "xterm" | "screen" | "tmux" | "rxvt" | "putty" | "cygwin" | "hurd"
            )
        {
            // What these names promise, read the way terminfo reads them:
            // `eterm-color` and `xterm-16color` have sixteen, like the bare
            // names. The ones with more than that said so above.
            Colors::Ansi16
        } else {
            Colors::Ansi256
        };

        // A locale that is not UTF-8 means each byte of a box line may arrive
        // as a character of something else. One that is not set says nothing,
        // which is the usual case on Windows and over ssh, and there the name
        // decides: the old ones read bytes, and everything since reads UTF-8.
        // Haiku names a language there and nothing else, having only UTF-8.
        let locale = ["LC_ALL", "LC_CTYPE", "LANG"]
            .iter()
            .find_map(|var| env(var))
            .map(|locale| {
                let l = locale.to_ascii_lowercase();
                l.contains("utf-8") || l.contains("utf8") || signs.os == "haiku"
            });
        let old = plain || bytes || matches!(console, Some(Console::Wscons | Console::Syscons));
        let guess = if console == Some(Console::Sun) {
            // illumos' own has read it since 2020. One at the far end of ssh
            // may be older.
            signs.os == "illumos"
        } else {
            locale.unwrap_or(true) && !old
        };
        let utf8 = signs.utf8.unwrap_or(guess);
        // GNU screen reads UTF-8 only where it was started in a locale that
        // does, or told to, and these others have it as a setting.
        let depends =
            locale.is_none() && (screen || matches!(term.as_str(), "xterm" | "rxvt" | "putty"));
        // Not a terminal that would not answer, or would not know the
        // question for one, nor one that has already said what it is.
        let ask = signs.utf8.is_none()
            && !windows
            && !modern
            && !matches!(term.as_str(), "dumb" | "unknown" | "vt52")
            && !matches!(
                console,
                Some(Console::FreeBsd | Console::Syscons | Console::Sun)
            )
            && (old || depends || term.is_empty() || locale == Some(false));
        let characters = if signs.no_lines {
            GlyphSet::Ascii
        } else if !utf8 {
            // The VT100 could draw lines before there was a Unicode to have
            // them in, and nearly every terminal since still can.
            if named(NO_LINES) || console == Some(Console::Syscons) {
                GlyphSet::Ascii
            } else {
                GlyphSet::Vt100
            }
        } else if matches!(term.as_str(), "dumb" | "unknown") {
            GlyphSet::Ascii
        } else if console.is_some() {
            // One font, and no other to borrow from: what every console font
            // has, which is still box lines, arrows and bullets.
            GlyphSet::Console
        } else {
            GlyphSet::Unicode
        };

        // Not one that draws in no color, which has no use for it, nor one that
        // would show the question.
        let asked = colors != Colors::None
            && if windows {
                windows_terminal || console == Some(Console::Windows)
            } else {
                console.is_none() && !old && !named(&["eterm", "emacs", "cygwin", "hurd"])
            };
        let desktops = [
            "xterm", "konsole", "gnome", "vte", "mlterm", "rxvt", "putty",
        ];
        let question = if !asked {
            Question::Nothing
        } else if windows {
            // Whatever the names say, that is what is between them and tiny.
            Question::All
        } else if around.is_some_and(|name| desktops.iter().any(|n| name.starts_with(n))) {
            Question::Around
        } else if screen && !tmux {
            Question::Screen
        } else if term.starts_with("tmux") || env("TMUX").is_some() {
            Question::Tmux
        } else {
            Question::All
        };

        let mut host = Self {
            characters,
            colors,
            // Every other console draws faint text at full strength.
            faint: matches!(console, None | Some(Console::Linux)),
            // tmux has them as they are by a name like `screen.xterm`.
            italics: !screen || (tmux && term.starts_with("screen.")),
            utf8,
            console,
            ask,
            question,
            // Two or three numbers, of which the last is the one of the sixteen
            // colors it has for a background: "0;15" is black on white. Which
            // white is another matter, so all it says is dark or light, and
            // one that says dark says no more than would be thought anyway.
            shades: Shades {
                background: env("COLORFGBG")
                    .and_then(|colors| colors.rsplit(';').next()?.parse::<u8>().ok())
                    .filter(|n| matches!(n, 7 | 9..=15))
                    .map(|_| Rgb(255, 255, 255)),
                ..Shades::default()
            },
        };
        if let Some(console) = around.and_then(|name| Console::find(signs.os, name, "")) {
            host.draw_through(console);
        }
        host
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What tiny makes of a terminal with these variables, on this device of
    /// this system, having answered this.
    fn read(os: &str, device: &str, vars: &[(&str, &str)], utf8: Option<bool>) -> Host {
        let env = |var: &str| {
            vars.iter()
                .find(|(k, _)| *k == var)
                .map(|(_, v)| v.to_string())
        };
        Host::read(&Signs {
            env: &env,
            os,
            device,
            utf8,
            no_lines: false,
            no_escapes: false,
            sixteen: false,
        })
    }

    /// One on a desktop or at the far end of ssh, or on Windows.
    fn host(vars: &[(&str, &str)], windows: bool) -> Host {
        if windows {
            read("windows", "", vars, None)
        } else {
            read("linux", "/dev/pts/3", vars, None)
        }
    }

    #[test]
    fn the_terminals_people_use_get_everything() {
        for vars in [
            &[("TERM", "xterm-kitty"), ("KITTY_WINDOW_ID", "1")][..],
            &[("TERM", "xterm-256color"), ("COLORTERM", "truecolor")],
            &[("TERM", "xterm-256color"), ("KONSOLE_VERSION", "260802")],
            &[("TERM", "xterm-256color"), ("VTE_VERSION", "7800")],
            &[("TERM", "xterm-256color"), ("TERM_PROGRAM", "iTerm.app")],
            &[("TERM", "xterm-256color"), ("TERM_PROGRAM", "vscode")],
            &[("TERM", "xterm-256color"), ("TERM_PROGRAM", "zed")],
            &[("TERM", "wezterm"), ("WEZTERM_PANE", "0")],
        ] {
            let modern = Host {
                question: Question::All,
                ..Host::default()
            };
            assert_eq!(host(vars, false), modern, "{vars:?}");
        }
        // Windows Terminal, around Command Prompt or anything else.
        let modern = Host {
            question: Question::All,
            ..Host::default()
        };
        assert_eq!(host(&[("WT_SESSION", "1d3c")], true), modern);
    }

    #[test]
    fn a_modern_terminals_own_name_is_enough_over_ssh() {
        // Nothing but `TERM` makes the trip.
        for term in [
            "xterm-kitty",
            "xterm-ghostty",
            "alacritty",
            "foot",
            "foot-extra",
            "wezterm",
            "konsole-256color",
            "st-256color",
            "xterm-direct",
        ] {
            assert_eq!(
                host(&[("TERM", term)], false).colors,
                Colors::Truecolor,
                "{term}"
            );
        }
    }

    #[test]
    fn macos_terminal_and_tmux_and_ssh_get_256() {
        let mac = host(
            &[
                ("TERM", "xterm-256color"),
                ("TERM_PROGRAM", "Apple_Terminal"),
                ("TERM_PROGRAM_VERSION", "455.1"),
            ],
            false,
        );
        assert_eq!(mac.colors, Colors::Ansi256);
        assert_eq!(mac.characters, GlyphSet::Unicode);
        let newer = host(
            &[
                ("TERM", "xterm-256color"),
                ("TERM_PROGRAM", "Apple_Terminal"),
                ("TERM_PROGRAM_VERSION", "466"),
            ],
            false,
        );
        assert_eq!(newer.colors, Colors::Truecolor, "macOS 26's has them all");
        // Inside tmux, or at the far end of ssh, `TERM` is all there is.
        for term in ["tmux-256color", "screen-256color", "xterm-256color"] {
            let h = host(&[("TERM", term)], false);
            assert_eq!(h.colors, Colors::Ansi256, "{term}");
            // GNU screen only reads UTF-8 if it was started to.
            assert!(h.utf8, "{term}");
            assert_eq!(h.ask, term == "screen-256color", "{term}");
            let h = host(&[("TERM", term), ("LANG", "en_US.UTF-8")], false);
            assert!(!h.ask, "{term}: the locale settles it");
        }
        // A name nothing here knows: the middle of the road.
        let unheard_of = host(&[("TERM", "zterm-9000")], false);
        assert_eq!(unheard_of.colors, Colors::Ansi256);
    }

    #[test]
    fn the_linux_console_gets_box_lines_and_sixteen_colors() {
        let linux = read(
            "linux",
            "/dev/tty1",
            &[("TERM", "linux"), ("LANG", "en_US.UTF-8")],
            None,
        );
        assert_eq!(
            linux,
            Host {
                characters: GlyphSet::Console,
                colors: Colors::Ansi16,
                faint: true,
                italics: true,
                utf8: true,
                console: Some(Console::Linux),
                ask: false,
                question: Question::Nothing,
                shades: Shades::default(),
            }
        );
        for term in ["xterm", "xterm-16color", "eterm-color"] {
            let h = host(&[("TERM", term)], false);
            assert_eq!(h.colors, Colors::Ansi16, "{term}");
        }
    }

    #[test]
    fn the_bsd_consoles_are_known_by_their_device_whatever_they_call_themselves() {
        // As each of them logs somebody in, out of the box.
        let free = read(
            "freebsd",
            "/dev/ttyv0",
            &[("TERM", "xterm"), ("LANG", "C.UTF-8")],
            None,
        );
        assert_eq!(
            free,
            Host {
                characters: GlyphSet::Console,
                colors: Colors::Ansi16,
                faint: false,
                italics: true,
                utf8: true,
                console: Some(Console::FreeBsd),
                ask: false,
                question: Question::Nothing,
                shades: Shades::default(),
            }
        );
        for (os, device, term) in [
            ("openbsd", "/dev/ttyC0", "vt220"),
            ("netbsd", "/dev/constty", "vt100"),
            ("netbsd", "/dev/ttyE1", "wsvt25"),
        ] {
            let h = read(os, device, &[("TERM", term)], None);
            assert_eq!(h.console, Some(Console::Wscons), "{os} {device}");
            assert_eq!(
                h.colors,
                Colors::Ansi16,
                "{os}: for all that it says {term}"
            );
            assert!(h.ask, "{os}: it can be set to read UTF-8, and answers");
            assert_eq!(h.characters, GlyphSet::Vt100, "{os}: but seldom is");
            assert!(!h.utf8 && !h.faint, "{os}");
            // And once it has answered, that is that.
            let h = read(os, device, &[("TERM", term)], Some(true));
            assert_eq!(h.characters, GlyphSet::Console, "{os}");
            assert!(h.utf8 && !h.ask, "{os}");
        }
        // Drawn by the system, as on any machine of today, OpenBSD's has no
        // lines, whatever it reads.
        for utf8 in [None, Some(false), Some(true)] {
            let h = Host::read(&Signs {
                env: &|var| (var == "TERM").then(|| "vt220".to_string()),
                os: "openbsd",
                device: "/dev/ttyC0",
                utf8,
                no_lines: true,
                no_escapes: false,
                sixteen: false,
            });
            assert_eq!(h.characters, GlyphSet::Ascii, "{utf8:?}");
            assert_eq!(h.utf8, utf8 == Some(true));
        }
        // The same names are serial ports elsewhere, and a real VT220 on a
        // BSD's serial port is still one.
        for (os, device) in [
            ("linux", "/dev/ttyC0"),
            ("linux", "/dev/ttyE1"),
            ("openbsd", "/dev/tty00"),
            ("freebsd", "/dev/ttyu0"),
            ("openbsd", "/dev/ttyp0"),
        ] {
            let h = read(os, device, &[("TERM", "vt220")], None);
            assert_eq!((h.console, h.colors), (None, Colors::None), "{os} {device}");
        }
    }

    #[test]
    fn dragonflys_console_and_illumos_are_asked_nothing_they_would_print() {
        let locale = ("LANG", "en_US.UTF-8");
        for (os, device, term) in [
            // As it logs somebody in, and whatever they make of it.
            ("dragonfly", "/dev/ttyv0", "cons25"),
            ("dragonfly", "/dev/ttyv3", "xterm"),
            // From there over ssh.
            ("linux", "/dev/pts/3", "cons25"),
        ] {
            let h = read(os, device, &[("TERM", term), locale], None);
            assert_eq!(
                h,
                Host {
                    characters: GlyphSet::Ascii,
                    colors: Colors::Ansi16,
                    faint: false,
                    italics: true,
                    utf8: false,
                    console: Some(Console::Syscons),
                    ask: false,
                    question: Question::Nothing,
                    shades: Shades::default(),
                },
                "{os} {device} {term}"
            );
            assert!(!h.takes_messages());
        }
        let sun = [("TERM", "sun-color")];
        let here = read("illumos", "/dev/console", &sun, None);
        assert_eq!(
            here,
            Host {
                characters: GlyphSet::Console,
                colors: Colors::Ansi16,
                faint: false,
                italics: true,
                utf8: true,
                console: Some(Console::Sun),
                ask: false,
                question: Question::Nothing,
                shades: Shades::default(),
            }
        );
        assert!(!here.takes_messages());
        // One far away may be from before it read UTF-8, and cannot say so.
        let there = read("linux", "/dev/pts/3", &sun, None);
        assert_eq!(there.characters, GlyphSet::Ascii);
        assert!(!there.utf8 && !there.ask);
        // And in a window on a desktop they are like any other system.
        for os in ["dragonfly", "illumos"] {
            let vars = [("TERM", "xterm-256color"), locale];
            let h = read(os, "/dev/pts/3", &vars, None);
            assert_eq!((h.console, h.characters), (None, GlyphSet::Unicode), "{os}");
            assert!(h.takes_messages(), "{os}");
        }
    }

    #[test]
    fn gnu_screen_has_256_colors_whatever_is_around_it() {
        let truecolor = ("COLORTERM", "truecolor");
        let sty = ("STY", "2042.pts-1.here");
        for around in [truecolor, ("KONSOLE_VERSION", "251203")] {
            for vars in [
                &[("TERM", "screen.xterm-256color"), sty, around][..],
                &[("TERM", "screen-256color"), sty, around],
                &[("TERM", "screen"), sty, around],
                &[("TERM", "screen.xterm-256color"), around],
            ] {
                let h = host(vars, false);
                assert_eq!(h.colors, Colors::Ansi256, "{vars:?}");
            }
        }
        // With nothing said about more of them it is what the name says.
        let h = host(&[("TERM", "screen"), sty], false);
        assert_eq!(h.colors, Colors::Ansi16);
        // tmux has them all, by that name too. So have those started from it.
        for vars in [
            [
                ("TERM", "screen-256color"),
                ("TMUX", "/tmp/tmux-0/default,1,0"),
            ],
            [
                ("TERM", "screen.xterm-256color"),
                ("TMUX", "/tmp/tmux-0/default,1,0"),
            ],
            [("TERM", "xterm-kitty"), sty],
        ] {
            let h = host(&[vars[0], vars[1], truecolor], false);
            assert_eq!(h.colors, Colors::Truecolor, "{vars:?}");
        }
        // At the far end of ssh it has to say so itself.
        let mut far = host(&[("TERM", "screen-256color"), truecolor], false);
        assert_eq!(Colors::Auto.resolve(&far), Colors::Truecolor);
        far.shades.screen = true;
        assert_eq!(Colors::Auto.resolve(&far), Colors::Ansi256);
        // And version 5 can be told to show them all, which it does not say.
        assert_eq!(Colors::Truecolor.resolve(&far), Colors::Truecolor);
        far.colors = Colors::Ansi16;
        assert_eq!(Colors::Auto.resolve(&far), Colors::Ansi16);
    }

    #[test]
    fn gnu_screen_on_a_console_has_what_that_has() {
        let h = host(&[("TERM", "screen.linux"), ("LANG", "en_US.UTF-8")], false);
        assert_eq!(h.characters, GlyphSet::Console);
        assert_eq!(h.colors, Colors::Ansi16);
        assert_eq!(h.question, Question::Nothing);
        let h = host(&[("TERM", "screen.xterm-256color")], false);
        assert_eq!(h.characters, GlyphSet::Unicode);
    }

    #[test]
    fn italics_are_a_selection_in_whatever_calls_itself_screen() {
        for (term, italics) in [
            ("screen", false),
            ("screen-256color", false),
            ("screen.xterm-256color", false),
            ("tmux-256color", true),
            ("xterm-256color", true),
        ] {
            let vars = [("TERM", term), ("COLORTERM", "truecolor")];
            assert_eq!(host(&vars, false).italics, italics, "{term}");
        }
        // Not in tmux by a longer name than those two.
        let vars = [
            ("TERM", "screen.xterm-256color"),
            ("TMUX", "/tmp/tmux-0/default,1,0"),
        ];
        assert!(host(&vars, false).italics);
    }

    #[test]
    fn a_terminal_on_a_desktop_is_asked_what_is_behind_the_text() {
        use Question::{All, Around, Nothing, Screen, Tmux};
        for (term, asked) in [
            ("xterm-256color", All),
            ("xterm", All),
            ("xterm-kitty", All),
            ("rxvt-unicode-256color", All),
            ("something-new", All),
            ("tmux-256color", Tmux),
            ("screen", Screen),
            ("screen-256color", Screen),
            ("screen.xterm-256color", Around),
            ("screen.konsole", Around),
            // Hardware, and a name nobody has heard of.
            ("screen.minitel1b", Screen),
            ("screen.something-new", Screen),
            // Drawn in no color, or not known to keep a question to itself.
            ("vt220", Nothing),
            ("dumb", Nothing),
            ("ansi", Nothing),
            ("eterm-color", Nothing),
            ("cygwin", Nothing),
            ("hurd", Nothing),
            ("linux", Nothing),
        ] {
            assert_eq!(host(&[("TERM", term)], false).question, asked, "{term}");
        }
        let none = [("TERM", "xterm-256color"), ("NO_COLOR", "1")];
        assert_eq!(host(&none, false).question, Nothing);
        // Two that can go by the same name, and by another's.
        let [tmux, sty] = [("TMUX", "/tmp/tmux-0/default,1,0"), ("STY", "1.pts-0")];
        for (vars, asked) in [
            (&[("TERM", "screen-256color"), tmux][..], Tmux),
            (&[("TERM", "screen.xterm-256color"), tmux], Tmux),
            (&[("TERM", "xterm-256color"), tmux], Tmux),
            (&[("TERM", "screen"), sty], Screen),
            (&[("TERM", "screen.xterm-256color"), sty], Around),
            (&[("TERM", "screen-256color"), tmux, sty], Screen),
            (&[("TERM", "tmux-256color"), tmux, sty], Tmux),
        ] {
            assert_eq!(host(vars, false).question, asked, "{vars:?}");
        }
    }

    #[test]
    fn an_older_tmux_is_asked_by_way_of_it_if_the_answer_gets_here() {
        // As versions 2.7 to 3.3 say it.
        let keys = "bind-key    -T copy-mode C-g send-keys -X clear-selection\n\
                    bind-key    -T prefix    M-1 select-layout even-horizontal\n\
                    bind-key    -T root      MouseDown1Pane select-pane -t =\\; send-keys -M\n";
        let question = |first: &str, more: &str| {
            let tmux = Tmux::read(&format!("{first}\n{keys}{more}")).unwrap();
            let vars = [("TERM", "screen-256color"), ("TMUX", "/tmp/t,1,0")];
            let mut host = host(&vars, false);
            host.draw_inside(&tmux, "linux");
            host.question
        };
        for first in [
            "xterm-256color /dev/pts/7 100 C-b None",
            "xterm-kitty /dev/pts/7 100 C-a Invalid#1fff00000000",
            "tmux-256color /dev/pts/7 1001 C-b None",
        ] {
            assert_eq!(question(first, ""), Question::AroundTmux, "{first}");
        }
        for first in [
            // Another pane is in front, all of them get the same, or it is being
            // scrolled.
            "xterm-256color /dev/pts/7 000 C-b None",
            "xterm-256color /dev/pts/7 110 C-b None",
            "xterm-256color /dev/pts/7 101 C-b None",
            // It hands nothing on, or knows by itself.
            "xterm-256color /dev/pts/7 1000 C-b None",
            "xterm-256color /dev/pts/7 100on C-b None",
            // The end of the answer is for tmux.
            "xterm-256color /dev/pts/7 100 C-g None",
            "xterm-256color /dev/pts/7 100 C-b C-g",
            // It would be shown there, or nobody is there.
            "eterm-color /dev/pts/7 100 C-b None",
            "vt220 /dev/ttyS0 100 C-b None",
        ] {
            assert_eq!(question(first, ""), Question::Tmux, "{first}");
        }
        for key in ["M-]", "M-[", r"M-\\", "C-g"] {
            let first = "xterm-256color /dev/pts/7 100 C-b None";
            let bound = format!("bind-key    -T root      {key} next-window\n");
            assert_eq!(question(first, &bound), Question::Tmux, "{key}");
        }
        // And a console is one, whichever pane is in front of it.
        let first = "linux /dev/tty2 000 C-b None";
        assert_eq!(question(first, ""), Question::Nothing);
        assert!(Tmux::read("").is_none());
    }

    #[test]
    fn a_terminal_that_says_its_colors_by_number_says_dark_or_light() {
        for (says, light) in [
            ("0;15", true),
            ("0;default;15", true),
            ("12;7", true),
            ("15;0", false),
            ("7;8", false),
            ("15;default", false),
            ("default;default", false),
            ("", false),
        ] {
            let vars = [("TERM", "rxvt"), ("COLORFGBG", says)];
            let shades = host(&vars, false).shades;
            assert_eq!(shades.light().is_some(), light, "{says}");
        }
    }

    #[test]
    fn windows_own_console_gets_box_lines_every_color_and_no_faint() {
        // Command Prompt or PowerShell in the window Windows opens for them.
        assert_eq!(
            host(&[], true),
            Host {
                characters: GlyphSet::Console,
                colors: Colors::Truecolor,
                faint: false,
                italics: true,
                utf8: true,
                console: Some(Console::Windows),
                ask: false,
                // For when it is Windows Terminal after all.
                question: Question::All,
                shades: Shades::default(),
            }
        );
        // Anything that says what it is draws everything.
        for vars in [
            &[("WT_SESSION", "1d3c")][..],
            &[("TERM_PROGRAM", "vscode")],
            &[("TERM", "xterm-256color"), ("TERM_PROGRAM", "mintty")],
            &[("ConEmuANSI", "ON")],
        ] {
            let h = host(vars, true);
            assert_eq!(h.characters, GlyphSet::Unicode, "{vars:?}");
            assert!(h.faint, "{vars:?}");
            let asked = match vars[0].0 {
                "WT_SESSION" => Question::All,
                _ => Question::Nothing,
            };
            assert_eq!(h.question, asked, "{vars:?}");
        }
        // And one started from Windows Terminal is still itself.
        let vars = [("WT_SESSION", "1d3c"), ("TERM_PROGRAM", "vscode")];
        assert_eq!(host(&vars, true).question, Question::Nothing);
        let git_bash = [("WT_SESSION", "1d3c"), ("TERM", "xterm-256color")];
        assert_eq!(host(&git_bash, true).question, Question::All);
    }

    #[test]
    fn a_console_older_than_escape_sequences_has_sixteen_colors() {
        let on = |vars: &[(&str, &str)], no_escapes, sixteen| {
            Host::read(&Signs {
                env: &|var| {
                    let found = vars.iter().find(|(k, _)| *k == var);
                    found.map(|(_, v)| v.to_string())
                },
                os: "windows",
                device: "",
                utf8: None,
                no_lines: false,
                no_escapes,
                sixteen,
            })
        };
        let old = Host {
            characters: GlyphSet::Console,
            colors: Colors::Ansi16,
            faint: false,
            italics: true,
            utf8: true,
            console: Some(Console::OldWindows),
            ask: false,
            question: Question::Nothing,
            shades: Shades::default(),
        };
        // Windows 7 and 8, and Windows 10 in its first two years, which read
        // some of them and had no more colors.
        assert_eq!(on(&[], true, true), old);
        assert_eq!(on(&[], false, true), old);
        // A newer one that is set to be like those, and what is drawn over a
        // console there for want of anything better.
        assert_eq!(on(&[], true, false), old);
        assert_eq!(on(&[("TERM_PROGRAM", "vscode")], true, true), old);
        // ConEmu draws what it is asked to, wherever it runs.
        let conemu = on(&[("ConEmuANSI", "ON")], false, true);
        assert_eq!(conemu.console, None);
        // No more than it has, whatever the setting says.
        for asked in [Colors::Auto, Colors::Truecolor, Colors::Ansi256] {
            assert_eq!(asked.resolve(&old), Colors::Ansi16, "{asked:?}");
        }
        assert_eq!(Colors::None.resolve(&old), Colors::None);
    }

    #[test]
    fn a_terminal_without_color_gets_none_and_no_color_is_honored() {
        for (term, characters) in [
            ("vt100", GlyphSet::Vt100),
            ("vt220", GlyphSet::Vt100),
            ("vt420", GlyphSet::Vt100),
            ("vt52", GlyphSet::Ascii),
            ("dumb", GlyphSet::Ascii),
        ] {
            let h = host(&[("TERM", term)], false);
            assert_eq!(h.colors, Colors::None, "{term}");
            assert_eq!(h.characters, characters, "{term}");
        }
        let asked = host(
            &[
                ("TERM", "xterm-kitty"),
                ("KITTY_WINDOW_ID", "1"),
                ("NO_COLOR", "1"),
            ],
            false,
        );
        assert_eq!(asked.colors, Colors::None);
        assert_eq!(
            asked.characters,
            GlyphSet::Unicode,
            "only the colors were asked away"
        );
    }

    #[test]
    fn a_terminal_reading_bytes_rather_than_utf8_gets_the_vt100s_lines() {
        for (var, value) in [
            ("LANG", "C"),
            ("LC_ALL", "POSIX"),
            ("LC_CTYPE", "en_US.ISO-8859-1"),
        ] {
            let vars = [("TERM", "xterm-256color"), (var, value)];
            let h = host(&vars, false);
            assert_eq!(h.characters, GlyphSet::Vt100, "{var}={value}");
            assert!(
                h.ask,
                "{var}={value}: but that is only what the locale says"
            );
            // What the terminal says goes before what the locale does.
            let h = read("linux", "/dev/pts/3", &vars, Some(true));
            assert_eq!(h.characters, GlyphSet::Unicode, "{var}={value}");
            let h = read("linux", "/dev/pts/3", &vars, Some(false));
            assert_eq!(h.characters, GlyphSet::Vt100, "{var}={value}");
            assert!(!h.ask, "and it is asked once");
        }
        // LC_ALL wins over LANG, the way the C library reads them.
        let h = host(
            &[
                ("TERM", "xterm-256color"),
                ("LC_ALL", "en_US.UTF-8"),
                ("LANG", "C"),
            ],
            false,
        );
        assert_eq!(h.characters, GlyphSet::Unicode);
        // The older BSD console and plain ANSI read one byte as one character,
        // and have no VT100 in them.
        for term in ["cons25", "ansi"] {
            let h = host(&[("TERM", term), ("LANG", "en_US.UTF-8")], false);
            assert_eq!(
                (h.characters, h.colors),
                (GlyphSet::Ascii, Colors::Ansi16),
                "{term}"
            );
        }
    }

    #[test]
    fn only_what_would_answer_is_asked() {
        // One that has said what it is, whatever the locale: it reads UTF-8.
        let kitty = host(&[("TERM", "xterm-kitty"), ("LANG", "C")], false);
        assert!(!kitty.ask);
        for term in ["dumb", "vt52"] {
            assert!(!host(&[("TERM", term)], false).ask, "{term}");
        }
        assert!(
            !host(&[("LANG", "C")], true).ask,
            "Windows says it all already"
        );
        let free = [("TERM", "xterm"), ("LANG", "C")];
        assert!(
            !read("freebsd", "/dev/ttyv3", &free, None).ask,
            "FreeBSD's console hears no question"
        );
        assert!(read("freebsd", "/dev/pts/0", &free, None).ask);
    }

    #[test]
    fn the_setting_wins_over_what_was_found() {
        let linux = host(&[("TERM", "linux")], false);
        assert_eq!(Colors::Auto.resolve(&linux), Colors::Ansi16);
        assert_eq!(Colors::Truecolor.resolve(&linux), Colors::Truecolor);
        assert_eq!(GlyphSet::Auto.resolve(&linux), GlyphSet::Console);
        assert_eq!(GlyphSet::Unicode.resolve(&linux), GlyphSet::Unicode);
        for value in ["auto", "truecolor", "256", "16", "none"] {
            let c = Colors::parse(value).expect(value);
            assert_eq!(c.name(), value, "round trips");
        }
        assert_eq!(Colors::parse("24bit"), Some(Colors::Truecolor));
        assert_eq!(Colors::parse("lots"), None);
    }
}
