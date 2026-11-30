//! The status line: what was just done, and nothing else on the left, and the
//! keys that work on the screen you are on in gray beside it.

use super::*;

/// The last row of the screen.
fn line(app: &mut App, w: u16) -> String {
    screen(app, w, 24).pop().expect("a status line")
}

/// The controls on it, and nothing else.
fn controls(app: &mut App) -> String {
    app.status.clear();
    let row = line(app, 160);
    let row = row.trim_start_matches(" REC ");
    // They start one cell in, and the readout at the other end is a gap away.
    let row = row.strip_prefix(' ').unwrap_or(row);
    let end = row.find("  ").unwrap_or(row.len());
    row[..end].to_string()
}

/// A file open and being typed in, holding `text`.
fn typing_in(text: &str) -> (tempfile::TempDir, App) {
    let (td, mut app) = fixture();
    fs::write(td.path().join("lines.txt"), text).unwrap();
    command(&mut app, "reload");
    select(&mut app, "lines.txt");
    app.on_key(k(KeyCode::Enter));
    (td, app)
}

// ---- what is said ------------------------------------------------------------

#[test]
fn nothing_is_said_until_something_is_done() {
    let (_td, mut app) = fixture();
    assert_eq!(app.status, "");
    let row = line(&mut app, 100);
    assert!(
        row.trim_start().starts_with("Enter"),
        "only the controls: {row}"
    );
    assert!(!row.contains("for help"), "{row}");
}

#[test]
fn moving_about_says_nothing() {
    let (_td, mut app) = fixture();
    // Every one of these used to say where you were, or how to get out.
    let quiet = |app: &App, what: &str| assert_eq!(app.status, "", "{what}");
    select(&mut app, "design.md");
    app.on_key(k(KeyCode::Right));
    quiet(&app, "an arrow on a file");
    app.on_key(k(KeyCode::Enter));
    quiet(&app, "a file gone into");
    app.on_key(k(KeyCode::Esc));
    quiet(&app, "out of it");
    app.on_key(k(KeyCode::Left));
    quiet(&app, "the outline on the browser");
    app.on_key(k(KeyCode::Enter));
    quiet(&app, "the browser gone into");
    open_map(&mut app);
    quiet(&app, "the map");
    app.on_key(k(KeyCode::Esc));
    quiet(&app, "the map left");
    settings(&mut app);
    quiet(&app, "the settings");
    app.on_key(k(KeyCode::Esc));
    quiet(&app, "the settings put away");
    app.on_key(ctrl('f'));
    quiet(&app, "the search bar");
    app.on_key(ch('*'));
    quiet(&app, "a command begun");
    app.on_key(k(KeyCode::Esc));
    quiet(&app, "the bar put away");
    app.on_key(ctrl('w'));
    app.status.clear();
    app.on_key(ctrl('w'));
    quiet(&app, "another pane");
}

#[test]
fn a_word_of_tips_is_in_none_of_the_results() {
    let (_td, mut app) = typing_in("one\ntwo\n");
    app.on_key(ctrl('c'));
    assert_eq!(app.status, "copied 1 line");
    app.on_key(ctrl('v'));
    assert_eq!(app.status, "pasted 1 line");
    app.on_key(ctrl('s'));
    assert_eq!(app.status, "saved lines.txt");
}

#[test]
fn deleting_a_line_says_which_and_several_how_many() {
    let (_td, mut app) = typing_in("one\ntwo\nthree\nfour\n");
    app.on_key(k(KeyCode::Down));
    app.on_key(ctrl('k'));
    assert_eq!(app.status, "deleted line 2");
    app.on_key(ctrl('k'));
    assert_eq!(app.status, "deleted line 2", "the one that moved up there");

    // A selection over two, which ends before the third begins.
    let (_td, mut app) = typing_in("one\ntwo\nthree\n");
    app.on_key(shift(KeyCode::Down));
    app.on_key(shift(KeyCode::Down));
    app.on_key(ctrl('k'));
    assert_eq!(app.status, "deleted 2 lines");
    assert_eq!(app.active_buffer().unwrap().to_text(), "three\n");

    let (_td, mut app) = typing_in("only");
    app.on_key(ctrl('k'));
    assert_eq!(
        app.status, "deleted line 1",
        "which is emptied, not removed"
    );
    app.status.clear();
    app.on_key(ctrl('k'));
    assert_eq!(app.status, "", "and there is nothing there to delete again");
}

