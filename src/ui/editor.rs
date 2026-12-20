//! The file, with the real cursor in it.
//!
//! The one pane you can type into, and the only place a terminal cursor is
//! positioned. Three jobs that have to agree with each other: the gutter of
//! line numbers, the syntax-highlighted text beside it, and the horizontal
//! scroll that keeps the cursor on screen in a long line.
//!
//! # Formatting while you type
//!
//! Markdown is drawn formatted *as it is edited*, see [`live_rows`]. The line
//! the cursor is on stays raw, because you cannot put a cursor in the middle
//! of a heading that has had its `#` taken away and have the arrow keys still
//! mean anything. Every other line renders. The result is that a document
//! looks like itself while you work on it, which is what the reading mode this
//! replaced was for. Lines with text selected, or another cursor on them,
//! stay raw too, for the same reason.
//!
//! # The numbers, and the marks beside them
//!
//! Every file has the same numbers, code or prose or markdown, being read or
//! being edited: [`Numbers`] draws them for this and for `ui::preview`. Each
//! line of the file has its own, on the row it begins on, and a row that only
//! goes on from the one above has a blank. With them on, markdown is drawn
//! line for line (`markdown::Layout::Lines`), so that none is missing.
//!
//! The column between a line's number and its text, a space otherwise, is
//! where a line changed since the last commit is marked: green for a new
//! one, blue for a changed one, and red where lines were taken out, at the
//! foot of the line above them. What they are measured against, and when,
//! is `app::gutter`'s; here they are only drawn.
//!
//! # Selections and the other cursors
//!
//! Selected text is drawn in the theme's `selection` style, and every cursor
//! but the main one as a block, since the terminal has only the one cursor of
//! its own to place. A selection that runs on past the end of a line takes
//! one cell after it, for the line break, so a selected empty line shows.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use super::parts::{FORMAT_LIMIT, Outline, digits, mark_query, scrollbar};
use super::preview::Spot;

use crate::app::{App, LinkHit, Scroll, Scrolls, TextHits, TextKind, link_area};
use crate::config::{Colors, Palette};
use crate::text::editor::Editor;
use crate::text::linediff::{Change, LineMark};
use crate::text::markdown::{self, Layout, Shown};
use crate::text::search::Matcher;
use crate::text::tabs;

