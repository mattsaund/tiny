//! The small pieces every pane is built from.
//!
//! Nothing here draws a pane. These are the shared decisions (what a border
//! looks like, what "selected" looks like, how a match is marked, how a number
//! is written down) pulled out so that the answer is the same in the tree, in
//! the results list, in the settings window and in the editor. When a pane
//! disagrees with another about one of these, it is because it stopped calling
//! through here.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};
use unicode_width::UnicodeWidthStr;

/// Markdown longer than this is shown as its own source, in both panes.
///
/// Formatting is linear in the length of the file and is redone on every
/// frame: the preview renders the whole document, the editor re-renders every
/// block outside the cursor's. At four thousand lines that is a few
/// milliseconds, which is where a keystroke starts to feel slow.
///
/// The two panes share the number deliberately. A file the editor would not
/// format should not be formatted while you hover it either, or Enter would
/// change how the document looks rather than only where the cursor is.
pub(super) const FORMAT_LIMIT: usize = 4000;

use crate::app::{App, Scroll, ScrollHit, Scrolls};
use crate::config::{Glyphs, Palette};
use crate::text::search::Matcher;

/// How a part of the window is outlined: not picked, picked by the arrows
/// (white), or gone into, with the keyboard in it (green). See
/// `app::navigate`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Outline {
    Plain,
    Picked,
    Entered,
}

impl Outline {
    /// The outline of a part that is `picked`, and with `entered`, gone into.
    pub(super) fn of(picked: bool, entered: bool) -> Self {
        match (picked, entered) {
            (false, _) => Outline::Plain,
            (true, false) => Outline::Picked,
            (true, true) => Outline::Entered,
        }
    }

    pub(super) fn style(self, pal: &Palette) -> Style {
        match self {
            Outline::Plain => pal.border,
            Outline::Picked => pal.border_focus,
            Outline::Entered => pal.border_entered,
        }
    }

    /// A title in bold, or dim: bold for a part that is picked or in.
    pub(super) fn title(self, pal: &Palette) -> Style {
        match self {
            Outline::Plain => pal.dim,
            _ => pal.text.add_modifier(Modifier::BOLD),
        }
    }
}

/// A pane frame. With borders off, the title is drawn on its own line and the
/// box is dropped entirely: a quieter screen for people who want one.
///
/// Returns the *inner* rectangle to draw content into, so callers do not have
/// to know which of the two modes is in effect. Every pane of the main window
/// goes through here, which is what keeps `borders = false` from needing a
/// second code path in each drawing function. The git window keeps its boxes
/// either way: its parts sit side by side, and the box is what tells one from
/// the next.
pub(super) fn pane<'a>(
    f: &mut Frame,
    area: Rect,
    title: Vec<Span<'a>>,
    outline: Outline,
    app: &App,
) -> Rect {
    let pal = app.palette;
    let style = outline.style(&pal);
    if !app.config.borders {
        if area.height == 0 {
            return area;
        }
        let head = Rect { height: 1, ..area };
        f.render_widget(Paragraph::new(Line::from(title)), head);
        return Rect {
            y: area.y + 1,
            height: area.height - 1,
            ..area
        };
    }
    let block = Block::default()
        .borders(Borders::ALL)
        .border_set(pal.glyphs.border)
        .border_style(style)
        .title(Line::from(title));
    let inner = block.inner(area);
    f.render_widget(block, area);
    inner
}

// ---- scrollbars -----------------------------------------------------------

/// A scrollbar down the right side of a pane, only while what it shows runs
/// past what fits. Drawn over the pane's right border, which is its track,
/// so a pane that fits looks exactly as it did. Without a border, the thumb
/// alone, over the last column. In the style of the pane's outline, so it is
/// as quiet or as bright as the pane is.
///
/// `area` is the whole pane and `inner` what is inside its border. Where it
/// was drawn is written down for the mouse, with what it scrolls, which is
/// only worked out when there is a bar to take hold of.
pub(super) fn scrollbar(
    f: &mut Frame,
    hits: &mut Vec<ScrollHit>,
    (area, inner): (Rect, Rect),
    style: Style,
    glyphs: &Glyphs,
    scroll: Scroll,
    scrolls: impl FnOnce() -> Scrolls,
) {
    let Some((start, len)) = scroll.thumb(inner.height) else {
        return;
    };
    let x = if inner.right() < area.right() {
        area.right() - 1
    } else {
        inner.right().saturating_sub(1)
    };
    let buf = f.buffer_mut();
    for row in start..start + len {
        let at = (x, inner.y + row);
        if buf.area.contains(at.into()) {
            buf[at].set_symbol(glyphs.scroll_thumb).set_style(style);
        }
    }
    hits.push(ScrollHit {
        scrolls: scrolls(),
        x,
        top: inner.y,
        track: inner.height,
        scroll,
    });
}

