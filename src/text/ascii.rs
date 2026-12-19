//! Text for a terminal that reads bytes rather than UTF-8.
//!
//! To such a terminal `é` is two characters and `日` is three, none of them the
//! right one, and everything after them on the line is pushed along. So what
//! is past ASCII is said in ASCII, one character for one: the letter without
//! its accent, the plain quote for the curly one, and a question mark for what
//! has no likeness. The file itself is untouched; this is only its picture.
//!
//! # Lines
//!
//! Before Unicode had box lines the VT100 did, in a second set of characters a
//! program could switch to: while it is on, `q` draws `─` and `x` draws `│`.
//! Nearly every terminal since has it, the BSD consoles among them, and it
//! needs no UTF-8. [`line()`] gives the letter, and `crate::screen` does the
//! switching.

/// The letter that draws `c` in the VT100's line drawing set. Only what every
/// terminal with the set was found to draw: FreeBSD's console has no diamond.
pub fn line(c: char) -> Option<char> {
    Some(match c {
        '─' => 'q',
        '│' => 'x',
        '┌' => 'l',
        '┐' => 'k',
        '└' => 'm',
        '┘' => 'j',
        '├' => 't',
        '┤' => 'u',
        '┬' => 'w',
        '┴' => 'v',
        '┼' => 'n',
        '▒' => 'a',
        '°' => 'f',
        '±' => 'g',
        '\u{b7}' => '~',
        _ => return None,
    })
}

/// The VT100's line for `c`, which may be a heavier, double, rounded or dashed
/// one it does not have. `None` for what is not a line.
fn lighter(c: char) -> Option<char> {
    Some(match c {
        '━' | '═' | '┄' | '┅' | '┈' | '┉' | '╌' | '╍' => '─',
        '┃' | '║' | '┆' | '┇' | '┊' | '┋' | '╎' | '╏' => '│',
        '┏' | '╔' | '╭' => '┌',
        '┓' | '╗' | '╮' => '┐',
        '┗' | '╚' | '╰' => '└',
        '┛' | '╝' | '╯' => '┘',
        '┣' | '╠' => '├',
        '┫' | '╣' => '┤',
        '┳' | '╦' => '┬',
        '┻' | '╩' => '┴',
        '╋' | '╬' => '┼',
        '█' | '▓' | '░' => '▒',
        _ => return line(c).map(|_| c),
    })
}

/// `symbol`, what one cell of the screen holds, as a terminal that reads bytes
/// can draw it: one of the VT100's lines if it has those (`lines`), and
/// otherwise ASCII. `None` when it can be drawn as it is.
pub fn in_bytes(symbol: &str, lines: bool) -> Option<char> {
    let mut chars = symbol.chars();
    let first = chars.next()?;
    if first.is_ascii() && chars.next().is_none() {
        return None;
    }
    // Whatever comes after the first is an accent on it, or the rest of an
    // emoji.
    Some(match lighter(first).filter(|_| lines) {
        Some(line) => line,
        None => stand_in(first),
    })
}

/// The letters from `À` to `ſ`, without their accents: the whole of Unicode's
/// Latin-1 Supplement and Latin Extended-A from the first letter on, in order.
const LATIN: &[u8; 192] = b"AAAAAAACEEEEIIIIDNOOOOOxOUUUUYPs\
aaaaaaaceeeeiiiidnooooo/ouuuuypy\
AaAaAaCcCcCcCcDdDdEeEeEeEeEeGgGgGgGgHhHhIiIiIiIiIiIiJjKkk\
LlLlLlLlLlNnNnNnnNnOoOoOoOoRrRrRrSsSsSsSsTtTtTt\
UuUuUuUuUuUuWwYyYZzZzZzs";

