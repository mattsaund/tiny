//! The terminal itself: taking it over, writing each frame to it, and handing
//! it back.
//!
//! # Three ways of drawing a frame
//!
//! A terminal of this century reads what `crossterm` writes, and that is what
//! it gets. An older one, or a console the system draws itself, reads less of
//! it than it seems: to OpenBSD's, the way `crossterm` spells red is a request
//! for bold. So a terminal with sixteen colors or none, or one that
//! does not read UTF-8, is written to the way a VT100 was, with each thing that
//! came later in the oldest spelling it has, see [`Plain`]. Every terminal
//! reads that, the modern ones too.
//!
//! And Windows' console, until 2017, is not written to at all. It is drawn on
//! through the system, see `cells`.
//!
//! # A screen of its own, if there is one
//!
//! Most terminals keep a second screen for programs like this, and bring the
//! shell's back when it is given up. The consoles of the BSDs have only the
//! one, and ignore being asked for another. So tiny clears what it takes, or
//! old text would show through wherever it draws nothing, and clears it again
//! as it leaves, for the shell to carry on from the top of an empty screen
//! rather than from the middle of tiny's.
//!
//! # Asking the terminal
//!
//! Two things are worth asking, where they are in doubt, and one question
//! answers both: where is the cursor? After a character of two bytes it has
//! moved one column in a terminal that reads UTF-8, and two in one that reads
//! bytes. Sent as far down and to the right as it will go, it is in the last
//! corner, which is the size of a terminal on a serial line: the system has no
//! way to know that one, and says it is nothing by nothing.
//!
//! What its colors are is asked as well, before anything else is, so that what
//! would show the question is cleared of it. The answer is `input`'s to hear,
//! whenever it comes.

use std::io::{self, IsTerminal, Stdout, Write};
use std::sync::atomic::{AtomicBool, Ordering};

use crossterm::cursor::{MoveTo, SetCursorStyle, Show};
use crossterm::event::{
    DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
};
use crossterm::style::{Attribute, SetAttribute};
use crossterm::terminal::{Clear, EnterAlternateScreen, LeaveAlternateScreen};
use crossterm::{execute, queue};
use ratatui::backend::{Backend, ClearType, CrosstermBackend, WindowSize};
use ratatui::buffer::Cell;
use ratatui::layout::{Position, Size};
use ratatui::style::{Color, Modifier};

use crate::config::{Colors, Console, Host, Question};
use crate::input;
use crate::text::ascii;

#[cfg(windows)]
mod cells;

#[cfg(windows)]
pub use cells::{has_sixteen_colors, reads_escapes, shades};

/// The terminal, as `main` draws on it.
pub type Terminal = ratatui::Terminal<Screen>;

/// What a terminal is taken to measure when nobody can say: what they have
/// measured since before there were windows to put one in.
const USUAL: Size = Size {
    width: 80,
    height: 24,
};

/// Whether what came after the VT100 can be asked for: another screen, the
/// mouse, a paste in one piece, no cursor. Every terminal ignores what it does
/// not know of them but one, DragonFly's console, which prints the rest of it.
/// And an older Windows has to be asked in another way for all of it.
static ASKING: AtomicBool = AtomicBool::new(true);

fn asking() -> bool {
    ASKING.load(Ordering::Relaxed)
}

/// Take the terminal over: every key as it is pressed, the mouse, a screen of
/// its own where there is one, and nothing on it.
///
/// Whatever is asked for here and not understood is ignored by the terminal,
/// so it is all asked for nearly everywhere, see [`ASKING`], but for the first:
/// with no terminal to read keys from, or to draw on, there is nothing to be
/// done.
pub fn take(host: &Host) -> io::Result<Terminal> {
    if !io::stdout().is_terminal() {
        return Err(io::Error::other("the output goes somewhere else"));
    }
    let asking = !matches!(host.console, Some(Console::Syscons | Console::OldWindows));
    ASKING.store(asking, Ordering::Relaxed);
    crossterm::terminal::enable_raw_mode()?;
    hand_back_on_panic();
    #[cfg(target_os = "redox")]
    complaints::put_aside();
    #[cfg(windows)]
    if host.console == Some(Console::OldWindows) {
        cells::take().inspect_err(|_| hand_back())?;
        // Asked of the system, as it is on every Windows.
        let _ = execute!(io::stdout(), EnableMouseCapture);
    }
    begin(host).inspect_err(|_| hand_back())
}

