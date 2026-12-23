//! tiny in the console that Windows opens by itself, around Command Prompt or
//! PowerShell, as someone has it who has installed nothing else.
//!
//! `tests/terminals.rs` runs tiny in a ConPTY, which is what Windows Terminal is
//! built on. A console is drawn on another way, and an old one on yet another, see
//! `src/screen`. So this opens one, puts keys and clicks into it, and reads what is
//! on the screen back out, all through Windows.
//!
//! What it opens is the console that the Windows it runs on has: the one of
//! Windows 7 or 8 there, and on a newer one whichever it is set to have. On the
//! newest that can be Windows Terminal, see [`is_windows_own`].
#![cfg(windows)]

use std::fs::File;
use std::io::Write;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use tempfile::TempDir;
use windows_sys::Win32::System::Console::{
    CONSOLE_SCREEN_BUFFER_INFO, CONSOLE_SCREEN_BUFFER_INFOEX, COORD, FROM_LEFT_1ST_BUTTON_PRESSED,
    GetConsoleScreenBufferInfo, GetConsoleScreenBufferInfoEx, GetConsoleWindow, INPUT_RECORD,
    INPUT_RECORD_0, KEY_EVENT, KEY_EVENT_RECORD, KEY_EVENT_RECORD_0, LEFT_ALT_PRESSED,
    LEFT_CTRL_PRESSED, MOUSE_EVENT, MOUSE_EVENT_RECORD, RIGHT_ALT_PRESSED,
    ReadConsoleOutputAttribute, ReadConsoleOutputCharacterW, SHIFT_PRESSED,
    SetConsoleScreenBufferInfoEx, SetConsoleTextAttribute, WriteConsoleInputW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::GetClassNameW;

/// How long anything may take to appear.
const PATIENCE: Duration = Duration::from_secs(30);

/// Set for the copy of this program that has the console.
const INSIDE: &str = "TINY_TEST_CONSOLE";

/// What the shell had on its screen.
const BEFORE: &str = "what was here before";

/// Run the test called `name` in a console of its own, as the one it is started
/// from may have none, or somebody's: another copy of this program does it.
fn in_a_console(name: &str, inside: fn()) {
    if std::env::var_os(INSIDE).is_some() {
        return inside();
    }
    const CREATE_NEW_CONSOLE: u32 = 0x10;
    let done = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--nocapture"])
        .env(INSIDE, "1")
        .creation_flags(CREATE_NEW_CONSOLE)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&done.stdout);
    assert!(
        done.status.success(),
        "{said}{}",
        String::from_utf8_lossy(&done.stderr)
    );
    print!("{said}");
}

/// Whether what shows this console is the console's own window. Windows 11 can
/// have Windows Terminal show every new one, and what that has for colors nobody
/// can set or read from here.
fn is_windows_own() -> bool {
    let mut name = [0u16; 64];
    // SAFETY: there is room for as many as it is told.
    let len = unsafe { GetClassNameW(GetConsoleWindow(), name.as_mut_ptr(), name.len() as i32) };
    String::from_utf16_lossy(&name[..len.max(0) as usize]) == "ConsoleWindowClass"
}

/// tiny, in this console. It goes when the test does: one that is left behind
/// keeps hold of what the test says with, and nobody hears why it failed.
struct Tiny {
    program: Child,
    _config: TempDir,
}

impl Drop for Tiny {
    fn drop(&mut self) {
        let _ = self.program.kill();
        let _ = self.program.wait();
    }
}

/// The tiny to test. That can be another than the one built along with this, for an
/// old Windows, which nothing can be built on.
fn built() -> PathBuf {
    std::env::var_os("TINY_TO_TEST")
        .unwrap_or_else(|| env!("CARGO_BIN_EXE_tiny").into())
        .into()
}

