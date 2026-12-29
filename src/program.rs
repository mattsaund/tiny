//! Where the tiny that is running is.
//!
//! Everything that starts another tiny, replaces this one or removes it needs
//! to know, and the system does: Linux, macOS, Windows and most of the BSDs say
//! exactly which file they are running. OpenBSD does so from 8.0 on, and only to
//! what is built with Rust 1.101 or newer. Otherwise there is the name the program
//! was started by, which for one found on the PATH is no more than `tiny`, and
//! that is a file called `tiny` in whatever folder this is. So there it is looked
//! for on the PATH again, the way the shell found it.
//!
//! An Android that will not run a program an app has downloaded runs its own
//! linker instead, with the program for it to load. Termux has it do that, and
//! then the file that is running is the linker. Termux says in a variable which
//! one was meant.
//!
//! Found once, as tiny starts, and remembered. An update puts a new file where
//! the running one was, and asked after that, Linux says `tiny (deleted)`.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use anyhow::{Result, anyhow};

static HERE: OnceLock<Option<PathBuf>> = OnceLock::new();

/// The file this program was started from. `main` asks first thing, so the
/// answer is from before anything could have changed it.
pub fn path() -> Result<PathBuf> {
    HERE.get_or_init(|| {
        let said = std::env::current_exe().ok()?;
        let said = loaded_by(said, std::env::var_os("TERMUX_EXEC__PROC_SELF_EXE"));
        found(&said, std::env::var_os("PATH").as_deref())
    })
    .clone()
    .ok_or_else(|| anyhow!("cannot tell where tiny is installed"))
}

/// The program `said` was run for, when that is Android's linker and Termux has
/// said which `program` it is. Anywhere else, and where the variable is left from
/// some other program, `said` is the one.
fn loaded_by(said: PathBuf, program: Option<OsString>) -> PathBuf {
    let linker = said
        .file_name()
        .is_some_and(|name| name == "linker64" || name == "linker");
    match program.map(PathBuf::from) {
        Some(program) if linker && program.is_absolute() => program,
        _ => said,
    }
}

/// The file `said` is, when it may be no more than a name, with the folders in
/// `path` to look for it in.
fn found(said: &Path, path: Option<&OsStr>) -> Option<PathBuf> {
    if said.is_absolute() {
        return Some(said.to_path_buf());
    }
    // With a folder in it, it is from the folder tiny was started in.
    if said.components().count() > 1 {
        return said.canonicalize().ok();
    }
    std::env::split_paths(path?)
        .map(|folder| folder.join(said))
        .find(|file| can_run(file))
        .and_then(|file| file.canonicalize().ok())
}

/// Whether `file` is a program: a file, and one that may be run.
fn can_run(file: &Path) -> bool {
    let Ok(meta) = file.metadata() else {
        return false;
    };
    #[cfg(unix)]
    let runnable = std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o111 != 0;
    #[cfg(not(unix))]
    let runnable = true;
    meta.is_file() && runnable
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_program_running_these_tests_is_found() {
        let here = path().unwrap();
        assert!(here.is_absolute() && can_run(&here), "{here:?}");
    }

    #[cfg(unix)]
    #[test]
    fn behind_androids_linker_is_the_program_termux_names() {
        let tiny = "/data/data/com.termux/files/usr/bin/tiny";
        let behind = |said: &str, program: Option<&str>| {
            loaded_by(PathBuf::from(said), program.map(OsString::from))
        };
        for linker in [
            "/apex/com.android.runtime/bin/linker64",
            "/system/bin/linker",
        ] {
            assert_eq!(behind(linker, Some(tiny)), Path::new(tiny));
            assert_eq!(behind(linker, None), Path::new(linker));
            assert_eq!(behind(linker, Some("tiny")), Path::new(linker));
        }
        // Left from the shell that started this one, which says nothing of it.
        let shell = "/data/data/com.termux/files/usr/bin/bash";
        assert_eq!(behind(tiny, Some(shell)), Path::new(tiny));
    }

    #[cfg(unix)]
    #[test]
    fn a_bare_name_is_looked_for_where_the_shell_found_it() {
        use std::os::unix::fs::PermissionsExt;
        let td = tempfile::tempdir().unwrap();
        let root = td.path().canonicalize().unwrap();
        for (folder, mode) in [("notes", 0o644), ("bin", 0o755), ("later", 0o755)] {
            let file = root.join(folder).join("tiny");
            std::fs::create_dir(file.parent().unwrap()).unwrap();
            std::fs::write(&file, "").unwrap();
            std::fs::set_permissions(&file, PermissionsExt::from_mode(mode)).unwrap();
        }
        let folders = ["empty", "notes", "bin", "later"].map(|f| root.join(f));
        let on_path = std::env::join_paths(&folders).unwrap();
        assert_eq!(
            found(Path::new("tiny"), Some(&on_path)),
            Some(root.join("bin/tiny")),
            "the first that can be run, not a file that happens to be called tiny"
        );
        assert_eq!(found(Path::new("other"), Some(&on_path)), None);
        assert_eq!(found(Path::new("tiny"), None), None);
        // A whole path is what it says, on the PATH or not.
        let elsewhere = root.join("elsewhere/tiny");
        assert_eq!(found(&elsewhere, Some(&on_path)), Some(elsewhere));
    }
}
