//! What the right pane decides to be, and what it draws.
//!
//! Every kind of thing the cursor can land on: prose that wraps, markdown that
//! renders, code as it is written, a picture that gets described, a folder that
//! gets counted, a binary that says so. The line numbers they all have are in
//! [`super::numbers`].

use super::*;

#[test]
fn file_kinds_are_classified_by_extension_then_by_name() {
    let prose: Vec<String> = ["md", "txt", "rst"].iter().map(|s| s.to_string()).collect();
    let k = |p: &str| text_kind(Path::new(p), &prose);
    assert_eq!(k("a.md"), TextKind::Markdown);
    assert_eq!(k("a.MD"), TextKind::Markdown, "case does not matter");
    assert_eq!(k("a.txt"), TextKind::Prose);
    assert_eq!(k("a.rst"), TextKind::Prose);
    assert_eq!(k("a.py"), TextKind::Code);
    assert_eq!(k("a.csv"), TextKind::Code);
    // Extensionless files are code unless they are prose by convention.
    assert_eq!(k("LICENSE"), TextKind::Prose);
    assert_eq!(k("COPYING"), TextKind::Prose);
    assert_eq!(k("Makefile"), TextKind::Code);
    assert_eq!(k("script"), TextKind::Code);
}

#[test]
fn a_text_file_opens_wrapped_and_readable_not_in_the_editor() {
    let (td, mut app) = fixture();
    let long = "a long line of prose that will certainly need to wrap because it keeps going";
    fs::write(td.path().join("notes.txt"), format!("{long}\n")).unwrap();
    command(&mut app, "reload");
    select(&mut app, "notes.txt");

    let out = joined(&mut app);
    assert!(out.contains("VIEW"), "prose reads first:\n{out}");
    for line in screen(&mut app, 90, 24) {
        assert!(line.chars().count() == 90);
    }
    // Wrapped, not clipped: the last word of the line still made it.
    assert!(
        out.contains("keeps going"),
        "the tail of the line was lost:\n{out}"
    );
}

#[test]
fn plain_text_opens_straight_into_the_editor() {
    let (td, mut app) = fixture();
    fs::write(td.path().join("notes.txt"), "first line\n").unwrap();
    command(&mut app, "reload");
    select(&mut app, "notes.txt");
    app.on_key(k(KeyCode::Enter));
    assert_eq!(app.focus, Focus::Editor, "no reading step in the way");
    type_str(&mut app, "X");
    assert!(app.active_buffer().unwrap().lines()[0].starts_with('X'));
    app.on_key(ctrl('s'));
    assert_eq!(
        fs::read_to_string(td.path().join("notes.txt")).unwrap(),
        "Xfirst line\n"
    );
}

#[test]
fn right_on_a_file_stays_in_the_browser_and_enter_opens_it() {
    let (_td, mut app) = fixture();
    select(&mut app, "design.md");
    app.on_key(k(KeyCode::Right));
    assert!(
        app.focus == Focus::Tree && app.entered,
        "an arrow moves inside the browser, never out of it"
    );
    assert_eq!(
        app.status, "",
        "and how to open it is not said: it is a hint"
    );
    app.on_key(k(KeyCode::Enter));
    assert!(app.editing(), "Enter opens the file");
    type_str(&mut app, "x");
    assert!(app.active_buffer().unwrap().dirty, "and lands in the text");

    app.on_key(k(KeyCode::Esc));
    assert!(!app.entered, "out of the file, picking");
    assert_eq!(app.focus, Focus::Editor, "with the file's pane picked");
}

#[test]
fn a_bare_left_moves_the_cursor_instead_of_leaving() {
    let (_td, mut app) = fixture();
    select(&mut app, "design.md");
    app.on_key(k(KeyCode::Enter));
    app.on_key(k(KeyCode::Right));
    app.on_key(k(KeyCode::Left));
    assert_eq!(
        app.focus,
        Focus::Editor,
        "an unshifted arrow is cursor movement; it has to be"
    );
    assert_eq!(app.active_buffer().unwrap().cursor_col, 0);
}

#[test]
fn the_keybinds_window_lists_every_action_without_columns_colliding() {
    let (_td, mut app) = fixture();
    settings(&mut app);
    app.on_key(k(KeyCode::Enter));
    // Tall enough for the lot: this is about the columns, not scrolling.
    let out = screen(&mut app, 100, 120).join("\n");
    for action in Action::all() {
        let spec = app.keymap.spec(action);
        assert!(
            out.contains(&format!("{}  ", action.name())),
            "{} is missing from the window:\n{out}",
            action.name()
        );
        assert!(
            spec.is_empty() || out.contains(&format!("{spec}  ")),
            "`{spec}` runs into the description beside it:\n{out}"
        );
    }
}

