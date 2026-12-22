//! Working out what `tiny <thing>` meant, and what to write if it is not
//! there yet.
//!
//! A project is a directory. That is the whole definition: no marker folder,
//! no registry, no database, and no state anywhere else on the machine. Point
//! tiny at a folder and it opens the folder; move the folder and nothing
//! breaks, because nothing ever knew where it was.
//!
//! # Nothing is written into your project
//!
//! tiny never writes a file into a folder of yours that you did not name. No
//! starter page, no dotfiles, no caches, no per-project settings: how the
//! program behaves comes from one config file per user (see
//! [`crate::config`]), never from the folder being opened. A new project is an
//! empty folder, and an existing folder of someone's work is left exactly as
//! it was found.
//!
//! # Why there is no `tiny new`
//!
//! Naming a path that does not exist creates it. That collapses "make a
//! project" and "open a project" into the same gesture, which is the whole
//! reason there is no separate subcommand. The cost is that a typo in a path
//! silently creates a directory instead of erroring: a trade the design
//! accepts, because the alternative is a `new` command nobody remembers.
//!
//! # Naming a file
//!
//! `tiny todo.txt` opens that one file in the editor with the tree beside it,
//! which is how tiny stands in for a plain text editor when a whole project is
//! more than you wanted. A name that is not on disk yet is created either way;
//! the extension is what decides which, see [`names_a_file`].

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::{config, files};

/// What to open: a directory for the tree, and optionally a file to land on.
#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    pub root: PathBuf,
    /// Set when the argument named a file: the tree opens on its directory
    /// and the cursor starts on the file itself.
    pub file: Option<PathBuf>,
    /// True when this run made the directory, which is what puts the "new
    /// project" hint on the status line.
    pub created: bool,
}

/// Turn the command-line argument into something to open, creating whatever
/// is named if it does not exist yet.
///
/// - no argument: the working directory
/// - a directory: itself
/// - a file: its folder, with the file in the editor
/// - a name that does not exist, with an extension: an empty file, opened
/// - a name that does not exist, without one: a new folder
///
/// There is no walking up to find anything, because there is nothing to find:
/// `tiny` opens where you are standing, and `tiny some/folder` opens that
/// folder. Nothing on disk marks one directory as more of a project than
/// another.
///
/// Everything is canonicalized before it is returned, so the rest of the
/// program can compare paths with `==` and use `strip_prefix` against the root
/// without worrying about `./`, symlinks, or relative segments. `tree` and
/// `search` both rely on that being true.
pub fn resolve(arg: Option<&str>) -> Result<Target> {
    let (mut root, file, created) = match arg {
        None => {
            // Home, should the folder it was started in be gone.
            let here = std::env::current_dir().ok().or_else(config::home_dir);
            (here.unwrap_or_else(|| PathBuf::from(".")), None, false)
        }
        Some(a) => {
            let path = expand(a);
            if path.is_file() {
                (folder_of(&path), Some(path), false)
            } else if path.is_dir() {
                (path, None, false)
            } else if let Some(what) = fs::metadata(&path).ok().as_ref().and_then(files::special) {
                bail!("{} is a {what}, not a file or a folder", path.display());
            } else if names_a_file(a, &path) {
                // `tiny todo.txt` on a name that is not there yet writes the
                // file and edits it, rather than making a folder called
                // `todo.txt`, which is what a `.` in the name always meant.
                touch(&path)?;
                (folder_of(&path), Some(path), false)
            } else {
                // Naming somewhere that isn't there yet is how you start a
                // project now that there is no separate `new` command.
                fs::create_dir_all(&path)
                    .with_context(|| format!("cannot create {}", path.display()))?;
                (path, None, true)
            }
        }
    };

    root = canonical(&root).with_context(|| format!("cannot open {}", root.display()))?;
    let file = file.map(|f| canonical(&f).unwrap_or(f));

    Ok(Target {
        root,
        file,
        created,
    })
}

/// The folder a file argument opens the tree on: the one the file is in.
fn folder_of(file: &Path) -> PathBuf {
    // `Path::new("todo.txt").parent()` is `Some("")`, not `None`, so a bare
    // filename has to be turned into the working directory by hand.
    match file.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

/// Does a name that is not on disk yet mean a file, or a folder?
///
/// The extension decides: `todo.txt` and `scratch.py` are files, `thesis` is a
/// folder. A trailing slash always means a folder, since that is what it means
/// everywhere else. The rule mis-reads a dotted folder name like `site.v2`,
/// which is the price of not having a flag.
///
/// The same rule answers the question on the command line and at the `n`
/// prompt inside the app, which is why it lives here and is called from both:
/// one place to read, and no chance of the two disagreeing. Neither can make
/// an extensionless *file*: `*new LICENSE` is the way to do that.
pub fn names_a_file(arg: &str, path: &Path) -> bool {
    !arg.ends_with(std::path::is_separator) && path.extension().is_some()
}

/// Create an empty file, and any directories above it.
///
/// `create_new` rather than `create`: if something appeared at that path
/// between the `is_file` check in `resolve` and here, the right answer is an
/// error, not a truncated file.
fn touch(path: &Path) -> Result<()> {
    if let Some(dir) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    }
    fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(path)
        .with_context(|| format!("cannot create {}", path.display()))?;
    Ok(())
}

