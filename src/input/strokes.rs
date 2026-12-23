//! The text in what Windows says was typed.
//!
//! Windows says of every key that it went down and that it came up, and which
//! character it types. `crossterm` makes a key of each, and that is right for a key
//! by itself or with Shift. Not for what is typed in any other way:
//!
//! - **With AltGr**, as half of Europe types a brace and all of Poland an ą. To
//!   Windows that is Ctrl and Alt, so it came out as a chord, which is no text.
//! - **By its number**, as Alt and 0233 is é. Alt types it by coming up, and nobody
//!   listens to a key that comes up.
//! - **An emoji** is two halves. Each goes down and comes up, and the same half twice
//!   is nothing.
//! - **A paste** is all of its text typed at once, see [`pasted`](super::pasted).
//!
//! So text is made here. What is not text is left to `crossterm`.

use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};

/// The numbers Windows has for a few of the keys.
const TAB: u16 = 0x09;
const ENTER: u16 = 0x0d;
const SHIFT: u16 = 0x10;
const CTRL: u16 = 0x11;
const ALT: u16 = 0x12;
/// The digits beside the arrows.
const PAD: std::ops::RangeInclusive<u16> = 0x60..=0x69;

/// A key that went down, or came up.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Stroke {
    /// Which one, by the number Windows has for it. None for what no key types.
    pub key: u16,
    pub down: bool,
    /// How many times. One that is held is told of once for as often as it repeated.
    pub times: u16,
    /// What it types, in UTF-16: a character, half of one, or 0 for nothing.
    pub types: u16,
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

/// What a stroke is to somebody who is after text.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Part {
    /// This key, and with it a character or half of one.
    Text(KeyCode),
    Half(u16),
    /// A key that comes up, or that is held for the sake of another.
    Nothing,
    /// Anything else a key can be.
    Other,
}

impl Stroke {
    pub(super) fn part(&self) -> Part {
        match (self.key, self.down) {
            (ALT, false) if self.types >= u16::from(b' ') => self.character(),
            (_, false) | (SHIFT | CTRL | ALT, true) => Part::Nothing,
            // The number of a character.
            (key, true) if PAD.contains(&key) && self.alt && !self.ctrl => Part::Nothing,
            (key, true) => match u8::try_from(self.types) {
                // Windows' own console pastes a line that ends the way it does
                // everywhere else as Ctrl and Enter.
                Ok(b'\r' | b'\n') if matches!(key, 0 | ENTER) && !self.alt => {
                    Part::Text(KeyCode::Enter)
                }
                Ok(b'\t') if matches!(key, 0 | TAB) && !(self.shift || self.ctrl || self.alt) => {
                    Part::Text(KeyCode::Tab)
                }
                Ok(..b' ' | 0x7f..0xa0) => Part::Other,
                // One of the two is for a chord, and both are AltGr.
                _ if self.ctrl != self.alt => Part::Other,
                _ => self.character(),
            },
        }
    }

    fn character(&self) -> Part {
        match char::from_u32(self.types.into()) {
            Some(c) => Part::Text(KeyCode::Char(c)),
            None => Part::Half(self.types),
        }
    }

    /// The key, as it is anywhere else.
    fn press(&self, code: KeyCode) -> Event {
        let mut held = KeyModifiers::NONE;
        held.set(KeyModifiers::SHIFT, self.shift);
        held.set(
            KeyModifiers::CONTROL,
            self.ctrl && !matches!(code, KeyCode::Char(_)),
        );
        Event::Key(KeyEvent::new(code, held))
    }
}

