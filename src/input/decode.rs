//! How terminals spell keys, clicks and answers.
//!
//! A letter is itself, in UTF-8 or, from a terminal older than that, in one
//! byte. Everything else is spelled: an Esc, and then `[A` for the up arrow,
//! `[<0;12;5M` for a click. Each terminal has its own ways of doing it, handed
//! down since the seventies, and [`decode`] knows the ones still met: xterm's,
//! which most follow, rxvt's, the VT220's, Sun's, those of the consoles of
//! Linux and the BSDs, and kitty's for what the others cannot say.
//!
//! They hardly ever contradict each other, so it takes no knowing which one it
//! is, and a terminal that says it is something else is read all the same. The
//! exceptions are three consoles, see [`Console`].
//!
//! Nothing here waits or reads. It is given what has come so far, and says what
//! the beginning of it is, or that the rest is still to come.

use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};

use crate::config::{Console, Host, Rgb, Shades};

pub(super) const ESC: u8 = 0x1b;

/// What Konsole says its dark gray is, whatever it is. It looks in a table of its
/// own, and not at the colors it draws with, so that is no answer.
const KONSOLES: Rgb = Rgb(0x68, 0x68, 0x68);

/// What a terminal puts round a paste, when it is asked to.
pub(super) const PASTE: &[u8] = b"\x1b[200~";
pub(super) const PASTED: &[u8] = b"\x1b[201~";

/// What some bytes said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Said {
    Event(Event),
    /// Where the cursor is, its column and its row counted from 0: the answer
    /// to a question.
    Cursor(u16, u16),
    /// One of its colors, or more: the answer to another.
    Shades(Shades),
    /// It is GNU screen, and whether that passes on what it is asked about them.
    Screen {
        passes_on: bool,
    },
    /// What kind of terminal it is, or that all is well with it, which nobody wants
    /// to know. It is asked last, so everything before it has been answered or never
    /// will be.
    Kind,
    /// The terminal has other colors than it had.
    Repainted,
    /// Something whole that is nothing to tiny: a key it has no name for, or an
    /// answer to a question somebody else asked.
    Nothing,
}

/// What `bytes` begin with, and how many of them say it. `None` when they are
/// only the beginning of something.
pub(super) fn decode(bytes: &[u8], host: &Host) -> Option<(Said, usize)> {
    let one = |code, held| Some((key(code, held), 1));
    match *bytes.first()? {
        ESC => escape(bytes, host),
        b'\r' => one(KeyCode::Enter, KeyModifiers::NONE),
        b'\t' => one(KeyCode::Tab, KeyModifiers::NONE),
        // Backspace is `^H` on these two, which it can be anywhere, see
        // `config::keyspec`, and this is the key above the arrows.
        0x7f if matches!(host.console, Some(Console::Syscons | Console::Sun)) => {
            one(KeyCode::Delete, KeyModifiers::NONE)
        }
        0x7f => one(KeyCode::Backspace, KeyModifiers::NONE),
        // Ctrl and a letter is the letter's place in the alphabet, and the few
        // codes left over are Ctrl and what is on the same key as a digit.
        0 => one(KeyCode::Char(' '), KeyModifiers::CONTROL),
        n @ 1..=26 => one(
            KeyCode::Char(char::from(b'a' - 1 + n)),
            KeyModifiers::CONTROL,
        ),
        n @ 28..=31 => one(
            KeyCode::Char(char::from(b'4' - 28 + n)),
            KeyModifiers::CONTROL,
        ),
        _ => character(bytes, host),
    }
}

/// What `bytes` are, when [`decode`] is waiting for the rest of them and it has
/// not come: an Esc alone is the key. Never asked about nothing.
pub(super) fn unfinished(bytes: &[u8], host: &Host) -> (Said, usize) {
    match *bytes {
        // Pressed twice, or before something that did come.
        [ESC] | [ESC, ESC, ..] => (key(KeyCode::Esc, KeyModifiers::NONE), 1),
        // Alt and the key, after all.
        [ESC, next @ (b'[' | b'O' | b']')] => (with_alt(typed(char::from(next))), 2),
        [ESC, b'[' | b'O' | b']', ..] => (Said::Nothing, bytes.len()),
        [ESC, next, ..] => (with_alt(alone(next, host)), 2),
        [first, ..] => (alone(first, host), 1),
        [] => (Said::Nothing, 0),
    }
}

/// The text of a paste, from what came between its marks. Most terminals end a line
/// in it with what the Enter key says, and some with what is at the end of one in a
/// file, which here all are.
pub(super) fn text(bytes: &[u8], host: &Host) -> String {
    let text = match std::str::from_utf8(bytes) {
        Ok(text) => text.into(),
        Err(_) if host.utf8 => String::from_utf8_lossy(bytes),
        Err(_) => bytes.iter().map(|&b| char::from(b)).collect(),
    };
    text.replace("\r\n", "\n").replace('\r', "\n")
}

fn key(code: KeyCode, held: KeyModifiers) -> Said {
    Said::Event(Event::Key(KeyEvent::new(code, held)))
}

/// `said` with Alt held, if it is a key.
fn with_alt(mut said: Said) -> Said {
    if let Said::Event(Event::Key(key)) = &mut said {
        key.modifiers |= KeyModifiers::ALT;
    }
    said
}

