//! The fixtures every test here shares, and the tests themselves.
//!
//! One project on a temp directory with one of each thing the panes have to
//! handle (a folder, a markdown note, a source file, a picture that will not
//! decode) plus the helpers that drive an `App` without a terminal: [`screen`]
//! renders a frame into strings, [`select`] puts the cursor on a named row,
//! and [`k`] / [`ch`] / [`ctrl`] build key events.
//!
//! Tests assert on the drawn screen wherever they can. Checking that
//! `app.selected == 3` proves a field changed; checking that the name is on
//! the screen proves the user can see it, which is the thing that was actually
//! promised.

pub(super) use super::*;
pub(super) use crate::app::mode::*;
pub(super) use crate::app::parts::*;
pub(super) use crate::app::preview::*;
pub(super) use crate::config::keys::{Action, Keyboard};
pub(super) use crate::config::{GlyphSet, Side};
pub(super) use crossterm::event::KeyEventKind;
pub(super) use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
pub(super) use ratatui::Terminal;
pub(super) use ratatui::backend::TestBackend;
pub(super) use ratatui::style::{Color, Modifier};
pub(super) use std::fs;
pub(super) use std::path::{Path, PathBuf};

mod cd;
mod commands;
mod editing;
mod fileops;
mod glyphs;
mod layout;
mod links;
mod map;
mod mouse;
mod navigation;
mod plugins;
mod preview;
mod scrollbars;
mod scrolling;
mod search;
mod sentences;
mod settings;
mod single_file;
mod source;
mod split;
mod statusline;
mod text;
mod update;
mod watch;

/// A small project with one of each thing the panes have to handle.
pub(super) fn build(dir: &Path) {
    fs::create_dir_all(dir.join("notes")).unwrap();
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(
        dir.join("notes/design.md"),
        "# Design Notes\n\nThe core idea is a split view. See [[architecture]].\n\n- one\n- two\n",
    )
    .unwrap();
    fs::write(
        dir.join("src/main.py"),
        "import utils\n\n\ndef main():\n    return utils.load()\n",
    )
    .unwrap();
    fs::write(dir.join("README.md"), "# Fixture\n\nhello widget\n").unwrap();
    fs::write(dir.join("logo.png"), [0x89u8, b'P', b'N', b'G', 0, 1, 2, 3]).unwrap();
}

pub(super) fn target(root: &Path, file: Option<PathBuf>) -> project::Target {
    project::Target {
        root: root.to_path_buf(),
        file,
        created: false,
    }
}

pub(super) fn fixture() -> (tempfile::TempDir, App) {
    fixture_with(roomy())
}

/// The shipped settings, but for a browser with room for a name in the small
/// windows the tests draw: what they are about is its list. How wide it really
/// starts is `layout`'s to test.
pub(super) fn roomy() -> Config {
    Config {
        browser_width: 0.30,
        ..Config::default()
    }
}

pub(super) fn fixture_with(cfg: Config) -> (tempfile::TempDir, App) {
    let td = tempfile::tempdir().unwrap();
    build(td.path());
    let app = App::new(target(td.path(), None), cfg, None).unwrap();
    (td, app)
}

pub(super) fn screen(app: &mut App, w: u16, h: u16) -> Vec<String> {
    let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
    t.draw(|f| crate::ui::draw(f, app)).unwrap();
    let buf = t.backend().buffer().clone();
    (0..buf.area.height)
        .map(|y| {
            (0..buf.area.width)
                .map(|x| buf.cell((x, y)).map(|c| c.symbol()).unwrap_or(" "))
                .collect::<String>()
        })
        .collect()
}

pub(super) fn joined(app: &mut App) -> String {
    screen(app, 90, 24).join("\n")
}