/// The rest of [`take`], any of which may fail with the terminal half taken.
fn begin(host: &Host) -> io::Result<Terminal> {
    let mut out = io::stdout();
    if host.question != Question::Nothing {
        TELLING.store(cfg!(unix), Ordering::Relaxed);
        input::ask_shades(host.question);
    }
    if asking() {
        // Cleared in the terminal's own color, not one the shell was left in:
        // after a `color f0` in Windows' console that was white, with everything
        // tiny writes on black. The shell's is its own again on its own screen.
        execute!(out, EnterAlternateScreen, SetAttribute(Attribute::Reset))?;
    }
    let mut terminal = ratatui::Terminal::new(Screen::new())?;
    terminal.clear()?;
    if !asking() {
        return Ok(terminal);
    }
    // Wheel events only reach a program that asks for them. Without this the
    // terminal translates a notch into three arrow keys of its own, which is
    // why scrolling used to jump. And a paste from the terminal's own paste
    // key arrives as one piece, rather than as keys typed so fast that
    // auto-indent indents each line a little more than the last. Windows keeps
    // that to itself, and `input` has to find out. Best-effort, both: a terminal
    // without them is perfectly usable from the keyboard.
    let _ = execute!(out, EnableMouseCapture);
    let _ = execute!(out, EnableBracketedPaste);
    Ok(terminal)
}

/// Whether the terminal has been asked to say when its colors change, see
/// `input`.
static TELLING: AtomicBool = AtomicBool::new(false);

/// Whether the cursor has been given a shape that has to be taken back.
static SHAPED: AtomicBool = AtomicBool::new(false);

/// Give the cursor the shape the settings ask for. A console has one shape, and
/// prints the last letter of the request; it is not asked.
pub fn shape_cursor(style: SetCursorStyle, host: &Host) {
    #[cfg(windows)]
    if host.console == Some(Console::OldWindows) {
        // A quarter of the row is what it usually has. There is no upright one,
        // and whether it blinks is a setting of Windows'.
        let height = match style {
            SetCursorStyle::SteadyBlock | SetCursorStyle::BlinkingBlock => 100,
            _ => 25,
        };
        let _ = cells::shape_cursor(height);
        return;
    }
    if host.console.is_none() || host.console == Some(Console::Windows) {
        SHAPED.store(true, Ordering::Relaxed);
        let _ = execute!(io::stdout(), style);
    }
}

/// Hand the terminal back as it was found, or as near as it allows.
///
/// Safe to call when little of it was taken: each is a request to stop
/// something, and one to stop what never started is ignored.
pub fn hand_back() {
    let mut out = io::stdout();
    #[cfg(windows)]
    if cells::give_back() {
        let _ = execute!(out, DisableMouseCapture);
        let _ = crossterm::terminal::disable_raw_mode();
        return;
    }
    // The terminal's own cursor, whatever shape tiny was asked for.
    if SHAPED.swap(false, Ordering::Relaxed) {
        let _ = queue!(out, SetCursorStyle::DefaultUserShape);
    }
    if asking() {
        let _ = queue!(out, DisableBracketedPaste, DisableMouseCapture);
    }
    if TELLING.swap(false, Ordering::Relaxed) {
        let _ = out.write_all(b"\x1b[?2031l");
    }
    // Cleared before the shell's screen is asked for, not after: where there is
    // one, this clears tiny's, and where there is not, it clears the only one.
    let _ = queue!(
        out,
        Clear(crossterm::terminal::ClearType::All),
        MoveTo(0, 0)
    );
    if asking() {
        let _ = queue!(out, LeaveAlternateScreen, Show);
    }
    let _ = out.flush();
    let _ = crossterm::terminal::disable_raw_mode();
    #[cfg(target_os = "redox")]
    complaints::take_back();
}

