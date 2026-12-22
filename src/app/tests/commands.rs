//! The `*command` half of the bar, and quitting.
//!
//! One test per command, plus the argument splitting they all share, plus what
//! happens when you try to leave with unsaved work. The screenshot harness
//! lives at the end; it is `#[ignore]`d and exists to render a real frame
//! into the terminal for a human to look at.

use super::*;

#[test]
fn set_changes_a_setting_and_it_takes_effect() {
    let (_td, mut app) = fixture();
    assert_eq!(app.config.tab_width, 4);
    command(&mut app, "set tab_width 2");
    assert_eq!(app.config.tab_width, 2);

    select(&mut app, "main.py");
    app.on_key(k(KeyCode::Enter));
    app.on_key(k(KeyCode::Tab));
    assert!(
        app.active_buffer().unwrap().lines()[0].starts_with("  import"),
        "the new tab width is what the editor actually inserts"
    );
}

#[test]
fn set_with_no_value_reports_the_current_one() {
    let (_td, mut app) = fixture();
    command(&mut app, "set browser_side");
    assert_eq!(app.status, "browser_side = left");
}

#[test]
fn set_can_repaint_the_theme_without_a_restart() {
    let (_td, mut app) = fixture();
    command(&mut app, "set theme.heading cyan bold");
    assert_eq!(app.config.theme.heading, "cyan bold");
    assert_eq!(app.palette.heading.fg, Some(Color::Cyan));
}

#[test]
fn set_rejects_nonsense_without_changing_anything() {
    let (_td, mut app) = fixture();
    command(&mut app, "set tab_width banana");
    assert_eq!(app.config.tab_width, 4);
    assert!(app.status.contains("number"), "{}", app.status);

    command(&mut app, "set no_such_setting 1");
    assert!(app.status.contains("unknown setting"), "{}", app.status);
}

#[test]
fn an_unknown_command_says_so() {
    let (_td, mut app) = fixture();
    command(&mut app, "frobnicate");
    assert!(app.status.contains("not a command"), "{}", app.status);
}

#[test]
fn replace_asks_first_then_rewrites_the_whole_project() {
    let (td, mut app) = fixture();
    fs::write(td.path().join("notes/more.md"), "widget widget\n").unwrap();
    command(&mut app, "reload");

    command(&mut app, "replace widget gadget");
    assert!(matches!(app.mode, Mode::Confirm(_)), "it asks first");
    let out = joined(&mut app);
    assert!(
        out.contains("3 occurrences"),
        "counts them up front:\n{out}"
    );
    assert!(out.contains("2 files"), "{out}");

    app.on_key(ch('n'));
    assert!(
        fs::read_to_string(td.path().join("README.md"))
            .unwrap()
            .contains("widget"),
        "answering no changes nothing"
    );

    command(&mut app, "replace widget gadget");
    app.on_key(ch('y'));
    assert!(
        fs::read_to_string(td.path().join("README.md"))
            .unwrap()
            .contains("gadget"),
        "answering yes rewrites it"
    );
    assert_eq!(
        fs::read_to_string(td.path().join("notes/more.md")).unwrap(),
        "gadget gadget\n"
    );
    assert!(app.status.contains("replaced 3"), "{}", app.status);
}

#[test]
fn replace_needs_both_halves_and_reports_a_miss() {
    let (_td, mut app) = fixture();
    command(&mut app, "replace onlyone");
    assert!(
        app.status.contains("replace hi with hello"),
        "{}",
        app.status
    );
    command(&mut app, "replace absent-word x");
    assert!(app.status.contains("not in this project"), "{}", app.status);
}

