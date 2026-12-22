//! The update question.
//!
//! Nothing here asks GitHub: the check's answer is put straight into
//! `update_found`, the way [`App::poll_update`] would on finding one, or is
//! handed over as an answer already given. What is tested is the part a person
//! meets: when the question appears, what it says, and what each answer does.

use super::*;
use crate::update::{Answer, Check};

/// The settings' Update button pressed, with the check's answer already in.
fn pressed_update(app: &mut App, answer: Answer) {
    app.update_check = Some(Check::answered(answer));
    settings(app);
    settings_button(app, "Update");
    app.on_key(k(KeyCode::Enter));
}

/// A `tiny.conf` beside the project, holding `text`, that the app writes to.
fn conf(app: &mut App, td: &tempfile::TempDir, text: &str) -> PathBuf {
    let path = td.path().join("conf").join("tiny.conf");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, text).unwrap();
    app.config_path = Some(path.clone());
    path
}

/// A newer tiny than any that will ever really exist, already found.
fn found(app: &mut App) {
    app.update_found = Some("9.9.9".into());
}

fn is_asking(app: &App) -> bool {
    matches!(&app.mode, Mode::Confirm(c) if matches!(c.kind, ConfirmKind::Update { .. }))
}

#[test]
fn the_question_waits_until_you_are_in_the_browser() {
    let (_td, mut app) = fixture();
    select(&mut app, "main.py");
    app.on_key(k(KeyCode::Enter));
    found(&mut app);

    // Put while you were typing, the next letter (a `y`) would answer it.
    app.poll_update();
    assert!(!is_asking(&app), "not while a file has the keyboard");

    app.on_key(k(KeyCode::Esc));
    assert!(app.poll_update(), "the screen has something new on it");
    assert!(is_asking(&app), "and now it asks");
}

#[test]
fn the_question_is_a_window_in_the_words_it_was_asked_for() {
    let (_td, mut app) = fixture();
    found(&mut app);
    app.poll_update();
    let out = joined(&mut app);
    assert!(
        out.contains("tiny has been updated to version 9.9.9,"),
        "{out}"
    );
    assert!(out.contains("would you like to update now?"), "{out}");
    assert!(out.contains("y yes"), "{out}");
    assert!(
        out.contains("n no, never ask"),
        "a no says what it is:\n{out}"
    );
    assert!(out.contains("Esc later"), "{out}");
}

#[test]
fn the_line_under_the_question_says_the_same() {
    let (_td, mut app) = fixture();
    found(&mut app);
    app.poll_update();
    let out = joined(&mut app);
    assert!(
        out.contains("y update now | n never ask again | Esc later"),
        "{out}"
    );
}

#[test]
fn yes_quits_and_leaves_the_version_to_be_installed() {
    let (_td, mut app) = fixture();
    found(&mut app);
    app.poll_update();
    app.on_key(ch('y'));
    assert!(app.should_quit, "tiny leaves, so the installer can run");
    assert_eq!(app.update_on_exit.as_deref(), Some("9.9.9"));
}

#[test]
fn yes_with_unsaved_work_asks_about_it_first() {
    let (_td, mut app) = fixture();
    select(&mut app, "main.py");
    app.on_key(k(KeyCode::Enter));
    type_str(&mut app, "x");
    app.on_key(k(KeyCode::Esc));
    found(&mut app);
    app.poll_update();
    app.on_key(ch('y'));

    assert!(!app.should_quit, "not with an unsaved file");
    let Mode::Confirm(c) = &app.mode else {
        panic!("expected the save question, got {:?}", app.mode)
    };
    assert!(c.message.contains("before updating"), "{}", c.message);

    // Taking that back takes the update back with it: a later Ctrl+Q is a
    // quit, not an install.
    app.on_key(k(KeyCode::Esc));
    assert!(!app.should_quit);
    assert_eq!(app.update_on_exit, None);
}

#[test]
fn saving_on_the_way_out_still_updates() {
    let (td, mut app) = fixture();
    select(&mut app, "main.py");
    app.on_key(k(KeyCode::Enter));
    type_str(&mut app, "x");
    app.on_key(k(KeyCode::Esc));
    found(&mut app);
    app.poll_update();
    app.on_key(ch('y'));
    app.on_key(ch('y'));

    assert!(app.should_quit);
    assert_eq!(app.update_on_exit.as_deref(), Some("9.9.9"));
    let saved = fs::read_to_string(td.path().join("src/main.py")).unwrap();
    assert!(saved.starts_with('x'), "the work was written first");
}

