//! Where the tiny that is running is.
//!
//! Everything that starts another tiny, replaces this one or removes it needs
//! to know, and the system does: Linux, macOS, Windows and most of the BSDs say
//! exactly which file they are running. OpenBSD does not. It hands back the
//! name the program was started by, which for one found on the PATH is no more
//! than `tiny`, and that is a file called `tiny` in whatever folder this is.
//! So there it is looked for on the PATH again, the way the shell found it.
//!
//! Found once, as tiny starts, and remembered. An update puts a new file where
//! the running one was, and asked after that, Linux says `tiny (deleted)`.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use anyhow::{Result, anyhow};

static HERE: OnceLock<Option<PathBuf>> = OnceLock::new();

/// The file this program was started from. `main` asks first thing, so the
/// answer is from before anything could have changed it.
pub fn path() -> Result<PathBuf> {
    HERE.get_or_init(|| {
        let said = std::env::current_exe().ok()?;
        found(&said, std::env::var_os("PATH").as_deref())
    })
    .clone()
    .ok_or_else(|| anyhow!("cannot tell where tiny is installed"))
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