/// Make keys of the text that `strokes` begin with, and say how many of them that
/// was. `half` is the first half of a character whose other half has not come yet.
pub(super) fn text(
    strokes: impl IntoIterator<Item = Stroke>,
    half: &mut Option<u16>,
    mut say: impl FnMut(Event),
) -> usize {
    let mut taken = 0;
    for stroke in strokes {
        match stroke.part() {
            Part::Other => break,
            Part::Nothing => {}
            Part::Text(code) => {
                *half = None;
                for _ in 0..stroke.times.max(1) {
                    say(stroke.press(code));
                }
            }
            Part::Half(second) => {
                let both = half.replace(second).map(|first| [first, second]);
                let whole = both.and_then(|both| String::from_utf16(&both).ok());
                if let Some(c) = whole.and_then(|whole| whole.chars().next()) {
                    *half = None;
                    say(stroke.press(KeyCode::Char(c)));
                }
            }
        }
        taken += 1;
    }
    taken
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A key that goes down and comes up, with what it types.
    fn key(number: u16, types: char) -> Vec<Stroke> {
        let mut units = [0; 2];
        types
            .encode_utf16(&mut units)
            .iter()
            .flat_map(|&types| {
                let down = Stroke {
                    key: number,
                    down: true,
                    times: 1,
                    types,
                    ..Stroke::default()
                };
                [
                    down,
                    Stroke {
                        down: false,
                        ..down
                    },
                ]
            })
            .collect()
    }

    /// What is typed by `strokes`, and how many of them that takes.
    fn typed(strokes: &[Stroke]) -> (Vec<KeyEvent>, usize) {
        let mut keys = Vec::new();
        let taken = text(strokes.iter().copied(), &mut None, |event| match event {
            Event::Key(key) => keys.push(key),
            other => panic!("{other:?}"),
        });
        (keys, taken)
    }

    fn plain(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn character(c: char) -> KeyEvent {
        plain(KeyCode::Char(c))
    }

    #[test]
    fn a_character_with_altgr_is_text_and_a_chord_is_not() {
        let with = |ctrl, alt, types: char| {
            let held = |stroke| Stroke {
                ctrl,
                alt,
                ..stroke
            };
            let mut strokes: Vec<Stroke> = key(0x51, types).into_iter().map(held).collect();
            // The two that are held go down before it and come up after it.
            for held in [ALT, CTRL] {
                let [down, up] = key(held, '\0')[..] else {
                    panic!("two strokes")
                };
                strokes.insert(0, down);
                strokes.push(up);
            }
            typed(&strokes)
        };
        assert_eq!(with(true, true, '@'), (vec![character('@')], 6));
        assert_eq!(with(false, false, 'q'), (vec![character('q')], 6));
        // Ctrl+Q types a code nobody sees, Ctrl+Space and Alt+Q what is on the key,
        // and Ctrl+Alt+Q nothing where there is no AltGr.
        assert_eq!(with(true, false, '\x11'), (vec![], 2));
        assert_eq!(with(true, false, ' '), (vec![], 2));
        assert_eq!(with(false, true, 'q'), (vec![], 2));
        assert_eq!(with(true, true, '\0'), (vec![], 2));
    }

    #[test]
    fn a_character_can_be_typed_by_its_number() {
        let alt = |strokes: Vec<Stroke>| -> Vec<Stroke> {
            let held = |stroke| Stroke {
                alt: true,
                ..stroke
            };
            strokes.into_iter().map(held).collect()
        };
        let mut strokes = alt(key(ALT, '\0'));
        let mut up = strokes.pop().unwrap();
        for digit in [0, 2, 3, 3] {
            strokes.extend(alt(key(0x60 + digit, '\0')));
        }
        up.types = 0xe9;
        strokes.push(up);
        assert_eq!(typed(&strokes), (vec![character('\u{e9}')], 10));
        // Alt pressed and let go of is nothing, and so is a letter let go of.
        assert_eq!(typed(&key(ALT, '\0')), (vec![], 2));
        assert_eq!(typed(&key(0x41, 'a')[1..]), (vec![], 1));
    }

    #[test]
    fn the_two_halves_of_an_emoji_are_one_character() {
        let face = key(0xe7, '\u{1f600}');
        assert_eq!(face.len(), 4, "each half goes down and comes up");
        assert_eq!(typed(&face), (vec![character('\u{1f600}')], 4));
        // Told of in two parts, and by one who does not say that a key came up.
        let mut half = None;
        let mut said = Vec::new();
        for stroke in face.iter().copied().filter(|stroke| stroke.down) {
            assert_eq!(text([stroke], &mut half, |event| said.push(event)), 1);
        }
        assert_eq!(said, [Event::Key(character('\u{1f600}'))]);
        assert_eq!(half, None);
        // Half of one is nothing, and does not spoil what comes after it.
        let mut torn = face[..2].to_vec();
        torn.extend(key(0x41, 'a'));
        torn.extend(face);
        let both = vec![character('a'), character('\u{1f600}')];
        assert_eq!(typed(&torn), (both, 8));
    }

    #[test]
    fn text_goes_as_far_as_the_next_key_that_is_none() {
        let mut strokes = Vec::new();
        for (number, types) in [
            (0x48, 'H'),
            (ENTER, '\r'),
            (TAB, '\t'),
            (0, '\u{65e5}'),
            // As a terminal says it that knows the character and no key.
            (0, '\r'),
        ] {
            strokes.extend(key(number, types));
        }
        let keys = vec![
            character('H'),
            plain(KeyCode::Enter),
            plain(KeyCode::Tab),
            character('\u{65e5}'),
            plain(KeyCode::Enter),
        ];
        assert_eq!(typed(&strokes), (keys.clone(), 10));
        for (number, types) in [
            (0x08, '\x08'),
            (0x1b, '\x1b'),
            (0x26, '\0'),
            (0x70, '\0'),
            (0, '\x1b'),
            (0, '\u{85}'),
        ] {
            let mut strokes = strokes.clone();
            strokes.extend(key(number, types));
            strokes.extend(key(0x41, 'a'));
            assert_eq!(typed(&strokes), (keys.clone(), 10), "{number:#x}");
        }
    }

    #[test]
    fn a_key_says_what_is_held_with_it_and_how_often_it_went_down() {
        let one = |number, types, change: fn(&mut Stroke)| {
            let mut stroke = key(number, types)[0];
            change(&mut stroke);
            typed(&[stroke])
        };
        let with = |code, held| (vec![KeyEvent::new(code, held)], 1);
        let (shift, control) = (KeyModifiers::SHIFT, KeyModifiers::CONTROL);
        assert_eq!(
            one(0x41, 'A', |s| s.shift = true),
            with(KeyCode::Char('A'), shift)
        );
        assert_eq!(
            one(ENTER, '\r', |s| s.shift = true),
            with(KeyCode::Enter, shift)
        );
        assert_eq!(
            one(ENTER, '\n', |s| s.ctrl = true),
            with(KeyCode::Enter, control)
        );
        assert_eq!(
            one(0x41, 'a', |s| s.times = 3),
            (vec![character('a'); 3], 1)
        );
        // Two that have a name with it, and Alt with Enter.
        assert_eq!(one(TAB, '\t', |s| s.shift = true), (vec![], 0));
        assert_eq!(one(TAB, '\t', |s| s.ctrl = true), (vec![], 0));
        assert_eq!(one(ENTER, '\r', |s| s.alt = true), (vec![], 0));
    }
}
