//! The finished frame, in what the terminal can show.
//!
//! Everything that draws does so in whatever color and style it likes: the
//! theme, the colors a grammar picked for code, git's colors in the browser,
//! faint text for what matters less. This is the one place that knows what
//! the terminal can show (see [`crate::config::host`]) and it brings every
//! cell of the finished frame down to that, so nothing that draws has to
//! know.
//!
//! Down, never up: a color the terminal has is left as it is, a 24-bit one
//! becomes the nearest of xterm's 256 or of the sixteen, and with no colors
//! at all every cell takes the terminal's own. Weight, underline and reverse
//! video are not colors and stay, which is what keeps a frame with no color
//! readable: tiny's own look says everything with them.
//!
//! # Said another way, not dropped
//!
//! Faint and dark gray are tiny's two ways of saying "this matters less",
//! and a terminal that lacks one of them has the other. Windows' own console
//! draws faint text at full strength, so there it becomes dark gray; asked
//! for no color, dark gray has nothing to be, so it becomes faint.
//!
//! On white, faint is next to nothing in some terminals: kitty leaves four
//! tenths of the black. So on a light background it is a gray that can be read.
//! And of the sixteen colors green, yellow, cyan and every bright one are as
//! good as white there, so code gets the ones that are not. Nor is dark gray
//! dark gray everywhere, see [`Shades::gray`](crate::config::Shades::gray).
//!
//! Two are left out where a terminal makes something else of them. Italics are
//! a selection in GNU screen, and in Windows' own console bold is bright, which
//! on white is paler than the rest.
//!
//! # Characters too
//!
//! A terminal that reads bytes rather than UTF-8 gets no character past ASCII
//! from here, whoever wrote it: a note, a file's name, what a program in the
//! terminal pane said. Each becomes one that the terminal has, see
//! [`crate::text::ascii`], so a line is as long as tiny thinks it is. A
//! console that does read it still draws from one font, with no character in
//! it two columns wide. FreeBSD's draws two question marks for one, and leaves
//! the second behind when the first is written over, so there those go too.

use ratatui::buffer::Buffer;
use ratatui::style::{Color, Modifier};
use unicode_width::UnicodeWidthStr;

use crate::config::{Colors, Console, GlyphSet, Host};
use crate::text::ascii;

/// Bring every cell in `buf` down to `colors`, and to what `host` can draw.
pub(super) fn fit(buf: &mut Buffer, colors: Colors, host: &Host) {
    if !host.utf8 {
        let lines = host.characters == GlyphSet::Vt100;
        fit_characters(buf, |symbol| ascii::in_bytes(symbol, lines));
    } else if matches!(
        host.console,
        Some(Console::Linux | Console::FreeBsd | Console::Sun)
    ) {
        fit_characters(buf, |symbol| {
            (symbol.width() > 1).then(|| ascii::in_bytes(symbol, false))?
        });
    }
    let faint = host.faint;
    let light = host.shades.light();
    let dark_gray = host.shades.gray(colors);
    // Fainter than the rest, and than what is dark gray already.
    let grays = light.map(|light| (light.faint(4.5).into(), light.faint(3.0).into()));
    let windows = matches!(host.console, Some(Console::Windows | Console::OldWindows));
    let mut lost = Modifier::empty();
    lost.set(Modifier::ITALIC, !host.italics);
    lost.set(Modifier::BOLD, windows && light.is_some());
    if matches!(colors, Colors::Truecolor | Colors::Auto)
        && faint
        && grays.is_none()
        && lost.is_empty()
    {
        return;
    }
    for cell in &mut buf.content {
        cell.modifier.remove(lost);
        // Its themes have the colors in any order, and black may be the white.
        if windows && light.is_some() && cell.fg == Color::Black && cell.bg == Color::Reset {
            cell.fg = Color::Reset;
        }
        if colors == Colors::None {
            if faint && cell.fg == Color::DarkGray {
                cell.modifier.insert(Modifier::DIM);
            }
        } else if !faint && cell.modifier.contains(Modifier::DIM) {
            cell.modifier.remove(Modifier::DIM);
            if cell.fg == Color::Reset {
                cell.fg = dark_gray;
            }
        } else if let Some((gray, lighter)) = grays
            && (cell.fg == Color::Reset || cell.fg == dark_gray)
            && cell.modifier.contains(Modifier::DIM)
            && !cell.modifier.contains(Modifier::REVERSED)
        {
            cell.modifier.remove(Modifier::DIM);
            cell.fg = if cell.fg == Color::Reset {
                gray
            } else {
                lighter
            };
        }
        // On a color of its own, or on the text's, it is as dark as it may be.
        let on_white = light.is_some()
            && cell.bg == Color::Reset
            && !cell.modifier.contains(Modifier::REVERSED);
        let mut color = fit_color(cell.fg, colors);
        if colors == Colors::Ansi16 && color != cell.fg {
            if on_white {
                color = darker(color);
            }
            if color == Color::DarkGray {
                color = dark_gray;
            }
        }
        cell.fg = color;
        cell.bg = fit_color(cell.bg, colors);
        cell.underline_color = fit_color(cell.underline_color, colors);
    }
}