/// A character, typed. A capital is said to have Shift with it, as it has on
/// every other system.
fn typed(c: char) -> Said {
    let held = if c.is_uppercase() {
        KeyModifiers::SHIFT
    } else {
        KeyModifiers::NONE
    };
    key(KeyCode::Char(c), held)
}

/// A byte that is no character in UTF-8: a letter in Latin-1, if that is what
/// the terminal writes. The codes between its two halves are for terminals.
fn alone(byte: u8, host: &Host) -> Said {
    let c = char::from(byte);
    if host.utf8 || c.is_control() {
        Said::Nothing
    } else {
        typed(c)
    }
}

/// The character `bytes` begin with. A terminal that does not write UTF-8 is
/// only thought not to, so what is whole in it is read as that everywhere: no
/// two letters anybody writes one after the other look like one.
fn character(bytes: &[u8], host: &Host) -> Option<(Said, usize)> {
    let len = match bytes[0] {
        ..0x80 => 1,
        0xc2..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf4 => 4,
        _ => 0,
    };
    let here = &bytes[..len.min(bytes.len())];
    if here.len() == len
        && let Some(c) = std::str::from_utf8(here)
            .ok()
            .and_then(|s| s.chars().next())
    {
        return Some((typed(c), len));
    }
    let more_to_come = here.len() < len && here[1..].iter().all(|b| b & 0xc0 == 0x80);
    // Only the byte itself is passed over, if it is nothing: the key after it
    // is a key.
    (!more_to_come).then(|| (alone(bytes[0], host), 1))
}

/// An Esc, and what it begins.
fn escape(bytes: &[u8], host: &Host) -> Option<(Said, usize)> {
    match *bytes.get(1)? {
        b'[' => sequence(bytes, host),
        b'O' => short_sequence(bytes),
        b']' => string(bytes),
        // Shift+Tab, on Linux's console. Alt+Tab anywhere that has one.
        b'\t' if host.console == Some(Console::Linux) => {
            Some((key(KeyCode::BackTab, KeyModifiers::SHIFT), 2))
        }
        // Alt and an arrow, from rxvt and some others: an Esc before all of it.
        // Before anything that is not a key, it was the Esc key, and two of
        // them before a letter are not one and Alt.
        ESC => match bytes.get(2)? {
            b'[' | b'O' => {
                let (said, len) = escape(&bytes[1..], host)?;
                if matches!(said, Said::Event(Event::Key(_))) {
                    Some((with_alt(said), len + 1))
                } else {
                    Some((key(KeyCode::Esc, KeyModifiers::NONE), 1))
                }
            }
            _ => Some((key(KeyCode::Esc, KeyModifiers::NONE), 2)),
        },
        // Alt and any other key is an Esc and the key.
        _ => decode(&bytes[1..], host).map(|(said, len)| (with_alt(said), len + 1)),
    }
}

/// `Esc O` and a letter: the arrows and the first function keys as a VT100 had
/// them, and its keypad.
fn short_sequence(bytes: &[u8]) -> Option<(Said, usize)> {
    let none = KeyModifiers::NONE;
    let said = match *bytes.get(2)? {
        // With something held, as a digit before the letter. Before anything
        // else it is no key, and what comes after it may be.
        n @ b'1'..=b'9' => {
            return Some(match letter(*bytes.get(3)?, held(u32::from(n - b'0'))) {
                Said::Nothing => (Said::Nothing, 3),
                said => (said, 4),
            });
        }
        // rxvt's, with Ctrl.
        c @ b'a'..=b'd' => letter(c.to_ascii_uppercase(), KeyModifiers::CONTROL),
        b'M' => key(KeyCode::Enter, none),
        // Going on from the VT100's four, as PuTTY does when told to.
        c @ b'T'..=b'[' => key(KeyCode::F(c - b'P' + 1), none),
        c @ b'j'..=b'y' => key(
            KeyCode::Char(char::from(b"*+,-./0123456789"[usize::from(c - b'j')])),
            none,
        ),
        c => letter(c, none),
    };
    Some((said, 3))
}

/// `Esc ]`, the number of what it is about, and what there is to say about it,
/// up to a BEL or `Esc \`. Only a terminal says so much, and only when it has
/// been asked.
fn string(bytes: &[u8]) -> Option<(Said, usize)> {
    if !bytes.get(2)?.is_ascii_digit() {
        return Some((with_alt(typed(']')), 2));
    }
    // Something else that does not belong there cuts it short, and counts.
    let end = 2 + bytes[2..].iter().position(|b| *b < b' ' || *b == 0x9c)?;
    let len = match bytes[end] {
        0x07 | 0x9c => end + 1,
        ESC if *bytes.get(end + 1)? == b'\\' => end + 2,
        _ => return Some((Said::Nothing, end)),
    };
    let said = std::str::from_utf8(&bytes[2..end]).unwrap_or("");
    let about = |number: &str| Rgb::said(said.strip_prefix(number)?);
    let shades = Shades {
        background: about("11;"),
        dark_gray: about("4;8;").filter(|gray| *gray != KONSOLES),
        ..Shades::default()
    };
    let said = match shades == Shades::default() {
        true => Said::Nothing,
        false => Said::Shades(shades),
    };
    Some((said, len))
}