// ---- the selected row -----------------------------------------------------

/// Extend a row's styling across the pane so the cursor reads as a row, not
/// just as colored text.
///
/// Pads to the full width first, then restyles every span; otherwise a
/// reversed selection would stop at the end of the text and look like a
/// highlighted word rather than a selected line.
///
/// The row's own colors are *replaced*, not patched over. Patching kept each
/// span's foreground, and the default palette dims the indent and the fold
/// marker, so under reverse video that foreground became a background and the
/// left of every selected row was a gray block with the name in white beside
/// it. One style across the whole row is what makes it read as one row.
///
/// An unfocused pane still shows its cursor, dimmed, so you can see where you
/// will land when focus comes back.
pub(super) fn highlight_row(spans: &mut Vec<Span>, width: usize, pal: Palette, focused: bool) {
    highlight_row_in(spans, width, pal, focused, None);
}

/// [`highlight_row`], for a row whose name has a color of its own (the
/// browser's, from git): the cursor's bar is drawn in it, so the color is
/// still there on the row the cursor is on.
pub(super) fn highlight_row_in(
    spans: &mut Vec<Span>,
    width: usize,
    pal: Palette,
    focused: bool,
    tint: Option<Style>,
) {
    let used: usize = spans.iter().map(|s| s.content.width()).sum();
    if used < width {
        spans.push(Span::raw(" ".repeat(width - used)));
    }
    let style = if focused {
        pal.text
            .patch(tint.unwrap_or_default())
            .patch(pal.selection)
    } else if pal.colors == crate::config::Colors::None {
        // No bar to draw with: quiet, and underlined, so it is not taken for
        // a name gone faint for another reason.
        pal.text.patch(pal.dim).add_modifier(Modifier::UNDERLINED)
    } else {
        // An unfocused pane still shows where the cursor is, but quietly: the
        // row in its own colors on a dim bar. Dim text alone would read as
        // the gray of a file git ignores. The name of one of those is the bar's
        // own color, and is not to be lost on it.
        let bar = pal.quiet_bar;
        let tint = tint.filter(|tint| tint.fg != Some(bar));
        pal.text.patch(tint.unwrap_or_default()).bg(bar)
    };
    for s in spans.iter_mut() {
        *s = Span::styled(s.content.clone(), style);
    }
}

// ---- a search hit, marked -------------------------------------------------