/// The error stream, which on Redox is not only tiny's: the C library writes
/// there as well, whatever it thinks of a program, and that would be on the
/// screen in the middle of what tiny draws. So it goes nowhere until then.
#[cfg(target_os = "redox")]
mod complaints {
    use std::fs::File;
    use std::io::{self, IsTerminal};
    use std::os::fd::AsRawFd;
    use std::sync::atomic::{AtomicI32, Ordering};

    /// The stream as it was, while it goes nowhere.
    static KEPT: AtomicI32 = AtomicI32::new(-1);

    /// Not where somebody has it written to a file.
    pub fn put_aside() {
        if !io::stderr().is_terminal() || KEPT.load(Ordering::Relaxed) != -1 {
            return;
        }
        let Ok(nowhere) = File::options().write(true).open("/dev/null") else {
            return;
        };
        // SAFETY: these take any numbers, and `nowhere` is open.
        unsafe {
            let kept = libc::fcntl(2, libc::F_DUPFD_CLOEXEC, 3);
            if kept != -1 {
                KEPT.store(kept, Ordering::Relaxed);
                libc::dup2(nowhere.as_raw_fd(), 2);
            }
        }
    }

    pub fn take_back() {
        let kept = KEPT.swap(-1, Ordering::Relaxed);
        if kept != -1 {
            // SAFETY: as above, and nobody else has `kept`.
            unsafe {
                libc::dup2(kept, 2);
                libc::close(kept);
            }
        }
    }
}

/// Hand the terminal back if tiny panics, before the panic says why: otherwise
/// the message goes to a screen that is about to vanish, and the shell is left
/// with a terminal that still reports the mouse.
fn hand_back_on_panic() {
    let next = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        hand_back();
        next(info);
    }));
}

/// Ask the terminal whether it reads UTF-8, see the module docs. `None` when it
/// will not say, which takes two seconds to be sure of, so it is only asked
/// where the guess is in doubt, see [`Host::ask`].
///
/// Typing while it is asked is kept, and read as keys afterwards.
pub fn reads_utf8() -> Option<bool> {
    let mut out = io::stdout();
    out.write_all("\r\u{e9}".as_bytes()).ok()?;
    let at = input::cursor();
    // Gone before anybody sees it.
    let _ = execute!(
        out,
        MoveTo(0, 0),
        Clear(crossterm::terminal::ClearType::All)
    );
    match at?.0 {
        1 => Some(true),
        2 => Some(false),
        _ => None,
    }
}

/// Ask the terminal how big it is: send the cursor further than there is
/// screen, and ask where it came to rest.
fn corner() -> Option<Size> {
    execute!(io::stdout(), MoveTo(998, 998)).ok()?;
    let (column, row) = input::cursor()?;
    (column > 0 && row > 0).then_some(Size {
        width: column + 1,
        height: row + 1,
    })
}

/// What tiny draws its frames on.
pub struct Screen {
    modern: CrosstermBackend<Stdout>,
    /// How to write to a terminal that is not up to what `modern` writes.
    plain: Option<Plain>,
    /// The size, where the system does not know it.
    asked: Option<Size>,
    /// Where the cursor was last put.
    cursor: Position,
    /// What each row has in the last column, for [`and_edges`].
    #[cfg(windows)]
    edges: Vec<Cell>,
}

impl Screen {
    fn new() -> Self {
        // Nothing by nothing is what a serial line says, and what some
        // programs that run others in a terminal forget to change.
        let asked = match crossterm::terminal::size() {
            Ok((width, height)) if width > 0 && height > 0 => None,
            _ => Some(corner().unwrap_or(USUAL)),
        };
        Self {
            modern: CrosstermBackend::new(io::stdout()),
            plain: None,
            asked,
            cursor: Position::ORIGIN,
            #[cfg(windows)]
            edges: Vec::new(),
        }
    }

    /// Write the next frame, and those after it, in a way `host` reads, with
    /// no more than `colors`. Asked for before every frame, since the setting
    /// can change between two of them.
    pub fn suit(&mut self, host: &Host, colors: Colors) {
        self.plain = Plain::for_host(host, colors);
    }
}

impl Backend for Screen {
    type Error = io::Error;

