//! `tiny.conf`: what a file says, and changing one without disturbing it.
//!
//! # A mistake costs the line it is in
//!
//! People type this file, so it has mistakes in it. Each thing it says is taken
//! by itself: a value that is none leaves that one setting as it ships, and is
//! named on the status line with the line it is on. The rest counts as it did.
//!
//! What stands after the `=` is read the way `*set` reads it, so everything that
//! can be typed there can be written here. TOML wants a word in quotes and knows
//! only `true` and `false`. `glyphs = ascii` and `borders = off` are no mistakes
//! to tiny.
//!
//! # Changed where it stands
//!
//! Saving changes the lines that say something else than tiny does, and no
//! others: the comments, the order and whatever is not understood stay. What is
//! left is read back and has to say what was asked for. If it does not, a file
//! with a mistake in it is left alone, and one without is written anew.
//!
//! # A new one says nothing
//!
//! The file tiny makes when there is none has every setting in it with what it
//! ships as, behind a `#`. So it shows what there is to set, and a setting
//! nobody has touched is whatever the tiny that reads it ships with.
//!
//! Until 0.9.7 it said all of them outright, which made a choice of every
//! default there was. Those that have changed since are in [`give_way`].

use std::fs;
use std::ops::Range;
use std::path::Path;

use anyhow::{Result, anyhow};
use toml::Spanned;
use toml::de::{DeTable, DeValue};

use crate::files;

use super::keys::{self, Action, Keyboard, Keymap};
use super::keyspec::Key;
use super::{CONF_NAME, Config, Kind, SEARCH_IGNORE, SyntaxTheme, current_name};

/// What `tree_width` was set to unless it had been changed, until 0.8.1.
const OLD_TREE_WIDTH: f64 = 0.30;

/// What `search_ignore` was until then.
const OLD_SEARCH_IGNORE: &[&str] = &[".git", "target", "node_modules", ".venv", "__pycache__"];

/// What `syntax_theme` was until 0.9.7. Chosen, it is written as `ocean-dark`
/// now, so in a file this is always the default from before.
const OLD_SYNTAX_THEME: &str = "base16-ocean.dark";

/// Settings older files have that mean nothing any more: ones that are gone, and
/// ones nobody had chosen, see [`give_way`]. Beside them, the keys that are gone,
/// which [`keys`] knows.
const PASSED_OVER: &[&str] = &[
    "show_hidden",
    "tree_width",
    // Where tiny opened when the folder it was started in was gone, which is
    // the home folder now as it was then.
    "default_root",
    // The map's, gone in 0.9.0.
    "theme.map_in",
    "theme.map_out",
    // From before the first release.
    "graph_max_ambiguity",
    "max_search_results",
    "search_position",
    "starter_readme",
    "status_position",
];

/// How a file tiny makes begins.
const HEADING: &str = concat!(
    "# tiny's settings, each as it is until you change it. Take the # from the front\n",
    "# of a line and change it here, or change it in tiny with *config and save it\n",
    "# with Ctrl+S. What they all do:\n# ",
    env!("CARGO_PKG_REPOSITORY"),
    "/blob/main/docs/settings.md\n",
);

/// What it says over the keys.
const KEYS_HEADING: &str = "\
# Keys of your own, by the names under Keybinds in the settings. For more than
# one, put a space between them.
";

/// How the lines of a file tiny makes end. Notepad could not tell where one did
/// without the first half, until 2018.
const NEWLINE: &str = if cfg!(windows) { "\r\n" } else { "\n" };

/// One thing a file says.
struct Said<'a> {
    /// What it is about, its section's name before it: `theme.text`,
    /// `keys.editor.undo`.
    name: String,
    /// Where the last part of that name stands.
    key: Range<usize>,
    value: &'a Spanned<DeValue<'a>>,
}

/// Everything in `table`, and in the tables in it.
fn sayings<'a>(table: &'a DeTable<'a>) -> Vec<Said<'a>> {
    fn add<'a>(table: &'a DeTable<'a>, before: &str, all: &mut Vec<Said<'a>>) {
        for (key, value) in table {
            let name = format!("{before}{}", key.get_ref());
            match value.get_ref() {
                DeValue::Table(inner) => add(inner, &format!("{name}."), all),
                _ => all.push(Said {
                    name,
                    key: key.span(),
                    value,
                }),
            }
        }
    }
    let mut all = Vec::new();
    add(table, "", &mut all);
    all
}

/// What `name` is called now, in whichever section it is.
fn called_now(name: &str) -> String {
    match name.strip_prefix("keys.") {
        Some(action) => format!("keys.{}", keys::current_name(action)),
        None => current_name(name).to_string(),
    }
}

/// Whether what a file says about `name` is not looked at.
fn passed_over(name: &str) -> bool {
    PASSED_OVER.contains(&name) || name.strip_prefix("keys.").is_some_and(keys::is_retired)
}

/// One value, as it would be typed into `*set`: what is in the quotes, or
/// without any, what is there.
fn typed(text: &str, value: &Spanned<DeValue>) -> Result<String> {
    let there = text[value.span()].trim();
    match value.get_ref() {
        DeValue::String(s) if there.starts_with(['"', '\'']) => Ok(s.to_string()),
        DeValue::Array(_) | DeValue::Table(_) => Err(anyhow!("a list in a list")),
        _ => Ok(there.to_string()),
    }
}

/// Take what `said` says about `name` into `config`. An error can leave some of
/// it taken: the words of a color or a key that do mean something.
fn take(config: &mut Config, name: &str, text: &str, said: &Said) -> Result<()> {
    let words = match said.value.get_ref() {
        DeValue::Array(_) if !extent(text, said.value.span()).1 => {
            return Err(anyhow!("a list without an end"));
        }
        DeValue::Array(items) => items
            .iter()
            .map(|item| typed(text, item))
            .collect::<Result<Vec<_>>>()?,
        _ => vec![typed(text, said.value)?],
    };
    if let Some(action) = name.strip_prefix("keys.") {
        return take_key(config, action, &words.join(" "));
    }
    // As they are, where `*set` has to take them apart.
    if name == "search_ignore" && matches!(said.value.get_ref(), DeValue::Array(_)) {
        config.search_ignore = words;
        return Ok(());
    }
    let value = words.join(" ");
    let done = config.set(name, &value);
    if let Some(spec) = name
        .strip_prefix("theme.")
        .and_then(|n| config.theme.spec_mut(n))
    {
        *spec = value;
    }
    done
}