/// Raw source with line numbers, syntax highlighting, and the real cursor.
///
/// Only the visible window is highlighted, resuming from the saved parser
/// state above it, see `highlight::Highlighter::highlight_cached` for why
/// that is both correct and cheap.
///
/// The cursor is placed with `set_cursor_position` so the terminal's own
/// blinking cursor lands in the right cell, rather than being faked with a
/// reversed span. That means converting the character-indexed cursor column
/// into a *display width* offset, accounting for the horizontal scroll, which
/// is what the `before` / `skipped` width subtraction is doing.
///
/// Returns where each line was drawn, for the mouse.
pub(super) fn draw_editor(
    f: &mut Frame,
    app: &mut App,
    spot: Spot,
    path: &std::path::Path,
    kind: TextKind,
    query: Option<&Matcher>,
) -> Option<TextHits> {
    let Spot { area, inner, .. } = spot;
    let focused = spot.outline == Outline::Entered;
    let pal = app.palette;
    if !app.buffers.contains_key(path) {
        return None;
    }
    let height = inner.height as usize;
    app.last_edit_height = height;
    let tab_width = app.config.tab_width;

    let numbers = Numbers::of(app, path);
    let gutter = numbers.width;
    let text_w = (inner.width as usize).saturating_sub(gutter);
    let live = kind == TextKind::Markdown && app.buffers[path].line_count() <= FORMAT_LIMIT;

    // Scrolling needs the pane size, so it is resolved here rather than in the
    // key handler, which has no idea how big the window is. Live preview does
    // its own vertical scrolling in drawn rows rather than source lines, since
    // the two stop being the same thing once a block is formatted.
    // `touched` comes out here because this is the one place the buffer is
    // held mutably, and asking clears it, so it has to be asked exactly once
    // per frame, whether or not anything ends up being highlighted.
    let (scroll_y, scroll_x, cur_line, cur_col, touched) = {
        let ed = app.buffers.get_mut(path).expect("checked above");
        ed.sync_scroll(
            text_w.saturating_sub(1),
            if live { 0 } else { height },
            tab_width,
        );
        let touched = ed.take_touched();
        (
            ed.scroll_y,
            ed.scroll_x,
            ed.cursor_line,
            ed.cursor_col,
            touched,
        )
    };

    let (rows, top) = if live {
        let rows_down = app.buffers[path].scroll_rows;
        let marked = marked_lines(&app.buffers[path]);
        live_rows(
            app,
            path,
            (text_w, height),
            (scroll_y, rows_down),
            cur_line,
            &marked,
            numbers.layout(),
        )
    } else {
        // A screenful: on a hundred-thousand-line log, a row for every line
        // below the top of the pane was megabytes a keystroke for nothing.
        let ed = &app.buffers[path];
        let end = ed.line_count().min(scroll_y + height);
        let rows = (scroll_y..end).map(Row::Raw).collect();
        (rows, 0)
    };
    if live {
        // Keep the anchor honest for the next frame: where the top row of the
        // pane is, as a line and how far down that line's rows.
        let line = rows.get(top).map_or(0, |row| row.shown().line);
        let down = rows[..top.min(rows.len())]
            .iter()
            .rev()
            .take_while(|row| row.shown().line == line)
            .count();
        let ed = app.buffers.get_mut(path).expect("checked above");
        ed.scroll_y = line;
        ed.scroll_rows = down;
    }

    let ed = &app.buffers[path];
    app.preview_len = ed.line_count();

    // Raw rows are one contiguous run (the block the cursor is in) so a
    // single highlight window covers all of them.
    let raw: Vec<usize> = rows
        .iter()
        .skip(top)
        .take(height)
        .filter_map(Row::raw_line)
        .collect();
    let first_line = ed.lines().first().map(String::as_str).unwrap_or("");
    // Borrowed, not cloned, see `highlight::Highlighter::syntax_for_path`.
    let syntax = app.highlighter.syntax_for_path(path, first_line);
    let highlighted = match (raw.first(), raw.last()) {
        (Some(&a), Some(&b)) => {
            // Resume from the last saved state above the window rather than
            // from line 0. This is the difference between a keystroke deep in
            // a long file taking a third of a second and taking two
            // milliseconds.
            app.highlight_cache.sync(path, &syntax.name, touched);
            let colored = app.highlighter.highlight_cached(
                &mut app.highlight_cache,
                ed.lines(),
                syntax,
                a,
                b + 1 - a,
            );
            if app.reading_colors {
                app.highlighter.read_on(
                    &mut app.highlight_cache,
                    ed.lines(),
                    syntax,
                    app.input_waiting,
                );
            }
            app.colors_behind |= app.highlight_cache.behind();
            colored
        }
        _ => Vec::new(),
    };
    let piece_of = |n: usize| raw.first().and_then(|a| highlighted.get(n - a));
    let marks = Marks::of(ed, &raw);

    let mut lines: Vec<Line> = Vec::with_capacity(height);
    let mut cursor_row = None;
    let mut links: Vec<LinkHit> = Vec::new();
    let text_x = inner.x + gutter as u16;
    for (i, row) in rows.iter().skip(top).take(height).enumerate() {
        // Where its links are, for a click to follow: in a formatted row as
        // the renderer drew them, in a raw one wherever the text has one.
        let y = inner.y + i as u16;
        let mut link = |cols: std::ops::Range<u16>, target: &markdown::Target, raw: bool| {
            if let Some(area) = link_area(text_x, y, cols, text_w as u16) {
                links.push(LinkHit {
                    area,
                    target: target.clone(),
                    from: path.to_path_buf(),
                    raw,
                });
            }
        };
        match row {
            Row::Raw(n) => {
                let text = ed.lines().get(*n).map_or("", String::as_str);
                let links = markdown::links_in(text);
                for (cols, target) in columns(text, links, scroll_x + text_w, tab_width) {
                    // Held at the most a column can be: on a line longer
                    // than that, wrapping round would put a link on screen
                    // where there is none.
                    let shown = |col: usize| {
                        let at = col.saturating_sub(scroll_x);
                        at.min(u16::MAX as usize) as u16
                    };
                    link(shown(cols.start)..shown(cols.end), &target, true);
                }
            }
            Row::Made { links: made, .. } => {
                for (cols, target) in made {
                    link(cols.clone(), target, false);
                }
            }
        }
        let shown = row.shown();
        let next = rows.get(top + i + 1).map(Row::shown);
        let here = focused && shown.line == cur_line;
        let mut spans = numbers.beside(shown, next, here, pal);
        // Built apart from the gutter so a query can be marked in the text
        // without ever landing on a line number.
        let mut content: Vec<Span> = Vec::new();
        match row {
            Row::Raw(n) => {
                if *n == cur_line {
                    cursor_row = Some(i);
                }
                if let Some(pieces) = piece_of(*n) {
                    let pieces = marks.apply(*n, pieces, pal);
                    content.extend(clip_pieces(&pieces, scroll_x, text_w, pal, tab_width));
                }
            }
            Row::Made { content: made, .. } => content.extend(made.spans.iter().cloned()),
        }
        if let Some(q) = query {
            content = mark_query(content, q);
        }
        spans.extend(content);
        lines.push(Line::from(spans));
    }
    f.render_widget(Paragraph::new(lines).style(pal.text), inner);
    app.last_links.extend(links);
    // Formatted, the rows are the note's as drawn, every one of them; as it
    // is written, a row is a line and only the screenful was made.
    let scroll = if live {
        Scroll {
            total: rows.len(),
            shown: height,
            at: top,
        }
    } else {
        Scroll {
            total: ed.line_count(),
            shown: height,
            at: scroll_y,
        }
    };
    scrollbar(
        f,
        &mut app.last_scrollbars,
        (area, inner),
        spot.outline.style(&pal),
        pal.glyphs,
        scroll,
        || {
            if live {
                Scrolls::Blocks(rows.iter().map(|row| row.shown().line).collect())
            } else {
                Scrolls::Lines(spot.pinned)
            }
        },
    );
    let hits = TextHits {
        area: Rect {
            x: inner.x + gutter as u16,
            width: inner.width.saturating_sub(gutter as u16),
            ..inner
        },
        scroll_x,
        rows: rows
            .iter()
            .skip(top)
            .take(height)
            .map(|row| (row.shown().line, row.raw_line().is_some()))
            .collect(),
        page: false,
    };

    if focused {
        // Place the real terminal cursor, so it blinks where the user expects.
        // It is always in a raw block, so the column arithmetic is the plain
        // one: display width of the text before it, less the horizontal
        // scroll.
        let line = ed.lines().get(cur_line).map(String::as_str).unwrap_or("");
        // Columns, not characters: a tab was drawn as the spaces that reach
        // its stop, so the cursor has to be counted the same way or it blinks
        // somewhere the text is not.
        let vis = tabs::column(line, cur_col, tab_width).saturating_sub(scroll_x);
        let x = inner.x + gutter as u16 + vis as u16;
        let y = match cursor_row {
            Some(r) => inner.y + r as u16,
            None if live => return Some(hits),
            None => inner.y + (cur_line.saturating_sub(scroll_y)) as u16,
        };
        if x < inner.x + inner.width && y < inner.y + inner.height {
            f.set_cursor_position((x, y));
        }
    }
    Some(hits)
}

