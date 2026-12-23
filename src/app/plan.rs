//! What a command would do, here, now, and then doing it.
//!
//! [`super::sentence`] reads a line into words with parts; this is the half
//! that knows the project. It finds the files a sentence names, counts what a
//! replace would touch, and settles every question into a [`Plan`], which
//! the bar describes while you type, and which Enter carries out. The two are
//! one thing on purpose: the line under the bar says what Enter will do
//! because it is reading the very plan Enter will follow.
//!
//! # Names
//!
//! A sentence says `notes`, not `projects/2026/notes`. [`App::find`] looks a
//! name up the way a person would mean it: as a path from the folder you are
//! in, then from the top of the project, then as the name of any one file or
//! folder anywhere in it. When several answer to a name the plan stops and
//! lists them rather than picking one: copying into the wrong `notes` is
//! worse than being asked which.
//!
//! The project's files are listed once while the bar is open, so looking a
//! name up as you type is a lookup and not a walk; running the command lists
//! them afresh, so what Enter acts on is the disk as it is.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::anyhow;

use crate::files::{self, display_name};
use crate::parallel::{give_back_memory, par_map, par_map_on};
use crate::text::definitions;
use crate::text::editor::Editor;
use crate::text::highlight::Highlighter;
use crate::text::markdown;
use crate::text::search::{self, Count, Hit, HitKind, Listing, Needle, Report, Search};

use super::App;
use super::mode::{Confirm, ConfirmKind, Focus, Mode, Window as AppWindow};
use super::parts::{as_on_disk, plural, safe_join};
use super::preview::{Preview, read_editable};
use super::sentence::{Closing, Place, Sentence, Target, Window};

/// Most places a `goto` collects before it stops counting.
const MAX_SPOTS: usize = 1000;

/// Past this many code files, the bar does not read them all to say how many
/// functions answer to a name: it says it will look, and Enter looks.
const MAX_PREVIEW_CODE_FILES: usize = 2000;

/// How many lines of code a pause in typing may parse for `goto function`,
/// for each thread it reads on: what a core reads in a tenth of a second or
/// so. A name half typed can be a word in most of a project (`next`, `get`);
/// past this, the bar says Enter will look rather than stop to look, and as
/// the name grows it says fewer files and is read.
const PREVIEW_LINES_PER_THREAD: usize = 2000;

/// The most threads `goto function` reads code on while the name is typed.
/// Each keeps memory of its own until the bar closes: the allocator's, and
/// every pattern of every grammar it ran, ready to run again. On a machine
/// with 28 threads that came to 250 MB while the bar was open, against 120 MB
/// on eight. Enter reads on every core, since the bar closes as soon as that
/// reading is done, and the copy of the grammars goes with all it built.
const PREVIEW_THREADS: usize = 8;

/// What a plan is, in place of one, while the whole project has to be looked through
/// for it and that takes longer than there is time for between two frames. It goes on
/// from there when the same is planned again, see [`Unfinished`].
pub(super) const STILL_LOOKING: &str = "looking through the project";

/// How far whatever looks through the whole project had got when its time was up, see
/// [`App::settle`]. In all but a big one it is always done before that.
#[derive(Debug, Default)]
pub(super) struct Unfinished {
    listing: Option<Listing>,
    /// The lines with a word on them, or with something anywhere in it.
    lines: Option<(String, bool, Search)>,
    count: Option<Count>,
}

/// How many files are looked through for something before the time is.
const FILES_AT_A_TIME: usize = if cfg!(test) { 3 } else { 4096 };

/// All there is of something in the first so many files of the project.
#[derive(Debug)]
struct SoFar<T> {
    files: usize,
    found: Vec<T>,
}

impl<T> Default for SoFar<T> {
    fn default() -> Self {
        SoFar {
            files: 0,
            found: Vec::new(),
        }
    }
}

impl<T> SoFar<T> {
    /// Look through the rest of the `files` as well, or as many of them as there is time
    /// for until it is `until`. All there is, once that was all of them.
    fn go_on(
        &mut self,
        files: &[PathBuf],
        until: Option<Instant>,
        in_some: impl Fn(&[PathBuf]) -> Vec<T>,
    ) -> Result<&[T], String> {
        for some in files[self.files..].chunks(FILES_AT_A_TIME) {
            self.found.extend(in_some(some));
            self.files += some.len();
            if search::is_past(until) && self.files < files.len() {
                return Err(STILL_LOOKING.into());
            }
        }
        Ok(&self.found)
    }
}

/// Every file and folder in the project, listed once for looking names up in,
/// and, once a `goto` has asked, which of them are code and every heading, so typing
/// the rest of a name filters a list rather than reading the project again.
#[derive(Debug, Default)]
pub struct Names {
    files: Vec<PathBuf>,
    folders: Vec<PathBuf>,
    /// Every file and folder name, each once, sorted, see [`sorted_names`].
    sorted: Vec<String>,
    /// Each file's path from the root, and each folder's, lowercased with
    /// forward slashes: what a typed name is compared with, made once
    /// rather than for every entry on every keystroke.
    files_rel: Vec<String>,
    folders_rel: Vec<String>,
    /// The files that are code.
    code: SoFar<PathBuf>,
    /// Every markdown heading, by its title in lower case.
    headings: SoFar<(String, Hit)>,
}

/// What reading code for its definitions keeps while the bar is open: the
/// copy of the grammars it reads with, with the patterns they have built for
/// every thread that ran them. When the bar closes it goes, and that memory is
/// handed back, see [`App::forget_reading`].
pub(super) struct Reading {
    grammars: Highlighter,
}

/// What `goto function` found in each file it parsed, kept from one bar to the
/// next: the names and places of what is defined, which is little, checked
/// against what the file says now before it is used. Running the same `goto`
/// again, to go on to the next place, parses nothing. Only the files that
/// said the name the last command looked for are kept.
pub(super) type Found = HashMap<PathBuf, Parsed>;

/// One file as it was parsed for its definitions.
pub(super) struct Parsed {
    /// What the file said, as a hash: one that says something else since is
    /// parsed again.
    text: u64,
    /// How many of its lines were read, from the top.
    lines: usize,
    defined: Vec<(String, Hit)>,
}

impl Reading {
    fn new() -> Self {
        Reading {
            grammars: Highlighter::grammars(),
        }
    }
}

impl std::fmt::Debug for Reading {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Reading")
    }
}

