//! The installers, run as anybody would, with a release of their own making in the
//! place of the one on GitHub.
//!
//! What matters most is what they do with a download that is not what was released.
//! Every release has a list of its files and their SHA-256, and what does not match
//! it must not be installed, whichever program the system has to work that out
//! with. So these run on every system that the installers are for, which is all but
//! Redox. They ask nothing of the network, and put nothing anywhere but in a
//! temporary folder.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use tempfile::TempDir;

/// What is installed before.
const OLD: &str = "the tiny that was here before";

/// The SHA-256 of `data`, worked out here, as the programs that could tell are part
/// of what is tested.
fn sha256(data: &[u8]) -> String {
    let primes = (2u32..).filter(|n| (2..*n).all(|by| n % by != 0));
    let primes: Vec<f64> = primes.take(64).map(f64::from).collect();
    let fraction = |root: f64| (root.fract() * f64::from(2).powi(32)) as u32;
    let mut sum: Vec<u32> = primes[..8].iter().map(|p| fraction(p.sqrt())).collect();

    let mut padded = data.to_vec();
    padded.push(0x80);
    padded.resize((data.len() + 9).next_multiple_of(64) - 8, 0);
    padded.extend((data.len() as u64 * 8).to_be_bytes());
    for block in padded.chunks(64) {
        let words = block.chunks(4).map(|w| w.try_into().unwrap());
        let mut words: Vec<u32> = words.map(u32::from_be_bytes).collect();
        for i in 16..64 {
            let (a, b) = (words[i - 15], words[i - 2]);
            let a = a.rotate_right(7) ^ a.rotate_right(18) ^ (a >> 3);
            let b = b.rotate_right(17) ^ b.rotate_right(19) ^ (b >> 10);
            let sum = words[i - 16].wrapping_add(words[i - 7]);
            words.push(sum.wrapping_add(a).wrapping_add(b));
        }
        let mut v = sum.clone();
        for (word, prime) in words.iter().zip(&primes) {
            let (a, e) = (v[0], v[4]);
            let first = v[7]
                .wrapping_add(e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25))
                .wrapping_add((e & v[5]) ^ (!e & v[6]))
                .wrapping_add(fraction(prime.cbrt()))
                .wrapping_add(*word);
            let second = (a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22))
                .wrapping_add((a & v[1]) ^ (a & v[2]) ^ (v[1] & v[2]));
            v.rotate_right(1);
            v[4] = v[4].wrapping_add(first);
            v[0] = first.wrapping_add(second);
        }
        for (sum, v) in sum.iter_mut().zip(v) {
            *sum = sum.wrapping_add(v);
        }
    }
    sum.iter().map(|word| format!("{word:08x}")).collect()
}

#[test]
fn the_sha_256_worked_out_here_is_right() {
    for (data, sum) in [
        (
            "",
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
        ),
        (
            "abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq",
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1",
        ),
    ] {
        assert_eq!(sha256(data.as_bytes()), sum, "{data:?}");
    }
}

/// The list a release has of its files, for one in which the archive is `archive`.
/// What the archive is called goes by the system, so it is `ARCHIVE` here, and the
/// stand-ins below put in the name they were asked for.
fn list(archive: &[u8]) -> String {
    let version = sha256(b"99.0.0\n");
    format!("{version}  VERSION\n{}  ARCHIVE\n", sha256(archive))
}

/// Lists that do not say what the archive should be: none at all, one with nothing
/// in it, one with only another file, and the page that a network has for every
/// address until somebody signs in.
fn lists_without_it(archive: &[u8]) -> Vec<Option<String>> {
    let other = list(archive).replace("ARCHIVE", "ARCHIVE.old");
    let page = "<html>\n<p>Welcome to the hotel</p>\n</html>\n";
    vec![None, Some(String::new()), Some(other), Some(page.into())]
}

/// A computer with an old tiny on it, and a GitHub of its own.
struct Computer {
    home: TempDir,
    #[cfg(unix)]
    _alone: std::sync::MutexGuard<'static, ()>,
}

/// How an installer ended, and all it said.
struct Outcome {
    worked: bool,
    said: String,
}

impl Computer {
    fn at(&self, name: &str) -> PathBuf {
        self.home.path().join(name)
    }

    /// Where tiny is.
    fn tiny(&self) -> PathBuf {
        let exe = format!("tiny{}", std::env::consts::EXE_SUFFIX);
        self.at("bin").join(exe)
    }

    /// Have a release on GitHub, of this archive and this list.
    fn release(&self, archive: &[u8], list: Option<&str>) {
        fs::write(self.at("github/archive"), archive).unwrap();
        let _ = fs::remove_file(self.at("github/SHA256SUMS"));
        if let Some(list) = list {
            fs::write(self.at("github/SHA256SUMS"), list).unwrap();
        }
    }