    fn draw<'a, I>(&mut self, content: I) -> io::Result<()>
    where
        I: Iterator<Item = (u16, u16, &'a Cell)>,
    {
        #[cfg(windows)]
        if cells::taken() {
            return cells::draw(content);
        }
        let Some(plain) = self.plain else {
            #[cfg(windows)]
            let content = and_edges(content, self.size()?.width, &mut self.edges);
            return self.modern.draw(content);
        };
        let size = self.size()?;
        let corner = (size.width.saturating_sub(1), size.height.saturating_sub(1));
        let frame = plain.spell(content, Some(corner));
        io::stdout().write_all(&frame)
    }

    fn hide_cursor(&mut self) -> io::Result<()> {
        #[cfg(windows)]
        if cells::taken() {
            return cells::show_cursor(false);
        }
        if asking() {
            return self.modern.hide_cursor();
        }
        // Where it cannot be hidden it goes to the one place nothing is ever
        // drawn.
        let Size { width, height } = self.size()?;
        let corner = MoveTo(width.saturating_sub(1), height.saturating_sub(1));
        execute!(io::stdout(), corner)
    }

    /// Never an error. ratatui asks for this once more as it goes, and where it
    /// fails says so to a terminal that may be what is gone, which is a panic.
    /// Whatever is written next fails as well, and is heard.
    fn show_cursor(&mut self) -> io::Result<()> {
        #[cfg(windows)]
        if cells::taken() {
            let _ = cells::show_cursor(true);
            return Ok(());
        }
        if asking() {
            let _ = self.modern.show_cursor();
        }
        Ok(())
    }

    /// Where it was put, rather than where the terminal says it is: ratatui
    /// wants to know whenever the window changes size, and asking means waiting
    /// for the answer. FreeBSD's console gives none, and would have ended tiny.
    fn get_cursor_position(&mut self) -> io::Result<Position> {
        Ok(self.cursor)
    }

    fn set_cursor_position<P: Into<Position>>(&mut self, position: P) -> io::Result<()> {
        self.cursor = position.into();
        #[cfg(windows)]
        if cells::taken() {
            return cells::move_cursor(self.cursor);
        }
        self.modern.set_cursor_position(self.cursor)
    }

    fn clear(&mut self) -> io::Result<()> {
        self.clear_region(ClearType::All)
    }

    /// Nobody asks for anything but all of it.
    fn clear_region(&mut self, clear_type: ClearType) -> io::Result<()> {
        #[cfg(windows)]
        if cells::taken() {
            return cells::clear();
        }
        #[cfg(windows)]
        self.edges.clear();
        self.modern.clear_region(clear_type)
    }

    fn size(&self) -> io::Result<Size> {
        // The system's word first, even where it had none at the start: it
        // may have been told since, with `stty`.
        match self.modern.size() {
            Ok(size) if size.width > 0 && size.height > 0 => Ok(size),
            found => self.asked.map_or(found, Ok),
        }
    }

    fn window_size(&mut self) -> io::Result<WindowSize> {
        self.modern.window_size()
    }

    fn flush(&mut self) -> io::Result<()> {
        Backend::flush(&mut self.modern)
    }
}

/// `content`, and in every row that is drawn right up to the last of `width` columns
/// that one as well, which `edges` keeps from the frames before.
///
/// A terminal that is not Windows' own gets everything by way of Windows' console, and
/// the one of Windows 10 clears a row to its end where blanks were drawn up to just
/// before that. So the frame around everything lost its right side.
#[cfg(any(windows, test))]
fn and_edges<'a: 'b, 'b>(
    content: impl Iterator<Item = (u16, u16, &'a Cell)>,
    width: u16,
    edges: &'b mut Vec<Cell>,
) -> impl Iterator<Item = (u16, u16, &'b Cell)> {
    use unicode_width::UnicodeWidthStr;

    let content: Vec<_> = content.collect();
    for &(x, y, cell) in &content {
        let y = usize::from(y);
        if x + 1 == width {
            edges.resize(edges.len().max(y + 1), Cell::EMPTY);
            edges[y] = cell.clone();
        }
    }
    let edges = &*edges;
    content.into_iter().flat_map(move |(x, y, cell)| {
        let up_to = x + cell.symbol().width() as u16;
        let edge = edges.get(usize::from(y)).filter(|_| up_to + 1 == width);
        [(x, y, cell)]
            .into_iter()
            .chain(edge.map(|edge| (width - 1, y, edge)))
    })
}

/// A frame written the way a VT100 reads it, and every terminal since.
///
/// - Every change of style starts from nothing (`0`) and says all of it, since
///   the codes that take one thing off again came later, and not everywhere.
/// - The sixteen colors are `30` to `37`. The bright eight are `90` to `97` on
///   a terminal emulator, and bold on a console, where that is what bright is:
///   NetBSD's knows nothing else.
/// - Where UTF-8 is not read, lines are drawn with the VT100's own set, see
///   [`crate::text::ascii`]. [`crate::ui`] has left nothing else past ASCII.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Plain {
    /// Bright is bold, and there are no bright backgrounds, italics or
    /// anything else a console has no second font for.
    console: bool,
    /// Whether UTF-8 is read.
    utf8: bool,
}