/// Text drawn reversed, split by where it is on screen: the dropped-down
/// result list, and the preview pane below it.
///
/// Kept apart because both mark their matches, and counting them together
/// would let either one pass for both. The list spans the full width and sits
/// above the panes, so the split is by row, not by column: its bottom border
/// is the first `└` down the left edge, and everything under that belongs to
/// the panes. With no search open there is no list, and the whole screen below
/// the browser's columns is the preview.
pub(super) fn marked_by_pane(app: &mut App, w: u16, h: u16) -> (String, String) {
    let searching = matches!(&app.mode, Mode::Bar(b) if !b.is_command());
    let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
    t.draw(|f| crate::ui::draw(f, app)).unwrap();
    let buf = t.backend().buffer().clone();
    let read = |rows: std::ops::Range<u16>, cols: std::ops::Range<u16>| -> String {
        let mut out = String::new();
        for y in rows {
            for x in cols.clone() {
                match buf.cell((x, y)) {
                    Some(c) if c.modifier.contains(Modifier::REVERSED) => out.push_str(c.symbol()),
                    _ => {}
                }
            }
        }
        out
    };
    let split = if searching {
        (0..buf.area.height)
            .find(|y| buf.cell((0, *y)).is_some_and(|c| c.symbol() == "└"))
            .map_or(0, |y| y + 1)
    } else {
        0
    };
    // The side pane is `browser_width` of the window; a couple of columns of
    // slack covers its border either way.
    let panes_split = (w as f32 * app.config.browser_width) as u16 + 2;
    (
        read(0..split, 0..buf.area.width),
        read(split..buf.area.height, panes_split..buf.area.width),
    )
}

/// Just the preview pane's marks.
pub(super) fn marked_in_preview(app: &mut App, w: u16, h: u16) -> String {
    marked_by_pane(app, w, h).1
}

pub(super) fn type_search(app: &mut App, query: &str) {
    app.on_key(ch('/'));
    for c in query.chars() {
        app.on_key(ch(c));
    }
}

pub(super) fn k(code: KeyCode) -> KeyEvent {
    KeyEvent {
        code,
        modifiers: KeyModifiers::NONE,
        kind: KeyEventKind::Press,
        state: crossterm::event::KeyEventState::NONE,
    }
}

pub(super) fn ch(c: char) -> KeyEvent {
    k(KeyCode::Char(c))
}

pub(super) fn shift(code: KeyCode) -> KeyEvent {
    KeyEvent {
        modifiers: KeyModifiers::SHIFT,
        ..k(code)
    }
}

pub(super) fn ctrl(c: char) -> KeyEvent {
    ctrl_key(KeyCode::Char(c))
}

pub(super) fn ctrl_shift(code: KeyCode) -> KeyEvent {
    KeyEvent {
        modifiers: KeyModifiers::CONTROL | KeyModifiers::SHIFT,
        ..k(code)
    }
}

pub(super) fn ctrl_alt(code: KeyCode) -> KeyEvent {
    KeyEvent {
        modifiers: KeyModifiers::CONTROL | KeyModifiers::ALT,
        ..k(code)
    }
}

pub(super) fn alt(code: KeyCode) -> KeyEvent {
    KeyEvent {
        modifiers: KeyModifiers::ALT,
        ..k(code)
    }
}

pub(super) fn ctrl_key(code: KeyCode) -> KeyEvent {
    KeyEvent {
        modifiers: KeyModifiers::CONTROL,
        ..k(code)
    }
}

/// Into the browser, the way the keys get there: Esc until the arrows are
/// picking, left to the browser, and Enter to go in. Drawn between, since
/// where the parts are is what the last frame says.
pub(super) fn into_browser(app: &mut App) {
    for _ in 0..4 {
        if !app.entered {
            break;
        }
        app.on_key(k(KeyCode::Esc));
    }
    for _ in 0..4 {
        if app.focus == Focus::Tree {
            break;
        }
        screen(app, 100, 30);
        app.on_key(k(KeyCode::Left));
    }
    assert_eq!(app.focus, Focus::Tree, "left never reached the browser");
    if !app.entered {
        app.on_key(k(KeyCode::Enter));
    }
    assert!(app.entered, "and Enter went in");
}

pub(super) fn type_str(app: &mut App, s: &str) {
    for c in s.chars() {
        app.on_key(ch(c));
    }
}

