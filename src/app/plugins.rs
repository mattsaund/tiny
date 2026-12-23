//! Plugins, from tiny's side: what they are shown, and doing what they ask.
//!
//! The plugins themselves (loading them, calling into Lua, keeping a broken
//! one from hanging the window) are [`crate::plugins`]. This is the seam: a
//! [`Snapshot`] goes out before each call, and the [`Effect`]s that come back
//! are carried out here, once the plugin has returned. See that module's docs
//! for why a plugin never reaches into `App` directly.

use std::path::Path;

use anyhow::anyhow;

use crate::files::media;
use crate::plugins::{Edit, Effect, Plugins, Snapshot};
use crate::text::editor::Editor;

use super::App;
use super::mode::Focus;
use super::parts::plural;
use super::preview::Preview;
use super::sentence::{self, Sentence};

impl App {
    /// Load every plugin in the plugins folder, replacing any loaded before.
    /// Called once at startup, and again by `*reload`.
    ///
    /// The first plugin that failed to load is named on the status line;
    /// tiny carries on without it either way.
    pub fn load_plugins(&mut self) {
        let Some(dir) = self.plugins_dir.clone() else {
            return;
        };
        self.plugins = Plugins::load(&dir, self.root(), &self.config);
        for name in self.plugins.commands() {
            // It would never run, as what tiny knows comes first.
            if !matches!(sentence::parse(&name), Sentence::Other { .. }) {
                self.plugins
                    .refuse(&name, "means something in tiny already");
            }
        }
        let asked = std::mem::take(&mut self.plugins.startup);
        self.apply_plugin_effects(asked, None);
        if let Some(first) = self.plugins.errors.first() {
            self.status = format!("plugin {first}");
        }
    }

    /// At startup, once the plugins are loaded: a file named on the command
    /// line was opened before there was anyone to tell.
    pub fn tell_plugins_what_is_open(&mut self) {
        if let (Focus::Editor, Preview::Buffer { path, .. }) = (self.focus, &self.preview) {
            let path = path.clone();
            self.plugin_event("open", &path);
        }
    }

    /// What a plugin can read: the project, and a file.
    ///
    /// For a command, the file is what the cursor is on and the one open in
    /// the right pane, whether or not it has the keyboard, so a command run
    /// from the browser can work on the note under the cursor. For an event,
    /// it is the file the event is about, which is not always that one:
    /// saving a folder saves every file in it.
    fn plugin_snapshot(&self, about: Option<&Path>) -> Snapshot {
        let (path, editing) = match about {
            Some(path) => (Some(path), self.buffers.get(path)),
            None => (self.selected_path(), self.active_buffer()),
        };
        Snapshot {
            root: self.root().to_string_lossy().into_owned(),
            path: path.map(|p| p.to_string_lossy().into_owned()),
            file: editing.map(Editor::draft),
            config: self.config.clone(),
            event: about.is_some(),
            elsewhere: false,
        }
    }

    /// `*name`, for a command a plugin added. `None` when no plugin did, so
    /// the caller can say it is not a command at all.
    pub(super) fn run_plugin_command(
        &mut self,
        name: &str,
        args: &[String],
    ) -> Option<anyhow::Result<String>> {
        let snapshot = self.plugin_snapshot(None);
        let outcome = self.plugins.run(name, args, snapshot)?;
        Some(match outcome {
            Ok(effects) => {
                let said = effects.iter().any(|e| matches!(e, Effect::Status(_)));
                self.apply_plugin_effects(effects, None);
                // A plugin that said nothing still did something.
                Ok(if said {
                    String::new()
                } else {
                    format!("ran *{name}")
                })
            }
            Err(e) => Err(anyhow!("plugin {e}")),
        })
    }

