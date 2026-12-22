//! The color behind the text, and colors that can be read on it.
//!
//! Nearly all of what tiny draws is in the terminal's own colors, which suit
//! the terminal's own background. The colors of code are not, and most of them
//! are soft ones, made for a dark screen: on white they are hardly there. So
//! what is behind the text decides which theme `auto` is, see
//! [`SyntaxTheme`](super::SyntaxTheme), and what is still too faint of it is
//! made to stand out.
//!
//! Dark gray is the one of the terminal's own that tiny asks about as well. It is
//! what everything that matters less is in, and a few have something else there,
//! see [`Shades::gray`].
//!
//! How a terminal comes to say any of this is `input`'s to know.
//!
//! The measure is the one the web has for it (WCAG's contrast): 1 for two
//! colors that are the same, 21 for black on white, and 4.5 for text anybody
//! can read.

use ratatui::style::Color;

use super::Colors;

/// A color, as how much red, green and blue there is in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl From<Rgb> for Color {
    fn from(Rgb(r, g, b): Rgb) -> Self {
        Color::Rgb(r, g, b)
    }
}

impl Rgb {
    /// A color as a terminal says it: `rgb:` and each part in one to four
    /// digits with a slash between them, or a `#` and all of them. How much
    /// shows through, which comes last if it is said, is nothing to go by.
    pub fn said(text: &str) -> Option<Self> {
        let parts: Vec<&str> = match text.strip_prefix('#') {
            Some(all) if all.is_ascii() && !all.is_empty() && all.len() % 3 == 0 => {
                let (r, rest) = all.split_at(all.len() / 3);
                let (g, b) = rest.split_at(r.len());
                vec![r, g, b]
            }
            Some(_) => return None,
            None => ["rgb:", "rgba:"]
                .iter()
                .find_map(|begins| text.strip_prefix(begins))?
                .split('/')
                .collect(),
        };
        let &[r, g, b, ..] = parts.as_slice() else {
            return None;
        };
        let channel = |digits: &str| {
            let hex = (1..=4).contains(&digits.len())
                && digits.bytes().all(|digit| digit.is_ascii_hexdigit());
            let all = 16u32.pow(digits.len().min(4) as u32) - 1;
            let n = u32::from_str_radix(digits, 16).ok().filter(|_| hex)?;
            Some(((n * 255 + all / 2) / all) as u8)
        };
        Some(Rgb(channel(r)?, channel(g)?, channel(b)?))
    }

    /// How bright it looks, from 0 for black to 1 for white.
    fn luminance(self) -> f32 {
        let channel = |v: u8| {
            let v = f32::from(v) / 255.0;
            match v <= 0.040_45 {
                true => v / 12.92,
                false => ((v + 0.055) / 1.055).powf(2.4),
            }
        };
        0.2126 * channel(self.0) + 0.7152 * channel(self.1) + 0.0722 * channel(self.2)
    }

    /// Whether black reads better on it than white does.
    pub fn is_light(self) -> bool {
        self.contrast(Rgb(0, 0, 0)) > self.contrast(Rgb(255, 255, 255))
    }

    /// How well one of the two reads on the other.
    pub fn contrast(self, other: Rgb) -> f32 {
        let (a, b) = (self.luminance(), other.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// What stands out most on it: black or white.
    fn opposite(self) -> Rgb {
        match self.is_light() {
            true => Rgb(0, 0, 0),
            false => Rgb(255, 255, 255),
        }
    }

    /// The color `share` of the way from this one to `other`.
    fn towards(self, other: Rgb, share: f32) -> Rgb {
        let between =
            |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * share).round() as u8;
        Rgb(
            between(self.0, other.0),
            between(self.1, other.1),
            between(self.2, other.2),
        )
    }

    /// This color, or the nearest darker one on a light background and lighter
    /// one on a dark one that reads on it by `enough`.
    pub fn readable_on(self, background: Rgb, enough: f32) -> Rgb {
        let away = background.opposite();
        // In steps no eye can tell apart.
        (0..=100)
            .map(|step| self.towards(away, step as f32 / 100.0))
            .find(|color| color.contrast(background) >= enough)
            .unwrap_or(away)
    }

    /// What reads on this background by `enough` and no more: a gray, or as much
    /// of a color as it has itself.
    pub fn faint(self, enough: f32) -> Rgb {
        self.readable_on(self, enough)
    }

    /// This background, a shade away from itself: a bar across it, for text that
    /// is on it as it is everywhere else.
    pub fn shade(self) -> Rgb {
        self.towards(self.opposite(), 0.16)
    }
}

/// The two backgrounds of Solarized, the dark one first.
const SOLARIZED: [Rgb; 2] = [Rgb(0, 43, 54), Rgb(253, 246, 227)];

/// What a terminal has said of its colors, each once it has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Shades {
    /// What is behind the text. Where it is not known it is taken for a dark one,
    /// as it nearly always is.
    pub background: Option<Rgb>,
    /// What it draws in when it is told dark gray.
    pub dark_gray: Option<Rgb>,
    /// Whether it is GNU screen, which has 256 colors and no more, see
    /// [`Colors::resolve`].
    pub screen: bool,
}