#[test]
fn replace_takes_quoted_strings_with_spaces_in_them() {
    let (td, mut app) = fixture();
    command(&mut app, "replace \"hello widget\" \"goodbye gadget\"");
    app.on_key(ch('y'));
    assert!(
        fs::read_to_string(td.path().join("README.md"))
            .unwrap()
            .contains("goodbye gadget"),
        "quoted arguments keep their spaces"
    );
}
/// Leave one unsaved character in `main.py` and put the keyboard back where a
/// quit would be typed from.
fn with_unsaved_work(app: &mut App) {
    select(app, "main.py");
    app.on_key(k(KeyCode::Enter));
    type_str(app, "x");
    app.on_key(k(KeyCode::Esc));
}

#[test]
fn quitting_with_unsaved_work_offers_to_save_it() {
    let (td, mut app) = fixture();
    with_unsaved_work(&mut app);

    app.on_key(ctrl('q'));
    assert!(!app.should_quit);
    let asked = joined(&mut app);
    assert!(asked.contains("Save changes to main.py"), "in {asked}");
    assert!(asked.contains("(y/n, Esc cancels)"), "all three answers");

    app.on_key(k(KeyCode::Esc));
    assert!(!app.should_quit, "Esc takes the whole quit back");

    app.on_key(ctrl('q'));
    app.on_key(ch('y'));
    assert!(app.should_quit, "y saves and goes");
    assert!(
        fs::read_to_string(td.path().join("src/main.py"))
            .unwrap()
            .starts_with('x'),
        "and what it saved is what was typed"
    );
}

#[test]
fn answering_no_to_saving_quits_without_writing() {
    let (td, mut app) = fixture();
    with_unsaved_work(&mut app);

    app.on_key(ctrl('q'));
    app.on_key(ch('n'));
    assert!(
        app.should_quit,
        "n is an answer to the question, not a cancel"
    );
    assert!(
        !fs::read_to_string(td.path().join("src/main.py"))
            .unwrap()
            .starts_with('x'),
        "the file on disk is untouched"
    );
}

#[test]
fn saving_and_quitting_need_no_key_a_terminal_might_keep() {
    let (td, mut app) = fixture();
    command(&mut app, "save");
    assert_eq!(app.status, "nothing to save");
    with_unsaved_work(&mut app);
    command(&mut app, "quit");
    assert!(!app.should_quit, "the same question Ctrl+Q asks");
    assert!(matches!(app.mode, Mode::Confirm(_)));
    app.on_key(k(KeyCode::Esc));
    command(&mut app, "save");
    assert_eq!(app.status, "saved main.py");
    assert!(
        fs::read_to_string(td.path().join("src/main.py"))
            .unwrap()
            .starts_with('x')
    );
    command(&mut app, "quit");
    assert!(app.should_quit);
}

#[test]
fn a_save_that_fails_on_the_way_out_keeps_tiny_open() {
    let (td, mut app) = fixture();
    with_unsaved_work(&mut app);
    // A file nobody can write to, which is the case where quitting anyway
    // would throw the work away without ever having saved it. Not one that is
    // only marked so, which is nothing to root: its place has been taken.
    let file = td.path().join("src/main.py");
    fs::remove_file(&file).unwrap();
    fs::create_dir(&file).unwrap();

    app.on_key(ctrl('q'));
    app.on_key(ch('y'));

    let after = joined(&mut app);

    assert!(!app.should_quit, "still open, in {after}");
    assert!(
        after.contains("failed"),
        "and it says the save did not work"
    );
}

#[test]
fn help_opens_and_any_key_closes_it() {
    let (_td, mut app) = fixture();
    app.on_key(ch('?'));
    // Tall enough for the whole thing; the short-terminal case scrolls,
    // and has a test of its own.
    let out = screen(&mut app, 90, 70).join("\n");
    assert!(out.contains(" Help "), "{out}");
    assert!(out.contains("search"), "{out}");
    assert!(out.contains("ctrl+g"), "git's key:\n{out}");
    // A key of its own, not the start of `ctrl+left`.
    let keys: Vec<&str> = out
        .split(|c: char| !(c.is_alphanumeric() || c == '+'))
        .collect();
    assert!(
        !keys.contains(&"ctrl+l"),
        "the map is gone, and its key:\n{out}"
    );
    app.on_key(ch('x'));
    assert!(matches!(app.mode, Mode::Normal));
}

