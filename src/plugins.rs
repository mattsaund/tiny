//! Plugins: Lua files that add commands to tiny, and act when a file is opened
//! or saved.
//!
//! # What a plugin is, and where it goes
//!
//! A plugin is a `.lua` file in the plugins folder (`~/.config/tiny/plugins`,
//! or `%APPDATA%\tiny\plugins` on Windows, which the settings area's `Plugins`
//! button opens) or a folder there with an `init.lua` in it, for a plugin
//! that wants more than one file. Every one is loaded when tiny starts, and
//! again on `*reload`.
//!
//! The same file works on every system. Lua is compiled into tiny, so a plugin
//! needs nothing installed and nothing built: drop it in, and it runs.
//!
//! # What a plugin can do
//!
//! Everything goes through one table, `tiny`:
//!
//! ```lua
//! tiny.command("words", function(args) end) -- `*words` runs it
//! tiny.on("save", function(path) end)       -- and "open"
//! tiny.status("hello")                      -- the status line, as `print`
//! tiny.text()   tiny.set_text(s)            -- the file being edited
//! tiny.insert(s)                            -- at the cursor
//! tiny.cursor() tiny.go(line, col)          -- counted from 1
//! tiny.path()   tiny.root()                 -- the file, the project
//! tiny.open(path)                           -- a file, in tiny
//! tiny.get(name) tiny.set(name, value)      -- any setting, as *set
//! tiny.version
//! ```
//!
//! `docs/plugins.md` is the same for the people who write them, and a test sees
//! to it that nothing is missing there.
//!
//! What a plugin asks for while it loads (at the top of its file, outside any
//! function) is carried out once every plugin has loaded. That is where a
//! plugin that sets up tiny's look calls `tiny.set`.
//!
//! A command a plugin adds cannot replace one tiny has: `*delete` always means
//! tiny's own delete, whatever is installed.
//!
//! # Why a plugin never touches `App`
//!
//! A plugin runs while tiny is in the middle of handling a key, with `App`
//! borrowed. So nothing a plugin calls reaches into it. Each call is handed a
//! [`Snapshot`] of what it can read, and gives back the [`Effect`]s it asked
//! for, in order; `App` carries them out once the plugin has returned. A plugin
//! never sees tiny half way through something, and never leaves it that way.
//!
//! What it reads after it has asked for something is as though that had been
//! done: the snapshot has a draft of the file in it, and the same edits are made
//! there. Of several that listen for one event, each gets the draft as the one
//! before it left it, so two that tidy a file on every save both do.
//!
//! # A plugin cannot hang tiny
//!
//! Lua runs on tiny's own thread, so a plugin stuck in a loop would freeze the
//! window. Every call has a deadline ([`PATIENCE`]) checked every few
//! thousand instructions, and a call that runs past it is stopped with an
//! error naming the plugin. An error is all a broken plugin can cause: it is
//! reported on the status line, and tiny carries on.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use mlua::{Function, HookTriggers, Lua, Value, VmState};

use crate::config::{Config, Kind};
use crate::text::editor::Editor;

/// How long one call into a plugin may run before it is stopped.
pub const PATIENCE: Duration = Duration::from_secs(2);

/// What a plugin can ask to be told about.
const EVENTS: &[&str] = &["open", "save"];

/// What a plugin can read during a call: tiny as it was when the plugin was
/// called, with what it has asked for since.
#[derive(Debug, Default)]
pub struct Snapshot {
    /// The project folder.
    pub root: String,
    /// What the cursor is on, if anything, or the file an event is about.
    pub path: Option<String>,
    /// A draft of the file being edited, if one is open.
    pub file: Option<Editor>,
    pub config: Config,
    /// Whether this is about one file, whatever else the plugin opens: the one
    /// that was saved or opened.
    pub event: bool,
    /// Whether it has opened another file, which edits from then on are for.
    /// What is in that one it cannot read before it has returned.
    pub elsewhere: bool,
}

impl Clone for Snapshot {
    fn clone(&self) -> Self {
        Self {
            root: self.root.clone(),
            path: self.path.clone(),
            file: self.file.as_ref().map(Editor::draft),
            config: self.config.clone(),
            ..*self
        }
    }
}

impl Snapshot {
    /// What can be read of the draft.
    fn read<T>(&self, read: impl FnOnce(&Editor) -> T) -> Option<T> {
        self.file.as_ref().filter(|_| !self.elsewhere).map(read)
    }
}

