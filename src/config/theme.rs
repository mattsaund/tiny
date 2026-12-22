//! Colors, or rather the deliberate absence of them.
//!
//! Styles are written as *specs* rather than as raw colors (`"bold"`,
//! `"underline"`, `"white on black"`, `"#7dcfff bold"`) so a line can carry
//! weight as well as hue, and so the shipped defaults can name no color at
//! all. That is the point: tiny renders in whatever the terminal is already
//! using, and meaning is carried by bold, dim, underline and reverse.
//!
//! [`Theme`] is the strings as the user wrote them; [`Palette`] is those
//! strings parsed into ratatui styles, rebuilt whenever the theme changes.
//! Keeping both means a spec survives a round trip through the config file
//! exactly as typed, including the parts tiny did not understand.
//!
//! # A typo costs an underline, never the program
//!
//! [`parse_style`] ignores words it does not recognize and returns whatever it
//! did understand. A misspelled modifier in a config file therefore loses you
//! that modifier and nothing else. [`unknown_word`] is for saying which one it
//! was, there and by `*set`, which takes no such spec.

use ratatui::style::{Color, Modifier, Style};

use super::background::{Rgb, Shades};
use super::glyphs::{GlyphSet, Glyphs};
use super::host::Colors;

#[derive(Debug, Clone)]
pub struct Theme {
    pub text: String,
    pub dim: String,
    pub border: String,
    /// The part the arrows have picked.
    pub border_focus: String,
    /// The part the keyboard is in, see `app::navigate`.
    pub border_entered: String,
    pub selection: String,
    pub directory: String,
    pub heading: String,
    pub link: String,
    pub code: String,
    pub marker: String,
    /// The browser's names, by what git says about them: changed since the
    /// last commit, new, left out by `.gitignore`, and caught in a merge
    /// conflict. Colors that are the meaning, see [`Theme`]'s default.
    pub git_modified: String,
    pub git_added: String,
    pub git_ignored: String,
    pub git_conflict: String,
    /// The marks beside the line numbers: a line new since the last commit,
    /// a line changed since it, and where lines were taken out.
    pub line_added: String,
    pub line_modified: String,
    pub line_deleted: String,
}

/// The specs by their names, for `Config::get` and `set`. Written once, for
/// reading and for changing them.
macro_rules! by_name {
    ($($name:ident),* $(,)?) => {
        impl Theme {
            /// The spec called `name`, without the `theme.` before it.
            pub(super) fn spec(&self, name: &str) -> Option<&String> {
                match name {
                    $(stringify!($name) => Some(&self.$name),)*
                    _ => None,
                }
            }

            /// The same, to change.
            pub(super) fn spec_mut(&mut self, name: &str) -> Option<&mut String> {
                match name {
                    $(stringify!($name) => Some(&mut self.$name),)*
                    _ => None,
                }
            }
        }
    };
}

by_name! {
    text, dim, border, border_focus, border_entered, selection, directory, heading, link, code,
    marker, git_modified, git_added, git_ignored, git_conflict, line_added, line_modified,
    line_deleted,
}

impl Default for Theme {
    fn default() -> Self {
        // Monochrome by design. Nothing here names a color, so tiny inherits
        // whatever palette the terminal is already using; weight, underline
        // and reverse video carry the meaning instead.
        Self {
            text: "default".into(),
            dim: "darkgray".into(),
            border: "darkgray".into(),
            border_focus: "white".into(),
            // A color that is the meaning: picked is white, and in is green,
            // which no weight could say apart.
            border_entered: "green".into(),
            selection: "reverse".into(),
            directory: "bold".into(),
            heading: "bold".into(),
            link: "underline".into(),
            code: "dim".into(),
            marker: "bold".into(),
            // The exceptions, and deliberate ones. Everywhere else a style
            // means "this is more or less important than that", which weight
            // and reverse can say. These are kinds, not degrees, so they are
            // the colors every other editor uses for them, and the browser
            // reads at a glance to anyone who has used one. Any spec works
            // here, so `#7dcfff` or `cyan bold` replaces them.
            git_modified: "yellow".into(),
            git_added: "green".into(),
            git_ignored: "darkgray".into(),
            git_conflict: "red".into(),
            // And for the same reason the ones every editor marks its lines
            // with.
            line_added: "green".into(),
            line_modified: "blue".into(),
            line_deleted: "red".into(),
        }
    }
}