#[test]
fn help_is_short_words_and_each_key_once() {
    // What the window is for: a glance. No label is a sentence, and a key
    // that two panes share is still one row.
    let (_td, mut app) = fixture();
    app.on_key(ch('?'));
    let out = screen(&mut app, 70, 90).join("\n");
    let rows: Vec<&str> = out.lines().filter(|l| l.contains('│')).collect();
    for row in &rows {
        let text = row.trim_matches(|c: char| c == '│' || c.is_whitespace());
        assert!(
            !text.contains(" \u{2014} "),
            "a sentence crept back in: {text}"
        );
    }
    let enters = rows.iter().filter(|r| r.contains("enter ")).count();
    assert_eq!(enters, 1, "Enter is listed once:\n{out}");
}

#[test]
fn help_lists_the_commands_as_well_as_the_keys() {
    let (_td, mut app) = fixture();
    app.on_key(ch('?'));
    let out = screen(&mut app, 90, 70).join("\n");
    assert!(
        out.contains("*copy temp.txt to notes"),
        "commands are in it:\n{out}"
    );
    assert!(out.contains("*goto line 42"), "{out}");
    assert!(out.contains("*replace hi with hello"), "{out}");
    assert!(
        // Keys read as they would be written in the config, which is what
        // the keybinds window shows too.
        out.contains("ctrl+s"),
        "and the keys are still there:\n{out}"
    );
}

#[test]
fn a_key_two_actions_share_is_listed_once() {
    // `Home` and `End` are the ends of a list in the browser and the ends of a
    // line in the editor. The row that merges those four actions has to say so
    // once, not `home end home end`.
    let (_td, mut app) = fixture();
    app.on_key(ch('?'));
    let out = screen(&mut app, 100, 70).join("\n");
    let row = out
        .lines()
        .find(|l| l.contains("ends"))
        .unwrap_or_else(|| panic!("no ends row in:\n{out}"));
    assert!(row.contains("home end"), "{row}");
    assert!(!row.contains("home end home"), "said twice: {row}");
}

#[test]
fn the_help_window_shows_a_rebinding_not_the_shipped_key() {
    let (_td, mut app) = fixture();
    keybinds_on(&mut app, Action::Down);
    app.on_key(k(KeyCode::Enter));
    app.on_key(ch('z'));
    app.on_key(k(KeyCode::Esc));
    app.on_key(k(KeyCode::Esc));

    app.on_key(ch('?'));
    let out = screen(&mut app, 90, 70).join("\n");
    let row = out
        .lines()
        .find(|l| l.contains("move"))
        .unwrap_or_else(|| panic!("{out}"));
    assert!(row.contains('z'), "the help follows the keyboard:\n{row}");
    assert!(
        !row.contains("down k"),
        "and not the key that used to do it:\n{row}"
    );
}

#[test]
fn an_unbound_action_leaves_the_help_row_empty_rather_than_lying() {
    let (_td, mut app) = fixture();
    // Ctrl+S is taken off `save` by giving it to another action in the same
    // context: `save` is what the help row for saving reads.
    keybinds_on(&mut app, Action::NewWindow);
    app.on_key(k(KeyCode::Enter));
    app.on_key(ctrl('s'));
    app.on_key(k(KeyCode::Esc));
    app.on_key(k(KeyCode::Esc));

    app.on_key(ch('?'));
    let out = screen(&mut app, 90, 70).join("\n");
    let row = out
        .lines()
        .find(|l| l.contains("save") && !l.contains("new window"))
        .unwrap_or_else(|| panic!("{out}"));
    assert!(
        !row.contains("ctrl+s"),
        "nothing reaches it, so nothing is offered:\n{row}"
    );
}

