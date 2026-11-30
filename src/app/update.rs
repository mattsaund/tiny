//! Asking whether to install a newer tiny.
//!
//! The asking of GitHub is [`crate::update`]'s; this is the asking of the
//! person. The answer comes back on a thread whenever it comes back, and the
//! question is put only once they are somewhere it cannot be answered by
//! accident: in the browser, with nothing else open. Put while they were
//! typing, the very next letter of a sentence (a `y`) would answer it.
//!
//! # What each answer does
//!
//! `y` does not install anything here. It asks to quit, the way `Ctrl+Q`
//! does (saving first, or not, if anything is unsaved) and leaves the
//! version in [`App::update_on_exit`] for `main` to install once the terminal
//! is an ordinary terminal again.
//!
//! `n` is for good. It turns `update_check` off, for this run and in
//! `tiny.conf`, so no start asks again. Updating is then the person's to ask
//! for: the settings' Update button, `*update`, `tiny --update`, or the install
//! line. Those always answer, whatever was said to the question.
//!
//! Esc is not now. Nothing is changed, this run does not ask again, and the
//! next start does.

use crate::config::{CONF_NAME, Config};
use crate::update;

use super::App;
use super::mode::{Confirm, ConfirmKind, Focus, Mode, Settings, Window};

/// Who asked whether a newer tiny is out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Asker {
    /// tiny itself, as it starts. Nobody is waiting, so no news says nothing,
    /// and the question waits for a moment it cannot be answered by accident.
    Start,
    /// `*update`: asked for, so the answer is said whatever it is, and the
    /// question goes up wherever you are.
    Command,
    /// The settings' Update button: likewise, and over the settings.
    Settings,
}

impl App {
    /// As tiny starts: ask GitHub, on a thread, whether a newer one is out.
    pub fn start_update_check(&mut self) {
        self.ask_github(Asker::Start);
    }

    /// Ask GitHub, on a thread, for `asker`. One check is out at a time, so a
    /// person asking while the startup's is out takes on the answer that is
    /// already coming.
    fn ask_github(&mut self, asker: Asker) {
        self.update_asker = asker;
        if self.update_check.is_none() {
            self.update_check = Some(update::Check::start());
        }
    }

    /// Collect the check's answer, and put the question if it is time to.
    /// Returns whether anything on screen changed. Called on the event loop's
    /// idle tick.
    pub fn poll_update(&mut self) -> bool {
        let mut changed = false;
        if let Some(answer) = self.update_check.as_ref().and_then(|c| c.finished()) {
            self.update_check = None;
            let asked_for = self.update_asker != Asker::Start;
            match answer {
                update::Answer::Newer(version) => self.update_found = Some(version),
                update::Answer::Newest if asked_for => {
                    self.status = format!("tiny {} is the newest", update::running());
                    changed = true;
                }
                // Not "the newest": nobody could be asked.
                update::Answer::Unknown if asked_for => {
                    self.status = format!(
                        "could not ask GitHub (offline, or no curl?); this is tiny {}",
                        update::running()
                    );
                    changed = true;
                }
                _ => {}
            }
        }
        if self.update_found.is_some() && self.can_ask_about_update() {
            let version = self.update_found.take().unwrap_or_default();
            self.offer_update(version);
            changed = true;
        }
        changed
    }

    /// Whether the question can go up now without catching a keystroke meant
    /// for something else.
    fn can_ask_about_update(&self) -> bool {
        match &self.mode {
            Mode::Normal => {
                self.update_asker != Asker::Start
                    || (self.window == Window::Main && (self.focus == Focus::Tree || !self.entered))
            }
            // Over the settings, if that is where it was asked for, but not
            // while a value is being typed there.
            Mode::Settings(s) => self.update_asker == Asker::Settings && s.editing.is_none(),
            _ => false,
        }
    }

    /// Put the question: the window the user asked for, in the words they
    /// asked for it.
    pub(super) fn offer_update(&mut self, version: String) {
        self.update_asker = Asker::Start;
        let from_settings = matches!(self.mode, Mode::Settings(_));
        self.mode = Mode::Confirm(Confirm {
            message: format!(
                "tiny has been updated to version {version}, would you like to update now?  (y/n)"
            ),
            kind: ConfirmKind::Update {
                version,
                from_settings,
            },
        });
    }

    /// `y`: leave, and install on the way out. Unsaved work gets the same
    /// question a quit gets, and taking that question back takes the update
    /// back with it.
    pub(super) fn begin_update(&mut self, version: String) {
        self.update_on_exit = Some(version);
        self.request_quit_to("updating");
    }

    /// `n`: no, and for good. Turned off in `tiny.conf` by its one line, so
    /// nothing else unsaved in this session is written with it.
    ///
    /// With no file to keep the answer in, or one that cannot be written, the
    /// answer lasts this run, and the line says the next start asks.
    pub(super) fn decline_update(&mut self, from_settings: bool) {
        self.update_found = None;
        self.config.update_check = false;
        let kept = match &self.config_path {
            Some(path) => Config::write_setting(path, "update_check", "false"),
            None => Err(anyhow::anyhow!("there is no {CONF_NAME} to keep it in")),
        };
        self.status = match kept {
            Ok(()) => format!("staying on {}, not asked again", update::running()),
            Err(e) => format!(
                "staying on {} for now, but the next start asks again: {e:#}",
                update::running()
            ),
        };
        self.leave_update_question(from_settings);
    }

    /// Esc: not now. Not asked again this run, and asked again the next.
    pub(super) fn postpone_update(&mut self, from_settings: bool) {
        self.status = format!("staying on {} for now", update::running());
        self.leave_update_question(from_settings);
    }

    /// Back where the question was put from: the settings' Update button, or
    /// nothing open.
    fn leave_update_question(&mut self, from_settings: bool) {
        if from_settings {
            self.mode = Mode::Settings(Settings::on_button("Update"));
        }
    }

    /// `*update`: offer what is already known to be newer, or go and ask.
    pub(super) fn cmd_update(&mut self) -> anyhow::Result<String> {
        if update::managed_by_package() {
            return Ok(update::PACKAGED.into());
        }
        if let Some(version) = self.update_found.take() {
            self.offer_update(version);
            return Ok(String::new());
        }
        self.ask_github(Asker::Command);
        Ok("asking GitHub for a newer tiny".into())
    }

    /// The settings' Update button. The question goes up over the settings, at
    /// once if a newer tiny is known and otherwise when GitHub answers; until
    /// then, the settings stay open and the line says what is going on.
    pub(super) fn update_from_settings(&mut self) {
        if update::managed_by_package() {
            self.status = update::PACKAGED.into();
            return;
        }
        if let Some(version) = self.update_found.take() {
            self.offer_update(version);
            return;
        }
        self.ask_github(Asker::Settings);
        self.status = "asking GitHub for a newer tiny".into();
    }
}