/// Take `spec` for the keys of an action.
fn take_key(config: &mut Config, action: &str, spec: &str) -> Result<()> {
    if Action::from_name(action).is_none() {
        return Err(anyhow!("nothing is called `{action}`"));
    }
    let (good, wrong): (Vec<&str>, Vec<&str>) = spec
        .split_whitespace()
        .partition(|word| Key::parse(word).is_some());
    // One without any is no key at all, and asked for. One with only mistakes is
    // the shipped ones.
    if !good.is_empty() || wrong.is_empty() {
        config.keys.insert(action.to_string(), good.join(" "));
    }
    match wrong.first() {
        Some(word) => Err(anyhow!("`{word}` is not a key")),
        None => Ok(()),
    }
}

/// The keys chosen for two things at once, of which only one can have them.
fn chosen_twice(config: &Config, said: &[Said]) -> Vec<(usize, String)> {
    let map = Keymap::new(&config.keys, Keyboard::default());
    let line_of = |action: Action| {
        let is = |one: &&Said| called_now(&one.name).strip_prefix("keys.") == Some(action.name());
        said.iter().find(is).map_or(0, |one| one.key.start)
    };
    let mut twice = Vec::new();
    for (i, action) in Action::all().enumerate() {
        for key in map.keys(action) {
            for other in map.clashes(action, key) {
                if Action::all().position(|a| a == other) > Some(i) {
                    let at = line_of(action).max(line_of(other));
                    let (one, two) = (action.name(), other.name());
                    twice.push((at, format!("`{key}` is both {one} and {two}")));
                }
            }
        }
    }
    twice
}

/// What `text` comes to, and what is wrong with it: where, and what.
fn understand(text: &str) -> (Config, Vec<(usize, String)>) {
    let (document, errors) = DeTable::parse_recoverable(text);
    let said = sayings(document.get_ref());
    let says = |name: &str| said.iter().any(|s| s.name == name);
    let mut config = Config::default();
    let mut wrong = Vec::new();
    for one in &said {
        let name = &called_now(&one.name);
        // A name from before beside the one it has now is what was there first.
        if passed_over(&one.name) || (*name != one.name && says(name)) {
            continue;
        }
        // One with nothing to it, the reader has something to say about.
        if text[one.value.span()].trim().is_empty() {
            continue;
        }
        if let Err(e) = take(&mut config, name, text, one) {
            wrong.push((one.key.start, format!("{e:#}")));
        }
    }
    // What TOML minds, but not in a value: that has been taken, or something has
    // been said about it.
    for error in errors {
        let at = error.span().map_or(0, |span| span.start);
        let settled = said.iter().any(|one| {
            let value = one.value.span();
            !value.is_empty() && value.start <= at && at <= value.end
        });
        if !settled {
            wrong.push((at, error.message().to_string()));
        }
    }
    wrong.extend(chosen_twice(&config, &said));
    wrong.sort();
    give_way(&mut config, &said, text);
    (config.sanitized(), wrong)
}

/// Let go of what an older tiny wrote for want of anything better.
///
/// It wrote every setting into the first file it made, so a default that has
/// changed is in every file that was made before it. A line that says the old
/// one is not a choice anybody made:
///
/// - `tree_width` was one setting for the browser and the git window's list,
///   until 0.8.1 gave the browser less room than the list. A value set by hand
///   stays, for both, as it was.
/// - `search_ignore` was a shorter list, and one that is exactly it is the
///   longer one now.
/// - `show_hidden` was off unless turned on, and `hidden_files` is on, so what it
///   says is not looked at.
/// - `syntax_theme` was the dark one on every background, until 0.9.7.
fn give_way(config: &mut Config, said: &[Said], text: &str) {
    let find = |name: &str| said.iter().find(|one| one.name == name);
    let says = |name: &str| typed(text, find(name)?.value).ok();
    let old = says("tree_width")
        .and_then(|width| width.parse::<f64>().ok())
        .filter(|width| (width - OLD_TREE_WIDTH).abs() > 0.001);
    if let Some(old) = old {
        if find("browser_width").is_none() {
            config.browser_width = old as f32;
        }
        if find("git_width").is_none() {
            config.git_width = old as f32;
        }
    }
    if config.search_ignore == OLD_SEARCH_IGNORE {
        config.search_ignore = SEARCH_IGNORE.iter().map(|s| s.to_string()).collect();
    }
    if says("syntax_theme").as_deref() == Some(OLD_SYNTAX_THEME) {
        config.syntax_theme = SyntaxTheme::default();
    }
}

/// What is wrong with a file, for the status line: the first of it, and where.
fn complaint(text: &str, wrong: &[(usize, String)]) -> Option<String> {
    let (at, what) = wrong.first()?;
    let line = text[..*at].matches('\n').count() + 1;
    let more = match wrong.len() {
        1 => String::new(),
        n => format!(" (and {} more)", n - 1),
    };
    Some(format!("{CONF_NAME} line {line}: {what}{more}"))
}

/// The settings in the file at `path`, with what is wrong with it, if anything.
pub(super) fn read(path: &Path) -> (Config, Option<String>) {
    match fs::read(path) {
        Ok(bytes) => {
            // A comment in the letters of an older system is still a comment.
            let text = String::from_utf8_lossy(&bytes);
            let (config, wrong) = understand(&text);
            let complaint = complaint(&text, &wrong);
            (config, complaint)
        }
        Err(e) => (
            Config::default(),
            Some(format!("{CONF_NAME}: {e} (using defaults)")),
        ),
    }
}