/// Something a plugin did to a file, done to the draft at once and to the file
/// once it has returned.
#[derive(Debug, Clone, PartialEq)]
pub enum Edit {
    /// Replace the whole of it.
    SetText(String),
    /// Put text in at the cursor.
    Insert(String),
    /// Move the cursor to a line and column, counted from 1.
    Go(usize, usize),
}

impl Edit {
    pub fn apply(&self, ed: &mut Editor) {
        match self {
            // A formatter with nothing to change hands the text back as it was,
            // and that is not an edit to save.
            Edit::SetText(text) if ed.to_text() == *text => {}
            Edit::SetText(text) => ed.replace_all(text),
            Edit::Insert(text) => ed.insert_text(text),
            Edit::Go(line, col) => ed.goto(line - 1, col - 1),
        }
    }
}

/// Something a plugin asked for, carried out once it has returned.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    Status(String),
    Edit(Edit),
    /// Open a file: a path from the project folder, or an absolute one.
    Open(String),
    /// Change a setting, the way `*set` does: for this run, and written to
    /// `tiny.conf` only if the settings area is saved.
    Set(String, String),
}

/// What the plugins and tiny share while a plugin runs.
#[derive(Default)]
struct Shared {
    /// The plugin being loaded, so what it registers is filed under its name.
    loading: String,
    /// `*name` → the plugin that added it, and its function.
    commands: BTreeMap<String, (String, Function)>,
    /// Event, plugin, function, in the order they were registered.
    hooks: Vec<(String, String, Function)>,
    /// Plugin, and why it did not get a command it asked for.
    refused: Vec<(String, String)>,
    snapshot: Snapshot,
    effects: Vec<Effect>,
    /// When the running call has to stop.
    deadline: Option<Instant>,
}

impl Shared {
    /// Make an edit in the draft and ask for it in the file, or say that there
    /// is nothing to edit.
    fn edit(&mut self, edit: Edit) -> mlua::Result<()> {
        match &mut self.snapshot.file {
            _ if self.snapshot.elsewhere => {}
            Some(draft) => edit.apply(draft),
            None => return Err(error("no file is open to edit")),
        }
        self.effects.push(Effect::Edit(edit));
        Ok(())
    }
}

/// Every plugin, loaded.
#[derive(Default)]
pub struct Plugins {
    /// `None` until there is a plugin to run: a tiny with no plugins starts no
    /// Lua at all.
    lua: Option<Lua>,
    shared: Rc<RefCell<Shared>>,
    /// The plugins that loaded, by name.
    pub loaded: Vec<String>,
    /// What the plugins asked for while they loaded, in order, waiting for
    /// `App` to carry it out. A plugin that failed to load asks for nothing.
    pub startup: Vec<Effect>,
    /// One line for each that did not, saying why.
    pub errors: Vec<String>,
}

impl Plugins {
    /// Load every plugin in `dir`, for the project at `root` and with the
    /// settings as they are. A folder that is not there is no plugins, which is
    /// the ordinary case and not an error.
    pub fn load(dir: &Path, root: &Path, config: &Config) -> Self {
        let mut plugins = Plugins::default();
        let found = Self::find(dir);
        if found.is_empty() {
            return plugins;
        }
        let lua = Lua::new();
        if let Err(e) = plugins.install(&lua, dir) {
            plugins.errors.push(format!("plugins: {}", first_line(&e)));
            return plugins;
        }
        // What a plugin's top level can ask about: the project, and nothing
        // open yet.
        plugins.shared.borrow_mut().snapshot = Snapshot {
            root: root.to_string_lossy().into_owned(),
            config: config.clone(),
            ..Snapshot::default()
        };
        for (name, file) in found {
            plugins.shared.borrow_mut().loading = name.clone();
            let ran = std::fs::read_to_string(&file)
                .map_err(|e| e.to_string())
                .and_then(|source| {
                    // Notepad on older Windows starts a UTF-8 file with a
                    // byte order mark, which Lua reads as a syntax error.
                    let source = source.strip_prefix('\u{feff}').unwrap_or(&source);
                    with_deadline(&plugins.shared, || {
                        lua.load(source)
                            .set_name(format!("@{}", display(&file, dir)))
                            .exec()
                    })
                    .map_err(|e| first_line(&e))
                });
            // Taken either way, so one plugin's requests never leak into the
            // next one's, and kept only from a plugin that loaded.
            let asked = std::mem::take(&mut plugins.shared.borrow_mut().effects);
            match ran {
                Ok(()) => {
                    plugins.startup.extend(asked);
                    plugins.loaded.push(name);
                }
                Err(e) => {
                    // A plugin that failed half way through loading takes
                    // back the half it got through: its commands and hooks
                    // were registered for a plugin that is not there.
                    let mut s = plugins.shared.borrow_mut();
                    s.refused.retain(|(owner, _)| *owner != name);
                    s.commands.retain(|_, (owner, _)| *owner != name);
                    s.hooks.retain(|(_, owner, _)| *owner != name);
                    drop(s);
                    plugins.errors.push(format!("{name}: {e}"));
                }
            }
        }
        let refused = std::mem::take(&mut plugins.shared.borrow_mut().refused);
        let said = |(owner, why): (String, String)| format!("{owner}: {why}");
        plugins.errors.extend(refused.into_iter().map(said));
        plugins.lua = Some(lua);
        plugins
    }