/// `Esc [`, some numbers, and the letter that says what they are about.
fn sequence(bytes: &[u8], host: &Host) -> Option<(Said, usize)> {
    let next = *bytes.get(2)?;
    if host.console == Some(Console::Syscons)
        && let Some(said) = syscons(next)
    {
        return Some((said, 3));
    }
    match next {
        // The first five function keys, on Linux's console.
        b'[' => {
            let said = match *bytes.get(3)? {
                c @ b'A'..=b'E' => key(KeyCode::F(c - b'A' + 1), KeyModifiers::NONE),
                _ => Said::Nothing,
            };
            return Some((said, 4));
        }
        // The mouse as it was first said: the button, the column and the row,
        // each a byte that is 32 more than it.
        b'M' => {
            let [button, x, y] = *bytes.get(3..6)? else {
                return None;
            };
            let [button, x, y] = [button, x, y].map(|b| u32::from(b.saturating_sub(32)));
            return Some((mouse(button, x, y, false), 6));
        }
        _ => {}
    }
    let private = matches!(next, b'<'..=b'?');
    let ends = |b: &u8| !(b' '..=b'?').contains(b) || (*b == b'$' && !private);
    let last = 2 + bytes[2..].iter().position(ends)?;
    let about = bytes[last];
    if !(b'@'..=b'~').contains(&about) && about != b'$' {
        // Cut short by something else, which still counts.
        return Some((Said::Nothing, last));
    }
    let between = std::str::from_utf8(&bytes[2..last]).unwrap_or("");
    Some((numbers(between, about), last + 1))
}

/// What `about` says of the numbers before it.
fn numbers(between: &str, about: u8) -> Said {
    if let Some(click) = between.strip_prefix('<') {
        let mut n = click.split(';').map(str::parse::<u32>);
        return match (n.next(), n.next(), n.next(), about) {
            (Some(Ok(button)), Some(Ok(x)), Some(Ok(y)), b'M' | b'm') => {
                mouse(button, x, y, about == b'm')
            }
            _ => Said::Nothing,
        };
    }
    // An answer, and nearly always to something tiny did not ask.
    if let Some(answer) = between.strip_prefix('?') {
        return match about {
            b'c' => Said::Kind,
            b'n' if answer.starts_with("997;") => Said::Repainted,
            _ => Said::Nothing,
        };
    }
    // What kind it is, said more exactly. 83 is the S of GNU screen, and what comes
    // after it the version, 4.7 as 40700.
    if about == b'c'
        && let Some(more) = between.strip_prefix(">83;")
    {
        let version = more.split(';').next().and_then(|n| n.parse::<u32>().ok());
        return Said::Screen {
            passes_on: version.is_none_or(|n| n >= 40700),
        };
    }
    if between.starts_with(['>', '=']) {
        return Said::Nothing;
    }
    // Each number may have others after it, a colon before each.
    let mut parts = between
        .split(';')
        .map(|part| part.split(':').map(str::parse::<u32>).map(Result::ok));
    let mut part = || -> (Option<u32>, Option<u32>) {
        let mut n = parts.next().into_iter().flatten();
        (n.next().flatten(), n.next().flatten())
    };
    let ((first, shifted), (second, kind), (third, _)) = (part(), part(), part());
    let all = held(second.unwrap_or(1));
    let said = match about {
        b'~' | b'$' | b'^' | b'@' => {
            // rxvt says what is held with the letter, not a number.
            let all = match about {
                b'$' => KeyModifiers::SHIFT,
                b'^' => KeyModifiers::CONTROL,
                b'@' => KeyModifiers::CONTROL | KeyModifiers::SHIFT,
                _ => all,
            };
            match (first, third) {
                // Any key at all, with something held: xterm's way to say it.
                (Some(27), Some(code)) => character_key(code, None, all),
                (Some(n), _) => numbered(n, all),
                _ => Said::Nothing,
            }
        }
        // Any key at all: kitty's way, and others'.
        b'u' => first.map_or(Said::Nothing, |code| character_key(code, shifted, all)),
        // rxvt's arrows, with Shift.
        b'a'..=b'd' if between.is_empty() => {
            letter(about.to_ascii_uppercase(), KeyModifiers::SHIFT)
        }
        b'Z' => key(KeyCode::BackTab, all | KeyModifiers::SHIFT),
        b'z' => first.map_or(Said::Nothing, suns),
        b'n' if between == "0" => Said::Kind,
        b'I' if between.is_empty() => Said::Event(Event::FocusGained),
        b'O' if between.is_empty() => Said::Event(Event::FocusLost),
        b'R' => match (first, second) {
            (Some(row), Some(column)) => Said::Cursor(from_one(column), from_one(row)),
            _ => Said::Nothing,
        },
        // The mouse as rxvt said it first.
        b'M' => match (first, second, third) {
            (Some(button @ 32..), Some(x), Some(y)) => mouse(button - 32, x, y, false),
            _ => Said::Nothing,
        },
        // What is held may be the only number there is.
        _ if second.is_none() => letter(about, held(first.unwrap_or(1))),
        _ => letter(about, all),
    };
    match (said, kind) {
        // A key coming up again, from a terminal that says so.
        (Said::Event(Event::Key(mut key)), Some(3)) => {
            key.kind = KeyEventKind::Release;
            Said::Event(Event::Key(key))
        }
        (Said::Event(Event::Key(mut key)), Some(2)) => {
            key.kind = KeyEventKind::Repeat;
            Said::Event(Event::Key(key))
        }
        (said, _) => said,
    }
}