/// Have the file at `path` say what `config` does, changing no more of it than
/// that takes, and making it where there is none.
pub(super) fn save(path: &Path, config: &Config) -> Result<()> {
    let there = match fs::read(path) {
        Ok(bytes) => {
            let text = String::from_utf8(bytes);
            Some(text.map_err(|_| anyhow!("not saved, {CONF_NAME} is not in UTF-8"))?)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    let text = match &there {
        Some(text) => change(text, config)?,
        None => change(&shipped(), config)?,
    };
    if there.as_ref() != Some(&text) {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        files::write(path, &text)?;
    }
    Ok(())
}

/// `text`, saying what `config` does.
fn change(text: &str, config: &Config) -> Result<String> {
    let (now, wrong) = understand(text);
    let mut out = text.to_string();
    for (name, value) in differences(&now, config) {
        out = put(&out, &name, value.as_deref());
    }
    if differences(&understand(&out).0, config).is_empty() {
        return Ok(out);
    }
    match complaint(text, &wrong) {
        Some(complaint) => Err(anyhow!("not saved, {complaint}")),
        // Said in some way a line cannot be added to.
        None => change(&shipped(), config),
    }
}

/// What `config` says that `now` does not, as it is written in a file. `None` is
/// a key that is back to the shipped one, so its line goes.
fn differences(now: &Config, config: &Config) -> Vec<(String, Option<String>)> {
    let mut all: Vec<_> = Config::settings_index()
        .iter()
        .filter(|(name, _)| now.get(name) != config.get(name))
        .map(|(name, _)| (name.to_string(), Some(written(config, name))))
        .collect();
    for action in now.keys.keys().chain(config.keys.keys()) {
        let name = format!("keys.{action}");
        let keys = config.keys.get(action);
        if now.keys.get(action) != keys && all.iter().all(|(n, _)| *n != name) {
            all.push((name, keys.map(|keys| quoted(keys))));
        }
    }
    all
}

/// The value of a setting, as TOML has it.
fn written(config: &Config, name: &str) -> String {
    let list = |words: &[String]| {
        let words: Vec<String> = words.iter().map(|word| quoted(word)).collect();
        format!("[{}]", words.join(", "))
    };
    let value = config.get(name).unwrap_or_default();
    match Config::kind_of(name) {
        Kind::Switch | Kind::Number => value,
        Kind::List if name == "search_ignore" => list(&config.search_ignore),
        Kind::List => list(&config.prose_extensions),
        Kind::Text => quoted(&value),
    }
}

/// `word` in quotes, with what may not stand in them said another way.
fn quoted(word: &str) -> String {
    let mut out = String::from('"');
    for c in word.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            c if c.is_control() => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The file tiny makes: everything there is to set, and none of it said.
fn shipped() -> String {
    let config = Config::default();
    let line = |name: &str, hint: &str| {
        let short = name.strip_prefix("theme.").unwrap_or(name);
        let says = format!("# {short} = {}", written(&config, name));
        match hint {
            "" => format!("{says}\n"),
            hint => format!("{says:<33} # {hint}\n"),
        }
    };
    let (theme, top): (Vec<_>, Vec<_>) = Config::settings_index()
        .iter()
        .partition(|(name, _)| name.starts_with("theme."));
    let lines =
        |rows: Vec<&(&str, &str)>| -> String { rows.iter().map(|(n, h)| line(n, h)).collect() };
    let text = format!(
        "{HEADING}\n{}\n[theme]\n{}\n{KEYS_HEADING}[keys]\n# down = \"down z\"\n",
        lines(top),
        lines(theme)
    );
    text.replace('\n', NEWLINE)
}

/// `text` with the setting `name` said to be `value`: where it is said now, or
/// where a line has it behind a `#`, or else at the end of its section.
/// Without a `value`, with nothing said about it.
fn put(text: &str, name: &str, value: Option<&str>) -> String {
    let (document, _) = DeTable::parse_recoverable(text);
    let said = sayings(document.get_ref());
    let (section, short) = match name.split_once('.') {
        Some((section @ ("theme" | "keys"), short)) => (section, short),
        _ => ("", name),
    };
    let lines = section_of(text, section);
    let with = |range: Range<usize>, what: &str| {
        format!("{}{what}{}", &text[..range.start], &text[range.end..])
    };
    let by_its_name = said.iter().find(|one| one.name == name);
    let there = by_its_name.or_else(|| {
        said.iter()
            .find(|one| called_now(&one.name) == name && !passed_over(&one.name))
    });
    if let Some(one) = there {
        let (at, _) = extent(text, one.value.span());
        let line = text[..one.key.start].rfind('\n').map_or(0, |i| i + 1);
        return match value {
            Some(value) if one.name == name => with(at, value),
            // By the name it has now, too.
            Some(value) => {
                let indent = text[line..].len() - text[line..].trim_start().len();
                let inside = lines.is_some_and(|lines| lines.contains(&line));
                let name = if inside {
                    bare(short)
                } else {
                    name.to_string()
                };
                with(line + indent..at.end, &format!("{name} = {value}"))
            }
            None => {
                let end = text[at.end..]
                    .find('\n')
                    .map_or(text.len(), |i| at.end + i + 1);
                with(line..end, "")
            }
        };
    }
    let Some(value) = value else {
        return text.to_string();
    };
    let newline = match text.contains('\n') {
        true if text.contains("\r\n") => "\r\n",
        true => "\n",
        false => NEWLINE,
    };
    let Some(lines) = lines else {
        // With no such section, but some of it said elsewhere by the whole
        // name, this goes there too: a section as well would be one too many.
        if said
            .iter()
            .any(|one| one.name.starts_with(&format!("{section}.")))
        {
            let top = section_of(text, "").unwrap_or(0..0);
            return add(text, top, &format!("{name} = {value}"), newline);
        }
        let gap = if text.is_empty() || text.ends_with('\n') {
            ""
        } else {
            newline
        };
        let space = if text.trim().is_empty() { "" } else { newline };
        let name = bare(short);
        return format!("{text}{gap}{space}[{section}]{newline}{name} = {value}{newline}");
    };
    let mut at = lines.start;
    for line in text[lines.clone()].split_inclusive('\n') {
        if let Some(says) = behind_a_hash(line, short) {
            let from = at + (line.len() - line.trim_start().len());
            let says = (from + says.start)..(from + says.end);
            // Its name stands as it did, and what comes after the value.
            let kept = text[from + 1..says.start].trim_start();
            return with(from..says.end, &format!("{kept}{value}"));
        }
        at += line.len();
    }
    add(text, lines, &format!("{} = {value}", bare(short)), newline)
}

/// Where a value really stands in `text`, which the reader says is `at`, and
/// whether it has an end.
///
/// A list that has lost its `]` goes on to the next one in the file, over settings
/// and sections that are no part of it. A text in three quotes goes on to the end of
/// the file without the last of them. Such a value ends with the last line that is
/// its own.
fn extent(text: &str, at: Range<usize>) -> (Range<usize>, bool) {
    let value = &text[at.clone()];
    let closed = match value.get(..3) {
        Some(quotes @ ("\"\"\"" | "'''")) => value[3..].ends_with(quotes),
        _ => !value.starts_with('[') || value.ends_with(']'),
    };
    let sets_something = |line: &str| !DeTable::parse_recoverable(line).0.get_ref().is_empty();
    let (mut from, mut end) = (0, 0);
    for (n, line) in value.split_inclusive('\n').enumerate() {
        if n > 0 && sets_something(line) {
            return (at.start..at.start + end, false);
        }
        let words = line.trim();
        if n == 0 || !(words.is_empty() || words.starts_with('#')) {
            end = from + line.trim_end().len();
        }
        from += line.len();
    }
    match closed {
        true => (at, true),
        false => (at.start..at.start + end, false),
    }
}

/// A name as it is written in its section. One with a dot in it is in quotes,
/// for a tiny from before 0.9.7, which took it for two.
fn bare(name: &str) -> String {
    if name.contains('.') {
        quoted(name)
    } else {
        name.to_string()
    }
}

/// Where the lines of a section are, without the one that names it. The top,
/// which has no name, is always there.
fn section_of(text: &str, section: &str) -> Option<Range<usize>> {
    let named = format!("[{section}]");
    let mut start = section.is_empty().then_some(0);
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        if line.trim_start().starts_with('[') {
            if let Some(start) = start {
                return Some(start..at);
            }
            let says: String = line.split('#').next()?.split_whitespace().collect();
            start = (says == named).then_some(at + line.len());
        }
        at += line.len();
    }
    start.map(|start| start..at)
}

/// Where the value is in `line`, if it is `name` and a value behind a `#`,
/// counted from the `#`.
fn behind_a_hash(line: &str, name: &str) -> Option<Range<usize>> {
    let says = line.trim_start().strip_prefix('#')?;
    let (document, _) = DeTable::parse_recoverable(says);
    let said = sayings(document.get_ref());
    let one = said.first().filter(|one| one.name == name)?;
    let value = one.value.span();
    (!value.is_empty()).then(|| value.start + 1..value.end + 1)
}

/// `text` with `line` at the end of the `section`, ahead of the blank lines
/// before the next.
fn add(text: &str, section: Range<usize>, line: &str, newline: &str) -> String {
    let there = &text[section.clone()];
    let (before, after) = text.split_at(section.start + there.trim_end().len());
    let first = before.is_empty() || before.ends_with('\n');
    let gap = if first { "" } else { newline };
    // What comes next goes on where it did, with a blank line before it.
    let end = match after {
        "" => newline.to_string(),
        next if !first => next.to_string(),
        next if next.starts_with(['\r', '\n']) => format!("{newline}{next}"),
        next => format!("{newline}{newline}{next}"),
    };
    format!("{before}{gap}{line}{end}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Colors, GlyphSet, Side};

    /// What a file holding `text` comes to, and what is said of it.
    fn reading(text: &str) -> (Config, Option<String>) {
        let td = tempfile::tempdir().unwrap();
        let path = td.path().join(CONF_NAME);
        fs::write(&path, text).unwrap();
        read(&path)
    }

    /// The same, of a file that is as it should be.
    fn saying(text: &str) -> Config {
        let (config, wrong) = reading(text);
        assert_eq!(wrong, None, "{text}");
        config
    }

    /// `text` once `changes` have been made to what it says, and saved.
    fn saved(text: &str, changes: &[(&str, &str)]) -> String {
        let mut config = reading(text).0;
        for (name, value) in changes {
            match name.strip_prefix("keys.") {
                Some(action) => {
                    config.keys.insert(action.to_string(), value.to_string());
                }
                None => config.set(name, value).unwrap(),
            }
        }
        change(text, &config).unwrap()
    }

    /// The file tiny makes, with every `#` before a setting taken away.
    fn all_of_it_said() -> String {
        let line = |line: &str| match line.strip_prefix("# ") {
            Some(says) if says.contains(" = ") => format!("{says}\n"),
            _ => format!("{line}\n"),
        };
        shipped().lines().map(line).collect()
    }

    #[test]
    fn what_a_file_does_not_say_is_as_it_ships() {
        let config = saying("hidden_files = false\ntab_width = 2\n");
        assert!(!config.hidden_files);
        assert_eq!(config.tab_width, 2);
        assert_eq!(config.browser_side, Side::Left);
        assert_eq!(config.theme.heading, "bold");
        assert_eq!(config.changed_from_default(), 2);
    }

    #[test]
    fn a_mistake_costs_the_line_it_is_in() {
        for (line, what) in [
            ("tab_width = banana", "expected a number, got `banana`"),
            ("tab_width = \"wide\"", "expected a number, got `wide`"),
            ("tab_width =", "tab_width = "),
            ("tab_width", "tab_width"),
            ("tab_width 8", "tab_width 8"),
            ("tab_width = = 8", "= = "),
            ("tab_with = 8", "unknown setting `tab_with`"),
            ("glyphs = \"fancy\"", "glyphs must be"),
            (
                "syntax_theme = \"solarized\"",
                "unknown syntax_theme `solarized`",
            ),
            ("search_ignore = [[\"a\"]]", "a list in a list"),
            ("[colors]\nmine = 1", "unknown setting `colors.mine`"),
            ("[theme]\ntext = \"bold purple\"", "`purple` is not a color"),
            ("[theme]\ntxt = \"bold\"", "unknown setting `theme.txt`"),
            ("[keys]\nundo = \"ctrl+u\"", "nothing is called `undo`"),
            ("[keys]\ndown = \"down wibble\"", "`wibble` is not a key"),
        ] {
            let (config, wrong) = reading(&format!("borders = false\n# one\n{line}\n"));
            let wrong = wrong.unwrap_or_else(|| panic!("nothing was said of {line}"));
            let at = 3 + line.matches('\n').count();
            assert!(
                wrong.starts_with(&format!("{CONF_NAME} line {at}: ")),
                "{line}: {wrong}"
            );
            if !matches!(
                line,
                "tab_width =" | "tab_width" | "tab_width 8" | "tab_width = = 8"
            ) {
                assert!(wrong.contains(what), "{line}: {wrong}");
            }
            assert!(!wrong.contains('\n'), "{line}: {wrong}");
            assert!(!config.borders, "{line}: the rest of the file went with it");
            assert_eq!(config.tab_width, 4, "{line}");
        }
    }

    #[test]
    fn what_is_right_in_a_line_with_a_mistake_is_taken() {
        let (config, wrong) = reading("[theme]\ntext = \"bold purple\"\n");
        assert_eq!(config.theme.text, "bold purple", "drawn bold");
        assert!(wrong.unwrap().contains("purple"));
        let (config, _) = reading("[keys]\ndown = \"wibble z\"\nup = \"wibble\"\n");
        assert_eq!(config.keys.get("down").map(String::as_str), Some("z"));
        assert_eq!(config.keys.get("up"), None, "and the shipped keys stay");
    }

    #[test]
    fn the_first_mistake_is_named_and_the_rest_are_counted() {
        let (config, wrong) = reading("tab_width = x\ncolors = blue\n\n[keys]\nno = \"a\"\n");
        let wrong = wrong.unwrap();
        assert!(wrong.starts_with("tiny.conf line 1: "), "{wrong}");
        assert!(wrong.ends_with(" (and 2 more)"), "{wrong}");
        assert_eq!(config.changed_from_default(), 0);
    }

    #[test]
    fn a_word_needs_no_quotes() {
        let config = saying(
            "glyphs = ascii\ncolors = 256\nborders = off\nline_numbers = \"no\"\n\
             search_ignore = [target, .git]\nbrowser_width = .2\nsyntax_theme = mocha-dark\n\
             browser_side = right # over there\n",
        );
        assert_eq!(config.glyphs, GlyphSet::Ascii);
        assert_eq!(config.colors, Colors::Ansi256);
        assert!(!config.borders && !config.line_numbers);
        assert_eq!(config.search_ignore, ["target", ".git"]);
        assert_eq!(config.browser_width, 0.2);
        assert_eq!(config.syntax_theme, SyntaxTheme::MochaDark);
        assert_eq!(config.browser_side, Side::Right);
    }

    #[test]
    fn a_list_without_its_end_does_not_become_all_that_is_after_it() {
        let (config, wrong) = reading("tab_width = 2\nsearch_ignore = [\"a\"\nborders = false\n");
        assert_eq!(config.tab_width, 2);
        assert_eq!(config.search_ignore, Config::default().search_ignore);
        assert!(wrong.unwrap().starts_with("tiny.conf line "));
    }

    #[test]
    fn setting_one_without_its_end_takes_nothing_that_comes_after_it() {
        let after = "# mine\nborders = true # as they are\n\n# and this\n[theme]\n";
        for (broken, name, value, right) in [
            (
                "search_ignore = [\"a\", \"b\"",
                "search_ignore",
                "c d",
                "search_ignore = [\"c\", \"d\"]",
            ),
            (
                "syntax_theme = \"\"\"dracula",
                "syntax_theme",
                "mocha-dark",
                "syntax_theme = \"mocha-dark\"",
            ),
        ] {
            let out = saved(&format!("{broken}\n{after}"), &[(name, value)]);
            assert_eq!(out, format!("{right}\n{after}"));
        }
        // One that has an end is all of it, on however many lines.
        let whole = "search_ignore = [\n  \"a\", # one\n  \"b\",\n]\n# mine\n";
        let out = saved(whole, &[("search_ignore", "c")]);
        assert_eq!(out, "search_ignore = [\"c\"]\n# mine\n");
    }

    #[test]
    fn a_key_chosen_for_two_things_is_said() {
        let (_, wrong) = reading("[keys]\npage_up = \"ctrl+u\"\neditor.undo = \"ctrl+u\"\n");
        assert_eq!(
            wrong.as_deref(),
            Some("tiny.conf line 3: `ctrl+u` is both page_up and editor.undo")
        );
        // In two places that never have the keyboard at once, it can be both.
        saying("[keys]\nhidden_files = \"h\"\nbranch.new = \"h\"\n");
    }

    #[test]
    fn everything_there_is_to_set_survives_the_file() {
        let mut config = Config::default();
        for (name, _) in Config::settings_index() {
            let other = match Config::values_of(name) {
                ["true", "false"] => (config.get(name).unwrap() != "true").to_string(),
                [_, .., last] => last.to_string(),
                _ if name.starts_with("theme.") => "#7dcfff on black italic".to_string(),
                _ if name.ends_with("_width") => match *name {
                    "tab_width" => "7".to_string(),
                    _ => "0.42".to_string(),
                },
                _ => "one two".to_string(),
            };
            config.set(name, &other).unwrap();
        }
        config.search_ignore = vec!["a b".into(), "c\"d".into(), "e\\f".into()];
        config.keys.insert("down".into(), "z \" \\".into());
        config.keys.insert("editor.undo".into(), "ctrl+u".into());
        config.keys.insert("help".into(), String::new());
        assert_eq!(
            config.changed_from_default(),
            Config::settings_index().len()
        );

        let td = tempfile::tempdir().unwrap();
        let path = td.path().join("made").join(CONF_NAME);
        // Into a file that is not there, one with nothing in it, and one that
        // says all of it otherwise.
        for before in [None, Some(String::new()), Some(all_of_it_said())] {
            if let Some(text) = &before {
                fs::write(&path, text).unwrap();
            }
            save(&path, &config).unwrap();
            let (back, wrong) = read(&path);
            assert_eq!(wrong, None, "{before:?}");
            for (name, _) in Config::settings_index() {
                assert_eq!(back.get(name), config.get(name), "{name}");
            }
            assert_eq!(back.keys, config.keys);
        }
    }

    #[test]
    fn a_new_file_shows_everything_and_says_nothing() {
        let text = shipped();
        let config = saying(&text);
        assert_eq!(config.changed_from_default(), 0);
        assert!(config.keys.is_empty());
        for line in text.lines() {
            let nothing = line.is_empty() || line.starts_with('#');
            assert!(nothing || line == "[theme]" || line == "[keys]", "{line}");
            assert!(line.len() <= 80 || line.contains(" = ["), "{line}");
        }
        // With every # taken away, it is still what ships.
        let said = all_of_it_said();
        let config = saying(&said);
        assert_eq!(config.changed_from_default(), 0, "{said}");
        for (name, _) in Config::settings_index() {
            let short = name.strip_prefix("theme.").unwrap_or(name);
            assert!(
                said.lines().any(|l| l.starts_with(&format!("{short} = "))),
                "{name}"
            );
        }
        assert_eq!(config.keys.len(), 1, "and the example works");
    }

    #[test]
    fn what_is_changed_takes_the_line_it_had_behind_a_hash() {
        let text = saved(
            &shipped(),
            &[("tab_width", "2"), ("theme.link", "cyan"), ("keys.up", "e")],
        );
        let changed: Vec<&str> = text
            .lines()
            .filter(|line| !line.starts_with('#') && !line.starts_with('[') && !line.is_empty())
            .collect();
        assert!(changed[0].starts_with("tab_width = 2 "), "{changed:?}");
        assert!(changed[0].ends_with("# spaces per Tab"), "its hint stays");
        assert_eq!(changed[1..], ["link = \"cyan\"", "up = \"e\""]);
        assert_eq!(text.lines().count(), shipped().lines().count() + 1);
    }

    #[test]
    fn one_setting_is_written_where_it_stands_and_nothing_else_moves() {
        let text = "# my settings\nshow_hidden = true\n\
                    update_check = true   # ask me\ntab_width = 2\n\n\
                    [theme]\ntext = \"bold\"\n";
        assert_eq!(
            saved(text, &[("update_check", "false")]),
            "# my settings\nshow_hidden = true\n\
             update_check = false   # ask me\ntab_width = 2\n\n\
             [theme]\ntext = \"bold\"\n"
        );
        // However it is spelled, and not a longer name, or one in a section.
        for (text, after) in [
            ("  update_check=true\n", "  update_check=false\n"),
            ("\"update_check\" = true\n", "\"update_check\" = false\n"),
            (
                "update_checks = true\n[keys]\nupdate_check = \"x\"\n",
                "update_checks = true\nupdate_check = false\n[keys]\nupdate_check = \"x\"\n",
            ),
            ("#update_check = true\n", "update_check = false\n"),
            (
                "  #  update_check = true  # why\n",
                "  update_check = false  # why\n",
            ),
        ] {
            assert_eq!(saved(text, &[("update_check", "false")]), after);
        }
    }

    #[test]
    fn a_setting_a_file_lacks_goes_above_its_first_section() {
        for (text, expected) in [
            ("", "update_check = false\n"),
            ("tab_width = 2", "tab_width = 2\nupdate_check = false\n"),
            ("tab_width = 2\n", "tab_width = 2\nupdate_check = false\n"),
            (
                "tab_width = 2\n\n[theme]\ntext = \"bold\"\n",
                "tab_width = 2\nupdate_check = false\n\n[theme]\ntext = \"bold\"\n",
            ),
            (
                "[theme]\ntext = \"bold\"\n",
                "update_check = false\n\n[theme]\ntext = \"bold\"\n",
            ),
            (
                "search_ignore = [\n    \"a\",\n    \"b\",\n]\n[theme]\n",
                "search_ignore = [\n    \"a\",\n    \"b\",\n]\nupdate_check = false\n[theme]\n",
            ),
            (
                "tab_width = 2\r\n\r\n[theme]\r\n",
                "tab_width = 2\r\nupdate_check = false\r\n\r\n[theme]\r\n",
            ),
        ] {
            let after = saved(text, &[("update_check", "false")]);
            assert_eq!(
                after.replace("\r\n", "\n"),
                expected.replace("\r\n", "\n"),
                "{text:?}"
            );
            if text.contains('\n') {
                assert_eq!(after, expected, "with the line endings it had");
            }
        }
    }

    #[test]
    fn one_for_a_section_goes_in_it() {
        for (text, name, expected) in [
            ("[theme]\n", "theme.text", "[theme]\ntext = \"red\"\n"),
            (
                "[theme]\nlink = \"cyan\"\n\n[keys]\nup = \"e\"\n",
                "theme.text",
                "[theme]\nlink = \"cyan\"\ntext = \"red\"\n\n[keys]\nup = \"e\"\n",
            ),
            (
                "tab_width = 2\n",
                "theme.text",
                "tab_width = 2\n\n[theme]\ntext = \"red\"\n",
            ),
            (
                "theme.link = \"cyan\"\n",
                "theme.text",
                "theme.link = \"cyan\"\ntheme.text = \"red\"\n",
            ),
            ("[keys]\n", "keys.down", "[keys]\ndown = \"red\"\n"),
            (
                "[keys]\n",
                "keys.editor.undo",
                "[keys]\n\"editor.undo\" = \"red\"\n",
            ),
            (
                "[keys]\neditor.undo = \"u\"\n",
                "keys.editor.undo",
                "[keys]\neditor.undo = \"red\"\n",
            ),
            (
                "keys = { up = \"e\" }\n",
                "keys.up",
                "keys = { up = \"red\" }\n",
            ),
        ] {
            assert_eq!(put(text, name, Some("\"red\"")), expected);
        }
    }

    #[test]
    fn a_key_that_is_back_to_what_ships_leaves_the_file() {
        let text = "[keys]\n# mine\ndown = \"z\" # z for down\nup = \"e\"\n";
        let mut config = saying(text);
        config.keys.remove("down");
        assert_eq!(
            change(text, &config).unwrap(),
            "[keys]\n# mine\nup = \"e\"\n"
        );
    }

    #[test]
    fn a_line_with_a_name_from_before_gets_the_one_it_has_now() {
        let text =
            "tree_side = \"left\" # here\n\n[keys]\n\"tree.hidden\" = \"h\"\nsplit = \"ctrl+o\"\n";
        assert_eq!(
            saved(
                text,
                &[
                    ("browser_side", "right"),
                    ("keys.hidden_files", "H"),
                    ("keys.next_pane", "ctrl+l")
                ]
            ),
            "browser_side = \"right\" # here\n\n[keys]\nhidden_files = \"H\"\nnext_pane = \"ctrl+l\"\n"
        );
        assert_eq!(
            saved(
                "[keys]\ntree.hidden = \"h\"\n",
                &[("keys.hidden_files", "H")]
            ),
            "[keys]\nhidden_files = \"H\"\n"
        );
    }

    #[test]
    fn a_file_with_a_mistake_in_it_is_still_the_persons_own() {
        // Changed where it can be, with the mistake left where it is.
        assert_eq!(
            saved(
                "tab_with = 3 # hm\nborders = true\n",
                &[("borders", "false")]
            ),
            "tab_with = 3 # hm\nborders = false\n"
        );
        assert_eq!(
            saved("tab_width = banana\n", &[("tab_width", "2")]),
            "tab_width = 2\n",
            "and mended where it is the one that is set"
        );
        // And not at all where it cannot.
        let td = tempfile::tempdir().unwrap();
        let path = td.path().join(CONF_NAME);
        let text = "search_ignore = [\"a\"\nborders = true\n";
        fs::write(&path, text).unwrap();
        let mut config = read(&path).0;
        config.borders = false;
        let error = save(&path, &config).unwrap_err().to_string();
        assert!(error.starts_with("not saved, tiny.conf line "), "{error}");
        assert_eq!(fs::read_to_string(&path).unwrap(), text, "left as it was");
        // Nor one in the letters of an older system.
        fs::write(&path, b"# caf\xe9\ntab_width = 2\n").unwrap();
        let (mut config, wrong) = read(&path);
        assert_eq!((config.tab_width, wrong), (2, None));
        config.borders = false;
        assert!(
            save(&path, &config)
                .unwrap_err()
                .to_string()
                .contains("UTF-8")
        );
    }

    #[test]
    fn a_file_that_already_says_so_is_not_written_again() {
        let td = tempfile::tempdir().unwrap();
        let path = td.path().join(CONF_NAME);
        fs::write(&path, "update_check = false\ntab_width = 2\n").unwrap();
        let before = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(before)
            .unwrap();
        Config::write_setting(&path, "update_check", "false").unwrap();
        // Give or take a fraction of a second, which Haiku's disks add of their own.
        let now = fs::metadata(&path).unwrap().modified().unwrap();
        assert!(
            now.duration_since(before).is_ok_and(|d| d.as_secs() == 0),
            "nothing to change, so nothing written"
        );
    }

    #[test]
    fn one_setting_can_be_written_by_itself() {
        let td = tempfile::tempdir().unwrap();
        let path = td.path().join("made").join(CONF_NAME);
        Config::write_setting(&path, "update_check", "false").unwrap();
        let (config, wrong) = read(&path);
        assert!(!config.update_check && wrong.is_none());
        assert_eq!(config.changed_from_default(), 1);
        fs::write(&path, "tab_width = 2 # two\n").unwrap();
        Config::write_setting(&path, "update_check", "false").unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "tab_width = 2 # two\nupdate_check = false\n"
        );
    }

    #[test]
    fn the_old_default_width_gives_way_and_one_set_by_hand_stays_for_both() {
        // Every file tiny made until 0.8.1 had this line in it.
        let config = saying("tree_width = 0.3\n");
        assert_eq!((config.browser_width, config.git_width), (0.15, 0.30));
        let config = saying("tree_width = 0.4\n");
        assert_eq!((config.browser_width, config.git_width), (0.4, 0.4));
        // Wider than the list goes, so it is clamped as it was drawn.
        assert_eq!(saying("tree_width = 0.6\n").git_width, 0.50);
        // A whole number is a number.
        assert_eq!(saying("tree_width = 1\n").browser_width, 0.60);
        // The new names are what they say, the old default included.
        let config = saying("tree_width = 0.4\nbrowser_width = 0.3\ngit_width = 0.2\n");
        assert_eq!((config.browser_width, config.git_width), (0.3, 0.2));
        let config = saying("tree_width = 0.4\nbrowser_width = 0.2\n");
        assert_eq!((config.browser_width, config.git_width), (0.2, 0.4));
    }

    #[test]
    fn hidden_files_are_shown_whatever_an_older_file_says() {
        // The line every file had, which nobody had chosen.
        assert!(saying("show_hidden = false\n").hidden_files);
        assert!(saying("show_hidden = true\n").hidden_files);
        // Said by the name it has now, it is a choice.
        assert!(!saying("hidden_files = false\n").hidden_files);
        assert!(!saying("show_hidden = true\nhidden_files = false\n").hidden_files);
    }

    #[test]
    fn the_old_folders_search_skipped_give_way_to_the_longer_list() {
        let config = saying(
            "search_ignore = [\".git\", \"target\", \"node_modules\", \".venv\", \"__pycache__\"]\n",
        );
        assert_eq!(config.search_ignore, Config::default().search_ignore);
        // One of anyone's own is theirs.
        let mine = saying("search_ignore = [\".git\", \"target\"]\n");
        assert_eq!(mine.search_ignore, [".git", "target"]);
    }

    #[test]
    fn the_old_code_colors_give_way_and_chosen_ones_stay() {
        let old = "syntax_theme = \"base16-ocean.dark\"\n";
        assert_eq!(saying(old).syntax_theme, SyntaxTheme::Auto);
        assert_eq!(saved(old, &[]), old, "with nothing to change");
        assert_eq!(
            saved(old, &[("syntax_theme", "ocean-dark")]),
            "syntax_theme = \"ocean-dark\"\n",
            "and chosen now, it is a choice"
        );
        for (was, now) in [
            ("InspiredGitHub", SyntaxTheme::GithubLight),
            ("Solarized (dark)", SyntaxTheme::SolarizedDark),
            ("base16-eighties.dark", SyntaxTheme::EightiesDark),
        ] {
            assert_eq!(
                saying(&format!("syntax_theme = \"{was}\"\n")).syntax_theme,
                now
            );
        }
    }

    #[test]
    fn a_config_from_before_glyphs_keeps_its_look() {
        // `markers` was the setting's old name, and `arrows` its old value.
        assert_eq!(saying("markers = \"ascii\"\n").glyphs, GlyphSet::Ascii);
        assert_eq!(saying("markers = \"arrows\"\n").glyphs, GlyphSet::Unicode);
    }

    #[test]
    fn a_file_any_older_tiny_wrote_is_read_without_a_word() {
        // The one 0.9.6 made, and with it every line an older one had besides,
        // with nothing in it changed.
        let text = r#"default_root = "/home/somebody"
hidden_files = true
show_hidden = false
tab_width = 4
auto_reload = true
update_check = true
tree_side = "left"
tree_width = 0.3
browser_width = 0.15000000596046448
git_width = 0.30000001192092896
line_numbers = true
line_marks = true
markers = "arrows"
glyphs = "auto"
colors = "auto"
borders = true
cursor_shape = "default"
cursor_blink = true
syntax_theme = "base16-ocean.dark"
search_ignore = [
    ".git",
    "target",
    "node_modules",
    ".venv",
    "__pycache__",
]
prose_extensions = [
    "md",
    "markdown",
    "mdown",
    "mkd",
    "txt",
    "text",
    "rst",
    "org",
    "adoc",
    "asciidoc",
    "log",
]
max_search_results = 200
graph_max_ambiguity = 3
starter_readme = true
search_position = "top"
status_position = "bottom"

[keys]
map = "ctrl+l"
"map.next" = "tab"
jump_up = "ctrl+up"

[theme]
text = "default"
dim = "darkgray"
border = "darkgray"
border_focus = "white"
border_entered = "green"
selection = "reverse"
directory = "bold"
heading = "bold"
link = "underline"
code = "dim"
marker = "bold"
map_in = "cyan"
map_out = "magenta"
git_modified = "yellow"
git_added = "green"
git_ignored = "darkgray"
git_conflict = "red"
line_added = "green"
line_modified = "blue"
line_deleted = "red"
"#;
        let config = saying(text);
        let shipped = Config::default();
        for (name, _) in Config::settings_index() {
            assert_eq!(config.get(name), shipped.get(name), "{name}");
        }
        assert!(config.keys.is_empty(), "{:?}", config.keys);
        // Something changed in it is all that changes in it.
        let after = saved(text, &[("tab_width", "2")]);
        assert_eq!(after, text.replace("tab_width = 4", "tab_width = 2"));
    }

    #[test]
    fn keys_from_an_older_tiny_keep_meaning_what_they_meant() {
        let config = saying(
            "[keys]\nbar = \"ctrl+o\"\nwindow_source = \"ctrl+w\"\n\"tree.open\" = \"o\"\n\
             jump_up = \"ctrl+up\"\neditor.undo = \"ctrl+u\"\n\"tree.hidden\" = \"h\"\n\
             source.open = \"e\"\npane_left = \"alt+left\"\n",
        );
        let keys: Vec<(&str, &str)> = config
            .keys
            .iter()
            .map(|(name, spec)| (name.as_str(), spec.as_str()))
            .collect();
        assert_eq!(
            keys,
            [
                ("edit", "e"),
                ("editor.undo", "ctrl+u"),
                ("git", "ctrl+w"),
                ("hidden_files", "h"),
                ("open", "o"),
                ("search", "ctrl+o"),
            ]
        );
        // Beside the new name, the old one is what was there first.
        let config = saying("[keys]\nsearch = \"ctrl+o\"\nbar = \"ctrl+n\"\n");
        assert_eq!(
            config.keys.get("search").map(String::as_str),
            Some("ctrl+o")
        );
        assert_eq!(config.keys.len(), 1);
        // One that was gone once and is back, is back.
        let config = saying("[keys]\ncommand = \"ctrl+l\"\n");
        assert_eq!(
            config.keys.get("command").map(String::as_str),
            Some("ctrl+l")
        );
    }

    #[test]
    fn a_file_that_is_not_there_is_simply_what_ships() {
        let td = tempfile::tempdir().unwrap();
        let (config, wrong) = Config::load_from(Some(&td.path().join("nothing-here.conf")));
        assert_eq!(config.changed_from_default(), 0);
        assert!(wrong.is_none());
        // And one that cannot be read says why. Not a folder, which the Hurd reads.
        let (config, wrong) = read(Path::new("nothing\0here"));
        assert_eq!(config.changed_from_default(), 0);
        assert!(wrong.unwrap().ends_with("(using defaults)"));
    }

    #[test]
    fn the_readmes_example_does_what_it_says() {
        let readme = include_str!("../../README.md").replace("\r\n", "\n");
        let (_, after) = readme.split_once("\n## Config\n").unwrap();
        let (_, after) = after.split_once("```toml\n").unwrap();
        let (example, _) = after.split_once("```").unwrap();
        let config = saying(example);
        assert_eq!(config.glyphs, GlyphSet::Ascii);
        let map = Keymap::new(&config.keys, Keyboard::default());
        assert_eq!(map.spec(Action::Down), "z");
        assert_eq!(map.spec(Action::EditorUndo), "ctrl+u");
        assert_eq!(map.spec(Action::PageUp), "pageup", "which had it before");
    }
}