/// Expand a leading `~`, which the shell leaves alone inside quotes.
///
/// Needed because `tiny "~/notes"` and `tiny '~/notes'` reach us with a
/// literal tilde: the shell only expands it unquoted, and cmd.exe never does.
/// Deliberately handles just `~` and `~/...`; `~otheruser` is not supported and
/// is left as a literal path, which will simply fail to open.
pub fn expand(s: &str) -> PathBuf {
    let tail = if s == "~" {
        Some("")
    } else {
        s.strip_prefix("~/").or_else(|| s.strip_prefix("~\\"))
    };
    match tail.zip(config::home_dir()) {
        Some(("", home)) => home,
        Some((rest, home)) => home.join(rest),
        None => PathBuf::from(s),
    }
}

/// `canonicalize`, spelled the way the rest of the system expects to read it.
///
/// On Windows the standard library's answer is a *verbatim* path: `\\?\C:\x`
/// rather than `C:\x`. The file APIs take it happily, which is why it goes
/// unnoticed until something else is handed one: git given it as a working
/// directory, `cmd /C start` given it as a file to open, a path from git that
/// has to be compared with it. None of those agree it is the same place.
///
/// So the prefix comes off wherever that is safe, which is what the `dunce`
/// crate does and the reason it exists: a dozen lines are not worth a
/// dependency. Everywhere else this is `canonicalize` and nothing more.
pub fn canonical(path: &Path) -> std::io::Result<PathBuf> {
    let resolved = path.canonicalize()?;
    if cfg!(windows)
        && let Some(plain) = resolved.to_str().and_then(strip_verbatim)
    {
        return Ok(PathBuf::from(plain));
    }
    Ok(resolved)
}

