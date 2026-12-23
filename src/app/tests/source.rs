//! The source-control window, against a real repository.
//!
//! [`crate::git::parse`] tests the awkward text on its own; these tests build
//! an actual repository in a temp directory and drive the window with keys, so
//! what is covered here is the part that could not be faked: that git agrees
//! with the parser, that Enter stages the thing under the cursor, and that the
//! before-and-after columns show the file as it was and as it is.

use super::*;
use crate::app::{ScrollHit, Scrolls};
use crate::git::Mark;
use crate::text::linediff::{Change, LineMark};

/// A repository with one commit, one modified file and one untracked one.
///
/// `-c` rather than a config file, so nothing depends on whatever git the
/// machine running the tests happens to have configured.
fn repo() -> (tempfile::TempDir, App) {
    let td = tempfile::tempdir().unwrap();
    let at = td.path();
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .current_dir(at)
            .args(args)
            .output()
            .expect("git is installed");
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    git(&["init", "--quiet", "--initial-branch=main"]);
    git(&["config", "user.email", "test@example.com"]);
    git(&["config", "user.name", "Test"]);
    // Three settings a machine's own git config could otherwise impose on
    // these tests. `autocrlf` is on by default on Windows and would rewrite
    // every line ending between the working tree and the index, so a diff
    // would be of newlines rather than of words; `safecrlf` would turn the
    // warning about that into an error; and a globally-signed commit needs a
    // key this repository has no business asking for.
    git(&["config", "core.autocrlf", "false"]);
    git(&["config", "core.safecrlf", "false"]);
    git(&["config", "commit.gpgsign", "false"]);

    fs::write(at.join("README.md"), "# Fixture\n\nhello widget\n").unwrap();
    fs::create_dir_all(at.join("src")).unwrap();
    fs::write(at.join("src/main.py"), "import utils\n").unwrap();
    git(&["add", "--all"]);
    git(&["commit", "--quiet", "-m", "first"]);

    // One tracked file changed, one file git has never seen.
    fs::write(at.join("README.md"), "# Fixture\n\ngoodbye gadget\n").unwrap();
    fs::write(at.join("scratch.txt"), "notes to self\n").unwrap();

    let app = App::new(target(at, None), roomy(), None).unwrap();
    (td, app)
}

#[test]
fn the_browser_colors_each_name_by_what_git_says_about_it() {
    let (td, mut app) = repo();
    fs::create_dir_all(td.path().join("build")).unwrap();
    fs::write(td.path().join("build/out.o"), "x").unwrap();
    fs::write(td.path().join(".gitignore"), "build/\n").unwrap();
    command(&mut app, "reload");
    app.wait_for_colors();
    let mark = |app: &App, name: &str| {
        let row = app.rows.iter().find(|r| r.name == name).expect(name);
        app.coloring.marks.of(&row.path, row.is_dir)
    };
    assert_eq!(mark(&app, "README.md"), Some(Mark::Modified));
    assert_eq!(mark(&app, "scratch.txt"), Some(Mark::Added));
    assert_eq!(mark(&app, "build"), Some(Mark::Ignored));
    assert_eq!(mark(&app, "src"), None, "nothing changed in there");

    // Drawn in those colors, away from the cursor's row.
    select(&mut app, "src");
    let mut t = Terminal::new(TestBackend::new(90, 20)).unwrap();
    t.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let buf = t.backend().buffer().clone();
    let color_of = |name: &str| {
        (0..buf.area.height).find_map(|y| {
            let row: String = (0..30).map(|x| buf[(x, y)].symbol().to_string()).collect();
            row.find(name)
                .map(|i| buf[(row[..i].chars().count() as u16, y)].fg)
        })
    };
    assert_eq!(color_of("README.md"), Some(Color::Yellow));
    assert_eq!(color_of("scratch.txt"), Some(Color::Green));
    assert_eq!(color_of("build"), Some(Color::DarkGray));

    // And again once the change is committed, git's index having moved.
    std::process::Command::new("git")
        .current_dir(td.path())
        .args(["commit", "--quiet", "-am", "second"])
        .output()
        .unwrap();
    app.wait_for_colors();
    assert_eq!(
        mark(&app, "README.md"),
        None,
        "committed, so nothing to say"
    );
}

/// The marks beside the line numbers as letters, one per line: `.` for
/// none, `+` new, `~` changed, `_` lines taken out below and `^` above.
fn letters(marks: &[LineMark]) -> String {
    marks
        .iter()
        .map(|m| match m.change {
            Change::Added => '+',
            Change::Modified => '~',
            Change::Same if m.deleted_below => '_',
            Change::Same if m.deleted_above => '^',
            Change::Same => '.',
        })
        .collect()
}

