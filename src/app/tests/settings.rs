//! The settings area and the keybinds window.
//!
//! Changing a value, seeing it take effect without a restart, writing it out,
//! and resetting it. The keybinds half also covers what a rebinding must not
//! break: a chord is not a movement, and an action cannot be left unreachable.

use super::*;
use crate::config::{Rgb, Shades, SyntaxTheme};

#[test]
fn the_settings_area_lists_every_setting_with_its_value() {
    let (_td, mut app) = fixture();
    settings(&mut app);
    assert!(matches!(app.mode, Mode::Settings(_)));
    let out = screen(&mut app, 100, 34).join("\n");
    assert!(out.contains("Settings"), "{out}");
    assert!(out.contains("tab_width"), "{out}");
    assert!(out.contains("browser_side"), "{out}");
    assert!(out.contains("left"), "values are shown:\n{out}");
}
#[test]
fn a_chord_is_not_a_movement_in_a_list() {
    let (_td, mut app) = fixture();
    settings(&mut app);
    app.on_key(ctrl('k'));
    let Mode::Settings(s) = &app.mode else {
        panic!("settings closed")
    };
    assert_eq!(s.selected, 0, "^K is a chord, not the letter k");
}

#[test]
fn the_settings_area_opens_on_its_buttons() {
    let (_td, mut app) = fixture();
    settings(&mut app);
    let out = screen(&mut app, 96, 40).join("\n");
    assert!(out.contains("[ Keybinds ]"), "{out}");
    assert!(out.contains("[ Plugins ]"), "{out}");
    assert!(out.contains("[ Update ]"), "{out}");
    assert!(out.contains("[ Reset ]"), "{out}");
    assert!(
        out.contains("tab_width"),
        "the settings are still there:\n{out}"
    );
}

#[test]
fn a_hint_is_shown_for_the_row_under_the_cursor_and_no_other() {
    let (_td, mut app) = fixture();
    settings(&mut app);
    settings_on(&mut app, "hidden_files");
    let out = screen(&mut app, 100, 40).join("\n");
    assert!(
        out.contains("dotfiles like .gitignore"),
        "the selected row says a word more:\n{out}"
    );
    assert!(!out.contains("spaces per Tab"), "the others do not:\n{out}");
    app.on_key(k(KeyCode::Down));
    let out = screen(&mut app, 100, 40).join("\n");
    assert!(
        out.contains("spaces per Tab"),
        "it follows the cursor:\n{out}"
    );
}

#[test]
fn the_plugins_button_opens_the_plugins_folder_and_keeps_the_settings_open() {
    let (td, mut app) = fixture();
    let folder = td.path().join("config-plugins");
    app.plugins_dir = Some(folder.clone());
    settings(&mut app);
    settings_button(&mut app, "Plugins");
    crate::files::media::opened::take();
    app.on_key(k(KeyCode::Enter));

    assert!(folder.is_dir(), "made, so there is somewhere to drop one");
    assert_eq!(
        crate::files::media::opened::take(),
        std::slice::from_ref(&folder),
        "and handed to the desktop's file manager"
    );
    assert!(matches!(app.mode, Mode::Settings(_)), "the settings stay");
    assert_eq!(
        app.status,
        format!("opened {}, 0 plugins loaded", folder.display())
    );
}

#[test]
fn a_long_value_never_runs_into_the_next_column() {
    let (_td, mut app) = fixture();
    settings(&mut app);
    let out = screen(&mut app, 100, 40).join("\n");
    let row = out
        .lines()
        .find(|l| l.contains("prose_extensions"))
        .unwrap_or_else(|| panic!("{out}"));
    assert!(
        row.contains('…'),
        "a dozen extensions are cut short:\n{row}"
    );
    assert!(!row.contains("asciidoc log"), "{row}");
}

#[test]
fn the_keybinds_button_opens_the_keybinds_window() {
    let (_td, mut app) = fixture();
    settings(&mut app);
    app.on_key(k(KeyCode::Enter));
    assert!(matches!(app.mode, Mode::Keybinds(_)));
    let out = screen(&mut app, 96, 40).join("\n");
    assert!(out.contains("Keybinds"), "{out}");
    assert!(out.contains("down"), "every action is listed:\n{out}");
    assert!(
        out.contains("ctrl+s"),
        "with the keys that reach it:\n{out}"
    );
}

#[test]
fn esc_from_the_keybinds_window_goes_back_to_the_settings() {
    let (_td, mut app) = fixture();
    settings(&mut app);
    app.on_key(k(KeyCode::Enter));
    app.on_key(k(KeyCode::Esc));
    assert!(
        matches!(app.mode, Mode::Settings(_)),
        "back where it was opened from, not out to the tree"
    );
}

