//! Windows' console as it was until 2017: in Windows 7, 8 and the first years of
//! 10, and in any newer one that is set to be like those again.
//!
//! It reads no escape sequences, or not enough of them. What it shows is a table
//! the system keeps, with a character and two of sixteen colors at every place,
//! and a program writes into the table. So that is how tiny draws there: what has
//! changed of a frame goes into the table a stretch at a time.
//!
//! tiny takes a table of its own, for the shell's to be as it was when it leaves.
//! The system goes back to that one by itself if tiny should be stopped.

use std::collections::BTreeSet;
use std::ffi::c_void;
use std::io;
use std::mem::zeroed;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicPtr, AtomicU16, Ordering};
use std::sync::{Mutex, PoisonError};

use ratatui::buffer::Cell;
use ratatui::layout::Position;
use unicode_width::UnicodeWidthStr;
use windows_sys::Wdk::System::SystemServices::RtlGetVersion;
use windows_sys::Win32::Foundation::{
    CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_READ, FILE_SHARE_WRITE};
use windows_sys::Win32::System::Console::{
    CHAR_INFO, CHAR_INFO_0, COMMON_LVB_LEADING_BYTE, COMMON_LVB_TRAILING_BYTE, CONSOLE_CURSOR_INFO,
    CONSOLE_SCREEN_BUFFER_INFO, CONSOLE_SCREEN_BUFFER_INFOEX, CONSOLE_TEXTMODE_BUFFER, COORD,
    CreateConsoleScreenBuffer, ENABLE_PROCESSED_OUTPUT, ENABLE_VIRTUAL_TERMINAL_PROCESSING,
    FillConsoleOutputAttribute, FillConsoleOutputCharacterW, GetConsoleCursorInfo, GetConsoleMode,
    GetConsoleOutputCP, GetConsoleScreenBufferInfo, GetConsoleScreenBufferInfoEx, GetStdHandle,
    SMALL_RECT, STD_OUTPUT_HANDLE, SetConsoleActiveScreenBuffer, SetConsoleCursorInfo,
    SetConsoleCursorPosition, SetConsoleMode, SetConsoleWindowInfo, WriteConsoleOutputW,
    WriteConsoleW,
};
use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;

use crate::config::{Rgb, Shades};

/// tiny's table, once it has one.
static TABLE: AtomicPtr<c_void> = AtomicPtr::new(null_mut());

/// The two colors the console had when tiny came, which are what "no color in
/// particular" means.
static USUAL: AtomicU16 = AtomicU16::new(7);

/// Whether the console reads escape sequences, if told to. So does whatever is
/// not one.
pub fn reads_escapes() -> bool {
    // SAFETY: these take any handle, and write to what is there for it.
    unsafe {
        let out = GetStdHandle(STD_OUTPUT_HANDLE);
        let mut mode = 0;
        GetConsoleMode(out, &mut mode) == 0
            || SetConsoleMode(out, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING) != 0
    }
}

/// The colors of a console of Windows' own: which of its sixteen tiny's screen has
/// behind the text, and its dark gray. Each of them can be set to any there is.
///
/// One that is drawn on through its table keeps the color it has at the moment.
/// One that is written `escapes` goes back to the one in its settings for "no
/// color", and that is another after a `color f0`, which turns the shell white
/// and nothing else. Which it is is seen on a screen that nobody else sees.
pub fn shades(escapes: bool) -> Option<Shades> {
    // SAFETY: the texts are as long as it is told, and so is the room for the
    // answer. A screen that is made here is closed here.
    unsafe {
        let shown = GetStdHandle(STD_OUTPUT_HANDLE);
        let mut screen = shown;
        if escapes {
            screen = new_screen()?;
            let mode = ENABLE_PROCESSED_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING;
            SetConsoleMode(screen, mode);
            let plain = windows_sys::w!("\x1b[m");
            WriteConsoleW(screen, plain, 3, null_mut(), null());
        }
        let mut found: CONSOLE_SCREEN_BUFFER_INFOEX = zeroed();
        found.cbSize = size_of::<CONSOLE_SCREEN_BUFFER_INFOEX>() as u32;
        let known = GetConsoleScreenBufferInfoEx(screen, &mut found) != 0;
        if screen != shown {
            CloseHandle(screen);
        }
        let color = |n: u16| {
            let [r, g, b, _] = found.ColorTable[usize::from(n & 0xf)].to_le_bytes();
            Some(Rgb(r, g, b))
        };
        known.then(|| Shades {
            background: color(found.wAttributes >> 4),
            dark_gray: color(8),
            ..Shades::default()
        })
    }
}

