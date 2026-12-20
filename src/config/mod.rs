//! Configuration.
//!
//! One file, and only one: `tiny.conf`, next to whatever else the platform
//! keeps a user's settings in (see [`config_dir`]). How the program behaves is
//! a property of the person using it, not of the folder they happen to have
//! open, so there is deliberately no per-project override: every project on a
//! machine draws the same tree the same way.
//!
//! Every field has a default, so a partial or malformed file never stops the
//! program starting; it falls back and says so in the status bar.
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
//! 3. A row in [`Config::settings_index`]; this drives both `*set` completion
//!    and the in-program settings area.
//! 4. Arms in [`Config::get`] and [`Config::set`].
//!
//! Miss (3) and the setting works from a config file but is invisible in the
//! UI; miss (4) and `*set` reports it as unknown. The tests
//! `every_indexed_setting_can_be_read_and_written` and
//! `roundtrips_through_the_conf_file` catch most of this.
//!
//! # Nothing here fails hard
//!
//! A malformed file falls back to defaults and returns a warning string for
//! the status bar; an unknown word in a style spec is ignored; out-of-range
//! numbers are clamped by [`Config::sanitized`]. A typo in a config file
//! should cost you an underline, never the program.

pub mod glyphs;
pub mod host;
pub mod keys;
pub mod keyspec;
pub mod theme;

pub use self::glyphs::{GlyphSet, Glyphs};
pub use self::host::{Colors, Console, Host};
pub use self::theme::{Palette, Theme};

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Result, anyhow};
use serde::{Deserialize, Serialize};

/// The browser's share of the window, and the git window's list of changes'.
const BROWSER_WIDTH: f32 = 0.15;
const GIT_WIDTH: f32 = 0.30;
/// What `tree_width` was set to unless it had been changed, until 0.8.1.
const OLD_TREE_WIDTH: f64 = 0.30;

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
/// What it was until 0.8.1.
const OLD_SEARCH_IGNORE: &[&str] = &[".git", "target", "node_modules", ".venv", "__pycache__"];

/// The config file, in [`config_dir`]. There is exactly one of these.
pub const CONF_NAME: &str = "tiny.conf";

/// The plugins folder, beside the config file.
pub const PLUGINS_NAME: &str = "plugins";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
/// Which side of the window the tree pane occupies.
#[serde(rename_all = "lowercase")]
pub enum Side {
    Left,
    Right,
}

/// The shape of the cursor in a file, from the `cursor_shape` setting.
/// `Default` is whatever the terminal is set to draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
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