    /// The plugins in `dir`, by name, in the order they load: alphabetical,
    /// so it is the same on every machine.
    fn find(dir: &Path) -> Vec<(String, PathBuf)> {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut found: Vec<(String, PathBuf)> = entries
            .flatten()
            .filter_map(|entry| {
                let path = entry.path();
                let name = path.file_stem()?.to_string_lossy().into_owned();
                if path.is_dir() {
                    let init = path.join("init.lua");
                    init.is_file().then_some((name, init))
                } else if path.extension().is_some_and(|e| e == "lua") {
                    Some((name, path))
                } else {
                    None
                }
            })
            .collect();
        found.sort();
        found
    }

    /// Give Lua the `tiny` table, the plugins folder to `require` from, and
    /// the deadline.
    fn install(&self, lua: &Lua, dir: &Path) -> mlua::Result<()> {
        let tiny = lua.create_table()?;
        tiny.set("version", crate::update::running())?;

        let shared = self.shared.clone();
        tiny.set(
            "command",
            lua.create_function(move |_, (name, f): (String, Function)| {
                // As it is typed, and in small letters, as tiny's own are read
                // in any.
                let name = name.strip_prefix('*').unwrap_or(&name).to_lowercase();
                if name.is_empty() || name.contains(char::is_whitespace) {
                    return Err(error(format!("a command is one word, not `{name}`")));
                }
                let mut s = shared.borrow_mut();
                let owner = s.loading.clone();
                match s.commands.get(&name) {
                    Some((other, _)) if *other != owner => {
                        let why = format!("*{name} is a command of {other}'s already");
                        s.refused.push((owner, why));
                    }
                    _ => _ = s.commands.insert(name, (owner, f)),
                }
                Ok(())
            })?,
        )?;

        let shared = self.shared.clone();
        tiny.set(
            "on",
            lua.create_function(move |_, (event, f): (String, Function)| {
                if !EVENTS.contains(&event.as_str()) {
                    let events = EVENTS.join(" and ");
                    let why = format!("there is no event called `{event}`; there is {events}");
                    return Err(error(why));
                }
                let mut s = shared.borrow_mut();
                let owner = s.loading.clone();
                s.hooks.push((event, owner, f));
                Ok(())
            })?,
        )?;

        let shared = self.shared.clone();
        tiny.set(
            "root",
            lua.create_function(move |_, ()| Ok(shared.borrow().snapshot.root.clone()))?,
        )?;
        let shared = self.shared.clone();
        tiny.set(
            "path",
            lua.create_function(move |_, ()| Ok(shared.borrow().snapshot.path.clone()))?,
        )?;
        let shared = self.shared.clone();
        tiny.set(
            "text",
            lua.create_function(move |_, ()| Ok(shared.borrow().snapshot.read(Editor::to_text)))?,
        )?;
        let shared = self.shared.clone();
        tiny.set(
            "cursor",
            lua.create_function(move |_, ()| {
                let at = shared.borrow().snapshot.read(Editor::pos);
                Ok((at.map(|at| at.line + 1), at.map(|at| at.col + 1)))
            })?,
        )?;

        let shared = self.shared.clone();
        tiny.set(
            "status",
            lua.create_function(move |_, message: String| {
                shared.borrow_mut().effects.push(Effect::Status(message));
                Ok(())
            })?,
        )?;
        // What anybody tries first. Lua's own would write over the screen.
        let shared = self.shared.clone();
        lua.globals().set(
            "print",
            lua.create_function(move |_, values: mlua::Variadic<Value>| {
                let said: Vec<String> = values
                    .iter()
                    .map(Value::to_string)
                    .collect::<mlua::Result<_>>()?;
                shared
                    .borrow_mut()
                    .effects
                    .push(Effect::Status(said.join(" ")));
                Ok(())
            })?,
        )?;
        let shared = self.shared.clone();
        tiny.set(
            "set_text",
            lua.create_function(move |_, text: String| {
                shared.borrow_mut().edit(Edit::SetText(text))
            })?,
        )?;
        let shared = self.shared.clone();
        tiny.set(
            "insert",
            lua.create_function(move |_, text: String| {
                shared.borrow_mut().edit(Edit::Insert(text))
            })?,
        )?;
        let shared = self.shared.clone();
        tiny.set(
            "go",
            lua.create_function(move |_, (line, col): (i64, Option<i64>)| {
                // Counted from 1, and one from before the start is the start.
                let from_one = |n: i64| usize::try_from(n).unwrap_or(1).max(1);
                let (line, col) = (from_one(line), from_one(col.unwrap_or(1)));
                shared.borrow_mut().edit(Edit::Go(line, col))
            })?,
        )?;
        let shared = self.shared.clone();
        tiny.set(
            "open",
            lua.create_function(move |_, path: String| {
                let mut s = shared.borrow_mut();
                if !s.snapshot.event {
                    let whole = Path::new(&s.snapshot.root).join(&path);
                    s.snapshot.path = Some(whole.to_string_lossy().into_owned());
                    s.snapshot.elsewhere = true;
                }
                s.effects.push(Effect::Open(path));
                Ok(())
            })?,
        )?;
        let shared = self.shared.clone();
        tiny.set(
            "get",
            lua.create_function(move |lua, name: String| {
                let said = shared.borrow().snapshot.config.get(&name);
                let said = said.ok_or_else(|| error(format!("unknown setting `{name}`")))?;
                Ok(match Config::kind_of(&name) {
                    Kind::Switch => Value::Boolean(said == "true"),
                    Kind::Number => match said.parse() {
                        Ok(whole) => Value::Integer(whole),
                        Err(_) => Value::Number(said.parse().unwrap_or_default()),
                    },
                    Kind::List | Kind::Text => Value::String(lua.create_string(said)?),
                })
            })?,
        )?;
        let shared = self.shared.clone();
        tiny.set(
            "set",
            lua.create_function(move |_, (name, value): (String, Value)| {
                let value = match value {
                    Value::String(s) => s.to_str()?.to_string(),
                    Value::Integer(n) => n.to_string(),
                    Value::Number(n) => n.to_string(),
                    Value::Boolean(b) => b.to_string(),
                    other => {
                        let kind = other.type_name();
                        let why =
                            format!("a setting is text, a number or true or false, not a {kind}");
                        return Err(error(why));
                    }
                };
                // Tried here first, so a misspelled name or a value that will
                // not parse is an error at the line of Lua that wrote it, rather
                // than a status message later.
                let mut s = shared.borrow_mut();
                let tried = s.snapshot.config.set(&name, &value);
                tried.map_err(|e| error(e.to_string()))?;
                s.effects.push(Effect::Set(name, value));
                Ok(())
            })?,
        )?;
        lua.globals().set("tiny", tiny)?;

        // `require("mine.helpers")` finds `plugins/mine/helpers.lua`, so a
        // plugin in a folder can be more than one file.
        let package: mlua::Table = lua.globals().get("package")?;
        let path: String = package.get("path")?;
        let ours = format!(
            "{};{}",
            dir.join("?.lua").display(),
            dir.join("?").join("init.lua").display()
        );
        package.set("path", format!("{ours};{path}"))?;

        // Global, so a coroutine a plugin starts is held to it too.
        let shared = self.shared.clone();
        lua.set_global_hook(
            HookTriggers::new().every_nth_instruction(10_000),
            move |_, _| match shared.borrow().deadline {
                Some(deadline) if Instant::now() > deadline => Err(error(format!(
                    "took longer than {} seconds, and was stopped",
                    PATIENCE.as_secs()
                ))),
                _ => Ok(VmState::Continue),
            },
        )
    }