/// Another screen for the console, which it does not show until it is told to.
fn new_screen() -> Option<HANDLE> {
    // SAFETY: it takes no more than it is given here.
    let screen = unsafe {
        CreateConsoleScreenBuffer(
            GENERIC_READ | GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            null(),
            CONSOLE_TEXTMODE_BUFFER,
            null(),
        )
    };
    (screen != INVALID_HANDLE_VALUE).then_some(screen)
}

/// Whether Windows is from before its console had more than sixteen colors,
/// which came with the release of April 2017.
pub fn has_sixteen_colors() -> bool {
    // SAFETY: it is told how much room there is, and only fills that in.
    unsafe {
        let mut version: OSVERSIONINFOW = zeroed();
        version.dwOSVersionInfoSize = size_of::<OSVERSIONINFOW>() as u32;
        RtlGetVersion(&mut version) == 0 && version.dwBuildNumber < 15063
    }
}

/// Get a table for tiny, and have the console show that one.
pub fn take() -> io::Result<()> {
    // SAFETY: as above. The handle is tiny's from here on, and is never closed
    // before tiny is: the console would show the other table again.
    unsafe {
        let before = measure(GetStdHandle(STD_OUTPUT_HANDLE))?;
        USUAL.store(before.wAttributes & 0xff, Ordering::Relaxed);
        let table = new_screen().ok_or_else(io::Error::last_os_error)?;
        done(SetConsoleActiveScreenBuffer(table))?;
        TABLE.store(table, Ordering::Relaxed);
    }
    Ok(())
}

/// Whether tiny has one, and draws in this way.
pub fn taken() -> bool {
    !TABLE.load(Ordering::Relaxed).is_null()
}

/// Have the console show the shell's table again. Whether it showed tiny's.
pub fn give_back() -> bool {
    let table = TABLE.swap(null_mut(), Ordering::Relaxed);
    if !table.is_null() {
        // SAFETY: as above.
        unsafe { SetConsoleActiveScreenBuffer(GetStdHandle(STD_OUTPUT_HANDLE)) };
    }
    !table.is_null()
}

/// Where there is a character two columns wide, by its first.
static WIDE: Mutex<BTreeSet<(u16, u16)>> = Mutex::new(BTreeSet::new());

/// Draw these cells, each at its column and row.
pub fn draw<'a>(content: impl Iterator<Item = (u16, u16, &'a Cell)>) -> io::Result<()> {
    let usual = USUAL.load(Ordering::Relaxed);
    // The Windows of Japan, China and Korea have characters two columns wide, in
    // two halves. Any other has none, and shows something in their place, for
    // which one column is enough.
    // SAFETY: it takes nothing, and answers with a number.
    let halves = matches!(unsafe { GetConsoleOutputCP() }, 932 | 936 | 949 | 950);
    let mut wide = WIDE.lock().unwrap_or_else(PoisonError::into_inner);
    let mut stretch = Vec::new();
    let mut start = (0, 0);
    for (x, y, cell) in content {
        if (x, y) != (start.0 + stretch.len() as u16, start.1) {
            write(start, &stretch)?;
            stretch.clear();
            start = (x, y);
        }
        let colors = super::attribute(cell, usual);
        let symbol = cell.symbol();
        // There is room for sixteen bits, which is every character there was a
        // font for, and none of the emoji.
        let mut units = [0; 2];
        let unit = match symbol
            .chars()
            .next()
            .unwrap_or(' ')
            .encode_utf16(&mut units)
        {
            [unit] => *unit,
            _ => b'?'.into(),
        };
        let place = |unit, half| CHAR_INFO {
            Char: CHAR_INFO_0 { UnicodeChar: unit },
            Attributes: colors | half,
        };
        let was_wide = wide.remove(&(x, y));
        if symbol.width() > 1 {
            wide.insert((x, y));
            if halves {
                stretch.push(place(unit, COMMON_LVB_LEADING_BYTE));
                stretch.push(place(unit, COMMON_LVB_TRAILING_BYTE));
            } else {
                stretch.push(place(unit, 0));
                stretch.push(place(b' '.into(), 0));
            }
            continue;
        }
        if was_wide {
            // A terminal takes the other half away along with the one that is
            // written over, and is trusted to. What belongs there instead comes
            // next, if it is anything.
            let nothing = super::attribute(&Cell::EMPTY, usual);
            let blank = CHAR_INFO {
                Char: CHAR_INFO_0 {
                    UnicodeChar: b' '.into(),
                },
                Attributes: nothing,
            };
            write((x + 1, y), &[blank])?;
        }
        stretch.push(place(unit, 0));
    }
    write(start, &stretch)
}