/// Every setting, in one flat struct.
///
/// `#[serde(default)]` is what makes a partial file legal: any key the user
/// left out is filled from [`Config::default`], so a two-line `tiny.conf` is
/// as valid as a complete one.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Fallback when the working directory cannot be read.
    pub default_root: PathBuf,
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

    /// Which side the project tree sits on.
    pub tree_side: Side,
    /// Share of the window the browser starts with, 0.1 - 0.6. Dragging its edge
    /// or the keys that move it change it for the session. Was `tree_width`
    /// until 0.8.1, and a file that still says so is read, see
    /// [`Config::read`].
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
    /// look right in any of them. Read from `markers` too, its old name.
    #[serde(alias = "markers")]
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

    /// syntect theme used for code. Chrome stays monochrome regardless.
    pub syntax_theme: String,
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
            default_root: home(),
            keys: BTreeMap::new(),
            hidden_files: true,
            tab_width: 4,
            auto_reload: true,
            update_check: true,
            tree_side: Side::Left,
            browser_width: BROWSER_WIDTH,
            git_width: GIT_WIDTH,
            line_numbers: true,
            line_marks: true,
            glyphs: GlyphSet::Auto,
            colors: Colors::Auto,
            borders: true,
            cursor_shape: CursorShape::Default,
            cursor_blink: true,
            syntax_theme: "base16-ocean.dark".into(),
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
        let mut warning = None;
        let cfg = match user_conf {
            Some(p) if p.exists() => match Self::read(p) {
                Ok(c) => c,
                Err(e) => {
                    warning = Some(format!("{CONF_NAME}: {e} (using defaults)"));
                    Self::default()
                }
            },
            _ => Self::default(),
        };
        (cfg.sanitized(), warning)
    }

    /// The file at `path`, with what an older tiny wrote made good.
    ///
    /// tiny writes every setting into the first file it makes, so a default that
    /// changes is in every file that was made before it. A line that says the
    /// old one is not a choice anybody made, and gives way to what each is now:
    ///
    /// - `tree_width` was one setting for the browser and the git window's list,
    ///   until 0.8.1 gave the browser less room than the list. A value set by
    ///   hand stays, for both, as it was.
    /// - `search_ignore` was a shorter list, and one that is exactly it is the
    ///   longer one now.
    /// - `show_hidden` was off unless turned on, and `hidden_files` is on, so
    ///   what it says is not looked at.
    ///
    /// A file that has the new names is as it says.
    fn read(path: &Path) -> Result<Self> {
        let text = fs::read_to_string(path)?;
        let mut cfg = toml::from_str::<Config>(&text)?;
        let table = text.parse::<toml::Table>()?;
        let old = table
            .get("tree_width")
            .and_then(|v| v.as_float().or_else(|| v.as_integer().map(|n| n as f64)));
        if let Some(old) = old.filter(|w| (w - OLD_TREE_WIDTH).abs() > 0.001) {
            if !table.contains_key("browser_width") {
                cfg.browser_width = old as f32;
            }
            if !table.contains_key("git_width") {
                cfg.git_width = old as f32;
            }
        }
        if cfg.search_ignore == OLD_SEARCH_IGNORE {
            cfg.search_ignore = SEARCH_IGNORE.iter().map(|s| s.to_string()).collect();
        }
        Ok(cfg)
    }

    /// Write to the config path, creating the directory if needed.
    ///
    /// Writes the *whole* config, including everything left at its default, so
    /// the generated file doubles as documentation of what can be set. Bound
    /// to `Ctrl+S` in the settings area, and run once on first launch.
    pub fn save(&self) -> Result<PathBuf> {
        let path = Self::user_path().ok_or_else(|| anyhow!("no config directory"))?;
        self.save_to(&path)?;
        Ok(path)
    }

    pub fn save_to(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, toml::to_string_pretty(self)?)?;
        Ok(())
    }

    /// Write one setting into the file at `path`, leaving the rest of it as it
    /// stands: the comments, the order, and whatever else is in it.
    ///
    /// For an answer given outside the settings area, like a no to the update
    /// question. [`Config::save_to`] writes the whole config, and that would
    /// take everything unsaved in this session with it, and write over anyone's
    /// comments.
    ///
    /// `value` is written as it is, so it is a plain word: `true`, `false` or a
    /// number. The file that results has to read back with the setting as
    /// asked, and one that does not is an error and is left untouched, not a
    /// guess at what was meant.
    pub fn write_setting(path: &Path, key: &str, value: &str) -> Result<()> {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(e.into()),
        };
        let edited = with_setting(&text, key, value);
        let reads = toml::from_str::<Config>(&edited).map_err(|e| {
            let e = e.to_string();
            anyhow!("{CONF_NAME}: {}", e.lines().next().unwrap_or_default())
        })?;
        if reads.get(key).as_deref() != Some(value) {
            return Err(anyhow!("{CONF_NAME} gives {key} a value somewhere else"));
        }
        if edited != text {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(path, edited)?;
        }
        Ok(())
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

    /// Clamp every numeric field into a range that cannot break the layout,
    /// and bring key names written by an older tiny up to date.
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
        keys::migrate(&mut self.keys);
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
            ("tree_side", "left or right"),
            ("browser_width", "how wide it starts, 0.1 to 0.6"),
            ("git_width", "the git window's list, 0.15 to 0.5"),
            ("line_numbers", ""),
            ("line_marks", "mark lines changed since the commit"),
            ("glyphs", "auto, unicode, console, vt100 or ascii"),
            ("colors", "auto, truecolor, 256, 16 or none"),
            ("borders", ""),
            ("cursor_shape", "default, block, bar or underline"),
            ("cursor_blink", "when it has a shape"),
            ("syntax_theme", "colors for code"),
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

    /// The values a setting can take, when there are few enough to list:
    /// what Tab offers after `*set` and its name.
    pub fn values_of(key: &str) -> &'static [&'static str] {
        match key {
            "hidden_files" | "auto_reload" | "update_check" | "line_numbers" | "line_marks"
            | "borders" | "cursor_blink" => &["true", "false"],
            "tree_side" => &["left", "right"],
            "glyphs" => &["auto", "unicode", "console", "vt100", "ascii"],
            "colors" => &["auto", "truecolor", "256", "16", "none"],
            "cursor_shape" => &["default", "block", "bar", "underline"],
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
        Some(match key {
            "hidden_files" => self.hidden_files.to_string(),
            "tab_width" => self.tab_width.to_string(),
            "auto_reload" => self.auto_reload.to_string(),
            "update_check" => self.update_check.to_string(),
            "tree_side" => side_name(self.tree_side).into(),
            "browser_width" => format!("{:.2}", self.browser_width),
            "git_width" => format!("{:.2}", self.git_width),
            "line_numbers" => self.line_numbers.to_string(),
            "line_marks" => self.line_marks.to_string(),
            "glyphs" => self.glyphs.name().into(),
            "colors" => self.colors.name().into(),
            "borders" => self.borders.to_string(),
            "cursor_shape" => self.cursor_shape.name().into(),
            "cursor_blink" => self.cursor_blink.to_string(),
            "syntax_theme" => self.syntax_theme.clone(),
            "prose_extensions" => self.prose_extensions.join(" "),
            "search_ignore" => self.search_ignore.join(" "),
            "theme.text" => self.theme.text.clone(),
            "theme.dim" => self.theme.dim.clone(),
            "theme.border" => self.theme.border.clone(),
            "theme.border_focus" => self.theme.border_focus.clone(),
            "theme.border_entered" => self.theme.border_entered.clone(),
            "theme.selection" => self.theme.selection.clone(),
            "theme.directory" => self.theme.directory.clone(),
            "theme.heading" => self.theme.heading.clone(),
            "theme.link" => self.theme.link.clone(),
            "theme.code" => self.theme.code.clone(),
            "theme.marker" => self.theme.marker.clone(),
            "theme.git_modified" => self.theme.git_modified.clone(),
            "theme.git_added" => self.theme.git_added.clone(),
            "theme.git_ignored" => self.theme.git_ignored.clone(),
            "theme.git_conflict" => self.theme.git_conflict.clone(),
            "theme.line_added" => self.theme.line_added.clone(),
            "theme.line_modified" => self.theme.line_modified.clone(),
            "theme.line_deleted" => self.theme.line_deleted.clone(),
            _ => return None,
        })
    }

    /// Apply one `*set key value`. Rejects unknown keys and unparseable
    /// values rather than silently doing nothing.
    ///
    /// Note that theme entries are stored as raw strings without validation:
    /// [`theme::parse_style`] ignores words it does not recognize, so a misspelled
    /// color is accepted here and simply has no effect when drawn. Callers
    /// must follow a successful `set` with `App::apply_config` to rebuild the
    /// palette and highlighter; the config alone is just data.
    pub fn set(&mut self, key: &str, value: &str) -> Result<()> {
        let v = value.trim();
        match key {
            // `show_hidden` was this setting's name before 0.8.1.
            "hidden_files" | "show_hidden" => self.hidden_files = parse_bool(v)?,
            "tab_width" => self.tab_width = parse_num(v)?,
            "auto_reload" => self.auto_reload = parse_bool(v)?,
            "update_check" => self.update_check = parse_bool(v)?,
            "tree_side" => {
                self.tree_side = match v.to_ascii_lowercase().as_str() {
                    "left" => Side::Left,
                    "right" => Side::Right,
                    _ => return Err(anyhow!("tree_side must be left or right")),
                }
            }
            // `tree_width` was this setting's name before 0.8.1.
            "browser_width" | "tree_width" => {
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
            // `markers` was this setting's name before it covered more than
            // the browser, and is still what some people will type.
            "glyphs" | "markers" => {
                self.glyphs = GlyphSet::parse(v).ok_or_else(|| {
                    anyhow!("glyphs must be auto, unicode, console, vt100 or ascii")
                })?
            }
            "colors" => {
                self.colors = Colors::parse(v)
                    .ok_or_else(|| anyhow!("colors must be auto, truecolor, 256, 16 or none"))?
            }
            "borders" => self.borders = parse_bool(v)?,
            "cursor_shape" | "cursor" => {
                self.cursor_shape = CursorShape::parse(v).ok_or_else(|| {
                    anyhow!("cursor_shape must be default, block, bar or underline")
                })?
            }
            "cursor_blink" => self.cursor_blink = parse_bool(v)?,
            "syntax_theme" => {
                crate::text::highlight::check_theme(v).map_err(|e| anyhow!(e))?;
                self.syntax_theme = v.to_string();
            }
            "prose_extensions" => self.prose_extensions = parse_list(v),
            "search_ignore" => self.search_ignore = parse_list(v),
            "theme.text" => self.theme.text = v.to_string(),
            "theme.dim" => self.theme.dim = v.to_string(),
            "theme.border" => self.theme.border = v.to_string(),
            "theme.border_focus" => self.theme.border_focus = v.to_string(),
            "theme.border_entered" => self.theme.border_entered = v.to_string(),
            "theme.selection" => self.theme.selection = v.to_string(),
            "theme.directory" => self.theme.directory = v.to_string(),
            "theme.heading" => self.theme.heading = v.to_string(),
            "theme.link" => self.theme.link = v.to_string(),
            "theme.code" => self.theme.code = v.to_string(),
            "theme.marker" => self.theme.marker = v.to_string(),
            "theme.git_modified" => self.theme.git_modified = v.to_string(),
            "theme.git_added" => self.theme.git_added = v.to_string(),
            "theme.git_ignored" => self.theme.git_ignored = v.to_string(),
            "theme.git_conflict" => self.theme.git_conflict = v.to_string(),
            "theme.line_added" => self.theme.line_added = v.to_string(),
            "theme.line_modified" => self.theme.line_modified = v.to_string(),
            "theme.line_deleted" => self.theme.line_deleted = v.to_string(),
            _ => return Err(anyhow!("unknown setting `{key}`")),
        }
        *self = std::mem::take(self).sanitized();
        Ok(())
    }
}

/// `text`, a config file, with the setting `key` written as `value`: where it
/// stands now if it is there, and otherwise at the end of the settings in no
/// section, which is where a file's own come before the first `[header]`.
/// Everything else comes back byte for byte.
fn with_setting(text: &str, key: &str, value: &str) -> String {
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut top_end = text.len();
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        if line.trim_start().starts_with('[') {
            top_end = offset;
            break;
        }
        offset += line.len();
    }
    let (top, rest) = text.split_at(top_end);

    let mut out = String::with_capacity(text.len() + key.len() + value.len() + 8);
    let mut found = false;
    for line in top.split_inclusive('\n') {
        if found || !gives(line, key) {
            out.push_str(line);
            continue;
        }
        found = true;
        let body = line.trim_end_matches(['\r', '\n']);
        let indent = &line[..line.len() - line.trim_start().len()];
        // The value is a plain word, so a `#` after it starts a comment.
        let comment = body
            .find('#')
            .map(|i| format!("  {}", body[i..].trim_end()))
            .unwrap_or_default();
        let ending = &line[body.len()..];
        out.push_str(&format!("{indent}{key} = {value}{comment}{ending}"));
    }
    if !found {
        // Ahead of the blank line that comes before the first section, if
        // there is one, so the new line joins the settings above it.
        let gap = out.split_off(out.trim_end().len());
        if !out.is_empty() {
            out.push_str(newline);
        }
        out.push_str(&format!("{key} = {value}"));
        match (gap.is_empty(), rest.is_empty()) {
            (false, _) => out.push_str(&gap),
            (true, true) => out.push_str(newline),
            (true, false) => {
                out.push_str(newline);
                out.push_str(newline);
            }
        }
    }
    out.push_str(rest);
    out
}