#[test]
fn a_wide_window_puts_keys_and_commands_side_by_side() {
    let (_td, mut app) = fixture();
    app.on_key(ch('?'));
    let rows = screen(&mut app, 130, 46);
    // Whichever line of the other half happens to line up with it: the
    // point is that a key and a way of searching share a row.
    assert!(
        rows.iter()
            .any(|r| r.contains("ends") && r.contains("a pattern")),
        "two columns on one row:\n{}",
        rows.join("\n")
    );
}

#[test]
fn a_narrow_window_stacks_them_into_one_column() {
    let (_td, mut app) = fixture();
    app.on_key(ch('?'));
    let rows = screen(&mut app, 50, 90);
    let out = rows.join("\n");
    assert!(
        !rows.iter().any(|r| r.contains("ends") && r.contains('*')),
        "no room for two:\n{out}"
    );
    assert!(out.contains("ends"), "{out}");
    assert!(
        out.contains("*copy temp.txt to notes"),
        "both are still listed:\n{out}"
    );
}

#[test]
fn help_scrolls_on_a_terminal_too_short_for_it() {
    let (_td, mut app) = fixture();
    app.on_key(ch('?'));
    let top = screen(&mut app, 80, 16).join("\n");
    assert!(top.contains("MOVE"), "starts at the top:\n{top}");

    for _ in 0..12 {
        app.on_key(k(KeyCode::Down));
    }
    assert!(
        matches!(app.mode, Mode::Help(_)),
        "arrows scroll, not close"
    );
    let lower = screen(&mut app, 80, 16).join("\n");
    assert_ne!(top, lower, "the view moved");

    // The point of scrolling: the end of the list is reachable at all.
    app.on_key(k(KeyCode::End));
    let bottom = screen(&mut app, 80, 16).join("\n");
    assert!(
        bottom.contains("*update"),
        "the last entry is reachable:\n{bottom}"
    );
    assert!(
        !bottom.contains("MOVE"),
        "and the top has scrolled off:\n{bottom}"
    );

    // Anything that is not a scroll key still puts it away.
    app.on_key(ch('z'));
    assert!(matches!(app.mode, Mode::Normal));
}

#[test]
fn dot_toggles_hidden_files() {
    let (td, mut app) = fixture();
    fs::write(td.path().join(".secret"), "x").unwrap();
    command(&mut app, "reload");
    let shown = |app: &App| app.rows.iter().any(|r| r.name == ".secret");
    assert!(shown(&app), "they are shown to begin with");
    app.on_key(ch('.'));
    assert!(!shown(&app), "put away by the key");
    app.on_key(ch('.'));
    assert!(shown(&app), "and back");
}

#[test]
fn every_dotfile_is_a_row_but_what_version_control_keeps() {
    let td = tempfile::tempdir().unwrap();
    build(td.path());
    for dir in [".claude", ".github", ".git"] {
        fs::create_dir(td.path().join(dir)).unwrap();
    }
    for file in [".gitignore", ".env", ".DS_Store"] {
        fs::write(td.path().join(file), "x").unwrap();
    }
    let app = App::new(target(td.path(), None), Config::default(), None).unwrap();
    let names: Vec<&str> = app.rows.iter().map(|r| r.name.as_str()).collect();
    for name in [".claude", ".github", ".gitignore", ".env"] {
        assert!(names.contains(&name), "{name} is there: {names:?}");
    }
    for name in [".git", ".DS_Store"] {
        assert!(!names.contains(&name), "{name} is not: {names:?}");
    }
}

#[test]
fn a_file_made_after_the_folder_was_read_is_opened_by_name() {
    let (td, mut app) = fixture();
    fs::write(td.path().join("arrived.txt"), "here\n").unwrap();
    command(&mut app, "open arrived.txt");
    assert_eq!(
        app.preview.path().map(Path::to_path_buf),
        Some(td.path().join("arrived.txt")),
        "{}",
        app.status
    );
    command(&mut app, "open no-such.txt");
    assert!(app.status.contains("no-such.txt"), "{}", app.status);
}

