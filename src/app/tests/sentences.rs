//! Commands said as sentences, end to end: typed into the bar, planned,
//! described under it, and carried out on a real project.

use super::*;

/// The fixture, plus a few files deeper down for names to be found by.
fn project() -> (tempfile::TempDir, App) {
    let (td, mut app) = fixture();
    let r = td.path();
    fs::create_dir_all(r.join("work/drafts")).unwrap();
    fs::write(
        r.join("work/drafts/temp.txt"),
        "hi there, this is high. hi!\n",
    )
    .unwrap();
    fs::write(
        r.join("src/utils.py"),
        "def load():\n    return 1\n\n\ndef save():\n    return 2\n",
    )
    .unwrap();
    fs::write(
        r.join("notes/guide.md"),
        "# Guide\n\n## Install\n\nrun it\n\n## Usage\n\nwidget here\n",
    )
    .unwrap();
    command(&mut app, "reload");
    (td, app)
}

/// What the line under the bar says for a command typed but not yet run.
fn previewed(app: &mut App, line: &str) -> String {
    command_bar(app);
    type_str(app, line);
    let Mode::Bar(b) = &app.mode else {
        panic!("the bar closed");
    };
    let said = match &b.plan {
        Some(Ok(s)) => s.clone(),
        Some(Err(e)) => format!("ERR {e}"),
        None => String::new(),
    };
    app.on_key(k(KeyCode::Esc));
    said
}

/// The open file and the line the cursor is on, counted from 1.
fn at(app: &App) -> (String, usize) {
    let ed = app.active_buffer().expect("a file is open");
    (
        ed.path.file_name().unwrap().to_string_lossy().into_owned(),
        ed.cursor_line + 1,
    )
}

// ---- the notes this came from ---------------------------------------------

#[test]
fn copy_finds_a_file_and_a_folder_by_name_wherever_they_are() {
    let (td, mut app) = project();
    command(&mut app, "copy temp.txt to notes");
    assert!(td.path().join("notes/temp.txt").is_file(), "{}", app.status);
    assert!(
        td.path().join("work/drafts/temp.txt").is_file(),
        "a copy, not a move"
    );
}

#[test]
fn the_bar_says_what_enter_will_do_before_it_is_pressed() {
    let (td, mut app) = project();
    assert_eq!(
        previewed(&mut app, "copy temp.txt to notes"),
        "copies work/drafts/temp.txt to notes/temp.txt"
    );
    assert!(
        !td.path().join("notes/temp.txt").exists(),
        "describing it did not do it"
    );
    assert!(
        previewed(&mut app, "replace hi with hello").starts_with("replaces 2 occurrences of `hi`"),
        "whole words only: `this` and `high` are not counted"
    );
    assert!(previewed(&mut app, "delete nothing-here.md").starts_with("ERR no file or folder"));
}

#[test]
fn goto_line_goes_to_a_line_of_the_open_file_or_a_named_one() {
    let (_td, mut app) = project();
    command(&mut app, "goto line 4 in main.py");
    assert_eq!(at(&app), ("main.py".into(), 4));
    assert_eq!(app.focus, Focus::Editor, "ready to type there");
    command(&mut app, "go to 2");
    assert_eq!(
        at(&app),
        ("main.py".into(), 2),
        "the open file, with no `in`"
    );
}

#[test]
fn goto_function_finds_the_definition() {
    let (_td, mut app) = project();
    command(&mut app, "goto function save");
    assert_eq!(at(&app), ("utils.py".into(), 5));
    command(&mut app, "goto function main in main.py");
    assert_eq!(at(&app), ("main.py".into(), 4));
}

#[test]
fn goto_function_finds_it_in_any_language() {
    let (td, mut app) = project();
    fs::write(
        td.path().join("src/engine.go"),
        "package engine\n\n// Start it.\nfunc Start() {\n}\n",
    )
    .unwrap();
    fs::write(
        td.path().join("src/view.kt"),
        "class View {\n    fun draw() {}\n}\n",
    )
    .unwrap();
    command(&mut app, "reload");
    command(&mut app, "goto function Start");
    assert_eq!(at(&app), ("engine.go".into(), 4));
    command(&mut app, "goto function draw");
    assert_eq!(at(&app), ("view.kt".into(), 2));
}