    /// Whether everything is as it was: the old tiny in its place, and nothing
    /// left lying about.
    fn untouched(&self) -> bool {
        fs::read(self.tiny()).unwrap() == OLD.as_bytes()
            && fs::read_dir(self.at("bin")).unwrap().count() == 1
            && fs::read_dir(self.at("temp")).unwrap().count() == 0
    }

    /// `command`, run on this computer.
    fn run(&self, command: &mut Command) -> Outcome {
        let done = command
            .current_dir(self.at("temp"))
            .env("TINY_PREFIX", self.at("bin"))
            .env("TINY_UPDATE", "1")
            .env_remove("TINY_REF")
            .env_remove("TINY_REPO")
            .env_remove("TINY_FROM_SOURCE")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&done.stdout) + String::from_utf8_lossy(&done.stderr);
        Outcome {
            worked: done.status.success(),
            said: said.into_owned(),
        }
    }
}

fn folders(home: &Path) {
    for folder in ["bin", "github", "programs", "temp"] {
        fs::create_dir(home.join(folder)).unwrap();
    }
}

#[cfg(unix)]
mod unix {
    use std::os::unix::fs::PermissionsExt;
    use std::sync::{Mutex, PoisonError};

    use super::*;

    /// What stands in for curl. It has the installer and the files of one release,
    /// says that this is the newest, and finds nothing at any other address.
    const CURL: &str = r#"
for address; do :; done
github=$(dirname "$0")/../github
releases=https://github.com/mattsaund/tiny/releases
installer=https://raw.githubusercontent.com/mattsaund/tiny/refs/tags/v99.0.0/install.sh
file=${address##*/}
case "$1 $address" in
    "-fsSI $releases/latest")
        echo "location: $releases/tag/v99.0.0" ;;
    "-fsSLI $releases/latest/download/$file")
        echo "location: $releases/download/v99.0.0/$file" ;;
    "-fsSL $releases/download/v99.0.0/SHA256SUMS")
        sed "s/ARCHIVE/$(cat "$github/asked")/" "$github/SHA256SUMS" ;;
    "-fsSL $releases/download/v99.0.0/$file")
        echo "$file" > "$github/asked"
        cat "$github/archive" ;;
    "-fsSL $installer")
        cat "$github/install.sh" ;;
    *) exit 22 ;;