#[test]
fn refresh_keeps_buffers_that_have_unsaved_work() {
    let (_td, mut app) = fixture();
    select(&mut app, "main.py");
    app.on_key(k(KeyCode::Enter));
    type_str(&mut app, "KEEP");
    app.on_key(k(KeyCode::Esc));
    command(&mut app, "reload");
    select(&mut app, "main.py");
    assert!(app.active_buffer().unwrap().lines()[0].starts_with("KEEP"));
}

#[test]
fn safe_join_rejects_paths_outside_the_root() {
    let root = Path::new("/project");
    assert!(safe_join(root, "notes/ok.md", root).is_ok());
    assert!(safe_join(root, "../outside.md", root).is_err());
    assert!(safe_join(root, "a/../../outside.md", root).is_err());
    assert!(safe_join(root, "/etc/passwd", root).is_err());
    assert_eq!(
        safe_join(root, "a/../b.md", root).unwrap(),
        PathBuf::from("/project/b.md")
    );
}

/// The arrow a screenshot sentinel names, for `TINY_SHOT_KEYS`.
fn arrow(c: char) -> Option<KeyCode> {
    match c {
        '↑' => Some(KeyCode::Up),
        '↓' => Some(KeyCode::Down),
        '←' => Some(KeyCode::Left),
        '→' => Some(KeyCode::Right),
        _ => None,
    }
}

/// Not an assertion: a way to look at the panes.
/// `TINY_SHOT=/path cargo test screenshot -- --ignored --nocapture`
///
/// `TINY_SHOT_KEYS` sentinels: `^x` Ctrl+X, `^→` Ctrl+Right, `^⇧→`
/// Ctrl+Shift+Right, `⇧→` Shift+Right, `~x` Alt+X, `⏎` Enter, `⎋` Esc, `\t`
/// Tab, and the four arrows themselves.
///
/// `TINY_SHOT_UPDATE=0.9.9` pretends a release check found that version, so
/// a shot can be taken of the update question.
///
/// `TINY_SHOT_CELLS=file` also writes every cell, with its colors and
/// modifiers, one per line: what a picture for the README is drawn from.
#[test]
#[ignore]
fn screenshot() {
    let dir = std::env::var("TINY_SHOT").expect("set TINY_SHOT");
    let dir = std::path::Path::new(&dir)
        .canonicalize()
        .expect("TINY_SHOT must name a real directory");
    let dir = dir.to_string_lossy().into_owned();
    let file = std::env::var("TINY_SHOT_FILE").ok();
    let mut app = App::new(target(Path::new(&dir), None), Config::default(), None).unwrap();
    if let Some(f) = file {
        select(&mut app, &f);
    }
    if let Ok(version) = std::env::var("TINY_SHOT_UPDATE") {
        app.update_found = Some(version);
        app.poll_update();
    }
    if let Ok(keys) = std::env::var("TINY_SHOT_KEYS") {
        let mut chars = keys.chars();
        while let Some(c) = chars.next() {
            match c {
                // `^b` sends Ctrl+B, so a shot can be taken of anything a
                // key can reach.
                // `^x` is Ctrl+X, and `^` before an arrow (or before a
                // `⇧` and an arrow) is that chord with the modifiers on it.
                '^' => match chars.next() {
                    Some('⇧') => {
                        if let Some(code) = chars.next().and_then(arrow) {
                            app.on_key(ctrl_shift(code));
                        }
                    }
                    Some(c) if arrow(c).is_some() => {
                        app.on_key(ctrl_key(arrow(c).expect("just checked")))
                    }
                    Some(c) => app.on_key(ctrl(c)),
                    None => {}
                },
                // `~x` is Alt+X, so a shot can be taken of the pane widths.
                '~' => {
                    if let Some(c) = chars.next() {
                        app.on_key(alt(KeyCode::Char(c)));
                    }
                }
                // `!1` is F1, so a shot can be taken of the help window.
                '!' => {
                    if let Some(c) = chars.next().and_then(|c| c.to_digit(10)) {
                        app.on_key(k(KeyCode::F(c as u8)));
                    }
                }
                '\n' | '⏎' => app.on_key(k(KeyCode::Enter)),
                '\t' => app.on_key(k(KeyCode::Tab)),
                '⎋' => app.on_key(k(KeyCode::Esc)),
                // Named as well as literal, because a shell strips a
                // trailing newline out of the variable this arrives in.
                c if arrow(c).is_some() => app.on_key(k(arrow(c).expect("just checked"))),
                '⇧' => {
                    // Anything unrecognized is left alone rather than
                    // quietly becoming an arrow: a shot that sends the
                    // wrong key is worse than one that sends none.
                    if let Some(code) = chars.next().and_then(arrow) {
                        app.on_key(shift(code));
                    }
                }
                _ => app.on_key(ch(c)),
            }
        }
    }
    let w: u16 = std::env::var("TINY_SHOT_W")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(100);
    let h: u16 = std::env::var("TINY_SHOT_H")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(30);
    if let Ok(out) = std::env::var("TINY_SHOT_CELLS") {
        let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
        t.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        let buf = t.backend().buffer().clone();
        let color = |c: Color| match c {
            Color::Rgb(r, g, b) => format!("#{r:02x}{g:02x}{b:02x}"),
            other => format!("{other:?}").replace(' ', ""),
        };
        let mut dump = String::new();
        for y in 0..h {
            for x in 0..w {
                let cell = buf.cell((x, y)).unwrap();
                dump.push_str(&format!(
                    "{x} {y} {} {} {} {}\n",
                    color(cell.fg),
                    color(cell.bg),
                    cell.modifier.bits(),
                    cell.symbol()
                ));
            }
        }
        fs::write(out, dump).unwrap();
    }
    for row in screen(&mut app, w, h) {
        println!("{row}");
    }
}