/// Run a command from wherever the keyboard happens to be, exactly as a user
/// would: `Ctrl+F` for the bar, then a star and the command.
///
/// The chord rather than `/`, because in the editor a slash is a slash: the
/// same reason the chord exists at all.
pub(super) fn command(app: &mut App, line: &str) {
    command_bar(app);
    type_str(app, line);
    app.on_key(k(KeyCode::Enter));
}

/// Open the bar as the command line, the way a user does: `Ctrl+F` for the
/// bar, then the star that makes it one.
pub(super) fn command_bar(app: &mut App) {
    app.on_key(ctrl('f'));
    app.on_key(ch('*'));
}

/// Type `line` into the command bar, press Tab, and give back what the bar
/// holds afterwards.
pub(super) fn completed(app: &mut App, line: &str) -> String {
    command_bar(app);
    type_str(app, line);
    app.on_key(k(KeyCode::Tab));
    let Mode::Bar(b) = &app.mode else {
        panic!("the bar closed")
    };
    let out = b.command().to_string();
    app.on_key(k(KeyCode::Esc));
    out
}

/// Whether two paths name the same file, allowing for the ways an operating
/// system spells one.
///
/// A test that builds a path from the temp directory and compares it with one
/// that came back from `git` is comparing two spellings of the same file. On
/// macOS the temp directory lives under `/var`, which is a symlink to
/// `/private/var`, so git's answer and the test's differ by a directory nobody
/// typed. Windows has it the other way round: canonicalizing adds a `\\?\`
/// prefix that a plain path does not have, so resolving *both* is the only
/// comparison that holds everywhere.
pub(super) fn same_file(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// Open the settings area. A command now, not a key, see `config::keys`.
pub(super) fn settings(app: &mut App) {
    command(app, "config");
}

/// Switch to the map window, the way `Ctrl+L` does.
pub(super) fn open_map(app: &mut App) {
    app.on_key(ctrl('l'));
}

pub(super) fn select(app: &mut App, name: &str) {
    for _ in 0..12 {
        let paths: Vec<PathBuf> = app
            .rows
            .iter()
            .filter(|r| r.is_dir && !r.expanded)
            .map(|r| r.path.clone())
            .collect();
        if paths.is_empty() {
            break;
        }
        for p in paths {
            app.tree.expand(&p);
        }
        app.rows = app.tree.flatten();
    }
    // Expanding read those folders; stamp them the way the real navigation
    // keys would, so the disk watcher has something to compare against.
    app.note_dirs();
    let i = app
        .rows
        .iter()
        .position(|r| r.name == name)
        .unwrap_or_else(|| {
            panic!(
                "no row named {name} in {:?}",
                app.rows.iter().map(|r| &r.name).collect::<Vec<_>>()
            )
        });
    app.selected = i;
    app.sync_preview();
}

/// Move a freshly opened settings area's cursor onto the setting `name`,
/// past however many buttons sit above the settings.
pub(super) fn settings_on(app: &mut App, name: &str) {
    let index = Config::settings_index()
        .iter()
        .position(|(k, _)| *k == name)
        .unwrap_or_else(|| panic!("no setting called {name}"));
    for _ in 0..BUTTONS.len() + index {
        app.on_key(k(KeyCode::Down));
    }
}

/// Move a freshly opened settings area's cursor onto the button `label`.
pub(super) fn settings_button(app: &mut App, label: &str) {
    let row = BUTTONS
        .iter()
        .position(|b| *b == label)
        .unwrap_or_else(|| panic!("no button called {label}"));
    for _ in 0..row {
        app.on_key(k(KeyCode::Down));
    }
}

/// Open the keybinds window with the cursor on `action`.
pub(super) fn keybinds_on(app: &mut App, action: Action) {
    settings(app);
    app.on_key(k(KeyCode::Enter)); // the Keybinds button is the first row
    let rows = Action::all().position(|a| a == action).unwrap() + KEYBIND_BUTTONS.len();
    for _ in 0..rows {
        app.on_key(k(KeyCode::Down));
    }
}