/// Start tiny on `path`, in this console.
fn tiny_on(path: &Path) -> Tiny {
    let config = tempfile::tempdir().unwrap();
    std::fs::create_dir(config.path().join("tiny")).unwrap();
    std::fs::write(
        config.path().join("tiny/tiny.conf"),
        "update_check = false\n",
    )
    .unwrap();
    let mut command = Command::new(built());
    command
        .arg(path)
        .env("XDG_CONFIG_HOME", config.path())
        .stdin(open("CONIN$"))
        .stdout(open("CONOUT$"))
        .stderr(open("CONOUT$"));
    // None of what would say that this is something else.
    for var in [
        "TERM",
        "TERM_PROGRAM",
        "WT_SESSION",
        "ConEmuANSI",
        "NO_COLOR",
    ] {
        command.env_remove(var);
    }
    Tiny {
        program: command.spawn().unwrap(),
        _config: config,
    }
}

/// An update can only set aside the tiny that is running. That one is deleted by the
/// next to start.
#[test]
fn what_an_update_set_aside_goes_with_the_next_start() {
    const DETACHED_PROCESS: u32 = 0x8;
    let folder = tempfile::tempdir().unwrap();
    let file = |name| folder.path().join(name);
    let (tiny, old, theirs) = (
        file("tiny.exe"),
        file("tiny.exe.old-0123abcd"),
        file("tiny.exe.old-and-good"),
    );
    std::fs::copy(built(), &tiny).unwrap();
    std::fs::write(&old, "from before the update").unwrap();
    std::fs::write(&theirs, "somebody's own").unwrap();
    // Without a console to draw on it gets no further than this.
    let done = Command::new(&tiny)
        .arg(folder.path())
        .env("XDG_CONFIG_HOME", folder.path())
        .creation_flags(DETACHED_PROCESS)
        .output()
        .unwrap();
    assert!(!done.status.success());
    assert!(!old.exists());
    assert!(theirs.exists());
}

#[test]
fn it_is_drawn_and_typed_into_in_windows_own_console() {
    in_a_console(
        "it_is_drawn_and_typed_into_in_windows_own_console",
        drawn_and_typed_into,
    );
}

fn drawn_and_typed_into() {
    let mut screen = open("CONOUT$");
    write!(screen, "{BEFORE}").unwrap();

    let project = tempfile::tempdir().unwrap();
    let p = project.path();
    std::fs::write(p.join("a.txt"), "the first line\nthe second line\n").unwrap();
    std::fs::write(p.join("notes.md"), "# Notes\n\nsome words\n").unwrap();
    std::fs::write(p.join("wide.txt"), "\u{65e5}\u{672c}\u{8a9e}\n".repeat(5)).unwrap();
    let mut tiny = tiny_on(p);

    wait_for("BROWSER");
    wait_for("notes.md");
    let (top, mut colors) = (row(0), colors(0));
    colors.dedup();
    assert!(top.starts_with('\u{250c}'), "a frame, in lines: {top}");
    assert!(
        top.trim_end().ends_with('\u{2510}'),
        "as wide as the window: {top}"
    );
    println!("{}\nthe colors of the first row: {colors:x?}", text());

    // A file beside the browser, with its title and the number of its first line,
    // which an old console was once left without.
    while !row(0).contains("a.txt") {
        let on = row(0);
        key(0x28, '\0', 0);
        wait_until("the browser to move on", || row(0) != on);
    }
    wait_until("the file beside the browser", || {
        row(1).contains("1 the first line") && row(2).contains("2 the second line")
    });
    println!("{}", text());

    // Into it, with a word typed there, and saved.
    key(0x0d, '\r', 0);
    for c in "typed ".chars() {
        key(0, c, 0);
    }
    wait_for("typed the first line");
    key(0x53, '\x13', LEFT_CTRL_PRESSED);
    let saved = || std::fs::read_to_string(p.join("a.txt")).unwrap();
    wait_until("the file to be saved", || saved().starts_with("typed the"));

    // A click on the other file.
    let at = find("notes.md").expect("the browser is still there");
    click(at);
    wait_until("the note to be shown", || row(0).contains("notes.md "));
    println!("{}", text());

    // Five lines of characters two columns wide, and then a file of two lines,
    // which is all there has to be. An old console keeps half of each unless it
    // is told.
    click(find("wide.txt").expect("it is in the browser"));
    wait_until("the wide one to be shown", || {
        row(0).contains("wide.txt ") && row(5).contains('5')
    });
    println!("{}", text());
    click(find("a.txt").expect("so is this"));
    wait_until("the short one", || row(0).contains("a.txt "));
    for n in 3..6 {
        let row = row(n);
        let inside = row.trim_end().trim_end_matches('\u{2502}');
        let pane = inside.rsplit('\u{2502}').next().unwrap_or("");
        assert_eq!(pane.trim(), "", "row {n} of:\n{}", text());
    }

    key(0x51, '\x11', LEFT_CTRL_PRESSED);
    let status = ended(&mut tiny);
    assert!(status, "tiny did not end well:\n{}", text());
    wait_for(BEFORE);
    assert!(
        !text().contains("BROWSER"),
        "the shell's screen is as it was:\n{}",
        text()
    );
}

