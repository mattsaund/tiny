//! Tabs, as they have to be drawn.
//!
//! A terminal cell holds one character, and `unicode-width` calls a tab zero
//! columns wide, because how wide a tab is depends on where it sits. Left
//! alone it reaches the screen as a cell holding nothing: `a\tb` reads as
//! `ab`, and a Makefile loses the indentation it is made of.
//!
//! So nothing is drawn with a tab still in it. Every path that puts text on
//! screen expands them first, to the next multiple of the tab width, which is
//! what every editor means by a tab stop. The file is never touched: this is
//! a rule about drawing, not an edit.
//!
//! # Two widths, on purpose
//!
//! The editor expands to the `tab_width` setting, because that is the width
//! the person chose and the one their file was written against. Markdown
//! expands to [`MARKDOWN`], because CommonMark fixes a tab at four columns,
//! and a note should not re-flow because a setting changed.
//!
//! # Measured the way the screen draws
//!
//! Width is counted per grapheme cluster, which is what ratatui puts in a
//! cell, not per character. `⚠️` is a sign and a selector that asks for the
//! picture, two columns where the sign alone is one; `👩‍💻` is three
//! characters drawn as one two-column picture. Counted a character at a time,
//! each would put everything after it (a tab stop, the cursor) a cell or two
//! away from where it is drawn.

use std::borrow::Cow;

use ratatui::buffer::CellWidth;
use unicode_segmentation::UnicodeSegmentation;

/// The tab stop CommonMark defines, for anything drawn as markdown.
pub const MARKDOWN: usize = 4;

/// How many columns a tab at `col` reaches across.
///
/// Never zero: a tab always moves at least one column, and a `tab_width` of
/// zero would otherwise expand to nothing and put the bug back.
pub fn stop(col: usize, tab_width: usize) -> usize {
    let w = tab_width.max(1);
    w - (col % w)
}

/// `text` a grapheme cluster at a time.
///
/// Nearly all text is ASCII, where every character is a cluster unless an accent
/// follows it. Seeing that takes a fraction of the work of the rules for the
/// rest, and a line can be a whole file: every key in one of those took as long
/// as a blink.
pub fn clusters(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = text;
    std::iter::from_fn(move || {
        let bytes = rest.as_bytes();
        let first = *bytes.first()?;
        let alone =
            first.is_ascii() && first != b'\r' && bytes.get(1).is_none_or(|next| next.is_ascii());
        let length = if alone {
            1
        } else {
            rest.graphemes(true).next().map_or(rest.len(), str::len)
        };
        let (cluster, after) = rest.split_at(length);
        rest = after;
        Some(cluster)
    })
}

/// How many cells one grapheme cluster takes, measured the way ratatui
/// draws it, so text and the cursor in it can never disagree.
///
/// A cluster holding a control character (an Esc, a stray `\r`) is not drawn
/// at all, so it takes none, where `unicode-width` would count it as one. The
/// rest are ratatui's own count, which also gives the halfwidth sound marks
/// `ﾞ` and `ﾟ` the cell terminals draw them in.
pub fn cluster_width(g: &str) -> usize {
    if let [byte] = g.as_bytes() {
        usize::from(!byte.is_ascii_control())
    } else if g.contains(char::is_control) {
        0
    } else {
        usize::from(g.cell_width())
    }
}

/// `text` as it is drawn: every tab replaced by the spaces that reach the
/// next stop, starting from column `start`, and every other control
/// character left out, since ratatui does not draw one.
///
/// A newline returns to column zero, so a chunk holding several lines expands
/// each of them against its own left edge rather than against the one before.
///
/// Text with no control character in it, which is nearly all of it, comes
/// back borrowed: this runs on every piece of every line drawn.
pub fn expand(text: &str, tab_width: usize, start: usize) -> Cow<'_, str> {
    if !text.contains(char::is_control) {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut col = start;
    for g in clusters(text) {
        match g {
            "\t" => {
                let n = stop(col, tab_width);
                out.extend(std::iter::repeat_n(' ', n));
                col += n;
            }
            "\n" | "\r\n" => {
                out.push_str(g);
                col = 0;
            }
            // Left in a span it would still be counted when the next span is
            // placed, and push everything after it one cell along.
            _ if g.contains(char::is_control) => {}
            _ => {
                col += cluster_width(g);
                out.push_str(g);
            }
        }
    }
    Cow::Owned(out)
}