/// A resolved theme: specs parsed once at startup so drawing never re-parses,
/// and the characters to draw with.
///
/// `Copy`, and deliberately so: `ui` passes it around by value on every line
/// it draws, and threading a reference through would add lifetimes to most of
/// that module for no benefit. Rebuilt by `App::apply_config` whenever the
/// theme changes, which is how `*set theme.heading cyan bold` repaints without
/// a restart.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    pub text: Style,
    pub dim: Style,
    pub border: Style,
    pub border_focus: Style,
    pub border_entered: Style,
    pub selection: Style,
    pub directory: Style,
    pub heading: Style,
    pub link: Style,
    pub code: Style,
    pub marker: Style,
    pub git_modified: Style,
    pub git_added: Style,
    pub git_ignored: Style,
    pub git_conflict: Style,
    pub line_added: Style,
    pub line_modified: Style,
    pub line_deleted: Style,
    /// What is behind the row the cursor is on, in a pane without the keyboard.
    pub quiet_bar: Color,
    /// The characters lines and markers are drawn with, from the `glyphs`
    /// setting. Here because everything that draws is already handed the
    /// palette, so a setting that changes how the screen is built reaches all
    /// of it without a second thing to pass around.
    pub glyphs: &'static Glyphs,
    /// How many colors the frame is drawn in, from the `colors` setting,
    /// resolved: never `Auto`. Everything draws in any color it likes, and
    /// the finished frame is brought down to these, see `ui::colors`.
    pub colors: Colors,
    /// What is behind everything, where that is known to be light.
    light: Option<Rgb>,
}

impl Palette {
    /// The palette of a theme on a terminal with these colors, as far as they
    /// are known, drawn in `colors`, which has been resolved.
    ///
    /// What ships is for a dark background. On a light one white is what is
    /// behind it, which the part the arrows have picked would be in, and a dark
    /// bar is behind dark text. Those are the other way around there, and yellow
    /// and green are darker, see [`Palette::text_in`]. And where dark gray is
    /// something else, what is in it gets another gray, see [`Shades::gray`]. What
    /// somebody has set is theirs to say.
    pub fn on(t: &Theme, shades: Shades, colors: Colors) -> Self {
        let (mut palette, shipped) = (Self::from_theme(t), Theme::default());
        palette.colors = colors;
        palette.light = shades.light();
        if palette.light.is_some() && t.border_focus == shipped.border_focus {
            palette.border_focus = parse_style("black");
        }
        let gray = shades.gray(colors);
        if let Some(behind) = shades.background
            && (behind.is_light() || gray != Color::DarkGray)
            && t.dim == shipped.dim
        {
            palette.quiet_bar = match colors {
                // Where Solarized has a shade of its background.
                Colors::Ansi16 if !behind.is_light() => Color::Black,
                _ => behind.shade().into(),
            };
        }
        let [yellow, green] = [Color::Yellow, Color::Green].map(|color| palette.text_in(color));
        for (style, set, ships, color) in [
            (&mut palette.dim, &t.dim, &shipped.dim, gray),
            (&mut palette.border, &t.border, &shipped.border, gray),
            (
                &mut palette.git_ignored,
                &t.git_ignored,
                &shipped.git_ignored,
                gray,
            ),
            (
                &mut palette.border_entered,
                &t.border_entered,
                &shipped.border_entered,
                green,
            ),
            (
                &mut palette.git_modified,
                &t.git_modified,
                &shipped.git_modified,
                yellow,
            ),
            (
                &mut palette.git_added,
                &t.git_added,
                &shipped.git_added,
                green,
            ),
            (
                &mut palette.line_added,
                &t.line_added,
                &shipped.line_added,
                green,
            ),
        ] {
            if set == ships {
                *style = style.fg(color);
            }
        }
        palette
    }

    /// What to write in to have it in `color`, one of the terminal's own.
    ///
    /// Which is that, but for three of them on a light background. Where nobody
    /// has seen to its colors they are the ones for a dark one, and xterm's
    /// yellow on white is hardly there. So those are the ones GitHub has on its
    /// white, which is also where code has its colors from, see
    /// [`SyntaxTheme`](super::SyntaxTheme). Of sixteen colors there are only the
    /// terminal's, and what else can be read is next to them.
    pub fn text_in(&self, color: Color) -> Color {
        let Some(light) = self.light else {
            return color;
        };
        let darker = match (color, self.colors) {
            (Color::Yellow, Colors::Ansi16) => return Color::Magenta,
            (Color::Cyan, Colors::Ansi16) => return Color::Blue,
            (_, Colors::Ansi16 | Colors::None) => return color,
            (Color::Yellow, _) => Rgb(154, 103, 0),
            (Color::Green, _) => Rgb(26, 127, 55),
            (Color::Cyan, _) => Rgb(27, 124, 131),
            _ => return color,
        };
        darker.readable_on(light, 4.5).into()
    }