/// Most of what is typed is a key by itself. This is the rest: with AltGr, by the number
/// of the character, in two halves, and all at once, as a console pastes.
#[test]
fn text_is_text_whichever_way_it_is_typed() {
    in_a_console("text_is_text_whichever_way_it_is_typed", typed_in_any_way);
}

fn typed_in_any_way() {
    let project = tempfile::tempdir().unwrap();
    let file = project.path().join("a.txt");
    std::fs::write(&file, "old\n").unwrap();
    let mut tiny = tiny_on(&file);
    wait_for("1 old");
    let saved = |all: &str| {
        key(0x53, '\x13', LEFT_CTRL_PRESSED);
        wait_until(&format!("{all:?} in the file"), || {
            std::fs::read_to_string(&file).unwrap() == all
        });
    };

    // A brace on a German keyboard, and a letter on a Polish one.
    for (number, types) in [(0x37, '{'), (0x41, '\u{105}')] {
        key(number, types, LEFT_CTRL_PRESSED | RIGHT_ALT_PRESSED);
    }
    // Alt, and 0233 beside the arrows.
    let mut alt = strokes(0x12, '\u{e9}', 0);
    alt[0] = strokes(0x12, '\0', LEFT_ALT_PRESSED)[0];
    for digit in [3, 3, 2, 0] {
        alt.splice(1..1, strokes(0x60 + digit, '\0', LEFT_ALT_PRESSED));
    }
    send(&alt);
    // An emoji, as the window with all of them types it.
    key(0xe7, '\u{1f600}', 0);
    key(0x20, ' ', 0);
    saved("{\u{105}\u{e9}\u{1f600} old\n");

    let code = "def f():\r    if it:\r\tpass\r    return (1, [2])\r\r# \u{1f600} end ";
    let paste = |c| match c {
        '\r' => strokes(0x0d, c, 0),
        '\t' => strokes(0x09, c, 0),
        // Shift is pressed for each that needs it.
        '(' | ')' | ':' | '#' => {
            let mut all = strokes(0x10, '\0', SHIFT_PRESSED);
            all.splice(1..1, strokes(0x39, c, SHIFT_PRESSED));
            all
        }
        _ => strokes(0x41, c, 0),
    };
    send(&code.chars().flat_map(paste).collect::<Vec<_>>());
    let code = code.replace('\r', "\n");
    saved(&format!("{{\u{105}\u{e9}\u{1f600} {code}old\n"));

    key(0x51, '\x11', LEFT_CTRL_PRESSED);
    assert!(ended(&mut tiny), "tiny did not end well:\n{}", text());
}

/// Code is dark on a white console, and what stands out does not do so by being
/// paler than the rest.
#[test]
fn on_a_white_console_everything_can_be_read() {
    in_a_console("on_a_white_console_everything_can_be_read", read_on_white);
}

