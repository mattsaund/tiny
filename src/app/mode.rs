//! What is layered on top of the two panes.
//!
//! [`Mode`] is one of the two axes of state (see the folder's docs) and
//! every variant of it that carries something is defined here: the bar's
//! typed text and its results, a confirmation waiting for a yes, the
//! settings area's cursor, the keybinds window's.
//!
//! These are data, not behavior. Every one of them is *handled* somewhere
//! else ([`super::bar`], [`super::prompt`], [`super::settings`]) and what
//! lives here is only the shape of what those handlers are working on, so
//! that `App` can hold one of them without depending on any of them.

use std::path::PathBuf;

use crate::text::search::{Hit, Search};

/// Which pane has the keyboard. Combined with [`Mode`], this determines how
/// any given key is interpreted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Tree,
    Editor,
    /// The terminal under the panes, see `term`.
    Terminal,
}

/// Which window is on screen.
///
/// `Ctrl+G` switches to git and takes you back again; it is a window rather
/// than an overlay, so there is no stack to pop and no "back" that could land
/// you somewhere you did not choose. Esc from it returns to [`Window::Main`]
/// as well, which is where the files are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Window {
    /// The browser and the file: what tiny opens on.
    Main,
    /// Git, and what has changed.
    Source,
}

/// The character that turns the bar from a search into a command line.
///
/// One bar does both jobs, and this is the whole of the switch: type
/// `README` and it searches, type `*copy README.md to notes` and it runs. The
/// cost is that a search cannot begin with a literal `*`, which is a small
/// price for never having to remember which of two bars you are in.
pub(super) const COMMAND_SIGIL: char = '*';

/// State for the bar. Search results live here rather than on `App` because
/// they only exist while the bar is open, and closing it should discard them.
#[derive(Debug, Clone)]
pub struct Bar {
    pub input: String,
    /// Character index into `input`.
    pub cursor: usize,
    /// Re-run from scratch whenever the query changes. See the module docs in
    /// `search` for why that is affordable.
    pub results: Vec<Hit>,
    /// What finds them, while there is more to look at.
    pub(super) search: Option<Box<Search>>,
    /// The query has been typed into since `results` were found. They are
    /// found again before the next frame, or before a key that reads them,
    /// not per keystroke, so a burst of typing costs one search, not one a
    /// letter. See `App::settle`.
    pub(super) stale: bool,
    /// What Enter would do with the command typed so far, in words, or why
    /// it cannot. Worked out with the search, once typing pauses.
    pub plan: Option<Result<String, String>>,
    /// Highlighted result. Moving it previews that hit without leaving the bar.
    pub selected: usize,
    /// Whether a search has been run for what is typed, so an empty list
    /// can tell "no matches" from "nothing asked yet".
    pub searched: bool,
    /// The file that had the keyboard when the bar was opened, if any. Hits
    /// in it are listed first, see `App::run_search`.
    ///
    /// Remembered here rather than read back off the app, because stepping
    /// through results changes which file is open: read live, "the file you
    /// are in" would become the last result you looked at, and the ordering
    /// would rearrange itself under your cursor as you typed.
    pub home: Option<PathBuf>,
    /// Tab being pressed again and again on a word with several ways to
    /// finish it, see `bar::complete_command`.
    pub(super) cycle: Option<Cycle>,
}

/// The ways of finishing a word in the bar that Tab goes round.
#[derive(Debug, Clone)]
pub(super) struct Cycle {
    /// The line before any of them was put in.
    pub(super) before: String,
    /// What each would add to it.
    pub(super) rests: Vec<String>,
    /// Which of them is in the line now.
    pub(super) at: usize,
    /// The line as Tab last left it: typing anything else ends the round.
    pub(super) shown: String,
}

impl Bar {
    pub(super) fn new(input: String, home: Option<PathBuf>) -> Self {
        Self {
            cursor: input.chars().count(),
            input,
            results: Vec::new(),
            search: None,
            selected: 0,
            searched: false,
            stale: false,
            plan: None,
            home,
            cycle: None,
        }
    }

    /// Whether what has been typed so far is a command rather than a query.
    /// Re-read on every keystroke, so deleting the `*` turns the line back
    /// into a search and the results come straight back.
    pub fn is_command(&self) -> bool {
        self.input.starts_with(COMMAND_SIGIL)
    }