#[test]
fn a_key_can_be_rebound_and_the_tree_answers_to_it() {
    let (_td, mut app) = fixture();
    keybinds_on(&mut app, Action::Down);
    app.on_key(k(KeyCode::Enter));
    assert!(matches!(&app.mode, Mode::Keybinds(kb) if kb.capturing));
    app.on_key(ch('z'));

    assert_eq!(app.config.keys.get("down").map(String::as_str), Some("z"));
    app.on_key(k(KeyCode::Esc));
    app.on_key(k(KeyCode::Esc));
    assert_eq!(app.selected, 0);
    app.on_key(ch('z'));
    assert_eq!(app.selected, 1, "z moves down now");
    app.on_key(ch('k'));
    assert_eq!(app.selected, 1, "and k does not");
}

#[test]
fn rebinding_takes_the_key_off_whatever_had_it() {
    let (_td, mut app) = fixture();
    keybinds_on(&mut app, Action::Down);
    app.on_key(k(KeyCode::Enter));
    app.on_key(ch('.')); // . was hidden_files

    assert!(
        app.status.contains("taken from hidden_files"),
        "{}",
        app.status
    );
    assert_eq!(
        app.keymap.spec(Action::HiddenFiles),
        "",
        "one key does one thing, and the window says so"
    );
    assert_eq!(app.config.keys.len(), 1, "one line in the file");

    // Put back, it gives back what it took.
    app.on_key(k(KeyCode::Delete));
    assert_eq!(app.keymap.spec(Action::HiddenFiles), ".");
    assert_eq!(app.status, "down back to down k");
}

#[test]
fn a_key_chosen_for_one_thing_can_be_taken_for_another() {
    let (_td, mut app) = fixture();
    keybinds_on(&mut app, Action::Down);
    app.on_key(k(KeyCode::Enter));
    app.on_key(ch('z'));
    app.on_key(k(KeyCode::Esc));
    app.on_key(k(KeyCode::Esc));
    keybinds_on(&mut app, Action::Up);
    app.on_key(k(KeyCode::Enter));
    app.on_key(ch('z'));
    assert_eq!(app.status, "up = z, taken from down");
    assert_eq!(app.keymap.spec(Action::Up), "z");
    assert_eq!(app.keymap.spec(Action::Down), "");

    // One that works everywhere would never have let a pane's have it.
    app.on_key(k(KeyCode::Enter));
    app.on_key(ctrl('s'));
    assert_eq!(app.status, "up = ctrl+s, taken from save");
    // Then what is put back has nothing to go back to.
    app.on_key(k(KeyCode::Esc));
    app.on_key(k(KeyCode::Esc));
    keybinds_on(&mut app, Action::Save);
    app.on_key(k(KeyCode::Delete));
    assert_eq!(app.status, "save has no key, ctrl+s is taken");
}

#[test]
fn delete_puts_one_binding_back() {
    let (_td, mut app) = fixture();
    keybinds_on(&mut app, Action::Down);
    app.on_key(k(KeyCode::Enter));
    app.on_key(ch('z'));
    assert!(app.config.keys.contains_key("down"));

    app.on_key(k(KeyCode::Delete));
    assert!(
        !app.config.keys.contains_key("down"),
        "the override is gone, not set back to the same value"
    );
    assert_eq!(app.keymap.spec(Action::Down), "down k");
}

#[test]
fn binding_a_key_back_to_its_default_drops_the_override() {
    let (_td, mut app) = fixture();
    keybinds_on(&mut app, Action::HiddenFiles);
    app.on_key(k(KeyCode::Enter));
    app.on_key(ch('.'));
    assert!(
        app.config.keys.is_empty(),
        "the config only holds what actually changed"
    );
}

#[test]
fn resetting_the_keybinds_asks_first_and_then_restores_them() {
    let (_td, mut app) = fixture();
    keybinds_on(&mut app, Action::Down);
    app.on_key(k(KeyCode::Enter));
    app.on_key(ch('z'));

    // Back up to the reset button.
    app.on_key(ch('I'));
    app.on_key(k(KeyCode::Enter));
    assert!(
        joined(&mut app).contains("back to what tiny ships with"),
        "asks"
    );
    app.on_key(ch('n'));
    assert!(app.config.keys.contains_key("down"), "n backed out");

    app.on_key(k(KeyCode::Enter));
    app.on_key(ch('y'));
    assert!(app.config.keys.is_empty(), "y put them all back");
    assert!(
        matches!(app.mode, Mode::Keybinds(_)),
        "and left the window open"
    );
}