#[test]
fn goto_function_reads_only_the_code_its_name_is_in_and_keeps_only_what_it_found() {
    let (td, mut app) = project();
    fs::write(td.path().join("src/other.py"), "def first():\n    pass\n").unwrap();
    command(&mut app, "reload");

    command_bar(&mut app);
    type_str(&mut app, "goto function load");
    // main.py calls it and utils.py defines it; other.py never says it.
    let both = vec!["main.py".to_string(), "utils.py".to_string()];
    assert_eq!(app.definitions_read(), both);
    assert!(app.grammars_held());
    app.on_key(k(KeyCode::Esc));
    assert!(
        !app.grammars_held(),
        "the copy of the grammars goes as the bar closes"
    );
    assert_eq!(app.definitions_read(), both, "and what it found stays");

    command(&mut app, "goto function load");
    assert_eq!(at(&app), ("utils.py".into(), 1));
    assert!(!app.grammars_held(), "Enter lets go of the copy too");
    command(&mut app, "goto function main");
    assert_eq!(
        app.definitions_read(),
        ["main.py"],
        "once Enter has looked, only what said the name is kept"
    );
}

/// How many files this thread's `goto function` has parsed so far.
fn files_parsed() -> usize {
    crate::app::plan::FILES_PARSED.with(std::cell::Cell::get)
}

#[test]
fn enter_parses_again_only_what_changed_since_the_bar_read_it() {
    let (td, mut app) = project();
    command_bar(&mut app);
    type_str(&mut app, "goto function save");
    let before = files_parsed();
    app.on_key(k(KeyCode::Enter));
    assert_eq!(at(&app), ("utils.py".into(), 5));
    assert_eq!(
        files_parsed(),
        before,
        "what the bar read was not parsed again"
    );
    command(&mut app, "goto function save");
    assert_eq!(files_parsed(), before, "nor by the same command again");

    // main.py is not open, so what it says is what is on the disk, and that
    // changes while the bar is open: `main` moves up, so reading it as far
    // as before would be far enough.
    command_bar(&mut app);
    type_str(&mut app, "goto function main");
    fs::write(td.path().join("src/main.py"), "def main():\n    return 1\n").unwrap();
    let before = files_parsed();
    app.on_key(k(KeyCode::Enter));
    assert_eq!(at(&app), ("main.py".into(), 1), "the file as it is now");
    assert_eq!(files_parsed(), before + 1);
}

#[test]
fn a_file_read_part_way_is_read_further_for_a_name_further_down() {
    let (td, mut app) = project();
    fs::write(
        td.path().join("src/two.py"),
        "def first():\n    pass\n\n\ndef second():\n    pass\n",
    )
    .unwrap();
    command(&mut app, "reload");
    command_bar(&mut app);
    // Read only as far as the line `first` is on.
    type_str(&mut app, "goto function first");
    for _ in "first".chars() {
        app.on_key(k(KeyCode::Backspace));
    }
    type_str(&mut app, "second");
    app.on_key(k(KeyCode::Enter));
    assert_eq!(at(&app), ("two.py".into(), 5));
}

#[test]
fn a_name_in_more_code_than_a_pause_can_read_is_looked_for_on_enter() {
    let (td, mut app) = project();
    // More lines saying it than a pause may parse, on any number of cores.
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    let body: String = (0..2100).map(|i| format!("x{i} = next\n")).collect();
    for i in 0..=cores {
        fs::write(td.path().join(format!("src/gen{i}.py")), &body).unwrap();
    }
    fs::write(td.path().join("src/it.py"), "def next():\n    pass\n").unwrap();
    command(&mut app, "reload");
    let said = previewed(&mut app, "goto function next");
    assert!(
        said.starts_with("ERR Enter looks for function next in"),
        "{said}"
    );
    command(&mut app, "goto function next");
    assert_eq!(at(&app), ("it.py".into(), 1));
}