/// What is held down with a key: one more than the sum of them.
fn held(n: u32) -> KeyModifiers {
    let n = n.saturating_sub(1);
    [
        (1, KeyModifiers::SHIFT),
        (2, KeyModifiers::ALT),
        (4, KeyModifiers::CONTROL),
        (8, KeyModifiers::SUPER),
        (16, KeyModifiers::HYPER),
        (32, KeyModifiers::META),
    ]
    .into_iter()
    .filter(|(bit, _)| n & bit != 0)
    .fold(KeyModifiers::NONE, |all, (_, one)| all | one)
}

/// A key that has a letter of its own.
fn letter(c: u8, held: KeyModifiers) -> Said {
    let code = match c {
        b'A' => KeyCode::Up,
        b'B' => KeyCode::Down,
        b'C' => KeyCode::Right,
        b'D' => KeyCode::Left,
        b'F' => KeyCode::End,
        b'H' => KeyCode::Home,
        b'P'..=b'S' => KeyCode::F(c - b'P' + 1),
        _ => return Said::Nothing,
    };
    key(code, held)
}

/// A key that has a number: the VT220's, with gaps where its keyboard had them.
fn numbered(n: u32, held: KeyModifiers) -> Said {
    let code = match n {
        1 | 7 => KeyCode::Home,
        2 => KeyCode::Insert,
        3 => KeyCode::Delete,
        4 | 8 => KeyCode::End,
        5 => KeyCode::PageUp,
        6 => KeyCode::PageDown,
        11..=15 => KeyCode::F(n as u8 - 10),
        17..=21 => KeyCode::F(n as u8 - 11),
        23..=26 => KeyCode::F(n as u8 - 12),
        28..=29 => KeyCode::F(n as u8 - 15),
        31..=34 => KeyCode::F(n as u8 - 17),
        _ => return Said::Nothing,
    };
    key(code, held)
}

/// A key that has one of Sun's numbers, as the keypad has too.
fn suns(n: u32) -> Said {
    let code = match n {
        212 => KeyCode::Char('/'),
        213 => KeyCode::Char('*'),
        214 => KeyCode::Home,
        215 => KeyCode::Up,
        216 => KeyCode::PageUp,
        217 => KeyCode::Left,
        219 => KeyCode::Right,
        220 => KeyCode::End,
        221 => KeyCode::Down,
        222 => KeyCode::PageDown,
        224..=235 => KeyCode::F((n - 224) as u8 + 1),
        247 => KeyCode::Insert,
        249 => KeyCode::Delete,
        250 => KeyCode::Enter,
        253 => KeyCode::Char('+'),
        254 => KeyCode::Char('-'),
        _ => return Said::Nothing,
    };
    key(code, KeyModifiers::NONE)
}

/// A key on DragonFly's console, whose keys past the arrows have a letter each
/// as well: the twelve function keys, and then the same with Shift and with
/// Ctrl. Elsewhere some of them are a click, or the window being left.
fn syscons(c: u8) -> Option<Said> {
    let (code, held) = match c {
        b'G' => (KeyCode::PageDown, KeyModifiers::NONE),
        b'I' => (KeyCode::PageUp, KeyModifiers::NONE),
        b'L' => (KeyCode::Insert, KeyModifiers::NONE),
        b'M'..=b'X' => (KeyCode::F(c - b'M' + 1), KeyModifiers::NONE),
        // Z would be Shift+F2, and is Shift+Tab.
        b'Y' => (KeyCode::F(1), KeyModifiers::SHIFT),
        b'a'..=b'j' => (KeyCode::F(c - b'a' + 3), KeyModifiers::SHIFT),
        b'k'..=b'v' => (KeyCode::F(c - b'k' + 1), KeyModifiers::CONTROL),
        _ => return None,
    };
    Some(key(code, held))
}

/// A key said by the number of its character, and `shifted`, what it is with
/// Shift, from a terminal that knows the keyboard.
fn character_key(code: u32, shifted: Option<u32>, held: KeyModifiers) -> Said {
    // kitty has numbers of its own for what is no character, and for the
    // keypad, whose keys are the same here as the others.
    let code = match code {
        57376..=57398 => return key(KeyCode::F((code - 57376) as u8 + 13), held),
        57399..=57416 => u32::from(b"0123456789./*-+\r=,"[code as usize - 57399]),
        57417..=57426 => {
            let code = [
                KeyCode::Left,
                KeyCode::Right,
                KeyCode::Up,
                KeyCode::Down,
                KeyCode::PageUp,
                KeyCode::PageDown,
                KeyCode::Home,
                KeyCode::End,
                KeyCode::Insert,
                KeyCode::Delete,
            ][code as usize - 57417];
            return key(code, held);
        }
        _ => code,
    };
    if held.contains(KeyModifiers::SHIFT)
        && let Some(c) = shifted.and_then(char::from_u32)
    {
        return key(KeyCode::Char(c), held - KeyModifiers::SHIFT);
    }
    let code = match char::from_u32(code) {
        Some('\x1b') => KeyCode::Esc,
        Some('\r') => KeyCode::Enter,
        Some('\t') if held.contains(KeyModifiers::SHIFT) => KeyCode::BackTab,
        Some('\t') => KeyCode::Tab,
        Some('\x7f') => KeyCode::Backspace,
        // The rest of kitty's: Caps Lock, the volume, a Shift by itself.
        None | Some('\u{e000}'..='\u{f8ff}') => return Said::Nothing,
        Some(c) => KeyCode::Char(c),
    };
    key(code, held)
}