/// The numbers beside a file's lines, and the marks of what has changed in
/// them: the same beside every kind of file, see the module docs.
pub(super) struct Numbers {
    /// How wide they are, the marks' column with them. Nothing with
    /// `line_numbers` off.
    pub width: usize,
    marks: Option<Arc<Vec<LineMark>>>,
}

impl Numbers {
    /// Those of the file open at `path`, wide enough for its last.
    pub(super) fn of(app: &mut App, path: &Path) -> Self {
        let lines = app.buffers.get(path).map_or(0, Editor::line_count);
        if !app.config.line_numbers {
            return Self {
                width: 0,
                marks: None,
            };
        }
        Self {
            width: digits(lines).max(2) + 1,
            marks: app.line_marks(path),
        }
    }

    /// How the file's lines have to be laid out beside them: a row each, or,
    /// with none to stand beside, as reads best.
    pub(super) fn layout(&self) -> Layout {
        if self.width > 0 {
            Layout::Lines
        } else {
            Layout::Page
        }
    }

    /// What goes in front of a row: the number of the line that begins on it,
    /// or a blank, and the line's mark. `next` is what the row under it shows,
    /// and `here` whether the cursor is on the line.
    pub(super) fn beside(
        &self,
        shown: Shown,
        next: Option<Shown>,
        here: bool,
        pal: Palette,
    ) -> Vec<Span<'static>> {
        if self.width == 0 {
            return Vec::new();
        }
        let w = self.width - 1;
        let number = if shown.begins {
            format!("{:>w$}", shown.line + 1)
        } else {
            " ".repeat(w)
        };
        let ends = next.is_none_or(|next| next.line != shown.line);
        let lane = self
            .marks
            .as_ref()
            .and_then(|marks| marks.get(shown.line))
            .map_or(Lane::Blank, |mark| Lane::of(mark, shown.begins, ends));
        vec![
            Span::styled(number, if here { pal.text } else { pal.dim }),
            lane.span(pal),
        ]
    }
}