    /// Tell the plugins that `path` was opened or saved, and do what they ask
    /// to that file.
    ///
    /// Not while doing what an earlier event asked: a hook on `open` that
    /// opens a file would otherwise hear about its own open, and open it
    /// again, until the stack ran out.
    pub(super) fn plugin_event(&mut self, event: &str, path: &Path) {
        if self.in_plugin_event || !self.plugins.listens(event) {
            return;
        }
        let snapshot = self.plugin_snapshot(Some(path));
        let (effects, errors) = self.plugins.fire(event, path, snapshot);
        self.in_plugin_event = true;
        self.apply_plugin_effects(effects, Some(path));
        self.in_plugin_event = false;
        if let Some(first) = errors.first() {
            self.status = format!("plugin {first}");
        }
    }

    /// Tell the plugins that `path` was saved. What they make of it is what was
    /// meant to be saved, so it is written once more, without a word to them.
    pub(super) fn tell_plugins_of_a_save(&mut self, path: &Path) {
        self.plugin_event("save", path);
        let Some(ed) = self.buffers.get_mut(path).filter(|ed| ed.dirty) else {
            return;
        };
        let saved = ed.save();
        self.note_file(path);
        if let Err(e) = saved {
            self.status = format!("save failed: {e}");
        }
    }

    /// Carry out what a plugin asked for, in the order it asked, to the file
    /// it was shown: `about`, or the one in the right pane until it opens
    /// another.
    ///
    /// The edits go through the editor's own methods, so they are undone and
    /// mark the file unsaved like any other change: a plugin can change a file,
    /// but never write one behind your back. All of what it does to a file at
    /// once is one step of undo.
    fn apply_plugin_effects(&mut self, effects: Vec<Effect>, about: Option<&Path>) {
        let mut file = match about {
            Some(path) => Some(path.to_path_buf()),
            None => self.active_buffer().map(|ed| ed.path.clone()),
        };
        // What is still to be done to that file.
        let mut edits = Vec::new();
        for effect in effects {
            match effect {
                Effect::Status(message) => {
                    self.status = message.replace(char::is_control, " ");
                }
                Effect::Edit(edit) => edits.push(edit),
                Effect::Open(path) => {
                    self.edit_as_a_plugin(file.as_deref(), std::mem::take(&mut edits));
                    // From the project folder, unless it says all of where.
                    let path = self.root().join(path);
                    let opened = self.open_path(&path);
                    // With nothing opened, what was meant for it is not for
                    // the file that was there before.
                    if about.is_none() {
                        file = opened.then_some(path);
                    }
                }
                // Already checked against a spare config when the plugin
                // asked, so this does not fail in practice; if it ever did,
                // the reason goes on the status line rather than nowhere.
                Effect::Set(name, value) => {
                    if let Err(e) = self.change_setting(&name, &value) {
                        self.status = format!("plugin: {e}");
                    }
                }
            }
        }
        self.edit_as_a_plugin(file.as_deref(), edits);
    }

    /// Make `edits` to `file`, if it is one that can be edited, as one step.
    fn edit_as_a_plugin(&mut self, file: Option<&Path>, edits: Vec<Edit>) {
        let buffer = file.and_then(|path| self.buffers.get_mut(path));
        if let Some(ed) = buffer.filter(|_| !edits.is_empty()) {
            ed.as_one_step(|ed| edits.iter().for_each(|edit| edit.apply(ed)));
        }
    }

    /// The settings area's `Plugins` button: the folder, in the desktop's own
    /// file manager, made first if this is the first time, so there is
    /// somewhere to drop a plugin.
    pub(super) fn open_plugins_folder(&mut self) {
        let Some(dir) = self.plugins_dir.clone() else {
            self.status = "there is no config folder to keep plugins in".into();
            return;
        };
        if let Err(e) = std::fs::create_dir_all(&dir) {
            self.status = format!("cannot make {}: {e}", dir.display());
            return;
        }
        self.status = match media::open_with_desktop(&dir) {
            Ok(()) => format!(
                "opened {}, {} plugin{} loaded",
                dir.display(),
                self.plugins.loaded.len(),
                plural(self.plugins.loaded.len())
            ),
            Err(e) => format!("{e:#}; the folder is {}", dir.display()),
        };
    }
}