impl Plain {
    /// How to write to `host` in `colors`, if not the way `crossterm` does.
    fn for_host(host: &Host, colors: Colors) -> Option<Self> {
        // Windows' own console is spoken to through the system, and reads
        // everything that says.
        let console = matches!(
            host.console,
            Some(Console::Linux | Console::FreeBsd | Console::Wscons | Console::Syscons)
        );
        let few = matches!(colors, Colors::Ansi16 | Colors::None);
        ((few || console || !host.utf8) && !cfg!(windows)).then_some(Self {
            console,
            utf8: host.utf8,
        })
    }

    /// The bytes that draw `content`. Nothing is written in the last `corner`:
    /// a terminal that moves on to the next line as soon as one is full would
    /// scroll the whole screen up to make room for it.
    fn spell<'a>(
        self,
        content: impl Iterator<Item = (u16, u16, &'a Cell)>,
        corner: Option<(u16, u16)>,
    ) -> Vec<u8> {
        let mut out = Vec::with_capacity(4096);
        let mut next = None;
        let mut style = String::new();
        let mut lines = false;
        for (x, y, cell) in content {
            if Some((x, y)) == corner {
                continue;
            }
            if next != Some((x, y)) {
                let _ = write!(out, "\x1b[{};{}H", y + 1, x + 1);
            }
            // Right only for a character of one column, and after any other
            // the next one is further along, so it is placed by itself.
            next = Some((x + 1, y));
            let wanted = self.style(cell);
            if wanted != style {
                let _ = write!(out, "\x1b[{wanted}m");
                style = wanted;
            }
            for c in cell.symbol().chars() {
                let letter = ascii::line(c).filter(|_| !self.utf8);
                if letter.is_some() != lines {
                    lines = !lines;
                    out.extend_from_slice(if lines { b"\x1b(0" } else { b"\x1b(B" });
                }
                let mut utf8 = [0; 4];
                out.extend_from_slice(letter.unwrap_or(c).encode_utf8(&mut utf8).as_bytes());
            }
        }
        if lines {
            out.extend_from_slice(b"\x1b(B");
        }
        out.extend_from_slice(b"\x1b[0m");
        out
    }

    /// Everything about how `cell` looks, as what goes between `ESC [` and `m`.
    fn style(self, cell: &Cell) -> String {
        let mut codes = String::from("0");
        let bold_for_bright = self.console && matches!(sixteen(cell.fg), Some((_, true)));
        for (modifier, code, everywhere) in [
            (Modifier::BOLD, ";1", true),
            (Modifier::DIM, ";2", true),
            (Modifier::ITALIC, ";3", false),
            (Modifier::UNDERLINED, ";4", true),
            (Modifier::REVERSED, ";7", true),
            (Modifier::CROSSED_OUT, ";9", false),
        ] {
            let asked = cell.modifier.contains(modifier) && (everywhere || !self.console);
            if asked || (modifier == Modifier::BOLD && bold_for_bright) {
                codes.push_str(code);
            }
        }
        for (color, on_text) in [(cell.fg, true), (cell.bg, false)] {
            // Ten more for what is behind the text than for the text.
            let base = if on_text { 30 } else { 40 };
            let said = match (sixteen(color), color) {
                (Some((n, true)), _) if !self.console => format!(";{}", base + 60 + n),
                (Some((n, _)), _) => format!(";{}", base + n),
                (None, Color::Indexed(n)) => format!(";{};5;{n}", base + 8),
                (None, Color::Rgb(r, g, b)) => format!(";{};2;{r};{g};{b}", base + 8),
                (None, _) => continue,
            };
            codes.push_str(&said);
        }
        codes
    }
}

