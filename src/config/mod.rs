//! Configuration.
//!
//! One file, and only one: `tiny.conf`, next to whatever else the platform
//! keeps a user's settings in (see [`config_dir`]). How the program behaves is
//! a property of the person using it, not of the folder they happen to have
//! open, so there is deliberately no per-project override: every project on a
//! machine draws the same tree the same way.
//!
//! Every field has a default, so a partial or malformed file never stops the
//! program starting: what it does not say, or says wrong, is as it ships, and the
//! status bar names what is wrong. The reading and the writing of it are
//! [`file`](mod@file)'s.
//!
//! Colors are written as style specs rather than raw colors, so a line can
//! carry weight as well as hue: `"bold"`, `"underline"`, `"white on black"`,
//! `"#7dcfff bold"`. The shipped defaults are deliberately monochrome and use
//! the terminal's own palette, so tiny looks like the terminal it runs in.
//!
//! # Adding a setting
//!
//! Four places have to agree, and there is no macro tying them together, so
//! all four need editing by hand:
//!
//! 1. A field on [`Config`], with a doc comment.
//! 2. A default in `impl Default for Config`.
//! 3. A row in [`Config::settings_index`]; this drives `*set` completion, the
//!    in-program settings area, and what a file says.
//! 4. Arms in [`Config::get`] and [`Config::set`].
//!
//! Miss (3) and the setting is invisible in the UI and never saved; miss (4) and
//! `*set` reports it as unknown. The tests
//! `every_indexed_setting_can_be_read_and_written` and
//! `everything_there_is_to_set_survives_the_file` catch most of this, and one in
//! `docs` that it is in `docs/settings.md`.
//!
//! One that changes its name keeps the old one in [`RENAMED`], for good: it is in
//! somebody's file.
//!
//! # Nothing here fails hard
//!
//! A mistake in a file costs the line it is in, and out-of-range numbers are
//! clamped by [`Config::sanitized`]. A typo in a config file should cost you an
//! underline, never the program.

pub mod background;
mod file;
pub mod glyphs;
pub mod host;
pub mod keys;
pub mod keyspec;
pub mod syntax;
pub mod theme;

pub use self::background::{Rgb, Shades};
pub use self::glyphs::{GlyphSet, Glyphs};
pub use self::host::{Colors, Console, Host, Question};
pub use self::syntax::SyntaxTheme;
pub use self::theme::{Palette, Theme};

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Result, anyhow};

/// The browser's share of the window, and the git window's list of changes'.
const BROWSER_WIDTH: f32 = 0.15;
const GIT_WIDTH: f32 = 0.30;

/// The folders search and the commands do not walk into, by name. Beside what is
/// built or downloaded: the caches that build tools keep in a folder of their
/// own with a dot, which dotfiles being shown would have them read.
const SEARCH_IGNORE: &[&str] = &[
    ".git",
    "target",
    "node_modules",
    ".venv",
    "__pycache__",
    ".cache",
    ".dart_tool",
    ".expo",
    ".gradle",
    ".mypy_cache",
    ".next",
    ".nuxt",
    ".parcel-cache",
    ".pytest_cache",
    ".ruff_cache",
    ".svelte-kit",
    ".terraform",
    ".tox",
    ".turbo",
    ".vs",
];

/// The names settings had before, and what they are called now. Each is still
/// understood, in a file and by `*set`.
const RENAMED: &[(&str, &str)] = &[
    // Before it covered more than the browser.
    ("markers", "glyphs"),
    ("cursor", "cursor_shape"),
    // Until 0.8.1.
    ("show_hidden", "hidden_files"),
    ("tree_width", "browser_width"),
    // Until 0.9.7.
    ("tree_side", "browser_side"),
];

/// What the setting called `name` is called now.
fn current_name(name: &str) -> &str {
    RENAMED
        .iter()
        .find(|(old, _)| *old == name)
        .map_or(name, |(_, new)| new)
}

/// The config file, in [`config_dir`]. There is exactly one of these.
pub const CONF_NAME: &str = "tiny.conf";

/// The plugins folder, beside the config file.
pub const PLUGINS_NAME: &str = "plugins";