#[test]
fn a_page_key_moves_a_screen_in_the_editor_and_stops_at_both_ends() {
    let (td, mut app) = fixture();
    let body: String = (0..60).map(|i| format!("line {i}\n")).collect();
    fs::write(td.path().join("notes/sixty.md"), body).unwrap();
    command(&mut app, "reload");
    select(&mut app, "sixty.md");
    app.on_key(k(KeyCode::Enter));
    // Lay it out once, so a screen has a size.
    joined(&mut app);
    let page = app.last_edit_height - 1;
    let line = |app: &App| app.active_buffer().unwrap().cursor_line;

    app.on_key(k(KeyCode::PageDown));
    assert_eq!(line(&app), page);
    // The chord beside it, for the keyboards (every MacBook) with no
    // Page Down to press.
    app.on_key(ctrl('d'));
    assert_eq!(line(&app), 2 * page);
    app.on_key(ctrl('u'));
    assert_eq!(line(&app), page);
    // Both ends clamp rather than running off the buffer.
    for _ in 0..10 {
        app.on_key(k(KeyCode::PageUp));
    }
    assert_eq!(line(&app), 0);
    for _ in 0..10 {
        app.on_key(ctrl('d'));
    }
    assert_eq!(line(&app), 59, "the last line");
}

#[test]
fn a_page_key_moves_a_screen_of_entries_in_the_browser() {
    let (td, mut app) = fixture();
    for i in 0..12 {
        fs::write(td.path().join(format!("f{i:02}.txt")), "x\n").unwrap();
    }
    command(&mut app, "reload");
    app.selected = 0;
    // A short window, so the list is several screens long.
    screen(&mut app, 90, 10);
    let page = app.last_tree_height - 1;

    app.on_key(k(KeyCode::PageDown));
    assert_eq!(app.selected, page);
    app.on_key(ctrl('d'));
    assert_eq!(app.selected, 2 * page);
    app.on_key(ctrl('u'));
    assert_eq!(app.selected, page);
    for _ in 0..5 {
        app.on_key(k(KeyCode::PageUp));
    }
    assert_eq!(app.selected, 0, "it stops at the top");
    for _ in 0..20 {
        app.on_key(ctrl('d'));
    }
    assert_eq!(app.selected, app.rows.len() - 1, "and at the bottom");
}

#[test]
fn home_and_end_jump_to_an_edge_of_the_text() {
    let (td, mut app) = fixture();
    fs::write(
        td.path().join("notes/edges.md"),
        "first line here\nsecond\nthird\nlast line\n",
    )
    .unwrap();
    command(&mut app, "reload");
    select(&mut app, "edges.md");
    app.on_key(k(KeyCode::Enter));
    app.on_key(k(KeyCode::Down));

    app.on_key(k(KeyCode::End));
    let ed = app.active_buffer().unwrap();
    assert_eq!((ed.cursor_line, ed.cursor_col), (1, 6), "end of the line");
    app.on_key(k(KeyCode::Home));
    let ed = app.active_buffer().unwrap();
    assert_eq!((ed.cursor_line, ed.cursor_col), (1, 0), "start of it");

    app.on_key(ctrl_key(KeyCode::End));
    assert_eq!(app.active_buffer().unwrap().cursor_line, 3, "last line");
    app.on_key(ctrl_key(KeyCode::Home));
    assert_eq!(app.active_buffer().unwrap().cursor_line, 0, "first line");
    assert_eq!(app.focus, Focus::Editor, "none of that leaves the file");
}

#[test]
fn a_code_file_still_opens_straight_into_the_editor() {
    let (_td, mut app) = fixture();
    select(&mut app, "main.py");
    app.on_key(k(KeyCode::Enter));
    assert_eq!(app.focus, Focus::Editor, "code is for typing into");
    assert!(
        joined(&mut app).contains(" 1 "),
        "and keeps its line numbers"
    );
}

#[test]
fn prose_extensions_are_configurable() {
    let (td, mut app) = fixture();
    let long = format!("x,y{} the end\n", ", and more".repeat(20));
    fs::write(td.path().join("a.csv"), long).unwrap();
    command(&mut app, "reload");
    select(&mut app, "a.csv");
    // Told apart by a long line: prose is wrapped, code goes on past the edge.
    assert!(
        !joined(&mut app).contains("the end"),
        "csv is code by default"
    );

    command(&mut app, "set prose_extensions md txt csv");
    command(&mut app, "reload");
    select(&mut app, "a.csv");
    assert!(
        joined(&mut app).contains("the end"),
        "now it reads as prose"
    );
}