#[test]
fn several_cursors_delete_several_lines_and_say_how_many_there_are() {
    let (_td, mut app) = typing_in("one\ntwo\nthree\nfour\n");
    app.active_buffer_mut().unwrap().add_cursor_vertically(true);
    app.on_key(ctrl('k'));
    assert_eq!(app.status, "deleted 2 lines");
}

#[test]
fn another_cursor_is_said_once_and_counted_in_the_readout() {
    let (_td, mut app) = typing_in("word and word\nand word\n");
    app.on_key(alt(KeyCode::Char('n')));
    assert_eq!(app.status, "", "the first press selects the word");
    for n in 2..=3 {
        app.status.clear();
        app.on_key(alt(KeyCode::Char('n')));
        assert_eq!(app.status, "added a cursor");
        let row = line(&mut app, 100);
        assert!(row.starts_with(" Added a cursor   "), "{row}");
        assert!(row.contains(&format!("{n} cursors")), "{row}");
    }
    app.on_key(alt(KeyCode::Char('n')));
    assert_eq!(app.status, "no more matches");

    // Up and down, until there is no line left to put one on.
    let (_td, mut app) = typing_in("one\ntwo\n");
    let down = KeyEvent {
        modifiers: KeyModifiers::ALT | KeyModifiers::SHIFT,
        ..k(KeyCode::Down)
    };
    app.on_key(down);
    assert_eq!(app.status, "added a cursor");
    app.status.clear();
    app.on_key(down);
    assert_eq!(app.status, "");
}

#[test]
fn undo_and_redo_say_what_they_did() {
    let (_td, mut app) = typing_in("one\n");
    type_str(&mut app, "x");
    app.on_key(ctrl('z'));
    assert_eq!(app.status, "undid the last change");
    app.on_key(ctrl('z'));
    assert_eq!(app.status, "nothing to undo");
    app.on_key(ctrl('y'));
    assert_eq!(app.status, "redid the last change");
    app.on_key(ctrl('y'));
    assert_eq!(app.status, "nothing to redo");
}

#[test]
fn going_to_a_line_says_which() {
    let (_td, mut app) = typing_in("one\ntwo\nthree\nfour\n");
    command(&mut app, "line 3");
    assert_eq!(app.status, "moved to line 3");
}

#[test]
fn a_search_says_how_much_it_found() {
    let (td, mut app) = fixture();
    fs::write(td.path().join("a.txt"), "apple\npear apple\n").unwrap();
    fs::write(td.path().join("b.txt"), "a plum\n").unwrap();
    command(&mut app, "reload");
    let search = |app: &mut App, what: &str| {
        app.on_key(ctrl('f'));
        type_str(app, what);
        app.on_key(k(KeyCode::Enter));
        app.status.clone()
    };
    assert_eq!(search(&mut app, "apple"), "found 2 matches for apple");
    assert_eq!(search(&mut app, "plum"), "found 1 match for plum");
    assert_eq!(search(&mut app, "quince"), "found nothing for quince");
}

#[test]
fn a_rename_is_a_rename_and_a_new_folder_is_a_move() {
    let (td, mut app) = fixture();
    fs::write(td.path().join("temp.txt"), "x\n").unwrap();
    command(&mut app, "reload");
    command(&mut app, "rename temp.txt to kept.txt");
    assert_eq!(app.status, "renamed temp.txt to kept.txt");
    command(&mut app, "move kept.txt to notes");
    assert_eq!(
        app.status,
        format!(
            "moved kept.txt to notes{}kept.txt",
            std::path::MAIN_SEPARATOR
        )
    );
}

