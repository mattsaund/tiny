//! tiny in the console that Windows opens by itself, around Command Prompt or
//! PowerShell, as someone has it who has installed nothing else.
//!
//! `tests/terminals.rs` runs tiny in a ConPTY, which is what Windows Terminal is
//! built on. A console is drawn on another way, and an old one on yet another, see
//! `src/screen`. So this opens one, puts keys and clicks into it, and reads what is
//! on the screen back out, all through Windows.
//!
//! What it opens is the console that the Windows it runs on has: the one of
//! Windows 7 or 8 there, and on a newer one whichever it is set to have.
#![cfg(windows)]

use std::fs::File;
use std::io::Write;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use windows_sys::Win32::System::Console::{
    CONSOLE_SCREEN_BUFFER_INFO, COORD, FROM_LEFT_1ST_BUTTON_PRESSED, GetConsoleScreenBufferInfo,
    INPUT_RECORD, INPUT_RECORD_0, KEY_EVENT, KEY_EVENT_RECORD, KEY_EVENT_RECORD_0,
    LEFT_CTRL_PRESSED, MOUSE_EVENT, MOUSE_EVENT_RECORD, ReadConsoleOutputAttribute,
    ReadConsoleOutputCharacterW, WriteConsoleInputW,
};

/// How long anything may take to appear.
const PATIENCE: Duration = Duration::from_secs(30);

/// Set for the copy of this program that has the console.
const INSIDE: &str = "TINY_TEST_CONSOLE";

/// What the shell had on its screen.
const BEFORE: &str = "what was here before";

/// The test is another copy of this program, started in a console of its own, as
/// the one it is started from may have none, or somebody's.
#[test]
fn it_is_drawn_and_typed_into_in_windows_own_console() {
    if std::env::var_os(INSIDE).is_some() {
        return inside();
    }
    const CREATE_NEW_CONSOLE: u32 = 0x10;
    let name = "it_is_drawn_and_typed_into_in_windows_own_console";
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

fn inside() {
    let mut screen = open("CONOUT$");
    write!(screen, "{BEFORE}").unwrap();

    let project = tempfile::tempdir().unwrap();
    let p = project.path();
    std::fs::write(p.join("a.txt"), "the first line\nthe second line\n").unwrap();
    std::fs::write(p.join("notes.md"), "# Notes\n\nsome words\n").unwrap();
    std::fs::write(p.join("wide.txt"), "\u{65e5}\u{672c}\u{8a9e}\n".repeat(5)).unwrap();
    let config = tempfile::tempdir().unwrap();
    std::fs::create_dir(config.path().join("tiny")).unwrap();
    std::fs::write(
        config.path().join("tiny/tiny.conf"),
        "update_check = false\n",
    )
    .unwrap();
    // Or another, for an old Windows, which nothing can be built on.
    let built = || env!("CARGO_BIN_EXE_tiny").into();
    let mut command = Command::new(std::env::var_os("TINY_TO_TEST").unwrap_or_else(built));
    command
        .arg(p)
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
    let mut tiny = command.spawn().unwrap();

    wait_for("BROWSER");
    wait_for("notes.md");
    let (top, colors) = (row(0), colors(0));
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

/// The colors of one row, each that there is once, in the order they come in.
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
    found.dedup();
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
    let event = |down: bool| INPUT_RECORD {
        EventType: KEY_EVENT as u16,
        Event: INPUT_RECORD_0 {
            KeyEvent: KEY_EVENT_RECORD {
                bKeyDown: down.into(),
                wRepeatCount: 1,
                wVirtualKeyCode: number,
                wVirtualScanCode: 0,
                uChar: KEY_EVENT_RECORD_0 {
                    UnicodeChar: types as u16,
                },
                dwControlKeyState: held,
            },
        },
    };
    send(&[event(true), event(false)]);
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
fn ended(tiny: &mut Child) -> bool {
    let start = Instant::now();
    loop {
        if let Some(status) = tiny.try_wait().unwrap() {
            return status.success();
        }
        if start.elapsed() > PATIENCE {
            let _ = tiny.kill();
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}