/// The column that `chars` characters of `line` reach, with tabs taken to
/// their stops.
///
/// This is what turns a cursor's character index into the cell it belongs in.
/// Drawing and the cursor have to agree about it, or the cursor blinks
/// somewhere the text is not. A cursor that has stopped part way through a
/// cluster is drawn at the cluster's start, where the picture is.
pub fn column(line: &str, chars: usize, tab_width: usize) -> usize {
    let mut col = 0;
    let mut seen = 0;
    for g in clusters(line) {
        seen += g.chars().count();
        if seen > chars {
            break;
        }
        col += if g == "\t" {
            stop(col, tab_width)
        } else {
            cluster_width(g)
        };
    }
    col
}

/// The column `text` ends at when it begins at column `from`: the same for a
/// part of a line, to count on from where the last one ended.
pub fn reach(text: &str, from: usize, tab_width: usize) -> usize {
    clusters(text).fold(from, |col, g| {
        col + if g == "\t" {
            stop(col, tab_width)
        } else {
            cluster_width(g)
        }
    })
}

/// The character index of what is drawn at column `col` of `line`: the
/// reverse of [`column()`], for a click. A column anywhere inside a tab or a
/// wide character is that character, and one past the end of the line is
/// the end of it.
pub fn index_at(line: &str, col: usize, tab_width: usize) -> usize {
    let mut at = 0;
    let mut chars = 0;
    for g in clusters(line) {
        let w = if g == "\t" {
            stop(at, tab_width)
        } else {
            cluster_width(g)
        };
        if w > 0 && col < at + w {
            return chars;
        }
        at += w;
        chars += g.chars().count();
    }
    chars
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_text_is_taken_apart_as_the_rules_would() {
        for text in [
            "",
            "plain text, and\ttabs\n",
            "a\r\nb\r\r\n\n\rc",
            "e\u{301}x xe\u{301}",
            "cafe\u{301} \u{e9}t\u{e9} na\u{ef}ve",
            "文字 and more 文",
            "\u{26a0}\u{fe0f}! \u{1f469}\u{200d}\u{1f4bb}. #\u{fe0f}\u{20e3}1",
            "\u{1f1fa}\u{1f1f8}\u{1f1e9}\u{1f1ea}x\u{1f1eb}\u{1f1f7}\u{1f1ee}",
            "\u{1112}\u{1161}\u{11ab}k \u{915}\u{94d}\u{937}\u{93f}z",
            "\x1b[31m\u{7f}\u{200d}a\u{200d}b",
        ] {
            let slow: Vec<&str> = text.graphemes(true).collect();
            assert_eq!(clusters(text).collect::<Vec<_>>(), slow, "{text:?}");
            for g in slow {
                let drawn = !g.contains(char::is_control);
                let wide = if drawn {
                    usize::from(g.cell_width())
                } else {
                    0
                };
                assert_eq!(cluster_width(g), wide, "{g:?} of {text:?}");
            }
        }
    }

    #[test]
    fn a_click_finds_the_character_drawn_there() {
        assert_eq!(index_at("hello", 0, 4), 0);
        assert_eq!(index_at("hello", 3, 4), 3);
        assert_eq!(index_at("hello", 9, 4), 5, "past the end is the end");
        // A tab from column 0 to 4: anywhere on it is the tab.
        assert_eq!(index_at("\tx", 2, 4), 0);
        assert_eq!(index_at("\tx", 4, 4), 1);
        // A wide character is two columns, either of them the character.
        assert_eq!(index_at("a文b", 1, 4), 1);
        assert_eq!(index_at("a文b", 2, 4), 1);
        assert_eq!(index_at("a文b", 3, 4), 2);
        // An accent written apart is part of the letter it is on.
        assert_eq!(index_at("e\u{301}x", 1, 4), 2);
        for (line, n) in [("hello", 3), ("\tx", 1), ("a文b", 2)] {
            assert_eq!(index_at(line, column(line, n, 4), 4), n, "{line:?}");
        }
    }

    #[test]
    fn counting_on_from_a_part_of_a_line_comes_to_the_same() {
        for line in [
            "plain text",
            "\tif x {\t// 文字",
            "a\tb\tc\t",
            "é e\u{301}\tx",
        ] {
            let mut col = 0;
            let mut from = 0;
            for (chars, (at, _)) in line.char_indices().enumerate() {
                // Not in the middle of a letter and its accent.
                if line[at..].starts_with('\u{301}') {
                    continue;
                }
                col = reach(&line[from..at], col, 4);
                from = at;
                assert_eq!(col, column(line, chars, 4), "{chars} of {line:?}");
            }
        }
    }

    #[test]
    fn a_control_character_takes_no_cell_because_none_is_drawn() {
        // A log line with its colors written in: the Esc bytes are not drawn,
        // so the X is in cell fourteen and the cursor before it has to be.
        let log = "\x1b[31mERROR\x1b[0m: X";
        let x = log.chars().position(|c| c == 'X').unwrap();
        assert_eq!(column(log, x, 4), 14);
        assert_eq!(column("b\rX", 2, 4), 1, "a stray carriage return");
        assert_eq!(expand("a\x1bb\rc", 4, 0), "abc", "and none is kept to draw");
    }

    #[test]
    fn a_halfwidth_sound_mark_takes_the_cell_terminals_give_it() {
        // `ｶﾞ` is one cluster, and ratatui draws it two cells wide.
        assert_eq!(cluster_width("\u{ff76}\u{ff9e}"), 2);
        assert_eq!(column("\u{ff76}\u{ff9e}x", 2, 4), 2);
    }

    #[test]
    fn a_tab_reaches_the_next_stop_rather_than_a_fixed_width() {
        assert_eq!(expand("\tx", 4, 0), "    x");
        assert_eq!(expand("a\tb", 4, 0), "a   b", "three spaces, not four");
        assert_eq!(expand("abc\td", 4, 0), "abc d", "one space is enough");
        assert_eq!(expand("abcd\te", 4, 0), "abcd    e", "a full stop over");
    }

    #[test]
    fn expanding_continues_from_where_the_text_starts() {
        // A piece in the middle of a line is handed the column it begins at,
        // so its stops line up with the ones before it.
        assert_eq!(expand("\tx", 4, 2), "  x");
        assert_eq!(expand("\tx", 4, 3), " x");
    }

    #[test]
    fn each_line_of_a_chunk_starts_from_its_own_left_edge() {
        assert_eq!(expand("ab\tc\n\td", 4, 0), "ab  c\n    d");
    }

    #[test]
    fn a_column_is_counted_the_way_it_is_drawn() {
        assert_eq!(column("\tx", 1, 4), 4, "the tab alone");
        assert_eq!(column("\tx", 2, 4), 5, "and the x after it");
        assert_eq!(column("a\tb", 2, 4), 4, "a, then the tab to the stop");
        // Width, not character count: the rule the cursor has always used.
        assert_eq!(column("文a", 1, 4), 2, "a wide character is two columns");
    }

    #[test]
    fn text_with_no_tabs_is_returned_as_it_was() {
        assert_eq!(expand("plain text", 4, 0), "plain text");
        assert_eq!(column("plain", 5, 4), 5);
    }

    #[test]
    fn a_picture_made_of_several_characters_is_measured_as_drawn() {
        // A sign with the selector that makes it a picture, and three
        // characters joined into one: two columns each, as ratatui draws
        // them, so the tab after each still lands on the stop.
        assert_eq!(column("⚠️x", 2, 4), 2, "the sign and its selector");
        assert_eq!(column("👩‍💻x", 3, 4), 2, "one picture, three characters");
        assert_eq!(expand("⚠️\tx", 4, 0), "⚠️  x");
        // Part way through a picture, the cursor is drawn at its start.
        assert_eq!(column("👩‍💻x", 1, 4), 0);
    }

    #[test]
    fn a_tab_width_of_zero_still_moves() {
        // `tab_width` is a setting, and settings reach zero.
        assert_eq!(expand("\tx", 0, 0), " x");
    }
}