/// What is drawn in the column just before the first place `text` is on
/// screen, which in a file is the mark beside its line number, and in what
/// color.
fn lane_before(app: &mut App, text: &str) -> (String, Option<Color>) {
    let mut t = Terminal::new(TestBackend::new(90, 20)).unwrap();
    t.draw(|f| crate::ui::draw(f, app)).unwrap();
    let buf = t.backend().buffer().clone();
    for y in 0..buf.area.height {
        let row: Vec<&str> = (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect();
        let joined = row.concat();
        if let Some(i) = joined.find(text) {
            let x = joined[..i].chars().count() as u16 - 1;
            let cell = &buf[(x, y)];
            let color = (cell.symbol() != " ").then_some(cell.fg);
            return (cell.symbol().to_string(), color);
        }
    }
    panic!("{text} is not on screen");
}

#[test]
fn the_lines_changed_since_the_last_commit_are_marked_beside_their_numbers() {
    let (td, mut app) = repo();
    let at = td.path();
    fs::write(at.join("list.txt"), "one\ntwo\nthree\nfour\nfive\nsix\n").unwrap();
    git_in(at, &["add", "list.txt"]);
    git_in(at, &["commit", "--quiet", "-m", "a list"]);
    command(&mut app, "reload");
    // What the repository looked like, for the commit below to be noticed.
    app.wait_for_colors();
    let path = at.join("list.txt");
    select(&mut app, "list.txt");
    let marks = app.wait_for_line_marks(&path).expect("the commit has it");
    assert_eq!(letters(&marks), "......", "nothing changed yet");

    // One line changed, one put in, and the last taken out.
    app.on_key(k(KeyCode::Enter));
    app.on_key(k(KeyCode::Down));
    app.on_key(k(KeyCode::End));
    type_str(&mut app, "!");
    app.on_key(k(KeyCode::Down));
    app.on_key(k(KeyCode::Down));
    app.on_key(k(KeyCode::End));
    app.on_key(k(KeyCode::Enter));
    type_str(&mut app, "four and a half");
    app.on_key(k(KeyCode::Down));
    app.on_key(k(KeyCode::Down));
    app.on_key(k(KeyCode::End));
    for _ in 0..4 {
        app.on_key(k(KeyCode::Backspace));
    }
    let marks = app.wait_for_line_marks(&path).unwrap();
    assert_eq!(letters(&marks), ".~..+_", "as typed, before any save");

    // Drawn so: blue, green and red beside the numbers, nothing elsewhere.
    let g = app.palette.glyphs;
    assert_eq!(
        lane_before(&mut app, "two!"),
        (g.line_changed.to_string(), Some(Color::Blue))
    );
    assert_eq!(
        lane_before(&mut app, "four and a half"),
        (g.line_changed.to_string(), Some(Color::Green))
    );
    assert_eq!(
        lane_before(&mut app, "five"),
        (g.line_deleted_below.to_string(), Some(Color::Red))
    );
    assert_eq!(lane_before(&mut app, "three"), (" ".to_string(), None));

    // Committed, by another program: the marks go. The save asked git for
    // the browser's colors, and that answer is given time to come back
    // first: an answer that arrives after a commit must not pass for having
    // seen it, which it once did, and the marks stayed.
    app.on_key(ctrl('s'));
    git_in(at, &["commit", "--quiet", "-am", "more of a list"]);
    std::thread::sleep(std::time::Duration::from_millis(300));
    app.poll_colors();
    let marks = app.wait_for_line_marks(&path).unwrap();
    assert_eq!(letters(&marks), "......", "committed, so nothing to mark");

    // A file the last commit has nothing of has no marks at all, and nor
    // does any file with them turned off.
    select(&mut app, "scratch.txt");
    assert!(app.wait_for_line_marks(&at.join("scratch.txt")).is_none());
    select(&mut app, "list.txt");
    command(&mut app, "set line_marks false");
    assert!(app.wait_for_line_marks(&path).is_none());
}

#[test]
fn a_formatted_note_is_marked_line_by_line_like_any_other_file() {
    let (td, mut app) = repo();
    // The fixture changed the paragraph of README.md and left its heading.
    let path = td.path().join("README.md");
    select(&mut app, "README.md");
    let marks = app.wait_for_line_marks(&path).expect("the commit has it");
    assert_eq!(letters(&marks), "..~");
    let changed = app.palette.glyphs.line_changed.to_string();
    let blue = (changed, Some(Color::Blue));
    // Being read, and gone into, where the cursor is in the heading and the
    // paragraph is drawn formatted still.
    assert_eq!(lane_before(&mut app, "goodbye gadget"), blue);
    app.on_key(k(KeyCode::Enter));
    assert_eq!(lane_before(&mut app, "goodbye gadget"), blue);

    // Of a paragraph's lines, the one that changed and not the others.
    let note = td.path().join("note.md");
    fs::write(&note, "# Note\n\nfirst line\nsecond line\nthird line\n").unwrap();
    git_in(td.path(), &["add", "note.md"]);
    git_in(td.path(), &["commit", "--quiet", "-m", "a note"]);
    fs::write(&note, "# Note\n\nfirst line\nsecond, changed\nthird line\n").unwrap();
    command(&mut app, "reload");
    select(&mut app, "note.md");
    let marks = app.wait_for_line_marks(&note).expect("the commit has it");
    assert_eq!(letters(&marks), "...~.");
    assert_eq!(lane_before(&mut app, "second, changed"), blue);
    let none = (" ".to_string(), None);
    assert_eq!(lane_before(&mut app, "first line"), none);
    assert_eq!(lane_before(&mut app, "third line"), none);
}

#[test]
fn the_git_windows_list_and_diff_have_bars_the_mouse_moves() {
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    let (td, mut app) = repo();
    let at = td.path();
    for i in 0..40 {
        fs::write(at.join(format!("new{i:02}.txt")), "x\n").unwrap();
    }
    let long: String = (1..=200).map(|i| format!("line {i}\n")).collect();
    fs::write(at.join("README.md"), long).unwrap();
    command(&mut app, "reload");
    source(&mut app);
    let bars = |app: &mut App| {
        let mut t = Terminal::new(TestBackend::new(90, 20)).unwrap();
        t.draw(|f| crate::ui::draw(f, app)).unwrap();
        app.last_scrollbars.clone()
    };
    let press = |app: &mut App, (x, y): (u16, u16)| {
        for kind in [
            MouseEventKind::Down(MouseButton::Left),
            MouseEventKind::Up(MouseButton::Left),
        ] {
            app.on_mouse(MouseEvent {
                kind,
                column: x,
                row: y,
                modifiers: KeyModifiers::NONE,
            });
        }
    };
    let find = |hits: &[ScrollHit], which: fn(&Scrolls) -> bool| {
        hits.iter().find(|h| which(&h.scrolls)).cloned().unwrap()
    };

    // The list runs past the window: its end, and the cursor brought along.
    let list = find(&bars(&mut app), |s| matches!(s, Scrolls::GitList(_)));
    press(&mut app, (list.x, list.top + list.track - 1));
    assert!(app.git.list_scroll > 0, "the list moved");
    let shown = bars(&mut app);
    assert!(
        app.git.list_hits.iter().any(|h| h.row == app.git.selected),
        "the cursor's row is on screen"
    );

    // The diff of the long file, down to its end.
    app.git.selected = 0;
    while app.git.current().map(|(c, _)| c.path.as_str()) != Some("README.md") {
        app.git.selected += 1;
        assert!(app.git.selected < app.git.rows.len(), "README.md is listed");
    }
    app.sync_diff();
    let diff = find(&bars(&mut app), |s| *s == Scrolls::GitDiff);
    press(&mut app, (diff.x, diff.top + diff.track - 1));
    assert_eq!(app.git.diff_scroll, diff.scroll.total - diff.scroll.shown);
    assert!(shown.iter().all(|h| h.x < 90));
}

/// Switch to the source window the way `Ctrl+G` does.
fn source(app: &mut App) {
    app.on_key(ctrl('g'));
    assert_eq!(app.window, Window::Source);
}

/// Out of the list and into the diff: Esc to pick, right, and Enter.
fn into_diff(app: &mut App) {
    app.on_key(k(KeyCode::Esc));
    app.on_key(k(KeyCode::Right));
    app.on_key(k(KeyCode::Enter));
    assert!(
        app.git.entered && app.git.focus == GitFocus::Diff,
        "{}",
        app.status
    );
}

/// Out of the diff and into the list: Esc to pick, left, and Enter.
fn into_list(app: &mut App) {
    app.on_key(k(KeyCode::Esc));
    app.on_key(k(KeyCode::Left));
    app.on_key(k(KeyCode::Enter));
    assert!(
        app.git.entered && app.git.focus == GitFocus::List,
        "{}",
        app.status
    );
}

/// Put the cursor on a named file in the change list.
fn cursor_on(app: &mut App, name: &str) {
    for _ in 0..20 {
        if app
            .git
            .current()
            .is_some_and(|(c, _)| c.path.ends_with(name))
        {
            return;
        }
        app.on_key(k(KeyCode::Down));
    }
    panic!("never reached {name} in {:?}", app.git.rows);
}

#[test]
fn the_window_lists_what_has_changed_with_gits_own_letters() {
    let (_td, mut app) = repo();
    source(&mut app);

    let out = joined(&mut app);
    assert!(out.contains("SOURCE CONTROL"), "{out}");
    assert!(out.contains("main"), "the branch is named:\n{out}");
    assert!(
        out.contains("UNSTAGED 2"),
        "both changes are listed:\n{out}"
    );
    assert!(
        out.contains("M README.md"),
        "modified, with its letter:\n{out}"
    );
    assert!(out.contains("U scratch.txt"), "untracked too:\n{out}");
}

#[test]
fn enter_stages_the_file_under_the_cursor_and_enter_again_takes_it_back() {
    let (_td, mut app) = repo();
    source(&mut app);
    cursor_on(&mut app, "README.md");

    app.on_key(k(KeyCode::Enter));
    assert_eq!(app.git.status.staged.len(), 1, "{}", app.status);
    assert_eq!(app.git.status.staged[0].path, "README.md");
    assert!(joined(&mut app).contains("STAGED 1"));

    // Stage a second one, chosen so that "the first file in the list" is a
    // different answer from "the file that was just staged"; otherwise the
    // cursor could be landing in the right place by luck.
    cursor_on(&mut app, "scratch.txt");
    app.on_key(k(KeyCode::Enter));
    assert_eq!(app.git.status.staged.len(), 2, "{}", app.status);
    assert!(
        app.git
            .current()
            .is_some_and(|(c, s)| c.path == "scratch.txt" && s),
        "the cursor followed the file it staged, rather than falling to the top"
    );

    // Which is what makes Enter a toggle: the same key sends it back.
    app.on_key(k(KeyCode::Enter));
    assert_eq!(app.git.status.staged.len(), 1, "{}", app.status);
    assert_eq!(app.git.status.staged[0].path, "README.md");
}

#[test]
fn enter_on_a_section_takes_the_whole_section() {
    let (_td, mut app) = repo();
    source(&mut app);
    // The header is the row above the first file.
    while !matches!(
        app.git.rows.get(app.git.selected),
        Some(GitRow::Header { .. })
    ) {
        app.on_key(k(KeyCode::Up));
    }
    app.on_key(k(KeyCode::Enter));

    assert_eq!(
        app.git.status.staged.len(),
        2,
        "both at once: {}",
        app.status
    );
    assert!(app.git.status.unstaged.is_empty());
}

#[test]
fn the_two_columns_show_the_file_before_and_after() {
    let (_td, mut app) = repo();
    source(&mut app);
    cursor_on(&mut app, "README.md");

    let before = app
        .git
        .diff
        .before
        .iter()
        .map(|l| l.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let after = app
        .git
        .diff
        .after
        .iter()
        .map(|l| l.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        before.contains("hello widget"),
        "the committed text: {before}"
    );
    assert!(!before.contains("goodbye gadget"));
    assert!(
        after.contains("goodbye gadget"),
        "and the working copy: {after}"
    );
    assert_eq!(
        app.git.diff.before.len(),
        app.git.diff.after.len(),
        "the sides stay level so the eye can read across"
    );

    let out = joined(&mut app);
    assert!(out.contains("before"), "both halves are drawn:\n{out}");
    assert!(out.contains("after"), "{out}");
}

#[test]
fn a_block_added_on_one_side_is_a_labeled_gap_on_the_other() {
    let (td, mut app) = repo();
    let at = td.path();
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .current_dir(at)
            .args(args)
            .output()
            .expect("git is installed");
    };
    fs::write(at.join("block.py"), "before\nafter\n").unwrap();
    git(&["add", "--all"]);
    git(&["commit", "--quiet", "-m", "block"]);
    // Four lines dropped in between the two that were there.
    fs::write(
        at.join("block.py"),
        "before\none\ntwo\nthree\nfour\nafter\n",
    )
    .unwrap();

    let mut app2 = App::new(target(at, None), Config::default(), None).unwrap();
    std::mem::swap(&mut app, &mut app2);
    source(&mut app);
    cursor_on(&mut app, "block.py");

    let out = joined(&mut app);
    // Once, saying what the gap is, and not a mark on every row of it, which
    // read as a column of ragged indent where the file's own text should be.
    assert!(
        out.contains("  4 lines added"),
        "the gap says what it is, lined up with the code:\n{out}"
    );
    assert_eq!(
        out.matches("lines added").count(),
        1,
        "and says it once:\n{out}"
    );
    assert!(!out.contains('~'), "no per-line filler marks left:\n{out}");
    // The file as it was is still all there and still lined up.
    assert!(out.contains("  before"), "{out}");
    assert!(out.contains("  after"), "{out}");
}

#[test]
fn a_gap_on_the_after_side_says_removed_instead() {
    let (td, mut app) = repo();
    let at = td.path();
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .current_dir(at)
            .args(args)
            .output()
            .expect("git is installed");
    };
    fs::write(at.join("block.py"), "keep\none\ntwo\nkeep too\n").unwrap();
    git(&["add", "--all"]);
    git(&["commit", "--quiet", "-m", "block"]);
    fs::write(at.join("block.py"), "keep\nkeep too\n").unwrap();

    let mut app2 = App::new(target(at, None), Config::default(), None).unwrap();
    std::mem::swap(&mut app, &mut app2);
    source(&mut app);
    cursor_on(&mut app, "block.py");

    let out = joined(&mut app);
    assert!(out.contains("  2 lines removed"), "{out}");
}

