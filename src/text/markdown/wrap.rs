//! Fitting styled text into a fixed number of cells.
//!
//! The reason this is not `Paragraph::wrap`: every line here carries per-span
//! styling (a bold word inside a sentence, a link inside a bullet) and a
//! re-wrap that does not know where the spans end smears those styles across
//! the break. So the wrapping is done on the spans themselves, and a span that
//! straddles a break is cut in two with both halves keeping the style.
//!
//! Widths are measured with `unicode-width`, never `chars().count()`: a CJK
//! character is one character and two cells, and a wrap that confuses the two
//! overflows the pane.

use ratatui::style::Style;
use ratatui::text::{Line, Span};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// Total display width of a run of spans, in terminal cells.
pub(super) fn spans_width(spans: &[Span<'_>]) -> usize {
    spans.iter().map(|s| s.content.width()).sum()
}

/// Truncate to a display width, a grapheme cluster at a time.
///
/// Width, not character count, and whole clusters, the way the screen draws
/// them: a double-width character, or a picture made of several characters,
/// is only kept if all its cells fit, so clipping can never leave half a
/// glyph behind.
pub(super) fn clip(s: &str, max_w: usize) -> String {
    let mut out = String::new();
    let mut w = 0;
    for g in s.graphemes(true) {
        let gw = crate::text::tabs::cluster_width(g);
        if w + gw > max_w {
            break;
        }
        w += gw;
        out.push_str(g);
    }
    out
}

/// Put a token on the line, into the last span when it has the same style
/// and is part of the same link: a sentence in one style is one span, not one
/// per word and space. Spans before `keep` are the line's prefix and are never
/// added to.
fn push_token(
    cur: &mut Vec<Span<'static>>,
    ids: &mut Vec<Option<usize>>,
    keep: usize,
    (style, id): (Style, Option<usize>),
    tok: &str,
) {
    let ours = cur.len() > keep;
    match cur.last_mut() {
        Some(last) if ours && last.style == style && ids.last() == Some(&id) => {
            last.content.to_mut().push_str(tok)
        }
        _ => {
            cur.push(Span::styled(tok.to_string(), style));
            ids.push(id);
        }
    }
}

/// Where one link landed on a wrapped line: the first column, the column
/// past its end, and which link it is.
pub(super) type LinkCols = (u16, u16, usize);

/// One row of a wrapped run.
pub(super) struct Wrapped {
    pub line: Line<'static>,
    /// Where the links on it are.
    pub links: Vec<LinkCols>,
    /// The line of the source that begins on it, if one does.
    pub begins: Option<usize>,
}

/// A run of styled text to wrap, with what is known of each of its spans: one
/// of `links` and one of `lines` for each.
pub(super) struct Run<'a> {
    pub spans: &'a [Span<'static>],
    /// Which link a span is part of, if any.
    pub links: &'a [Option<usize>],
    /// Which line of the source it is from.
    pub lines: &'a [usize],
    /// Whether two lines may not begin on one row: each starts a row of its
    /// own, unless the one before was too long and has gone on below, where
    /// there is room beside the rest of it.
    pub line_for_line: bool,
}

