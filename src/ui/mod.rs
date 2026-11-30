//! All drawing, one file per pane.
//!
//! The split from `app` is deliberate: `app` never touches ratatui types
//! beyond styles, and nothing in here changes state except what is listed
//! below, all of which cannot be worked out until the pane size is known.
//!
//! # Where each pane lives
//!
//! [`draw`] is the entry point. It decides the layout and hands each
//! rectangle to the module that fills it:
//!
//! ```text
//! draw                                        (here)
//!  ├─ draw_bar / draw_status                   bar.rs
//!  ├─ draw_map            the whole screen     map.rs   → ink.rs
//!  ├─ draw_source         the whole screen     source.rs
//!  ├─ draw_results       dropped down from the top     tree.rs
//!  └─ the browser, and the panes beside it
//!      ├─ draw_tree                             tree.rs
//!      ├─ draw_pinned     each pane without the keyboard  preview.rs
//!      ├─ draw_terminal   the shell, under the panes        term.rs
//!      └─ draw_preview                         preview.rs
//!           ├─ draw_reading   rendered, no cursor in it
//!           ├─ draw_editor    the file with the real cursor   editor.rs
//!           └─ draw_media     what a picture or a video is
//!  └─ overlays, over whichever window is up
//!      ├─ draw_help                             help.rs
//!      ├─ draw_settings / draw_keybinds         settings.rs
//!      └─ draw_update                           update.rs
//! ```
//!
//! [`parts`] holds what they all share: the border, the selected row, the
//! marking of a search hit, the small text helpers. A pane that disagrees with
//! another about how something looks has usually stopped calling through it.
//!
//! # `&mut App`, and why
//!
//! Most of these take `&mut App` even though drawing should be a pure read.
//! Some things genuinely cannot be worked out until the pane size is known,
//! and the pane size is only known here:
//!
//! - **Scroll offsets.** The key handler that moved a cursor has no idea how
//!   tall the pane is, and the answer changes on every terminal resize: the
//!   browser's, the editor's, the git list's, the help's.
//! - **What was drawn where.** Pane heights for paging, and the columns each
//!   pane covered, so the mouse wheel can tell which one it is over.
//! - **`preview_len`.** How far the preview can scroll depends on how many
//!   lines the content produced at *this* width, which means rendering it.
//! - **What drawing worked out, kept for the next frame.** The highlight
//!   cache (see [`crate::text::highlight::Resume`]) and a note's formatted
//!   blocks, each filled in by work that had to happen anyway.
//!
//! Everything else must stay read-only. If you find yourself wanting to set
//! application state from a draw function, it almost certainly belongs in
//! `app` instead.
//!
//! # Styling rules
//!
//! Every style comes from `app.palette`, and the shipped palette names no
//! color at all; meaning is carried by bold, dim, underline and reverse, so
//! tiny inherits the user's terminal theme. The exceptions are syntax
//! highlighting, whose colors come from the syntect theme by design, and the
//! git window's status letters and diff gutter, where the color is the code
//! (see `source`).
//!
//! Widths are measured with `unicode-width`, never `chars().count()`. A CJK
//! character is one character and two cells, and confusing the two is how
//! borders end up misaligned.

mod bar;
mod colors;
mod editor;
mod help;
mod ink;
mod map;
mod parts;
mod preview;
mod settings;
mod source;
mod term;
mod tree;
mod update;

use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};

use self::bar::{draw_bar, draw_status};
use self::help::draw_help;
use self::map::draw_map;
use self::preview::{draw_pinned, draw_preview};
use self::settings::{draw_keybinds, draw_settings};
use self::source::draw_source;
use self::term::draw_terminal;
use self::tree::{draw_results, draw_tree, results_height};
use self::update::draw_update;

use crate::app::{
    App, ConfirmKind, Divider, MIN_PANE_HEIGHT, MIN_PANE_WIDTH, Mode, Moves, TREE_WIDTH_MAX,
    TREE_WIDTH_MIN, Window,
};
use crate::config::Side;

