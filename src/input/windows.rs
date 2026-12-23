//! Windows, where the system itself says what was typed, and `crossterm` reads it.
//!
//! Of three things it makes nothing good. So what waits to be read is looked at here
//! first.
//!
//! # Text
//!
//! What types something in another way than a key by itself, or with Shift, was lost,
//! see [`strokes`](super::strokes). And a paste comes as so many keys, see the
//! module above this one.
//!
//! # Ctrl with another key, before Windows 10
//!
//! What Windows says of a key is which one it is and what it types, and with
//! Ctrl it types nothing, or a character nobody sees. `crossterm` then asks for
//! what the key would have typed without, and Windows 8 has no answer for a
//! program in a console. So there the key was lost: Ctrl+S did not save, and
//! Ctrl+Q did not quit. The key is enough to go by.
//!
//! # What the terminal says
//!
//! Windows Terminal says what its colors are when it is asked, since its version
//! 1.22, and it comes in as though somebody had typed it. But every key there is
//! has a number, and these have none, which is how they are told from what
//! somebody did type. An older one says nothing to that, and neither does
//! Windows' own console, whose colors are to be had without asking, see
//! `screen::cells`. The question after it they all answer, within milliseconds.

use std::collections::VecDeque;
use std::io::{self, Write};
use std::mem::zeroed;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyModifiers};
use windows_sys::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::Console::{
    CAPSLOCK_ON, FOCUS_EVENT, INPUT_RECORD, KEY_EVENT, KEY_EVENT_RECORD, LEFT_ALT_PRESSED,
    LEFT_CTRL_PRESSED, MENU_EVENT, PeekConsoleInputW, RIGHT_ALT_PRESSED, RIGHT_CTRL_PRESSED,
    ReadConsoleInputW, SHIFT_PRESSED,
};
use windows_sys::Win32::System::Threading::WaitForSingleObject;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MAPVK_VK_TO_CHAR, MapVirtualKeyW};

use super::decode::{ESC, Said, decode};
use super::strokes::{Part, Stroke, text};
use super::{LAST, SOON, all_of, pasted, spelled};
use crate::config::{Console, Host, Question, Shades};

/// How much of what waits is looked at together. A key is two of these, and it is
/// more than a few of them only in a paste.
const TOGETHER: usize = 512;

/// What came of looking at the next thing that waits.
enum Look {
    /// Nothing does.
    Nothing,
    /// It is not for here.
    Theirs,
    /// It has been taken in: a key, or something that is nothing by itself.
    Taken,
}

struct Reader {
    /// Whether the console is from before Windows 10.
    older: bool,
    /// When the terminal was asked something, while it may still have something
    /// to say.
    asked: Option<Instant>,
    /// What it has said its colors are, until somebody hears of it.
    shades: Option<Shades>,
    /// What has been taken in and not been asked for yet.
    events: VecDeque<Event>,
    /// Half of a character, while the other half has not come.
    half: Option<u16>,
    /// Whether `crossterm` has an event.
    theirs: bool,
    /// When there was last nothing to read.
    quiet: Option<Instant>,
}

static READER: Mutex<Reader> = Mutex::new(Reader {
    older: false,
    asked: None,
    shades: None,
    events: VecDeque::new(),
    half: None,
    theirs: false,
    quiet: None,
});

fn reader() -> MutexGuard<'static, Reader> {
    READER.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether there is an event to read, waiting up to `wait` for one. Not that
/// long when the terminal says what its colors are, see [`shades`].
pub fn poll(wait: Duration) -> io::Result<bool> {
    reader().poll(wait)
}

/// The next event, however long it takes to come. Whether what is typed now goes
/// `into_text` is for [`pasted`].
pub fn read(into_text: bool) -> io::Result<Event> {
    reader().read(into_text)
}

/// Whether something has been typed that nobody has read.
pub fn waiting() -> bool {
    poll(Duration::ZERO).unwrap_or(false)
}

/// Where the cursor is, its column and its row counted from 0.
pub fn cursor() -> Option<(u16, u16)> {
    crossterm::cursor::position().ok()
}