#[test]
fn hovering_a_markdown_file_shows_it_rendered_not_raw() {
    let (_td, mut app) = fixture();
    select(&mut app, "design.md");
    let out = joined(&mut app);
    assert!(out.contains("Design Notes"), "{out}");
    assert!(
        !out.contains("# Design Notes"),
        "the '#' is consumed:\n{out}"
    );
    assert!(out.contains("• one"), "list is rendered as bullets:\n{out}");
    assert!(out.contains("VIEW"));
}

#[test]
fn hovering_a_code_file_shows_source_with_line_numbers() {
    let (_td, mut app) = fixture();
    select(&mut app, "main.py");
    let out = joined(&mut app);
    assert!(out.contains("import utils"), "{out}");
    assert!(out.contains(" 1 "), "line numbers are shown:\n{out}");
}

#[test]
fn hovering_a_picture_describes_it_rather_than_drawing_it() {
    let (_td, mut app) = fixture();
    select(&mut app, "logo.png");
    assert!(matches!(app.preview, Preview::Media { .. }));
    let out = joined(&mut app);
    assert!(out.contains("logo.png"), "{out}");
    assert!(
        out.contains("PNG image"),
        "the pane says what it is:\n{out}"
    );
    assert!(
        !out.contains('\u{2580}'),
        "nothing is drawn into the terminal:\n{out}"
    );
}

#[test]
fn a_real_picture_reports_its_resolution_and_its_size() {
    let (td, mut app) = fixture();
    // A PNG header and nothing else: tiny reads the size out of the header
    // and never decodes the pixels, so there are none to write.
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend_from_slice(&13u32.to_be_bytes());
    png.extend_from_slice(b"IHDR");
    png.extend_from_slice(&320u32.to_be_bytes());
    png.extend_from_slice(&240u32.to_be_bytes());
    png.extend_from_slice(&[8, 6, 0, 0, 0]);
    fs::write(td.path().join("real.png"), png).unwrap();
    command(&mut app, "reload");
    select(&mut app, "real.png");
    let out = joined(&mut app);
    assert!(
        out.contains("320 \u{d7} 240"),
        "the resolution shows:\n{out}"
    );
    assert!(
        out.contains("KiB") || out.contains(" B"),
        "and a size:\n{out}"
    );
    assert!(out.contains("Enter opens it"), "and the way out:\n{out}");
}

#[test]
fn a_picture_that_will_not_open_still_previews() {
    // The fixture's png is deliberately corrupt. It has no resolution to
    // report, so the pane says why instead of showing an empty field.
    let (_td, mut app) = fixture();
    select(&mut app, "logo.png");
    let Preview::Media { info, .. } = &app.preview else {
        panic!("expected a media preview");
    };
    assert_eq!(info.dimensions, None);
    assert!(info.note.is_some(), "a reason is given");
    let out = joined(&mut app);
    assert!(
        out.contains("logo.png"),
        "and the name is still there:\n{out}"
    );
}

#[test]
fn opening_a_picture_leaves_the_keyboard_on_the_tree() {
    // Enter hands the file to the desktop; there is nothing in the pane to
    // type into, so the cursor stays where it can still be moved.
    let (_td, mut app) = fixture();
    select(&mut app, "logo.png");
    crate::files::media::opened::take();
    app.on_key(k(KeyCode::Enter));
    assert_eq!(app.focus, Focus::Tree);
    let opened = crate::files::media::opened::take();
    assert!(
        opened.len() == 1 && opened[0].ends_with("logo.png"),
        "{opened:?}"
    );
}

#[test]
fn enter_on_a_pdf_opens_it_in_the_desktops_own_viewer() {
    let (td, mut app) = fixture();
    fs::write(td.path().join("paper.pdf"), b"%PDF-1.7\n%binary\0\n").unwrap();
    command(&mut app, "reload");
    select(&mut app, "paper.pdf");
    let out = joined(&mut app);
    assert!(
        out.contains("PDF document"),
        "described, not binary:\n{out}"
    );
    assert!(
        out.contains("PDF viewer"),
        "and says what Enter does:\n{out}"
    );

    crate::files::media::opened::take();
    app.on_key(k(KeyCode::Enter));
    let opened = crate::files::media::opened::take();
    assert!(
        opened.len() == 1 && opened[0].ends_with("paper.pdf"),
        "handed to the desktop: {opened:?}"
    );
    assert_eq!(app.focus, Focus::Tree, "and the keyboard stays here");
    assert!(app.status.contains("outside tiny"), "{}", app.status);
}