/// The whole of one was read just to show it, a gigabyte of a log included.
#[test]
fn an_untracked_file_that_is_no_text_or_far_too_large_says_so() {
    let (td, mut app) = repo();
    fs::remove_file(td.path().join("scratch.txt")).unwrap();
    fs::write(td.path().join("huge.log"), "a line\n".repeat(2 << 20)).unwrap();
    app.on_key(ctrl('g'));
    app.on_key(k(KeyCode::Down));
    let out = joined(&mut app);
    assert!(out.contains("U huge.log"), "{out}");
    assert!(out.contains("no text to show"), "{out}");
}

#[test]
fn an_untracked_file_is_all_new_on_the_right() {
    let (_td, mut app) = repo();
    source(&mut app);
    cursor_on(&mut app, "scratch.txt");

    assert!(
        app.git.diff.before.iter().all(|l| l.text.is_empty()),
        "git has never seen it, so there is no before"
    );
    assert!(
        app.git
            .diff
            .after
            .iter()
            .any(|l| l.text.contains("notes to self")),
        "and all of it is after"
    );
}

#[test]
fn committing_is_a_command_and_it_clears_the_list() {
    let (_td, mut app) = repo();
    source(&mut app);
    cursor_on(&mut app, "README.md");
    app.on_key(k(KeyCode::Enter));
    assert_eq!(app.git.status.staged.len(), 1);

    command(&mut app, "commit a second commit");
    assert!(app.status.contains("a second commit"), "{}", app.status);
    assert!(app.git.status.staged.is_empty(), "the index is empty again");
}

#[test]
fn a_commit_with_no_message_is_refused() {
    let (_td, mut app) = repo();
    source(&mut app);
    cursor_on(&mut app, "README.md");
    app.on_key(k(KeyCode::Enter));

    command(&mut app, "commit");
    assert!(app.status.contains("needs a message"), "{}", app.status);
    assert_eq!(app.git.status.staged.len(), 1, "and nothing was committed");
}

#[test]
fn the_branches_and_the_history_are_drawn_under_the_changes() {
    let (_td, mut app) = repo();
    source(&mut app);
    let out = screen(&mut app, 100, 34).join("\n");
    assert!(out.contains("BRANCHES"), "the branches are there:\n{out}");
    assert!(out.contains("* main"), "the one checked out marked:\n{out}");
    assert!(
        out.contains("+ new branch"),
        "and the row that makes one:\n{out}"
    );
    assert!(out.contains("history"), "the history beside them:\n{out}");
    assert!(out.contains("first"), "with the commit in it:\n{out}");
}

#[test]
fn tab_leaves_the_window_with_the_file_open() {
    let (td, mut app) = repo();
    source(&mut app);
    cursor_on(&mut app, "README.md");

    app.on_key(k(KeyCode::Tab));
    assert_eq!(app.window, Window::Main, "back to the files");
    // The path came back from git, and the one to compare it with was built
    // here: two spellings of the same file on a Mac. See `same_file`.
    let want = td.path().join("README.md");
    let got = app.selected_path().expect("a file is selected");
    assert!(
        same_file(got, &want),
        "on the one that was under the cursor: {got:?} vs {want:?}"
    );
}

#[test]
fn the_buttons_are_a_row_the_arrows_walk_along() {
    let (_td, mut app) = repo();
    source(&mut app);
    // The button row is the first one, so Up from anywhere reaches it.
    for _ in 0..10 {
        app.on_key(k(KeyCode::Up));
    }
    assert_eq!(app.git.rows[app.git.selected], GitRow::Buttons);
    assert_eq!(app.git.button, 0, "starts on the first");

    app.on_key(k(KeyCode::Right));
    assert_eq!(app.git.button, 1, "right walks along it: {}", app.status);
    app.on_key(k(KeyCode::Left));
    assert_eq!(app.git.button, 0, "and left walks back");

    // Left and right do nothing off the button row, where they would otherwise
    // be a second way to move that means nothing.
    app.on_key(k(KeyCode::Down));
    app.on_key(k(KeyCode::Right));
    assert_eq!(app.git.button, 0);
}

/// A repository whose one change is in a file with a grammar behind it.
fn python_repo() -> (tempfile::TempDir, App) {
    let (td, _) = repo();
    let at = td.path().to_path_buf();
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .current_dir(&at)
            .args(args)
            .output()
            .expect("git is installed");
    };
    fs::write(
        at.join("src/main.py"),
        "import utils\n\n\ndef main():\n    return utils.load(2)\n",
    )
    .unwrap();
    git(&["add", "--all"]);
    git(&["commit", "--quiet", "-m", "python"]);
    fs::write(
        at.join("src/main.py"),
        "import utils\n\n\ndef main():\n    return utils.load(3)\n",
    )
    .unwrap();
    let app = App::new(target(&at, None), Config::default(), None).unwrap();
    (td, app)
}

/// The color the first character of `word` is drawn in, the first time it
/// appears on screen.
///
/// Precise on purpose: counting colored cells anywhere would count the
/// borders, which are colored whatever else is or is not.
fn color_of(app: &mut App, word: &str) -> Color {
    let (w, h) = (110u16, 20u16);
    let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
    t.draw(|f| crate::ui::draw(f, app)).unwrap();
    let buf = t.backend().buffer().clone();
    for y in 0..h {
        let row: String = (0..w)
            .map(|x| buf.cell((x, y)).map(|c| c.symbol()).unwrap_or(" "))
            .collect();
        if let Some(at) = row.find(word) {
            return buf
                .cell((at as u16, y))
                .map(|c| c.fg)
                .unwrap_or(Color::Reset);
        }
    }
    panic!("`{word}` is not on screen");
}

#[test]
fn the_diff_is_syntax_highlighted_on_both_sides() {
    let (_td, mut app) = python_repo();
    source(&mut app);
    cursor_on(&mut app, "main.py");

    // `def` is a keyword in Python and syntect gives it a color of its own.
    // Unhighlighted text is drawn in the theme's `text`, which names no color
    // at all, so a color here is the grammar talking.
    let keyword = color_of(&mut app, "def main");
    assert_ne!(
        keyword,
        Color::Reset,
        "the code in the diff should be syntax highlighted"
    );
    // And the gutter is not what is being measured: it is two columns to the
    // left of the text and keeps its own red and green.
    assert!(
        !matches!(keyword, Color::Red | Color::Green),
        "that is the gutter's color, not the grammar's: {keyword:?}"
    );
}

#[test]
fn a_file_with_no_grammar_is_still_drawn() {
    // `scratch.txt` has no syntax behind it, and must still show its text
    // rather than falling over or coming out blank.
    let (_td, mut app) = repo();
    source(&mut app);
    cursor_on(&mut app, "scratch.txt");
    let out = joined(&mut app);
    assert!(out.contains("notes to self"), "{out}");
}

#[test]
fn the_arrows_stay_in_a_half_and_scroll_both_columns_of_the_diff() {
    let (_td, mut app) = repo();
    source(&mut app);
    cursor_on(&mut app, "README.md");
    assert_eq!(app.git.focus, GitFocus::List);

    app.on_key(k(KeyCode::Right));
    assert_eq!(app.git.focus, GitFocus::List, "right stays in the list");
    into_diff(&mut app);

    // Up and down now scroll rather than moving the cursor, and one offset
    // moves both columns because there is only one offset.
    let row = app.git.selected;
    app.on_key(k(KeyCode::Down));
    assert_eq!(app.git.diff_scroll, 1, "the diff moved");
    assert_eq!(app.git.selected, row, "and the change list did not");
    app.on_key(k(KeyCode::Up));
    assert_eq!(app.git.diff_scroll, 0);

    app.on_key(k(KeyCode::Left));
    assert_eq!(app.git.focus, GitFocus::Diff, "left stays in the diff");
    into_list(&mut app);
    app.on_key(k(KeyCode::Down));
    assert_ne!(app.git.selected, row, "and the arrows move the list again");
}