/// The colors of `cell` as a Windows console numbers them, which is the text's
/// and sixteen times what is behind it. `usual` is the number of its own, for
/// where no color is asked for.
#[cfg(any(windows, test))]
fn attribute(cell: &Cell, usual: u16) -> u16 {
    // It has them in the order of their bits, red last, where every terminal has
    // red first.
    let number = |color: Color, usual: u16| match sixteen(color) {
        Some((n, bright)) => (n & 1) << 2 | (n & 2) | n >> 2 | u16::from(bright) << 3,
        None => usual,
    };
    let mut behind = number(cell.bg, usual >> 4 & 15);
    // Neither of its blues can be read on black, as they can on white. Its dark
    // cyan can, and is next to them. The text's usual color is whatever somebody
    // has set it to.
    let light = matches!(behind, 7 | 10 | 11 | 14 | 15);
    let mut text = match (number(cell.fg, usual & 15), cell.fg) {
        (1 | 9, color) if color != Color::Reset && !light => 3,
        (n, _) => n,
    };
    // Bold is bright there, as on every console with one font.
    if cell.modifier.contains(Modifier::BOLD) {
        text |= 8;
    }
    // Somebody may have the colors in another order, and the text's own where
    // gray is. A bar of that behind it would hide it.
    if text == behind && cell.fg == Color::Reset && cell.bg != Color::Reset {
        text ^= 8;
    }
    if cell.modifier.contains(Modifier::REVERSED) {
        std::mem::swap(&mut text, &mut behind);
    }
    behind << 4 | text
}

