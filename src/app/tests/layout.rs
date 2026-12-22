//! Where the panes end up, and what they are painted with.
//!
//! The window is two panes and up to two single-row strips, each placeable at
//! either end, so there are more arrangements than there look to be. These
//! also hold the monochrome brief: with the shipped palette, nothing on screen
//! may name a color; meaning is carried by bold, dim, underline and reverse
//! so tiny inherits the terminal's own theme.

use super::*;

#[test]
fn opens_with_the_project_tree_and_a_preview() {
    let (_td, mut app) = fixture();
    let out = joined(&mut app);
    assert!(out.contains("BROWSER"), "{out}");
    for name in ["notes", "src", "README.md", "logo.png"] {
        assert!(out.contains(name), "tree is missing {name}:\n{out}");
    }
}

#[test]
fn the_tree_can_be_moved_to_the_right_hand_side() {
    let cfg = Config {
        browser_side: Side::Right,
        ..Config::default()
    };
    let (_td, mut app) = fixture_with(cfg);
    select(&mut app, "README.md");
    let rows = screen(&mut app, 90, 24);
    let header = &rows[0];
    let browser_at = header.find("BROWSER").expect("tree pane is drawn");
    let file_at = header.find("README.md").expect("preview pane is drawn");
    assert!(
        browser_at > file_at,
        "the tree should be on the right:\n{header}"
    );
}

/// How many columns the browser is drawn, in a window `w` wide.
fn browser_drawn(app: &mut App, w: u16) -> u16 {
    screen(app, w, 24);
    let (x0, x1) = app.last_tree_cols.expect("the browser is on screen");
    x1 - x0
}

#[test]
fn the_browser_starts_at_fifteen_percent_of_the_window() {
    let (_td, mut app) = fixture_with(Config::default());
    assert_eq!(browser_drawn(&mut app, 200), 30);
    assert_eq!(browser_drawn(&mut app, 156), 23);
    assert_eq!(browser_drawn(&mut app, 100), 15);
    // Never so narrow that there is no reading a name in it.
    assert_eq!(browser_drawn(&mut app, 80), 14);
    assert_eq!(browser_drawn(&mut app, 40), 14);
}

#[test]
fn how_wide_the_browser_starts_is_a_setting() {
    let td = tempfile::tempdir().unwrap();
    let conf = td.path().join("tiny.conf");
    for (line, columns) in [
        ("browser_width = 0.4", 80),
        ("browser_width = 0.25", 50),
        ("# nothing about it", 30),
        // Past either end, as far as it goes.
        ("browser_width = 0.9", 120),
        ("browser_width = 0.01", 20),
    ] {
        fs::write(&conf, format!("{line}\n")).unwrap();
        let (config, warnings) = Config::load_from(Some(&conf));
        assert!(warnings.is_none(), "{line}: {warnings:?}");
        let (_td, mut app) = fixture_with(config);
        assert_eq!(browser_drawn(&mut app, 200), columns, "{line}");
    }
}

#[test]
fn the_git_windows_list_has_a_width_of_its_own() {
    let (_td, mut app) = fixture_with(Config::default());
    let git = |app: &App| app.config.git_width;
    let browser = |app: &App| app.config.browser_width;
    assert_eq!((browser(&app), git(&app)), (0.15, 0.30));
    browser_drawn(&mut app, 200);
    into_browser(&mut app);
    app.on_key(ch('>'));
    assert!(browser(&app) > 0.15, "{}", app.status);
    assert_eq!(git(&app), 0.30, "moving one leaves the other where it was");
    let moved = browser(&app);
    command(&mut app, "set git_width 0.4");
    assert_eq!((browser(&app), git(&app)), (moved, 0.4));
}

#[test]
fn borders_can_be_turned_off_for_a_quieter_screen() {
    let cfg = Config {
        borders: false,
        ..Config::default()
    };
    let (_td, mut app) = fixture_with(cfg);
    let out = joined(&mut app);
    assert!(!out.contains('┌'), "no box corners:\n{out}");
    assert!(!out.contains('│'), "no box sides:\n{out}");
    assert!(out.contains("BROWSER"), "the title still shows:\n{out}");
    assert!(out.contains("README.md"));
}

#[test]
fn tree_markers_can_be_plain_ascii() {
    let cfg = Config {
        glyphs: GlyphSet::Ascii,
        ..Config::default()
    };
    let (_td, mut app) = fixture_with(cfg);
    let out = joined(&mut app);
    assert!(!out.contains('▾'), "no geometric glyphs:\n{out}");
    assert!(out.contains("v "), "an open folder points down:\n{out}");
}

#[test]
fn a_narrow_terminal_still_renders() {
    let (_td, mut app) = fixture();
    select(&mut app, "design.md");
    for (w, h) in [(30u16, 10u16), (28, 6), (120, 40)] {
        let rows = screen(&mut app, w, h);
        assert_eq!(rows.len(), h as usize);
        assert!(rows.iter().all(|r| r.chars().count() == w as usize));
    }
}
#[test]
fn the_chrome_names_no_colors_at_all() {
    let (_td, mut app) = fixture();
    select(&mut app, "design.md");
    let mut t = Terminal::new(TestBackend::new(90, 24)).unwrap();
    t.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let buf = t.backend().buffer().clone();

    // The tree pane holds only chrome: no syntax highlighting to excuse
    // a color. Everything in it should inherit the terminal's palette, but
    // for the green outline of the part the keyboard is in, which is a
    // color because it is a meaning.
    for y in 0..buf.area.height {
        for x in 0..28 {
            let Some(cell) = buf.cell((x, y)) else {
                continue;
            };
            let outline =
                cell.fg == Color::Green && !cell.symbol().chars().any(char::is_alphanumeric);
            let allowed = outline
                || matches!(
                    cell.fg,
                    Color::Reset | Color::White | Color::DarkGray | Color::Gray | Color::Black
                );
            assert!(
                allowed,
                "chrome at {x},{y} uses {:?}; the design brief is white and black",
                cell.fg
            );
        }
    }
}

#[test]
fn no_emoji_or_pictorial_icons_are_drawn() {
    let (_td, mut app) = fixture();
    select(&mut app, "design.md");
    app.on_key(k(KeyCode::Enter));
    app.on_key(k(KeyCode::Enter));
    type_str(&mut app, "x");
    let out = joined(&mut app);
    for bad in ['●', '☐', '☑', '🖼', '📁', '📄'] {
        assert!(!out.contains(bad), "found {bad:?} in:\n{out}");
    }
    assert!(
        out.contains(" *"),
        "unsaved work is marked with an asterisk"
    );
}