#[test]
fn a_sound_opens_in_the_desktops_player_too() {
    let (td, mut app) = fixture();
    fs::write(td.path().join("song.mp3"), b"ID3\0\0\0").unwrap();
    command(&mut app, "reload");
    select(&mut app, "song.mp3");
    assert!(joined(&mut app).contains("MP3 audio"));
    crate::files::media::opened::take();
    app.on_key(k(KeyCode::Enter));
    assert_eq!(crate::files::media::opened::take().len(), 1);
}

#[test]
fn hovering_a_folder_summarizes_it() {
    let (_td, mut app) = fixture();
    select(&mut app, "notes");
    assert!(joined(&mut app).contains("1 entry"));
}

/// A markdown file with `sections` headings in it, which is roughly six source
/// lines each.
fn long_note(dir: &Path, name: &str, sections: usize) -> usize {
    let mut doc = String::new();
    for i in 0..sections {
        doc.push_str(&format!(
            "## Section {i}\n\nSome prose in section {i}.\n\n- a bullet\n\n"
        ));
    }
    fs::write(dir.join(name), &doc).unwrap();
    doc.lines().count()
}

#[test]
fn a_short_note_previews_formatted() {
    let (td, mut app) = fixture();
    long_note(td.path(), "short.md", 10);
    command(&mut app, "reload");
    select(&mut app, "short.md");
    let out = joined(&mut app);
    assert!(out.contains("Section 0"), "{out}");
    assert!(
        !out.contains("## Section 0"),
        "the hashes are formatting, not text:\n{out}"
    );
}

#[test]
fn a_note_too_long_to_format_previews_as_its_own_source() {
    // Formatting is linear in the length of the file and redone every frame,
    // so past the ceiling the pane shows the file as it is, which is also
    // exactly what pressing Enter would show.
    let (td, mut app) = fixture();
    let lines = long_note(td.path(), "huge.md", 900);
    assert!(
        lines > 4000,
        "the fixture has to clear the ceiling: {lines}"
    );
    command(&mut app, "reload");
    select(&mut app, "huge.md");
    let out = joined(&mut app);
    assert!(
        out.contains("## Section 0"),
        "the source is shown as written:\n{out}"
    );
}

#[test]
fn a_note_too_long_to_format_still_scrolls_to_the_end() {
    // The cheap path only builds the rows on screen, so the length it reports
    // has to be right without producing any of them.
    let (td, mut app) = fixture();
    long_note(td.path(), "huge.md", 900);
    command(&mut app, "reload");
    select(&mut app, "huge.md");
    joined(&mut app); // so the wheel knows where the panes are
    // The wheel is what scrolls a preview the keyboard has not reached, and
    // the far right of the window is over it rather than over the tree.
    for _ in 0..app.preview_len {
        app.on_scroll(true, 88, 5);
    }
    let out = joined(&mut app);
    assert!(
        out.contains("Section 899"),
        "the last section is reachable:\n{out}"
    );
}

#[test]
fn the_status_line_says_how_big_the_file_under_the_cursor_is() {
    let (td, mut app) = fixture();
    let bytes = fs::metadata(td.path().join("README.md")).unwrap().len();
    select(&mut app, "README.md");

    let out = joined(&mut app);
    assert!(
        out.contains(&format!("{bytes} B")),
        "the size of the file is on the status line:\n{out}"
    );
    assert!(
        !out.contains(&format!("{}/{}", app.selected + 1, app.rows.len())),
        "and the row count it replaced is not:\n{out}"
    );
}

#[test]
fn a_folder_is_measured_by_everything_inside_it() {
    let (td, mut app) = fixture();
    fs::create_dir(td.path().join("blobs")).unwrap();
    fs::write(td.path().join("blobs/one.bin"), vec![0u8; 4096]).unwrap();
    command(&mut app, "reload");
    select(&mut app, "blobs");

    let out = joined(&mut app);
    assert!(
        out.contains("4.00 KiB"),
        "a folder reads as the sum of what is under it:\n{out}"
    );
}

#[test]
fn editing_shows_the_place_in_the_file_and_the_size_of_it() {
    let (td, mut app) = fixture();
    let bytes = fs::metadata(td.path().join("README.md")).unwrap().len();
    select(&mut app, "README.md");
    app.focus_editor();

    let out = joined(&mut app);
    assert!(out.contains("1:1"), "where the cursor is:\n{out}");
    assert!(
        out.contains(&format!("{bytes} B")),
        "and how big it is:\n{out}"
    );
}