    /// The name of everything in the `tiny` table.
    #[cfg(test)]
    pub fn calls() -> Vec<String> {
        let lua = Lua::new();
        Self::default().install(&lua, Path::new("")).unwrap();
        let tiny: mlua::Table = lua.globals().get("tiny").unwrap();
        tiny.pairs::<String, Value>()
            .map(|pair| pair.unwrap().0)
            .collect()
    }

    /// Every command a plugin added, by name, for completion and the help.
    pub fn commands(&self) -> Vec<String> {
        self.shared.borrow().commands.keys().cloned().collect()
    }

    /// The plugin that added `*name`, if one did.
    pub fn command_owner(&self, name: &str) -> Option<String> {
        self.shared
            .borrow()
            .commands
            .get(name)
            .map(|(owner, _)| owner.clone())
    }

    /// Take `*name` back from the plugin that added it, for `why`.
    pub fn refuse(&mut self, name: &str, why: &str) {
        let had = self.shared.borrow_mut().commands.remove(name);
        if let Some((owner, _)) = had {
            self.errors.push(format!("{owner}: *{name} {why}"));
        }
    }

    /// Run `*name`, if a plugin added it. `None` when none did; otherwise
    /// what the plugin asked for, or what went wrong.
    pub fn run(
        &self,
        name: &str,
        args: &[String],
        snapshot: Snapshot,
    ) -> Option<Result<Vec<Effect>, String>> {
        let lua = self.lua.as_ref()?;
        // Cloned out, so nothing is borrowed while the plugin runs and the
        // `tiny` functions it calls borrow in their turn.
        let (owner, f) = self.shared.borrow().commands.get(name).cloned()?;
        Some(self.call(&owner, snapshot, || {
            let args = lua.create_sequence_from(args.iter().cloned())?;
            f.call::<()>(args)
        }))
    }

