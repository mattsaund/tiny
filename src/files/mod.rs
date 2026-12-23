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
//! Nothing here writes to disk by itself but [`project`], and only on the one path
//! where it creates the folder you asked for. File operations the user
//! triggers (new, rename, delete, copy) live in `app::fileops`,
//! because each one has a status message and an undo story attached and those
//! belong with the state they change. What a file says is changed with [`write()`],
//! whoever does it.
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
use std::io::{self, ErrorKind, Read, Seek, SeekFrom, Write};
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

/// What the file or the folder at `path` is called, for a message or a title. All of
/// `path` if it ends in no name, as `/` does.
pub fn display_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// Whether something is called `path` already. A link that leads nowhere is something
/// too, which `Path::exists` does not say, and what is made in its place would take
/// it away.
pub fn taken(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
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

/// The same, if it is text. That is what has no zero byte in it, which is what `grep`
/// goes by as well, and is UTF-8. It is what stops a picture or a compiled object from
/// being searched, and from being rewritten.
pub fn read_text(path: &Path, limit: u64) -> Option<String> {
    let bytes = read(path, limit).ok()?;
    if bytes.contains(&0) {
        return None;
    }
    String::from_utf8(bytes).ok()
}

/// The most of a file that is kept in memory while something else is written to it. It
/// is more than tiny opens.
const KEPT: u64 = 64 * 1024 * 1024;

/// Have the file at `path` say `text`, or leave it at what it says if that cannot be
/// written, because the disk is full for one.
///
/// To write it beside the file and move it there would be safer still. But the file
/// would no longer be its owner's, or open to who else may use it, and its other names
/// would go on being the old one. So it is written [`over`], and what was in it is kept
/// here until that is done.
pub fn write(path: &Path, text: &str) -> io::Result<()> {
    let (before, new) = (read(path, KEPT), !taken(path));
    let mut written = over(path, text.as_bytes());
    if written.as_ref().is_err_and(|e| !refused(e)) {
        written = anew(path, text.as_bytes());
    }
    match (&written, before) {
        (Err(_), Ok(before)) => {
            let says = |it: &[u8]| read(path, KEPT).is_ok_and(|now| now == it);
            let back = || over(path, &before).is_ok();
            // Twice, as NFS answers what comes after an error with that error once more.
            let _ = says(&before)
                || back()
                || back()
                || says(&before)
                || says(text.as_bytes())
                || anew(path, &before).is_ok();
        }
        // Half of a file is worse than none.
        (Err(_), _) if new => {
            let _ = fs::remove_file(path);
        }
        _ => {}
    }
    written
}

/// Whether it was the disk that would not have it, however it is written: it is full, or
/// somebody has as much on it as they may. Of one in another computer an "Input/output
/// error" may be all that is heard of that.
fn refused(e: &io::Error) -> bool {
    use ErrorKind::{FileTooLarge, QuotaExceeded, StorageFull};
    #[cfg(unix)]
    if e.raw_os_error() == Some(libc::EIO) {
        return true;
    }
    matches!(e.kind(), StorageFull | QuotaExceeded | FileTooLarge)
}

/// Write `bytes` over what the file says.
///
/// What it gets longer by goes in first. So it turns out whether there is room for that
/// before anything is gone, and the rest goes where the file is already. If it were
/// emptied first, its room would be gone as well, and who is over their quota does not
/// get it back.
fn over(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = File::options().write(true).open(path)?;
    let had = file.metadata()?.len();
    let size = bytes.len() as u64;
    let (first, more) = bytes.split_at(size.min(had) as usize);
    let written = (|| {
        if !more.is_empty() {
            file.seek(SeekFrom::Start(had))?;
            file.write_all(more)?;
            file.rewind()?;
        }
        file.write_all(first)?;
        // What is left over of the old text only goes once the new one is there.
        if size < had { heard(&file) } else { Ok(()) }
    })();
    if written.is_err() {
        let _ = file.set_len(had);
        return written;
    }
    if size < had
        && let Err(e) = file.set_len(size)
        // ZFS without any room shortens it, and says that it could not.
        && !read(path, KEPT).is_ok_and(|now| now == bytes)
    {
        return Err(e);
    }
    // Linux has a file that was emptied on the disk within moments, and any other within
    // half a minute, which is long if the power goes.
    #[cfg(target_os = "linux")]
    {
        use std::os::fd::AsRawFd;
        // SAFETY: the file is open.
        unsafe { libc::sync_file_range(file.as_raw_fd(), 0, 0, libc::SYNC_FILE_RANGE_WRITE) };
    }
    close(file)
}

/// Empty the file, or make it, and write `bytes` into it. Some of what lies in another
/// computer cannot be written in any other way.
fn anew(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = File::create(path)?;
    file.write_all(bytes)?;
    close(file)
}

/// What closing it would say, while it stays open. Linux asks the other computer each
/// time one of the names of an open file is closed. Elsewhere it is only the last one.
fn heard(file: &File) -> io::Result<()> {
    file.try_clone().map_or(Ok(()), close)
}

/// Close it, and hear what that says. A disk that is in another computer may only say
/// now that it was too much.
fn close(file: File) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::fd::IntoRawFd;
        // SAFETY: it is not used after this, nor closed again.
        if unsafe { libc::close(file.into_raw_fd()) } != 0 {
            return match io::Error::last_os_error() {
                e if e.kind() == ErrorKind::Interrupted => Ok(()),
                e => Err(e),
            };
        }
    }
    #[cfg(not(unix))]
    drop(file);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_is_written_stays_the_same_file() {
        let td = tempfile::tempdir().unwrap();
        let path = td.path().join("a.txt");
        write(&path, "new").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "new");
        let mut opened_before = File::open(&path).unwrap();
        for text in ["longer than it was", "short", ""] {
            write(&path, text).unwrap();
            let mut said = String::new();
            opened_before.rewind().unwrap();
            opened_before.read_to_string(&mut said).unwrap();
            assert_eq!(said, text);
        }
        assert!(write(td.path(), "a folder").is_err());
    }

    #[test]
    fn only_what_has_no_zero_byte_in_it_is_text() {
        let td = tempfile::tempdir().unwrap();
        let path = td.path().join("a.rs");
        for (bytes, text) in [
            (&b"fn a() {}\n"[..], Some("fn a() {}\n")),
            (b"\x7fELF\0\0", None),
            (b"caf\xe9", None),
            (b"more than is read", None),
        ] {
            fs::write(&path, bytes).unwrap();
            assert_eq!(read_text(&path, 10).as_deref(), text);
        }
        assert_eq!(read_text(&td.path().join("none.rs"), 10), None);
    }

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