/// A click, a drag or a turn of the wheel, at a column and a row counted from
/// 1. `up` is a button let go, from a terminal that says which.
fn mouse(button: u32, x: u32, y: u32, up: bool) -> Said {
    let which = [MouseButton::Left, MouseButton::Middle, MouseButton::Right];
    let moving = button & 32 != 0;
    let kind = match (button & 0xc3, moving) {
        (n @ 0..=2, true) => MouseEventKind::Drag(which[n as usize]),
        (n @ 0..=2, false) if up => MouseEventKind::Up(which[n as usize]),
        (n @ 0..=2, false) => MouseEventKind::Down(which[n as usize]),
        // Which one, the older ways do not say.
        (3, false) => MouseEventKind::Up(MouseButton::Left),
        (3 | 64 | 65, true) => MouseEventKind::Moved,
        (64, false) => MouseEventKind::ScrollUp,
        (65, false) => MouseEventKind::ScrollDown,
        (66, false) => MouseEventKind::ScrollLeft,
        (67, false) => MouseEventKind::ScrollRight,
        _ => return Said::Nothing,
    };
    let modifiers = [
        (4, KeyModifiers::SHIFT),
        (8, KeyModifiers::ALT),
        (16, KeyModifiers::CONTROL),
    ]
    .into_iter()
    .filter(|(bit, _)| button & bit != 0)
    .fold(KeyModifiers::NONE, |all, (_, one)| all | one);
    Said::Event(Event::Mouse(MouseEvent {
        kind,
        column: from_one(x),
        row: from_one(y),
        modifiers,
    }))
}

