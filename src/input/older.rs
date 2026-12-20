//! Ctrl with another key, on a Windows older than 10.
//!
//! What Windows says of a key is which one it is and what it types, and with
//! Ctrl it types nothing, or a character nobody sees. `crossterm` then asks for
//! what the key would have typed without, and Windows 8 has no answer for a
//! program in a console. So there the key was lost: Ctrl+S did not save, and
//! Ctrl+Q did not quit.
//!
//! The key is enough to go by. So where the console is an old one, tiny looks at
//! each thing that waits to be read before `crossterm` does, and takes those.

use std::io;
use std::mem::zeroed;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};
use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyModifiers};
use windows_sys::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::Console::{
    CAPSLOCK_ON, GetNumberOfConsoleInputEvents, INPUT_RECORD, KEY_EVENT, KEY_EVENT_RECORD,
    LEFT_ALT_PRESSED, LEFT_CTRL_PRESSED, PeekConsoleInputW, RIGHT_ALT_PRESSED, RIGHT_CTRL_PRESSED,
    ReadConsoleInputW, SHIFT_PRESSED,
};
use windows_sys::Win32::System::Threading::WaitForSingleObject;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MAPVK_VK_TO_CHAR, MapVirtualKeyW};

/// Whether the console is one of those.
pub static HERE: AtomicBool = AtomicBool::new(false);

/// What has been found to read, until it is.
enum Next {
    Nothing,
    /// One of ours.
    Ours(Event),
    /// One that `crossterm` has.
    Theirs,
}

static NEXT: Mutex<Next> = Mutex::new(Next::Nothing);

/// Whether there is an event to read, waiting up to `wait` for one.
pub fn poll(wait: Duration) -> io::Result<bool> {
    let mut next = NEXT.lock().unwrap_or_else(PoisonError::into_inner);
    let console = console()?;
    let begun = Instant::now();
    loop {
        if !matches!(*next, Next::Nothing) {
            return Ok(true);
        }
        if let Some(event) = take(console)? {
            *next = Next::Ours(event);
        } else if event::poll(Duration::ZERO)? {
            *next = Next::Theirs;
        } else if pending(console)? == 0 {
            // It reads one thing at a time, and most are nothing to anybody: a
            // key let go of, a window that is in front again. Now there is no
            // more of it.
            let left = wait.saturating_sub(begun.elapsed());
            if left.is_zero() {
                return Ok(false);
            }
            let left = left.as_millis().clamp(1, 1 << 30) as u32;
            // SAFETY: the handle stays open, and it takes any time.
            unsafe { WaitForSingleObject(console, left) };
        }
    }
}

/// The next event.
pub fn read() -> io::Result<Event> {
    while !poll(Duration::from_secs(3600))? {}
    let mut next = NEXT.lock().unwrap_or_else(PoisonError::into_inner);
    match std::mem::replace(&mut *next, Next::Nothing) {
        Next::Ours(event) => Ok(event),
        _ => event::read(),
    }
}

/// The console's input, whatever standard input is.
///
/// Not opened as a file is: Rust makes a full path of any name first, and Windows
/// 7 then looks for this one in the folder tiny was started in.
fn console() -> io::Result<HANDLE> {
    static CONSOLE: OnceLock<OwnedHandle> = OnceLock::new();
    if CONSOLE.get().is_none() {
        // SAFETY: the name ends in a zero, and what comes back is nobody else's.
        let opened = unsafe {
            let handle = CreateFileW(
                windows_sys::w!("CONIN$"),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                0,
                null_mut(),
            );
            if handle == INVALID_HANDLE_VALUE {
                return Err(io::Error::last_os_error());
            }
            OwnedHandle::from_raw_handle(handle)
        };
        let _ = CONSOLE.set(opened);
    }
    Ok(CONSOLE.get().expect("set above").as_raw_handle())
}

/// How many things wait to be read.
fn pending(console: HANDLE) -> io::Result<u32> {
    let mut n = 0;
    // SAFETY: the handle is open, and there is room for the number.
    match unsafe { GetNumberOfConsoleInputEvents(console, &mut n) } {
        0 => Err(io::Error::last_os_error()),
        _ => Ok(n),
    }
}