/// Which side of the window the browser is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

/// The shape of the cursor in a file, from the `cursor_shape` setting.
/// `Default` is whatever the terminal is set to draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CursorShape {
    #[default]
    Default,
    Block,
    Bar,
    Underline,
}

impl CursorShape {
    pub fn name(self) -> &'static str {
        match self {
            CursorShape::Default => "default",
            CursorShape::Block => "block",
            CursorShape::Bar => "bar",
            CursorShape::Underline => "underline",
        }
    }

    fn parse(v: &str) -> Option<Self> {
        Some(match v.to_ascii_lowercase().as_str() {
            "default" | "auto" => CursorShape::Default,
            "block" | "box" => CursorShape::Block,
            "bar" | "line" | "beam" | "ibeam" => CursorShape::Bar,
            "underline" | "underscore" => CursorShape::Underline,
            _ => return None,
        })
    }
}

/// What kind of value a setting has, see [`Config::kind_of`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// `true` or `false`.
    Switch,
    Number,
    List,
    Text,
}

/// Every setting, in one flat struct.
#[derive(Debug, Clone)]
pub struct Config {
    /// Key bindings that differ from the shipped ones, by action name, see
    /// [`crate::config::keys`]. Only what has been changed is kept, so an untouched
    /// config has no `[keys]` section and a binding added in a later version
    /// reaches everyone who has not overridden that action.
    pub keys: BTreeMap<String, String>,

    /// Show the files and folders whose names begin with a dot: `.gitignore`,
    /// `.github`, `.env`. On, as in any editor for code. Search, the commands
    /// and what Tab offers follow it. What is version control's own (`.git`) and
    /// macOS's clutter is left out of the browser whatever this says, see
    /// [`crate::files::tree`]. Was `show_hidden`, off unless turned on, until
    /// 0.8.1.
    pub hidden_files: bool,
    pub tab_width: usize,
    /// Re-read files and folders that another program changed, without being
    /// asked. Off makes `*reload` the only way the disk is looked at again.
    pub auto_reload: bool,
    /// Ask GitHub, once per run, whether a newer tiny has been released, and
    /// offer to install it. A no to that question turns it off, for good. Off
    /// leaves the settings' Update button, `*update`, `tiny --update` and the
    /// install line as the ways to update, see [`crate::update`].
    pub update_check: bool,

    /// Which side the browser is on.
    pub browser_side: Side,
    /// Share of the window the browser starts with, 0.1 - 0.6. Dragging its edge
    /// or the keys that move it change it for the session. Was `tree_width`
    /// until 0.8.1.
    pub browser_width: f32,
    /// Share of the window the list of changes in the git window starts with,
    /// 0.15 - 0.5. Its own, since it holds paths and buttons and the browser
    /// names, and they were one setting before 0.8.1.
    pub git_width: f32,
    /// Number the lines of a file, of any kind, being read or edited. With
    /// this off, markdown is drawn as a page, its paragraphs filled to the
    /// width of the pane, see [`crate::text::markdown::Layout`].
    pub line_numbers: bool,
    /// Beside the numbers, mark the lines changed since the last commit,
    /// see `app::gutter`.
    pub line_marks: bool,
    /// Which characters tiny draws its lines and markers with. See
    /// [`glyphs`]: the font is the terminal's, so this is how tiny is made to
    /// look right in any of them.
    pub glyphs: GlyphSet,
    /// How many colors tiny draws with: `auto` for as many as the terminal
    /// has, see [`host`], or fewer by hand.
    pub colors: Colors,
    /// Draw boxes around the panes. Off gives a plainer, quieter screen.
    pub borders: bool,
    /// The shape of the cursor in a file, and whether it blinks. Left at
    /// `default`, the terminal draws its own, as it is set to.
    pub cursor_shape: CursorShape,
    pub cursor_blink: bool,

    /// What code is colored with. Everything around it stays monochrome
    /// regardless.
    pub syntax_theme: SyntaxTheme,
    /// Directories never walked by search, by exact name.
    pub search_ignore: Vec<String>,

    /// Extensions treated as prose: wrapped, read first, edited on demand.
    /// Everything else that is text opens straight in the editor.
    pub prose_extensions: Vec<String>,