#[test]
fn what_takes_long_to_look_for_is_looked_for_in_turns() {
    let (td, mut app) = project();
    // A heading by the name of a function, which comes first.
    fs::write(td.path().join("notes/more.md"), "# Load\n").unwrap();
    let planned = |app: &App| match &app.mode {
        Mode::Bar(b) => b.plan.clone(),
        _ => panic!("the bar closed"),
    };
    // As far as it gets when it is late already.
    let settle = |app: &mut App| app.settle(Some(Duration::ZERO));
    for line in [
        "goto word widget",
        "goto text idge",
        "goto heading usage",
        "goto usage",
        "goto function save",
        "goto load",
        "goto nothing_like_that",
        "replace widget with gadget",
        "copy utils to work",
        "drafts",
    ] {
        command_bar(&mut app);
        type_str(&mut app, line);
        let at_once = planned(&app);
        app.on_key(k(KeyCode::Esc));

        // Whatever the letters before had it look for is no reason to miss anything.
        command_bar(&mut app);
        for c in line.chars() {
            app.handle_key(ch(c));
            settle(&mut app);
        }
        let mut turns = 0;
        while app.unsettled() {
            assert_eq!(
                planned(&app),
                Some(Ok("looking through the project".into()))
            );
            settle(&mut app);
            turns += 1;
        }
        assert_eq!(planned(&app), at_once, "{line}");
        assert!(turns < 40, "{line}: {turns}");
        app.handle_key(k(KeyCode::Esc));
    }

    // Enter does not go by how far it has got.
    command_bar(&mut app);
    for c in "goto word here".chars() {
        app.handle_key(ch(c));
    }
    settle(&mut app);
    assert!(app.unsettled());
    app.handle_key(k(KeyCode::Enter));
    assert_eq!(at(&app), ("guide.md".into(), 9), "{}", app.status);
}

#[test]
fn goto_word_looks_through_the_project_and_again_goes_on_to_the_next() {
    let (_td, mut app) = project();
    command(&mut app, "goto word widget");
    let first = at(&app);
    assert!(app.status.contains("1 of 2"), "{}", app.status);
    command(&mut app, "goto word widget");
    let second = at(&app);
    assert_ne!(first, second, "the same command goes on to the next one");
    assert!(app.status.contains("2 of 2"), "{}", app.status);
}

#[test]
fn goto_word_in_a_file_looks_only_there() {
    let (_td, mut app) = project();
    command(&mut app, "goto word widget in guide.md");
    assert_eq!(at(&app), ("guide.md".into(), 9));
}

#[test]
fn goto_word_skips_the_word_inside_longer_ones() {
    let (_td, mut app) = project();
    command(&mut app, "goto word his in temp.txt");
    assert!(
        app.status.contains("nothing in temp.txt matches"),
        "`this` is not the word `his`: {}",
        app.status
    );
}

#[test]
fn goto_file_and_folder_find_them_by_name() {
    let (td, mut app) = project();
    command(&mut app, "goto file guide.md");
    assert_eq!(at(&app).0, "guide.md");
    command(&mut app, "goto folder drafts");
    assert!(
        same_file(app.selected_path().unwrap(), &td.path().join("work/drafts")),
        "{:?}",
        app.selected_path()
    );
    command(&mut app, "open readme");
    assert_eq!(at(&app).0, "README.md", "a name without its extension");
}

#[test]
fn goto_heading_finds_a_section_of_a_note() {
    let (_td, mut app) = project();
    command(&mut app, "goto heading usage");
    assert_eq!(at(&app), ("guide.md".into(), 7));
}

#[test]
fn a_bare_name_goes_to_whatever_answers_to_it() {
    let (_td, mut app) = project();
    command(&mut app, "goto load");
    assert_eq!(at(&app), ("utils.py".into(), 1), "a function");
    command(&mut app, "guide.md");
    assert_eq!(at(&app).0, "guide.md", "a file, with no verb at all");
}

// ---- replace -------------------------------------------------------------

#[test]
fn replace_in_a_file_changes_only_that_file_and_undoes() {
    let (td, mut app) = project();
    command(&mut app, "replace hi with hello in temp.txt");
    let path = td.path().join("work/drafts/temp.txt");
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "hello there, this is high. hello!\n",
        "saved, since it had no edits of its own"
    );
    assert!(app.status.contains("2 occurrences"), "{}", app.status);
    assert_eq!(app.focus, Focus::Editor, "open, so Ctrl+Z is right there");
    app.on_key(ctrl('z'));
    assert_eq!(
        app.active_buffer().unwrap().to_text(),
        "hi there, this is high. hi!\n",
        "one undo puts it all back"
    );
}

#[test]
fn replace_with_no_in_asks_then_does_the_whole_project() {
    let (td, mut app) = project();
    command(&mut app, "replace widget with gadget");
    assert!(matches!(app.mode, Mode::Confirm(_)), "it asks first");
    assert!(joined(&mut app).contains("2 occurrences"));
    app.on_key(ch('y'));
    assert!(
        fs::read_to_string(td.path().join("README.md"))
            .unwrap()
            .contains("gadget")
    );
    assert!(
        fs::read_to_string(td.path().join("notes/guide.md"))
            .unwrap()
            .contains("gadget here")
    );
}

