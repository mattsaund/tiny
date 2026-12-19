//! The numbers beside the lines: every kind of file has them, and they look the
//! same in all of them, whether the file is being read or has been gone into.

use super::*;
use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};

/// Everything a note is made of, and text under its heading with no line
/// between.
const NOTE: &str = "\
# A note
written straight under it,
over three lines that all
have to be there

- one
- two


```sh
ls
```

| a | b |
|---|---|
| 1 | 2 |

[1]: https://example.com
";

/// A project with one of each kind of file that is text.
fn one_of_each() -> (tempfile::TempDir, App) {
    let (td, mut app) = fixture();
    let words = "all rights\nto do as you like\n\nare given\n";
    for (name, text) in [
        ("note.md", NOTE),
        ("LICENSE", words),
        ("todo.txt", words),
        ("run.log", words),
        ("tool.py", "import os\n\nprint(os)\n"),
        ("Makefile", "all:\n\techo hi\n"),
    ] {
        fs::write(td.path().join(name), text).unwrap();
    }
    command(&mut app, "reload");
    (td, app)
}

/// What is left of the text on each row of the pane, and what is right of it.
fn rows(app: &mut App) -> (Vec<String>, Vec<String>) {
    let screen = screen(app, 100, 34);
    let pane = app.last_panes.iter().find(|p| p.pinned.is_none()).unwrap();
    let text = pane.text.as_ref().expect("a file of text");
    let (from, to) = (pane.area.x as usize + 1, text.area.x as usize);
    let end = to + text.area.width as usize;
    let cut =
        |row: &String, a: usize, b: usize| -> String { row.chars().skip(a).take(b - a).collect() };
    let shown = &screen[text.area.y as usize..][..text.rows.len()];
    (
        shown.iter().map(|r| cut(r, from, to)).collect(),
        shown
            .iter()
            .map(|r| cut(r, to, end).trim_end().to_string())
            .collect(),
    )
}

#[test]
fn every_kind_of_file_has_the_same_numbers_being_read_or_edited() {
    let (td, mut app) = one_of_each();
    for name in [
        "note.md", "LICENSE", "todo.txt", "run.log", "tool.py", "Makefile",
    ] {
        let lines = fs::read_to_string(td.path().join(name))
            .unwrap()
            .lines()
            .count();
        // Two digits wide, a space after them, and none missing.
        let all: Vec<String> = (1..=lines).map(|n| format!("{n:>2} ")).collect();
        let numbered = |app: &mut App| -> Vec<String> {
            let (left, _) = rows(app);
            left.into_iter().filter(|l| !l.trim().is_empty()).collect()
        };
        select(&mut app, name);
        assert_eq!(numbered(&mut app), all, "{name}, being read");
        app.on_key(k(KeyCode::Enter));
        assert!(app.entered, "{name}");
        assert_eq!(numbered(&mut app), all, "{name}, gone into");
        app.on_key(k(KeyCode::Esc));
        into_browser(&mut app);
    }
}

#[test]
fn going_into_a_note_moves_none_of_it() {
    let (_td, mut app) = one_of_each();
    select(&mut app, "note.md");
    let (left, read) = rows(&mut app);
    app.on_key(k(KeyCode::Enter));
    // Down, to where the cursor is in a line with nothing to unformat.
    for _ in 0..5 {
        app.on_key(k(KeyCode::Down));
    }
    app.on_key(k(KeyCode::Up));
    let (left_in, gone_into) = rows(&mut app);
    assert_eq!(left, left_in);
    assert_eq!(read, gone_into, "formatted the same, a row for a row");
    // And what a page would have left out is there.
    assert!(read.iter().any(|row| row == "[1]: https://example.com"));
}