/// `\\?\C:\x` as `C:\x`, when dropping the prefix changes nothing.
///
/// Only an ordinary drive path qualifies. A `\\?\UNC\` share, anything past the
/// old 260-character limit, and a name Windows reserves for a device (`CON`,
/// `NUL`, `COM1`…) all genuinely need the prefix to mean what they say.
///
/// Plain text in and out rather than a `Path`, so it is compiled and tested on
/// every platform, not only on the one where it is ever called.
fn strip_verbatim(s: &str) -> Option<&str> {
    let rest = s.strip_prefix(r"\\?\")?;
    let b = rest.as_bytes();
    let drive = b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\';
    if !drive || rest.len() >= 260 {
        return None;
    }
    let reserved = rest.split('\\').any(|part| {
        let stem = part
            .split('.')
            .next()
            .unwrap_or("")
            .trim_end()
            .to_ascii_uppercase();
        let numbered = |device: &str| {
            stem.strip_prefix(device)
                .is_some_and(|n| n.len() == 1 && matches!(n.as_bytes()[0], b'1'..=b'9'))
        };
        matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") || numbered("COM") || numbered("LPT")
    });
    (!reserved).then_some(rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every visible and hidden name directly inside `dir`.
    fn listing(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_missing_path_becomes_a_new_folder_with_nothing_in_it() {
        let td = tempfile::tempdir().unwrap();
        let path = td.path().join("project1");
        let t = resolve(Some(path.to_str().unwrap())).unwrap();

        assert!(t.created);
        assert!(t.root.is_dir(), "the folder is made");
        assert!(
            listing(&t.root).is_empty(),
            "and left empty: tiny writes no starter page"
        );
        assert_eq!(t.file, None, "so there is nothing to open on");
    }

    #[test]
    fn an_existing_folder_of_work_is_left_exactly_as_it_was() {
        let td = tempfile::tempdir().unwrap();
        let root = td.path().join("existing");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("thesis.txt"), "words").unwrap();

        let t = resolve(Some(root.to_str().unwrap())).unwrap();
        assert_eq!(
            listing(&t.root),
            ["thesis.txt"],
            "no README, and above all no dotfiles"
        );
        assert!(!t.created);
    }

    #[test]
    fn a_freshly_cloned_folder_is_opened_without_gaining_anything() {
        let td = tempfile::tempdir().unwrap();
        let root = td.path().join("fresh-clone");
        fs::create_dir_all(root.join(".git")).unwrap();

        let t = resolve(Some(root.to_str().unwrap())).unwrap();
        assert!(!t.created, "the folder was already there");
        assert_eq!(listing(&t.root), [".git"], "and is untouched");
    }

    #[test]
    fn opening_the_same_new_folder_twice_writes_nothing_either_time() {
        let td = tempfile::tempdir().unwrap();
        let root = td.path().join("twice");
        resolve(Some(root.to_str().unwrap())).unwrap();
        fs::write(root.join("mine.md"), "# mine\n").unwrap();

        let t = resolve(Some(root.to_str().unwrap())).unwrap();
        assert!(!t.created, "it is not new the second time");
        assert_eq!(
            listing(&t.root),
            ["mine.md"],
            "and the note written into it is the only thing there"
        );
    }

    #[test]
    fn a_folder_is_opened_where_it_is_with_nothing_to_walk_up_to() {
        let td = tempfile::tempdir().unwrap();
        let deep = td.path().join("proj").join("src");
        fs::create_dir_all(&deep).unwrap();
        fs::write(deep.join("main.py"), "print(1)").unwrap();

        let t = resolve(Some(deep.to_str().unwrap())).unwrap();
        assert_eq!(t.root, canonical(&deep).unwrap());
    }

    #[test]
    fn naming_a_file_opens_its_folder_with_the_cursor_on_it() {
        let td = tempfile::tempdir().unwrap();
        let root = td.path().join("code");
        fs::create_dir(&root).unwrap();
        let file = root.join("main.py");
        fs::write(&file, "print(1)").unwrap();

        let t = resolve(Some(file.to_str().unwrap())).unwrap();
        assert_eq!(t.root, canonical(&root).unwrap());
        assert_eq!(t.file, Some(canonical(&file).unwrap()));
        assert_eq!(listing(&t.root), ["main.py"], "opening it wrote nothing");
    }

    #[test]
    fn naming_a_file_that_is_not_there_yet_writes_an_empty_one() {
        let td = tempfile::tempdir().unwrap();
        let root = td.path().join("scratch");
        fs::create_dir(&root).unwrap();
        let file = root.join("todo.txt");

        let t = resolve(Some(file.to_str().unwrap())).unwrap();
        assert!(file.is_file(), "the file is created, not a folder");
        assert_eq!(fs::read_to_string(&file).unwrap(), "");
        assert_eq!(t.root, canonical(&root).unwrap());
        assert_eq!(t.file, Some(canonical(&file).unwrap()));
        assert_eq!(
            listing(&t.root),
            ["todo.txt"],
            "asking for one file gets one file"
        );
    }

    #[cfg(unix)]
    #[test]
    fn what_is_neither_a_file_nor_a_folder_is_said() {
        let why = resolve(Some("/dev/null")).unwrap_err().to_string();
        assert!(
            why.ends_with("null is a device, not a file or a folder"),
            "{why}"
        );
    }

    #[test]
    fn a_new_file_brings_its_folders_with_it() {
        let td = tempfile::tempdir().unwrap();
        let file = td.path().join("a").join("b").join("notes.md");

        let t = resolve(Some(file.to_str().unwrap())).unwrap();
        assert!(file.is_file());
        assert_eq!(t.root, canonical(file.parent().unwrap()).unwrap());
        assert_eq!(listing(&t.root), ["notes.md"]);
    }

    #[test]
    fn an_extension_is_what_separates_a_new_file_from_a_new_folder() {
        assert!(names_a_file("todo.txt", Path::new("todo.txt")));
        assert!(names_a_file(
            "~/code/scratch.py",
            Path::new("/home/x/scratch.py")
        ));
        assert!(!names_a_file("thesis", Path::new("thesis")));
        assert!(
            !names_a_file("notes.d/", Path::new("notes.d")),
            "a trailing slash means a folder whatever the name looks like"
        );
    }

    #[test]
    fn tilde_expands_to_the_home_directory() {
        let home = config::home_dir().unwrap();
        assert_eq!(expand("~/notes"), home.join("notes"));
        assert_eq!(expand("~"), home);
        assert_eq!(
            expand("~\\notes"),
            home.join("notes"),
            "cmd.exe never expands a tilde, so the backslash form has to work too"
        );
        assert_eq!(expand("/tmp/x"), PathBuf::from("/tmp/x"));
        assert_eq!(expand("relative/x"), PathBuf::from("relative/x"));
        assert_eq!(expand("~notes"), PathBuf::from("~notes"), "not a home path");
    }

    #[test]
    fn a_verbatim_drive_path_loses_its_prefix() {
        assert_eq!(
            strip_verbatim(r"\\?\C:\Users\tj\notes"),
            Some(r"C:\Users\tj\notes")
        );
        assert_eq!(strip_verbatim(r"\\?\d:\x"), Some(r"d:\x"));
    }

    #[test]
    fn a_path_that_needs_its_prefix_keeps_it() {
        assert_eq!(
            strip_verbatim(r"C:\already\plain"),
            None,
            "nothing to strip"
        );
        assert_eq!(
            strip_verbatim(r"\\?\UNC\server\share\x"),
            None,
            "a network share"
        );
        assert_eq!(strip_verbatim(r"\\?\C:\dir\NUL"), None, "a device name");
        assert_eq!(
            strip_verbatim(r"\\?\C:\dir\con.txt"),
            None,
            "even with an extension"
        );
        assert_eq!(strip_verbatim(r"\\?\C:\dir\COM1"), None);
        assert_eq!(
            strip_verbatim(r"\\?\C:\dir\COM0"),
            Some(r"C:\dir\COM0"),
            "there is no COM0"
        );
        assert_eq!(
            strip_verbatim(r"\\?\C:\dir\console"),
            Some(r"C:\dir\console"),
            "a longer name is only a name"
        );
        let long = format!(r"\\?\C:\{}", "a".repeat(300));
        assert_eq!(strip_verbatim(&long), None, "past the old path limit");
    }
}
