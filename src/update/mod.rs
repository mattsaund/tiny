//! Knowing when a newer tiny is out, and installing it.
//!
//! # Asking
//!
//! A release is a tag on GitHub, and `…/releases/latest` redirects to the
//! newest one. [`Check::start`] asks where to on a thread of its own (with
//! `curl`, or whatever the system has instead, see [`fetchers`], [`ask_with`]
//! and `windows`, so tiny carries no HTTP or TLS code of its own) and the event
//! loop collects the answer on its idle tick, the way it collects a git push.
//! Nothing ever waits on it: offline, behind a firewall, or with nothing to ask
//! with, the answer is simply that there is nothing newer.
//!
//! It asks once per run, and only from a release build with `update_check` on.
//! A `cargo run` is somebody working on tiny, and should not be nagged about
//! the version they are in the middle of writing.
//!
//! A no to the question turns `update_check` off for good, see
//! `app::update`. After that it is only asked by somebody asking for it: the
//! settings' Update button, `*update`, and [`run_cli`] for `tiny --update`.
//!
//! # Installing
//!
//! [`install`] runs the platform's installer (the one-liner the README gives)
//! once tiny has handed the terminal back, so its progress bar and any question
//! it asks reach the person who said yes. It is pointed at the folder the running
//! binary is in, so the update replaces *this* tiny rather than putting a second
//! one somewhere else on the PATH. Then the new binary is asked its version,
//! which is the only reliable way to know the install worked: a pipe from `curl`
//! into `sh` exits cleanly even when the download did not.
//!
//! The README's line runs the installer that is on `main`. An update runs the one
//! that belongs to the release it is installing, by its tag, so it is as fixed as
//! the release is. It checks what it downloads against the release's list of
//! checksums, and stops when that is something else.
//!
//! # Installed by a package manager
//!
//! A tiny that pacman installed from the AUR (or any package manager) is
//! that manager's to update and to remove: writing over its files would
//! leave the package's record of them wrong, and in a system folder would
//! need root anyway. Such a tiny is in one of the folders a package manager
//! keeps programs in, which the installers never use, and
//! [`managed_by_package`] says so: it neither asks GitHub about releases nor
//! installs one, and says to use the package manager instead. On most of the
//! BSDs that folder is `/usr/local/bin`, where a person may also have put it,
//! and in Termux, on Android, it is the one folder for programs there is. There
//! the package manager is asked whose it is.

#[cfg(windows)]
mod windows;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use anyhow::{Context, Result, anyhow};

/// What is said when there was no answer.
const UNREACHABLE: &str = "could not reach GitHub";

/// The version of the tiny that is running.
pub fn running() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Whether the tiny running was installed by the system's package manager,
/// see the module docs.
pub fn managed_by_package() -> bool {
    let Ok(exe) = crate::program::path() else {
        return false;
    };
    // Homebrew and Nix put a link on the PATH to a program in a folder of
    // their own, and it is the folder that gives them away.
    let behind = exe.canonicalize().unwrap_or_else(|_| exe.clone());
    in_a_package_folder(&exe) || in_a_package_folder(&behind) || on_the_books(&exe)
}

/// Whether `exe` is in one of the folders a package manager puts programs
/// in, and the installers never do.
fn in_a_package_folder(exe: &Path) -> bool {
    /// Folders of programs: the system's own, pkgsrc's and MacPorts'.
    const BINS: &[&str] = &[
        "/usr/bin",
        "/usr/sbin",
        "/bin",
        "/sbin",
        "/usr/pkg/bin",
        "/opt/pkg/bin",
        "/opt/local/bin",
    ];
    /// Folders with a folder in them for every package: Nix's, Guix's,
    /// Homebrew's three, Snap's and Flatpak's.
    const STORES: &[&str] = &[
        "/nix/store",
        "/gnu/store",
        "/opt/homebrew/Cellar",
        "/usr/local/Cellar",
        "/home/linuxbrew/.linuxbrew/Cellar",
        "/snap",
        "/app",
    ];
    cfg!(unix)
        && (exe
            .parent()
            .is_some_and(|dir| BINS.iter().any(|b| dir == Path::new(b)))
            || STORES.iter().any(|s| exe.starts_with(s)))
}

