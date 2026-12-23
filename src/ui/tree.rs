//! The browser pane, and the result list that drops down in front of it.
//!
//! Two scrolling lists with one highlighted row each, which is why they share
//! [`super::parts::highlight_row`] and differ mostly in what a row says. The
//! results scroll with [`super::parts::keep_visible`]; the tree keeps its own
//! offset, moved as little as keeps the cursor on screen. They no longer share
//! a rectangle: the tree keeps its pane and the results drop down above both
//! panes, pushing them down, so a search never costs you sight of where you
//! are.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use super::parts::{
    Outline, highlight_row, highlight_row_in, keep_visible, mark_query, pane, scrollbar,
};

use crate::app::{App, Bar, Focus, Mode, Scroll, Scrolls};
use crate::git::Mark;
use crate::text::search::{self, HitKind, Matcher};
use crate::text::tabs;

/// The project tree. Draws a window of `app.rows` around the cursor.
///
/// Scrolling is resolved here; this is one of the three sanctioned mutations
/// (see the module docs): `tree_scroll` is nudged the minimum needed to keep
/// the selected row on screen, so the list stays still while the cursor moves
/// within the visible region. `last_tree_height` is recorded for the key
/// handler's page-up/page-down.
pub(super) fn draw_tree(f: &mut Frame, app: &mut App, area: Rect) {
    let pal = app.palette;
    let outline = Outline::of(
        app.focus == Focus::Tree && matches!(app.mode, Mode::Normal | Mode::Help(_)),
        app.entered,
    );
    // The cursor's row is reversed only with the keyboard in the browser.
    let focused = outline == Outline::Entered;
    let title = vec![
        Span::raw(" "),
        Span::styled("BROWSER", outline.title(&pal)),
        Span::raw(" "),
    ];
    let inner = pane(f, area, title, outline, app);
    app.last_tree_inner = Some(inner);

    let height = inner.height as usize;
    app.last_tree_height = height;
    if height == 0 || inner.width == 0 {
        return;
    }

    if app.selected < app.tree_scroll {
        app.tree_scroll = app.selected;
    } else if app.selected >= app.tree_scroll + height {
        app.tree_scroll = app.selected + 1 - height;
    }
    app.tree_scroll = app.tree_scroll.min(app.rows.len().saturating_sub(height));

    let (open, closed, leaf) = app.tree_markers();
    let width = inner.width as usize;
    let mut lines: Vec<Line> = Vec::with_capacity(height);
    for (i, row) in app
        .rows
        .iter()
        .enumerate()
        .skip(app.tree_scroll)
        .take(height)
    {
        // Every arrow is drawn in the text color. An arrow says what a row
        // *is* (you are inside here, this is shut) which is part of reading
        // the row rather than chrome around it, and arrows in two weights
        // read as two kinds of importance that do not exist. The selected row
        // inverts as one piece (see [`highlight_row`]), so its arrow comes
        // out dark against the highlight without needing a color of its own.
        // The indent is the same weight for the same reason: it is spaces, and
        // the row is one thing.
        let marker = if row.is_dir {
            if row.expanded { open } else { closed }
        } else {
            leaf
        };
        let name_style = if row.unreadable {
            pal.dim
        } else if row.is_dir {
            pal.directory
        } else {
            pal.text
        };
        // What git says about it, in its color, over the weight a folder
        // already has.
        let tint = app
            .coloring
            .marks
            .of(&row.path, row.is_dir)
            .map(|mark| match mark {
                Mark::Modified => pal.git_modified,
                Mark::Added => pal.git_added,
                Mark::Ignored => pal.git_ignored,
                Mark::Conflict => pal.git_conflict,
            });
        let name_style = name_style.patch(tint.unwrap_or_default());
        let mut spans = vec![
            Span::styled("  ".repeat(row.depth), pal.text),
            Span::styled(marker, pal.text),
            Span::styled(row.name.clone(), name_style),
        ];
        if app.dirty_here_or_below(&row.path) {
            spans.push(Span::styled(" *", pal.marker));
        }
        if i == app.selected {
            highlight_row_in(&mut spans, width, pal, focused, tint);
        }
        lines.push(Line::from(spans));
    }
    f.render_widget(Paragraph::new(lines), inner);
    let scroll = Scroll {
        total: app.rows.len(),
        shown: height,
        at: app.tree_scroll,
    };
    scrollbar(
        f,
        &mut app.last_scrollbars,
        (area, inner),
        outline.style(&pal),
        pal.glyphs,
        scroll,
        || Scrolls::Browser,
    );
}