#[test]
fn a_hidden_file_asked_for_by_name_is_opened() {
    let (td, mut app) = fixture();
    fs::write(td.path().join(".env"), "ONE=1\nTWO=2\nTHREE=3\n").unwrap();
    select(&mut app, "README.md");
    command(&mut app, "open .env");
    assert_eq!(
        app.active_buffer().map(|ed| ed.path.clone()),
        Some(td.path().join(".env")),
        "{}",
        app.status
    );
    assert_eq!(app.focus, Focus::Editor);

    command(&mut app, "line 3 in .env");
    let ed = app.active_buffer().unwrap();
    assert_eq!(
        ed.path,
        td.path().join(".env"),
        "not whatever was open before"
    );
    assert_eq!(ed.cursor_line, 2);
}

#[test]
fn a_command_that_lands_in_a_file_brings_the_main_window_back() {
    let (_td, mut app) = fixture();
    app.on_key(ctrl('g'));
    assert_eq!(app.window, Window::Source);
    command(&mut app, "goto file main.py");
    assert_eq!(app.window, Window::Main, "{}", app.status);
    assert_eq!(
        app.active_buffer()
            .and_then(|ed| ed.path.file_name().map(|n| n.to_owned())),
        Some(std::ffi::OsString::from("main.py"))
    );
}

#[test]
fn naming_a_hidden_file_on_the_command_line_opens_it() {
    let td = tempfile::tempdir().unwrap();
    build(td.path());
    let file = td.path().join(".gitignore");
    fs::write(&file, "target\n").unwrap();
    let app = App::new(
        target(td.path(), Some(file.clone())),
        Config::default(),
        None,
    )
    .unwrap();
    assert_eq!(app.selected_path(), Some(file.as_path()));
    assert_eq!(app.focus, Focus::Editor);
}