/// The ASCII character that stands for `c`: always one, so a line stays as
/// long as it was.
fn stand_in(c: char) -> char {
    match c {
        '\0'..='\x7f' => c,
        '\u{c0}'..='\u{17f}' => char::from(LATIN[c as usize - 0xc0]),
        // Spaces of every width.
        '\u{a0}' | '\u{2000}'..='\u{200b}' | '\u{202f}' | '\u{205f}' | '\u{3000}' => ' ',
        '‘' | '’' | '‚' | '‛' | '′' | '´' => '\'',
        '“' | '”' | '„' | '‟' | '″' | '«' | '»' | '¨' => '"',
        '‹' | '←' | '⇐' | '◀' | '◂' | '◄' | '≤' => '<',
        '›' | '→' | '⇒' | '▶' | '▸' | '►' | '≥' | '↳' => '>',
        '↑' | '⇑' | '▲' | '▴' | '▔' => '^',
        '↓' | '⇓' | '▼' | '▾' | '✓' | '✔' => 'v',
        '‐' | '‑' | '‒' | '–' | '\u{2014}' | '―' | '−' | '¬' | '¯' => '-',
        '…' => '.',
        '•' | '‣' | '◦' | '\u{b7}' | '∙' | '▪' | '■' | '●' | '◆' | '★' | '☆' => {
            '*'
        }
        '○' | '°' | 'º' => 'o',
        '✗' | '✘' => 'x',
        '▁' | '▂' | '▃' => '_',
        '≈' | '∼' => '~',
        '±' => '+',
        '¡' => '!',
        '¢' | '©' => 'c',
        '£' => 'L',
        '¥' => 'Y',
        '€' => 'E',
        '§' => 'S',
        '¶' => 'P',
        '®' => 'r',
        '™' => 't',
        'µ' | 'μ' => 'u',
        'ª' => 'a',
        '¹' => '1',
        '²' => '2',
        '³' => '3',
        '¦' => '|',
        '¸' => ',',
        // Box lines, for a terminal with none at all, and blocks.
        '─' | '━' | '┄' | '┅' | '┈' | '┉' | '╌' | '╍' => '-',
        '═' => '=',
        '│' | '┃' | '║' | '┆' | '┇' | '┊' | '┋' | '╎' | '╏' | '▌' | '▐' => {
            '|'
        }
        '\u{2500}'..='\u{257f}' => '+',
        '\u{2580}'..='\u{259f}' => '#',
        _ => '?',
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(text: &str, lines: bool) -> String {
        text.chars()
            .map(|c| in_bytes(&c.to_string(), lines).unwrap_or(c))
            .collect()
    }

    #[test]
    fn letters_lose_their_accents_and_nothing_else() {
        assert_eq!(
            said("Café, naïve, Ærø, Łódź, Žižek, señor, ß, Øre", false),
            "Cafe, naive, Aro, Lodz, Zizek, senor, s, Ore"
        );
        // The table, at both its ends and where its halves meet.
        assert_eq!(said("ÀßàÿĀāŸŹſ", false), "AsayAaYZs");
    }

    #[test]
    fn punctuation_is_the_plain_kind() {
        assert_eq!(
            said("“it’s” 5–6 \u{2014} 3×4 … a → b • c", false),
            "\"it's\" 5-6 - 3x4 . a > b * c"
        );
    }

    #[test]
    fn what_has_no_likeness_is_a_question_mark_and_one_of_them() {
        assert_eq!(said("日本 ж", false), "?? ?");
        // A flag, a letter with its accent apart: one cell, one character.
        assert_eq!(in_bytes("\u{1f1fa}\u{1f1f8}", false), Some('?'));
        assert_eq!(in_bytes("e\u{301}", false), Some('e'));
    }

    #[test]
    fn ascii_is_left_as_it_is() {
        for c in ' '..='~' {
            assert_eq!(in_bytes(&c.to_string(), true), None, "{c:?}");
        }
    }

    #[test]
    fn box_lines_are_the_vt100s_where_it_has_them_and_ascii_where_not() {
        assert_eq!(said("┌─┬─┐│├┼┤└┴┘", true), "┌─┬─┐│├┼┤└┴┘");
        assert_eq!(
            said("┏━┳━┓┃╔═╗╭╮█", true),
            "┌─┬─┐│┌─┐┌┐▒",
            "the nearest it has"
        );
        assert_eq!(said("┌─┬─┐│├┼┤└┴┘═█", false), "+-+-+|++++++=#");
        // Every one this leaves as a line has a letter that draws it.
        for c in said("┏━┳━┓┃╔═╗╭╮█░°±\u{b7}┣┫┻╋┛┗", true).chars()
        {
            assert!(line(c).is_some(), "{c:?}");
        }
    }

    #[test]
    fn whatever_it_is_one_column_comes_out() {
        for c in ('\u{80}'..='\u{33ff}').chain('\u{1f300}'..='\u{1faff}') {
            let stands = in_bytes(&c.to_string(), false).expect("past ASCII");
            assert!((' '..='~').contains(&stands), "{c:?} as {stands:?}");
        }
    }
}