/// Ask the terminal what its colors are, see [`shades`].
pub fn ask_shades(question: Question) {
    let mut out = io::stdout();
    let question = spelled(question);
    let asked = out.write_all(question.as_bytes());
    if asked.and_then(|()| out.flush()).is_ok() {
        reader().asked = Some(Instant::now());
    }
}

/// What it has said of them since the last time somebody wanted to know, if it
/// has.
pub fn shades() -> Option<Shades> {
    reader().shades.take()
}

/// Wait for the end of what the terminal was asked, for as long as that can still
/// be under way. What is typed meanwhile is lost.
pub fn hear_out() {
    let mut r = reader();
    while let Some(asked) = r.asked {
        let left = (asked + LAST).saturating_duration_since(Instant::now());
        if left.is_zero() || r.poll(left).is_err() {
            return;
        }
        r.shades = None;
        r.events.clear();
        if std::mem::take(&mut r.theirs) {
            let _ = event::read();
        }
    }
}

/// Nothing is spelled here, but not every key is known by the same means.
pub fn read_as(host: Host) {
    reader().older = host.console == Some(Console::OldWindows);
}

impl Reader {
    fn poll(&mut self, wait: Duration) -> io::Result<bool> {
        let console = console()?;
        let begun = Instant::now();
        loop {
            if !self.events.is_empty() || self.theirs {
                return Ok(true);
            }
            if self.shades.is_some() {
                return Ok(false);
            }
            match self.look(console)? {
                Look::Taken => {}
                // It may read one thing, and find that it is nothing to anybody: a
                // window that is in front again.
                Look::Theirs => self.theirs = event::poll(Duration::ZERO)?,
                // `crossterm` is not asked. By then the terminal may have begun to
                // answer, and it would take the beginning for the Esc key.
                Look::Nothing => {
                    let left = wait.saturating_sub(begun.elapsed());
                    if !left.is_zero() {
                        wait_for_more(console, left);
                    }
                    self.quiet = Some(Instant::now());
                    if left.is_zero() {
                        return Ok(false);
                    }
                }
            }
        }
    }

    /// See the function by the same name.
    fn read(&mut self, into_text: bool) -> io::Result<Event> {
        loop {
            let over = self.quiet.map_or(Duration::MAX, |quiet| quiet.elapsed());
            if pasted(&self.events, over, into_text) {
                return all_of(self, |r| &mut r.events, Self::poll);
            }
            if let Some(event) = self.events.pop_front() {
                return Ok(event);
            }
            if std::mem::take(&mut self.theirs) {
                return event::read();
            }
            self.poll(Duration::from_secs(60))?;
        }
    }

    /// Look at the next thing that waits, and take it in if it is one of ours. Text
    /// is taken in as far as it goes.
    fn look(&mut self, console: HANDLE) -> io::Result<Look> {
        let waiting = waiting_in(console, TOGETHER)?;
        let Some(first) = waiting.first() else {
            return Ok(Look::Nothing);
        };
        let Some(key) = pressed(first) else {
            return Ok(Look::Theirs);
        };
        if self.asked.is_some() && said(&key) == Some(char::from(ESC)) {
            self.hear(console)?;
            return Ok(Look::Taken);
        }
        if stroke(&key).part() != Part::Other {
            let strokes = waiting.iter().map_while(|record| {
                match u32::from(record.EventType) {
                    // The window comes to the front, or its menu is opened.
                    FOCUS_EVENT | MENU_EVENT => Some(Stroke::default()),
                    _ => pressed(record).map(|key| stroke(&key)),
                }
            });
            let events = &mut self.events;
            let taken = text(strokes, &mut self.half, |event| events.push_back(event));
            take(console, taken)?;
            return Ok(Look::Taken);
        }
        let on_it = |key: u16| {
            // SAFETY: it takes any number, and answers with one.
            char::from_u32(unsafe { MapVirtualKeyW(key.into(), MAPVK_VK_TO_CHAR) } & 0xffff)
        };
        Ok(match with_ctrl(&key, on_it) {
            Some(key) if self.older => {
                take(console, 1)?;
                self.events.push_back(Event::Key(key));
                Look::Taken
            }
            _ => Look::Theirs,
        })
    }