/// What is drawn between a line's number and its text, see the module docs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lane {
    Blank,
    Added,
    Modified,
    /// Lines were taken out just below this one.
    DeletedBelow,
    /// Lines were taken out just above this one, the first.
    DeletedAbove,
}

impl Lane {
    /// The mark of a line, on one of the rows it is drawn as: the one it
    /// `begins` on, the one it `ends` on, or both, or neither. Changed, it is
    /// marked down the side of them all.
    fn of(mark: &LineMark, begins: bool, ends: bool) -> Self {
        match mark.change {
            Change::Added => Lane::Added,
            Change::Modified => Lane::Modified,
            Change::Same if mark.deleted_below && ends => Lane::DeletedBelow,
            Change::Same if mark.deleted_above && begins => Lane::DeletedAbove,
            Change::Same => Lane::Blank,
        }
    }

    /// As it is drawn. With no colors to tell a new line from a changed one,
    /// each is the sign a diff gives it.
    fn span(self, pal: Palette) -> Span<'static> {
        let g = pal.glyphs;
        let plain = pal.colors == Colors::None;
        let (glyph, style) = match self {
            Lane::Blank => return Span::raw(" "),
            Lane::Added => (if plain { "+" } else { g.line_changed }, pal.line_added),
            Lane::Modified => (if plain { "~" } else { g.line_changed }, pal.line_modified),
            Lane::DeletedBelow => (
                if plain { "-" } else { g.line_deleted_below },
                pal.line_deleted,
            ),
            Lane::DeletedAbove => (
                if plain { "-" } else { g.line_deleted_above },
                pal.line_deleted,
            ),
        };
        Span::styled(glyph, style)
    }
}

/// One drawn row of a markdown buffer being edited.
enum Row {
    /// A source line, drawn raw: the block the cursor is in.
    Raw(usize),
    /// A row of a formatted block, and which line of the note it shows.
    Made {
        shown: Shown,
        content: Line<'static>,
        /// The links drawn on it: the columns each covers, and where it goes.
        links: Vec<(std::ops::Range<u16>, markdown::Target)>,
    },
}

impl Row {
    /// Which source line this row shows, and whether it begins here.
    fn shown(&self) -> Shown {
        match self {
            Row::Raw(n) => Shown {
                line: *n,
                begins: true,
            },
            Row::Made { shown, .. } => *shown,
        }
    }

