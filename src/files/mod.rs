//! The filesystem, as tiny sees it.
//!
//! Four separate questions about things on disk:
//!
//! - [`project`]: what `tiny <thing>` meant, answered once at startup.
//! - [`tree`]: the directory model the left pane walks, loaded lazily and
//!   refreshed on demand rather than watched.
//! - [`media`]: what a picture or a video is, and how to hand it to the
//!   desktop's own viewer.
//! - [`size`]: how much disk one of them takes, for the status line.
//!
//! Nothing here writes to disk except [`project`], and only on the one path
//! where it creates the folder you asked for. File operations the user
//! triggers (new, rename, delete, copy) live in `app::fileops`,
//! because each one has a status message and an undo story attached and those
//! belong with the state they change.
//!
//! # What is no file
//!
//! Not everything with a name on disk that is no folder is a file. A pipe is
//! waited at until somebody writes to it, and a device may have no end, or do
//! something for being opened. Until 0.9.7 the browser's cursor coming to one was
//! enough to stop tiny for good, and so was a search with one in the project. So
//! whatever is read because it is there is read with [`read`], and what goes
//! through everything there is goes around [`made_up`].

use std::fs::{self, File, Metadata};
use std::io::{self, ErrorKind, Read};
use std::path::Path;

pub mod media;
pub mod project;
pub mod size;
pub mod tree;

/// What there is at a path, in a word, if it is neither a file nor a folder.
pub fn special(meta: &Metadata) -> Option<&'static str> {
    if meta.is_file() || meta.is_dir() {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileTypeExt;
        let kind = meta.file_type();
        if kind.is_fifo() {
            return Some("named pipe");
        }
        if kind.is_socket() {
            return Some("socket");
        }
    }
    Some("device")
}

/// Whether the folder at `path` is one a Unix makes up as it is looked at, and not
/// on any disk: the devices, and what there is to know and to set of what is
/// running. A project that is the whole system has them in it, and nothing in them
/// is to be searched, let alone replaced.
pub fn made_up(path: &Path) -> bool {
    cfg!(unix)
        && matches!(
            path.as_os_str().as_encoded_bytes(),
            b"/dev" | b"/proc" | b"/sys"
        )
}

/// All that is in the file at `path`, if it is one and that is no more than
/// `limit` bytes.
///
/// What it says its size is only saves the reading. Some of what Linux makes up as
/// it is read, in `/proc`, says 0 and goes on for longer than there is memory.
pub fn read(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let meta = fs::metadata(path)?;
    if meta.is_dir() {
        return Err(ErrorKind::IsADirectory.into());
    }
    if let Some(what) = special(&meta) {
        let why = format!("a {what}, not a file");
        return Err(io::Error::new(ErrorKind::InvalidInput, why));
    }
    if meta.len() > limit {
        return Err(ErrorKind::FileTooLarge.into());
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    File::open(path)?.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(ErrorKind::FileTooLarge.into());
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_read_whole_or_not_at_all() {
        let td = tempfile::tempdir().unwrap();
        let path = td.path().join("a.txt");
        for text in ["", "hello", &"many of these ".repeat(3000)] {
            fs::write(&path, text).unwrap();
            let size = text.len() as u64;
            assert_eq!(read(&path, size).unwrap(), text.as_bytes());
            assert_eq!(read(&path, 1 << 20).unwrap(), text.as_bytes());
            if size > 0 {
                let why = read(&path, size - 1).unwrap_err().kind();
                assert_eq!(why, ErrorKind::FileTooLarge);
            }
        }
        let why = |path: &Path| read(path, 9).unwrap_err().kind();
        assert_eq!(why(&td.path().join("none")), ErrorKind::NotFound);
        assert_eq!(why(td.path()), ErrorKind::IsADirectory);
    }

    #[cfg(unix)]
    #[test]
    fn what_is_no_file_is_named_and_not_opened() {
        let td = tempfile::tempdir().unwrap();
        let what = |path: &Path| special(&fs::metadata(path).unwrap());
        assert_eq!(what(td.path()), None);
        assert_eq!(what(Path::new("/dev/null")), Some("device"));
        let why = read(Path::new("/dev/null"), 9).unwrap_err();
        assert_eq!(why.to_string(), "a device, not a file");

        let socket = td.path().join("socket");
        if std::os::unix::net::UnixListener::bind(&socket).is_ok() {
            assert_eq!(what(&socket), Some("socket"));
        }
        // With nobody at the other end, opening it would be waiting for them.
        let pipe = td.path().join("pipe");
        let made = std::process::Command::new("mkfifo").arg(&pipe).status();
        if made.is_ok_and(|done| done.success()) {
            assert_eq!(what(&pipe), Some("named pipe"));
            assert!(read(&pipe, 9).is_err());
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_file_that_says_it_is_empty_may_still_be_too_large() {
        let status = Path::new("/proc/self/status");
        if fs::metadata(status).is_ok_and(|meta| meta.len() == 0) {
            let why = read(status, 9).unwrap_err().kind();
            assert_eq!(why, ErrorKind::FileTooLarge);
            assert!(read(status, 1 << 20).unwrap().starts_with(b"Name:"));
        }
    }

    #[cfg(unix)]
    #[test]
    fn what_a_system_makes_up_is_at_the_very_top_of_it() {
        for folder in ["/dev", "/proc", "/sys"] {
            assert!(made_up(Path::new(folder)));
        }
        for folder in ["/", "/etc", "/dev/shm", "/home/me/dev", "dev", "/devices"] {
            assert!(!made_up(Path::new(folder)), "{folder}");
        }
    }
}
