//! The `syntax_theme` setting: the colors code is drawn in.
//!
//! Every theme here is syntect's own, under a name that can be typed: it calls
//! two of them `InspiredGitHub` and `Solarized (dark)`. Those names are read
//! too, as they were all there was until 0.9.7.
//!
//! Left at `auto` it is the terminal's background that decides, see
//! [`background`](super::background). A dark theme on white has text that is
//! hardly there, and most of these are made for one or the other.

/// Which of the themes code is drawn in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SyntaxTheme {
    /// A dark one or a light one, as the terminal is.
    #[default]
    Auto,
    OceanDark,
    EightiesDark,
    MochaDark,
    SolarizedDark,
    GithubLight,
    OceanLight,
    SolarizedLight,
}

/// Each with its name, and what syntect calls it.
const THEMES: &[(SyntaxTheme, &str, &str)] = &[
    (SyntaxTheme::OceanDark, "ocean-dark", "base16-ocean.dark"),
    (
        SyntaxTheme::EightiesDark,
        "eighties-dark",
        "base16-eighties.dark",
    ),
    (SyntaxTheme::MochaDark, "mocha-dark", "base16-mocha.dark"),
    (
        SyntaxTheme::SolarizedDark,
        "solarized-dark",
        "Solarized (dark)",
    ),
    (SyntaxTheme::GithubLight, "github-light", "InspiredGitHub"),
    (SyntaxTheme::OceanLight, "ocean-light", "base16-ocean.light"),
    (
        SyntaxTheme::SolarizedLight,
        "solarized-light",
        "Solarized (light)",
    ),
];

impl SyntaxTheme {
    /// Every name there is, for Tab to go through.
    pub const NAMES: &'static [&'static str] = &[
        "auto",
        "ocean-dark",
        "eighties-dark",
        "mocha-dark",
        "solarized-dark",
        "github-light",
        "ocean-light",
        "solarized-light",
    ];

    /// As it is written in the config.
    pub fn name(self) -> &'static str {
        THEMES
            .iter()
            .find(|(theme, ..)| *theme == self)
            .map_or("auto", |(_, name, _)| name)
    }

    /// Read a value, by the name it has here or the one syntect has for it.
    pub fn parse(value: &str) -> Option<Self> {
        let value = value.trim();
        if value.eq_ignore_ascii_case("auto") {
            return Some(SyntaxTheme::Auto);
        }
        THEMES
            .iter()
            .find(|(_, name, syntect)| {
                value.eq_ignore_ascii_case(name) || value.eq_ignore_ascii_case(syntect)
            })
            .map(|(theme, ..)| *theme)
    }

    /// The one to draw with, by syntect's name for it, on a terminal that is
    /// `light` or is not.
    pub fn in_syntect(self, light: bool) -> &'static str {
        let theme = match self {
            SyntaxTheme::Auto if light => SyntaxTheme::GithubLight,
            SyntaxTheme::Auto => SyntaxTheme::OceanDark,
            chosen => chosen,
        };
        THEMES
            .iter()
            .find(|(one, ..)| *one == theme)
            .map_or("", |(.., syntect)| syntect)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_theme_has_a_name_and_is_one_syntect_has() {
        let has = syntect::highlighting::ThemeSet::load_defaults().themes;
        assert_eq!(has.len(), THEMES.len(), "one of them has no name here");
        assert_eq!(SyntaxTheme::NAMES.len(), THEMES.len() + 1);
        for name in SyntaxTheme::NAMES {
            let theme = SyntaxTheme::parse(name).unwrap();
            assert_eq!(theme.name(), *name);
            assert!(!name.contains(char::is_whitespace), "typed in one go");
            for light in [true, false] {
                assert!(has.contains_key(theme.in_syntect(light)), "{name}");
            }
        }
        for syntect in has.keys() {
            assert!(SyntaxTheme::parse(syntect).is_some(), "{syntect}");
        }
        assert_eq!(SyntaxTheme::parse("solarized"), None);
    }

    #[test]
    fn auto_goes_by_the_terminal_and_a_chosen_one_does_not() {
        assert_eq!(SyntaxTheme::Auto.in_syntect(false), "base16-ocean.dark");
        assert_eq!(SyntaxTheme::Auto.in_syntect(true), "InspiredGitHub");
        for light in [true, false] {
            assert_eq!(
                SyntaxTheme::MochaDark.in_syntect(light),
                "base16-mocha.dark"
            );
        }
    }
}