    fn raw_line(&self) -> Option<usize> {
        match self {
            Row::Raw(n) => Some(*n),
            Row::Made { .. } => None,
        }
    }
}

/// Lay a markdown buffer out for editing: every block formatted except the one
/// the cursor is in, which is shown as it was typed.
///
/// This is the Obsidian trick, and the reason it works is that a block is the
/// unit of both. Formatting is a property of the whole block (a fence, a
/// table, a list) so showing "the line under the cursor" raw and the rest of
/// its block formatted would render half-syntax. The cursor unformats what it
/// is inside, and the moment it leaves, the block comes back.
///
/// Returns the rows and the index of the first one to draw. Rows are built for
/// the whole buffer, then a window is chosen: the drawn height of a block is
/// not known until it is rendered, so there is nothing to scroll by until the
/// layout exists. [`FORMAT_LIMIT`] is what keeps that affordable.
///
/// The window is anchored where the last frame left it: a source line and a
/// number of rows down it (`scroll_rows`), since a pane can begin part way down
/// a line that goes on for several. A line is there whether its block is raw or
/// formatted, so the text stays put as the cursor goes in and out of it.
fn live_rows(
    app: &App,
    path: &std::path::Path,
    (width, height): (usize, usize),
    (scroll_y, scroll_rows): (usize, usize),
    cur_line: usize,
    marked: &[(usize, usize)],
    layout: Layout,
) -> (Vec<Row>, usize) {
    let ed = &app.buffers[path];
    let mut rows: Vec<Row> = Vec::new();
    let mut cursor_row = 0;
    let labels = markdown::link_labels(ed.lines());

    for b in markdown::blocks(ed.lines()) {
        let touches = |&(first, last): &(usize, usize)| first < b.end && last >= b.start;
        if b.contains(cur_line) || marked.iter().any(touches) {
            for n in b.start..b.end {
                if n == cur_line {
                    cursor_row = rows.len();
                }
                rows.push(Row::Raw(n));
            }
            continue;
        }
        let made = block_rows(
            app,
            &ed.lines()[b.start..b.end],
            width,
            &labels,
            b.start == 0,
            layout,
        );
        for (i, (content, shown)) in made.rows.into_iter().zip(made.lines).enumerate() {
            let links = made
                .spots
                .iter()
                .filter(|s| s.row == i)
                .map(|s| (s.cols.clone(), s.target.clone()))
                .collect();
            rows.push(Row::Made {
                shown: Shown {
                    line: b.start + shown.line,
                    ..shown
                },
                content,
                links,
            });
        }
    }

    // Where the line the pane began at is now, and as far down it as it was;
    // from there the cursor has to be pulled into view.
    let line = |row: usize| rows.get(row).map(|r| r.shown().line);
    let mut top = rows
        .iter()
        .position(|row| row.shown().line >= scroll_y)
        .unwrap_or(0);
    if line(top) == Some(scroll_y) {
        let down = (1..=scroll_rows)
            .take_while(|&n| line(top + n) == Some(scroll_y))
            .count();
        top += down;
    }
    if cursor_row < top {
        top = cursor_row;
    } else if height > 0 && cursor_row >= top + height {
        top = cursor_row + 1 - height;
    }
    (rows, top)
}

/// The runs of lines, first and last, that a selection runs over or another
/// cursor is on: in a note, the blocks that have to stay raw for the marks
/// to be drawn on them.
fn marked_lines(ed: &Editor) -> Vec<(usize, usize)> {
    if ed.anchor.is_none() && ed.others.is_empty() {
        return Vec::new();
    }
    ed.cursors()
        .into_iter()
        .map(|(pos, sel)| sel.map_or((pos.line, pos.line), |(a, b)| (a.line, b.line)))
        .collect()
}

/// What is selected on the lines being drawn, and where the cursors other
/// than the terminal's own are on them, see the module docs.
struct Marks {
    lines: HashMap<usize, LineMarks>,
}

/// The marks on one line.
#[derive(Default)]
struct LineMarks {
    /// The ranges of characters selected, end not included, an end one past
    /// the line's last character taking in its line break.
    selected: Vec<(usize, usize)>,
    /// The columns other cursors are at.
    carets: Vec<usize>,
}