/// Put what `instead` gives for a cell in its place, where it gives anything.
fn fit_characters(buf: &mut Buffer, instead: impl Fn(&str) -> Option<char>) {
    for i in 0..buf.content.len() {
        let symbol = buf.content[i].symbol();
        let Some(c) = instead(symbol) else {
            continue;
        };
        let wide = symbol.width() > 1;
        buf.content[i].set_char(c);
        // The column a wide character also took is one of its own now, and
        // goes on in the same colors.
        let style = buf.content[i].style();
        if wide && let Some(next) = buf.content.get_mut(i + 1) {
            next.set_style(style);
        }
    }
}

/// One color, brought down to `colors`.
fn fit_color(color: Color, colors: Colors) -> Color {
    match (colors, color) {
        (Colors::None, _) => Color::Reset,
        (Colors::Ansi256, Color::Rgb(r, g, b)) => Color::Indexed(nearest_256([r, g, b])),
        (Colors::Ansi16, Color::Rgb(r, g, b)) => nearest_16([r, g, b]),
        (Colors::Ansi16, Color::Indexed(n)) => match SIXTEEN.get(n as usize) {
            Some((named, _)) => *named,
            None => nearest_16(rgb_of_256(n)),
        },
        (_, other) => other,
    }
}

/// The sixteen, as xterm draws them. Every terminal draws them a little
/// differently, which is why they are only ever a last resort for a color
/// that has to come down this far.
const SIXTEEN: [(Color, [u8; 3]); 16] = [
    (Color::Black, [0, 0, 0]),
    (Color::Red, [205, 0, 0]),
    (Color::Green, [0, 205, 0]),
    (Color::Yellow, [205, 205, 0]),
    (Color::Blue, [0, 0, 238]),
    (Color::Magenta, [205, 0, 205]),
    (Color::Cyan, [0, 205, 205]),
    (Color::Gray, [229, 229, 229]),
    (Color::DarkGray, [127, 127, 127]),
    (Color::LightRed, [255, 0, 0]),
    (Color::LightGreen, [0, 255, 0]),
    (Color::LightYellow, [255, 255, 0]),
    (Color::LightBlue, [92, 92, 255]),
    (Color::LightMagenta, [255, 0, 255]),
    (Color::LightCyan, [0, 255, 255]),
    (Color::White, [255, 255, 255]),
];

/// The levels of each channel in xterm's 6 by 6 by 6 color cube.
const STEPS: [u8; 6] = [0, 95, 135, 175, 215, 255];

/// How far apart two colors look, roughly: green counts most and blue more
/// than red, the way eyes weigh them.
fn distance(a: [u8; 3], b: [u8; 3]) -> u32 {
    let d = |i: usize| (i32::from(a[i]) - i32::from(b[i])).unsigned_abs();
    2 * d(0).pow(2) + 4 * d(1).pow(2) + 3 * d(2).pow(2)
}

/// The nearest of xterm's 256: of its color cube and its gray ramp, never
/// the sixteen at the start, which every terminal draws differently.
fn nearest_256(c: [u8; 3]) -> u8 {
    let step = |v: u8| {
        (0..STEPS.len())
            .min_by_key(|&i| (i32::from(STEPS[i]) - i32::from(v)).unsigned_abs())
            .unwrap_or(0)
    };
    let (r, g, b) = (step(c[0]), step(c[1]), step(c[2]));
    let cube = (16 + 36 * r + 6 * g + b) as u8;
    let cube_rgb = [STEPS[r], STEPS[g], STEPS[b]];
    // The ramp's 24 grays run from 8 to 238, ten apart.
    let mean = (u32::from(c[0]) + u32::from(c[1]) + u32::from(c[2])) / 3;
    let i = (mean.saturating_sub(3) / 10).min(23) as u8;
    let level = 8 + 10 * i;
    if distance(c, [level; 3]) < distance(c, cube_rgb) {
        232 + i
    } else {
        cube
    }
}