/// Whether the package manager says `exe` is one of its own, on the systems
/// where a person may have put it in the same folder. Asked only about a tiny in
/// that folder.
fn on_the_books(exe: &Path) -> bool {
    let (folder, ask): (&str, &[&[&str]]) = match std::env::consts::OS {
        "freebsd" | "dragonfly" => ("/usr/local/bin", &[&["pkg", "which", "-q"]]),
        "openbsd" => ("/usr/local/bin", &[&["pkg_info", "-E"]]),
        // Termux comes with the one or the other.
        "android" => (
            "/data/data/com.termux/files/usr/bin",
            &[&["dpkg", "-S"], &["pacman", "-Qo"]],
        ),
        _ => return false,
    };
    exe.parent() == Some(Path::new(folder))
        && ask.iter().any(|ask| {
            Command::new(ask[0])
                .args(&ask[1..])
                .arg(exe)
                .stdin(Stdio::null())
                .output()
                .is_ok_and(|out| out.status.success() && !out.stdout.is_empty())
        })
}

/// What to say instead of updating or removing a tiny the package manager
/// looks after.
pub const PACKAGED: &str =
    "this tiny came from your package manager, which updates it and removes it";

/// The GitHub repository releases come from, from `Cargo.toml`, so a fork
/// that changes `repository` checks its own releases, not these.
fn repo() -> &'static str {
    env!("CARGO_PKG_REPOSITORY").trim_end_matches('/')
}

/// The page of the newest release, for a browser and for asking which it is.
fn newest() -> String {
    format!("{}/releases/latest", repo())
}

/// Where GitHub serves the files of a tag from, as they were when it was set, once
/// the tag is put on the end. `refs/tags` is in it so that a branch with the same
/// name is never meant.
fn raw() -> String {
    format!(
        "{}/refs/tags/",
        repo().replacen(
            "https://github.com/",
            "https://raw.githubusercontent.com/",
            1
        )
    )
}

/// What the release check found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// A newer tiny, by its version.
    Newer(String),
    /// The one running is the newest.
    Newest,
    /// GitHub could not be asked, and why: offline, nothing to ask with, or no
    /// release yet. Not the same as "nothing newer", and not to be reported as
    /// it.
    Unknown(String),
}

/// The release check, running somewhere else with its answer still to come.
pub struct Check {
    answer: Receiver<Answer>,
}

impl Check {
    /// Ask GitHub for the newest release, on a thread. Not for a tiny the
    /// package manager looks after, which is as new as that has it. Whether it
    /// is one is found out on the thread too: on a BSD it means asking the
    /// package manager, which is no reason for the first screen to wait.
    pub fn start() -> Self {
        let (tx, answer) = channel();
        std::thread::spawn(move || {
            let found = if managed_by_package() {
                Answer::Newest
            } else {
                match latest() {
                    Ok(v) if is_newer(&v, running()) => Answer::Newer(v),
                    Ok(_) => Answer::Newest,
                    Err(e) => Answer::Unknown(e.to_string()),
                }
            };
            // The receiver is gone only if tiny has already quit, and then
            // nobody is left to tell.
            let _ = tx.send(found);
        });
        Self { answer }
    }

    /// A check that has already been answered, for the tests, which never ask
    /// GitHub anything.
    #[cfg(test)]
    pub fn answered(answer: Answer) -> Self {
        let (tx, receiver) = channel();
        tx.send(answer).expect("the receiver is right here");
        Self { answer: receiver }
    }

    /// The answer, once there is one, and `None` while it is still asking.
    pub fn finished(&self) -> Option<Answer> {
        match self.answer.try_recv() {
            Ok(found) => Some(found),
            Err(TryRecvError::Empty) => None,
            // A thread that panicked has nothing to report either.
            Err(TryRecvError::Disconnected) => Some(Answer::Unknown(UNREACHABLE.into())),
        }
    }
}

/// The programs that can fetch an address on `os`, most likely first, each as
/// the command that writes what is there to its standard output, once the
/// address is added to the end. Every BSD comes with one of its own, and none
/// of them with `curl`.
fn fetchers(os: &str) -> Vec<&'static [&'static str]> {
    let mut all: Vec<&'static [&'static str]> = vec![&["curl", "-fsSL", "--max-time", "60"]];
    match os {
        "freebsd" | "dragonfly" => all.push(&["fetch", "-q", "-T", "20", "-o", "-"]),
        "openbsd" => all.push(&["ftp", "-M", "-V", "-w", "20", "-o", "-"]),
        "netbsd" => all.push(&["ftp", "-V", "-q", "20", "-o", "-"]),
        _ => {}
    }
    all.push(&["wget", "-q", "-T", "20", "-O", "-"]);
    all
}