/// Write one stretch of a row into the table.
fn write((x, y): (u16, u16), stretch: &[CHAR_INFO]) -> io::Result<()> {
    if stretch.is_empty() {
        return Ok(());
    }
    let (x, y, length) = (x as i16, y as i16, stretch.len() as i16);
    let mut place = SMALL_RECT {
        Left: x,
        Top: y,
        Right: x + length - 1,
        Bottom: y,
    };
    // SAFETY: what is read is the stretch, which is as long as this says.
    done(unsafe {
        WriteConsoleOutputW(
            TABLE.load(Ordering::Relaxed),
            stretch.as_ptr(),
            COORD { X: length, Y: 1 },
            COORD { X: 0, Y: 0 },
            &mut place,
        )
    })
}

/// Empty the table, and have the window show its beginning: it may be larger
/// than the window, once that has been made smaller.
pub fn clear() -> io::Result<()> {
    WIDE.lock().unwrap_or_else(PoisonError::into_inner).clear();
    let table = TABLE.load(Ordering::Relaxed);
    let origin = COORD { X: 0, Y: 0 };
    // SAFETY: as above.
    unsafe {
        let now = measure(table)?;
        let all = now.dwSize.X as u32 * now.dwSize.Y as u32;
        let mut written = 0;
        let usual = USUAL.load(Ordering::Relaxed);
        FillConsoleOutputCharacterW(table, b' '.into(), all, origin, &mut written);
        FillConsoleOutputAttribute(table, usual, all, origin, &mut written);
        let window = now.srWindow;
        if (window.Left, window.Top) != (0, 0) {
            let window = SMALL_RECT {
                Left: 0,
                Top: 0,
                Right: window.Right - window.Left,
                Bottom: window.Bottom - window.Top,
            };
            SetConsoleWindowInfo(table, 1, &window);
        }
    }
    Ok(())
}

/// Put the cursor at `position`.
pub fn move_cursor(position: Position) -> io::Result<()> {
    let place = COORD {
        X: position.x as i16,
        Y: position.y as i16,
    };
    // SAFETY: as above.
    done(unsafe { SetConsoleCursorPosition(TABLE.load(Ordering::Relaxed), place) })
}

/// Show the cursor, or hide it.
pub fn show_cursor(shown: bool) -> io::Result<()> {
    change_cursor(|cursor| cursor.bVisible = shown.into())
}

/// Give the cursor a height, in hundredths of a row.
pub fn shape_cursor(height: u32) -> io::Result<()> {
    change_cursor(|cursor| cursor.dwSize = height)
}

fn change_cursor(change: impl FnOnce(&mut CONSOLE_CURSOR_INFO)) -> io::Result<()> {
    let table = TABLE.load(Ordering::Relaxed);
    // SAFETY: as above.
    unsafe {
        let mut cursor: CONSOLE_CURSOR_INFO = zeroed();
        done(GetConsoleCursorInfo(table, &mut cursor))?;
        change(&mut cursor);
        done(SetConsoleCursorInfo(table, &cursor))
    }
}

/// How large a table is, how much of it the window shows, and in what colors.
fn measure(table: *mut c_void) -> io::Result<CONSOLE_SCREEN_BUFFER_INFO> {
    // SAFETY: as above.
    unsafe {
        let mut found: CONSOLE_SCREEN_BUFFER_INFO = zeroed();
        done(GetConsoleScreenBufferInfo(table, &mut found))?;
        Ok(found)
    }
}

/// What a function of Windows' answered, zero being that it failed.
fn done(answer: i32) -> io::Result<()> {
    match answer {
        0 => Err(io::Error::last_os_error()),
        _ => Ok(()),
    }
}