/// Paint one frame. Called once per keypress by the event loop in `main`.
///
/// Overlays (help, settings) are drawn against the *full* screen area rather
/// than the main region, so they float above the panes, and over whichever
/// window is up, since every one of them can be opened from all three.
pub fn draw(f: &mut Frame, app: &mut App) {
    let area = f.area();

    // Rows: the bar at the top while it is open, the panes, the status line
    // at the bottom. Both used to be settable at either end, which was two
    // settings to describe a window everyone left alone, and a bar that could
    // be anywhere is a bar you have to look for.
    let bar_h = match app.mode {
        Mode::Bar(_) => bar::bar_height(app),
        _ => 0,
    };
    // What this frame puts where, for the mouse, written as it is drawn:
    // nothing from the last one may be left over to be clicked on.
    app.last_panes.clear();
    app.last_tree_inner = None;
    app.last_bar_area = None;
    app.last_results = None;
    app.last_map_boxes.clear();
    app.last_term_inner = None;
    app.git.list_hits.clear();
    app.git.diff_area = None;
    app.last_dividers.clear();
    app.last_links.clear();
    app.last_scrollbars.clear();
    // Set again by any pane this frame draws from a guess.
    app.colors_behind = false;
    let [bar_row, main, status_row] = Layout::vertical([
        Constraint::Length(bar_h),
        Constraint::Min(3),
        Constraint::Length(1),
    ])
    .areas(area);
    if bar_h > 0 {
        draw_bar(f, app, bar_row);
        app.last_bar_area = Some(bar_row);
    }
    draw_status(f, app, status_row);

    // Two of the three windows take the whole pane and answer for themselves.
    match app.window {
        Window::Map => draw_map(f, app, main),
        Window::Source => draw_source(f, app, main),
        Window::Main => draw_main(f, app, main),
    }
    draw_overlay(f, app, area);
    // Last, over everything: the frame in what the terminal can show.
    colors::fit(f.buffer_mut(), app.palette.colors, app.host.faint);
}

/// What is layered over the window: help, settings, keybinds, and the update
/// question.
fn draw_overlay(f: &mut Frame, app: &mut App, area: ratatui::layout::Rect) {
    let pal = app.palette;
    match &app.mode {
        Mode::Help(scroll) => {
            let scroll = *scroll;
            let shown = draw_help(f, app, area, &pal, scroll);
            app.mode = Mode::Help(shown);
        }
        Mode::Settings(s) => draw_settings(f, app, area, s),
        Mode::Keybinds(kb) => draw_keybinds(f, app, area, kb),
        Mode::Confirm(c) => {
            if let ConfirmKind::Update { version, .. } = &c.kind {
                draw_update(f, app, area, version);
            }
        }
        _ => {}
    }
}