/// Whether the change list's row for `name` has any reversed cell, which is
/// what the selection bar is, in the default theme.
///
/// Looks in the left column only: the diff's own title names the same file, and
/// finding that row instead would be measuring the wrong thing.
fn row_is_highlighted(app: &mut App, name: &str) -> bool {
    let (w, h) = (100u16, 20u16);
    let list = (w as f32 * app.config.git_width) as u16;
    let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
    t.draw(|f| crate::ui::draw(f, app)).unwrap();
    let buf = t.backend().buffer().clone();
    for y in 0..h {
        let row: String = (0..list)
            .map(|x| buf.cell((x, y)).map(|c| c.symbol()).unwrap_or(" "))
            .collect();
        if row.contains(name) {
            return (0..list).any(|x| {
                buf.cell((x, y))
                    .is_some_and(|c| c.modifier.contains(Modifier::REVERSED))
            });
        }
    }
    panic!("`{name}` is not in the change list");
}

#[test]
fn the_change_list_steps_back_when_the_keyboard_goes_into_the_diff() {
    let (_td, mut app) = repo();
    source(&mut app);
    cursor_on(&mut app, "README.md");
    assert!(
        row_is_highlighted(&mut app, "README.md"),
        "the cursor's row is highlighted while the list has the keyboard"
    );

    into_diff(&mut app);
    assert!(
        !row_is_highlighted(&mut app, "README.md"),
        "and quietly marked once it does not, the same as the browser"
    );

    into_list(&mut app);
    assert!(
        row_is_highlighted(&mut app, "README.md"),
        "and highlighted again on the way back"
    );
}

#[test]
fn the_change_list_steps_back_for_the_message_box_too() {
    let (_td, mut app) = repo();
    source(&mut app);
    cursor_on(&mut app, "README.md");
    app.on_key(k(KeyCode::Enter));
    press_commit(&mut app);
    assert_eq!(app.git.focus, GitFocus::Message);
    assert!(
        !row_is_highlighted(&mut app, "README.md"),
        "writing a message is not being in the list"
    );
}

#[test]
fn moving_to_another_file_leaves_the_diff_and_starts_at_its_top() {
    let (_td, mut app) = repo();
    source(&mut app);
    cursor_on(&mut app, "README.md");
    into_diff(&mut app);
    app.on_key(k(KeyCode::Down));
    assert_eq!((app.git.focus, app.git.diff_scroll), (GitFocus::Diff, 1));

    into_list(&mut app);
    app.on_key(k(KeyCode::Down));
    assert_eq!(
        app.git.focus,
        GitFocus::List,
        "reading the next one from the list"
    );
    assert_eq!(app.git.diff_scroll, 0, "and from the top of it");
}

/// A repository with a file long enough to scroll through.
fn long_repo() -> (tempfile::TempDir, App) {
    let (td, _) = repo();
    let at = td.path().to_path_buf();
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .current_dir(&at)
            .args(args)
            .output()
            .expect("git is installed");
    };
    let before: String = (0..60).map(|n| format!("line {n}\n")).collect();
    fs::write(at.join("long.txt"), &before).unwrap();
    git(&["add", "--all"]);
    git(&["commit", "--quiet", "-m", "long"]);
    fs::write(at.join("long.txt"), before.replace("line 30", "CHANGED")).unwrap();
    let app = App::new(target(&at, None), Config::default(), None).unwrap();
    (td, app)
}

#[test]
fn a_page_key_pages_the_diff_from_either_half() {
    let (_td, mut app) = long_repo();
    source(&mut app);
    cursor_on(&mut app, "long.txt");
    // Drawn once, so the diff has a height to page by.
    joined(&mut app);
    let page = app.git.diff_height.saturating_sub(1).max(1);

    app.on_key(k(KeyCode::PageDown));
    assert_eq!(app.git.diff_scroll, page, "{}", app.status);
    // The chord beside it, for a keyboard with no Page Down.
    app.on_key(ctrl('u'));
    assert_eq!(app.git.diff_scroll, 0, "and back up again");

    into_diff(&mut app);
    app.on_key(ctrl('d'));
    assert_eq!(app.git.diff_scroll, page, "the same from inside the diff");
}

#[test]
fn a_page_key_pages_the_message_box_too() {
    // `long_repo` committed everything else, so `long.txt` is the one change.
    let (_td, mut app) = long_repo();
    source(&mut app);
    cursor_on(&mut app, "long.txt");
    app.on_key(k(KeyCode::Enter));
    press_commit(&mut app);
    for n in 0..10 {
        type_str(&mut app, &format!("line {n}"));
        app.on_key(k(KeyCode::Enter));
    }
    let editor = app.git.message.as_ref().unwrap();
    assert_eq!(editor.cursor_line, 10, "ten lines in");

    app.on_key(ctrl('u'));
    let page = app.git.diff_height.saturating_sub(1).max(1);
    assert_eq!(
        app.git.message.as_ref().unwrap().cursor_line,
        10usize.saturating_sub(page),
        "a screen back: the editor's own key, working here too"
    );
    assert!(
        !app.git.message.as_ref().unwrap().to_text().contains('u'),
        "and not a letter typed"
    );
}

#[test]
fn the_angle_brackets_size_the_change_list_without_folding_it() {
    let (_td, mut app) = repo();
    source(&mut app);
    let start = app.config.git_width;

    app.on_key(ch('>'));
    assert!(app.config.git_width > start, "wider: {}", app.status);
    app.on_key(ch('<'));
    assert!((app.config.git_width - start).abs() < 0.001, "and back");

    // Past the end it stops rather than folding: a source window with no
    // change list has nothing in it.
    for _ in 0..20 {
        app.on_key(ch('<'));
    }
    assert!(!app.tree_hidden, "the list is still there: {}", app.status);
    assert!(app.config.git_width >= 0.10);
    assert!(joined(&mut app).contains("UNSTAGED"), "and still drawn");
}

#[test]
fn a_project_that_is_not_a_repository_simply_says_so() {
    let (_td, mut app) = fixture();
    app.on_key(ctrl('g'));
    assert_eq!(app.window, Window::Source);

    let out = joined(&mut app);
    assert!(out.contains("no git repository"), "{out}");
    for gone in ["fatal", ".git", "UNSTAGED", "before", "stage"] {
        assert!(!out.contains(gone), "and nothing else, no {gone:?}:\n{out}");
    }
    assert_eq!(app.status, "", "the window says it, and once is enough");
    let bar = screen(&mut app, 100, 24).pop().unwrap();
    assert!(
        bar.starts_with(" arrows pick | Enter press | Esc back "),
        "{bar}"
    );
}

#[test]
fn the_controls_in_the_git_window_follow_the_row_the_cursor_is_on() {
    let (td, mut app) = repo();
    fs::write(td.path().join("new.txt"), "x\n").unwrap();
    source(&mut app);
    let controls = |app: &mut App| {
        app.status.clear();
        let row = screen(app, 160, 34).pop().unwrap();
        let row = row.trim_start();
        row[..row.find("  ").unwrap_or(row.len())].to_string()
    };
    let rest = "Tab open | r refresh | Esc out";
    cursor_on(&mut app, "README.md");
    assert_eq!(controls(&mut app), format!("Enter stage | {rest}"));
    app.on_key(k(KeyCode::Enter));
    cursor_on(&mut app, "README.md");
    assert_eq!(controls(&mut app), format!("Enter unstage | {rest}"));

    // A heading takes the whole of its section, and has no file to open.
    let rows = app.git.rows.clone();
    let heading = |staged: bool| {
        rows.iter()
            .position(|r| *r == super::super::source::Row::Header { staged })
            .unwrap()
    };
    app.git.selected = heading(true);
    assert_eq!(
        controls(&mut app),
        "Enter unstage all | r refresh | Esc out"
    );
    app.git.selected = heading(false);
    assert_eq!(controls(&mut app), "Enter stage all | r refresh | Esc out");
    app.git.selected = 0;
    assert_eq!(
        controls(&mut app),
        "left/right pick | Enter press | r refresh | Esc out"
    );

    // The message being written, and put down.
    press_commit(&mut app);
    assert_eq!(controls(&mut app), "Ctrl+S commit | Esc put it down");
    app.on_key(k(KeyCode::Esc));
    assert_eq!(controls(&mut app), "arrows pick | Enter go in | Esc leave");
}

#[test]
fn the_controls_in_the_branch_list_follow_the_branch_the_cursor_is_on() {
    let (_td, mut app) = repo();
    source(&mut app);
    command(&mut app, "branch login");
    let controls = |app: &mut App| {
        app.status.clear();
        let row = screen(app, 160, 34).pop().unwrap();
        let row = row.trim_start();
        row[..row.find("  ").unwrap_or(row.len())].to_string()
    };
    into_branches(&mut app);
    app.on_key(k(KeyCode::Home));
    assert_eq!(controls(&mut app), "Enter new branch | Esc out");
    // The one checked out can only be renamed.
    branch_cursor_on(&mut app, "login");
    assert_eq!(controls(&mut app), "n new | R rename | Esc out");
    branch_cursor_on(&mut app, "main");
    assert_eq!(
        controls(&mut app),
        "Enter switch | n new | d delete | R rename | m merge | Esc out"
    );
}