impl Marks {
    /// The marks on `shown`, the raw lines about to be drawn, first to last.
    fn of(ed: &Editor, shown: &[usize]) -> Self {
        let mut lines: HashMap<usize, LineMarks> = HashMap::new();
        let (Some(&first), Some(&last)) = (shown.first(), shown.last()) else {
            return Self { lines };
        };
        if ed.anchor.is_none() && ed.others.is_empty() {
            return Self { lines };
        }
        let main = ed.pos();
        for (pos, sel) in ed.cursors() {
            if pos != main && (first..=last).contains(&pos.line) {
                lines.entry(pos.line).or_default().carets.push(pos.col);
            }
            let Some((a, b)) = sel else {
                continue;
            };
            for n in a.line.max(first)..=b.line.min(last) {
                let from = if n == a.line { a.col } else { 0 };
                let to = if n == b.line {
                    b.col
                } else {
                    ed.lines()[n].chars().count() + 1
                };
                if to > from {
                    lines.entry(n).or_default().selected.push((from, to));
                }
            }
        }
        Self { lines }
    }

    /// Line `n`'s highlighted `pieces`, with its marks drawn on them.
    fn apply(&self, n: usize, pieces: &[(Style, String)], pal: Palette) -> Vec<(Style, String)> {
        let Some(LineMarks { selected, carets }) = self.lines.get(&n) else {
            return pieces.to_vec();
        };
        let len: usize = pieces.iter().map(|(_, t)| t.chars().count()).sum();
        // One cell past the end, when a cursor or a line break needs it.
        let past = selected.iter().any(|&(_, to)| to > len) || carets.contains(&len);
        let end = (pal.text, " ".to_string());
        let mut out: Vec<(Style, String)> = Vec::new();
        let mut i = 0;
        for (style, text) in pieces.iter().chain(past.then_some(&end)) {
            for c in text.chars() {
                let chosen = selected.iter().any(|&(a, b)| (a..b).contains(&i));
                let st = match (chosen, carets.contains(&i)) {
                    (false, false) => *style,
                    (true, false) => style.patch(pal.selection),
                    (false, true) => style.add_modifier(Modifier::REVERSED),
                    // A cursor inside a selection drawn reversed is the gap
                    // in it; in one drawn some other way, it is reversed.
                    (true, true) if pal.selection.add_modifier.contains(Modifier::REVERSED) => {
                        *style
                    }
                    (true, true) => style.patch(pal.selection).add_modifier(Modifier::REVERSED),
                };
                match out.last_mut() {
                    Some((last, text)) if *last == st => text.push(c),
                    _ => out.push((st, c.to_string())),
                }
                i += 1;
            }
        }
        out
    }
}

/// One block of a note, formatted, from the cache when it has not changed.
///
/// Every frame lays the whole note out, because the height of a block is not
/// known until it is formatted. Formatting each block again, its code fences
/// highlighted from scratch, is what made a keystroke in a long note slow; a
/// block not being typed in is the same text at the same width as the frame
/// before, and so the same rows.
///
/// The note's link labels are part of what a block is drawn from, so they
/// are part of the key: a definition added further down turns `[spec][1]`
/// into a link.
fn block_rows(
    app: &App,
    lines: &[String],
    width: usize,
    labels: &[(String, String)],
    top: bool,
    layout: Layout,
) -> markdown::Rendered {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    lines.hash(&mut h);
    width.hash(&mut h);
    labels.hash(&mut h);
    top.hash(&mut h);
    layout.hash(&mut h);
    let key = h.finish();
    if let Some(made) = app.block_rows.borrow().get(&key) {
        return made.clone();
    }
    let made = markdown::render_block(
        lines,
        width,
        &app.palette,
        &app.highlighter,
        labels,
        top,
        layout,
    );
    let mut cache = app.block_rows.borrow_mut();
    // Kept from growing without end as text is typed and deleted: whatever
    // is on screen is back in a frame.
    if cache.len() >= 4096 {
        cache.clear();
    }
    cache.insert(key, made.clone());
    made
}