/// The first of them that is installed.
fn fetcher() -> Option<&'static [&'static str]> {
    fetchers(std::env::consts::OS)
        .into_iter()
        .find(|command| installed(command[0]))
}

/// Whether there is a program called `name` on the PATH.
fn installed(name: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|path| {
        std::env::split_paths(&path).any(|folder| {
            folder.join(name).is_file() || folder.join(format!("{name}.exe")).is_file()
        })
    })
}

/// The newest released version, without the `v`. An error is why there is none
/// to name, for whoever asked.
pub fn latest() -> Result<String> {
    let tag = match fetcher() {
        Some(fetcher) => ask_with(fetcher),
        None => Err(anyhow!("there is no curl or wget to ask GitHub with")),
    };
    // Not first, as only `curl` goes by what everything else in a terminal goes
    // by to find its way out, `HTTPS_PROXY`.
    #[cfg(windows)]
    let tag = tag.or_else(|_| {
        windows::leads_to(&newest()).map(|to| to.as_deref().and_then(tag_in).map(str::to_string))
    });
    let tag = tag?.ok_or_else(|| anyhow!("there is no release of tiny yet"))?;
    Ok(tag.trim_start_matches('v').to_string())
}

/// The tag of the newest release, if there is a release, asked with one of the
/// [`fetchers`].
///
/// With `curl`, a `HEAD` request: only the redirect is wanted, not the page it
/// points at. The others cannot say where they were sent, so they fetch the file
/// of the release that has nothing in it but its version.
fn ask_with(fetcher: &[&str]) -> Result<Option<String>> {
    let mut ask = Command::new(fetcher[0]);
    if fetcher[0] == "curl" {
        ask.args(["-fsSI", "--max-time", "8"]).arg(newest());
    } else {
        ask.args(&fetcher[1..])
            .arg(format!("{}/download/VERSION", newest()));
    }
    match ask.stdin(Stdio::null()).output() {
        Ok(out) if out.status.success() => {
            let said = String::from_utf8_lossy(&out.stdout);
            Ok(tag_from_headers(&said).or_else(|| version_alone(&said)))
        }
        _ => Err(anyhow!(UNREACHABLE)),
    }
}

/// The version that is all there is in `text`.
fn version_alone(text: &str) -> Option<String> {
    let version = text.trim();
    let one_word = version.bytes().all(|b| b.is_ascii_graphic());
    (one_word && parse(version).is_some()).then(|| version.to_string())
}

/// The release a `…/releases/latest` redirect points at, from the response
/// headers.
fn tag_from_headers(headers: &str) -> Option<String> {
    let location = headers.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.trim()
            .eq_ignore_ascii_case("location")
            .then(|| value.trim())
    })?;
    tag_in(location).map(str::to_string)
}

/// The release the page at `address` is about.
///
/// A repository with no release yet redirects to the release *list* instead,
/// which has no tag in it, and that is a `None` rather than an error.
fn tag_in(address: &str) -> Option<&str> {
    let (_, tag) = address.rsplit_once("/releases/tag/")?;
    let tag = tag.trim_end_matches('/');
    (!tag.is_empty()).then_some(tag)
}

/// `0.4.5` as three numbers. A leading `v` is allowed, and anything after a
/// `-` (a pre-release label) is ignored rather than refused.
fn parse(version: &str) -> Option<(u64, u64, u64)> {
    let core = version.trim().trim_start_matches('v');
    let core = core.split('-').next()?;
    let mut parts = core.split('.').map(|p| p.parse::<u64>().ok());
    let version = (parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some(version)
}

/// Whether `latest` is a later version than `current`. Anything that does not
/// read as a version is never newer: an update offered on a misread number
/// would be an update to who knows what.
pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parse(latest), parse(current)) {
        (Some(latest), Some(current)) => latest > current,
        _ => false,
    }
}