impl std::fmt::Debug for Parsed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Parsed({} lines, {} defined)",
            self.lines,
            self.defined.len()
        )
    }
}

/// What `text` says, as a number to compare with what it said before.
fn hash_of(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

#[cfg(test)]
thread_local! {
    /// How many files this thread's `goto function` has parsed, for the
    /// tests to see what was parsed again and what was not.
    pub(super) static FILES_PARSED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
impl App {
    /// Whether the copy of the grammars `goto function` reads with is held.
    pub(super) fn grammars_held(&self) -> bool {
        self.reading.is_some()
    }

    /// The files whose definitions `goto function` keeps, by name and sorted.
    pub(super) fn definitions_read(&self) -> Vec<String> {
        let mut read: Vec<String> = self
            .found
            .keys()
            .map(|p| {
                p.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        read.sort();
        read
    }
}

impl Names {
    /// Every file and folder name, each once, sorted: what Tab offers.
    pub fn all_names(&self) -> &[String] {
        &self.sorted
    }
}

/// Every file and folder name, each once, sorted. A folder's ends with a
/// separator, the way a typed path to one would, so Tab can carry straight on
/// into it. Made once when the project is listed, rather than on every frame
/// the bar offers a completion.
fn sorted_names(files: &[PathBuf], folders: &[PathBuf]) -> Vec<String> {
    let name = |p: &PathBuf| p.file_name().map(|n| n.to_string_lossy().into_owned());
    let mut out: Vec<String> = files
        .iter()
        .filter_map(name)
        .chain(
            folders
                .iter()
                .filter_map(name)
                .map(|n| format!("{n}{}", std::path::MAIN_SEPARATOR)),
        )
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// Whether `wanted` is the last of `rel`: the name of what is there, or that and some of
/// the folders it is in. Both as [`Names`] has them.
fn answers_to(rel: &str, wanted: &str) -> bool {
    rel.strip_suffix(wanted)
        .is_some_and(|before| before.is_empty() || before.ends_with('/'))
}

/// What a name may be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Want {
    File,
    Folder,
    Either,
}

/// A command with every name in it found and every count counted.
#[derive(Debug)]
pub(super) enum Plan {
    /// Go to one of several places: `which` is the one this run goes to.
    Jump {
        spots: Vec<Hit>,
        which: usize,
        what: String,
    },
    /// A line of a file; `None` for the one open now.
    Line {
        path: Option<PathBuf>,
        line: usize,
    },
    Open(PathBuf),
    Reveal(PathBuf),
    Window(Window),
    Copy {
        from: PathBuf,
        to: PathBuf,
    },
    Move {
        from: PathBuf,
        to: PathBuf,
    },
    Delete(PathBuf),
    New {
        path: PathBuf,
        folder: bool,
    },
    ReplaceProject {
        needle: Needle,
        with: String,
        report: Report,
    },
    ReplaceFile {
        path: PathBuf,
        needle: Needle,
        with: String,
        count: usize,
    },
    Set(Vec<String>),
    Commit(String),
    Init,
    Branch(super::branches::BranchPlan),
    Publish(super::publish::Publish),
    Clone(super::publish::Cloning),
    /// Another folder as the project, see `cd`.
    Project(PathBuf),
    Reload,
    Update,
    Save,
    Quit,
    Split {
        stacked: bool,
    },
    Close(Closing),
    Terminal,
    Record,
    Play(usize),
    Plugin {
        name: String,
        args: Vec<String>,
    },
}

impl App {
    // ---- names ------------------------------------------------------------

    /// Until when the next thing to be looked for in the whole project may take.
    fn until(&self) -> Option<Instant> {
        self.plan_within.map(|within| Instant::now() + within)
    }

    /// List the project's files and folders, if they are not already.
    fn list_names(&mut self) -> Result<&Names, String> {
        if self.names.is_none() {
            let root = self.tree.root_path().to_path_buf();
            let begun = self.unfinished.listing.take();
            let mut listed = begun.unwrap_or_else(|| Listing::new(&root, &self.search_opts()));
            if !listed.go_on(self.until()) {
                self.unfinished.listing = Some(listed);
                return Err(STILL_LOOKING.into());
            }
            let lowered = |paths: &[PathBuf]| -> Vec<String> {
                paths
                    .iter()
                    .map(|p| {
                        p.strip_prefix(&root)
                            .unwrap_or(p)
                            .to_string_lossy()
                            .replace('\\', "/")
                            .to_lowercase()
                    })
                    .collect()
            };
            self.names = Some(Names {
                sorted: sorted_names(&listed.files, &listed.folders),
                files_rel: lowered(&listed.files),
                folders_rel: lowered(&listed.folders),
                files: listed.files,
                folders: listed.folders,
                ..Names::default()
            });
        }
        Ok(self.names.as_ref().expect("listed just above"))
    }

    /// Forget the listing, so the next lookup sees the disk as it is now.
    ///
    /// What `goto function` found stays: it is checked against what each file
    /// says now before it is used, so the listing made afresh when Enter runs
    /// a command does not parse it all again.
    pub(super) fn forget_names(&mut self) {
        self.names = None;
        self.unfinished = Unfinished::default();
        self.replace_count = None;
    }

    /// Let go of what reading code for `goto function` kept, once the bar it
    /// was for has closed, and hand the memory back.
    pub(super) fn forget_reading(&mut self) {
        if let Some(reading) = self.reading.take() {
            drop(reading);
            // The copy has gone, and every pattern it built on every thread.
            give_back_memory();
        }
    }

    /// A path as the project spells it: from the root, forward slashes.
    pub(super) fn rel(&self, path: &Path) -> String {
        let root = self.tree.root_path();
        if path == root {
            return format!("{}/", display_name(root));
        }
        path.strip_prefix(root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/")
    }

    /// The file, or folder, a sentence means by `place`.
    ///
    /// In order: what the cursor is on, for `this`; a path from the folder
    /// the cursor is in; a path from the top of the project; and then the
    /// name of any one thing in the project. Several things with the name is
    /// an error that lists them, so it can be said again more exactly.
    fn find(&mut self, place: &Place, want: Want) -> Result<PathBuf, String> {
        let name = match place {
            Place::This => return self.this(want),
            Place::Named(name) => name
                .trim()
                .trim_start_matches("./")
                .trim_end_matches(['/', '\\']),
        };
        if name.is_empty() {
            return self.this(want);
        }
        let root = self.tree.root_path().to_path_buf();
        let fits = |p: &Path| match want {
            Want::File => p.is_file(),
            Want::Folder => p.is_dir(),
            Want::Either => files::taken(p),
        };
        // A path that would leave the project from both places says so,
        // rather than being looked up as a name and not found.
        let mut escaped = None;
        for base in [self.creation_base(), root.clone()] {
            match safe_join(&base, name, &root) {
                Ok(p) if fits(&p) => return Ok(as_on_disk(&p, &root)),
                Ok(_) => escaped = None,
                Err(e) => escaped = escaped.or(Some(format!("{e:#}"))),
            }
        }
        if let Some(e) = escaped {
            return Err(e);
        }

        let wanted = name.replace('\\', "/").to_lowercase();
        self.list_names()?;
        let names = self.names.as_ref().expect("listed just above");
        let files = names.files.iter().zip(&names.files_rel);
        let folders = names.folders.iter().zip(&names.folders_rel);
        let pool: Vec<(&PathBuf, &String)> = match want {
            Want::File => files.collect(),
            Want::Folder => folders.collect(),
            Want::Either => files.chain(folders).collect(),
        };
        // The whole name first; then, for a file, the name without its
        // extension: `goto file readme` is plainly README.md. Never for a
        // folder, which has no extension to leave off.
        let by_name: Vec<&PathBuf> = pool
            .iter()
            .filter(|(_, rel)| answers_to(rel, &wanted))
            .map(|(p, _)| *p)
            .collect();
        let found = if by_name.is_empty() && !wanted.contains('/') && want != Want::Folder {
            names
                .files
                .iter()
                .zip(&names.files_rel)
                .filter(|(_, rel)| {
                    let file = rel.rsplit('/').next().unwrap_or(rel);
                    file.rsplit_once('.')
                        .is_some_and(|(stem, _)| stem == wanted)
                })
                .map(|(p, _)| p)
                .collect()
        } else {
            by_name
        };

        let what = match want {
            Want::File => "file",
            Want::Folder => "folder",
            Want::Either => "file or folder",
        };
        match found.as_slice() {
            [one] => Ok((*one).clone()),
            [] => Err(format!("no {what} called {name} in this project")),
            many => {
                let listed: Vec<String> = many.iter().take(3).map(|p| self.rel(p)).collect();
                let more = if many.len() > 3 {
                    format!(" and {} more", many.len() - 3)
                } else {
                    String::new()
                };
                Err(format!(
                    "{} things are called {name}: {}{more}. Say which, like {}",
                    many.len(),
                    listed.join(", "),
                    listed[0]
                ))
            }
        }
    }

    /// A file in the project called exactly `name`, or at exactly that path
    /// from a folder: unlike [`App::find`], never by its name without the
    /// extension, so `archive` is not `archive.md`.
    fn file_named(&mut self, name: &str) -> Result<Option<PathBuf>, String> {
        let wanted = name
            .trim()
            .trim_start_matches("./")
            .replace('\\', "/")
            .to_lowercase();
        let names = self.list_names()?;
        let mut files = names.files.iter().zip(&names.files_rel);
        let named = files.find(|(_, rel)| answers_to(rel, &wanted));
        Ok(named.map(|(path, _)| path.clone()))
    }

    /// What `this` is: the file being edited, or what the cursor is on.
    fn this(&self, want: Want) -> Result<PathBuf, String> {
        if let (Want::File | Want::Either, Preview::Buffer { path, .. }) = (want, &self.preview)
            && self.focus == Focus::Editor
        {
            return Ok(path.clone());
        }
        let row = self
            .selected_row()
            .ok_or_else(|| "nothing is selected".to_string())?;
        match want {
            Want::Folder if !row.is_dir => Ok(row
                .path
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| self.root().to_path_buf())),
            Want::File if row.is_dir => Err(format!("{} is a folder", row.name)),
            _ => Ok(row.path.clone()),
        }
    }

    /// The text of a file: the open buffer's, unsaved edits and all, or the
    /// disk's.
    fn text_of(&self, path: &Path) -> Option<String> {
        match self.buffers.get(path) {
            Some(ed) => Some(ed.to_text()),
            None => read_editable(path),
        }
    }

    /// Every file open with edits not yet saved that a walk of the project
    /// reaches: the ones a replace across the project changes in their
    /// buffers. One the search skips (in an ignored folder, hidden, or
    /// behind a link) is left alone, the way its copy on disk would be.
    pub(super) fn unsaved_in_reach(&mut self) -> Result<HashSet<PathBuf>, String> {
        let dirty: Vec<PathBuf> = self
            .dirty_buffers()
            .into_iter()
            .map(Path::to_path_buf)
            .collect();
        if dirty.is_empty() {
            return Ok(HashSet::new());
        }
        let names = self.list_names()?;
        Ok(dirty
            .into_iter()
            .filter(|p| names.files.contains(p))
            .collect())
    }

    // ---- planning ---------------------------------------------------------

    /// Turn a sentence into a plan, or say why it cannot be one.
    ///
    /// `line` is the command as typed, which is how running the same `goto`
    /// twice knows to go on to the next place rather than back to the first.
    pub(super) fn plan(&mut self, said: &Sentence, line: &str) -> Result<Plan, String> {
        match said {
            Sentence::Empty => Err("type a command, ? lists them".into()),
            Sentence::Incomplete(how) => Err(how.clone()),
            Sentence::Goto { target, within } => self.plan_goto(target, within.as_ref(), line),
            Sentence::Copy { from, to } => {
                let from = self.find(from, Want::Either)?;
                let to = self.destination(&from, to, true)?;
                Ok(Plan::Copy { from, to })
            }
            Sentence::Move { from, to, rename } => {
                let from = self.find(from, Want::Either)?;
                if from == self.tree.root_path() {
                    let verb = if *rename { "rename" } else { "move" };
                    return Err(format!("cannot {verb} the project folder itself"));
                }
                let to = self.destination(&from, to, !rename)?;
                Ok(Plan::Move { from, to })
            }
            Sentence::Delete(what) => {
                let path = self.find(what, Want::Either)?;
                if path == self.tree.root_path() {
                    return Err("cannot delete the project folder itself".into());
                }
                Ok(Plan::Delete(path))
            }
            Sentence::New {
                name,
                folder,
                within,
            } => {
                let base = match within {
                    Some(place) => self.find(place, Want::Folder)?,
                    None => self.creation_base(),
                };
                let path =
                    safe_join(&base, name, self.tree.root_path()).map_err(|e| format!("{e:#}"))?;
                if files::taken(&path) {
                    return Err(format!("{} already exists", self.rel(&path)));
                }
                Ok(Plan::New {
                    path,
                    folder: *folder,
                })
            }
            Sentence::Replace {
                find,
                with,
                within,
                whole_words,
            } => self.plan_replace(find, with, within.as_ref(), *whole_words),
            Sentence::Set(args) => Ok(Plan::Set(args.clone())),
            Sentence::Commit(message) => Ok(Plan::Commit(message.clone())),
            Sentence::Init => self.plan_init().map(|()| Plan::Init),
            Sentence::Branch { name, from } => self
                .plan_create_branch(name, from.as_deref())
                .map(Plan::Branch),
            Sentence::Switch(name) => self.plan_switch(name).map(Plan::Branch),
            Sentence::DeleteBranch(name) => self.plan_delete_branch(name).map(Plan::Branch),
            Sentence::RenameBranch { from, to } => self
                .plan_rename_branch(from.as_deref(), to)
                .map(Plan::Branch),
            Sentence::Merge(name) => self.plan_merge(name).map(Plan::Branch),
            Sentence::Publish(words) => self.plan_publish(words).map(Plan::Publish),
            Sentence::Clone { from, into } => {
                self.plan_clone(from, into.as_deref()).map(Plan::Clone)
            }
            Sentence::Project(typed) => self.plan_project(typed).map(Plan::Project),
            Sentence::Reload => Ok(Plan::Reload),
            Sentence::Update => Ok(Plan::Update),
            Sentence::Save => Ok(Plan::Save),
            Sentence::Quit => Ok(Plan::Quit),
            Sentence::Split { stacked } => Ok(Plan::Split { stacked: *stacked }),
            Sentence::Close(what) => Ok(Plan::Close(*what)),
            Sentence::Terminal => Ok(Plan::Terminal),
            Sentence::Record => Ok(Plan::Record),
            Sentence::Play(times) => Ok(Plan::Play(*times)),
            Sentence::Other { name, args } => {
                // A plugin's own command comes first; failing that, a word on
                // its own is a name to go to.
                if self.plugins.commands().iter().any(|c| c == name) {
                    return Ok(Plan::Plugin {
                        name: name.clone(),
                        args: args.clone(),
                    });
                }
                let whole = std::iter::once(name.as_str())
                    .chain(args.iter().map(String::as_str))
                    .collect::<Vec<_>>()
                    .join(" ");
                // While it is being typed, a word tiny does not know is most
                // likely a verb half-written. Only a file or folder that
                // answers to it is looked for (reading the whole project for
                // `cop` on the way to `copy` would be a waste) and Enter
                // looks for the rest.
                if self.planning_for_preview {
                    return match self.find(&Place::Named(whole.clone()), Want::Either) {
                        Ok(p) if p.is_dir() => Ok(Plan::Reveal(p)),
                        Ok(p) => Ok(Plan::Open(p)),
                        Err(e) if !e.starts_with("no ") => Err(e),
                        Err(_) => Err(format!(
                            "`{whole}` is not a command. Tab completes one, ? lists them"
                        )),
                    };
                }
                self.plan_goto(&Target::Anything(whole.clone()), None, line)
                    .map_err(|_| {
                        format!(
                            "`{whole}` is not a command or a name in this project. ? lists them"
                        )
                    })
            }
        }
    }

    /// Where something copied or moved to `to` ends up.
    ///
    /// A folder that answers to the name is gone *into*, when `into` allows
    /// it; otherwise `to` is the new name: beside the original if it is a
    /// bare name, from the top of the project if it has a slash in it.
    ///
    /// An existing path is refused. So, for a copy or a move, is naming a
    /// file the project already has anywhere: that file is almost certainly
    /// the one meant, and writing a second beside the original would be a
    /// surprise. A rename names the new name and nothing else, so only its
    /// own path counts.
    fn destination(&mut self, from: &Path, to: &str, into: bool) -> Result<PathBuf, String> {
        let name = from
            .file_name()
            .ok_or_else(|| "that has no name to keep".to_string())?
            .to_os_string();
        if into {
            match self.find(&Place::Named(to.to_string()), Want::Folder) {
                Ok(folder) => {
                    let path = folder.join(name);
                    if files::taken(&path) {
                        return Err(format!("{} already exists", self.rel(&path)));
                    }
                    return Ok(path);
                }
                // Several folders called that is a question, not a new name.
                Err(e) if !e.starts_with("no ") => return Err(e),
                Err(_) => {}
            }
            if let Some(there) = self.file_named(to)? {
                return Err(format!("{} already exists", self.rel(&there)));
            }
        }
        let root = self.tree.root_path().to_path_buf();
        let base = if to.contains(['/', '\\']) {
            root.clone()
        } else {
            from.parent().map(Path::to_path_buf).unwrap_or(root.clone())
        };
        let path = safe_join(&base, to, &root).map_err(|e| format!("{e:#}"))?;
        // The folders on the way as the disk spells them, and the name itself
        // as typed: a rename may be changing exactly its case.
        let path = match (path.parent(), path.file_name()) {
            (Some(dir), Some(name)) => as_on_disk(dir, &root).join(name),
            _ => path,
        };
        // On a disk that ignores case, a rename to `readme.md` finds
        // `README.md` already there, being itself.
        if files::taken(&path) && !super::fileops::same_file(&path, from) {
            return Err(format!("{} already exists", self.rel(&path)));
        }
        Ok(path)
    }

    fn plan_goto(
        &mut self,
        target: &Target,
        within: Option<&Place>,
        line: &str,
    ) -> Result<Plan, String> {
        // Which file to look in, when one was named. Folders and windows are
        // not looked for inside anything.
        let file = match (target, within) {
            (Target::File(_) | Target::Folder(_) | Target::Window(_), _) | (_, None) => None,
            (_, Some(place)) => Some(self.find(place, Want::File)?),
        };
        let spots = match target {
            Target::Line(n) => {
                let path = file;
                if path.is_none() && !matches!(self.preview, Preview::Buffer { .. }) {
                    return Err(format!("no file open, say which: line {n} in notes.md"));
                }
                if *n == 0 {
                    return Err("lines are counted from 1".into());
                }
                return Ok(Plan::Line { path, line: *n });
            }
            Target::File(name) => {
                return self
                    .find(&Place::Named(name.clone()), Want::File)
                    .map(Plan::Open);
            }
            Target::Folder(name) => {
                return self
                    .find(&Place::Named(name.clone()), Want::Folder)
                    .map(Plan::Reveal);
            }
            Target::Window(w) => return Ok(Plan::Window(*w)),
            Target::Function(name) => self.definitions(name, file)?,
            Target::Heading(name) => self.headings(name, file)?,
            Target::Word(word) => self.occurrences(word, file, true)?,
            Target::Text(text) => self.occurrences(text, file, false)?,
            Target::Anything(name) => {
                // A file or folder by that name first, since that is what a
                // bare name most often is.
                match self.find(&Place::Named(name.clone()), Want::Either) {
                    Ok(p) if p.is_dir() => return Ok(Plan::Reveal(p)),
                    Ok(p) => return Ok(Plan::Open(p)),
                    Err(e) if !e.starts_with("no ") => return Err(e),
                    Err(_) => {}
                }
                let mut spots = match self.definitions(name, file.clone()) {
                    Err(why) if why == STILL_LOOKING => return Err(why),
                    found => found.unwrap_or_default(),
                };
                if spots.is_empty() {
                    spots = self.headings(name, file.clone())?;
                }
                if spots.is_empty() {
                    spots = self.occurrences(name, file, true)?;
                }
                spots
            }
        };
        if spots.is_empty() {
            let where_ = match within {
                Some(Place::Named(n)) => format!(" in {n}"),
                Some(Place::This) => " in this file".into(),
                None => String::new(),
            };
            return Err(format!("nothing{where_} matches {}", what_of(target)));
        }
        // The same command again goes on to the next place.
        let which = match &self.last_jump {
            Some((said, at)) if said == line.trim() => (at + 1) % spots.len(),
            _ => 0,
        };
        Ok(Plan::Jump {
            spots,
            which,
            what: what_of(target),
        })
    }

    /// Where functions called `name` are defined, in one file or the whole
    /// project. An exact match wins; failing any, the same name in another
    /// case.
    fn definitions(&mut self, name: &str, file: Option<PathBuf>) -> Result<Vec<Hit>, String> {
        if file.is_none() {
            self.list_names()?;
        }
        let until = self.until();
        let reading = self.reading.get_or_insert_with(Reading::new);
        let code = |some: &[PathBuf]| -> Vec<PathBuf> {
            let is_code = |f: &&PathBuf| definitions::is_code(f, &reading.grammars);
            some.iter().filter(is_code).cloned().collect()
        };
        let only = file.map(|f| code(&[f]));
        let code = match &only {
            Some(code) => code,
            None => {
                let names = self.names.as_mut().expect("listed just above");
                names.code.go_on(&names.files, until, code)?
            }
        };
        // Too much to read on a pause in typing; Enter reads it.
        let most = self.planning_for_preview.then(|| {
            let threads = crate::parallel::threads().min(PREVIEW_THREADS);
            (MAX_PREVIEW_CODE_FILES, PREVIEW_LINES_PER_THREAD * threads)
        });
        read_definitions(&self.buffers, reading, &mut self.found, code, most, name)
            .map_err(|code| format!("Enter looks for function {name} in {code} code files"))
    }

    /// Markdown headings with `name` in them, ignoring case, in one file or
    /// the whole project: the ones that say exactly that first.
    fn headings(&mut self, name: &str, file: Option<PathBuf>) -> Result<Vec<Hit>, String> {
        if let Some(f) = file {
            return Ok(titled(&read_headings(&self.buffers, &[f]), name));
        }
        self.list_names()?;
        let until = self.until();
        let names = self.names.as_mut().expect("listed just above");
        let in_some = |some: &[PathBuf]| read_headings(&self.buffers, some);
        let all = names.headings.go_on(&names.files, until, in_some)?;
        Ok(titled(all, name))
    }

    /// Every line `what` is on, as a whole word or anywhere, in one file, or
    /// across the project.
    fn occurrences(
        &mut self,
        what: &str,
        file: Option<PathBuf>,
        whole: bool,
    ) -> Result<Vec<Hit>, String> {
        let opts = search::Opts {
            max_results: MAX_SPOTS,
            ..self.search_opts()
        };
        let begun = self.unfinished.lines.take();
        let mut search = match begun {
            Some((said, as_word, search)) if file.is_none() && said == what && as_word == whole => {
                search
            }
            _ => match Search::lines(self.tree.root_path(), what, whole, &opts) {
                Some(search) => search,
                None => return Ok(Vec::new()),
            },
        };
        if let Some(path) = file {
            search.take(&path, self.text_of(&path));
        } else if !search.go_on(self.until()) {
            self.unfinished.lines = Some((what.to_string(), whole, search));
            return Err(STILL_LOOKING.into());
        }
        Ok(search.hits())
    }

    fn plan_replace(
        &mut self,
        find: &str,
        with: &str,
        within: Option<&Place>,
        whole_words: bool,
    ) -> Result<Plan, String> {
        let needle = Needle::read(find, whole_words)?;
        let as_what = if whole_words {
            ""
        } else {
            " (inside words too)"
        };
        match within {
            None => {
                let report = match &self.replace_count {
                    // Only the replacement has changed since the last pause.
                    Some((counted, report)) if *counted == needle => *report,
                    _ => {
                        let report = self.count_in_project(&needle)?;
                        self.replace_count = Some((needle.clone(), report));
                        report
                    }
                };
                if report.occurrences == 0 {
                    return Err(format!("`{find}` is not in this project{as_what}"));
                }
                Ok(Plan::ReplaceProject {
                    needle,
                    with: with.to_string(),
                    report,
                })
            }
            Some(place) => {
                let path = self.find(place, Want::File)?;
                let text = self
                    .text_of(&path)
                    .ok_or_else(|| format!("{} is not a text file", self.rel(&path)))?;
                let count = needle.find_in(&text).len();
                if count == 0 {
                    return Err(format!("`{find}` is not in {}{as_what}", self.rel(&path)));
                }
                Ok(Plan::ReplaceFile {
                    path,
                    needle,
                    with: with.to_string(),
                    count,
                })
            }
        }
    }

    /// How many times, and in how many files, `needle` is in the project.
    /// A file open with unsaved edits is counted as it is on screen, which
    /// is the copy the replace will change.
    fn count_in_project(&mut self, needle: &Needle) -> Result<Report, String> {
        let unsaved = self.unsaved_in_reach()?;
        let begun = self.unfinished.count.take();
        let mut count = begun
            .filter(|count| count.needle == *needle)
            .unwrap_or_else(|| Count::new(self.tree.root_path(), needle, &self.search_opts()));
        if !count.go_on(self.until(), &unsaved) {
            self.unfinished.count = Some(count);
            return Err(STILL_LOOKING.into());
        }
        let mut report = count.report;
        for path in &unsaved {
            let n = needle.find_in(&self.buffers[path].to_text()).len();
            if n > 0 {
                report.files += 1;
                report.occurrences += n;
            }
        }
        Ok(report)
    }

    // ---- saying what it will do --------------------------------------------

    /// What Enter would do, in a few words: the line under the bar.
    pub(super) fn describe(&self, plan: &Plan) -> String {
        match plan {
            Plan::Jump { spots, which, what } => {
                let h = &spots[*which];
                let place = format!("{}:{}", self.rel(&h.path), h.line + 1);
                if spots.len() == 1 {
                    format!("goes to {what} at {place}")
                } else {
                    let files = distinct_files(spots);
                    format!(
                        "goes to {what} at {place}: {} of {}{} in {files} file{}; again for the next",
                        which + 1,
                        spots.len(),
                        if spots.len() >= MAX_SPOTS { "+" } else { "" },
                        plural(files)
                    )
                }
            }
            Plan::Line { path, line } => match path {
                Some(p) => format!("goes to line {line} of {}", self.rel(p)),
                None => format!("goes to line {line}"),
            },
            Plan::Open(p) => format!("opens {}", self.rel(p)),
            Plan::Reveal(p) => format!("shows the folder {}/", self.rel(p)),
            Plan::Window(w) => match w {
                Window::Browser => "goes back to the browser".into(),
                Window::Git => "opens git".into(),
                Window::Help => "shows every key and command".into(),
                Window::Settings => "opens the settings".into(),
            },
            Plan::Copy { from, to } => {
                format!("copies {} to {}", self.rel(from), self.rel(to))
            }
            Plan::Move { from, to } => {
                format!("moves {} to {}", self.rel(from), self.rel(to))
            }
            Plan::Delete(p) => format!("deletes {}, asks first", self.rel(p)),
            Plan::New { path, folder } => format!(
                "makes the {} {}",
                if *folder { "folder" } else { "file" },
                self.rel(path)
            ),
            Plan::ReplaceProject {
                needle,
                with,
                report,
            } => format!(
                "replaces {} occurrence{} of `{}` with `{with}` across {} file{}, asks first",
                report.occurrences,
                plural(report.occurrences),
                needle.text,
                report.files,
                plural(report.files)
            ),
            Plan::ReplaceFile {
                path,
                needle,
                with,
                count,
            } => format!(
                "replaces {count} occurrence{} of `{}` with `{with}` in {}, Ctrl+Z undoes it",
                plural(*count),
                needle.text,
                self.rel(path)
            ),
            Plan::Set(args) => match args.first() {
                Some(key) => format!("sets {key}"),
                None => "set what? set tab_width to 2".into(),
            },
            Plan::Commit(m) if m.is_empty() => "commit with what message?".into(),
            Plan::Commit(m) => format!("commits what is staged: {m}"),
            Plan::Init => "makes this folder a git repository".into(),
            Plan::Branch(b) => self.describe_branch(b),
            Plan::Publish(p) => self.describe_publish(p),
            Plan::Clone(c) => self.describe_clone(c),
            Plan::Project(dir) => format!("opens {} as the project", super::cd::shown(dir)),
            Plan::Reload => "reads the disk and the plugins again".into(),
            Plan::Update => "asks GitHub for a newer tiny".into(),
            Plan::Save => match self.dirty_buffers().len() {
                0 => "there is nothing to save".into(),
                n => format!("saves {n} file{}", plural(n)),
            },
            Plan::Quit => match self.dirty_buffers().len() {
                0 => "quits".into(),
                n => format!("asks about {n} unsaved file{}, then quits", plural(n)),
            },
            Plan::Split { stacked: false } => "a new pane beside this one".into(),
            Plan::Split { stacked: true } => "a new pane below this one".into(),
            Plan::Close(Closing::Pane) if self.split.is_none() => "only one pane".into(),
            Plan::Close(Closing::Pane) => "closes this pane".into(),
            Plan::Close(Closing::Others) => "closes every other pane".into(),
            Plan::Close(Closing::Terminal) => "closes the terminal".into(),
            Plan::Terminal => "the terminal".into(),
            Plan::Record if self.is_recording() => "stops recording".into(),
            Plan::Record => "starts recording keys".into(),
            Plan::Play(1) => "plays what was recorded".into(),
            Plan::Play(n) => format!("plays what was recorded {n} times"),
            Plan::Plugin { name, .. } => {
                let owner = self.plugins.command_owner(name).unwrap_or_default();
                format!("runs {owner}'s *{name}")
            }
        }
    }

    // ---- doing it -----------------------------------------------------------

    /// Carry a plan out, returning the status line to show, empty when the
    /// work set its own.
    pub(super) fn carry_out(&mut self, plan: Plan, line: &str) -> anyhow::Result<String> {
        match plan {
            Plan::Jump { spots, which, what } => {
                let hit = &spots[which];
                self.jump_to(hit);
                self.last_jump = Some((line.trim().to_string(), which));
                Ok(if spots.len() == 1 {
                    format!("found {what} at {}:{}", self.rel(&hit.path), hit.line + 1)
                } else {
                    format!("found {what}, {} of {}", which + 1, spots.len())
                })
            }
            // A line, a file or a folder is a place in the main window,
            // wherever the command was typed from.
            Plan::Line { path, line: n } => {
                self.window = AppWindow::Main;
                if let Some(p) = path
                    && !self.reveal(&p)
                {
                    return Err(anyhow!("{} is not in this project", self.rel(&p)));
                }
                let Some(ed) = self.active_buffer_mut() else {
                    return Err(anyhow!("that file cannot be opened as text"));
                };
                let line = (n - 1).min(ed.line_count().saturating_sub(1));
                ed.goto(line, 0);
                self.enter(Focus::Editor);
                Ok(format!("moved to line {}", line + 1))
            }
            Plan::Open(p) => {
                self.window = AppWindow::Main;
                if !self.reveal(&p) {
                    return Err(anyhow!("{} is not in this project", self.rel(&p)));
                }
                if matches!(self.preview, Preview::Buffer { .. }) {
                    self.focus_editor();
                }
                Ok(format!("opened {}", self.rel(&p)))
            }
            Plan::Reveal(p) => {
                self.window = AppWindow::Main;
                if !self.reveal(&p) {
                    return Err(anyhow!("{} is not in this project", self.rel(&p)));
                }
                self.tree.expand(&p);
                self.rebuild_rows();
                self.focus_tree();
                Ok(format!("opened {}/", self.rel(&p)))
            }
            Plan::Window(w) => {
                match w {
                    Window::Browser => self.show_window(AppWindow::Main),
                    Window::Git => self.show_window(AppWindow::Source),
                    Window::Help => self.mode = Mode::Help(0),
                    Window::Settings => self.open_settings(),
                }
                Ok(String::new())
            }
            Plan::Copy { from, to } => self.copy_entry(&from, &to),
            Plan::Move { from, to } => self.rename_path(&from, &to),
            Plan::Delete(p) => {
                self.arm_delete(&p)?;
                Ok(String::new())
            }
            Plan::New { path, folder } => {
                let root = self.tree.root_path().to_path_buf();
                let rel = path.strip_prefix(&root).unwrap_or(&path).to_path_buf();
                self.create_entry(&root, &rel.to_string_lossy(), folder)
            }
            Plan::ReplaceProject {
                needle,
                with,
                report,
            } => {
                // Rewriting many files on disk cannot be undone, so it asks.
                self.mode = Mode::Confirm(Confirm {
                    message: format!(
                        "Replace {} occurrence{} of `{}` with `{with}` across {} file{}?  (y/n)",
                        report.occurrences,
                        plural(report.occurrences),
                        needle.text,
                        report.files,
                        plural(report.files),
                    ),
                    kind: ConfirmKind::Replace {
                        find: needle,
                        replace: with,
                    },
                });
                Ok(String::new())
            }
            Plan::ReplaceFile {
                path,
                needle,
                with,
                count,
            } => self.replace_in_file(&path, &needle, &with, count),
            Plan::Set(args) => self.cmd_set(&args),
            Plan::Commit(m) => self.commit(&m),
            Plan::Init => self.init_repository(),
            Plan::Branch(b) => self.carry_out_branch(b),
            Plan::Publish(p) => self.publish(p),
            Plan::Clone(c) => self.clone_repository(c),
            Plan::Project(dir) => self.open_project(&dir),
            Plan::Reload => self.cmd_reload(),
            Plan::Update => self.cmd_update(),
            Plan::Save => Ok(self.save_everything()),
            Plan::Quit => {
                self.request_quit();
                Ok(String::new())
            }
            Plan::Split { stacked } => {
                self.split_pane(stacked);
                Ok(String::new())
            }
            Plan::Close(Closing::Pane) => {
                self.close_pane();
                Ok(String::new())
            }
            Plan::Close(Closing::Others) => {
                self.close_other_panes();
                Ok(String::new())
            }
            Plan::Close(Closing::Terminal) => {
                self.close_terminal();
                Ok(String::new())
            }
            Plan::Terminal => {
                self.open_terminal();
                Ok(String::new())
            }
            Plan::Record => {
                self.toggle_recording();
                Ok(String::new())
            }
            Plan::Play(times) => {
                self.play_macro(times);
                Ok(String::new())
            }
            Plan::Plugin { name, args } => self
                .run_plugin_command(&name, &args)
                .unwrap_or_else(|| Err(anyhow!("no plugin has *{name} any more"))),
        }
    }

    /// Replace in one file, in its buffer, as one step `Ctrl+Z` takes back,
    /// then open it, so that `Ctrl+Z` is right there.
    ///
    /// A file with no unsaved edits is saved straight after, so the disk says
    /// what the screen does, the same as a replace across the project. One
    /// that had edits of its own is left unsaved: saving it would write those
    /// too, and nobody asked for that.
    fn replace_in_file(
        &mut self,
        path: &Path,
        needle: &Needle,
        with: &str,
        count: usize,
    ) -> anyhow::Result<String> {
        if !self.buffers.contains_key(path) {
            let text = read_editable(path)
                .ok_or_else(|| anyhow!("cannot open {} as text", self.rel(path)))?;
            self.buffers.insert(
                path.to_path_buf(),
                Editor::from_str(path.to_path_buf(), &text),
            );
            self.note_file(path);
        }
        let ed = self.buffers.get_mut(path).expect("opened just above");
        let was_clean = !ed.dirty;
        let (text, _) = needle.replace_in(&ed.to_text(), with);
        ed.replace_all(&text);
        let saved = was_clean.then(|| ed.save());
        if saved.is_some() {
            self.note_file(path);
        }
        self.highlight_cache.clear();
        self.reveal(path);
        if matches!(self.preview, Preview::Buffer { .. }) {
            self.focus_editor();
        }
        Ok(format!(
            "replaced {count} occurrence{} of `{}` in {}{}",
            plural(count),
            needle.text,
            self.rel(path),
            match saved {
                Some(Ok(())) => String::new(),
                Some(Err(e)) => format!(", which could not be saved: {e}"),
                None => " (not saved yet)".into(),
            }
        ))
    }
}

/// A place in a file, as a search hit so the editor can jump to it.
fn spot(path: &Path, line: usize, col: usize, text: &str) -> Hit {
    Hit {
        path: path.to_path_buf(),
        kind: HitKind::Content,
        line,
        col,
        text: text.to_string(),
    }
}

/// How many files a list of places is spread over. Counted as a set: the
/// places are not always in file order (headings that say a name exactly come
/// before the ones that only contain it).
fn distinct_files(spots: &[Hit]) -> usize {
    spots
        .iter()
        .map(|h| h.path.as_path())
        .collect::<std::collections::HashSet<_>>()
        .len()
}

/// The words for what a `goto` looks for, as the status line says them.
fn what_of(target: &Target) -> String {
    match target {
        Target::Function(n) => format!("function {n}"),
        Target::Heading(n) => format!("heading {n}"),
        Target::Word(n) => format!("word {n}"),
        Target::Text(n) => format!("\"{n}\""),
        Target::Anything(n) => n.clone(),
        Target::Line(n) => format!("line {n}"),
        Target::File(n) | Target::Folder(n) => n.clone(),
        Target::Window(_) => String::new(),
    }
}

/// The definitions called `name` in the project's `code`, from the open buffer
/// where there is one, unsaved edits and all, on every core, or while the name is
/// typed (with `most`) on no more than [`PREVIEW_THREADS`].
///
/// Only a file `name` is written in, as a word of its own, can define it,
/// and only on a line it is written on, so no other file is parsed, and
/// none past the last such line. They are parsed with `reading`, the copy
/// of the grammars kept while the bar is open (see `text::definitions`),
/// and what each defines is kept in `found`. A key typed next, Enter, or
/// the same command run again parses a file again only if it says
/// something else now, or has to be read further than it was; and a name
/// half typed is seldom a word of its own anywhere. Once Enter has looked,
/// only the files that said the name are kept.
///
/// More code files than the first of `most` are not looked through, nor
/// more lines than its second parsed, and how many files there are to
/// look through, or that say the name, comes back instead.
fn read_definitions(
    buffers: &HashMap<PathBuf, Editor>,
    reading: &Reading,
    found: &mut Found,
    code: &[PathBuf],
    most: Option<(usize, usize)>,
    name: &str,
) -> Result<Vec<Hit>, usize> {
    if most.is_some_and(|(files, _)| code.len() > files) {
        return Err(code.len());
    }
    let threads = match most {
        Some(_) => crate::parallel::threads().min(PREVIEW_THREADS),
        None => crate::parallel::threads(),
    };
    // Every one looked through as it is now: whether it says the name,
    // and as far as which line.
    let looked = par_map_on(threads, code, |_, path| {
        let text = match buffers.get(path) {
            Some(ed) => ed.to_text(),
            None => files::read_text(path, definitions::MAX_BYTES)?,
        };
        let lines = definitions::last_mention(&text, name)? + 1;
        let said = hash_of(&text);
        Some((text, lines, said))
    });
    let saying: Vec<(&PathBuf, String, usize, u64)> = code
        .iter()
        .zip(looked)
        .filter_map(|(path, looked)| {
            let (text, lines, said) = looked?;
            Some((path, text, lines, said))
        })
        .collect();
    // What was parsed already, of the same text and far enough, stands.
    let to_parse: Vec<&(&PathBuf, String, usize, u64)> = saying
        .iter()
        .filter(|(path, _, lines, said)| {
            !found
                .get(*path)
                .is_some_and(|p| p.text == *said && p.lines >= *lines)
        })
        .collect();
    if let Some((_, most_lines)) = most {
        let lines: usize = to_parse.iter().map(|(_, _, lines, _)| lines).sum();
        if lines > most_lines {
            return Err(saying.len());
        }
    }
    let grammars = &reading.grammars;
    let defined = par_map_on(threads, &to_parse, |_, (path, text, lines, _)| {
        let all: Vec<&str> = text.lines().take(*lines).collect();
        definitions::defined_in(grammars, path, text, *lines)
            .into_iter()
            .map(|(n, line, col)| {
                let hit = spot(path, line, col, all.get(line).copied().unwrap_or(""));
                (n, hit)
            })
            .collect::<Vec<_>>()
    });
    #[cfg(test)]
    FILES_PARSED.with(|n| n.set(n.get() + to_parse.len()));
    for ((path, _, lines, said), defined) in to_parse.iter().zip(defined) {
        let parsed = Parsed {
            text: *said,
            lines: *lines,
            defined,
        };
        found.insert(path.to_path_buf(), parsed);
    }
    if most.is_none() {
        let said: HashSet<&PathBuf> = saying.iter().map(|(path, ..)| *path).collect();
        found.retain(|path, _| said.contains(path));
    }
    let all: Vec<&(String, Hit)> = saying
        .iter()
        .filter_map(|(path, ..)| found.get(*path))
        .flat_map(|p| &p.defined)
        .collect();
    Ok(named(&all, name))
}

/// Every heading in the markdown among `files`, by its title in lower case. Lines
/// inside a fenced code block are not headings, whatever they start with.
fn read_headings(buffers: &HashMap<PathBuf, Editor>, files: &[PathBuf]) -> Vec<(String, Hit)> {
    let notes: Vec<&PathBuf> = files.iter().filter(|p| markdown::is_markdown(p)).collect();
    par_map(&notes, |_, path| {
        let text = match buffers.get(*path) {
            Some(ed) => ed.to_text(),
            None => files::read_text(path, definitions::MAX_BYTES).unwrap_or_default(),
        };
        let mut fenced = false;
        let mut out = Vec::new();
        for (n, line) in text.lines().enumerate() {
            if line.trim_start().starts_with("```") {
                fenced = !fenced;
                continue;
            }
            if let Some(title) = heading_text(line).filter(|_| !fenced) {
                out.push((title.to_lowercase(), spot(path, n, 0, line)));
            }
        }
        out
    })
    .into_iter()
    .flatten()
    .collect()
}

/// The definitions called `name`, by their places. An exact match wins;
/// failing any, the same name in another case.
fn named(all: &[&(String, Hit)], name: &str) -> Vec<Hit> {
    let exact = all.iter().any(|(n, _)| n == name);
    all.iter()
        .filter(|(n, _)| {
            if exact {
                n == name
            } else {
                n.eq_ignore_ascii_case(name)
            }
        })
        .map(|(_, h)| h.clone())
        .take(MAX_SPOTS)
        .collect()
}

/// The headings with `name` in their lowercased titles, by their places:
/// the ones that say exactly that first, then the project's own order.
fn titled(all: &[(String, Hit)], name: &str) -> Vec<Hit> {
    let wanted = name.to_lowercase();
    let mut found: Vec<(bool, &Hit)> = all
        .iter()
        .filter(|(title, _)| title.contains(&wanted))
        .map(|(title, h)| (*title == wanted, h))
        .collect();
    found.sort_by_key(|(exact, _)| !*exact);
    found
        .into_iter()
        .map(|(_, h)| h.clone())
        .take(MAX_SPOTS)
        .collect()
}

/// The title of a markdown heading line (`## Install` is `Install`) or
/// `None` for any other line.
fn heading_text(line: &str) -> Option<&str> {
    let hashes = line.chars().take_while(|c| *c == '#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let rest = &line[hashes..];
    if !rest.is_empty() && !rest.starts_with(' ') {
        return None; // `#tag`, not a heading
    }
    Some(rest.trim().trim_end_matches('#').trim())
}