    pub theme: Theme,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            keys: BTreeMap::new(),
            hidden_files: true,
            tab_width: 4,
            auto_reload: true,
            update_check: true,
            browser_side: Side::Left,
            browser_width: BROWSER_WIDTH,
            git_width: GIT_WIDTH,
            line_numbers: true,
            line_marks: true,
            glyphs: GlyphSet::Auto,
            colors: Colors::Auto,
            borders: true,
            cursor_shape: CursorShape::Default,
            cursor_blink: true,
            syntax_theme: SyntaxTheme::Auto,
            search_ignore: SEARCH_IGNORE.iter().map(|s| s.to_string()).collect(),
            prose_extensions: [
                "md", "markdown", "mdown", "mkd", "txt", "text", "rst", "org", "adoc", "asciidoc",
                "log",
            ]
            .iter()
            .map(|s| s.to_string())
            .collect(),
            theme: Theme::default(),
        }
    }
}

impl Config {
    /// `~/.config/tiny/tiny.conf`.
    pub fn user_path() -> Option<PathBuf> {
        config_dir().map(|d| d.join(CONF_NAME))
    }

    /// `~/.config/tiny/plugins`, see [`crate::plugins`]. Beside `tiny.conf`,
    /// so everything that is tiny's own is in one folder.
    pub fn plugins_dir() -> Option<PathBuf> {
        config_dir().map(|d| d.join(PLUGINS_NAME))
    }

    /// Read the one config file, if it is there. Returns the config plus
    /// anything worth telling the user about.
    ///
    /// Called once, before the project is even resolved; nothing about which
    /// folder is open can change the answer.
    pub fn load() -> (Self, Option<String>) {
        Self::load_from(Self::user_path().as_deref())
    }

    /// The body of `load`, with the path passed in. Tests use this so they
    /// never depend on (or touch) whatever config the machine really has.
    pub fn load_from(user_conf: Option<&Path>) -> (Self, Option<String>) {
        match user_conf {
            Some(path) if path.exists() => file::read(path),
            _ => (Self::default(), None),
        }
    }

    /// Have the config file say what this does, and make it where there is
    /// none. Run once on first launch. Returns where it is.
    pub fn save(&self) -> Result<PathBuf> {
        let path = Self::user_path().ok_or_else(|| anyhow!("no config directory"))?;
        self.save_to(&path)?;
        Ok(path)
    }

    /// The same, at `path`: what `Ctrl+S` in the settings area does. Only the
    /// lines that say something else are changed, see [`file`](mod@file).
    pub fn save_to(&self, path: &Path) -> Result<()> {
        file::save(path, self)
    }

    /// Write one setting into the file at `path`, and nothing else.
    ///
    /// For an answer given outside the settings area, like a no to the update
    /// question. [`Config::save_to`] would take everything unsaved in this
    /// session with it.
    pub fn write_setting(path: &Path, key: &str, value: &str) -> Result<()> {
        let mut there = Self::load_from(Some(path)).0;
        there.set(key, value)?;
        there.save_to(path)
    }

    /// How many settings differ from the shipped ones.
    ///
    /// Counted through `get`, so it walks the same list the settings area
    /// shows and cannot fall out of step with it. Key bindings are not
    /// settings and are not counted; they have their own reset.
    pub fn changed_from_default(&self) -> usize {
        let shipped = Config::default();
        Self::settings_index()
            .iter()
            .filter(|(name, _)| self.get(name) != shipped.get(name))
            .count()
    }

    /// Clamp every numeric field into a range that cannot break the layout.
    ///
    /// Run after loading a file and after every `*set`, so there is no path by
    /// which a hand-edited `browser_width = 40` produces a tree wider than the
    /// window or a `tab_width = 0` produces an infinite loop.
    fn sanitized(mut self) -> Self {
        // `nan` parses as a number, and clamping leaves it as it is.
        if !self.browser_width.is_finite() {
            self.browser_width = BROWSER_WIDTH;
        }
        if !self.git_width.is_finite() {
            self.git_width = GIT_WIDTH;
        }
        self.browser_width = self.browser_width.clamp(0.10, 0.60);
        self.git_width = self.git_width.clamp(0.15, 0.50);
        self.tab_width = self.tab_width.clamp(1, 16);
        self
    }