impl Shades {
    /// What is behind the text, if that is light.
    pub fn light(self) -> Option<Rgb> {
        self.background.filter(|color| color.is_light())
    }

    /// What is known here, and what `before` knew of the rest.
    pub fn or(self, before: Self) -> Self {
        Self {
            background: self.background.or(before.background),
            dark_gray: self.dark_gray.or(before.dark_gray),
            screen: self.screen || before.screen,
        }
    }

    /// What to draw in whatever matters less, with this many `colors` to do it.
    ///
    /// Which is the terminal's dark gray, unless that is none. Solarized has the
    /// background of its dark half in its place: there nobody can see it, and on
    /// the light half it stands out more than the text does. Of sixteen colors
    /// any other may be somebody's idea of something else, so it is the text's.
    pub fn gray(self, colors: Colors) -> Color {
        let Some(behind) = self.background else {
            return Color::DarkGray;
        };
        // Konsole, GNU screen, and tmux until its version 3.6 say only that much.
        let solarized = SOLARIZED.contains(&behind).then_some(SOLARIZED[0]);
        if self
            .dark_gray
            .or(solarized)
            .is_none_or(|gray| (1.5..10.0).contains(&gray.contrast(behind)))
        {
            return Color::DarkGray;
        }
        match colors {
            // It says so in another way, see `ui::colors`.
            Colors::None => Color::DarkGray,
            Colors::Ansi16 => Color::Reset,
            _ if behind.is_light() => behind.faint(4.5).into(),
            _ => behind.faint(3.0).into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_terminal_says_a_color_in_more_ways_than_one() {
        for (text, color) in [
            // xterm and nearly everybody.
            ("rgb:ffff/ffff/dddd", Some(Rgb(255, 255, 221))),
            ("rgb:1e1e/1e1e/2e2e", Some(Rgb(30, 30, 46))),
            ("rgb:ff/ff/ff", Some(Rgb(255, 255, 255))),
            ("rgb:f/8/0", Some(Rgb(255, 136, 0))),
            // rxvt, with a background that shows through.
            ("rgba:0000/0000/0000/cccc", Some(Rgb(0, 0, 0))),
            ("#fdf6e3", Some(Rgb(253, 246, 227))),
            ("#ffffffffffff", Some(Rgb(255, 255, 255))),
            ("#fff", Some(Rgb(255, 255, 255))),
            ("", None),
            ("#", None),
            ("#ffff", None),
            ("#\u{e9}\u{e9}\u{e9}", None),
            ("rgb:ffff/ffff", None),
            ("rgb:+fff/ffff/ffff", None),
            ("rgb:fffff/ffff/ffff", None),
            ("rgb://", None),
            ("white", None),
        ] {
            assert_eq!(Rgb::said(text), color, "{text}");
        }
    }

    const BLACK: Rgb = Rgb(0, 0, 0);
    const WHITE: Rgb = Rgb(255, 255, 255);

    #[test]
    fn contrast_is_measured_as_the_web_does() {
        assert_eq!(BLACK.contrast(WHITE).round(), 21.0);
        assert_eq!(WHITE.contrast(WHITE), 1.0);
        // The gray that is the lightest anybody can read on white.
        let gray = Rgb(118, 118, 118);
        assert!((4.5..4.6).contains(&gray.contrast(WHITE)));
        assert_eq!(gray.contrast(WHITE), WHITE.contrast(gray));
    }

    #[test]
    fn the_backgrounds_people_have_are_told_apart() {
        for (name, dark) in [
            ("black", BLACK),
            ("Solarized dark", Rgb(0, 43, 54)),
            ("Nord", Rgb(46, 52, 64)),
            ("Dracula", Rgb(40, 42, 54)),
            ("Ubuntu's purple", Rgb(48, 10, 36)),
            ("PowerShell's blue", Rgb(1, 36, 86)),
            ("Zenburn", Rgb(63, 63, 63)),
        ] {
            assert!(!dark.is_light(), "{name}");
        }
        for (name, light) in [
            ("white", WHITE),
            ("Solarized light", Rgb(253, 246, 227)),
            ("Gruvbox light", Rgb(251, 241, 199)),
            ("macOS's Novel", Rgb(223, 219, 195)),
            ("macOS's Man Page", Rgb(254, 244, 156)),
            ("a middling gray", Rgb(190, 190, 190)),
        ] {
            assert!(light.is_light(), "{name}");
        }
    }

    #[test]
    fn dark_gray_is_another_gray_where_it_is_none() {
        let colors = |background, dark_gray| Shades {
            background: Some(background),
            dark_gray,
            ..Shades::default()
        };
        let [night, day] = SOLARIZED;
        let own = |shades: Shades| match shades.gray(Colors::Truecolor) {
            Color::DarkGray => None,
            Color::Rgb(r, g, b) => Some(Rgb(r, g, b)),
            other => panic!("{other:?}"),
        };
        for (name, behind, gray) in [
            ("Solarized dark", night, Some(night)),
            ("the same in Windows Terminal", night, Some(Rgb(7, 54, 66))),
            ("the same in tmux", night, None),
            ("Solarized light", day, Some(night)),
            ("the same in tmux", day, None),
            (
                "Selenized light",
                Rgb(251, 243, 219),
                Some(Rgb(213, 205, 182)),
            ),
        ] {
            let instead = own(colors(behind, gray)).expect(name);
            let read = instead.contrast(behind);
            assert!((3.0..5.0).contains(&read), "{name}: {read}");
        }
        for (name, behind, gray) in [
            ("xterm", BLACK, Some(Rgb(127, 127, 127))),
            ("xterm with white paper", WHITE, Some(Rgb(127, 127, 127))),
            ("Nord", Rgb(46, 52, 64), Some(Rgb(76, 86, 106))),
            ("Tokyo Night", Rgb(26, 27, 38), Some(Rgb(65, 72, 104))),
            ("One Half Light", Rgb(250, 250, 250), Some(Rgb(79, 82, 94))),
            ("nobody knows", BLACK, None),
        ] {
            assert_eq!(own(colors(behind, gray)), None, "{name}");
        }
        assert_eq!(own(Shades::default()), None);
        // Of sixteen it is the text's own, and of none it is said with less.
        let solarized = colors(night, Some(night));
        assert_eq!(solarized.gray(Colors::Ansi16), Color::Reset);
        assert_eq!(solarized.gray(Colors::None), Color::DarkGray);
    }

    #[test]
    fn a_color_that_is_too_faint_is_moved_until_it_is_not() {
        let comment = Rgb(150, 152, 150);
        assert!(comment.contrast(WHITE) < 3.0);
        let darker = comment.readable_on(WHITE, 4.5);
        assert!((4.5..4.7).contains(&darker.contrast(WHITE)), "{darker:?}");
        let lighter = Rgb(101, 115, 126).readable_on(Rgb(59, 66, 82), 3.0);
        assert!((3.0..3.2).contains(&lighter.contrast(Rgb(59, 66, 82))));
        // One that reads as it is stays as it is.
        let blue = Rgb(24, 54, 145);
        assert_eq!(blue.readable_on(WHITE, 4.5), blue);
        // More than there is to be had is as much as there is.
        assert_eq!(comment.readable_on(Rgb(119, 119, 119), 9.0), BLACK);
    }
}