#[test]
fn resetting_the_settings_asks_first_and_then_restores_them() {
    let (_td, mut app) = fixture_with(Config::default());
    command(&mut app, "set tab_width 7");
    assert_eq!(app.config.tab_width, 7);

    settings(&mut app);
    settings_button(&mut app, "Reset");
    app.on_key(k(KeyCode::Enter));
    assert!(
        joined(&mut app).contains("Reset 1 setting"),
        "{}",
        app.status
    );
    app.on_key(ch('n'));
    assert_eq!(app.config.tab_width, 7, "n backed out");

    settings_button(&mut app, "Reset");
    app.on_key(k(KeyCode::Enter));
    app.on_key(ch('y'));
    assert_eq!(app.config.tab_width, 4, "back to the shipped value");
    assert!(matches!(app.mode, Mode::Settings(_)), "and stayed open");
}

#[test]
fn the_two_resets_do_not_touch_each_other() {
    let (_td, mut app) = fixture();
    command(&mut app, "set tab_width 7");
    keybinds_on(&mut app, Action::Down);
    app.on_key(k(KeyCode::Enter));
    app.on_key(ch('z'));

    // Reset the keys: the setting survives.
    app.on_key(ch('I'));
    app.on_key(k(KeyCode::Enter));
    app.on_key(ch('y'));
    assert!(app.config.keys.is_empty());
    assert_eq!(app.config.tab_width, 7, "a setting is not a keybinding");

    // And the other way round.
    keybinds_on(&mut app, Action::Down);
    app.on_key(k(KeyCode::Enter));
    app.on_key(ch('z'));
    app.on_key(k(KeyCode::Esc));
    settings_button(&mut app, "Reset");
    app.on_key(k(KeyCode::Enter));
    app.on_key(ch('y'));
    assert_eq!(app.config.tab_width, 4);
    assert!(
        app.config.keys.contains_key("down"),
        "a keybinding is not a setting"
    );
}

#[test]
fn resetting_when_nothing_has_changed_says_so() {
    let (_td, mut app) = fixture_with(Config::default());
    settings(&mut app);
    settings_button(&mut app, "Reset");
    app.on_key(k(KeyCode::Enter));
    assert!(app.status.contains("already"), "{}", app.status);
    assert!(matches!(app.mode, Mode::Settings(_)), "nothing to confirm");
}

#[test]
fn a_rebinding_from_the_config_file_is_what_the_keys_do() {
    let td = tempfile::tempdir().unwrap();
    build(td.path());
    let mut cfg = Config::default();
    cfg.keys.insert("down".into(), "z".into());
    let mut app = App::new(target(td.path(), None), cfg, None).unwrap();

    app.on_key(ch('z'));
    assert_eq!(app.selected, 1, "the file said z, so z it is");
}

#[test]
fn a_setting_can_be_changed_from_the_settings_area() {
    let (_td, mut app) = fixture();
    settings(&mut app);
    settings_on(&mut app, "tab_width");
    app.on_key(k(KeyCode::Enter));

    // The field is prefilled with the current value.
    app.on_key(k(KeyCode::Backspace));
    type_str(&mut app, "7");
    app.on_key(k(KeyCode::Enter));
    assert_eq!(app.config.tab_width, 7, "status was: {}", app.status);
}

#[test]
fn escape_while_editing_a_setting_leaves_it_alone() {
    let (_td, mut app) = fixture();
    settings(&mut app);
    // Onto tab_width, the same row the test above changes.
    settings_on(&mut app, "tab_width");
    app.on_key(k(KeyCode::Enter));
    app.on_key(k(KeyCode::Backspace));
    type_str(&mut app, "9");
    app.on_key(k(KeyCode::Esc));
    assert_eq!(app.config.tab_width, 4);
    assert!(matches!(app.mode, Mode::Settings(_)), "still in settings");
}

#[test]
fn the_settings_area_can_be_opened_by_command_too() {
    let (_td, mut app) = fixture();
    command(&mut app, "config");
    assert!(matches!(app.mode, Mode::Settings(_)));
}

#[test]
fn a_syntax_theme_that_does_not_exist_says_so() {
    let (_td, mut app) = fixture();
    command(&mut app, "set syntax_theme solarized");
    assert!(
        app.status.contains("unknown syntax_theme `solarized`"),
        "rather than quietly drawing in another one: {}",
        app.status
    );
    // By the name it had before, too, and said by the one it has now.
    command(&mut app, "set syntax_theme InspiredGitHub");
    assert_eq!(app.config.syntax_theme, SyntaxTheme::GithubLight);
    assert_eq!(app.status, "syntax_theme = github-light");
    assert_eq!(
        completed(&mut app, "set syntax_theme mo"),
        "set syntax_theme mocha-dark"
    );
}