    /// Every key `*set` accepts, with a hint of a word or two. Also what the
    /// in-program settings area lists, so the two can never drift apart.
    ///
    /// A hint says what the name does not (the values a setting takes, or
    /// what it is for when the name is not enough) and is empty otherwise.
    /// The settings area shows it only beside the row under the cursor.
    pub fn settings_index() -> &'static [(&'static str, &'static str)] {
        &[
            ("hidden_files", "dotfiles like .gitignore"),
            ("tab_width", "spaces per Tab"),
            ("auto_reload", "pick up outside changes"),
            ("update_check", "ask when a new tiny is out"),
            ("browser_side", "left or right"),
            ("browser_width", "how wide it starts, 0.1 to 0.6"),
            ("git_width", "the git window's list, 0.15 to 0.5"),
            ("line_numbers", ""),
            ("line_marks", "mark lines changed since the commit"),
            ("glyphs", "auto, unicode, console, vt100 or ascii"),
            ("colors", "auto, truecolor, 256, 16 or none"),
            ("borders", ""),
            ("cursor_shape", "default, block, bar or underline"),
            ("cursor_blink", "when it has a shape"),
            ("syntax_theme", "colors for code: auto, or one of seven"),
            ("prose_extensions", "wrapped, not code"),
            ("search_ignore", "folders search skips"),
            ("theme.text", ""),
            ("theme.dim", ""),
            ("theme.border", ""),
            ("theme.border_focus", "the part the arrows picked"),
            ("theme.border_entered", "the part the keyboard is in"),
            ("theme.selection", ""),
            ("theme.directory", ""),
            ("theme.heading", ""),
            ("theme.link", ""),
            ("theme.code", ""),
            ("theme.marker", "unsaved, and warnings"),
            ("theme.git_modified", "browser: changed since the commit"),
            ("theme.git_added", "browser: new"),
            ("theme.git_ignored", "browser: left out by .gitignore"),
            ("theme.git_conflict", "browser: a merge conflict"),
            ("theme.line_added", "beside a line number: new"),
            ("theme.line_modified", "beside a line number: changed"),
            (
                "theme.line_deleted",
                "beside a line number: lines taken out",
            ),
        ]
    }

    /// What kind of value a setting has: how it is written in the file, and
    /// what a plugin gets for it.
    pub fn kind_of(name: &str) -> Kind {
        match current_name(name) {
            "tab_width" | "browser_width" | "git_width" => Kind::Number,
            "prose_extensions" | "search_ignore" => Kind::List,
            name if Self::values_of(name) == ["true", "false"] => Kind::Switch,
            _ => Kind::Text,
        }
    }

    /// The values a setting can take, when there are few enough to list:
    /// what Tab offers after `*set` and its name.
    pub fn values_of(key: &str) -> &'static [&'static str] {
        match key {
            "hidden_files" | "auto_reload" | "update_check" | "line_numbers" | "line_marks"
            | "borders" | "cursor_blink" => &["true", "false"],
            "browser_side" => &["left", "right"],
            "glyphs" => &["auto", "unicode", "console", "vt100", "ascii"],
            "colors" => &["auto", "truecolor", "256", "16", "none"],
            "cursor_shape" => &["default", "block", "bar", "underline"],
            "syntax_theme" => SyntaxTheme::NAMES,
            _ => &[],
        }
    }

    /// Current value of a key, as it would be written to the file.
    ///
    /// Round-trips with [`Config::set`]: whatever comes out of `get` is
    /// accepted by `set` and produces the same value again. The settings area
    /// depends on that, since it seeds its edit field from `get` and feeds the
    /// result back to `set`.
    ///
    /// `None` means the key does not exist, which the caller reports as an
    /// unknown setting.
    pub fn get(&self, key: &str) -> Option<String> {
        Some(match current_name(key) {
            "hidden_files" => self.hidden_files.to_string(),
            "tab_width" => self.tab_width.to_string(),
            "auto_reload" => self.auto_reload.to_string(),
            "update_check" => self.update_check.to_string(),
            "browser_side" => side_name(self.browser_side).into(),
            "browser_width" => format!("{:.2}", self.browser_width),
            "git_width" => format!("{:.2}", self.git_width),
            "line_numbers" => self.line_numbers.to_string(),
            "line_marks" => self.line_marks.to_string(),
            "glyphs" => self.glyphs.name().into(),
            "colors" => self.colors.name().into(),
            "borders" => self.borders.to_string(),
            "cursor_shape" => self.cursor_shape.name().into(),
            "cursor_blink" => self.cursor_blink.to_string(),
            "syntax_theme" => self.syntax_theme.name().into(),
            "prose_extensions" => self.prose_extensions.join(" "),
            "search_ignore" => listed(&self.search_ignore),
            name => self.theme.spec(name.strip_prefix("theme.")?)?.clone(),
        })
    }

    /// Apply one `*set key value`. Rejects unknown keys and unparseable
    /// values rather than silently doing nothing.
    ///
    /// What was taken is not always what was given (`tab_width 99` is 16), so
    /// what to say of it is what [`Config::get`] has after. Callers must follow
    /// a successful `set` with `App::apply_config` to rebuild the palette and
    /// highlighter; the config alone is just data.
    pub fn set(&mut self, key: &str, value: &str) -> Result<()> {
        let v = value.trim();
        match current_name(key) {
            "hidden_files" => self.hidden_files = parse_bool(v)?,
            "tab_width" => self.tab_width = parse_num(v)?,
            "auto_reload" => self.auto_reload = parse_bool(v)?,
            "update_check" => self.update_check = parse_bool(v)?,
            "browser_side" => {
                self.browser_side = match v.to_ascii_lowercase().as_str() {
                    "left" => Side::Left,
                    "right" => Side::Right,
                    _ => return Err(anyhow!("browser_side must be left or right")),
                }
            }
            "browser_width" => {
                self.browser_width = v
                    .parse::<f32>()
                    .map_err(|_| anyhow!("browser_width must be a number like 0.15"))?
            }
            "git_width" => {
                self.git_width = v
                    .parse::<f32>()
                    .map_err(|_| anyhow!("git_width must be a number like 0.3"))?
            }
            "line_numbers" => self.line_numbers = parse_bool(v)?,
            "line_marks" => self.line_marks = parse_bool(v)?,
            "glyphs" => {
                self.glyphs = GlyphSet::parse(v).ok_or_else(|| {
                    anyhow!("glyphs must be auto, unicode, console, vt100 or ascii")
                })?
            }
            "colors" => {
                self.colors = Colors::parse(v)
                    .ok_or_else(|| anyhow!("colors must be auto, truecolor, 256, 16 or none"))?
            }
            "borders" => self.borders = parse_bool(v)?,
            "cursor_shape" => {
                self.cursor_shape = CursorShape::parse(v).ok_or_else(|| {
                    anyhow!("cursor_shape must be default, block, bar or underline")
                })?
            }
            "cursor_blink" => self.cursor_blink = parse_bool(v)?,
            "syntax_theme" => {
                self.syntax_theme = SyntaxTheme::parse(v).ok_or_else(|| {
                    let names = SyntaxTheme::NAMES.join(", ");
                    anyhow!("unknown syntax_theme `{v}`, try one of: {names}")
                })?
            }
            "prose_extensions" => self.prose_extensions = extensions(v),
            "search_ignore" => self.search_ignore = folders(v),
            name => {
                let spec = name
                    .strip_prefix("theme.")
                    .and_then(|n| self.theme.spec_mut(n));
                let spec = spec.ok_or_else(|| anyhow!("unknown setting `{key}`"))?;
                if let Some(word) = theme::unknown_word(v) {
                    return Err(anyhow!("`{word}` is not a color, or bold and the like"));
                }
                *spec = v.to_string();
            }
        }
        *self = std::mem::take(self).sanitized();
        Ok(())
    }
}