fn read_on_white() {
    if !is_windows_own() {
        println!("skipped, as something else shows this console");
        return;
    }
    let screen = open("CONOUT$");
    // Made white by what its colors are, which is how a theme for one does it. The
    // first is behind the text as it comes, and the eighth is the text's.
    // SAFETY: it is told how much room there is, and only fills that in.
    unsafe {
        let mut info: CONSOLE_SCREEN_BUFFER_INFOEX = std::mem::zeroed();
        info.cbSize = size_of::<CONSOLE_SCREEN_BUFFER_INFOEX>() as u32;
        let console = screen.as_raw_handle();
        assert_ne!(GetConsoleScreenBufferInfoEx(console, &mut info), 0);
        info.ColorTable[0] = 0x00f2_f2f2;
        info.ColorTable[7] = 0;
        // It says which are the last column and row, and is told which come after.
        info.srWindow.Right += 1;
        info.srWindow.Bottom += 1;
        assert_ne!(SetConsoleScreenBufferInfoEx(console, &info), 0);
    }
    let project = tempfile::tempdir().unwrap();
    let file = project.path().join("main.rs");
    std::fs::write(&file, "fn main() {\n    let size = \"big\";\n}\n").unwrap();
    let mut tiny = tiny_on(&file);

    wait_for("let size = \"big\"");
    let color = |what: &str| {
        let (x, y) = find(what).unwrap_or_else(|| panic!("no {what} on:\n{}", text()));
        colors(y)[usize::from(x.unsigned_abs())] & 15
    };
    // Blue, or the dark cyan that an old console has in its place. On black it is
    // a light green, which a new one calls gray.
    let string = color("big");
    assert!(matches!(string, 1 | 3), "{string} in:\n{}", text());
    // Bold is the color eight further on, and that is white here.
    let name = color("main.rs");
    assert_eq!(name, 7, "the name of the file in:\n{}", text());

    key(0x51, '\x11', LEFT_CTRL_PRESSED);
    assert!(ended(&mut tiny), "tiny did not end well:\n{}", text());
}

/// `color f0` makes a shell white, and a newer console goes on having black for its
/// own color. tiny is all on the one or all on the other, and the shell is white
/// again after it.
#[test]
fn after_a_color_f0_there_is_one_color_behind_everything() {
    in_a_console(
        "after_a_color_f0_there_is_one_color_behind_everything",
        behind_everything,
    );
}

fn behind_everything() {
    let mut screen = open("CONOUT$");
    // SAFETY: it takes any number.
    unsafe { SetConsoleTextAttribute(screen.as_raw_handle(), 0xf0) };
    write!(screen, "{BEFORE}").unwrap();
    let project = tempfile::tempdir().unwrap();
    let file = project.path().join("a.txt");
    std::fs::write(&file, "the first line\nthe second line\n").unwrap();
    let mut tiny = tiny_on(&file);

    wait_for("the second line");
    let (_, y) = find("the first line").expect("it is above that");
    for n in y..y + 6 {
        let mut behind: Vec<u16> = colors(n).iter().map(|color| color >> 4).collect();
        behind.dedup();
        assert_eq!(behind.len(), 1, "{behind:x?} in row {n} of:\n{}", text());
    }

    key(0x51, '\x11', LEFT_CTRL_PRESSED);
    assert!(ended(&mut tiny), "tiny did not end well:\n{}", text());
    wait_for(BEFORE);
    let (x, y) = find(BEFORE).expect("it is there again");
    assert_eq!(colors(y)[usize::from(x.unsigned_abs())], 0xf0);
    // And so is what the shell writes next.
    writeln!(screen, "\nand after").unwrap();
    wait_for("and after");
    let (x, y) = find("and after").unwrap();
    assert_eq!(colors(y)[usize::from(x.unsigned_abs())], 0xf0);
}

/// One side of the console this has: `CONIN$`, or `CONOUT$`, which is what it
/// shows at the moment.
fn open(name: &str) -> File {
    File::options().read(true).write(true).open(name).unwrap()
}

/// What the window shows of the screen: the first column and row, and how many.
fn window(screen: &File) -> (i16, i16, i16, i16) {
    // SAFETY: there is room for what it writes.
    let info = unsafe {
        let mut info: CONSOLE_SCREEN_BUFFER_INFO = std::mem::zeroed();
        assert_ne!(
            GetConsoleScreenBufferInfo(screen.as_raw_handle(), &mut info),
            0
        );
        info
    };
    let w = info.srWindow;
    (w.Left, w.Top, w.Right - w.Left + 1, w.Bottom - w.Top + 1)
}

/// One row of the window, every column of it.
fn row(n: i16) -> String {
    let screen = open("CONOUT$");
    let (left, top, width, _) = window(&screen);
    let mut units = vec![0u16; width as usize];
    let mut read = 0;
    let from = COORD {
        X: left,
        Y: top + n,
    };
    // SAFETY: there is room for as many as it is told.
    unsafe {
        ReadConsoleOutputCharacterW(
            screen.as_raw_handle(),
            units.as_mut_ptr(),
            width as u32,
            from,
            &mut read,
        );
    }
    String::from_utf16_lossy(&units[..read as usize])
}