#[test]
fn what_a_setting_is_now_is_what_is_said_of_it() {
    let (_td, mut app) = fixture();
    command(&mut app, "set tab_width to 99");
    assert_eq!(app.status, "tab_width = 16", "as far as it goes");
    command(&mut app, "set line_marks off");
    assert_eq!(app.status, "line_marks = false");
    command(&mut app, "set search_ignore .venv, target/");
    assert_eq!(app.status, "search_ignore = .venv target");
    command(&mut app, "set theme.heading bold purple");
    assert!(app.status.contains("`purple`"), "{}", app.status);
    assert_eq!(app.config.theme.heading, "bold");

    settings(&mut app);
    settings_on(&mut app, "browser_width");
    app.on_key(k(KeyCode::Enter));
    for _ in 0..10 {
        app.on_key(k(KeyCode::Backspace));
    }
    type_str(&mut app, "0.99");
    app.on_key(k(KeyCode::Enter));
    assert_eq!(app.status, "browser_width = 0.60");
}

#[test]
fn code_is_in_colors_that_can_be_read_on_what_is_behind_it() {
    let (td, mut app) = fixture();
    fs::write(td.path().join("a.rs"), "// a comment\nfn main() {}\n").unwrap();
    app.open_path(&td.path().join("a.rs"));
    let faintest = |app: &mut App, behind: Rgb| {
        let mut t = Terminal::new(TestBackend::new(100, 20)).unwrap();
        t.draw(|f| crate::ui::draw(f, app)).unwrap();
        let cells = &t.backend().buffer().content;
        let colors = cells.iter().filter_map(|cell| match cell.fg {
            Color::Rgb(r, g, b) => Some(Rgb(r, g, b).contrast(behind)),
            _ => None,
        });
        colors.fold(f32::MAX, f32::min)
    };
    let on = |color| Shades {
        background: Some(color),
        ..Shades::default()
    };
    let white = Rgb(255, 255, 255);
    assert!(faintest(&mut app, white) < 2.0, "made for a dark screen");
    assert!(app.set_shades(on(white)), "something is drawn differently");
    assert!(faintest(&mut app, white) >= 4.5);
    assert!(!app.set_shades(on(white)), "and then nothing more is");

    // It can go back while tiny is open.
    let night = Rgb(30, 30, 46);
    assert!(app.set_shades(on(night)));
    assert!(faintest(&mut app, night) >= 3.0);

    // One somebody has chosen is what it is, on anything.
    command(&mut app, "set syntax_theme mocha-dark");
    let chosen = faintest(&mut app, white);
    app.set_shades(on(white));
    assert_eq!(faintest(&mut app, white), chosen);
}

#[test]
fn saving_the_settings_leaves_the_rest_of_the_file_as_it_was() {
    let (td, mut app) = fixture();
    let conf = td.path().join("tiny.conf");
    fs::write(
        &conf,
        "# mine\ntab_width = 4 # four\n\n[keys]\n# down = \"n\"\n",
    )
    .unwrap();
    app.config = Config::load_from(Some(&conf)).0;
    app.config_path = Some(conf.clone());
    settings(&mut app);
    settings_on(&mut app, "tab_width");
    app.on_key(k(KeyCode::Enter));
    app.on_key(k(KeyCode::Backspace));
    type_str(&mut app, "2");
    app.on_key(ctrl('s'));
    assert!(app.status.starts_with("wrote "), "{}", app.status);
    assert_eq!(
        fs::read_to_string(&conf).unwrap(),
        "# mine\ntab_width = 2 # four\n\n[keys]\n# down = \"n\"\n"
    );
}

#[test]
fn a_syntax_theme_typed_wrong_in_settings_is_refused_and_said() {
    let (_td, mut app) = fixture();
    settings(&mut app);
    settings_on(&mut app, "syntax_theme");
    app.on_key(k(KeyCode::Enter));
    for _ in 0..40 {
        app.on_key(k(KeyCode::Backspace));
    }
    type_str(&mut app, "solarized");
    app.on_key(k(KeyCode::Enter));
    assert!(
        app.status.contains("unknown syntax_theme `solarized`"),
        "said, not overwritten with the value: {}",
        app.status
    );
    assert_eq!(
        app.config.syntax_theme,
        SyntaxTheme::Auto,
        "and never taken, so never saved"
    );
}