fn parse_bool(v: &str) -> Result<bool> {
    match v.to_ascii_lowercase().as_str() {
        "true" | "yes" | "on" | "1" => Ok(true),
        "false" | "no" | "off" | "0" => Ok(false),
        _ => Err(anyhow!("expected true or false, got `{v}`")),
    }
}

/// Extensions, with spaces or commas between them, as typed into `*set` or the
/// settings area. Leading dots are forgiven.
///
/// So `*set prose_extensions md,.txt rst` and `*set prose_extensions md txt
/// rst` mean the same thing. Never fails: with nothing in it, it is a list of
/// nothing, which is a legal value.
fn extensions(v: &str) -> Vec<String> {
    v.split([' ', ',', '\t'])
        .map(|s| s.trim_start_matches('.'))
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

/// Folders by name, with spaces between them, or commas for names that have
/// spaces of their own. A dot is part of a name, and a slash after one is not.
fn folders(v: &str) -> Vec<String> {
    let between: &[char] = if v.contains(',') {
        &[',']
    } else {
        &[' ', '\t']
    };
    v.split(between)
        .map(|s| s.trim().trim_end_matches(['/', '\\']))
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

/// `names` for [`folders`] to read back.
fn listed(names: &[String]) -> String {
    match names.iter().any(|name| name.contains(char::is_whitespace)) {
        // After the last too, for when it is the only one.
        true => names.join(", ") + ",",
        false => names.join(" "),
    }
}

fn parse_num(v: &str) -> Result<usize> {
    v.parse()
        .map_err(|_| anyhow!("expected a number, got `{v}`"))
}

fn side_name(s: Side) -> &'static str {
    match s {
        Side::Left => "left",
        Side::Right => "right",
    }
}

/// The one directory `tiny.conf` lives in, in the order the platforms are
/// asked: `$XDG_CONFIG_HOME/tiny`, then `%APPDATA%\tiny` on Windows, then
/// `~/config/settings/tiny` on Haiku and `~/.config/tiny` everywhere else.
///
/// `XDG_CONFIG_HOME` comes first everywhere because setting it is an explicit
/// choice, and `APPDATA` before the home directory because a Windows shell that
/// also defines `HOME` (git-bash, msys) should still put the file where the
/// rest of Windows keeps such things.
///
/// Returns `None` when none of them are set, which is why `--config` can fail
/// and why first-run config writing is best-effort.
fn config_dir() -> Option<PathBuf> {
    if let Ok(x) = std::env::var("XDG_CONFIG_HOME")
        && !x.is_empty()
    {
        return Some(Path::new(&x).join("tiny"));
    }
    if let Ok(appdata) = std::env::var("APPDATA")
        && !appdata.is_empty()
    {
        return Some(Path::new(&appdata).join("tiny"));
    }
    let settings = if cfg!(target_os = "haiku") {
        "config/settings"
    } else {
        ".config"
    };
    home_dir().map(|h| h.join(settings).join("tiny"))
}

/// The user's home directory: `$HOME`, or `%USERPROFILE%` on Windows, which is
/// where Windows puts it and does not set `HOME`.
pub fn home_dir() -> Option<PathBuf> {
    ["HOME", "USERPROFILE"].into_iter().find_map(|var| {
        std::env::var(var)
            .ok()
            .filter(|h| !h.is_empty())
            .map(PathBuf::from)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_applies_and_rejects() {
        let mut cfg = Config::default();
        cfg.set("tab_width", "8").unwrap();
        assert_eq!(cfg.tab_width, 8);
        cfg.set("browser_side", "right").unwrap();
        assert_eq!(cfg.browser_side, Side::Right);
        cfg.set("theme.heading", "cyan bold").unwrap();
        assert_eq!(cfg.theme.heading, "cyan bold");
        cfg.set("hidden_files", "no").unwrap();
        assert!(!cfg.hidden_files);
        // The names settings had before say the same thing.
        cfg.set("show_hidden", "yes").unwrap();
        assert!(cfg.hidden_files);
        cfg.set("tree_side", "left").unwrap();
        assert_eq!(cfg.browser_side, Side::Left);
        assert_eq!(cfg.get("tree_side").as_deref(), Some("left"));
        cfg.set("markers", "ascii").unwrap();
        assert_eq!(cfg.glyphs, GlyphSet::Ascii);

        assert!(cfg.set("no_such_key", "1").is_err());
        assert!(cfg.set("tab_width", "banana").is_err());
        assert!(cfg.set("browser_side", "sideways").is_err());
        assert!(cfg.set("syntax_theme", "solarized").is_err());
        assert!(cfg.set("theme.headin", "bold").is_err());
        let no = cfg.set("theme.heading", "bold purple").unwrap_err();
        assert!(no.to_string().contains("`purple`"), "{no}");
        assert_eq!(cfg.theme.heading, "cyan bold", "left as it was");
    }

    #[test]
    fn a_folder_keeps_its_dot_and_an_extension_does_without() {
        let mut cfg = Config::default();
        cfg.set("search_ignore", ".venv target/ node_modules")
            .unwrap();
        assert_eq!(cfg.search_ignore, [".venv", "target", "node_modules"]);
        cfg.set("prose_extensions", "md,.txt rst").unwrap();
        assert_eq!(cfg.prose_extensions, ["md", "txt", "rst"]);
        // A name with a space in it is told from two by the comma.
        for (typed, names) in [
            ("old builds, target", vec!["old builds", "target"]),
            ("old builds,", vec!["old builds"]),
            ("", vec![]),
        ] {
            cfg.set("search_ignore", typed).unwrap();
            assert_eq!(cfg.search_ignore, names);
            let said = cfg.get("search_ignore").unwrap();
            cfg.set("search_ignore", &said).unwrap();
            assert_eq!(cfg.search_ignore, names, "{said}");
        }
    }

    #[test]
    fn a_name_from_before_is_not_one_there_is_now() {
        let names: Vec<&str> = Config::settings_index().iter().map(|(n, _)| *n).collect();
        for (old, new) in RENAMED {
            assert!(!names.contains(old), "{old}");
            assert!(names.contains(new), "{new}");
        }
    }

    #[test]
    fn set_clamps_values_that_would_break_the_layout() {
        let mut cfg = Config::default();
        cfg.set("browser_width", "0.99").unwrap();
        assert_eq!(cfg.browser_width, 0.60);
        // The name it had before 0.8.1 says the same thing.
        cfg.set("tree_width", "0.25").unwrap();
        assert_eq!(cfg.browser_width, 0.25);
        cfg.set("browser_width", "nan").unwrap();
        assert_eq!(
            cfg.browser_width, BROWSER_WIDTH,
            "not a number is not a width"
        );
        cfg.set("git_width", "0.99").unwrap();
        assert_eq!(cfg.git_width, 0.50);
        cfg.set("git_width", "nan").unwrap();
        assert_eq!(cfg.git_width, GIT_WIDTH);
        cfg.set("tab_width", "0").unwrap();
        assert_eq!(cfg.tab_width, 1);
    }

    #[test]
    fn every_indexed_setting_can_be_read_and_written() {
        let mut cfg = Config::default();
        for (key, _) in Config::settings_index() {
            let current = cfg
                .get(key)
                .unwrap_or_else(|| panic!("`{key}` is listed but has no value"));
            cfg.set(key, &current)
                .unwrap_or_else(|e| panic!("`{key}` cannot take back its own value: {e}"));
        }
    }

    #[test]
    fn the_browser_starts_at_fifteen_percent() {
        let shipped = Config::default();
        assert_eq!((shipped.browser_width, shipped.git_width), (0.15, 0.30));
        assert!(shipped.hidden_files);
    }

    #[test]
    fn a_config_with_no_rebindings_has_none() {
        assert!(
            Config::default().keys.is_empty(),
            "the shipped keyboard is not written down twice"
        );
    }

    #[test]
    fn changed_from_default_counts_only_what_moved() {
        let mut cfg = Config::default();
        assert_eq!(cfg.changed_from_default(), 0);
        cfg.set("tab_width", "7").unwrap();
        cfg.set("browser_side", "right").unwrap();
        assert_eq!(cfg.changed_from_default(), 2);
        // A rebinding is not a setting, and has its own reset.
        cfg.keys.insert("tree.down".into(), "z".into());
        assert_eq!(cfg.changed_from_default(), 2);
    }
}