/// The browser and the file, with search results dropped down over them while
/// a search is open.
fn draw_main(f: &mut Frame, app: &mut App, main: ratatui::layout::Rect) {
    // Results drop down from the top of the panes, pushing them down rather
    // than covering them. What you are searching *from* stays on screen (the
    // browser beside you, the file behind the list with the match marked in
    // it) so a search is laid over your place in the project rather than
    // standing in for it.
    let (main, results) = match &app.mode {
        Mode::Bar(b) if !b.is_command() => {
            let h = results_height(main, b.results.len());
            let [results, rest] =
                Layout::vertical([Constraint::Length(h), Constraint::Min(3)]).areas(main);
            (rest, draw_results(f, app, results, b))
        }
        _ => (main, None),
    };
    app.last_results = results;

    // The least room the panes need, each at least as big as a pane may be
    // split into, so no line moved by the mouse can squeeze one smaller.
    let least = |stacked: bool, each: u16| {
        app.split
            .as_ref()
            .map_or(each, |s| s.layout.least(stacked, each))
    };
    let (panes_w, panes_h) = (
        least(false, MIN_PANE_WIDTH).max(12),
        least(true, MIN_PANE_HEIGHT),
    );

    // The browser keeps whatever share of the width it was last given:
    // `<` and `>` move it, dragging its edge does too, and `Ctrl+T` takes it
    // away entirely.
    let (side_area, preview_area) = if app.tree_hidden {
        (None, main)
    } else {
        let side_w = ((main.width as f32) * app.config.browser_width).round() as u16;
        let side_w = side_w.clamp(14, main.width.saturating_sub(12).max(14));

        let (left, right) = match app.config.tree_side {
            Side::Left => (Constraint::Length(side_w), Constraint::Min(10)),
            Side::Right => (Constraint::Min(10), Constraint::Length(side_w)),
        };
        let panes = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([left, right])
            .split(main);
        let right = app.config.tree_side == Side::Right;
        let (side, rest) = if right {
            (panes[1], panes[0])
        } else {
            (panes[0], panes[1])
        };
        // How wide its edge may make it: what the keys allow, and no wider
        // than leaves the panes their room.
        let w = f32::from(main.width);
        let lo = ((w * TREE_WIDTH_MIN).ceil() as u16).max(14);
        let hi = ((w * TREE_WIDTH_MAX) as u16).min(main.width.saturating_sub(panes_w));
        let (at, range) = if right {
            (
                side.x,
                (
                    main.right().saturating_sub(hi),
                    main.right().saturating_sub(lo),
                ),
            )
        } else {
            (rest.x, (main.x + lo, main.x + hi))
        };
        app.last_dividers.push(Divider::new(
            Moves::Browser { area: main, right },
            main,
            true,
            at,
            range,
        ));
        (Some(side), rest)
    };

    // Tell `app` where the tree ended up, so a mouse wheel can work out which
    // pane it is over. `None` while it is folded away.
    app.last_tree_cols = side_area.map(|a| (a.x, a.x + a.width));

    if let Some(side_area) = side_area {
        draw_tree(f, app, side_area);
    }

    // The terminal, under the panes, when there is one, as tall as the line
    // above it was last dragged to make it.
    app.last_term_area = None;
    let preview_area = if app.term.is_some() && preview_area.height >= 12 {
        let h = preview_area.height;
        let room = h.saturating_sub(panes_h).max(6);
        let tall = ((f32::from(h) * app.term_share).round() as u16).clamp(6, room);
        let [panes, term] =
            Layout::vertical([Constraint::Min(6), Constraint::Length(tall)]).areas(preview_area);
        app.last_dividers.push(Divider::new(
            Moves::Terminal { area: preview_area },
            preview_area,
            false,
            term.y,
            (preview_area.bottom() - room, preview_area.bottom() - 6),
        ));
        draw_terminal(f, app, term);
        panes
    } else {
        preview_area
    };

    // The panes, laid out as they were split. A window that has since become
    // too small for all of them shows the live pane alone, and the rest come
    // back when it grows again.
    let areas = app
        .split
        .as_ref()
        .map(|s| (s.live, s.layout.areas(preview_area)))
        .filter(|(_, areas)| {
            areas
                .iter()
                .all(|(_, r)| r.width >= MIN_DRAWN_WIDTH && r.height >= MIN_DRAWN_HEIGHT)
        });
    app.last_pinned.clear();
    let Some((live, areas)) = areas else {
        app.last_live_area = preview_area;
        return draw_preview(f, app, preview_area);
    };
    if let Some(split) = &app.split {
        for line in split
            .layout
            .lines(preview_area, MIN_PANE_WIDTH, MIN_PANE_HEIGHT)
        {
            let (area, across, at, range) = (line.area, !line.stacked, line.at, line.range);
            app.last_dividers
                .push(Divider::new(Moves::Panes(line), area, across, at, range));
        }
    }
    let live_area = areas
        .iter()
        .find(|(id, _)| *id == live)
        .map_or(preview_area, |(_, area)| *area);
    let pinned: Vec<(usize, Rect)> = areas.into_iter().filter(|(id, _)| *id != live).collect();
    // What each pane shows, so a pane can tell whether its file is drawn
    // again after it: drawing takes the mark of what was edited, and every
    // pane showing that file needs it.
    let shows: Vec<Option<std::path::PathBuf>> = pinned
        .iter()
        .map(|(id, _)| {
            let split = app.split.as_ref()?;
            let (_, pane) = split.pinned.iter().find(|(p, _)| p == id)?;
            pane.preview.path().map(std::path::Path::to_path_buf)
        })
        .collect();
    for (k, (id, area)) in pinned.iter().enumerate() {
        let again = shows[k].is_some()
            && (app.preview.path() == shows[k].as_deref() || shows[k + 1..].contains(&shows[k]));
        app.last_pinned.push((*id, *area));
        draw_pinned(f, app, *id, *area, again);
    }
    // The live pane last, so what it measures (its height, for paging) is
    // what the keys use.
    app.last_live_area = live_area;
    draw_preview(f, app, live_area);
}

/// The smallest a pane is drawn: below this, the window has become too small
/// for the panes it has, and only the one with the keyboard is drawn.
const MIN_DRAWN_WIDTH: u16 = 12;
const MIN_DRAWN_HEIGHT: u16 = 3;