/// Install `version` over the running binary, with the terminal already given
/// back. Returns where the new binary is.
///
/// The installer runs in the temp directory, not here: run from inside a tiny
/// checkout, it would build that checkout instead of fetching the release.
///
/// Where tiny lives is handed back for [`relaunch`].
pub fn install(version: &str) -> Result<PathBuf> {
    let exe = crate::program::path()?;
    let folder = exe
        .parent()
        .ok_or_else(|| anyhow!("cannot tell where tiny is installed"))?;
    #[cfg(windows)]
    let _title = windows::Title::keep();
    let status = installer()
        // This very release, for the installer and for finding the installer.
        .env("TINY_REF", format!("v{version}"))
        .env("TINY_PREFIX", folder)
        // So the installer does not ask again about git and ffmpeg: that was
        // answered when tiny was first installed.
        .env("TINY_UPDATE", "1")
        .current_dir(std::env::temp_dir())
        .status()
        .context("could not start the installer")?;
    let now = Command::new(&exe)
        .arg("--version")
        .output()
        .ok()
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
        .unwrap_or_default();
    if now == format!("tiny {version}") {
        return Ok(exe);
    }
    Err(anyhow!(
        "the update did not install{}, {} is still {}. The newest is at {}",
        if status.success() {
            ""
        } else {
            " (the installer failed, and its output is above)"
        },
        exe.display(),
        now.strip_prefix("tiny ").unwrap_or("unchanged"),
        newest()
    ))
}

/// The README's install line for this platform, as a command to run, but for the
/// installer of the release that `TINY_REF` names. The shell looks that up by
/// itself. Written into the command, a name with more to it than a version would
/// be run along with it.
fn installer() -> Command {
    if cfg!(windows) {
        let mut cmd = Command::new("powershell");
        // TLS 1.2, which GitHub asks for, by its number, as the oldest of them
        // may have no name for it: PowerShell does not offer it by itself before
        // the one in a Windows 10 of 2018.
        //
        // `exit` hands the installer's verdict to the exit code: it sets
        // `LASTEXITCODE` on failure rather than exiting, because piped
        // through `iex` an exit would close the user's own window.
        let protocol = "[Net.ServicePointManager]::SecurityProtocol";
        cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command"])
            .arg(format!(
                "{protocol} = {protocol} -bor 3072; \
                 irm ('{}' + $env:TINY_REF + '/install.ps1') | iex; \
                 exit $global:LASTEXITCODE",
                raw()
            ));
        cmd
    } else {
        let fetch = fetcher().unwrap_or(&["curl", "-fsSL"]).join(" ");
        let mut cmd = Command::new("sh");
        cmd.arg("-c")
            .arg(format!("{fetch} \"{}$TINY_REF/install.sh\" | sh", raw()));
        cmd
    }
}

/// Start the freshly installed tiny at `exe` with the arguments this one was
/// given, in place of this one.
///
/// Unix replaces the process outright, so the shell that started tiny is
/// waiting on the new one with nothing in between. Windows has no `exec`, so
/// the old process waits for the new one and leaves with its exit code.
pub fn relaunch(exe: &Path) -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut cmd = Command::new(exe);
    cmd.args(&args);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // `exec` only comes back if it failed.
        Err(cmd.exec()).context("could not start the new tiny")
    }
    #[cfg(not(unix))]
    {
        let status = cmd.status().context("could not start the new tiny")?;
        std::process::exit(status.code().unwrap_or(0));
    }
}