#[test]
fn a_replace_is_counted_once_while_the_replacement_is_typed_and_again_on_enter() {
    let (td, mut app) = project();
    command_bar(&mut app);
    type_str(&mut app, "replace widget with g");
    // Another program adds one more while the bar is open. Typing on into the
    // replacement does not count `widget` across the project again...
    fs::write(td.path().join("more.md"), "a widget\n").unwrap();
    type_str(&mut app, "adget");
    let Mode::Bar(b) = &app.mode else {
        panic!("the bar closed");
    };
    assert!(
        matches!(&b.plan, Some(Ok(s)) if s.contains("2 occurrences")),
        "{:?}",
        b.plan
    );
    // ...and Enter counts afresh, since it acts on the disk as it is now.
    app.on_key(k(KeyCode::Enter));
    assert!(matches!(app.mode, Mode::Confirm(_)), "it asks first");
    assert!(joined(&mut app).contains("3 occurrences"));
}

// ---- names ---------------------------------------------------------------

#[test]
fn two_things_with_one_name_are_listed_not_guessed() {
    let (td, mut app) = project();
    fs::write(td.path().join("notes/temp.txt"), "another\n").unwrap();
    command(&mut app, "reload");
    command(&mut app, "delete temp.txt");
    assert!(
        app.status.contains("2 things are called temp.txt"),
        "{}",
        app.status
    );
    assert!(app.status.contains("notes/temp.txt"), "{}", app.status);
    assert!(matches!(app.mode, Mode::Normal), "nothing was armed");
    command(&mut app, "delete drafts/temp.txt");
    assert!(
        matches!(app.mode, Mode::Confirm(_)),
        "a little more of the path says which"
    );
}

#[test]
fn move_puts_a_file_into_a_folder_named_anywhere() {
    let (td, mut app) = project();
    command(&mut app, "move temp.txt into notes");
    assert!(td.path().join("notes/temp.txt").is_file(), "{}", app.status);
    assert!(!td.path().join("work/drafts/temp.txt").exists());
}

#[test]
fn rename_with_a_bare_name_keeps_the_file_where_it_is() {
    let (td, mut app) = project();
    command(&mut app, "rename temp.txt to notes");
    assert!(
        td.path().join("work/drafts/notes").is_file(),
        "a rename, even though a folder called notes exists: {}",
        app.status
    );
}

#[test]
fn new_makes_a_folder_inside_one_named_anywhere() {
    let (td, mut app) = project();
    command(&mut app, "make a new folder called ideas in drafts");
    assert!(
        td.path().join("work/drafts/ideas").is_dir(),
        "{}",
        app.status
    );
}

#[test]
fn every_way_in_still_cannot_leave_the_project() {
    let (td, mut app) = project();
    for line in [
        "delete ../../etc/hosts",
        "copy README.md to ../outside.md",
        "new ../escaped.md",
    ] {
        command(&mut app, line);
        assert!(app.status.contains("escapes"), "{line}: {}", app.status);
    }
    assert!(!td.path().parent().unwrap().join("outside.md").exists());
}

#[test]
fn windows_open_by_name() {
    let (_td, mut app) = project();
    command(&mut app, "open git");
    assert_eq!(app.window, Window::Source);
    command(&mut app, "show help");
    assert!(matches!(app.mode, Mode::Help(_)));
}

#[test]
fn tab_walks_through_a_sentence() {
    let (_td, mut app) = project();
    assert_eq!(completed(&mut app, "goto fun"), "goto function");
    assert_eq!(completed(&mut app, "replace hi "), "replace hi with");
    assert_eq!(
        completed(&mut app, "replace hi with hello "),
        "replace hi with hello in"
    );
    // A name from anywhere in the project, once the bar has listed them.
    command_bar(&mut app);
    type_str(&mut app, "delete temp");
    app.on_key(k(KeyCode::Tab));
    let Mode::Bar(b) = &app.mode else { panic!() };
    assert_eq!(b.command(), "delete temp.txt");
}

#[test]
fn a_verb_half_typed_is_not_looked_for_across_the_project() {
    let (_td, mut app) = project();
    assert!(
        previewed(&mut app, "cop").contains("not a command"),
        "on the way to `copy`"
    );
    assert_eq!(
        previewed(&mut app, "guide.md"),
        "opens notes/guide.md",
        "a name still answers"
    );
}