#[test]
fn a_copy_into_another_folder_says_where_it_went() {
    let (_td, mut app) = fixture();
    command(&mut app, "copy README.md to notes");
    assert_eq!(
        app.status,
        format!(
            "copied README.md to notes{}README.md",
            std::path::MAIN_SEPARATOR
        )
    );
    // Beside the one it is of, its name is enough.
    command(&mut app, "copy src/main.py to src/other.py");
    assert_eq!(app.status, "copied main.py to other.py");
}

#[test]
fn the_map_says_what_was_done_to_it_and_not_what_it_holds() {
    let (_td, mut app) = fixture();
    open_map(&mut app);
    assert_eq!(app.status, "");
    app.on_key(ch('1'));
    assert_eq!(app.status, "hiding wikilinks");
    app.on_key(ch('1'));
    assert_eq!(app.status, "showing wikilinks");
    for (key, kind) in [('2', "links"), ('3', "calls"), ('4', "references")] {
        app.on_key(ch(key));
        assert_eq!(app.status, format!("hiding {kind}"));
    }
    // Moving about on it has nothing to say, and its title keeps the counts.
    app.on_key(k(KeyCode::Down));
    assert_eq!(app.status, "hiding references");
    let out = joined(&mut app);
    assert!(out.contains("files |"), "{out}");
    app.on_key(ch('r'));
    assert_eq!(app.status, "refreshed the map");
}

#[test]
fn filtering_the_map_says_how_many_files_it_found() {
    let (_td, mut app) = fixture();
    open_map(&mut app);
    let (all, _) = app.map.as_ref().unwrap().count();
    assert!(all > 2, "more than the filter leaves: {all}");
    app.on_key(ctrl('f'));
    type_str(&mut app, "src");
    assert_eq!(app.status, "found 1 file for src");
    for _ in 0.."src".len() {
        app.on_key(k(KeyCode::Backspace));
    }
    assert_eq!(app.status, "", "with nothing asked for, nothing is found");
    type_str(&mut app, ".md");
    assert_eq!(app.status, "found 2 files for .md");
    type_str(&mut app, "zz");
    assert_eq!(app.status, "found nothing for .mdzz");
    app.on_key(k(KeyCode::Esc));
    assert_eq!(app.status, "", "and the filter is off again");
}

#[test]
fn what_is_said_is_about_the_last_thing_done() {
    let (_td, mut app) = typing_in("one\ntwo\n");
    app.on_key(ctrl('k'));
    assert_eq!(app.status, "deleted line 1");
    // Going somewhere else has nothing to say, so the last thing is not left
    // standing under it.
    app.on_key(k(KeyCode::Esc));
    assert_eq!(app.status, "");
}

#[test]
fn toggling_the_browser_says_which_way_it_went() {
    let (_td, mut app) = fixture();
    app.on_key(ctrl('t'));
    assert_eq!(app.status, "browser hidden");
    app.on_key(ctrl('t'));
    assert_eq!(app.status, "browser shown");
}

// ---- how it looks ------------------------------------------------------------

#[test]
fn a_result_starts_with_a_capital_on_screen() {
    let (_td, mut app) = typing_in("one\ntwo\n");
    app.on_key(ctrl('k'));
    assert!(
        line(&mut app, 100).contains(" Deleted line 1"),
        "{}",
        line(&mut app, 100)
    );
}

#[test]
fn a_name_keeps_its_own_spelling_on_screen() {
    let (_td, mut app) = fixture();
    // A file's, a folder's, a branch's, a setting's, a key's and tiny's own.
    for name_first in [
        "main.py changed on disk, reloaded",
        "src already exists",
        "main is not merged",
        "browser_width = 0.2",
        "save = ctrl+s",
        "plugin.lua: no such thing",
        "tiny 0.8.1 is the newest",
        "`moved` is not a key",
        "[main 1a2b3c4] the message",
        "2 cursors",
    ] {
        app.status = name_first.into();
        let row = line(&mut app, 100);
        assert!(row.starts_with(&format!(" {name_first}")), "{row}");
    }
    // Its own words are the ones that get a capital, whatever follows them.
    for (said, drawn) in [
        ("undid the last change", "Undid the last change"),
        ("pushing\u{2026}", "Pushing\u{2026}"),
        ("pushing...", "Pushing..."),
        ("pulling: nothing to do", "Pulling: nothing to do"),
        ("stopped, nothing recorded", "Stopped, nothing recorded"),
        ("canceled", "Canceled"),
    ] {
        app.status = said.into();
        let row = line(&mut app, 100);
        assert!(row.starts_with(&format!(" {drawn}")), "{row}");
    }
}