    /// Whether any plugin listens for `event`, so tiny can skip putting a
    /// snapshot together for nobody.
    pub fn listens(&self, event: &str) -> bool {
        self.shared.borrow().hooks.iter().any(|(e, ..)| e == event)
    }

    /// Tell every plugin listening for `event` about `path`, each with the file
    /// as the one before it left it. Returns what they asked for, and one line
    /// for each that failed.
    pub fn fire(
        &self,
        event: &str,
        path: &Path,
        mut snapshot: Snapshot,
    ) -> (Vec<Effect>, Vec<String>) {
        let listening: Vec<(String, Function)> = self
            .shared
            .borrow()
            .hooks
            .iter()
            .filter(|(e, ..)| e == event)
            .map(|(_, owner, f)| (owner.clone(), f.clone()))
            .collect();
        let path = path.to_string_lossy().into_owned();
        let (mut effects, mut errors) = (Vec::new(), Vec::new());
        for (owner, f) in listening {
            match self.call(&owner, snapshot.clone(), || f.call::<()>(path.clone())) {
                Ok(asked) => {
                    effects.extend(asked);
                    snapshot = std::mem::take(&mut self.shared.borrow_mut().snapshot);
                }
                // As it was before that one, which asks for nothing.
                Err(e) => errors.push(e),
            }
        }
        (effects, errors)
    }

    /// One call into a plugin: hand it `snapshot`, run it against the
    /// deadline, and take back what it asked for. A call that fails asks for
    /// nothing: half of what a broken plugin meant to do is not worth doing.
    fn call(
        &self,
        owner: &str,
        snapshot: Snapshot,
        run: impl FnOnce() -> mlua::Result<()>,
    ) -> Result<Vec<Effect>, String> {
        {
            let mut s = self.shared.borrow_mut();
            s.snapshot = snapshot;
            s.effects.clear();
        }
        let result = with_deadline(&self.shared, run);
        let effects = std::mem::take(&mut self.shared.borrow_mut().effects);
        match result {
            Ok(()) => Ok(effects),
            Err(e) => Err(format!("{owner}: {}", first_line(&e))),
        }
    }
}

/// Run `f` with the deadline set, and cleared again afterwards however it
/// went.
fn with_deadline<T>(shared: &Rc<RefCell<Shared>>, f: impl FnOnce() -> T) -> T {
    shared.borrow_mut().deadline = Some(Instant::now() + PATIENCE);
    let result = f();
    shared.borrow_mut().deadline = None;
    result
}

/// What is wrong, said at the line of Lua that did it.
fn error(why: impl Into<String>) -> mlua::Error {
    mlua::Error::RuntimeError(why.into())
}