esac
"#;

    /// Every program that `sha256_of` in install.sh knows.
    const PROGRAMS: [&str; 6] = [
        "sha256sum",
        "shasum",
        "sha256",
        "digest",
        "cksum",
        "openssl",
    ];

    /// A script, for the shell that is on the PATH, which is not in `/bin` everywhere.
    fn script(lines: &str) -> String {
        let path = std::env::var_os("PATH").unwrap();
        let sh = std::env::split_paths(&path).map(|folder| folder.join("sh"));
        let sh = sh.into_iter().find(|sh| sh.is_file()).unwrap();
        format!("#!{}\n{lines}\n", sh.display())
    }

    fn write_program(file: &Path, lines: &str) {
        fs::write(file, script(lines)).unwrap();
        fs::set_permissions(file, fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// All there is to a tiny here.
    fn tiny_that_says(what: &str) -> String {
        format!("echo 'tiny {what}'")
    }

    /// The archive of a release whose tiny says it is `what`.
    fn archive(what: &str) -> Vec<u8> {
        let folder = TempDir::new().unwrap();
        write_program(&folder.path().join("tiny"), &tiny_that_says(what));
        let mut tar = Command::new("tar");
        tar.args(["-czf", "archive", "tiny"]);
        assert!(tar.current_dir(&folder).status().unwrap().success());
        fs::read(folder.path().join("archive")).unwrap()
    }

    impl Computer {
        /// One at a time. A program cannot be started while it is open for writing,
        /// and what one test has open is open for a moment in whatever another starts.
        fn new() -> Self {
            static ALONE: Mutex<()> = Mutex::new(());
            let alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
            let home = TempDir::new().unwrap();
            folders(home.path());
            let computer = Self {
                home,
                _alone: alone,
            };
            computer.program("curl", CURL);
            // It should never come to these, and does not get far if it does.
            computer.program("git", "exit 1");
            computer.program("cargo", "exit 1");
            fs::write(
                computer.at("github/install.sh"),
                include_str!("../install.sh"),
            )
            .unwrap();
            fs::write(computer.tiny(), OLD).unwrap();
            computer
        }

        /// Have a program called `name`, before any of the system's own.
        fn program(&self, name: &str, lines: &str) {
            write_program(&self.at("programs").join(name), lines);
        }

        fn run_here(&self, command: &mut Command) -> Outcome {
            let mut path = vec![self.at("programs")];
            path.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap()));
            self.run(
                command
                    .env("PATH", std::env::join_paths(path).unwrap())
                    .env("HOME", self.home.path())
                    .env("TMPDIR", self.at("temp")),
            )
        }

        fn install(&self) -> Outcome {
            self.run_here(Command::new("sh").arg(self.at("github/install.sh")))
        }

        /// Whether tiny is the one that says it is `what`.
        fn has(&self, what: &str) -> bool {
            fs::read(self.tiny()).unwrap() == script(&tiny_that_says(what)).as_bytes()
        }
    }

    #[test]
    fn what_was_released_is_installed() {
        let computer = Computer::new();
        let released = archive("99.0.0");
        computer.release(&released, Some(&list(&released)));
        let Outcome { worked, said } = computer.install();
        assert!(worked && computer.has("99.0.0"), "{said}");
        assert!(said.contains("checked it against"), "{said}");
    }

    #[test]
    fn a_download_that_is_something_else_is_not_installed() {
        let computer = Computer::new();
        // As good an archive as the one that was released.
        let swapped = archive("99.0.0, or so it says");
        computer.release(&swapped, Some(&list(&archive("99.0.0"))));
        let Outcome { worked, said } = computer.install();
        assert!(!worked && computer.untouched(), "{said}");
        assert!(said.contains("not the file that was released"), "{said}");
        assert!(!said.contains("building"), "{said}");
    }

    #[test]
    fn nor_is_one_that_nothing_is_said_about() {
        let computer = Computer::new();
        let released = archive("99.0.0");
        for list in lists_without_it(&released) {
            computer.release(&released, list.as_deref());
            let Outcome { worked, said } = computer.install();
            assert!(!worked && computer.untouched(), "{list:?}: {said}");
            assert!(said.contains("could not check"), "{list:?}: {said}");
            assert!(!said.contains("building"), "{list:?}: {said}");
        }
    }

    #[test]
    fn every_program_that_can_tell_says_the_same() {
        let computer = Computer::new();
        let released = archive("99.0.0");
        let swapped = archive("99.0.0, or so it says");
        let list = list(&released);
        let mut can_tell = Vec::new();
        // Each by itself, with the others there and of no use, and then none.
        for only in PROGRAMS.map(Some).into_iter().chain([None]) {
            for program in PROGRAMS {
                let _ = fs::remove_file(computer.at("programs").join(program));
                if Some(program) != only {
                    computer.program(program, "exit 1");
                }
            }
            fs::write(computer.tiny(), OLD).unwrap();
            computer.release(&released, Some(&list));
            let Outcome { worked, said } = computer.install();
            assert!(worked && computer.has("99.0.0"), "{only:?}: {said}");
            if said.contains("not checked") {
                continue;
            }
            can_tell.push(only);
            fs::write(computer.tiny(), OLD).unwrap();
            computer.release(&swapped, Some(&list));
            let Outcome { worked, said } = computer.install();
            assert!(!worked && computer.untouched(), "{only:?}: {said}");
        }
        println!("{can_tell:?} can tell");
        assert!(!can_tell.contains(&None));
        assert!(!can_tell.is_empty(), "nothing on this system can");
    }

    #[test]
    fn an_update_takes_the_installer_of_the_release_it_installs() {
        let computer = Computer::new();
        let released = archive("99.0.0");
        let ours = Path::new(env!("CARGO_BIN_EXE_tiny"));
        fs::copy(ours, computer.tiny()).unwrap();

        // Not when it is something else.
        let swapped = archive("99.0.0, or so it says");
        computer.release(&swapped, Some(&list(&released)));
        let Outcome { worked, said } =
            computer.run_here(Command::new(computer.tiny()).arg("--update"));
        assert!(!worked, "{said}");
        assert!(said.contains("not the file that was released"), "{said}");
        assert!(said.contains("the update did not install"), "{said}");
        let size = |file: &Path| fs::metadata(file).unwrap().len();
        assert_eq!(size(&computer.tiny()), size(ours), "{said}");

        computer.release(&released, Some(&list(&released)));
        let Outcome { worked, said } =
            computer.run_here(Command::new(computer.tiny()).arg("--update"));
        assert!(worked && computer.has("99.0.0"), "{said}");
        assert!(said.contains("tiny 99.0.0 installed"), "{said}");
    }
}

#[cfg(windows)]
mod windows {
    use super::*;