/// A place counted from 1, counted from 0.
fn from_one(n: u32) -> u16 {
    u16::try_from(n.saturating_sub(1)).unwrap_or(u16::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: KeyModifiers = KeyModifiers::NONE;
    const SHIFT: KeyModifiers = KeyModifiers::SHIFT;
    const ALT: KeyModifiers = KeyModifiers::ALT;
    const CTRL: KeyModifiers = KeyModifiers::CONTROL;

    fn on(console: Console) -> Host {
        Host {
            console: Some(console),
            ..Host::default()
        }
    }

    /// A terminal that writes a byte for a letter.
    fn bytes() -> Host {
        Host {
            utf8: false,
            ..on(Console::Wscons)
        }
    }

    /// All that `bytes` say, with nothing more to come.
    fn read(bytes: &[u8], host: &Host) -> Vec<Said> {
        let mut at = 0;
        let mut out = Vec::new();
        while at < bytes.len() {
            let rest = &bytes[at..];
            let (said, len) = decode(rest, host).unwrap_or_else(|| unfinished(rest, host));
            assert!(len > 0 && len <= rest.len(), "{rest:?}");
            out.push(said);
            at += len;
        }
        out
    }

    /// The same key again and again, however it is spelled: whole, with
    /// something after it, and never before the last byte of it is there.
    fn assert_spells(host: &Host, spellings: &[&str], code: KeyCode, held: KeyModifiers) {
        for spelling in spellings {
            let bytes = spelling.as_bytes();
            let said = Some((key(code, held), bytes.len()));
            assert_eq!(decode(bytes, host), said, "{spelling:?}");
            let more = [bytes, b"x"].concat();
            assert_eq!(decode(&more, host), said, "{spelling:?} and a key");
            for n in 1..bytes.len() {
                assert_eq!(decode(&bytes[..n], host), None, "{n} of {spelling:?}");
            }
        }
    }

    #[test]
    fn a_key_is_the_same_key_however_it_is_spelled() {
        // The way xterm does it, with an application asking and without, and
        // then Linux's console, rxvt, and the VT220 and those after it.
        for (spellings, code) in [
            (&["\x1b[A", "\x1bOA"][..], KeyCode::Up),
            (&["\x1b[B", "\x1bOB"], KeyCode::Down),
            (&["\x1b[C", "\x1bOC"], KeyCode::Right),
            (&["\x1b[D", "\x1bOD"], KeyCode::Left),
            (&["\x1b[H", "\x1bOH", "\x1b[1~", "\x1b[7~"], KeyCode::Home),
            (&["\x1b[F", "\x1bOF", "\x1b[4~", "\x1b[8~"], KeyCode::End),
            (&["\x1b[2~"], KeyCode::Insert),
            (&["\x1b[3~"], KeyCode::Delete),
            (&["\x1b[5~"], KeyCode::PageUp),
            (&["\x1b[6~"], KeyCode::PageDown),
            (&["\x1bOP", "\x1b[11~", "\x1b[[A"], KeyCode::F(1)),
            (&["\x1bOS", "\x1b[14~", "\x1b[[D"], KeyCode::F(4)),
            (&["\x1b[15~", "\x1b[[E", "\x1bOT"], KeyCode::F(5)),
            (&["\x1b[17~", "\x1bOU"], KeyCode::F(6)),
            (&["\x1b[21~", "\x1bOY"], KeyCode::F(10)),
            (&["\x1b[24~", "\x1bO["], KeyCode::F(12)),
            (&["\x1b[25~", "\x1b[57376u"], KeyCode::F(13)),
            // The keypad, on its own or as the numbers on it.
            (&["\x1bOM", "\x1b[13u", "\x1b[57414u"], KeyCode::Enter),
            (&["\x1bOp", "\x1b[48u", "\x1b[57399u"], KeyCode::Char('0')),
            (&["\x1bOk", "\x1b[57413u"], KeyCode::Char('+')),
            (&["\x1b[57419u"], KeyCode::Up),
            (&["\x1b[27u", "\x1b[27;1;27~"], KeyCode::Esc),
            (&["\x1b[127u"], KeyCode::Backspace),
            (&["\x1b[233u"], KeyCode::Char('\u{e9}')),
        ] {
            assert_spells(&Host::default(), spellings, code, NONE);
        }
    }

    #[test]
    fn an_answer_is_heard_whole_and_never_typed() {
        let white = Said::Shades(Shades {
            background: Some(Rgb(255, 255, 255)),
            ..Shades::default()
        });
        let gray = Said::Shades(Shades {
            dark_gray: Some(Rgb(102, 102, 102)),
            ..Shades::default()
        });
        let [screen, apples] = [true, false].map(|passes_on| Said::Screen { passes_on });
        for (bytes, said) in [
            // GNU screen, the one every Mac has, and tmux.
            (&b"\x1b[>83;40900;0c"[..], &screen),
            (b"\x1b[>83;50001;0c", &screen),
            (b"\x1b[>83;40003;0c", &apples),
            (b"\x1b[>84;0;0c", &Said::Nothing),
            // As it was asked, and as everything is ended by the book.
            (b"\x1b]11;rgb:ffff/ffff/ffff\x07", &white),
            (b"\x1b]11;rgb:ffff/ffff/ffff\x1b\\", &white),
            (b"\x1b]11;rgb:ffff/ffff/ffff\x9c", &white),
            (b"\x1b]11;#ffffff\x07", &white),
            (b"\x1b]4;8;rgb:6666/6666/6666\x07", &gray),
            // Konsole's, which it says of any.
            (b"\x1b]4;8;rgb:6868/6868/6868\x07", &Said::Nothing),
            // About something else, or in no way anybody knows.
            (b"\x1b]10;rgb:0000/0000/0000\x07", &Said::Nothing),
            (b"\x1b]11;white\x07", &Said::Nothing),
            (b"\x1b]4;0;rgb:0000/0000/0000\x1b\\", &Said::Nothing),
            (b"\x1b[?62;22c", &Said::Kind),
            (b"\x1b[?6c", &Said::Kind),
            (b"\x1b[0n", &Said::Kind),
            (b"\x1b[?997;2n", &Said::Repainted),
            (b"\x1b[?15;1n", &Said::Nothing),
            (b"\x1b[>41;354;0c", &Said::Nothing),
        ] {
            let host = Host::default();
            let shown = String::from_utf8_lossy(bytes);
            assert_eq!(
                decode(bytes, &host),
                Some((said.clone(), bytes.len())),
                "{shown:?}"
            );
            for n in 1..bytes.len() {
                assert_eq!(decode(&bytes[..n], &host), None, "{n} of {shown:?}");
            }
            // And the key after it is a key.
            let then = [bytes, b"x"].concat();
            let x = key(KeyCode::Char('x'), NONE);
            assert_eq!(read(&then, &host), [said.clone(), x], "{shown:?}");
        }
        // One without an end is given up on, with what came of it, and what
        // cuts one short is still what it is.
        let host = Host::default();
        assert_eq!(read(b"\x1b]11;rgb:ff", &host), [Said::Nothing]);
        let up = key(KeyCode::Up, NONE);
        assert_eq!(read(b"\x1b]11;rgb:ff\x1b[A", &host), [Said::Nothing, up]);
    }

    #[test]
    fn alt_and_a_bracket_is_a_key_and_no_answer() {
        let host = Host::default();
        let bracket = key(KeyCode::Char(']'), ALT);
        let a = key(KeyCode::Char('a'), NONE);
        assert_eq!(read(b"\x1b]a", &host), [bracket.clone(), a]);
        assert_eq!(read(b"\x1b]", &host), [bracket]);
    }

    #[test]
    fn what_is_held_down_is_told_however_it_is_said() {
        for (spellings, code, held) in [
            (
                &["\x1b[1;2A", "\x1b[a", "\x1bO2A", "\x1b[2A"][..],
                KeyCode::Up,
                SHIFT,
            ),
            (
                &["\x1b[1;5C", "\x1bOc", "\x1bO5C", "\x1b[5C"],
                KeyCode::Right,
                CTRL,
            ),
            // An Esc before it is Alt, as xterm is often told to do it.
            (
                &["\x1b[1;3D", "\x1b\x1b[D", "\x1b\x1bOD"],
                KeyCode::Left,
                ALT,
            ),
            (&["\x1b[1;4B"], KeyCode::Down, SHIFT | ALT),
            (&["\x1b[3;5~", "\x1b[3^"], KeyCode::Delete, CTRL),
            (&["\x1b[3;2~", "\x1b[3$"], KeyCode::Delete, SHIFT),
            (&["\x1b[5;6~", "\x1b[5@"], KeyCode::PageUp, SHIFT | CTRL),
            (&["\x1b[15;5~", "\x1b[15^"], KeyCode::F(5), CTRL),
            (
                &["\x1b[Z", "\x1b[1;2Z", "\x1b[9;2u"],
                KeyCode::BackTab,
                SHIFT,
            ),
            (
                &["\x13", "\x1b[115;5u", "\x1b[27;5;115~"],
                KeyCode::Char('s'),
                CTRL,
            ),
            (&["\0"], KeyCode::Char(' '), CTRL),
            (&["\x1c"], KeyCode::Char('4'), CTRL),
            (&["\x1b[13;5u", "\x1b[27;5;13~"], KeyCode::Enter, CTRL),
            (&["\x1bn", "\x1b[110;3u"], KeyCode::Char('n'), ALT),
            (&["\x1b\x7f"], KeyCode::Backspace, ALT),
            (&["\x1b\r"], KeyCode::Enter, ALT),
            (&["\x1bN"], KeyCode::Char('N'), SHIFT | ALT),
            // The keyboard knows what Shift makes of it, and has done it.
            (&["\x1b[49:33;2u"], KeyCode::Char('!'), NONE),
        ] {
            assert_spells(&Host::default(), spellings, code, held);
        }
        // Caps Lock and Num Lock are said in the same number, and are nothing.
        assert_spells(
            &Host::default(),
            &["\x1b[1;65A", "\x1b[1;129A"],
            KeyCode::Up,
            NONE,
        );
        // Let go, or held down so long that it comes again.
        for (bytes, kind) in [
            ("\x1b[97;1:3u", KeyEventKind::Release),
            ("\x1b[97;1:2u", KeyEventKind::Repeat),
            ("\x1b[97;1:1u", KeyEventKind::Press),
        ] {
            let said = read(bytes.as_bytes(), &Host::default());
            let key = KeyEvent::new_with_kind(KeyCode::Char('a'), NONE, kind);
            assert_eq!(said, [Said::Event(Event::Key(key))], "{bytes:?}");
        }
    }

    #[test]
    fn three_consoles_mean_something_else_by_some_of_them() {
        // DragonFly's, as its kernel has them, where elsewhere the first is a
        // click and the third the window being left.
        let dragonfly = on(Console::Syscons);
        for (n, c) in ('M'..='X').enumerate() {
            let spelling = format!("\x1b[{c}");
            assert_spells(&dragonfly, &[&spelling], KeyCode::F(n as u8 + 1), NONE);
        }
        for (spelling, code, held) in [
            ("\x1b[A", KeyCode::Up, NONE),
            ("\x1b[D", KeyCode::Left, NONE),
            ("\x1b[H", KeyCode::Home, NONE),
            ("\x1b[F", KeyCode::End, NONE),
            ("\x1b[I", KeyCode::PageUp, NONE),
            ("\x1b[G", KeyCode::PageDown, NONE),
            ("\x1b[L", KeyCode::Insert, NONE),
            ("\x7f", KeyCode::Delete, NONE),
            ("\x1b[Z", KeyCode::BackTab, SHIFT),
            ("\x1b[Y", KeyCode::F(1), SHIFT),
            ("\x1b[c", KeyCode::F(5), SHIFT),
            ("\x1b[o", KeyCode::F(5), CTRL),
            ("\x1bn", KeyCode::Char('n'), ALT),
        ] {
            assert_spells(&dragonfly, &[spelling], code, held);
        }
        // illumos', as Sun numbered them. Nobody else has, so they are read
        // anywhere, all but Delete.
        for host in [on(Console::Sun), Host::default()] {
            for (spelling, code) in [
                ("\x1b[214z", KeyCode::Home),
                ("\x1b[220z", KeyCode::End),
                ("\x1b[216z", KeyCode::PageUp),
                ("\x1b[222z", KeyCode::PageDown),
                ("\x1b[247z", KeyCode::Insert),
                ("\x1b[249z", KeyCode::Delete),
                ("\x1b[250z", KeyCode::Enter),
                ("\x1b[253z", KeyCode::Char('+')),
                ("\x1b[224z", KeyCode::F(1)),
                ("\x1b[228z", KeyCode::F(5)),
                ("\x1b[235z", KeyCode::F(12)),
            ] {
                assert_spells(&host, &[spelling], code, NONE);
            }
        }
        assert_spells(&on(Console::Sun), &["\x7f"], KeyCode::Delete, NONE);
        assert_spells(&Host::default(), &["\x7f"], KeyCode::Backspace, NONE);
        // And Linux's, with the one key.
        assert_spells(&on(Console::Linux), &["\x1b\t"], KeyCode::BackTab, SHIFT);
        assert_spells(&Host::default(), &["\x1b\t"], KeyCode::Tab, ALT);
    }

    #[test]
    fn a_letter_is_a_letter_in_utf8_or_in_a_byte() {
        let typed = |c: char| [typed(c)];
        for c in ['a', '\u{e9}', '\u{65e5}', '\u{1f98e}'] {
            let mut buffer = [0; 4];
            let utf8 = c.encode_utf8(&mut buffer).as_bytes();
            // Whole, so it is what it looks like, whatever was made of the
            // terminal.
            for host in [Host::default(), bytes()] {
                assert_eq!(read(utf8, &host), typed(c));
                for n in 1..utf8.len() {
                    assert_eq!(decode(&utf8[..n], &host), None, "{n} of {c}");
                }
            }
        }
        assert_eq!(
            read(b"N", &Host::default()),
            [key(KeyCode::Char('N'), SHIFT)]
        );
        // A console with a keyboard of another alphabet, and the key after it.
        assert_eq!(read(b"\xe9", &bytes()), typed('\u{e9}'));
        assert_eq!(
            read(b"caf\xe9s", &bytes()),
            "caf\u{e9}s".chars().map(self::typed).collect::<Vec<_>>()
        );
        assert_eq!(
            read(b"\x1b\xe9", &bytes()),
            [key(KeyCode::Char('\u{e9}'), ALT)]
        );
        // Nothing in UTF-8, and no reason to lose the key after it.
        assert_eq!(
            read(b"\xe9s\xff\xc3(", &Host::default()),
            [
                Said::Nothing,
                self::typed('s'),
                Said::Nothing,
                Said::Nothing,
                self::typed('(')
            ]
        );
        assert_eq!(text(b"caf\xe9", &bytes()), "caf\u{e9}");
        assert_eq!(text("caf\u{e9}".as_bytes(), &bytes()), "caf\u{e9}");
        assert_eq!(text(b"caf\xe9", &Host::default()), "caf\u{fffd}");
    }

    #[test]
    fn a_click_is_where_it_was_however_it_is_said() {
        let host = Host::default();
        let at = |kind, column, row, modifiers| {
            Said::Event(Event::Mouse(MouseEvent {
                kind,
                column,
                row,
                modifiers,
            }))
        };
        let left = MouseButton::Left;
        for (spellings, said) in [
            (
                &["\x1b[<0;12;5M", "\x1b[32;12;5M", "\x1b[M ,%"][..],
                at(MouseEventKind::Down(left), 11, 4, NONE),
            ),
            (
                &["\x1b[<2;12;5m"],
                at(MouseEventKind::Up(MouseButton::Right), 11, 4, NONE),
            ),
            (
                &["\x1b[35;12;5M", "\x1b[M#,%"],
                at(MouseEventKind::Up(left), 11, 4, NONE),
            ),
            (
                &["\x1b[<32;300;200M", "\x1b[64;300;200M"],
                at(MouseEventKind::Drag(left), 299, 199, NONE),
            ),
            (
                &["\x1b[<65;1;1M", "\x1b[97;1;1M", "\x1b[Ma!!"],
                at(MouseEventKind::ScrollDown, 0, 0, NONE),
            ),
            (
                &["\x1b[<84;1;1M"],
                at(MouseEventKind::ScrollUp, 0, 0, SHIFT | CTRL),
            ),
            (&["\x1b[<35;3;2M"], at(MouseEventKind::Moved, 2, 1, NONE)),
        ] {
            for spelling in spellings {
                let bytes = spelling.as_bytes();
                assert_eq!(read(bytes, &host), vec![said.clone()], "{spelling:?}");
                for n in 1..bytes.len() {
                    assert_eq!(decode(&bytes[..n], &host), None, "{n} of {spelling:?}");
                }
            }
        }
    }

    #[test]
    fn what_is_no_key_is_passed_over_whole() {
        let host = Host::default();
        // What a terminal is and can do, asked by whoever had it before, and
        // keys that are none of tiny's.
        for nothing in [
            "\x1b[>41;380;0c",
            "\x1b[?1u",
            "\x1b[?2026;2$y",
            "\x1b[99~",
            "\x1b[57358u",
            "\x1b[57441;2u",
            "\x1b[E",
        ] {
            let bytes = [nothing.as_bytes(), b"x"].concat();
            assert_eq!(
                read(&bytes, &host),
                [Said::Nothing, typed('x')],
                "{nothing:?}"
            );
        }
        assert_eq!(read(b"\x1b[12;40R", &host), [Said::Cursor(39, 11)]);
        assert_eq!(read(b"\x1b[I", &host), [Said::Event(Event::FocusGained)]);
        // Cut short by the next one, which is all there.
        let up = key(KeyCode::Up, NONE);
        assert_eq!(read(b"\x1b[1;\x1b[A", &host), [Said::Nothing, up.clone()]);
        // The Esc key, and then something that came after it.
        let esc = key(KeyCode::Esc, NONE);
        assert_eq!(read(b"\x1b", &host), vec![esc.clone()]);
        assert_eq!(read(b"\x1b\x1b", &host), [esc.clone(), esc.clone()]);
        assert_eq!(read(b"\x1b\x1bx", &host), [esc.clone(), typed('x')]);
        let click = read(b"\x1b[<0;1;1M", &host).remove(0);
        assert_eq!(read(b"\x1b\x1b[<0;1;1M", &host), [esc, click]);
        // And what could have been the beginning of a key, and was one.
        assert_eq!(read(b"\x1b[", &host), [key(KeyCode::Char('['), ALT)]);
        assert_eq!(
            read(b"\x1bO", &host),
            [key(KeyCode::Char('O'), ALT | SHIFT)]
        );
        assert_eq!(read(b"\x1b[1;5", &host), [Said::Nothing]);
    }

    #[test]
    fn nothing_a_terminal_could_send_is_too_much() {
        // Mostly the bytes that begin something or end it, at random.
        let some = b"\x1b\x1b\x1b[[O<M;;:019~uRmAz$\xc3\xe9\x9b\xff\0 a";
        let mut seed = 2026_u64;
        for host in [
            Host::default(),
            bytes(),
            on(Console::Syscons),
            on(Console::Sun),
        ] {
            for _ in 0..20_000 {
                let bytes: Vec<u8> = (0..12)
                    .map(|_| {
                        seed = seed
                            .wrapping_mul(6364136223846793005)
                            .wrapping_add(1442695040888963407);
                        some[(seed >> 33) as usize % some.len()]
                    })
                    .collect();
                // That it ends, and goes past none of them, `read` sees to.
                read(&bytes, &host);
            }
        }
    }
}