/// The most of the panes a dropped-down result list is allowed to take.
///
/// A third, so what you are searching *from* stays on screen. The list is a
/// way of aiming at a place in the project; one that fills the window is one
/// you are reading instead.
const RESULTS_SHARE: u16 = 3;

/// How tall the result list wants to be inside `area`.
///
/// As tall as the list itself, up to that share of the window, and never so
/// short there is no room for a row between the borders. Lives here rather
/// than inside [`draw_results`] because the answer decides the layout, and the
/// layout has to be settled before anything is drawn into it.
pub(super) fn results_height(area: Rect, hits: usize) -> u16 {
    let wanted = hits.max(1).saturating_add(2).min(u16::MAX as usize) as u16;
    wanted
        .min((area.height / RESULTS_SHARE).max(3))
        .min(area.height)
}

/// Search results, dropped down from the top of the panes.
///
/// A window of its own rather than a pane in place of the browser: the tree
/// stays beside you and the file keeps showing the highlighted hit with the
/// match marked in it, so stepping through results moves you around the
/// project without taking the project off screen.
///
/// It pushes the panes down instead of covering them, which costs a few rows
/// and buys their titles and their top lines: a list that hides the thing it
/// is pointing at is answering the wrong half of the question.
///
/// Full width for the same reason it used to want the tree's place: a result
/// line carries a path, a line number and a snippet, and there is no
/// filename-width version of that worth reading.
///
/// Note that scrolling is computed into a local, not written back to `b`: the
/// bar is borrowed immutably here, and the offset is cheap to recompute each
/// frame.
///
/// Returns where the results were drawn, and how far down the list the first
/// one shown is, for the mouse.
pub(super) fn draw_results(f: &mut Frame, app: &App, area: Rect, b: &Bar) -> Option<(Rect, usize)> {
    let pal = app.palette;
    let tab_width = app.config.tab_width;
    let title = vec![
        Span::raw(" "),
        Span::styled(
            format!(
                "{} MATCH{}{}",
                b.results.len(),
                if b.results.len() == 1 { "" } else { "ES" },
                if b.searching() { " SO FAR" } else { "" }
            ),
            pal.text.add_modifier(Modifier::BOLD),
        ),
        Span::raw(" "),
    ];
    let inner = pane(f, area, title, Outline::Picked, app);
    let height = inner.height as usize;
    if height == 0 || inner.width == 0 {
        return None;
    }

    if b.results.is_empty() {
        // A query between slashes is a pattern, and one that does not read
        // as one finds nothing for a reason worth saying.
        let msg = match search::pattern_error(&b.input) {
            Some(why) => why,
            None if b.searching() => "searching".into(),
            None if b.searched => "no matches".into(),
            None => "type to search names and contents, or /a pattern/".into(),
        };
        f.render_widget(
            Paragraph::new(Line::from(Span::styled(msg, pal.dim))),
            inner,
        );
        return None;
    }

    // Keep the highlighted result on screen, from the top until it has to
    // move. Recomputed rather than remembered: the list is rebuilt on every
    // keystroke anyway, so there is no offset worth carrying between frames.
    let scroll = keep_visible(b.selected, height, b.results.len());

    let root = app.root().to_path_buf();
    let width = inner.width as usize;
    let query = Matcher::new(&b.input);
    let mut lines: Vec<Line> = Vec::with_capacity(height);
    for (i, hit) in b.results.iter().enumerate().skip(scroll).take(height) {
        // Forward slashes, whatever the platform: the commands write paths
        // this way, wikilinks are written this way, and one program showing
        // the same path two ways is one program too many.
        let rel = hit
            .path
            .strip_prefix(&root)
            .unwrap_or(&hit.path)
            .to_string_lossy()
            .replace('\\', "/");
        let mut spans = match hit.kind {
            HitKind::Name => vec![
                Span::styled("name ", pal.dim),
                Span::styled(rel, pal.text.add_modifier(Modifier::BOLD)),
            ],
            HitKind::Content => vec![Span::styled(format!("{}:{} ", rel, hit.line + 1), pal.dim)],
        };
        if hit.kind == HitKind::Content {
            // A raw tab is a cell holding nothing, so `x := 1\t// TODO` would
            // read as one word run into the next.
            let text = vec![Span::styled(
                tabs::expand(&hit.text, tab_width, 0).into_owned(),
                pal.text,
            )];
            match &query {
                Some(q) => spans.extend(mark_query(text, q)),
                None => spans.extend(text),
            }
        }
        if i == b.selected {
            highlight_row(&mut spans, width, pal, true);
        }
        lines.push(Line::from(spans));
    }
    f.render_widget(Paragraph::new(lines), inner);
    Some((inner, scroll))
}