    /// Whether `results` are not all there are, or not yet those for what is typed.
    pub fn searching(&self) -> bool {
        self.search.is_some() || (self.stale && !self.is_command())
    }

    /// The command itself, without the sigil. Empty for a search.
    pub fn command(&self) -> &str {
        self.input.strip_prefix(COMMAND_SIGIL).unwrap_or("")
    }
}

/// The rows above the settings themselves: things you do, rather than values
/// you set.
///
/// They live at the top because they are what someone opening this area is
/// most often looking for, and because a button below thirty rows of settings
/// is a button nobody finds. `Plugins` opens the folder plugins go in, in the
/// desktop's own file manager, so one can be dragged in.
pub const BUTTONS: &[&str] = &["Keybinds", "Plugins", "Update", "Reset"];

/// The in-program settings area. Rows come from [`BUTTONS`] and then
/// `Config::settings_index`, so this holds only the cursor and whatever is
/// being typed.
#[derive(Debug, Clone, Default)]
pub struct Settings {
    /// Row under the cursor: the buttons first, then the settings.
    pub selected: usize,
    /// Present while a value is being typed.
    pub editing: Option<String>,
    pub cursor: usize,
}

impl Settings {
    /// The settings area with its cursor on the button `label`.
    pub fn on_button(label: &str) -> Self {
        Self {
            selected: BUTTONS.iter().position(|b| *b == label).unwrap_or(0),
            ..Self::default()
        }
    }
}

/// What a `y` will actually do. Every irreversible action in tiny goes through
/// one of these; there is no undo for a delete or a project-wide replace, so
/// the confirmation is the only guard.
#[derive(Debug, Clone)]
pub enum ConfirmKind {
    /// Remove a file, or a directory and everything under it.
    Delete(PathBuf),
    /// Leave with unsaved buffers open: `y` writes them first, `n` does not.
    QuitUnsaved,
    /// Rewrite every occurrence across the project.
    Replace {
        find: crate::text::search::Needle,
        replace: String,
    },
    /// Throw away every setting and go back to the shipped ones.
    ResetSettings,
    /// Throw away every rebinding and go back to the shipped keyboard.
    ResetKeybinds,
    /// A newer tiny, by its version, is out: `y` quits and installs it, `n`
    /// turns the question off for good. Drawn as a window of its own rather
    /// than on the status line, see `App::offer_update`. Put from the settings,
    /// by their Update button, it goes back there after a no.
    Update {
        version: String,
        from_settings: bool,
    },
    /// Delete a branch; with `force`, one whose commits are on no other.
    DeleteBranch { name: String, force: bool },
    /// Delete a branch from its remote, for everyone who uses it.
    DeleteRemoteBranch(String),
    /// Merge a branch into the one checked out.
    Merge(String),
}

/// A pending yes/no question. The `message` is built at the point the action
/// is requested, so it can quote real counts (how many files, how many
/// occurrences) rather than a generic warning.
#[derive(Debug, Clone)]
pub struct Confirm {
    pub kind: ConfirmKind,
    pub message: String,
}

/// What is layered over the normal two-pane view. Checked before [`Focus`] in
/// [`App::handle_key`](super::App::handle_key), so an open overlay owns the
/// keyboard.
#[derive(Debug, Clone)]
pub enum Mode {
    /// No overlay; keys go to whichever pane has focus.
    Normal,
    Confirm(Confirm),
    /// The keymap, with a scroll offset for terminals too short for it.
    Help(usize),
    Bar(Bar),
    Settings(Settings),
    /// The keybinds window, opened from the settings area.
    Keybinds(Keybinds),
}

/// The keybinds window: every action, and the keys that reach it.
#[derive(Debug, Clone, Default)]
pub struct Keybinds {
    /// Row under the cursor: the reset button first, then one row per action.
    pub selected: usize,
    /// Set while the next keypress is being read as a new binding rather than
    /// as a key. This is the only place in tiny where a key is data.
    pub capturing: bool,
}

/// The button above the keybinds list.
pub const KEYBIND_BUTTONS: &[&str] = &["Reset"];