/// Which of the eight colors `color` is, if it is one of the sixteen, and
/// whether it is the bright one.
fn sixteen(color: Color) -> Option<(u16, bool)> {
    let n = match color {
        Color::Black => 0,
        Color::Red => 1,
        Color::Green => 2,
        Color::Yellow => 3,
        Color::Blue => 4,
        Color::Magenta => 5,
        Color::Cyan => 6,
        Color::Gray => 7,
        Color::DarkGray => 8,
        Color::LightRed => 9,
        Color::LightGreen => 10,
        Color::LightYellow => 11,
        Color::LightBlue => 12,
        Color::LightMagenta => 13,
        Color::LightCyan => 14,
        Color::White => 15,
        Color::Indexed(n @ 0..=15) => n.into(),
        Color::Indexed(_) | Color::Rgb(..) | Color::Reset => return None,
    };
    Some((n % 8, n >= 8))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::buffer::Buffer;
    use ratatui::layout::Rect;
    use ratatui::style::Style;

    const EMULATOR: Plain = Plain {
        console: false,
        utf8: true,
    };
    const CONSOLE: Plain = Plain {
        console: true,
        utf8: true,
    };
    const BYTES: Plain = Plain {
        console: true,
        utf8: false,
    };

    /// What `plain` writes for a screen of `width` by 2 with `text` on its
    /// first line in `style`, and nothing on the second.
    fn written(plain: Plain, width: u16, text: &str, style: Style) -> String {
        let mut buf = Buffer::empty(Rect::new(0, 0, width, 2));
        buf.set_string(0, 0, text, style);
        let first_line = buf
            .content
            .iter()
            .take(width.into())
            .enumerate()
            .map(|(x, cell)| (x as u16, 0, cell));
        String::from_utf8(plain.spell(first_line, Some((width - 1, 1)))).expect("text")
    }

    #[test]
    fn colors_are_spelled_the_way_a_console_reads_them() {
        let red = Style::new().fg(Color::Red);
        assert_eq!(
            written(CONSOLE, 2, "ab", red),
            "\x1b[1;1H\x1b[0;31mab\x1b[0m",
            "and not 38;5;1, which OpenBSD's takes for bold"
        );
        // Bright is a color of its own in an emulator, and bold on a console.
        for (color, emulator, console) in [
            (Color::LightRed, "0;91", "0;1;31"),
            (Color::DarkGray, "0;90", "0;1;30"),
            (Color::White, "0;97", "0;1;37"),
        ] {
            let style = Style::new().fg(color);
            for (plain, codes) in [(EMULATOR, emulator), (CONSOLE, console)] {
                let said = written(plain, 1, "a", style);
                assert_eq!(said, format!("\x1b[1;1H\x1b[{codes}ma\x1b[0m"), "{color:?}");
            }
        }
        let bar = Style::new().fg(Color::Black).bg(Color::LightCyan);
        assert!(written(EMULATOR, 1, "a", bar).contains("\x1b[0;30;106m"));
        assert!(written(CONSOLE, 1, "a", bar).contains("\x1b[0;30;46m"));
        // A terminal can read bytes and have every color all the same.
        let soft = Style::new().fg(Color::Indexed(139)).bg(Color::Rgb(1, 2, 3));
        assert!(written(EMULATOR, 1, "a", soft).contains("\x1b[0;38;5;139;48;2;1;2;3m"));
    }

    #[test]
    fn the_edge_is_drawn_again_with_what_is_next_to_it() {
        let mut buf = Buffer::empty(Rect::new(0, 0, 5, 2));
        buf.set_string(0, 0, "abcd|", Style::new());
        buf.set_string(0, 1, "ab\u{65e5}|", Style::new());
        let mut edges = Vec::new();
        let mut drawn = |cells: &[(u16, u16)]| {
            let cells = cells.iter().map(|&(x, y)| (x, y, &buf[(x, y)]));
            and_edges(cells, 5, &mut edges)
                .map(|(x, y, cell)| format!("{x},{y}{}", cell.symbol()))
                .collect::<Vec<_>>()
                .join(" ")
        };
        assert_eq!(drawn(&[(3, 0)]), "3,0d", "what it is nobody knows yet");
        assert_eq!(drawn(&[(4, 0), (4, 1)]), "4,0| 4,1|");
        assert_eq!(drawn(&[(1, 0), (2, 0), (0, 1)]), "1,0b 2,0c 0,1a");
        assert_eq!(drawn(&[(3, 0), (1, 1)]), "3,0d 4,0| 1,1b");
        assert_eq!(drawn(&[(2, 1)]), "2,1\u{65e5} 4,1|", "one of two columns");
    }

    #[test]
    fn a_style_is_said_whole_and_only_when_it_changes() {
        let bold = Modifier::BOLD | Modifier::UNDERLINED | Modifier::ITALIC;
        let mut buf = Buffer::empty(Rect::new(0, 0, 4, 1));
        buf.set_string(0, 0, "ab", Style::new().add_modifier(bold));
        buf.set_string(2, 0, "cd", Style::new());
        let cells = |plain: Plain| {
            let all = buf.content.iter().enumerate();
            let bytes = plain.spell(all.map(|(x, cell)| (x as u16, 0, cell)), None);
            String::from_utf8(bytes).unwrap()
        };
        assert_eq!(cells(EMULATOR), "\x1b[1;1H\x1b[0;1;3;4mab\x1b[0mcd\x1b[0m");
        assert_eq!(
            cells(CONSOLE),
            "\x1b[1;1H\x1b[0;1;4mab\x1b[0mcd\x1b[0m",
            "a console has no italics"
        );
    }

    #[test]
    fn lines_are_the_vt100s_where_utf8_is_not_read() {
        let line = "\u{2502}a\u{2500}\u{2510}b";
        assert_eq!(
            written(BYTES, 5, line, Style::new()),
            "\x1b[1;1H\x1b[0m\x1b(0x\x1b(Ba\x1b(0qk\x1b(Bb\x1b[0m"
        );
        assert_eq!(
            written(CONSOLE, 5, line, Style::new()),
            format!("\x1b[1;1H\x1b[0m{line}\x1b[0m")
        );
        // Left on, the shell's prompt would be drawn in lines.
        assert!(written(BYTES, 1, "\u{2502}", Style::new()).ends_with("\x1b(B\x1b[0m"));
    }

    #[test]
    fn the_last_corner_is_left_alone() {
        let mut buf = Buffer::empty(Rect::new(0, 0, 2, 2));
        buf.set_string(0, 0, "ab", Style::new());
        buf.set_string(0, 1, "cd", Style::new());
        let cells = buf.content.iter().enumerate();
        let cells = cells.map(|(i, cell)| (i as u16 % 2, i as u16 / 2, cell));
        let said = String::from_utf8(EMULATOR.spell(cells, Some((1, 1)))).unwrap();
        assert_eq!(said, "\x1b[1;1H\x1b[0mab\x1b[2;1Hc\x1b[0m");
    }

    #[test]
    fn an_older_windows_has_its_own_numbers_for_the_colors() {
        // Gray on black, which Command Prompt has, and PowerShell's white on
        // blue.
        let (command, shell) = (0x07, 0x1f);
        let cell = |style: Style| {
            let mut cell = Cell::default();
            cell.set_style(style);
            cell
        };
        let plain = cell(Style::new());
        assert_eq!(attribute(&plain, command), 0x07);
        assert_eq!(attribute(&plain, shell), 0x1f);
        for (color, number) in [
            (Color::Black, 0),
            (Color::Red, 4),
            (Color::Green, 2),
            (Color::Yellow, 6),
            (Color::Cyan, 3),
            (Color::Gray, 7),
            (Color::DarkGray, 8),
            (Color::LightRed, 12),
            (Color::White, 15),
        ] {
            let text = attribute(&cell(Style::new().fg(color)), command);
            assert_eq!(text, number, "{color:?}");
            let behind = attribute(&cell(Style::new().bg(color)), command);
            assert_eq!(behind >> 4, number, "{color:?}");
        }
        // Text in either blue is cyan, to be read, but for what it is by itself.
        for (blue, number) in [(Color::Blue, 1), (Color::LightBlue, 9)] {
            let both = cell(Style::new().fg(blue).bg(blue));
            assert_eq!(attribute(&both, command), number * 16 + 3, "{blue:?}");
        }
        assert_eq!(attribute(&plain, 0x71), 0x71);
        // On white they can be read as they are.
        let blue = cell(Style::new().fg(Color::Blue));
        assert_eq!(attribute(&blue, command), 0x03);
        assert_eq!(attribute(&blue, 0xf0), 0xf1);
        let bold = Style::new().add_modifier(Modifier::BOLD);
        assert_eq!(attribute(&cell(bold), command), 0x0f);
        let reversed = Style::new().add_modifier(Modifier::REVERSED);
        assert_eq!(attribute(&cell(reversed), command), 0x70);
        // And no text is lost on a bar of its own color.
        let bar = Style::new().bg(Color::Gray);
        assert_eq!(attribute(&cell(bar), command), 0x7f);
        assert_eq!(attribute(&cell(bar), 0xf0), 0x70);
    }

    #[test]
    fn only_a_terminal_that_needs_it_is_written_to_plainly() {
        let modern = Host::default();
        assert_eq!(Plain::for_host(&modern, Colors::Truecolor), None);
        assert_eq!(Plain::for_host(&modern, Colors::Ansi256), None);
        if cfg!(windows) {
            return;
        }
        for colors in [Colors::Ansi16, Colors::None] {
            assert_eq!(Plain::for_host(&modern, colors), Some(EMULATOR));
        }
        let openbsd = Host {
            utf8: false,
            console: Some(Console::Wscons),
            ..modern
        };
        assert_eq!(Plain::for_host(&openbsd, Colors::Ansi16), Some(BYTES));
        assert_eq!(
            Plain::for_host(&openbsd, Colors::Truecolor),
            Some(BYTES),
            "whatever the setting says, it reads no more than it does"
        );
        let dragonfly = Host {
            console: Some(Console::Syscons),
            ..openbsd
        };
        assert_eq!(Plain::for_host(&dragonfly, Colors::Ansi16), Some(BYTES));
    }
}