    /// What stands in for the parts of install.ps1 that reach out: to GitHub, and
    /// into the PATH and the Start menu of whoever runs this.
    const STAND_INS: &str = r#"
$github = Join-Path $PSScriptRoot 'github'
function Get-ReleaseTag([string]$Url) { 'v99.0.0' }
function Save-Url([string]$Url, [string]$Path, [int]$From, [int]$To, [string]$What) {
    $file = $Url -replace '.*/', ''
    if ($Url -ne "https://github.com/mattsaund/tiny/releases/download/v99.0.0/$file") {
        throw "there is nothing at $Url"
    }
    if ($file -eq 'SHA256SUMS') {
        $list = [IO.File]::ReadAllText("$github\SHA256SUMS")
        [IO.File]::WriteAllText($Path, $list.Replace('ARCHIVE', $global:asked))
    }
    else {
        $global:asked = $file
        [IO.File]::Copy("$github\archive", $Path)
    }
    (Get-Item $Path).Length
}
function Add-ToPath([string]$Prefix) { }
function Install-Menu([string]$Exe) { $false }
function Install-FromSource { throw 'it went on to building' }
"#;

    /// install.ps1 with those in the place of its own, which go by another name.
    fn installer() -> String {
        let mut installer = include_str!("../install.ps1").to_string();
        for line in STAND_INS.lines() {
            let Some(name) = line.strip_prefix("function ") else {
                continue;
            };
            let name = name.split(['(', ' ']).next().unwrap();
            let own = format!("function {name}(");
            assert!(installer.contains(&own), "there is no {name} any more");
            installer = installer.replace(&own, &format!("function Own-{name}("));
        }
        format!("{STAND_INS}\n{installer}\nexit $global:LASTEXITCODE\n")
    }

    /// The zip of a release, with `beside` in it beside a tiny.
    fn archive(beside: &str) -> Vec<u8> {
        let folder = TempDir::new().unwrap();
        let files = folder.path().join("files");
        fs::create_dir(&files).unwrap();
        fs::copy(env!("CARGO_BIN_EXE_tiny"), files.join("tiny.exe")).unwrap();
        fs::write(files.join("README.md"), beside).unwrap();
        let zip = folder.path().join("archive");
        let done = Command::new("powershell")
            .args(["-NoProfile", "-Command"])
            .arg(
                "Add-Type -AssemblyName System.IO.Compression.FileSystem; \
                 [IO.Compression.ZipFile]::CreateFromDirectory($env:FILES, $env:ZIP, 'NoCompression', $false)",
            )
            .env("FILES", &files)
            .env("ZIP", &zip)
            .status()
            .unwrap();
        assert!(done.success());
        fs::read(zip).unwrap()
    }

    impl Computer {
        fn new() -> Self {
            let home = TempDir::new().unwrap();
            folders(home.path());
            let computer = Self { home };
            fs::write(computer.at("install.ps1"), installer()).unwrap();
            fs::write(computer.tiny(), OLD).unwrap();
            computer
        }

        /// In each PowerShell there is: the one of Windows, and the newer one.
        fn install(&self) -> Vec<Outcome> {
            let mut outcomes = Vec::new();
            for shell in ["powershell", "pwsh"] {
                if shell == "pwsh" && Command::new(shell).arg("-Version").output().is_err() {
                    continue;
                }
                fs::write(self.tiny(), OLD).unwrap();
                let mut command = Command::new(shell);
                command
                    .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
                    .arg(self.at("install.ps1"))
                    .env("TEMP", self.at("temp"))
                    .env("TMP", self.at("temp"));
                let mut outcome = self.run(&mut command);
                outcome.said.insert_str(0, &format!("in {shell}:\n"));
                outcomes.push(outcome);
            }
            outcomes
        }
    }

    #[test]
    fn what_was_released_is_installed() {
        let computer = Computer::new();
        let released = archive("released");
        computer.release(&released, Some(&list(&released)));
        for Outcome { worked, said } in computer.install() {
            assert!(worked, "{said}");
            assert!(said.contains("checked it against"), "{said}");
        }
        let ours = fs::read(env!("CARGO_BIN_EXE_tiny")).unwrap();
        assert!(fs::read(computer.tiny()).unwrap() == ours);
    }

    #[test]
    fn a_download_that_is_something_else_is_not_installed() {
        let computer = Computer::new();
        let list = list(&archive("released"));
        computer.release(&archive("swapped"), Some(&list));
        for Outcome { worked, said } in computer.install() {
            assert!(!worked && computer.untouched(), "{said}");
            assert!(said.contains("not the file that was released"), "{said}");
            assert!(!said.contains("building"), "{said}");
        }
    }

    #[test]
    fn nor_is_one_that_nothing_is_said_about() {
        let computer = Computer::new();
        let released = archive("released");
        for list in lists_without_it(&released) {
            computer.release(&released, list.as_deref());
            for Outcome { worked, said } in computer.install() {
                assert!(!worked && computer.untouched(), "{list:?}: {said}");
                assert!(said.contains("could not check"), "{list:?}: {said}");
                assert!(!said.contains("building"), "{list:?}: {said}");
            }
        }
    }
}