/// Where the links on a finished line are: the columns each covers, and which
/// link it is, from the link each span was part of.
fn spots_of(spans: &[Span<'static>], ids: &[Option<usize>]) -> Vec<LinkCols> {
    let mut out: Vec<LinkCols> = Vec::new();
    let mut col = 0u16;
    for (span, id) in spans.iter().zip(ids) {
        let w = span.content.width() as u16;
        if let Some(id) = *id {
            match out.last_mut() {
                Some(last) if last.2 == id && last.1 == col => last.1 = col + w,
                _ => out.push((col, col + w, id)),
            }
        }
        col += w;
    }
    out
}

/// Push a wrapped line, dropping whitespace that ran off the end of it.
///
/// Trailing spaces are invisible until they meet a reversed or backgrounded
/// style, at which point they draw as a bright tail hanging off the end of the
/// line. The `spans.len() > 1` guard keeps the prefix span, so an
/// indent-only line does not collapse to nothing.
pub(super) fn push_trimmed(lines: &mut Vec<Line<'static>>, mut spans: Vec<Span<'static>>) {
    while spans.len() > 1
        && spans
            .last()
            .is_some_and(|s| s.content.trim_end().is_empty())
    {
        spans.pop();
    }
    if let Some(last) = spans.last_mut()
        && (last.content.ends_with(' ') || last.content.ends_with('\t'))
    {
        *last = Span::styled(last.content.trim_end().to_string(), last.style);
    }
    lines.push(Line::from(spans));
}

/// Wrap a styled inline run to `width`, prefixing the first line with
/// `first_prefix` and every continuation line with `cont_prefix`.
///
/// The two prefixes are what make every indented construct work with one
/// function: a list item passes its bullet as `first_prefix` and matching
/// spaces as `cont_prefix`, so wrapped text lines up under the item's text
/// rather than under its bullet. A blockquote passes its `│ ` gutter as both.
///
/// # How it works
///
/// 1. Flatten the styled spans into alternating word and whitespace tokens,
///    each remembering the style it came from. This is why styling survives a
///    break: the token is re-emitted with its own style on whichever line it
///    lands.
/// 2. Place tokens one at a time. A word that will not fit starts a new line.
/// 3. Whitespace is dropped at a break rather than carried over, so a wrapped
///    line never begins with the space that caused the wrap.
/// 4. A single token wider than the pane (a long URL or path) is hard-broken
///    across lines, since there is no break opportunity inside it.
///
/// `indent_w` tracks the current line's prefix width and exists to stop rule
/// 2 firing on a line that holds nothing but its own indent, which would loop
/// forever.
pub(super) fn wrap(
    spans: &[Span<'static>],
    width: usize,
    first_prefix: Vec<Span<'static>>,
    cont_prefix: Vec<Span<'static>>,
) -> Vec<Line<'static>> {
    let run = Run {
        spans,
        links: &vec![None; spans.len()],
        lines: &vec![0; spans.len()],
        line_for_line: false,
    };
    wrap_run(&run, width, first_prefix, cont_prefix)
        .into_iter()
        .map(|row| row.line)
        .collect()
}

/// [`wrap`], for a run whose links and lines are known, with each row handed
/// back with where its links landed and which line of the source begins on it.
/// A link wrapped onto two rows is on both.
pub(super) fn wrap_run(
    run: &Run<'_>,
    width: usize,
    first_prefix: Vec<Span<'static>>,
    cont_prefix: Vec<Span<'static>>,
) -> Vec<Wrapped> {
    let first_w = spans_width(&first_prefix);
    let cont_w = spans_width(&cont_prefix);
    let mut lines = Vec::new();
    let mut keep = first_prefix.len();
    let mut cur_ids = vec![None; first_prefix.len()];
    let mut cur = first_prefix;
    let mut cur_w = first_w;
    let mut indent_w = first_w;
    let fresh = |cont: &Vec<Span<'static>>| (cont.clone(), vec![None; cont.len()]);

    // Flatten into whitespace/word tokens, carrying each token's style, link
    // and line.
    let mut tokens: Vec<((Style, Option<usize>), usize, String)> = Vec::new();
    for ((s, id), from) in run.spans.iter().zip(run.links).zip(run.lines) {
        let mut buf = String::new();
        let mut buf_space = false;
        for c in s.content.chars() {
            let is_space = c == ' ' || c == '\t';
            if !buf.is_empty() && is_space != buf_space {
                tokens.push(((s.style, *id), *from, std::mem::take(&mut buf)));
            }
            buf_space = is_space;
            buf.push(c);
        }
        if !buf.is_empty() {
            tokens.push(((s.style, *id), *from, buf));
        }
    }

    // The line that begins on the row being filled, and the one the last word
    // was from.
    let mut begins: Option<usize> = None;
    let mut line: Option<usize> = None;

    let finish = |lines: &mut Vec<Wrapped>,
                  spans: Vec<Span<'static>>,
                  ids: Vec<Option<usize>>,
                  begins: Option<usize>| {
        let mut done = Vec::new();
        push_trimmed(&mut done, spans);
        let line = done.pop().unwrap_or_default();
        let links = spots_of(&line.spans, &ids[..line.spans.len().min(ids.len())]);
        lines.push(Wrapped {
            line,
            links,
            begins,
        });
    };

    for (look, from, tok) in tokens {
        let tw = tok.width();
        let is_space = tok.starts_with(' ') || tok.starts_with('\t');
        if is_space {
            // Never start a wrapped line with the space that caused the break,
            // and never let a trailing space push the line past the width.
            if cur_w > indent_w && cur_w + tw <= width {
                push_token(&mut cur, &mut cur_ids, keep, look, &tok);
                cur_w += tw;
            }
            continue;
        }
        let new_line = line.replace(from) != Some(from);
        let taken = new_line && run.line_for_line && begins.is_some();
        if (cur_w + tw > width && cur_w > indent_w) || taken {
            let (next, next_ids) = fresh(&cont_prefix);
            finish(
                &mut lines,
                std::mem::replace(&mut cur, next),
                std::mem::replace(&mut cur_ids, next_ids),
                begins.take(),
            );
            keep = cur.len();
            cur_w = cont_w;
            indent_w = cont_w;
        }
        if new_line && begins.is_none() {
            begins = Some(from);
        }
        if cur_w + tw > width && tw > width.saturating_sub(indent_w) {
            // A single token wider than the pane (a long URL): hard-break it.
            let mut rest = tok.as_str();
            while !rest.is_empty() {
                let room = width.saturating_sub(cur_w).max(1);
                let chunk = clip(rest, room);
                if chunk.is_empty() {
                    break;
                }
                cur_w += chunk.width();
                rest = &rest[chunk.len()..];
                push_token(&mut cur, &mut cur_ids, keep, look, &chunk);
                if !rest.is_empty() {
                    let (next, next_ids) = fresh(&cont_prefix);
                    finish(
                        &mut lines,
                        std::mem::replace(&mut cur, next),
                        std::mem::replace(&mut cur_ids, next_ids),
                        begins.take(),
                    );
                    keep = cur.len();
                    cur_w = cont_w;
                    indent_w = cont_w;
                }
            }
        } else {
            push_token(&mut cur, &mut cur_ids, keep, look, &tok);
            cur_w += tw;
        }
    }
    // With no word in it at all, it is still from somewhere.
    if line.is_none() {
        begins = run.lines.first().copied();
    }
    finish(&mut lines, cur, cur_ids, begins);
    lines
}