/// Put the cursor on the commit button and press it.
fn press_commit(app: &mut App) {
    for _ in 0..10 {
        app.on_key(k(KeyCode::Up));
    }
    for _ in 0..app.git.buttons().len() {
        app.on_key(k(KeyCode::Right));
    }
    app.on_key(k(KeyCode::Enter));
}

#[test]
fn the_commit_button_opens_a_message_box_over_both_columns() {
    let (_td, mut app) = repo();
    source(&mut app);
    cursor_on(&mut app, "README.md");
    app.on_key(k(KeyCode::Enter)); // stage it, so there is something to commit
    press_commit(&mut app);

    assert_eq!(app.git.focus, GitFocus::Message, "{}", app.status);
    // The first press opens the box and does nothing else; it must not try to
    // commit the empty message it has just made.
    assert_eq!(app.status, "", "one press opens, it does not send");
    assert_eq!(
        app.git.status.staged.len(),
        1,
        "still staged, not committed"
    );
    let out = joined(&mut app);
    assert!(out.contains("commit message"), "the box is drawn:\n{out}");
    assert!(
        out.contains("1 staged file"),
        "and says what it will take:\n{out}"
    );
    assert!(
        !out.contains("before"),
        "over both diff columns, not beside them:\n{out}"
    );
}

#[test]
fn the_message_box_types_and_the_button_sends_it() {
    let (td, mut app) = repo();
    source(&mut app);
    cursor_on(&mut app, "README.md");
    app.on_key(k(KeyCode::Enter));
    press_commit(&mut app);

    // A summary, a blank line, and a body: the shape git expects.
    type_str(&mut app, "tidy the README");
    app.on_key(k(KeyCode::Enter));
    app.on_key(k(KeyCode::Enter));
    type_str(&mut app, "the widget was a gadget all along");
    assert!(
        joined(&mut app).contains("tidy the README"),
        "{}",
        app.status
    );

    // Esc puts the box down without losing a word of it, and the button sends
    // it, which is the two-press shape the window promises.
    app.on_key(k(KeyCode::Esc));
    assert!(!app.git.entered, "put down");
    assert!(app.git.message.is_some(), "the message is kept");
    app.on_key(k(KeyCode::Left));
    app.on_key(k(KeyCode::Enter));
    press_commit(&mut app);

    assert!(
        app.git.status.staged.is_empty(),
        "committed: {}",
        app.status
    );
    assert!(app.git.message.is_none(), "and the box is put away");
    let log = std::process::Command::new("git")
        .current_dir(td.path())
        .args(["log", "-1", "--pretty=format:%s%n%n%b"])
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&log.stdout);
    assert!(log.contains("tidy the README"), "{log}");
    assert!(log.contains("gadget all along"), "the body went too: {log}");
}

#[test]
fn ctrl_s_commits_from_inside_the_box() {
    let (_td, mut app) = repo();
    source(&mut app);
    cursor_on(&mut app, "README.md");
    app.on_key(k(KeyCode::Enter));
    press_commit(&mut app);
    type_str(&mut app, "straight from the box");

    app.on_key(ctrl('s'));
    assert!(
        app.git.status.staged.is_empty(),
        "committed: {}",
        app.status
    );
    assert!(
        app.status.contains("straight from the box"),
        "{}",
        app.status
    );
}

#[test]
fn the_box_does_not_open_with_nothing_staged() {
    let (_td, mut app) = repo();
    source(&mut app);
    press_commit(&mut app);
    assert_eq!(app.git.focus, GitFocus::List);
    assert!(app.git.message.is_none());
    assert!(app.status.contains("nothing staged"), "{}", app.status);
}

#[test]
fn a_letter_in_the_message_is_a_letter_and_not_a_key() {
    let (_td, mut app) = repo();
    source(&mut app);
    cursor_on(&mut app, "README.md");
    app.on_key(k(KeyCode::Enter));
    press_commit(&mut app);

    // `r` refreshes the window from the list; in the box it is the letter r.
    type_str(&mut app, "refactor");
    let message = app.git.message.as_ref().unwrap().to_text();
    // The buffer keeps the trailing newline a text file ends with, which is
    // also what git wants at the end of a message.
    assert_eq!(message, "refactor\n", "{}", app.status);
}

/// The repository, with sixty more files git has never seen: a change list
/// far longer than the window it is drawn in.
fn crowded_repo() -> (tempfile::TempDir, App) {
    let (td, _) = repo();
    for n in 0..60 {
        fs::write(td.path().join(format!("new-{n:02}.txt")), "x\n").unwrap();
    }
    let app = App::new(target(td.path(), None), Config::default(), None).unwrap();
    (td, app)
}

/// The change list as drawn, a row of text per screen row, and the text of
/// the rows drawn as the cursor.
fn change_list(app: &mut App, w: u16, h: u16) -> (Vec<String>, String) {
    let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
    t.draw(|f| crate::ui::draw(f, app)).unwrap();
    let (x0, x1) = app.git.list_cols.expect("the list was drawn");
    let buf = t.backend().buffer();
    let mut rows = Vec::new();
    let mut cursor = String::new();
    for y in 0..buf.area.height {
        let mut row = String::new();
        for x in x0..x1 {
            let cell = &buf[(x, y)];
            row.push_str(cell.symbol());
            if cell.modifier.contains(Modifier::REVERSED) {
                cursor.push_str(cell.symbol());
            }
        }
        rows.push(row);
    }
    (rows, cursor)
}

/// The name of the file the cursor is on.
fn current_name(app: &App) -> String {
    app.git.current().expect("on a file").0.path.clone()
}

#[test]
fn a_change_list_longer_than_the_window_scrolls_to_the_cursor() {
    let (_td, mut app) = crowded_repo();
    source(&mut app);
    let (rows, _) = change_list(&mut app, 100, 24);
    assert!(
        rows.iter().any(|r| r.contains(" more ")),
        "what is out of sight is counted on the border:\n{}",
        rows.join("\n")
    );

    for _ in 0..50 {
        app.on_key(k(KeyCode::Down));
    }
    let name = current_name(&app);
    let (rows, cursor) = change_list(&mut app, 100, 24);
    assert!(
        cursor.contains(&name),
        "the cursor's row is on screen, as the cursor: {cursor:?}\n{}",
        rows.join("\n")
    );
    assert!(
        !rows.iter().any(|r| r.contains("fetch")),
        "and the top of the list has scrolled away to make room:\n{}",
        rows.join("\n")
    );
}

#[test]
fn home_and_end_reach_both_ends_of_the_change_list() {
    let (_td, mut app) = crowded_repo();
    source(&mut app);
    change_list(&mut app, 100, 24);

    app.on_key(k(KeyCode::End));
    assert_eq!(app.git.selected, app.git.rows.len() - 1);
    let name = current_name(&app);
    let (rows, cursor) = change_list(&mut app, 100, 24);
    assert!(cursor.contains(&name), "{cursor:?}\n{}", rows.join("\n"));
    assert!(
        !rows.iter().any(|r| r.contains(" more ")),
        "nothing is left below the last row:\n{}",
        rows.join("\n")
    );

    app.on_key(k(KeyCode::Home));
    assert_eq!(app.git.selected, 0, "the buttons");
    let (rows, _) = change_list(&mut app, 100, 24);
    let first = app.git.buttons()[0].label();
    assert!(
        rows.iter().any(|r| r.contains(first)),
        "{first}:\n{}",
        rows.join("\n")
    );
}

#[test]
fn esc_steps_out_of_a_half_and_then_out_of_the_window() {
    let (_td, mut app) = repo();
    source(&mut app);
    assert!(app.git.entered, "the window opens in the list");
    app.on_key(k(KeyCode::Esc));
    assert_eq!(
        app.window,
        Window::Source,
        "out of the half, not the window"
    );
    assert!(!app.git.entered);
    app.on_key(k(KeyCode::Right));
    assert_eq!(
        app.git.focus,
        GitFocus::Diff,
        "the arrows pick the other half"
    );
    app.on_key(k(KeyCode::Enter));
    assert!(app.git.entered, "and Enter goes into it");
    app.on_key(k(KeyCode::Esc));
    app.on_key(k(KeyCode::Esc));
    assert_eq!(app.window, Window::Main, "then out of the window");
}

#[test]
fn a_branch_with_nowhere_to_go_yet_offers_to_publish() {
    let (_td, mut app) = repo();
    source(&mut app);
    let labels: Vec<&str> = app.git.buttons().iter().map(|b| b.label()).collect();
    assert_eq!(
        labels,
        ["publish", "commit"],
        "no remote, so nothing to fetch or push"
    );
}