/// Whether a line of a config file gives `key` its value: the key and an `=`
/// after it, with the name in quotes or not.
fn gives(line: &str, key: &str) -> bool {
    let line = line.trim_start();
    [key.to_string(), format!("\"{key}\""), format!("'{key}'")]
        .iter()
        .any(|name| {
            line.strip_prefix(name.as_str())
                .is_some_and(|rest| rest.trim_start().starts_with('='))
        })
}

fn parse_bool(v: &str) -> Result<bool> {
    match v.to_ascii_lowercase().as_str() {
        "true" | "yes" | "on" | "1" => Ok(true),
        "false" | "no" | "off" | "0" => Ok(false),
        _ => Err(anyhow!("expected true or false, got `{v}`")),
    }
}

/// A whitespace- or comma-separated list, as typed into `*set` or the
/// settings area. Leading dots on extensions are forgiven.
///
/// So `*set prose_extensions md,.txt rst` and `*set prose_extensions md txt
/// rst` mean the same thing. Never fails: an unparseable list is an empty
/// one, which is a legal value.
fn parse_list(v: &str) -> Vec<String> {
    v.split([' ', ',', '\t'])
        .map(|s| s.trim().trim_start_matches('.'))
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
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

/// The home directory, or `.` when there isn't one, used only as
/// `default_root`, the fallback for when the working directory cannot be read
/// at all.
fn home() -> PathBuf {
    home_dir().unwrap_or_else(|| PathBuf::from("."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_config_keeps_defaults_for_everything_else() {
        let cfg: Config = toml::from_str("hidden_files = false\ntab_width = 2\n").unwrap();
        assert!(!cfg.hidden_files);
        assert_eq!(cfg.tab_width, 2);
        assert_eq!(cfg.tree_side, Side::Left);
        assert_eq!(cfg.theme.heading, "bold");
    }

    #[test]
    fn set_applies_and_rejects() {
        let mut cfg = Config::default();
        cfg.set("tab_width", "8").unwrap();
        assert_eq!(cfg.tab_width, 8);
        cfg.set("tree_side", "right").unwrap();
        assert_eq!(cfg.tree_side, Side::Right);
        cfg.set("theme.heading", "cyan bold").unwrap();
        assert_eq!(cfg.theme.heading, "cyan bold");
        cfg.set("hidden_files", "no").unwrap();
        assert!(!cfg.hidden_files);
        // The name it had before 0.8.1 says the same thing.
        cfg.set("show_hidden", "yes").unwrap();
        assert!(cfg.hidden_files);

        assert!(cfg.set("no_such_key", "1").is_err());
        assert!(cfg.set("tab_width", "banana").is_err());
        assert!(cfg.set("tree_side", "sideways").is_err());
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
    fn roundtrips_through_the_conf_file() {
        let td = tempfile::tempdir().unwrap();
        let path = td.path().join(CONF_NAME);
        let mut cfg = Config::default();
        cfg.set("tree_side", "right").unwrap();
        cfg.set("theme.link", "cyan underline").unwrap();
        cfg.save_to(&path).unwrap();

        let back = Config::read(&path).unwrap();
        assert_eq!(back.tree_side, Side::Right);
        assert_eq!(back.theme.link, "cyan underline");
    }

    #[test]
    fn one_setting_is_written_where_it_stands_and_nothing_else_moves() {
        let text = "# my settings\nshow_hidden = true\n\
                    update_check = true   # ask me\ntab_width = 2\n\n\
                    [theme]\ntext = \"bold\"\n";
        assert_eq!(
            with_setting(text, "update_check", "false"),
            "# my settings\nshow_hidden = true\n\
             update_check = false  # ask me\ntab_width = 2\n\n\
             [theme]\ntext = \"bold\"\n"
        );
    }

    #[test]
    fn a_setting_a_file_lacks_goes_above_its_first_section() {
        for (text, expected) in [
            ("", "update_check = false\n"),
            ("tab_width = 2", "tab_width = 2\nupdate_check = false\n"),
            ("tab_width = 2\n", "tab_width = 2\nupdate_check = false\n"),
            (
                "tab_width = 2\n\n[theme]\ntext = \"bold\"\n",
                "tab_width = 2\nupdate_check = false\n\n[theme]\ntext = \"bold\"\n",
            ),
            (
                "[theme]\ntext = \"bold\"\n",
                "update_check = false\n\n[theme]\ntext = \"bold\"\n",
            ),
            (
                "search_ignore = [\n    \"a\",\n    \"b\",\n]\n[theme]\n",
                "search_ignore = [\n    \"a\",\n    \"b\",\n]\nupdate_check = false\n[theme]\n",
            ),
        ] {
            assert_eq!(
                with_setting(text, "update_check", "false"),
                expected,
                "{text:?}"
            );
        }
    }

    #[test]
    fn a_setting_is_known_by_its_own_name_and_no_other() {
        let written = |text: &str| with_setting(text, "update_check", "false");
        // Spelled in other ways, the same setting.
        assert_eq!(written("  update_check=true\n"), "  update_check = false\n");
        assert_eq!(
            written("\"update_check\" = true\n"),
            "update_check = false\n"
        );
        assert_eq!(written("'update_check' = true\n"), "update_check = false\n");
        // And not the same: a longer name, a comment, one in a section.
        assert_eq!(
            written("update_checks = true\n# update_check = true\n"),
            "update_checks = true\n# update_check = true\nupdate_check = false\n"
        );
        assert_eq!(
            written("[keys]\nupdate_check = \"x\"\n"),
            "update_check = false\n\n[keys]\nupdate_check = \"x\"\n"
        );
    }

    #[test]
    fn windows_line_endings_stay() {
        assert_eq!(
            with_setting(
                "tab_width = 2\r\nupdate_check = true\r\n",
                "update_check",
                "false"
            ),
            "tab_width = 2\r\nupdate_check = false\r\n"
        );
        assert_eq!(
            with_setting("tab_width = 2\r\n\r\n[theme]\r\n", "update_check", "false"),
            "tab_width = 2\r\nupdate_check = false\r\n\r\n[theme]\r\n"
        );
    }

    #[test]
    fn the_file_tiny_writes_comes_back_with_one_line_changed() {
        let shipped = toml::to_string_pretty(&Config::default()).unwrap();
        let edited = with_setting(&shipped, "update_check", "false");
        let differ: Vec<(&str, &str)> = shipped
            .lines()
            .zip(edited.lines())
            .filter(|(a, b)| a != b)
            .collect();
        assert_eq!(differ, [("update_check = true", "update_check = false")]);
        assert_eq!(shipped.lines().count(), edited.lines().count());
        assert!(!toml::from_str::<Config>(&edited).unwrap().update_check);
    }

    #[test]
    fn write_setting_makes_the_file_when_there_is_none() {
        let td = tempfile::tempdir().unwrap();
        let path = td.path().join("made").join(CONF_NAME);
        Config::write_setting(&path, "update_check", "false").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "update_check = false\n");
        let (cfg, warning) = Config::load_from(Some(&path));
        assert!(!cfg.update_check && warning.is_none());
        assert_eq!(cfg.tab_width, Config::default().tab_width);
    }

    #[test]
    fn write_setting_leaves_a_file_it_cannot_make_sense_of_alone() {
        let td = tempfile::tempdir().unwrap();
        let path = td.path().join(CONF_NAME);
        for text in [
            "tab_width = = 3\n",
            // A value of its own the edit cannot see: the name is spelled with
            // an escape, so writing the line would make it twice.
            "\"update\\u005fcheck\" = true\n",
        ] {
            fs::write(&path, text).unwrap();
            assert!(
                Config::write_setting(&path, "update_check", "false").is_err(),
                "{text:?}"
            );
            assert_eq!(fs::read_to_string(&path).unwrap(), text, "left as it was");
        }
    }

    #[test]
    fn a_file_that_already_says_so_is_not_written_again() {
        let td = tempfile::tempdir().unwrap();
        let path = td.path().join(CONF_NAME);
        fs::write(&path, "update_check = false\ntab_width = 2\n").unwrap();
        let before = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(before)
            .unwrap();
        Config::write_setting(&path, "update_check", "false").unwrap();
        // Give or take a fraction of a second, which Haiku's disks add of their own.
        let now = fs::metadata(&path).unwrap().modified().unwrap();
        assert!(
            now.duration_since(before).is_ok_and(|d| d.as_secs() == 0),
            "nothing to change, so nothing written"
        );
    }

    /// A config file holding `text`, read.
    fn file_saying(text: &str) -> Config {
        let td = tempfile::tempdir().unwrap();
        let path = td.path().join(CONF_NAME);
        fs::write(&path, text).unwrap();
        Config::load_from(Some(&path)).0
    }

    #[test]
    fn the_browser_starts_at_fifteen_percent() {
        assert_eq!(Config::default().browser_width, 0.15);
        assert_eq!(
            Config::default().git_width,
            0.30,
            "the git window as it was"
        );
        assert_eq!(file_saying("tab_width = 2\n").browser_width, 0.15);
    }

    #[test]
    fn the_old_default_in_a_file_gives_way_to_the_new_one() {
        // Every file tiny made until 0.8.1 had this line in it.
        let cfg = file_saying("tree_width = 0.3\n");
        assert_eq!(cfg.browser_width, 0.15);
        assert_eq!(cfg.git_width, 0.30);
    }

    #[test]
    fn a_width_set_by_hand_stays_for_both() {
        let cfg = file_saying("tree_width = 0.4\n");
        assert_eq!(cfg.browser_width, 0.4, "the browser's was this");
        assert_eq!(cfg.git_width, 0.4, "and the git window's was the same one");
        // Wider than the list goes, so it is clamped as it was drawn.
        assert_eq!(file_saying("tree_width = 0.6\n").git_width, 0.50);
        // A whole number is a number.
        assert_eq!(file_saying("tree_width = 1\n").browser_width, 0.60);
    }

    #[test]
    fn the_new_names_are_what_they_say() {
        let cfg = file_saying("tree_width = 0.4\nbrowser_width = 0.3\ngit_width = 0.2\n");
        assert_eq!(cfg.browser_width, 0.3, "the old default, asked for");
        assert_eq!(cfg.git_width, 0.2);
        // One of them said, the other from the old.
        let cfg = file_saying("tree_width = 0.4\nbrowser_width = 0.2\n");
        assert_eq!((cfg.browser_width, cfg.git_width), (0.2, 0.4));
    }

    #[test]
    fn hidden_files_are_shown_whatever_an_older_file_says() {
        assert!(Config::default().hidden_files);
        // The line every file had, which nobody had chosen.
        assert!(file_saying("show_hidden = false\n").hidden_files);
        assert!(file_saying("show_hidden = true\n").hidden_files);
        // Said by the name it has now, it is a choice.
        assert!(!file_saying("hidden_files = false\n").hidden_files);
        assert!(!file_saying("show_hidden = true\nhidden_files = false\n").hidden_files);
    }

    #[test]
    fn the_old_folders_search_skipped_give_way_to_the_longer_list() {
        let was = "search_ignore = [\".git\", \"target\", \"node_modules\", \".venv\", \"__pycache__\"]\n";
        let cfg = file_saying(was);
        assert!(
            cfg.search_ignore.iter().any(|d| d == ".next"),
            "{:?}",
            cfg.search_ignore
        );
        assert!(cfg.search_ignore.iter().any(|d| d == "target"));
        // One of anyone's own is theirs.
        let mine = file_saying("search_ignore = [\".git\", \"target\"]\n");
        assert_eq!(mine.search_ignore, [".git", "target"]);
    }

    #[test]
    fn a_file_the_last_tiny_wrote_opens_as_a_fresh_one_does() {
        // The lines of a file that nobody had changed anything in, as 0.7.4
        // wrote them, about what this version starts differently.
        let cfg = file_saying(
            "show_hidden = false\ntab_width = 4\nauto_reload = true\nupdate_check = true\n\
             tree_side = \"left\"\ntree_width = 0.3\nline_numbers = true\n\
             search_ignore = [\".git\", \"target\", \"node_modules\", \".venv\", \"__pycache__\"]\n",
        );
        let shipped = Config::default();
        assert_eq!(cfg.hidden_files, shipped.hidden_files);
        assert_eq!(cfg.browser_width, shipped.browser_width);
        assert_eq!(cfg.git_width, shipped.git_width);
        assert_eq!(cfg.search_ignore, shipped.search_ignore);
    }

    #[test]
    fn a_saved_file_says_the_new_names_and_not_the_old() {
        let text = toml::to_string_pretty(&file_saying("tree_width = 0.3\n")).unwrap();
        assert!(text.contains("browser_width = 0.15"), "{text}");
        assert!(text.contains("git_width = 0.3"), "{text}");
        assert!(!text.contains("tree_width"), "{text}");
    }

    #[test]
    fn the_one_conf_file_is_what_gets_read() {
        let td = tempfile::tempdir().unwrap();
        let path = td.path().join(CONF_NAME);
        fs::write(&path, "tab_width = 2\ntree_side = \"right\"\n").unwrap();

        let (cfg, warning) = Config::load_from(Some(&path));
        assert_eq!(cfg.tab_width, 2);
        assert_eq!(cfg.tree_side, Side::Right);
        assert!(warning.is_none());
    }

    #[test]
    fn rebindings_survive_the_round_trip_through_the_file() {
        let td = tempfile::tempdir().unwrap();
        let path = td.path().join(CONF_NAME);
        let mut cfg = Config::default();
        cfg.keys.insert("tree.down".into(), "z".into());
        cfg.save_to(&path).unwrap();

        let (back, warning) = Config::load_from(Some(&path));
        assert!(warning.is_none());
        assert_eq!(back.keys.get("tree.down").map(String::as_str), Some("z"));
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
        cfg.set("tree_side", "right").unwrap();
        assert_eq!(cfg.changed_from_default(), 2);
        // A rebinding is not a setting, and has its own reset.
        cfg.keys.insert("tree.down".into(), "z".into());
        assert_eq!(cfg.changed_from_default(), 2);
    }

    #[test]
    fn a_broken_conf_file_warns_instead_of_stopping_the_program() {
        let td = tempfile::tempdir().unwrap();
        let path = td.path().join(CONF_NAME);
        fs::write(&path, "tab_width = = =\n").unwrap();

        let (cfg, warning) = Config::load_from(Some(&path));
        assert_eq!(cfg.tab_width, 4, "falls back to the default");
        assert!(warning.is_some_and(|w| w.contains(CONF_NAME)));
    }

    #[test]
    fn a_config_from_before_glyphs_keeps_its_look() {
        // `markers` was the setting's old name, and `arrows` its old value.
        let cfg: Config = toml::from_str("markers = \"ascii\"\n").unwrap();
        assert_eq!(cfg.glyphs, GlyphSet::Ascii);
        let cfg: Config = toml::from_str("markers = \"arrows\"\n").unwrap();
        assert_eq!(cfg.glyphs, GlyphSet::Unicode);

        let mut cfg = Config::default();
        cfg.set("markers", "ascii").unwrap();
        assert_eq!(cfg.get("glyphs").as_deref(), Some("ascii"));
    }

    #[test]
    fn a_missing_conf_file_is_simply_the_defaults() {
        let td = tempfile::tempdir().unwrap();
        let (cfg, warning) = Config::load_from(Some(&td.path().join("nothing-here.conf")));
        assert_eq!(cfg.tab_width, Config::default().tab_width);
        assert!(warning.is_none());
    }
}