/// `tiny --update`: the same check and the same install, without a window.
pub fn run_cli() -> Result<()> {
    if managed_by_package() {
        println!("tiny {}: {PACKAGED}", running());
        return Ok(());
    }
    println!("tiny {}, asking GitHub for a newer one", running());
    let latest = latest().map_err(|e| anyhow!("{e}. The newest is at {}", newest()))?;
    if !is_newer(&latest, running()) {
        println!("tiny {} is the newest", running());
        return Ok(());
    }
    println!("updating to {latest}\n");
    install(&latest)?;
    println!("\ntiny {latest} installed");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tiny_in_a_package_managers_folder_is_the_package_managers() {
        if cfg!(unix) {
            for path in [
                "/usr/bin/tiny",
                "/bin/tiny",
                "/usr/pkg/bin/tiny",
                "/nix/store/0c1l2-tiny-0.9.1/bin/tiny",
                "/opt/homebrew/Cellar/tiny/0.9.1/bin/tiny",
            ] {
                assert!(in_a_package_folder(Path::new(path)), "{path}");
            }
        }
        for path in [
            "/home/me/.local/bin/tiny",
            // Where a person puts it, and on a BSD or in Termux a package
            // manager too: that one is asked.
            "/usr/local/bin/tiny",
            "/data/data/com.termux/files/usr/bin/tiny",
            "/usr/bin/sub/tiny",
            "/nix/storefront/tiny",
        ] {
            assert!(!in_a_package_folder(Path::new(path)), "{path}");
        }
        for folder in ["/usr/local/bin", "/data/data/com.termux/files/usr/bin"] {
            assert!(!on_the_books(&Path::new(folder).join("never-installed")));
        }
    }

    #[test]
    fn every_system_has_something_to_fetch_with() {
        // What each comes with, before anything is installed on it. An older
        // Windows has something else, see `windows`.
        for (os, own) in [
            ("macos", "curl"),
            ("windows", "curl"),
            ("freebsd", "fetch"),
            ("dragonfly", "fetch"),
            ("openbsd", "ftp"),
            ("netbsd", "ftp"),
        ] {
            let all = fetchers(os);
            assert!(all.iter().any(|command| command[0] == own), "{os}");
            assert_eq!(all[0][0], "curl", "{os}: first, where there is one");
        }
        // `fetch` and `ftp` are other programs altogether elsewhere.
        assert!(
            fetchers("linux")
                .iter()
                .all(|c| matches!(c[0], "curl" | "wget"))
        );
    }

    #[test]
    fn a_file_with_a_version_in_it_names_the_release() {
        assert_eq!(version_alone("0.9.8\n").as_deref(), Some("0.9.8"));
        assert_eq!(version_alone("1.0.0\r\n").as_deref(), Some("1.0.0"));
        for other in [
            "",
            "\n",
            "Not Found",
            "0.9",
            "<html>\n0.9.8",
            "0.9.8-1 \x1b[2J",
        ] {
            assert_eq!(version_alone(other), None, "{other:?}");
        }
    }

    #[test]
    fn versions_compare_as_numbers_not_as_text() {
        assert!(is_newer("0.4.10", "0.4.9"), "10 is more than 9");
        assert!(is_newer("v0.5.0", "0.4.5"));
        assert!(is_newer("1.0.0", "0.99.99"));
        assert!(!is_newer("0.4.5", "0.4.5"), "the same is not newer");
        assert!(
            !is_newer("0.4.4", "0.4.5"),
            "an older release is not offered"
        );
    }

    #[test]
    fn something_that_is_not_a_version_is_never_newer() {
        assert!(!is_newer("latest", "0.4.5"));
        assert!(!is_newer("0.5", "0.4.5"), "two numbers is not a version");
        assert!(!is_newer("0.5.0.1", "0.4.5"), "nor is four");
        assert!(!is_newer("", "0.4.5"));
        assert!(
            is_newer("0.5.0-rc1", "0.4.5"),
            "a pre-release label is read past, not refused"
        );
    }

    #[test]
    fn the_running_version_reads_as_a_version() {
        assert!(parse(running()).is_some(), "{}", running());
    }

    #[test]
    fn the_newest_release_is_read_off_the_redirect() {
        let headers = "HTTP/2 302 \r\n\
                       date: Sat, 10 Oct 2026 22:00:00 GMT\r\n\
                       location: https://github.com/mattsaund/tiny/releases/tag/v0.4.6\r\n\
                       \r\n";
        assert_eq!(tag_from_headers(headers).as_deref(), Some("v0.4.6"));
        // Header names are not case-sensitive, and HTTP/1.1 capitalizes them.
        let headers = "HTTP/1.1 302 Found\nLocation: https://github.com/a/b/releases/tag/v1.2.3\n";
        assert_eq!(tag_from_headers(headers).as_deref(), Some("v1.2.3"));
    }

    #[test]
    fn a_repository_with_no_release_names_none() {
        // GitHub sends the release list instead, which has no tag in it.
        let headers = "HTTP/2 302\r\nlocation: https://github.com/mattsaund/tiny/releases\r\n";
        assert_eq!(tag_from_headers(headers), None);
        assert_eq!(
            tag_from_headers("HTTP/2 200\r\n"),
            None,
            "no redirect at all"
        );
    }

    #[test]
    fn the_installers_come_from_the_same_repository_as_the_releases() {
        assert!(repo().starts_with("https://github.com/"), "{}", repo());
        assert!(
            raw().starts_with("https://raw.githubusercontent.com/"),
            "{}",
            raw()
        );
        let installer = installer();
        let program = installer.get_program().to_string_lossy().into_owned();
        assert!(matches!(program.as_str(), "sh" | "powershell"), "{program}");
        // And of the release that is being installed, not of whatever is newest.
        let run = installer.get_args().last().unwrap().to_string_lossy();
        assert!(run.contains(&raw()), "{run}");
        assert!(run.contains("TINY_REF"), "{run}");
        assert!(!run.contains("/main"), "{run}");
    }
}