/// The color one of xterm's 256 stands for.
fn rgb_of_256(n: u8) -> [u8; 3] {
    match n {
        0..=15 => SIXTEEN[n as usize].1,
        16..=231 => {
            let n = (n - 16) as usize;
            [STEPS[n / 36], STEPS[(n / 6) % 6], STEPS[n % 6]]
        }
        _ => [8 + 10 * (n - 232); 3],
    }
}

/// How far apart the strongest and the weakest channel of a color have to be
/// for it to be a color and not a gray.
const CHROMA: u8 = 28;

/// The one of the sixteen that says the same thing as `c`.
///
/// Not simply the nearest: the colors code is drawn in are soft ones, and the
/// nearest to nearly all of them is a gray, so code would lose its colors just
/// where it has the fewest. What a color says is its hue, so that is kept: a
/// soft green is green. A light one is the bright kind, which on a black
/// screen is also the kind that can be read.
fn nearest_16(c: [u8; 3]) -> Color {
    let [r, g, b] = c;
    let (most, least) = (r.max(g).max(b), r.min(g).min(b));
    if most - least < CHROMA {
        let grays = [Color::Black, Color::DarkGray, Color::Gray, Color::White];
        return SIXTEEN
            .iter()
            .filter(|(named, _)| grays.contains(named))
            .min_by_key(|(_, rgb)| distance(c, *rgb))
            .map_or(Color::Reset, |(named, _)| *named);
    }
    // A channel is in it when it is nearer the strongest than the weakest.
    let middle = least + (most - least) / 2;
    let light = u16::from(most) + u16::from(least) >= 240;
    let (plain, bright) = match (r > middle, g > middle, b > middle) {
        (true, false, false) => (Color::Red, Color::LightRed),
        (false, true, false) => (Color::Green, Color::LightGreen),
        (true, true, false) => (Color::Yellow, Color::LightYellow),
        (false, false, true) => (Color::Blue, Color::LightBlue),
        (true, false, true) => (Color::Magenta, Color::LightMagenta),
        _ => (Color::Cyan, Color::LightCyan),
    };
    if light { bright } else { plain }
}