// ---- the gray controls -------------------------------------------------------

#[test]
fn the_controls_follow_what_the_cursor_is_on() {
    let (td, mut app) = fixture();
    fs::write(td.path().join("blob.bin"), [0u8, 159, 146, 150, 0, 1]).unwrap();
    command(&mut app, "reload");
    into_browser(&mut app);
    let rest = "/ search | Ctrl+G git | Ctrl+L map | ? help | Esc out";
    select(&mut app, "design.md");
    assert_eq!(controls(&mut app), format!("Enter edit | {rest}"));
    select(&mut app, "notes");
    let opened = app.selected_row().unwrap().expanded;
    let (now, then) = if opened {
        ("close", "open")
    } else {
        ("open", "close")
    };
    assert_eq!(controls(&mut app), format!("Enter {now} | {rest}"));
    app.on_key(k(KeyCode::Enter));
    assert_eq!(controls(&mut app), format!("Enter {then} | {rest}"));
    select(&mut app, "logo.png");
    assert_eq!(controls(&mut app), format!("Enter open outside | {rest}"));
    // Nothing to do to one that is neither text nor anything to look at.
    select(&mut app, "blob.bin");
    assert_eq!(controls(&mut app), rest);
}

#[test]
fn the_controls_offer_a_paste_once_a_file_is_copied() {
    let (_td, mut app) = fixture();
    select(&mut app, "README.md");
    assert!(!controls(&mut app).contains("paste"));
    app.on_key(ctrl('c'));
    assert_eq!(app.status, "copied README.md");
    assert!(
        controls(&mut app).starts_with("Enter edit | Ctrl+V paste | "),
        "{}",
        controls(&mut app)
    );
}

#[test]
fn the_bar_carries_its_own_controls_beside_what_is_typed() {
    let (_td, mut app) = fixture();
    app.on_key(ctrl('f'));
    let top = |app: &mut App| screen(app, 160, 24).remove(0);
    let own = "names and contents | * for a command | Esc close";
    assert!(top(&mut app).contains(own), "{}", top(&mut app));
    assert_eq!(controls(&mut app), "", "and they are not said twice");
    type_str(&mut app, "widget");
    let own = "up/down pick | Enter jump | Esc close";
    assert!(top(&mut app).contains(own), "{}", top(&mut app));
    assert_eq!(controls(&mut app), "");
    app.on_key(k(KeyCode::Esc));

    command_bar(&mut app);
    let own = "Tab complete | Enter run | Esc close";
    assert!(top(&mut app).contains(own), "{}", top(&mut app));
    assert_eq!(controls(&mut app), "");
    app.on_key(k(KeyCode::Esc));

    open_map(&mut app);
    app.on_key(ctrl('f'));
    let own = "narrowing the map | Enter keep | Esc clear";
    assert!(top(&mut app).contains(own), "{}", top(&mut app));
    assert_eq!(controls(&mut app), "");
}

#[test]
fn the_controls_in_a_file_follow_what_is_going_on_in_it() {
    let (_td, mut app) = typing_in("one\ntwo\nthree\nfour\n");
    let typing = "Ctrl+S save | Ctrl+Z undo | Ctrl+K delete line";
    assert_eq!(controls(&mut app), format!("{typing} | Esc out"));

    // With text selected, and with more cursors than one.
    let marked = "Ctrl+C copy | Ctrl+X cut | Esc let go";
    app.on_key(shift(KeyCode::Down));
    assert_eq!(controls(&mut app), marked);
    app.on_key(k(KeyCode::Esc));
    app.active_buffer_mut().unwrap().add_cursor_vertically(true);
    assert_eq!(controls(&mut app), marked);
    app.on_key(k(KeyCode::Esc));

    // Recording, in two panes, and with the browser away.
    app.on_key(ctrl('r'));
    assert_eq!(
        controls(&mut app),
        format!("Ctrl+R stop | {typing} | Esc out")
    );
    app.on_key(ctrl('r'));
    screen(&mut app, 160, 24);
    app.on_key(ctrl('w'));
    assert_eq!(
        controls(&mut app),
        format!("{typing} | Ctrl+W next pane | Esc out")
    );
    command(&mut app, "close");
    app.on_key(ctrl('t'));
    assert!(app.tree_hidden);
    assert_eq!(
        controls(&mut app),
        format!("{typing} | Ctrl+T browser | Esc out")
    );
}