    pub fn from_theme(t: &Theme) -> Self {
        Self {
            text: parse_style(&t.text),
            dim: parse_style(&t.dim),
            border: parse_style(&t.border),
            border_focus: parse_style(&t.border_focus),
            border_entered: parse_style(&t.border_entered),
            selection: parse_style(&t.selection),
            directory: parse_style(&t.directory),
            heading: parse_style(&t.heading),
            link: parse_style(&t.link),
            code: parse_style(&t.code),
            marker: parse_style(&t.marker),
            git_modified: parse_style(&t.git_modified),
            git_added: parse_style(&t.git_added),
            git_ignored: parse_style(&t.git_ignored),
            git_conflict: parse_style(&t.git_conflict),
            line_added: parse_style(&t.line_added),
            line_modified: parse_style(&t.line_modified),
            line_deleted: parse_style(&t.line_deleted),
            quiet_bar: parse_style(&t.dim).fg.unwrap_or(Color::DarkGray),
            glyphs: GlyphSet::Unicode.glyphs(),
            colors: Colors::Truecolor,
            light: None,
        }
    }

    /// The same palette, drawing with `set`.
    pub fn with_glyphs(mut self, set: GlyphSet) -> Self {
        self.glyphs = set.glyphs();
        self
    }
}

impl Default for Palette {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

/// The way of writing a word stands for: bold, dim, italic, underline, reverse
/// or strike.
fn modifier(word: &str) -> Option<Modifier> {
    Some(match word.to_ascii_lowercase().as_str() {
        "bold" => Modifier::BOLD,
        "dim" | "faint" => Modifier::DIM,
        "italic" => Modifier::ITALIC,
        "underline" | "underlined" => Modifier::UNDERLINED,
        "reverse" | "reversed" | "invert" => Modifier::REVERSED,
        "strike" | "crossed" => Modifier::CROSSED_OUT,
        _ => return None,
    })
}

/// Parse a style spec: color names, `#rrggbb`, palette indices, `on <color>`
/// for a background, and the words of [`modifier`]. Unknown ones are ignored
/// rather than failing: a typo in a config file should cost you an underline,
/// not the program.
pub(super) fn parse_style(spec: &str) -> Style {
    let mut style = Style::default();
    let mut words = spec.split_whitespace();
    while let Some(word) = words.next() {
        if word.eq_ignore_ascii_case("on") {
            if let Some(color) = words.next().and_then(parse_color) {
                style = style.bg(color);
            }
        } else if let Some(modifier) = modifier(word) {
            style = style.add_modifier(modifier);
        } else if let Some(color) = parse_color(word) {
            style = style.fg(color);
        }
    }
    style
}

/// The first word of a spec that [`parse_style`] would ignore, if any.
pub(super) fn unknown_word(spec: &str) -> Option<&str> {
    let mut words = spec.split_whitespace();
    while let Some(word) = words.next() {
        let color = match word.eq_ignore_ascii_case("on") {
            // With no color after it, it is the word itself.
            true => words.next().unwrap_or(word),
            false if modifier(word).is_some() => continue,
            false => word,
        };
        if parse_color(color).is_none() {
            return Some(color);
        }
    }
    None
}

/// Parse one color word: a name, `#rgb`, `#rrggbb`, or a 0-255 palette index.
///
/// Named colors and `default` map to ratatui's 16-color constants, which the
/// terminal renders with its own palette; that is what lets tiny match the
/// theme a user already has. `#rrggbb` forces a true-color value instead, and
/// needs a 24-bit terminal.
fn parse_color(s: &str) -> Option<Color> {
    let s = s.trim();
    if let Some(hex) = s.strip_prefix('#') {
        return parse_hex(hex);
    }
    let named = match s.to_ascii_lowercase().as_str() {
        // `default` keeps the terminal's own color, which is how tiny stays
        // transparent against whatever theme the user already has.
        "default" | "none" | "reset" => Some(Color::Reset),
        "black" => Some(Color::Black),
        "red" => Some(Color::Red),
        "green" => Some(Color::Green),
        "yellow" => Some(Color::Yellow),
        "blue" => Some(Color::Blue),
        "magenta" => Some(Color::Magenta),
        "cyan" => Some(Color::Cyan),
        // tiny writes `gray`, and `grey` is only accepted: it is a value
        // somebody may already have typed into their config file, and breaking
        // that over a spelling would be a poor trade.
        "gray" | "grey" => Some(Color::Gray),
        "darkgray" | "darkgrey" => Some(Color::DarkGray),
        "lightred" | "brightred" => Some(Color::LightRed),
        "lightgreen" | "brightgreen" => Some(Color::LightGreen),
        "lightyellow" | "brightyellow" => Some(Color::LightYellow),
        "lightblue" | "brightblue" => Some(Color::LightBlue),
        "lightmagenta" | "brightmagenta" => Some(Color::LightMagenta),
        "lightcyan" | "brightcyan" => Some(Color::LightCyan),
        "white" => Some(Color::White),
        _ => None,
    };
    named
        .or_else(|| s.parse::<u8>().ok().map(Color::Indexed))
        .or_else(|| parse_hex(s))
}

/// `#abc` or `#aabbcc` to an RGB color. Three-digit form expands each nibble
/// by multiplying by 17, so `#abc` and `#aabbcc` are the same color.
fn parse_hex(s: &str) -> Option<Color> {
    let s = s.trim().trim_start_matches('#');
    match s.len() {
        3 => {
            let v = u32::from_str_radix(s, 16).ok()?;
            let (r, g, b) = ((v >> 8) & 0xF, (v >> 4) & 0xF, v & 0xF);
            // 0xA -> 0xAA
            Some(Color::Rgb((r * 17) as u8, (g * 17) as u8, (b * 17) as u8))
        }
        6 => {
            let v = u32::from_str_radix(s, 16).ok()?;
            Some(Color::Rgb(
                ((v >> 16) & 0xFF) as u8,
                ((v >> 8) & 0xFF) as u8,
                (v & 0xFF) as u8,
            ))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_monochrome() {
        let p = Palette::default();
        // Nothing in the chrome names a color: the terminal's own palette
        // shows through, and meaning is carried by weight and reverse video.
        assert_eq!(p.text.fg, Some(Color::Reset));
        assert_eq!(p.heading.fg, None);
        assert!(p.heading.add_modifier.contains(Modifier::BOLD));
        assert!(p.link.add_modifier.contains(Modifier::UNDERLINED));
        assert!(p.selection.add_modifier.contains(Modifier::REVERSED));
    }

    #[test]
    fn what_ships_can_be_seen_on_a_light_background_too() {
        let theme = Theme::default();
        let on = |background| Shades {
            background,
            ..Shades::default()
        };
        let white = on(Some(Rgb(255, 255, 255)));
        let all = Colors::Truecolor;
        for unknown_or_dark in [None, Some(Rgb(30, 30, 46))] {
            let dark = Palette::on(&theme, on(unknown_or_dark), all);
            assert_eq!(dark, Palette::default());
            assert_eq!(dark.border_focus.fg, Some(Color::White));
            assert_eq!(dark.quiet_bar, Color::DarkGray);
            assert_eq!(dark.text_in(Color::Yellow), Color::Yellow);
        }
        let light = Palette::on(&theme, white, all);
        assert_eq!(light.border_focus.fg, Some(Color::Black));
        assert_eq!(light.quiet_bar, Color::Rgb(214, 214, 214));
        // A changed file's name, and a new one's, on the bar as well.
        for (style, bar) in [
            (light.git_modified, 3.0),
            (light.git_added, 3.0),
            (light.border_entered, 3.0),
        ] {
            let Some(Color::Rgb(r, g, b)) = style.fg else {
                panic!("{style:?}");
            };
            let color = Rgb(r, g, b);
            assert!(color.contrast(Rgb(255, 255, 255)) >= 4.5, "{color:?}");
            assert!(color.contrast(Rgb(214, 214, 214)) >= bar, "{color:?}");
        }
        assert_eq!(light.text_in(Color::Red), Color::Red);
        let few = Palette::on(&theme, white, Colors::Ansi16);
        assert_eq!(few.git_modified.fg, Some(Color::Magenta));
        assert_eq!(few.git_added.fg, Some(Color::Green));
        // What somebody has said is what it is.
        let theirs = Theme {
            border_focus: "cyan".into(),
            dim: "blue".into(),
            git_modified: "yellow bold".into(),
            ..Theme::default()
        };
        let palette = Palette::on(&theirs, white, all);
        assert_eq!(palette.border_focus.fg, Some(Color::Cyan));
        assert_eq!(palette.quiet_bar, Color::Blue);
        assert_eq!(palette.git_modified.fg, Some(Color::Yellow));
    }

    #[test]
    fn what_matters_less_is_seen_where_dark_gray_is_the_background() {
        let night = Rgb(0, 43, 54);
        let solarized = Shades {
            background: Some(night),
            dark_gray: Some(night),
            ..Shades::default()
        };
        let theme = Theme::default();
        let palette = Palette::on(&theme, solarized, Colors::Truecolor);
        for style in [palette.dim, palette.border, palette.git_ignored] {
            let Some(Color::Rgb(r, g, b)) = style.fg else {
                panic!("{style:?}");
            };
            assert!(Rgb(r, g, b).contrast(night) >= 3.0);
        }
        // The bar as well, and what is on it.
        let Color::Rgb(r, g, b) = palette.quiet_bar else {
            panic!("{:?}", palette.quiet_bar);
        };
        let bar = Rgb(r, g, b);
        assert!(bar.contrast(night) > 1.3, "{bar:?}");
        assert!(Rgb(131, 148, 150).contrast(bar) > 2.5, "{bar:?}");
        // Everything else is as it is on any dark one.
        let dark = Palette::on(&theme, Shades::default(), Colors::Truecolor);
        assert_eq!(palette.git_modified, dark.git_modified);
        assert_eq!(palette.border_focus, dark.border_focus);
        let few = Palette::on(&theme, solarized, Colors::Ansi16);
        assert_eq!(few.dim.fg, Some(Color::Reset));
        assert_eq!(few.quiet_bar, Color::Black);
        // What somebody has set is theirs, even this.
        let theirs = Theme {
            border: "darkgray bold".into(),
            ..theme
        };
        let palette = Palette::on(&theirs, solarized, Colors::Truecolor);
        assert_eq!(palette.border.fg, Some(Color::DarkGray));
    }

    #[test]
    fn style_specs_combine_color_and_modifiers() {
        let s = parse_style("white bold underline");
        assert_eq!(s.fg, Some(Color::White));
        assert!(s.add_modifier.contains(Modifier::BOLD));
        assert!(s.add_modifier.contains(Modifier::UNDERLINED));

        let s = parse_style("#7dcfff on black italic");
        assert_eq!(s.fg, Some(Color::Rgb(0x7d, 0xcf, 0xff)));
        assert_eq!(s.bg, Some(Color::Black));
        assert!(s.add_modifier.contains(Modifier::ITALIC));
    }

    #[test]
    fn a_typo_in_a_style_costs_an_underline_not_the_program() {
        let s = parse_style("bold nonsense-word underline");
        assert!(s.add_modifier.contains(Modifier::BOLD));
        assert!(s.add_modifier.contains(Modifier::UNDERLINED));
        assert_eq!(s.fg, None, "the unknown word is ignored");
    }

    #[test]
    fn a_word_that_means_nothing_can_be_named() {
        for (spec, unknown) in [
            ("", None),
            ("bold", None),
            ("#7dcfff on black Italic", None),
            ("42 on 7", None),
            ("bold nonsense-word underline", Some("nonsense-word")),
            ("white on purple", Some("purple")),
            ("white on", Some("on")),
        ] {
            assert_eq!(unknown_word(spec), unknown, "{spec}");
        }
        for (name, spec) in [("text", "default"), ("selection", "reverse")] {
            assert_eq!(Theme::default().spec(name).map(String::as_str), Some(spec));
        }
        assert!(Theme::default().spec("txt").is_none());
    }

    #[test]
    fn colors_accept_names_hex_and_palette_indices() {
        assert_eq!(parse_color("cyan"), Some(Color::Cyan));
        assert_eq!(parse_color("default"), Some(Color::Reset));
        assert_eq!(parse_color("#f0a"), Some(Color::Rgb(255, 0, 170)));
        assert_eq!(parse_color("ffffff"), Some(Color::Rgb(255, 255, 255)));
        assert_eq!(parse_color("42"), Some(Color::Indexed(42)));
        assert_eq!(parse_color("banana"), None);
    }
}