#[test]
fn the_wheel_over_the_change_list_moves_its_cursor() {
    let (_td, mut app) = crowded_repo();
    source(&mut app);
    change_list(&mut app, 100, 24);
    let (x0, _) = app.git.list_cols.unwrap();
    let before = app.git.selected;

    for _ in 0..40 {
        app.on_scroll(true, x0 + 2, 5);
    }
    assert_eq!(app.git.selected, before + 40, "one notch, one row");
    let name = current_name(&app);
    let (_, cursor) = change_list(&mut app, 100, 24);
    assert!(cursor.contains(&name), "and the list follows: {cursor:?}");
}

#[test]
fn the_wheel_over_the_diff_scrolls_the_diff() {
    let (_td, mut app) = long_repo();
    source(&mut app);
    cursor_on(&mut app, "long.txt");
    change_list(&mut app, 100, 30);
    let (_, x1) = app.git.list_cols.unwrap();
    let selected = app.git.selected;

    app.on_scroll(true, x1 + 5, 5);
    app.on_scroll(true, x1 + 5, 5);
    assert_eq!(app.git.diff_scroll, 2);
    assert_eq!(app.git.selected, selected, "the list stays where it was");
}

#[test]
fn the_wheel_over_a_message_put_down_just_scrolls_it() {
    let (_td, mut app) = long_repo();
    source(&mut app);
    cursor_on(&mut app, "long.txt");
    app.on_key(k(KeyCode::Enter));
    press_commit(&mut app);
    type_str(&mut app, "summary");
    for n in 0..60 {
        app.on_key(k(KeyCode::Enter));
        type_str(&mut app, &format!("body {n}"));
    }
    change_list(&mut app, 100, 24);
    let at = app.git.diff_area.unwrap();
    let place = |app: &App| {
        let box_ = app.git.message.as_ref().unwrap();
        (box_.scroll_y, box_.cursor_line)
    };
    let (top, line) = place(&app);
    assert!(top > 0 && line == 60);

    // Being written, its cursor is what the wheel moves.
    app.on_scroll(false, at.x + 3, at.y + 3);
    change_list(&mut app, 100, 24);
    assert_eq!(place(&app), (top, 59));

    // Put down, there is no cursor to see and it scrolls at once.
    app.on_key(k(KeyCode::Esc));
    app.on_key(k(KeyCode::Left));
    let rows = usize::from(at.height) - 2;
    for n in 1..=5 {
        app.on_scroll(false, at.x + 3, at.y + 3);
        change_list(&mut app, 100, 24);
        let (first, line) = place(&app);
        assert_eq!(first, top - n);
        // Its cursor stays as near to where it was as is still on screen.
        assert_eq!(line, 59.min(first + rows - 1));
    }
}

#[test]
fn the_wheel_in_the_git_window_leaves_the_browser_alone() {
    let (_td, mut app) = repo();
    joined(&mut app);
    let (x0, _) = app.last_tree_cols.expect("the browser was drawn");
    let selected = app.selected;
    source(&mut app);
    joined(&mut app);

    // Where the browser was is where the change list is now.
    app.on_scroll(true, x0 + 1, 5);
    assert_eq!(app.selected, selected, "the browser is not on screen");
}

#[test]
fn a_commit_message_longer_than_its_box_scrolls() {
    let (_td, mut app) = long_repo();
    source(&mut app);
    cursor_on(&mut app, "long.txt");
    app.on_key(k(KeyCode::Enter));
    press_commit(&mut app);
    type_str(&mut app, "summary");
    for n in 0..40 {
        app.on_key(k(KeyCode::Enter));
        type_str(&mut app, &format!("body-{n:02}"));
    }
    let out = screen(&mut app, 100, 24).join("\n");
    assert!(out.contains("body-39"), "the line being typed:\n{out}");
    assert!(
        !out.contains("body-00"),
        "the top has scrolled away:\n{out}"
    );

    // And across: the end of a line wider than the box is where typing is.
    app.on_key(k(KeyCode::Enter));
    type_str(&mut app, &format!("{}END", "x".repeat(150)));
    let out = screen(&mut app, 100, 24).join("\n");
    assert!(out.contains("xEND"), "{out}");
}