/// The columns of `text` that each of `links` covers, for those that begin before
/// column `edge`. They come in the order they are in, and each is counted on from
/// where the one before begins, as it can be inside of it: a line can be a whole
/// file, with a thousand of them.
pub(super) fn columns(
    text: &str,
    links: Vec<(std::ops::Range<usize>, markdown::Target)>,
    edge: usize,
    tab_width: usize,
) -> Vec<(std::ops::Range<usize>, markdown::Target)> {
    let mut out = Vec::new();
    let (mut byte, mut col) = (0, 0);
    for (bytes, target) in links {
        let start = tabs::reach(&text[byte..bytes.start], col, tab_width);
        if start >= edge {
            break;
        }
        (byte, col) = (bytes.start, start);
        out.push((start..tabs::reach(&text[bytes], start, tab_width), target));
    }
    out
}

/// One line's styled pieces, as much of them as fits between column
/// `scroll_x` and `scroll_x + width`.
///
/// Tabs become spaces as they are reached, each from the column the text
/// before it got to, since a tab's width is where it sits. Everything is
/// measured in columns, the way `scroll_x` and the cursor are, a grapheme
/// cluster at a time the way ratatui draws: a wide character cut by the left
/// edge shows as the spaces of its visible half, so nothing after it shifts,
/// and one that would cross the right edge is left off.
pub(super) fn clip_pieces<'a>(
    pieces: &[(Style, String)],
    scroll_x: usize,
    width: usize,
    pal: Palette,
    tab_width: usize,
) -> Vec<Span<'a>> {
    let end = scroll_x + width;
    let mut out = Vec::new();
    let mut col = 0usize;
    'pieces: for (style, text) in pieces {
        let text = tabs::expand(text, tab_width, col);
        let mut shown = String::new();
        for g in tabs::clusters(&text) {
            let at = col;
            col += tabs::cluster_width(g);
            if col <= scroll_x {
                continue;
            }
            if col > end {
                if !shown.is_empty() {
                    out.push(Span::styled(shown, *style));
                }
                break 'pieces;
            }
            if at < scroll_x {
                shown.extend(std::iter::repeat_n(' ', col - scroll_x));
            } else {
                shown.push_str(g);
            }
        }
        if !shown.is_empty() {
            out.push(Span::styled(shown, *style));
        }
    }
    if out.is_empty() {
        out.push(Span::styled(String::new(), pal.text));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_links_columns_are_the_same_counted_on_or_from_the_start() {
        let parts = [
            "[a](b)",
            "[",
            "](",
            ")",
            "[[c]]",
            "[[",
            "]]",
            "http://d.e",
            "https://f/",
            "!",
            "<",
            ">",
            " ",
            "\t",
            "g",
            "\u{e9}",
            "e\u{301}",
            "\u{6587}",
        ];
        let mut n = 7u64;
        let mut found = 0;
        for _ in 0..3000 {
            let mut line = String::new();
            for _ in 0..12 {
                n = n
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                line.push_str(parts[(n >> 33) as usize % parts.len()]);
            }
            let links = markdown::links_in(&line);
            let counted = columns(&line, links.clone(), usize::MAX, 4);
            assert_eq!(counted.len(), links.len());
            for ((cols, _), (bytes, _)) in counted.into_iter().zip(links) {
                let from_the_start = |b: usize| tabs::reach(&line[..b], 0, 4);
                let both = from_the_start(bytes.start)..from_the_start(bytes.end);
                assert_eq!(cols, both, "{line:?}");
                found += 1;
            }
        }
        assert!(found > 1000, "{found} links in all of that");
        // None is counted that begins past the edge.
        let line = "http://a.b http://c.d http://e.f";
        assert_eq!(columns(line, markdown::links_in(line), 11, 4).len(), 1);
        assert_eq!(columns(line, markdown::links_in(line), 12, 4).len(), 2);
    }
}