/// The next thing that waits, if it is Ctrl with another key.
fn take(console: HANDLE) -> io::Result<Option<Event>> {
    // SAFETY: the handle is open, and there is room for the one that is asked
    // for. What kind of event it is says which part of it is there.
    unsafe {
        let mut record: INPUT_RECORD = zeroed();
        let mut n = 0;
        if PeekConsoleInputW(console, &mut record, 1, &mut n) == 0 {
            return Err(io::Error::last_os_error());
        }
        if n == 0 || u32::from(record.EventType) != KEY_EVENT {
            return Ok(None);
        }
        let Some(key) = with_ctrl(&record.Event.KeyEvent, |key| {
            char::from_u32(MapVirtualKeyW(key.into(), MAPVK_VK_TO_CHAR) & 0xffff)
        }) else {
            return Ok(None);
        };
        ReadConsoleInputW(console, &mut record, 1, &mut n);
        Ok(Some(Event::Key(key)))
    }
}

/// Ctrl with a key, if that is what `record` says was pressed. `typed` is what
/// the key has on it, for one that is not a letter.
fn with_ctrl(record: &KEY_EVENT_RECORD, typed: impl Fn(u16) -> Option<char>) -> Option<KeyEvent> {
    let held = |keys: u32| record.dwControlKeyState & keys != 0;
    // SAFETY: both of its meanings are numbers.
    let character = unsafe { record.uChar.UnicodeChar };
    if record.bKeyDown == 0
        || !held(LEFT_CTRL_PRESSED | RIGHT_CTRL_PRESSED)
        // It types something after all, as Ctrl+Alt does on many keyboards.
        || character >= u16::from(b' ')
    {
        return None;
    }
    // Windows has the same number for a letter as everyone else. Of the rest only
    // the digits and the marks, as every other key has a name, and is known by it.
    let key = match record.wVirtualKeyCode {
        letter @ 0x41..=0x5a => char::from(letter as u8),
        other @ (0x30..=0x39 | 0xba..=0xc0 | 0xdb..=0xdf | 0xe2) => {
            typed(other).filter(|c| !c.is_control())?
        }
        _ => return None,
    };
    let shift = held(SHIFT_PRESSED);
    let key = if shift != held(CAPSLOCK_ON) {
        key.to_ascii_uppercase()
    } else {
        key.to_ascii_lowercase()
    };
    let mut modifiers = KeyModifiers::CONTROL;
    modifiers.set(KeyModifiers::SHIFT, shift);
    modifiers.set(
        KeyModifiers::ALT,
        held(LEFT_ALT_PRESSED | RIGHT_ALT_PRESSED),
    );
    Some(KeyEvent::new(KeyCode::Char(key), modifiers))
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Console::KEY_EVENT_RECORD_0;

    #[test]
    fn ctrl_with_a_key_is_known_by_the_key() {
        let said = |key: u16, character: u16, held: u32, down: bool| {
            let record = KEY_EVENT_RECORD {
                bKeyDown: down.into(),
                wRepeatCount: 1,
                wVirtualKeyCode: key,
                wVirtualScanCode: 0,
                uChar: KEY_EVENT_RECORD_0 {
                    UnicodeChar: character,
                },
                dwControlKeyState: held,
            };
            with_ctrl(&record, |key| (key == 0xbf).then_some('/'))
        };
        let ctrl = LEFT_CTRL_PRESSED;
        let key = |c, m| Some(KeyEvent::new(KeyCode::Char(c), m));
        let control = KeyModifiers::CONTROL;
        assert_eq!(said(0x53, 0x13, ctrl, true), key('s', control));
        assert_eq!(
            said(0x51, 0x11, RIGHT_CTRL_PRESSED, true),
            key('q', control)
        );
        let shifted = control | KeyModifiers::SHIFT;
        assert_eq!(
            said(0x5a, 0x1a, ctrl | SHIFT_PRESSED, true),
            key('Z', shifted)
        );
        assert_eq!(said(0xbf, 0, ctrl, true), key('/', control));
        // Let go of, without Ctrl, one with a name of its own, and Ctrl+Alt+Q on
        // a German keyboard.
        assert_eq!(said(0x53, 0x13, ctrl, false), None);
        assert_eq!(said(0x53, u16::from(b's'), 0, true), None);
        assert_eq!(said(0x0d, 0x0a, ctrl, true), None);
        assert_eq!(said(0x11, 0, ctrl, true), None);
        assert_eq!(
            said(0x51, u16::from(b'@'), ctrl | RIGHT_ALT_PRESSED, true),
            None
        );
    }
}