#[test]
fn a_line_that_goes_on_below_is_numbered_once() {
    let (td, mut app) = fixture();
    let long = "a long line of prose that will certainly need to wrap because it keeps going on";
    for (name, text, numbers) in [
        (
            "long.txt",
            format!("{long}\nthe next\n"),
            &["1", "", "2"][..],
        ),
        (
            "long.md",
            format!("{long}\n\nthe next\n"),
            &["1", "", "2", "3"],
        ),
        // In a paragraph the next line begins beside the rest of the first,
        // and its number is on that row.
        ("flows.md", format!("{long}\nthe next\n"), &["1", "2"]),
    ] {
        fs::write(td.path().join(name), text).unwrap();
        command(&mut app, "reload");
        select(&mut app, name);
        let (left, _) = rows(&mut app);
        let left: Vec<&str> = left.iter().map(|l| l.trim()).collect();
        assert_eq!(left, numbers, "{name}");
    }
}

#[test]
fn with_the_numbers_off_a_note_is_a_page() {
    let (_td, mut app) = one_of_each();
    command(&mut app, "set line_numbers false");
    select(&mut app, "note.md");
    let out = joined(&mut app);
    assert!(
        out.contains("written straight under it, over three lines that all"),
        "its lines run together:\n{out}"
    );
    for gone in ["https://example.com", "│ sh", " 1 "] {
        assert!(!out.contains(gone), "{gone:?} in:\n{out}");
    }
    app.on_key(k(KeyCode::Enter));
    let out = joined(&mut app);
    assert!(
        out.contains("written straight under it, over three lines that all"),
        "gone into as well:\n{out}"
    );
}

#[test]
fn a_click_in_a_file_being_read_goes_to_that_line_and_the_view_stays() {
    let (td, mut app) = fixture();
    let many: String = (1..=90).map(|n| format!("- item {n}\n")).collect();
    for name in ["many.md", "many.txt"] {
        fs::write(td.path().join(name), &many).unwrap();
    }
    command(&mut app, "reload");
    for name in ["many.md", "many.txt"] {
        select(&mut app, name);
        screen(&mut app, 100, 20);
        let at = |app: &mut App, text: &str| -> (u16, u16) {
            let rows = screen(app, 100, 20);
            let y = rows.iter().position(|r| r.contains(text)).expect(text);
            let x = rows[y].find(text).unwrap();
            (rows[y][..x].chars().count() as u16, y as u16)
        };
        let over = at(&mut app, "item 5");
        let mouse = |app: &mut App, kind, (column, row)| {
            app.on_mouse(MouseEvent {
                kind,
                column,
                row,
                modifiers: KeyModifiers::NONE,
            });
        };
        for _ in 0..40 {
            mouse(&mut app, MouseEventKind::ScrollDown, over);
        }
        let spot = at(&mut app, "item 47");
        for kind in [
            MouseEventKind::Down(MouseButton::Left),
            MouseEventKind::Up(MouseButton::Left),
        ] {
            mouse(&mut app, kind, spot);
        }
        assert!(app.entered, "{name}");
        assert_eq!(app.active_buffer().unwrap().cursor_line, 46, "{name}");
        assert_eq!(at(&mut app, "item 47").1, spot.1, "{name}: where it was");
        app.on_key(k(KeyCode::Esc));
        into_browser(&mut app);
    }
}

#[test]
fn a_note_in_a_pane_of_its_own_still_scrolls_by_the_row() {
    let (td, mut app) = fixture();
    let many: String = (1..=90).map(|n| format!("- item {n}\n")).collect();
    fs::write(td.path().join("many.md"), many).unwrap();
    command(&mut app, "reload");
    select(&mut app, "many.md");
    command(&mut app, "split");
    command(&mut app, "open main.py");
    screen(&mut app, 120, 20);
    let pinned = app.last_panes.iter().find(|p| p.pinned.is_some()).unwrap();
    let over = (pinned.area.x + 5, pinned.area.y + 5);
    for _ in 0..3 {
        app.on_mouse(MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: over.0,
            row: over.1,
            modifiers: KeyModifiers::NONE,
        });
    }
    let out = screen(&mut app, 120, 20).join("\n");
    assert!(out.contains(" 4 • item 4"), "{out}");
    assert!(
        !out.contains("item 3\n") && !out.contains(" 3 • item 3 "),
        "{out}"
    );
}