/// The colors of one row, of every column: the text's, and sixteen times what is
/// behind it.
fn colors(n: i16) -> Vec<u16> {
    let screen = open("CONOUT$");
    let (left, top, width, _) = window(&screen);
    let mut found = vec![0u16; width as usize];
    let mut read = 0;
    let from = COORD {
        X: left,
        Y: top + n,
    };
    // SAFETY: as above.
    unsafe {
        ReadConsoleOutputAttribute(
            screen.as_raw_handle(),
            found.as_mut_ptr(),
            width as u32,
            from,
            &mut read,
        );
    }
    found.truncate(read as usize);
    found
}

/// The whole window as text, a line per row.
fn text() -> String {
    let (_, _, _, rows) = window(&open("CONOUT$"));
    let rows: Vec<String> = (0..rows).map(|n| row(n).trim_end().to_string()).collect();
    rows.join("\n")
}

/// Where `what` first is in the window: its column and row, from 0.
fn find(what: &str) -> Option<(i16, i16)> {
    let (_, _, _, rows) = window(&open("CONOUT$"));
    (0..rows).find_map(|y| {
        let row = row(y);
        row.find(what).map(|i| (row[..i].chars().count() as i16, y))
    })
}

fn wait_until(what: &str, ok: impl Fn() -> bool) {
    let start = Instant::now();
    while !ok() {
        assert!(
            start.elapsed() < PATIENCE,
            "never saw {what} on:\n{}",
            text()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn wait_for(what: &str) {
    wait_until(&format!("{what:?}"), || text().contains(what));
}

/// Put `events` into the keyboard and the mouse.
fn send(events: &[INPUT_RECORD]) {
    let keyboard = open("CONIN$");
    let mut written = 0;
    // SAFETY: it reads as many as there are.
    let done = unsafe {
        WriteConsoleInputW(
            keyboard.as_raw_handle(),
            events.as_ptr(),
            events.len() as u32,
            &mut written,
        )
    };
    assert_ne!(done, 0);
}

/// Press a key and let it go: its number, which is nothing for one that is only
/// known by what it types, and what is held down with it.
fn key(number: u16, types: char, held: u32) {
    send(&strokes(number, types, held));
}

/// What Windows says of that. What is two in UTF-16 is typed in two halves.
fn strokes(number: u16, types: char, held: u32) -> Vec<INPUT_RECORD> {
    let event = |types: u16, down: bool| INPUT_RECORD {
        EventType: KEY_EVENT as u16,
        Event: INPUT_RECORD_0 {
            KeyEvent: KEY_EVENT_RECORD {
                bKeyDown: down.into(),
                wRepeatCount: 1,
                wVirtualKeyCode: number,
                wVirtualScanCode: 0,
                uChar: KEY_EVENT_RECORD_0 { UnicodeChar: types },
                dwControlKeyState: held,
            },
        },
    };
    let halves = types.encode_utf16(&mut [0; 2]).to_vec();
    halves
        .into_iter()
        .flat_map(|half| [event(half, true), event(half, false)])
        .collect()
}

/// Press the left button at a column and a row, and let it go.
fn click((column, row): (i16, i16)) {
    let (left, top, _, _) = window(&open("CONOUT$"));
    let event = |buttons: u32| INPUT_RECORD {
        EventType: MOUSE_EVENT as u16,
        Event: INPUT_RECORD_0 {
            MouseEvent: MOUSE_EVENT_RECORD {
                dwMousePosition: COORD {
                    X: left + column,
                    Y: top + row,
                },
                dwButtonState: buttons,
                dwControlKeyState: 0,
                dwEventFlags: 0,
            },
        },
    };
    send(&[event(FROM_LEFT_1ST_BUTTON_PRESSED), event(0)]);
}

/// Wait for tiny to end. Whether it did, and well.
fn ended(tiny: &mut Tiny) -> bool {
    let start = Instant::now();
    while start.elapsed() < PATIENCE {
        if let Some(status) = tiny.program.try_wait().unwrap() {
            return status.success();
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}