#[test]
fn no_is_for_good_and_turns_the_question_off_in_the_file() {
    let (td, mut app) = fixture();
    let path = conf(
        &mut app,
        &td,
        "# my settings\nshow_hidden = true\nupdate_check = true # ask me\n\n[theme]\ntext = \"bold\"\n",
    );
    found(&mut app);
    app.poll_update();
    app.on_key(ch('n'));

    assert!(matches!(app.mode, Mode::Normal));
    assert!(!app.should_quit);
    assert_eq!(app.update_on_exit, None);
    assert!(!app.config.update_check, "this run has it off");
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "# my settings\nshow_hidden = true\nupdate_check = false # ask me\n\n[theme]\ntext = \"bold\"\n",
        "one line of the file changed, and nothing else"
    );
    assert!(
        !Config::load_from(Some(&path)).0.update_check,
        "so the next start does not ask"
    );
    assert_eq!(
        app.status,
        format!("staying on {}, not asked again", crate::update::running())
    );

    app.poll_update();
    assert!(!is_asking(&app), "and not this run either");
}

#[test]
fn no_writes_its_one_line_and_not_what_is_unsaved() {
    let (td, mut app) = fixture();
    let path = conf(&mut app, &td, "tab_width = 4\n");
    app.config.tab_width = 8; // changed in the settings, with no Ctrl+S
    found(&mut app);
    app.poll_update();
    app.on_key(ch('n'));
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "tab_width = 4\nupdate_check = false\n"
    );
    assert_eq!(app.config.tab_width, 8, "still changed in the session");
}

#[test]
fn no_with_nowhere_to_keep_the_answer_says_the_next_start_asks() {
    let (td, mut app) = fixture();
    found(&mut app);
    app.poll_update();
    app.on_key(ch('n'));
    assert!(!app.config.update_check, "this run still has it off");
    assert!(app.status.contains("next start asks"), "{}", app.status);

    // A file that cannot be written, its folder being a file.
    let (_td2, mut app) = fixture();
    let in_the_way = td.path().join("in-the-way");
    fs::write(&in_the_way, "").unwrap();
    app.config_path = Some(in_the_way.join("tiny.conf"));
    found(&mut app);
    app.poll_update();
    app.on_key(ch('n'));
    assert!(app.status.contains("next start asks"), "{}", app.status);
}

#[test]
fn a_file_that_cannot_be_written_to_is_left_as_it_is() {
    let (td, mut app) = fixture();
    // Nothing after it is anything but more of the list.
    let endless = "tab_width = 4\nsearch_ignore = [\n  \"target\",\n";
    let path = conf(&mut app, &td, endless);
    found(&mut app);
    app.poll_update();
    app.on_key(ch('n'));
    assert_eq!(fs::read_to_string(&path).unwrap(), endless);
    assert!(app.status.contains("next start asks"), "{}", app.status);
}

#[test]
fn a_mistake_in_the_file_does_not_keep_no_out_of_it() {
    let (td, mut app) = fixture();
    let path = conf(&mut app, &td, "tab_width = = 4\nborders = false\n");
    found(&mut app);
    app.poll_update();
    app.on_key(ch('n'));
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "tab_width = = 4\nborders = false\nupdate_check = false\n"
    );
}

#[test]
fn esc_is_not_now_and_changes_nothing() {
    let (td, mut app) = fixture();
    let path = conf(&mut app, &td, "tab_width = 4\n");
    found(&mut app);
    app.poll_update();
    app.on_key(k(KeyCode::Esc));

    assert!(matches!(app.mode, Mode::Normal));
    assert!(app.config.update_check, "still on, so the next start asks");
    assert_eq!(fs::read_to_string(&path).unwrap(), "tab_width = 4\n");
    assert_eq!(
        app.status,
        format!("staying on {} for now", crate::update::running())
    );

    app.poll_update();
    assert!(!is_asking(&app), "but once a run is enough");
}

#[test]
fn an_update_can_still_be_asked_for_after_a_no() {
    let (td, mut app) = fixture();
    conf(&mut app, &td, "");
    found(&mut app);
    app.poll_update();
    app.on_key(ch('n'));

    found(&mut app);
    command(&mut app, "update");
    assert!(is_asking(&app), "asked for, so asked");
    app.on_key(k(KeyCode::Esc));

    found(&mut app);
    settings(&mut app);
    settings_button(&mut app, "Update");
    app.on_key(k(KeyCode::Enter));
    assert!(is_asking(&app), "by the button as well");
    assert!(!app.config.update_check, "which changes nothing by itself");
}

#[test]
fn a_no_does_not_undo_another_answer_kept_by_hand() {
    // Turned on again in the settings, the question is back, and a second no
    // turns it off as the first did.
    let (td, mut app) = fixture();
    let path = conf(&mut app, &td, "update_check = true\n");
    found(&mut app);
    app.poll_update();
    app.on_key(ch('n'));
    app.config.update_check = true;
    Config::write_setting(&path, "update_check", "true").unwrap();
    found(&mut app);
    app.poll_update();
    assert!(is_asking(&app));
    app.on_key(ch('n'));
    assert!(!app.config.update_check);
    assert_eq!(fs::read_to_string(&path).unwrap(), "update_check = false\n");
}

// ---- the settings' Update button -------------------------------------------