#[test]
fn the_controls_of_a_picture_with_the_keyboard_are_only_the_ways_out() {
    let (_td, mut app) = fixture();
    select(&mut app, "logo.png");
    app.on_key(ctrl('t'));
    assert_eq!(app.focus, Focus::Editor);
    assert_eq!(controls(&mut app), "Ctrl+T browser | Esc out");
}

#[test]
fn the_controls_while_picking_a_part() {
    let (_td, mut app) = fixture();
    app.on_key(k(KeyCode::Esc));
    assert_eq!(
        controls(&mut app),
        "arrows pick | Enter go in | / search | * command | ? help | Ctrl+Q quit"
    );
}

#[test]
fn the_controls_of_the_map_name_its_keys_as_they_are_bound() {
    let (_td, mut app) = fixture();
    open_map(&mut app);
    assert_eq!(
        controls(&mut app),
        "arrows move | Enter open | 1-4 kinds | / filter | r refresh | Esc back"
    );
    app.config.keys.insert("map.calls".into(), "c".into());
    app.apply_config();
    assert!(
        controls(&mut app).contains("| 1 2 c 4 kinds |"),
        "{}",
        controls(&mut app)
    );
}

#[test]
fn an_action_with_no_key_is_not_among_the_controls() {
    let (_td, mut app) = typing_in("one\n");
    // Its key taken for something else leaves an action with none.
    app.config
        .keys
        .insert("editor.delete_line".into(), String::new());
    app.apply_config();
    assert_eq!(
        app.key_name(crate::config::keys::Action::EditorDeleteLine),
        ""
    );
    assert_eq!(controls(&mut app), "Ctrl+S save | Ctrl+Z undo | Esc out");
}

#[test]
fn the_controls_of_the_open_windows_differ() {
    // No two of the main screens have the same controls: what is said is
    // about the one you are on.
    let (_td, mut app) = fixture();
    let mut seen = Vec::new();
    let mut add = |app: &mut App, what: &str| {
        let now = controls(app);
        assert!(!now.is_empty(), "{what} has some");
        assert!(!seen.contains(&now), "{what} has those of another: {now}");
        seen.push(now);
    };
    add(&mut app, "the browser");
    app.on_key(k(KeyCode::Esc));
    add(&mut app, "picking a part");
    open_map(&mut app);
    add(&mut app, "the map");
    app.on_key(k(KeyCode::Esc));
    app.on_key(ctrl('g'));
    add(&mut app, "git");
    app.on_key(k(KeyCode::Esc));
    into_browser(&mut app);
    select(&mut app, "main.py");
    app.on_key(k(KeyCode::Enter));
    assert!(app.editing());
    add(&mut app, "a file");
    app.on_key(shift(KeyCode::Down));
    add(&mut app, "text selected in it");
}

#[test]
fn the_overlays_carry_their_own_controls() {
    let (_td, mut app) = fixture();
    settings(&mut app);
    let out = screen(&mut app, 100, 40).join("\n");
    assert!(
        out.contains("Enter change | Ctrl+S save | Esc close"),
        "{out}"
    );
    assert_eq!(controls(&mut app), "", "and they are not said twice");
}

#[test]
fn with_nothing_to_say_the_controls_start_at_the_edge() {
    let (_td, mut app) = fixture();
    assert!(line(&mut app, 100).starts_with(" Enter "));
    app.status = "saved it".into();
    assert!(line(&mut app, 100).starts_with(" Saved it   Enter "));
}