/// A file's path from the plugins folder, for error messages: `words.lua`,
/// or `mine/init.lua`.
fn display(file: &Path, dir: &Path) -> String {
    file.strip_prefix(dir)
        .unwrap_or(file)
        .to_string_lossy()
        .replace('\\', "/")
}

/// The part of a Lua error worth a status line: what went wrong and where,
/// without the traceback.
fn first_line(e: &mlua::Error) -> String {
    let text = match e {
        mlua::Error::CallbackError { cause, .. } => cause.to_string(),
        other => other.to_string(),
    };
    let line = text.lines().next().unwrap_or("").trim();
    line.strip_prefix("runtime error: ")
        .unwrap_or(line)
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(files: &[(&str, &str)]) -> tempfile::TempDir {
        let td = tempfile::tempdir().unwrap();
        for (name, source) in files {
            let path = td.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, source).unwrap();
        }
        td
    }

    fn editing(text: &str) -> Snapshot {
        Snapshot {
            root: "/project".into(),
            path: Some("/project/notes.md".into()),
            file: Some(Editor::from_str("/project/notes.md".into(), text).draft()),
            ..Snapshot::default()
        }
    }

    /// The plugins in `files`, loaded.
    fn load(dir: &Path) -> Plugins {
        Plugins::load(dir, dir, &Config::default())
    }

    /// What `lua`, run as a command on a file holding `text`, says last.
    fn says(lua: &str, text: &str) -> String {
        let source = format!("tiny.command(\"x\", function() {lua} end)");
        let td = folder(&[("x.lua", source.as_str())]);
        let effects = load(td.path()).run("x", &[], editing(text)).unwrap();
        match effects.unwrap().pop() {
            Some(Effect::Status(said)) => said,
            other => panic!("it said {other:?}"),
        }
    }

    #[test]
    fn a_folder_with_no_plugins_starts_no_lua() {
        let td = folder(&[("notes.txt", "not a plugin")]);
        let plugins = load(td.path());
        assert!(plugins.lua.is_none());
        assert!(plugins.loaded.is_empty() && plugins.errors.is_empty());
        let missing = load(&td.path().join("nope"));
        assert!(missing.loaded.is_empty() && missing.errors.is_empty());
    }

    #[test]
    fn a_plugin_adds_a_command_that_reads_the_file_and_says_so() {
        let td = folder(&[(
            "words.lua",
            r#"
            tiny.command("words", function(args)
              local n = 0
              for _ in tiny.text():gmatch("%S+") do n = n + 1 end
              tiny.status(n .. " words, " .. #args .. " args")
            end)
            "#,
        )]);
        let plugins = load(td.path());
        assert_eq!(plugins.loaded, ["words"]);
        assert_eq!(plugins.commands(), ["words"]);
        let effects = plugins
            .run("words", &["a".into()], editing("one two three"))
            .expect("the plugin answers")
            .expect("and does not fail");
        assert_eq!(effects, [Effect::Status("3 words, 1 args".into())]);
    }

    #[test]
    fn edits_come_back_in_the_order_they_were_asked_for() {
        let td = folder(&[(
            "shout.lua",
            r#"
            tiny.command("shout", function()
              tiny.set_text(tiny.text():upper())
              tiny.insert("!")
              tiny.go(2, 3)
              tiny.open("other.md")
            end)
            "#,
        )]);
        let plugins = load(td.path());
        let effects = plugins.run("shout", &[], editing("hey")).unwrap().unwrap();
        assert_eq!(
            effects,
            [
                Effect::Edit(Edit::SetText("HEY".into())),
                Effect::Edit(Edit::Insert("!".into())),
                Effect::Edit(Edit::Go(2, 3)),
                Effect::Open("other.md".into()),
            ]
        );
    }

    #[test]
    fn what_a_plugin_reads_is_what_it_has_done_so_far() {
        for (lua, said) in [
            (
                r#"tiny.insert("new ") print(tiny.text())"#,
                "new one\ntwo\n",
            ),
            (r#"tiny.insert("new\n") print(tiny.cursor())"#, "2 1"),
            ("tiny.go(2, 3) print(tiny.cursor())", "2 3"),
            ("tiny.go(9, 9) print(tiny.cursor())", "2 4"),
            ("tiny.go(-1) print(tiny.cursor())", "1 1"),
            (
                r#"tiny.set_text("a") print(tiny.text(), tiny.cursor())"#,
                "a\n 1 1",
            ),
            (
                r#"tiny.go(1, 4) tiny.set_text("a\nb\n") print(tiny.cursor())"#,
                "1 2",
            ),
            (
                r#"tiny.set("tab_width", 99) print(tiny.get("tab_width"))"#,
                "16",
            ),
        ] {
            assert_eq!(says(lua, "one\ntwo\n"), said, "{lua}");
        }
        // One it has opened is for after, and what it does next is for that one.
        let after = r#"tiny.open("b.md") tiny.insert("x") print(tiny.path(), tiny.text())"#;
        let said = says(after, "one\n").replace('\\', "/");
        assert_eq!(said, "/project/b.md nil");
    }

    #[test]
    fn a_setting_is_read_as_what_it_is() {
        for (lua, said) in [
            (r#"print(tiny.get("line_numbers") == true)"#, "true"),
            (r#"print(tiny.get("tab_width") + 1)"#, "5"),
            (r#"print(tiny.get("browser_width") < 0.2)"#, "true"),
            (r#"print(tiny.get("colors") .. "!")"#, "auto!"),
            (
                r#"tiny.set("colors", 256) print(tiny.get("colors") == "256")"#,
                "true",
            ),
            (
                r#"tiny.set("borders", not tiny.get("borders")) print(tiny.get("borders"))"#,
                "false",
            ),
            (r#"print(pcall(tiny.get, "nope"))"#, "false"),
        ] {
            assert!(says(lua, "").starts_with(said), "{lua}: {}", says(lua, ""));
        }
        // All of them can be handed back.
        for (name, _) in Config::settings_index() {
            let lua = format!("tiny.set({name:?}, tiny.get({name:?})) print(\"fine\")");
            assert_eq!(says(&lua, ""), "fine", "{name}");
        }
    }

    #[test]
    fn each_that_listens_gets_the_file_as_the_one_before_left_it() {
        let td = folder(&[
            (
                "a.lua",
                r#"tiny.on("save", function() tiny.set_text(tiny.text() .. "a\n") end)"#,
            ),
            (
                "b.lua",
                r#"tiny.on("save", function() tiny.set_text("no") error("broke") end)"#,
            ),
            (
                "c.lua",
                r#"tiny.on("save", function() tiny.set_text(tiny.text() .. "c\n") end)"#,
            ),
        ]);
        let (effects, errors) = load(td.path()).fire("save", Path::new("/a"), editing("x\n"));
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert_eq!(
            effects,
            ["x\na\n", "x\na\nc\n"].map(|text| Effect::Edit(Edit::SetText(text.into())))
        );
    }

    #[test]
    fn a_command_is_one_word_in_any_letters_and_one_plugins() {
        let td = folder(&[
            ("a.lua", r#"tiny.command("*Count", function() end)"#),
            (
                "b.lua",
                r#"tiny.command("count", function() end) tiny.command("mine", print)"#,
            ),
            ("c.lua", r#"tiny.command("two words", function() end)"#),
        ]);
        let plugins = load(td.path());
        assert_eq!(plugins.commands(), ["count", "mine"]);
        assert_eq!(plugins.command_owner("count").as_deref(), Some("a"));
        assert_eq!(
            plugins.loaded,
            ["a", "b"],
            "one that is refused costs no more"
        );
        assert!(
            plugins.errors[0].contains("`two words`"),
            "{:?}",
            plugins.errors
        );
        assert_eq!(plugins.errors[1], "b: *count is a command of a's already");
    }

    #[test]
    fn a_plugin_hears_about_saves() {
        let td = folder(&[(
            "log.lua",
            r#"tiny.on("save", function(path) tiny.status("saved " .. path) end)"#,
        )]);
        let plugins = load(td.path());
        let (effects, errors) = plugins.fire("save", Path::new("/p/a.md"), editing(""));
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(effects, [Effect::Status("saved /p/a.md".into())]);
        let (effects, _) = plugins.fire("open", Path::new("/p/a.md"), editing(""));
        assert!(effects.is_empty(), "nobody asked to hear about opening");
    }

    #[test]
    fn a_broken_plugin_is_reported_and_the_rest_still_load() {
        let td = folder(&[
            ("a_broken.lua", "this is not lua"),
            ("b_fine.lua", r#"tiny.command("fine", function() end)"#),
        ]);
        let plugins = load(td.path());
        assert_eq!(plugins.loaded, ["b_fine"]);
        assert_eq!(plugins.errors.len(), 1);
        assert!(
            plugins.errors[0].starts_with("a_broken: "),
            "{:?}",
            plugins.errors
        );
        assert!(plugins.errors[0].contains("a_broken.lua"), "it says where");
    }

    #[test]
    fn a_plugin_that_fails_half_way_through_loading_leaves_nothing_behind() {
        let td = folder(&[(
            "half.lua",
            r#"
            tiny.command("early", function() end)
            tiny.on("save", function() tiny.status("saw it") end)
            error("and then it broke")
            "#,
        )]);
        let plugins = load(td.path());
        assert!(plugins.loaded.is_empty());
        assert!(
            plugins.commands().is_empty(),
            "the command it added before the error is gone"
        );
        assert!(!plugins.listens("save"), "and so is its hook");
    }

    #[test]
    fn a_plugin_saved_with_a_byte_order_mark_still_loads() {
        let td = folder(&[("bom.lua", "\u{feff}tiny.command(\"bom\", function() end)")]);
        let plugins = load(td.path());
        assert_eq!(plugins.loaded, ["bom"], "{:?}", plugins.errors);
    }

    #[test]
    fn a_plugin_can_ask_where_the_project_is_while_it_loads() {
        let td = folder(&[("where.lua", r#"tiny.status(tiny.root())"#)]);
        let plugins = Plugins::load(td.path(), Path::new("/projects/notes"), &Config::default());
        assert_eq!(
            plugins.startup,
            [Effect::Status("/projects/notes".into())],
            "{:?}",
            plugins.errors
        );
    }

    #[test]
    fn an_error_while_running_names_the_plugin_and_asks_for_nothing() {
        let td = folder(&[(
            "oops.lua",
            r#"tiny.command("oops", function() tiny.status("half") error("broke") end)"#,
        )]);
        let plugins = load(td.path());
        let err = plugins.run("oops", &[], editing("")).unwrap().unwrap_err();
        assert!(err.starts_with("oops: "), "{err}");
        assert!(err.contains("broke"), "{err}");
    }

    #[test]
    fn a_plugin_that_never_finishes_is_stopped() {
        let td = folder(&[(
            "spin.lua",
            r#"tiny.command("spin", function() while true do end end)"#,
        )]);
        let plugins = load(td.path());
        let started = Instant::now();
        let err = plugins.run("spin", &[], editing("")).unwrap().unwrap_err();
        assert!(err.contains("stopped"), "{err}");
        assert!(started.elapsed() < PATIENCE * 3, "and promptly");
    }

    #[test]
    fn editing_with_no_file_open_says_so() {
        let td = folder(&[(
            "edit.lua",
            r#"tiny.command("edit", function() tiny.insert("x") end)"#,
        )]);
        let plugins = load(td.path());
        let browsing = Snapshot {
            root: "/project".into(),
            ..Snapshot::default()
        };
        let err = plugins.run("edit", &[], browsing).unwrap().unwrap_err();
        assert!(err.contains("no file is open"), "{err}");
    }

    #[test]
    fn a_plugin_in_a_folder_can_require_its_own_files() {
        let td = folder(&[
            (
                "mine/init.lua",
                r#"local h = require("mine.helpers")
                   tiny.command("mine", function() tiny.status(h.greet()) end)"#,
            ),
            (
                "mine/helpers.lua",
                r#"return { greet = function() return "hi" end }"#,
            ),
        ]);
        let plugins = load(td.path());
        assert_eq!(plugins.loaded, ["mine"], "{:?}", plugins.errors);
        let effects = plugins.run("mine", &[], editing("")).unwrap().unwrap();
        assert_eq!(effects, [Effect::Status("hi".into())]);
    }

    #[test]
    fn an_unknown_event_is_refused_by_name() {
        let td = folder(&[("bad.lua", r#"tiny.on("sav", function() end)"#)]);
        let plugins = load(td.path());
        assert!(plugins.errors[0].contains("`sav`"), "{:?}", plugins.errors);
    }

    #[test]
    fn a_command_nobody_added_is_none() {
        let td = folder(&[("x.lua", "")]);
        let plugins = load(td.path());
        assert!(plugins.run("nothing", &[], editing("")).is_none());
        assert_eq!(plugins.command_owner("nothing"), None);
    }
}