#[test]
fn saving_a_file_moves_the_size_with_it() {
    let (_td, mut app) = fixture();
    select(&mut app, "README.md");
    let before = app.cursor_size.unwrap().bytes;
    app.focus_editor();
    type_str(&mut app, "more text");
    app.save_active();

    assert_eq!(
        app.cursor_size.unwrap().bytes,
        before + 9,
        "the file is nine characters longer than it was"
    );
}

// ---- tabs ------------------------------------------------------------------
//
// A tab is zero columns wide to `unicode-width` and draws as a cell holding
// nothing, so anything that reaches the screen with a tab still in it loses
// it. These are the two shapes that costs the most: indentation, and a gap
// between words.

#[test]
fn a_tab_indented_file_keeps_its_shape() {
    let (td, mut app) = fixture();
    fs::write(
        td.path().join("Makefile"),
        "all:\n\techo hello\n\techo world\n",
    )
    .unwrap();
    command(&mut app, "reload");
    select(&mut app, "Makefile");

    let out = joined(&mut app);
    assert!(
        out.contains("    echo hello"),
        "the tab reached its stop:\n{out}"
    );
    assert!(
        !out.contains(" echo hello") || out.contains("    echo hello"),
        "and did not collapse to nothing:\n{out}"
    );
}

#[test]
fn a_tab_between_words_is_a_gap_not_a_join() {
    let (td, mut app) = fixture();
    fs::write(td.path().join("note.md"), "alpha\tbravo\n").unwrap();
    command(&mut app, "reload");
    select(&mut app, "note.md");

    let out = joined(&mut app);
    assert!(out.contains("alpha   bravo"), "to the next stop:\n{out}");
    assert!(!out.contains("alphabravo"), "never joined:\n{out}");
}

/// A pipe, a socket or a device looks like a file to a program that asks no
/// further, and reading one is waiting for somebody to write to it.
#[cfg(unix)]
#[test]
fn a_pipe_in_the_project_is_named_and_never_waited_for() {
    let (done, waiting) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        among_pipes();
        done.send(())
    });
    let ended = waiting.recv_timeout(std::time::Duration::from_secs(120));
    assert_eq!(
        ended,
        Ok(()),
        "it waits at a pipe, or failed as it says above"
    );
}

#[cfg(unix)]
fn among_pipes() {
    let (td, mut app) = fixture();
    fs::create_dir(td.path().join("run")).unwrap();
    let pipe = |name: &str| {
        let made = std::process::Command::new("mkfifo")
            .arg(td.path().join(name))
            .status();
        made.is_ok_and(|done| done.success())
    };
    if !pipe("run/events") || !pipe("picture.png") {
        eprintln!("no pipes here, so this was not tested");
        return;
    }
    command(&mut app, "reload");
    for name in ["events", "picture.png"] {
        select(&mut app, name);
        let out = joined(&mut app);
        assert!(out.contains("named pipe"), "{name}:\n{out}");
        assert!(!out.contains("named pipe, 0"), "it has no size:\n{out}");
        app.on_key(k(KeyCode::Enter));
        assert_eq!(app.status, "named pipe, not editable");
    }

    // Found by its name, and passed over when it comes to what is in the files.
    type_search(&mut app, "widget");
    assert!(joined(&mut app).contains("hello widget"));
    app.on_key(k(KeyCode::Esc));
    type_search(&mut app, "events");
    assert!(joined(&mut app).contains("run/events"));
    app.on_key(k(KeyCode::Esc));

    command(&mut app, "copy run to walk");
    assert_eq!(app.status, "copied run to walk, one special file left out");
    assert!(td.path().join("walk").is_dir());
    command(&mut app, "copy picture.png to other.png");
    assert_eq!(
        app.status,
        "cannot copy picture.png to other.png: it is a named pipe"
    );
    assert!(!td.path().join("other.png").exists());

    // One that takes the place of a file that is open does not take what was
    // typed, either.
    select(&mut app, "main.py");
    app.on_key(k(KeyCode::Enter));
    type_str(&mut app, "x");
    fs::remove_file(td.path().join("src/main.py")).unwrap();
    assert!(pipe("src/main.py"));
    app.on_key(ctrl('s'));
    assert_eq!(app.status, "save failed: it is a named pipe now");
    assert!(app.active_buffer().unwrap().dirty);
}