/// Run git in `dir` for a test, failing loudly.
fn git_in(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .expect("git is installed");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn a_refresh_leaves_a_message_being_written_with_the_keyboard() {
    // A push finishing refreshes the window. It used to put the keyboard
    // back in the list, so the next Enter typed into the message staged a
    // file instead.
    let (_td, mut app) = repo();
    source(&mut app);
    cursor_on(&mut app, "README.md");
    app.on_key(k(KeyCode::Enter));
    press_commit(&mut app);
    type_str(&mut app, "half a summary");
    app.refresh_git();
    assert_eq!(app.git.focus, GitFocus::Message);
    app.on_key(k(KeyCode::Enter));
    type_str(&mut app, "more");
    let text = app.git.message.as_ref().unwrap().to_text();
    assert!(text.contains("half a summary\nmore"), "{text:?}");
}

#[test]
fn a_refresh_leaves_the_cursor_on_the_buttons() {
    let (_td, mut app) = repo();
    source(&mut app);
    for _ in 0..10 {
        app.on_key(k(KeyCode::Up));
    }
    assert_eq!(app.git.rows[app.git.selected], GitRow::Buttons);
    app.refresh_git();
    assert_eq!(app.git.rows[app.git.selected], GitRow::Buttons);
}

#[test]
fn enter_goes_back_into_a_message_that_was_put_down() {
    let (_td, mut app) = repo();
    source(&mut app);
    cursor_on(&mut app, "README.md");
    app.on_key(k(KeyCode::Enter));
    press_commit(&mut app);
    type_str(&mut app, "first");
    app.on_key(k(KeyCode::Esc));
    assert_eq!(app.git.focus, GitFocus::Message, "still picked");
    assert!(!app.git.entered, "but put down");
    let out = joined(&mut app);
    assert!(out.contains("commit button sends it"), "{out}");

    // Enter goes straight back into it.
    app.on_key(k(KeyCode::Enter));
    assert!(app.git.entered && app.git.focus == GitFocus::Message);
    type_str(&mut app, " and more");

    // From the list, right on a file stays in the list: back to the
    // message is Esc, right and Enter.
    app.on_key(k(KeyCode::Esc));
    app.on_key(k(KeyCode::Left));
    app.on_key(k(KeyCode::Enter));
    assert_eq!(app.git.focus, GitFocus::List);
    cursor_on(&mut app, "README.md");
    app.on_key(k(KeyCode::Right));
    assert_eq!(app.git.focus, GitFocus::List, "{}", app.status);
    app.on_key(k(KeyCode::Esc));
    app.on_key(k(KeyCode::Right));
    app.on_key(k(KeyCode::Enter));
    assert_eq!(app.git.focus, GitFocus::Message, "{}", app.status);
    type_str(&mut app, " again");
    let text = app.git.message.as_ref().unwrap().to_text();
    assert_eq!(text.trim_end(), "first and more again");
}

#[test]
fn sync_pulls_and_then_pushes() {
    let (td, mut app) = repo();
    let remote = tempfile::tempdir().unwrap();
    git_in(
        remote.path(),
        &["init", "--quiet", "--bare", "--initial-branch=main"],
    );
    let url = remote.path().to_string_lossy().into_owned();
    git_in(td.path(), &["remote", "add", "origin", &url]);
    git_in(td.path(), &["push", "--quiet", "-u", "origin", "main"]);
    // Everything committed: a pull with a rebase refuses a tree with changes
    // in it, and then, rightly, nothing is pushed.
    git_in(td.path(), &["add", "--all"]);
    git_in(td.path(), &["commit", "--quiet", "-m", "made here"]);

    source(&mut app);
    for _ in 0..10 {
        app.on_key(k(KeyCode::Up));
    }
    let sync = app
        .git
        .buttons()
        .iter()
        .position(|b| b.label() == "sync")
        .unwrap();
    for _ in 0..sync {
        app.on_key(k(KeyCode::Right));
    }
    app.on_key(k(KeyCode::Enter));
    finish_job(&mut app);
    let log = git_in(remote.path(), &["log", "--oneline", "main"]);
    assert!(
        log.contains("made here"),
        "the commit reached the remote: {log}, {}",
        app.status
    );
}

#[test]
fn a_gap_cut_off_by_the_top_of_the_pane_still_says_how_long_it_is() {
    let (td, _) = repo();
    let at = td.path();
    let start: String = (0..10).map(|n| format!("line {n}\n")).collect();
    fs::write(at.join("grows.txt"), &start).unwrap();
    git_in(at, &["add", "--all"]);
    git_in(at, &["commit", "--quiet", "-m", "grows"]);
    let added: String = (0..40).map(|n| format!("new {n}\n")).collect();
    fs::write(
        at.join("grows.txt"),
        start.replacen("line 5\n", &format!("line 5\n{added}"), 1),
    )
    .unwrap();
    let mut app = App::new(target(at, None), Config::default(), None).unwrap();
    source(&mut app);
    cursor_on(&mut app, "grows.txt");
    joined(&mut app);

    // Into the middle of the forty added lines.
    app.git.diff_scroll = 20;
    let out = joined(&mut app);
    assert!(
        out.contains("40 lines added"),
        "the left column says what the gap is, even though it began above:\n{out}"
    );
}

#[test]
fn a_click_picks_a_change_and_a_second_stages_it() {
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    let (_td, mut app) = repo();
    source(&mut app);
    let rows = screen(&mut app, 120, 30);
    let (x, y) = rows
        .iter()
        .enumerate()
        .find_map(|(y, r)| {
            r.find("scratch.txt")
                .map(|i| (r[..i].chars().count() as u16, y as u16))
        })
        .expect("scratch.txt in the list");
    let click = |app: &mut App| {
        for kind in [
            MouseEventKind::Down(MouseButton::Left),
            MouseEventKind::Up(MouseButton::Left),
        ] {
            app.on_mouse(MouseEvent {
                kind,
                column: x,
                row: y,
                modifiers: KeyModifiers::NONE,
            });
        }
    };
    click(&mut app);
    assert!(
        app.git
            .current()
            .is_some_and(|(c, staged)| c.path == "scratch.txt" && !staged),
        "picked, not staged"
    );
    click(&mut app);
    assert!(
        app.git
            .status
            .staged
            .iter()
            .any(|c| c.path == "scratch.txt"),
        "the second click stages it: {}",
        app.status
    );
}

#[test]
fn the_lines_in_the_git_window_move_with_the_mouse_too() {
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    let (_td, mut app) = repo();
    source(&mut app);
    cursor_on(&mut app, "README.md");
    screen(&mut app, 120, 30);
    let drag = |app: &mut App, d: &Divider, by: i32| {
        let y = d.hit.y + 2;
        for (kind, x) in [
            (MouseEventKind::Down(MouseButton::Left), d.at),
            (
                MouseEventKind::Drag(MouseButton::Left),
                (i32::from(d.at) + by) as u16,
            ),
            (
                MouseEventKind::Up(MouseButton::Left),
                (i32::from(d.at) + by) as u16,
            ),
        ] {
            app.on_mouse(MouseEvent {
                kind,
                column: x,
                row: y,
                modifiers: KeyModifiers::NONE,
            });
        }
    };
    let find = |app: &App, halves: bool| {
        app.last_dividers
            .iter()
            .find(|d| matches!(d.moves, Moves::Halves { .. }) == halves)
            .cloned()
            .unwrap()
    };

    let halves = find(&app, true);
    drag(&mut app, &halves, 10);
    screen(&mut app, 120, 30);
    assert_eq!(find(&app, true).at, halves.at + 10, "the diff's halves");

    let list = find(&app, false);
    drag(&mut app, &list, -6);
    screen(&mut app, 120, 30);
    // The diff begins where the list's edge was dragged to, and fills what
    // the list gave up.
    let diff = app.git.diff_area.unwrap();
    assert_eq!(
        (diff.x, diff.right()),
        (list.at - 6, 120),
        "the list's edge"
    );
    assert!(app.git.list_cols.unwrap().1 <= diff.x);
}

/// Wait for the job running in the git window to finish. Half a minute at most,
/// since a machine that is only emulated can take that long over a push.
fn finish_job(app: &mut App) {
    for _ in 0..3000 {
        if app.poll_git_job() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("the job never finished: {}", app.status);
}

/// git, configured the way the repository fixture is, in a folder with no
/// repository in it yet: the identity a commit needs, and none of the
/// settings a machine's own config could bring.
fn quiet_git(dir: &Path) {
    for (key, value) in [
        ("user.email", "test@example.com"),
        ("user.name", "Test"),
        ("core.autocrlf", "false"),
        ("core.safecrlf", "false"),
        ("commit.gpgsign", "false"),
    ] {
        git_in(dir, &["config", key, value]);
    }
}

#[test]
fn a_project_with_no_repository_is_offered_one() {
    let (td, mut app) = fixture();
    source(&mut app);
    let labels: Vec<&str> = app.git.buttons().iter().map(|b| b.label()).collect();
    assert_eq!(labels, ["initialize", "publish", "clone"]);
    let out = joined(&mut app);
    assert!(out.contains("no git repository"), "{out}");
    assert!(out.contains("initialize"), "{out}");
    assert!(out.contains("make this folder a git repository"), "{out}");

    // The first button, pressed.
    app.on_key(k(KeyCode::Enter));
    assert!(app.git.repo.is_some(), "{}", app.status);
    assert!(td.path().join(".git").is_dir());
    assert!(
        app.git
            .status
            .unstaged
            .iter()
            .any(|c| c.path == "README.md"),
        "and the files are there to stage: {:?}",
        app.git.status.unstaged
    );
}

#[test]
fn publish_commits_what_there_is_and_pushes_it_to_an_address() {
    let (td, mut app) = fixture();
    git_in(td.path(), &["init", "--quiet", "--initial-branch=main"]);
    quiet_git(td.path());
    let remote = tempfile::tempdir().unwrap();
    let bare = remote.path().join("notes.git");
    git_in(
        remote.path(),
        &[
            "init",
            "--quiet",
            "--bare",
            "--initial-branch=main",
            "notes.git",
        ],
    );
    let url = bare.to_string_lossy().into_owned();

    // What Enter will do is said first.
    command_bar(&mut app);
    type_str(&mut app, &format!("publish {url}"));
    app.settle(None);
    let Mode::Bar(b) = &app.mode else {
        panic!("the bar is open")
    };
    let Some(Ok(plan)) = b.plan.clone() else {
        panic!("a plan: {:?}", b.plan)
    };
    assert!(plan.contains("commits every file as"), "{plan}");
    assert!(plan.contains(&url), "{plan}");
    app.on_key(k(KeyCode::Enter));
    finish_job(&mut app);

    let log = git_in(&bare, &["log", "--oneline", "main"]);
    assert!(log.contains("first commit"), "{log}: {}", app.status);
    let upstream = git_in(td.path(), &["rev-parse", "--abbrev-ref", "@{upstream}"]);
    assert_eq!(upstream.trim(), "origin/main", "and the branch follows it");
}

#[test]
fn publish_on_a_branch_with_a_remote_pushes_it_there() {
    let (td, mut app) = repo();
    let remote = tempfile::tempdir().unwrap();
    git_in(
        remote.path(),
        &["init", "--quiet", "--bare", "--initial-branch=main"],
    );
    let url = remote.path().to_string_lossy().into_owned();
    git_in(td.path(), &["remote", "add", "origin", &url]);
    source(&mut app);
    let publish = app
        .git
        .buttons()
        .iter()
        .position(|b| b.label() == "publish")
        .expect("a branch with no upstream can be published");
    for _ in 0..10 {
        app.on_key(k(KeyCode::Up));
    }
    for _ in 0..publish {
        app.on_key(k(KeyCode::Right));
    }
    app.on_key(k(KeyCode::Enter));
    finish_job(&mut app);
    let log = git_in(remote.path(), &["log", "--oneline", "main"]);
    assert!(log.contains("first"), "{log}: {}", app.status);
    let labels: Vec<&str> = app.git.buttons().iter().map(|b| b.label()).collect();
    assert!(
        labels.contains(&"push"),
        "now it has somewhere to push: {labels:?}"
    );
}

#[test]
fn publishing_says_every_step_it_will_take() {
    let (_td, app) = fixture();
    let words = ["https://example.com/me/notes.git".to_string()];
    let plan = app.plan_publish(&words).expect("an address is enough");
    assert_eq!(
        app.describe_publish(&plan),
        "makes this a git repository, commits every file as \"first commit\", \
         then pushes to https://example.com/me/notes.git"
    );
}

/// A repository with one commit in it, to clone.
fn upstream() -> (tempfile::TempDir, String) {
    let at = tempfile::tempdir().unwrap();
    let work = at.path().join("work");
    fs::create_dir(&work).unwrap();
    git_in(&work, &["init", "--quiet", "--initial-branch=main"]);
    quiet_git(&work);
    fs::write(work.join("hello.md"), "# Hello\n").unwrap();
    git_in(&work, &["add", "--all"]);
    git_in(&work, &["commit", "--quiet", "-m", "hello"]);
    git_in(
        at.path(),
        &["clone", "--quiet", "--bare", "work", "shared.git"],
    );
    let url = at.path().join("shared.git").to_string_lossy().into_owned();
    (at, url)
}

#[test]
fn clone_fills_an_empty_project() {
    let (_up, url) = upstream();
    let td = tempfile::tempdir().unwrap();
    let mut app = App::new(target(td.path(), None), Config::default(), None).unwrap();
    command(&mut app, &format!("clone {url}"));
    finish_job(&mut app);
    assert!(td.path().join("hello.md").is_file(), "{}", app.status);
    assert!(
        td.path().join(".git").is_dir(),
        "the project is the repository"
    );
    assert!(
        app.rows.iter().any(|r| r.name == "hello.md"),
        "and shows it"
    );
}

#[test]
fn clone_into_a_project_with_files_makes_a_folder_for_it() {
    let (_up, url) = upstream();
    let (td, mut app) = fixture();
    command(&mut app, &format!("clone {url}"));
    finish_job(&mut app);
    assert!(
        td.path().join("shared/hello.md").is_file(),
        "named for the repository: {}",
        app.status
    );
    assert!(
        !td.path().join(".git").exists(),
        "the project is left as it was"
    );
}

#[test]
fn clone_on_its_own_with_a_name_is_still_a_copy() {
    use crate::app::sentence::{Sentence, parse};
    assert!(matches!(
        parse("clone notes.md to ideas.md"),
        Sentence::Copy { .. }
    ));
    assert!(matches!(
        parse("clone https://github.com/me/notes"),
        Sentence::Clone { .. }
    ));
    assert!(matches!(parse("clone me/notes"), Sentence::Clone { .. }));
}

/// The branch checked out in the repository at `dir`.
fn head(dir: &Path) -> String {
    git_in(dir, &["rev-parse", "--abbrev-ref", "HEAD"])
        .trim()
        .to_string()
}

/// Into the branch list: drawn, so it has somewhere to be, then out to pick,
/// down, and Enter.
fn into_branches(app: &mut App) {
    screen(app, 100, 34);
    app.on_key(k(KeyCode::Esc));
    app.on_key(k(KeyCode::Down));
    app.on_key(k(KeyCode::Enter));
    assert!(
        app.git.entered && app.git.focus == GitFocus::Branches,
        "{}",
        app.status
    );
}

/// The branch list's cursor on `name`.
fn branch_cursor_on(app: &mut App, name: &str) {
    app.on_key(k(KeyCode::Home));
    for _ in 0..20 {
        if app.git.selected_branch().is_some_and(|b| b.name == name) {
            return;
        }
        app.on_key(k(KeyCode::Down));
    }
    panic!("no branch {name} in {:?}", app.git.branches);
}

#[test]
fn the_branch_list_makes_branches_and_switches_between_them() {
    let (td, mut app) = repo();
    source(&mut app);
    command(&mut app, "branch login");
    assert_eq!(head(td.path()), "login", "{}", app.status);
    assert_eq!(app.status, "switched to the new branch login");

    // Back to main from the list: Enter on it.
    into_branches(&mut app);
    branch_cursor_on(&mut app, "main");
    app.on_key(k(KeyCode::Enter));
    assert_eq!(head(td.path()), "main", "{}", app.status);
    assert_eq!(app.status, "switched to main");
    let out = screen(&mut app, 100, 34).join("\n");
    assert!(out.contains("* main"), "marked as checked out:\n{out}");

    // `n` makes one from anywhere in the window, through the bar.
    app.on_key(ch('n'));
    let Mode::Bar(b) = &app.mode else {
        panic!("the bar is open: {}", app.status)
    };
    assert_eq!(b.input, "*branch ");
    type_str(&mut app, "docs");
    app.on_key(k(KeyCode::Enter));
    assert_eq!(head(td.path()), "docs", "{}", app.status);
}

#[test]
fn d_deletes_a_branch_and_asks_again_for_one_with_commits_of_its_own() {
    let (td, mut app) = repo();
    git_in(td.path(), &["switch", "--quiet", "-c", "spike"]);
    git_in(td.path(), &["commit", "--quiet", "-am", "only on spike"]);
    git_in(td.path(), &["switch", "--quiet", "main"]);
    source(&mut app);
    into_branches(&mut app);
    branch_cursor_on(&mut app, "spike");
    app.on_key(ch('d'));
    let Mode::Confirm(c) = &app.mode else {
        panic!("asked first: {}", app.status)
    };
    assert!(
        c.message.contains("Delete the branch spike?"),
        "{}",
        c.message
    );
    app.on_key(ch('y'));
    let Mode::Confirm(c) = &app.mode else {
        panic!("and asked again: {}", app.status)
    };
    assert!(
        c.message.contains("commits on no other branch"),
        "{}",
        c.message
    );
    app.on_key(ch('y'));
    assert!(
        app.status.contains("deleted the branch spike"),
        "{}",
        app.status
    );
    let left = git_in(td.path(), &["branch", "--list", "spike"]);
    assert!(left.trim().is_empty(), "gone: {left}");
}

#[test]
fn the_branch_checked_out_cannot_be_deleted() {
    let (_td, mut app) = repo();
    source(&mut app);
    command(&mut app, "delete branch main");
    assert!(app.status.contains("checked out"), "{}", app.status);
    assert!(matches!(app.mode, Mode::Normal));
}

#[test]
fn a_branch_is_renamed_and_merged() {
    let (td, mut app) = repo();
    git_in(td.path(), &["switch", "--quiet", "-c", "login"]);
    fs::write(td.path().join("login.md"), "# Login\n").unwrap();
    git_in(td.path(), &["add", "login.md"]);
    git_in(td.path(), &["commit", "--quiet", "-m", "a login page"]);
    git_in(td.path(), &["switch", "--quiet", "main"]);
    source(&mut app);

    command(&mut app, "rename branch login to signin");
    assert!(
        app.status.contains("renamed login to signin"),
        "{}",
        app.status
    );
    assert!(app.git.branches.iter().any(|b| b.name == "signin"));

    // `R` opens the bar with the rename begun.
    into_branches(&mut app);
    branch_cursor_on(&mut app, "signin");
    app.on_key(ch('R'));
    let Mode::Bar(b) = &app.mode else {
        panic!("the bar is open")
    };
    assert_eq!(b.input, "*rename branch signin to ");
    app.on_key(k(KeyCode::Esc));

    // `m` merges it into main, asking first.
    into_branches(&mut app);
    branch_cursor_on(&mut app, "signin");
    app.on_key(ch('m'));
    let Mode::Confirm(c) = &app.mode else {
        panic!("asked first: {}", app.status)
    };
    assert!(
        c.message.contains("Merge signin into main?"),
        "{}",
        c.message
    );
    app.on_key(ch('y'));
    assert!(td.path().join("login.md").is_file(), "{}", app.status);
    let log = git_in(td.path(), &["log", "--oneline", "main"]);
    assert!(log.contains("a login page"), "{log}");
}

#[test]
fn switching_waits_until_every_file_is_saved() {
    let (td, mut app) = repo();
    git_in(td.path(), &["branch", "other"]);
    select(&mut app, "main.py");
    app.on_key(k(KeyCode::Enter));
    type_str(&mut app, "x");
    command(&mut app, "switch other");
    assert!(app.status.contains("save main.py first"), "{}", app.status);
    assert_eq!(head(td.path()), "main", "nothing switched");
}

#[test]
fn a_branch_only_on_a_remote_is_made_here_following_it() {
    let (td, mut app) = repo();
    let remote = tempfile::tempdir().unwrap();
    git_in(
        remote.path(),
        &["init", "--quiet", "--bare", "--initial-branch=main"],
    );
    let url = remote.path().to_string_lossy().into_owned();
    git_in(td.path(), &["remote", "add", "origin", &url]);
    git_in(
        td.path(),
        &["push", "--quiet", "origin", "main:main", "main:shared"],
    );
    git_in(td.path(), &["fetch", "--quiet", "origin"]);
    source(&mut app);
    into_branches(&mut app);
    branch_cursor_on(&mut app, "origin/shared");
    app.on_key(k(KeyCode::Enter));
    assert_eq!(head(td.path()), "shared", "{}", app.status);
    let upstream = git_in(td.path(), &["rev-parse", "--abbrev-ref", "@{upstream}"]);
    assert_eq!(upstream.trim(), "origin/shared");
}

#[test]
fn the_branch_commands_read_as_they_should() {
    use crate::app::sentence::{Sentence, parse};
    assert_eq!(
        parse("branch login from main"),
        Sentence::Branch {
            name: "login".into(),
            from: Some("main".into())
        }
    );
    assert_eq!(parse("switch to login"), Sentence::Switch("login".into()));
    assert_eq!(parse("checkout login"), Sentence::Switch("login".into()));
    assert!(
        matches!(parse("switch old with new"), Sentence::Replace { .. }),
        "still a replace"
    );
    assert_eq!(
        parse("delete branch login"),
        Sentence::DeleteBranch("login".into())
    );
    assert_eq!(
        parse("rename branch to signin"),
        Sentence::RenameBranch {
            from: None,
            to: "signin".into()
        }
    );
    assert_eq!(parse("merge login"), Sentence::Merge("login".into()));
}

#[test]
fn tab_finishes_a_branch_name() {
    let (td, mut app) = repo();
    git_in(td.path(), &["branch", "login-page"]);
    command_bar(&mut app);
    type_str(&mut app, "switch log");
    app.on_key(k(KeyCode::Tab));
    let Mode::Bar(b) = &app.mode else {
        panic!("the bar is open")
    };
    assert_eq!(b.input, "*switch login-page");
}