#[test]
fn the_update_button_puts_the_question_over_the_settings() {
    let (_td, mut app) = fixture();
    pressed_update(&mut app, Answer::Newer("9.9.9".into()));
    assert!(app.poll_update(), "the answer is in");
    assert!(is_asking(&app));
    let out = joined(&mut app);
    assert!(
        out.contains("tiny has been updated to version 9.9.9,"),
        "{out}"
    );
}

#[test]
fn a_known_newer_tiny_is_offered_at_once() {
    let (_td, mut app) = fixture();
    found(&mut app);
    settings(&mut app);
    settings_button(&mut app, "Update");
    app.on_key(k(KeyCode::Enter));
    assert!(is_asking(&app));
}

#[test]
fn a_no_or_an_esc_goes_back_to_the_button_and_a_yes_leaves() {
    for (key, off) in [(ch('n'), true), (k(KeyCode::Esc), false)] {
        let (td, mut app) = fixture();
        conf(&mut app, &td, "");
        pressed_update(&mut app, Answer::Newer("9.9.9".into()));
        app.poll_update();
        app.on_key(key);
        let Mode::Settings(s) = &app.mode else {
            panic!("expected the settings, got {:?}", app.mode)
        };
        assert_eq!(BUTTONS[s.selected], "Update", "with the cursor on it");
        assert_eq!(!app.config.update_check, off);
    }

    let (_td, mut app) = fixture();
    pressed_update(&mut app, Answer::Newer("9.9.9".into()));
    app.poll_update();
    app.on_key(ch('y'));
    assert!(app.should_quit);
    assert_eq!(app.update_on_exit.as_deref(), Some("9.9.9"));
}

#[test]
fn the_button_says_what_it_heard_and_leaves_the_settings_open() {
    let (_td, mut app) = fixture();
    pressed_update(&mut app, Answer::Newest);
    assert!(app.status.contains("asking GitHub"), "{}", app.status);
    assert!(app.poll_update());
    assert!(app.status.contains("is the newest"), "{}", app.status);
    assert!(matches!(app.mode, Mode::Settings(_)));

    let (_td, mut app) = fixture();
    pressed_update(&mut app, Answer::Unknown("could not reach GitHub".into()));
    app.poll_update();
    assert!(
        app.status
            .starts_with("could not reach GitHub, this is tiny ")
    );
    assert!(matches!(app.mode, Mode::Settings(_)));
}

#[test]
fn a_value_being_typed_is_not_answered_by_the_question() {
    let (_td, mut app) = fixture();
    pressed_update(&mut app, Answer::Newer("9.9.9".into()));
    // Off the button and into a value before the answer arrives.
    for _ in 0..BUTTONS.len() - BUTTONS.iter().position(|b| *b == "Update").unwrap() {
        app.on_key(k(KeyCode::Down));
    }
    app.on_key(k(KeyCode::Enter));
    assert!(matches!(&app.mode, Mode::Settings(s) if s.editing.is_some()));
    app.poll_update();
    assert!(!is_asking(&app), "not while a value is being typed");
    app.on_key(ch('y'));
    assert!(
        matches!(&app.mode, Mode::Settings(s) if s.editing.as_deref().unwrap().contains('y')),
        "the y went where it was typed"
    );
    app.on_key(k(KeyCode::Esc));
    app.poll_update();
    assert!(is_asking(&app), "and it comes up once that is done");
}

#[test]
fn tiny_asking_by_itself_waits_for_the_settings_to_close() {
    let (_td, mut app) = fixture();
    found(&mut app);
    settings(&mut app);
    app.poll_update();
    assert!(!is_asking(&app), "nobody asked, so it waits");
    app.on_key(k(KeyCode::Esc));
    app.poll_update();
    assert!(is_asking(&app));
}

#[test]
fn every_button_in_the_settings_does_something() {
    for label in BUTTONS {
        let (td, mut app) = fixture();
        app.plugins_dir = Some(td.path().join("plugins"));
        app.update_found = Some("9.9.9".into());
        app.config.tab_width = 8; // something for Reset to ask about
        settings(&mut app);
        settings_button(&mut app, label);
        let before = app.status.clone();
        app.on_key(k(KeyCode::Enter));
        let changed = !matches!(app.mode, Mode::Settings(_)) || app.status != before;
        assert!(changed, "{label} did nothing: {:?}", app.mode);
    }
}

#[test]
fn any_other_key_leaves_the_question_standing() {
    let (_td, mut app) = fixture();
    found(&mut app);
    app.poll_update();
    let before = app.selected;
    app.on_key(ch('k'));
    assert!(is_asking(&app), "a stray key does not answer it");
    assert_eq!(app.selected, before, "or move anything behind it");
}

#[test]
fn the_update_command_puts_the_question_from_anywhere() {
    let (_td, mut app) = fixture();
    select(&mut app, "main.py");
    app.on_key(k(KeyCode::Enter));
    found(&mut app);
    command(&mut app, "update");
    assert!(is_asking(&app), "asked for, so asked, even from a file");
}