/// The one of the sixteen to have in the place of `color` for text on white, in
/// any terminal's idea of them: the nearest in hue that is dark by itself.
fn darker(color: Color) -> Color {
    match color {
        Color::LightRed | Color::Yellow | Color::LightYellow => Color::Red,
        Color::LightMagenta => Color::Magenta,
        Color::Green | Color::LightGreen | Color::Cyan | Color::LightCyan | Color::LightBlue => {
            Color::Blue
        }
        Color::Gray | Color::White => Color::DarkGray,
        dark => dark,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Rgb, Shades};
    use ratatui::layout::Rect;
    use ratatui::style::Style;

    /// The colors of a terminal with this behind the text.
    fn behind(color: impl Into<Option<Rgb>>) -> Shades {
        Shades {
            background: color.into(),
            ..Shades::default()
        }
    }

    #[test]
    fn a_24_bit_color_comes_down_to_the_nearest_of_256() {
        assert_eq!(nearest_256([255, 0, 0]), 196, "the cube's red");
        assert_eq!(nearest_256([0, 0, 0]), 16, "the cube's black");
        assert_eq!(nearest_256([128, 128, 128]), 244, "a gray from the ramp");
        assert_eq!(nearest_256([95, 135, 175]), 67, "exactly in the cube");
        for n in 16..=255u8 {
            assert_eq!(nearest_256(rgb_of_256(n)), n, "each of the 256 is itself");
        }
    }

    #[test]
    fn and_to_the_nearest_of_sixteen() {
        assert_eq!(nearest_16([250, 10, 10]), Color::LightRed);
        assert_eq!(nearest_16([190, 20, 10]), Color::Red);
        // base16-ocean's text and its comments.
        assert_eq!(nearest_16([192, 197, 206]), Color::Gray);
        assert_eq!(nearest_16([101, 115, 126]), Color::DarkGray);
        assert_eq!(nearest_16([0, 0, 0]), Color::Black);
        assert_eq!(nearest_16([255, 255, 255]), Color::White);
        assert_eq!(
            fit_color(Color::Indexed(9), Colors::Ansi16),
            Color::LightRed
        );
        assert_eq!(
            fit_color(Color::Indexed(196), Colors::Ansi16),
            Color::LightRed
        );
    }

    #[test]
    fn a_soft_color_keeps_its_hue_on_a_terminal_with_sixteen() {
        // The rest of base16-ocean, what code is drawn in: the nearest of the
        // sixteen to most of these is a gray.
        for (soft, kept) in [
            ([180, 142, 173], Color::LightMagenta),
            ([163, 190, 140], Color::LightGreen),
            ([191, 97, 106], Color::LightRed),
            ([208, 135, 112], Color::LightRed),
            ([235, 203, 139], Color::LightYellow),
            ([150, 181, 180], Color::LightCyan),
            ([143, 161, 179], Color::LightBlue),
        ] {
            assert_eq!(nearest_16(soft), kept, "{soft:?}");
        }
        // And each of the sixteen is itself.
        for (named, rgb) in SIXTEEN {
            assert_eq!(nearest_16(rgb), named, "{named:?}");
        }
    }

    #[test]
    fn faint_text_is_a_gray_that_can_be_read_on_white() {
        let faint = |fg| Style::new().fg(fg).add_modifier(Modifier::DIM);
        let drawn = |style: Style, colors, background| {
            let mut buf = Buffer::empty(Rect::new(0, 0, 1, 1));
            buf.set_string(0, 0, "a", style);
            let host = Host {
                shades: behind(background),
                ..Host::default()
            };
            fit(&mut buf, colors, &host);
            (buf.content[0].fg, buf.content[0].modifier)
        };
        let white = Some(Rgb(255, 255, 255));
        let none = Modifier::empty();
        let gray = Color::Rgb(117, 117, 117);
        let (reset, truecolor) = (faint(Color::Reset), Colors::Truecolor);
        assert_eq!(drawn(reset, truecolor, white), (gray, none));
        let lighter = Color::Rgb(148, 148, 148);
        assert_eq!(
            drawn(faint(Color::DarkGray), truecolor, white),
            (lighter, none)
        );
        let sixteen = drawn(reset, Colors::Ansi16, white);
        assert_eq!(sixteen, (Color::DarkGray, none));
        // Everywhere else it is what the terminal makes of it, and so is a color.
        for background in [None, Some(Rgb(30, 30, 46))] {
            let kept = (Color::Reset, Modifier::DIM);
            assert_eq!(drawn(reset, truecolor, background), kept);
        }
        let green = drawn(faint(Color::Green), truecolor, white);
        assert_eq!(green, (Color::Green, Modifier::DIM));
        let picked = drawn(reset.reversed(), truecolor, white);
        assert_eq!(picked.1, Modifier::DIM | Modifier::REVERSED);
    }

    #[test]
    fn what_cannot_be_read_on_white_is_one_of_the_sixteen_that_can() {
        let drawn = |style: Style, background| {
            let mut buf = Buffer::empty(Rect::new(0, 0, 1, 1));
            buf.set_string(0, 0, "a", style);
            let host = Host {
                shades: behind(background),
                ..Host::default()
            };
            fit(&mut buf, Colors::Ansi16, &host);
            buf.content[0].fg
        };
        let white = Some(Rgb(242, 242, 242));
        // GitHub's light theme: words, texts, numbers, names and tags. And two
        // from others.
        for (color, on_white, on_black) in [
            ([167, 29, 93], Color::Red, Color::Red),
            ([24, 54, 145], Color::Blue, Color::Blue),
            ([0, 113, 151], Color::Blue, Color::Cyan),
            ([121, 93, 163], Color::Blue, Color::LightBlue),
            ([71, 117, 66], Color::Blue, Color::Green),
            ([181, 137, 0], Color::Red, Color::Yellow),
            ([175, 0, 219], Color::Magenta, Color::Magenta),
        ] {
            let text = Style::new().fg(Color::Rgb(color[0], color[1], color[2]));
            assert_eq!(drawn(text, white), on_white, "{color:?} on white");
            assert_eq!(drawn(text, None), on_black, "{color:?} on black");
            // Nor where the white is not behind it.
            let bar = drawn(text.bg(Color::Black), white);
            assert_eq!(bar, on_black, "{color:?} on a bar");
        }
        // One of the sixteen is what somebody asked for.
        assert_eq!(drawn(Style::new().fg(Color::Green), white), Color::Green);
    }

    #[test]
    fn nothing_is_left_in_a_dark_gray_that_is_the_background() {
        let drawn = |style: Style, colors, faint| {
            let mut buf = Buffer::empty(Rect::new(0, 0, 1, 1));
            buf.set_string(0, 0, "a", style);
            let host = Host {
                faint,
                shades: behind(Rgb(0, 43, 54)),
                ..Host::default()
            };
            fit(&mut buf, colors, &host);
            (buf.content[0].fg, buf.content[0].modifier)
        };
        let none = Modifier::empty();
        // A comment, on a terminal that has it in one of sixteen.
        let comment = Style::new().fg(Color::Rgb(101, 115, 126));
        assert_eq!(drawn(comment, Colors::Ansi16, true), (Color::Reset, none));
        // And faint text, on one that has none.
        let faint = Style::new().add_modifier(Modifier::DIM);
        assert_eq!(drawn(faint, Colors::Ansi16, false), (Color::Reset, none));
        let gray = behind(Rgb(0, 43, 54)).gray(Colors::Truecolor);
        assert_eq!(drawn(faint, Colors::Truecolor, false), (gray, none));
        assert_eq!(drawn(faint, Colors::Truecolor, true).1, Modifier::DIM);
        // A program in the terminal pane that asks for it knows why.
        let asked = Style::new().fg(Color::DarkGray).bg(Color::DarkGray);
        for colors in [Colors::Truecolor, Colors::Ansi16] {
            assert_eq!(drawn(asked, colors, true), (Color::DarkGray, none));
        }
    }

    #[test]
    fn what_a_terminal_makes_something_else_of_is_left_out() {
        let drawn = |host: Host| {
            let mut buf = Buffer::empty(Rect::new(0, 0, 1, 1));
            let all = Modifier::BOLD | Modifier::ITALIC | Modifier::UNDERLINED;
            buf.set_string(0, 0, "a", Style::new().add_modifier(all));
            fit(&mut buf, Colors::Truecolor, &host);
            buf.content[0].modifier
        };
        let (bold, underlined) = (Modifier::BOLD, Modifier::UNDERLINED);
        let modern = Host::default();
        assert_eq!(drawn(modern), Modifier::ITALIC | bold | underlined);
        let screen = Host {
            italics: false,
            ..modern
        };
        assert_eq!(drawn(screen), bold | underlined);
        for (console, own) in [(Some(Console::Windows), true), (None, false)] {
            let on = |background| {
                drawn(Host {
                    console,
                    shades: behind(background),
                    ..screen
                })
            };
            assert_eq!(on(Rgb(12, 12, 12)), bold | underlined, "{console:?}");
            let white = on(Rgb(242, 242, 242));
            assert_eq!(white.contains(bold), !own, "{console:?}");
        }
    }

    #[test]
    fn black_is_the_texts_own_color_on_a_white_console_of_windows() {
        let drawn = |console, background, style| {
            let mut buf = Buffer::empty(Rect::new(0, 0, 1, 1));
            buf.set_string(0, 0, "a", style);
            let host = Host {
                console,
                shades: behind(background),
                ..Host::default()
            };
            fit(&mut buf, Colors::Truecolor, &host);
            buf.content[0].fg
        };
        let (white, dark) = (Rgb(242, 242, 242), Rgb(12, 12, 12));
        let (own, black) = (Some(Console::Windows), Style::new().fg(Color::Black));
        assert_eq!(drawn(own, white, black), Color::Reset);
        assert_eq!(drawn(own, white, black.bg(Color::Cyan)), Color::Black);
        assert_eq!(drawn(own, dark, black), Color::Black);
        assert_eq!(drawn(None, white, black), Color::Black);
    }

    #[test]
    fn colors_the_terminal_has_are_left_alone() {
        for colors in [Colors::Ansi256, Colors::Ansi16] {
            for c in [Color::Reset, Color::Green, Color::DarkGray] {
                assert_eq!(fit_color(c, colors), c);
            }
        }
        assert_eq!(
            fit_color(Color::Indexed(67), Colors::Ansi256),
            Color::Indexed(67)
        );
        assert_eq!(
            fit_color(Color::Rgb(1, 2, 3), Colors::Truecolor),
            Color::Rgb(1, 2, 3)
        );
    }

    #[test]
    fn faint_is_dark_gray_where_there_is_no_faint_and_the_other_way_round() {
        use ratatui::style::Style;
        let faint = Style::new().add_modifier(Modifier::DIM);
        let quiet = Style::new().fg(Color::DarkGray);
        let mut buf = Buffer::empty(Rect::new(0, 0, 2, 1));
        buf.set_string(0, 0, "a", faint);
        buf.set_string(1, 0, "b", quiet);
        // Windows' own console: every color, no faint.
        let host = Host::default();
        let no_faint = Host {
            faint: false,
            ..host
        };
        fit(&mut buf, Colors::Truecolor, &no_faint);
        let a = &buf.content[0];
        assert_eq!(a.fg, Color::DarkGray);
        assert!(!a.modifier.contains(Modifier::DIM));

        // No color asked for, on a terminal that has faint.
        let mut buf = Buffer::empty(Rect::new(0, 0, 2, 1));
        buf.set_string(0, 0, "a", faint);
        buf.set_string(1, 0, "b", quiet);
        fit(&mut buf, Colors::None, &host);
        let b = &buf.content[1];
        assert_eq!(b.fg, Color::Reset);
        assert!(b.modifier.contains(Modifier::DIM), "dark gray became faint");
        assert!(buf.content[0].modifier.contains(Modifier::DIM));
    }

    #[test]
    fn with_none_every_cell_takes_the_terminals_own_and_keeps_its_weight() {
        let mut buf = Buffer::empty(Rect::new(0, 0, 4, 1));
        let style = Style::new()
            .fg(Color::Rgb(10, 200, 30))
            .bg(Color::Blue)
            .add_modifier(ratatui::style::Modifier::BOLD);
        buf.set_string(0, 0, "ab", style);
        fit(&mut buf, Colors::None, &Host::default());
        let cell = &buf.content[0];
        assert_eq!((cell.fg, cell.bg), (Color::Reset, Color::Reset));
        assert!(cell.modifier.contains(ratatui::style::Modifier::BOLD));
    }

    #[test]
    fn a_terminal_that_reads_bytes_gets_a_character_for_a_character() {
        let picked = Style::new().add_modifier(Modifier::REVERSED);
        let row = |host: &Host| -> (String, bool) {
            let mut buf = Buffer::empty(Rect::new(0, 0, 12, 1));
            buf.set_string(0, 0, "\u{2502}caf\u{e9} \u{65e5}\u{672c}\u{2026}", picked);
            fit(&mut buf, Colors::Truecolor, host);
            let text = buf.content.iter().map(|c| c.symbol()).collect();
            let one_bar = buf.content[..11]
                .iter()
                .all(|c| c.modifier.contains(Modifier::REVERSED));
            (text, one_bar)
        };
        let vt220 = Host {
            utf8: false,
            characters: GlyphSet::Vt100,
            ..Host::default()
        };
        // A wide character leaves the second of its columns, in its colors.
        let (text, one_bar) = row(&vt220);
        assert_eq!(text, "\u{2502}cafe ? ? . ");
        assert!(one_bar, "with no hole in it where a character was wide");
        let ansi = Host {
            characters: GlyphSet::Ascii,
            ..vt220
        };
        assert_eq!(row(&ansi).0, "|cafe ? ? . ");
        // One that reads UTF-8 gets it all, whatever tiny's own lines are.
        let utf8 = Host {
            characters: GlyphSet::Ascii,
            ..Host::default()
        };
        assert!(row(&utf8).0.starts_with("\u{2502}caf\u{e9} \u{65e5}"));
        // A console's one font has the accent, and nothing two columns wide.
        let freebsd = Host {
            console: Some(Console::FreeBsd),
            ..Host::default()
        };
        assert_eq!(row(&freebsd).0, "\u{2502}caf\u{e9} ? ? \u{2026} ");
    }
}