/// Re-cut drawn spans so every occurrence of the search query stands out.
///
/// Used by both sides of the screen: the result list marks the snippet it
/// shows, and the preview marks the same word where it actually lives. One
/// function rather than two is what keeps a match looking the same in both
/// places, and the run is drawn reversed so it stands out in any terminal
/// theme without the palette having to name a highlight color.
///
/// Works on already-drawn spans rather than on source text, which is what lets
/// it serve both: rendered markdown has no source line to match against, and
/// the editor's spans have already been clipped to the horizontal scroll.
/// Splitting is by character index, matching how [`Matcher::all`] reports, and
/// a match that runs across a span boundary is marked in both halves.
///
/// Styling is added to whatever each piece already had, so syntax highlighting
/// survives underneath the mark.
pub(super) fn mark_query(spans: Vec<Span<'static>>, query: &Matcher) -> Vec<Span<'static>> {
    let text: String = spans.iter().map(|s| s.content.as_ref()).collect();
    let ranges = query.all(&text);
    if ranges.is_empty() {
        return spans;
    }

    let mut out: Vec<Span<'static>> = Vec::with_capacity(spans.len() + ranges.len() * 2);
    let mut push = |chars: &[char], style: Style| {
        if !chars.is_empty() {
            out.push(Span::styled(chars.iter().collect::<String>(), style));
        }
    };
    // `at` is the character position of the current span within the whole
    // line; `next` is the first range not yet dealt with.
    let mut at = 0usize;
    let mut next = 0usize;
    for span in spans {
        let chars: Vec<char> = span.content.chars().collect();
        let len = chars.len();
        let mut cut = 0usize;
        while next < ranges.len() && ranges[next].0 < at + len {
            let (start, end) = ranges[next];
            let from = start.saturating_sub(at);
            let to = (end - at).min(len);
            push(&chars[cut..from], span.style);
            push(
                &chars[from..to],
                span.style.add_modifier(Modifier::REVERSED),
            );
            cut = to;
            // A range that overruns this span is left for the next one.
            if end <= at + len {
                next += 1;
            } else {
                break;
            }
        }
        push(&chars[cut..], span.style);
        at += len;
    }
    out
}

// ---- scrolling, placing and naming ----------------------------------------

/// The first row to draw so that `selected` is on screen, scrolling no further
/// than it has to.
///
/// Used by the lists that are rebuilt from scratch each frame: search results,
/// the settings, the keybinds. The tree keeps an offset of its own instead,
/// because there the cursor is the thing being moved around a list that stays
/// put, and remembering where you were reading matters.
pub(super) fn keep_visible(selected: usize, height: usize, total: usize) -> usize {
    selected
        .saturating_sub(height.saturating_sub(1))
        .min(total.saturating_sub(height))
}

/// A centered rectangle for an overlay, shrunk to fit if the window is smaller
/// than the requested size.
pub(super) fn centered(area: Rect, w: u16, h: u16) -> Rect {
    let w = w.min(area.width.saturating_sub(2));
    let h = h.min(area.height.saturating_sub(2));
    Rect {
        x: area.x + (area.width.saturating_sub(w)) / 2,
        y: area.y + (area.height.saturating_sub(h)) / 2,
        width: w,
        height: h,
    }
}

/// Filename for a pane title, falling back to the whole path for anything
/// without one.
pub(super) fn label(path: &std::path::Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// Decimal digit count, used to size the line-number gutter so it is exactly
/// wide enough for the longest number in the file.
pub(super) fn digits(n: usize) -> usize {
    let mut n = n.max(1);
    let mut d = 0;
    while n > 0 {
        d += 1;
        n /= 10;
    }
    d
}

/// Split a string at a character index, for drawing a text cursor. Character
/// index, not byte offset: slicing on a raw cursor position would panic on
/// any non-ASCII input.
pub(super) fn split_at_char(s: &str, ci: usize) -> (String, String) {
    let b = crate::text::editor::byte_of_char(s, ci);
    (s[..b].to_string(), s[b..].to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digits_counts_correctly() {
        assert_eq!(digits(0), 1);
        assert_eq!(digits(9), 1);
        assert_eq!(digits(10), 2);
        assert_eq!(digits(1234), 4);
    }

    #[test]
    fn split_at_char_respects_multibyte() {
        let (a, b) = split_at_char("héllo", 2);
        assert_eq!((a.as_str(), b.as_str()), ("hé", "llo"));
    }

    #[test]
    fn marking_leaves_the_text_alone_and_reverses_every_match() {
        let pal = Palette::default();
        let q = Matcher::new("widget").unwrap();
        let spans = mark_query(
            vec![Span::styled(
                "the widget plan, one widget".to_string(),
                pal.text,
            )],
            &q,
        );
        let text: String = spans.iter().map(|s| s.content.as_ref()).collect();
        assert_eq!(
            text, "the widget plan, one widget",
            "no characters are lost"
        );
        assert_eq!(marked(&spans), ["widget", "widget"]);
    }

    #[test]
    fn marking_spans_a_match_that_straddles_two_of_them() {
        let pal = Palette::default();
        // What syntax highlighting does all the time: one word, several spans.
        let q = Matcher::new("widget").unwrap();
        let spans = mark_query(
            vec![
                Span::styled("a wid".to_string(), pal.text),
                Span::styled("get b".to_string(), pal.heading),
            ],
            &q,
        );
        let text: String = spans.iter().map(|s| s.content.as_ref()).collect();
        assert_eq!(text, "a widget b");
        assert_eq!(marked(&spans), ["wid", "get"], "marked in both halves");
    }

    #[test]
    fn marking_a_line_with_no_match_in_it_changes_nothing() {
        let pal = Palette::default();
        let q = Matcher::new("widget").unwrap();
        let spans = mark_query(vec![Span::styled("short".to_string(), pal.text)], &q);
        let text: String = spans.iter().map(|s| s.content.as_ref()).collect();
        assert_eq!(text, "short");
        assert!(marked(&spans).is_empty());
    }

    /// The text of every span drawn reversed.
    fn marked<'a>(spans: &'a [Span<'a>]) -> Vec<&'a str> {
        spans
            .iter()
            .filter(|s| s.style.add_modifier.contains(Modifier::REVERSED))
            .map(|s| s.content.as_ref())
            .collect()
    }
}