    /// Take in one thing that the terminal says, the beginning of which waits.
    /// All of it is there at once, so what stops half way is not waited for.
    fn hear(&mut self, console: HANDLE) -> io::Result<()> {
        let mut bytes = Vec::new();
        loop {
            let mut record = waiting_in(console, 1)?;
            if record.is_empty() {
                wait_for_more(console, SOON);
                record = waiting_in(console, 1)?;
            }
            let Some(key) = record.first().and_then(pressed) else {
                return Ok(());
            };
            let Some(c) = said(&key) else {
                return Ok(());
            };
            take(console, 1)?;
            // Some let go of each as well.
            if key.bKeyDown != 0 {
                bytes.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
                match decode(&bytes, &Host::default()) {
                    None => {}
                    Some((Said::Shades(said), _)) => {
                        self.shades = Some(said.or(self.shades.unwrap_or_default()));
                        return Ok(());
                    }
                    Some((Said::Kind, _)) => {
                        self.asked = None;
                        return Ok(());
                    }
                    Some(_) => return Ok(()),
                }
            }
        }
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

/// Sleep until there is something to read, for no longer than `wait`.
fn wait_for_more(console: HANDLE, wait: Duration) {
    let wait = wait.as_millis().clamp(1, 1 << 30) as u32;
    // SAFETY: the handle stays open, and it takes any time.
    unsafe { WaitForSingleObject(console, wait) };
}

/// What waits, as far as the first `most` of it. It goes on waiting.
fn waiting_in(console: HANDLE, most: usize) -> io::Result<Vec<INPUT_RECORD>> {
    // SAFETY: of zeros it is an event of no kind.
    let mut records = vec![unsafe { zeroed::<INPUT_RECORD>() }; most];
    let mut n = 0;
    // SAFETY: the handle is open, and there is room for as many as are asked for.
    if unsafe { PeekConsoleInputW(console, records.as_mut_ptr(), most as u32, &mut n) } == 0 {
        return Err(io::Error::last_os_error());
    }
    records.truncate(n as usize);
    Ok(records)
}

/// The key `record` is about, pressed or let go of, if it is about one.
fn pressed(record: &INPUT_RECORD) -> Option<KEY_EVENT_RECORD> {
    match u32::from(record.EventType) {
        // SAFETY: what kind of event it is says which part of it is there.
        KEY_EVENT => Some(unsafe { record.Event.KeyEvent }),
        _ => None,
    }
}

/// The same as [`Stroke`] has it.
fn stroke(record: &KEY_EVENT_RECORD) -> Stroke {
    let held = |keys: u32| record.dwControlKeyState & keys != 0;
    Stroke {
        key: record.wVirtualKeyCode,
        down: record.bKeyDown != 0,
        times: record.wRepeatCount,
        // SAFETY: both of its meanings are numbers.
        types: unsafe { record.uChar.UnicodeChar },
        shift: held(SHIFT_PRESSED),
        ctrl: held(LEFT_CTRL_PRESSED | RIGHT_CTRL_PRESSED),
        alt: held(LEFT_ALT_PRESSED | RIGHT_ALT_PRESSED),
    }
}

/// Take the first `n` of what [`waiting_in`] found.
fn take(console: HANDLE, mut n: usize) -> io::Result<()> {
    // SAFETY: as above.
    let mut records = vec![unsafe { zeroed::<INPUT_RECORD>() }; n];
    while n > 0 {
        let mut taken = 0;
        // SAFETY: as above. They are there, so this does not wait.
        if unsafe { ReadConsoleInputW(console, records.as_mut_ptr(), n as u32, &mut taken) } == 0 {
            return Err(io::Error::last_os_error());
        }
        n = n.saturating_sub(taken.max(1) as usize);
    }
    Ok(())
}

/// The character `record` has, if it is not from a key: the terminal says it.
fn said(record: &KEY_EVENT_RECORD) -> Option<char> {
    // SAFETY: both of its meanings are numbers.
    let character = unsafe { record.uChar.UnicodeChar };
    (record.wVirtualKeyCode == 0 && record.wVirtualScanCode == 0)
        .then(|| char::from_u32(character.into()))?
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
