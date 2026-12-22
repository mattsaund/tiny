//! The pages people read, held to what they are about.
//!
//! `docs/settings.md` has a row for every setting and every key, and
//! `docs/plugins.md` for everything a plugin can call. A default that changes
//! without changing there, or a call that never got there, fails the build. The
//! README and the manual page have tests of their own, beside what they show.

use std::fs;

use crate::config::keys::{Action, Keyboard, Keymap};
use crate::config::{Config, SyntaxTheme};
use crate::plugins::{Plugins, Snapshot};

/// A page, as it is on every system: git gives a Windows its line endings.
fn page(text: &str) -> String {
    text.replace("\r\n", "\n")
}

fn settings() -> String {
    page(include_str!("../docs/settings.md"))
}

fn plugins() -> String {
    page(include_str!("../docs/plugins.md"))
}

/// What is in a cell of a table, if that is code.
fn code(cell: Option<&str>) -> Option<&str> {
    cell?.trim().strip_prefix('`')?.strip_suffix('`')
}

/// The first two cells of every row that has code in both.
fn rows(page: &str) -> Vec<(&str, &str)> {
    page.lines()
        .filter_map(|line| {
            let mut cells = line.strip_prefix('|')?.split('|');
            Some((code(cells.next())?, code(cells.next())?))
        })
        .collect()
}

/// Every example in a page that is in `language`.
fn examples<'a>(page: &'a str, language: &str) -> Vec<&'a str> {
    page.split(&format!("```{language}\n"))
        .skip(1)
        .map(|after| after.split("```").next().unwrap())
        .collect()
}

#[test]
fn every_setting_and_every_key_is_on_the_settings_page_as_it_ships() {
    let page = settings();
    let shipped = Config::default();
    let mut there: Vec<(String, String)> = Config::settings_index()
        .iter()
        .map(|(name, _)| (name.to_string(), shipped.get(name).unwrap()))
        .collect();
    there.extend(Action::all().map(|action| {
        let keys = Keyboard::Standard.defaults(action);
        (action.name().to_string(), keys.to_string())
    }));
    let said: Vec<(String, String)> = rows(&page)
        .into_iter()
        .map(|(name, ships)| (name.to_string(), ships.to_string()))
        .collect();
    for row in &there {
        assert!(said.contains(row), "{row:?} is not on the page");
    }
    for row in &said {
        assert!(there.contains(row), "{row:?} is on the page and not so");
    }
}

#[test]
fn every_value_a_setting_takes_is_on_the_page() {
    let page = settings();
    for (name, _) in Config::settings_index() {
        for value in Config::values_of(name) {
            assert!(page.contains(&format!("`{value}`")), "{name}: {value}");
        }
    }
    assert!(page.contains(&format!("`{}`", SyntaxTheme::GithubLight.name())));
}

#[test]
fn the_example_on_the_settings_page_does_what_it_says() {
    let page = settings();
    let [example] = examples(&page, "toml")[..] else {
        panic!("one example");
    };
    let td = tempfile::tempdir().unwrap();
    let file = td.path().join("tiny.conf");
    fs::write(&file, example).unwrap();
    let (config, wrong) = Config::load_from(Some(&file));
    assert_eq!(wrong, None);
    assert_eq!(config.tab_width, 2);
    assert!(!config.hidden_files);
    assert_eq!(config.syntax_theme, SyntaxTheme::GithubLight);
    assert_eq!(config.theme.heading, "cyan bold");
    let map = Keymap::new(&config.keys, Keyboard::Standard);
    assert_eq!(map.spec(Action::EditorUndo), "ctrl+u");
    // And a list with a comma in it, as it is told there.
    let (_, after) = page.split_once("`search_ignore = \"").unwrap();
    let mut config = Config::default();
    config
        .set("search_ignore", after.split_once('"').unwrap().0)
        .unwrap();
    assert_eq!(config.search_ignore, ["old builds", "target"]);
}

#[test]
fn everything_a_plugin_can_call_is_on_the_plugins_page_and_in_the_readme() {
    let page = plugins();
    let readme = include_str!("../README.md");
    for name in Plugins::calls() {
        assert!(page.contains(&format!("| `tiny.{name}")), "{name}");
        assert!(readme.contains(&format!("`tiny.{name}")), "{name}");
    }
}

#[test]
fn the_plugins_on_the_page_and_in_the_readme_load_and_run() {
    let (page, readme) = (plugins(), page(include_str!("../README.md")));
    let td = tempfile::tempdir().unwrap();
    let all = [examples(&page, "lua"), examples(&readme, "lua")].concat();
    for (n, source) in all.iter().enumerate() {
        fs::write(td.path().join(format!("p{n}.lua")), source).unwrap();
    }
    let plugins = Plugins::load(td.path(), td.path(), &Config::default());
    let taken = "*words is a command of p0's already";
    assert_eq!(plugins.errors, [format!("p{}: {taken}", all.len() - 1)]);
    assert_eq!(plugins.loaded.len(), all.len());
    let asked = plugins.run("words", &[], Snapshot::default()).unwrap();
    assert!(asked.is_ok(), "with no file open: {asked:?}");
}
