//! The two strips: the bar, and the status line.
//!
//! Neither knows where it is. [`super::draw`] hands each one its rows (the
//! bar at the top, one row, or two under a command; the status line at the
//! bottom) and they fill them.
//!
//! The bar is one field that is three things: a search when it starts with
//! anything, a command when it starts with the sigil, and the map's filter
//! when the map is the window behind it. It decides which keystroke by
//! keystroke rather than being opened in a mode, which is why there is only
//! one of it, and why there is no separate filter box on the map.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use unicode_width::UnicodeWidthStr;

use super::parts::split_at_char;

use crate::app::{App, ConfirmKind, Focus, GitFocus, Mode, Preview, Window};
use crate::config::keys::Action;
use crate::files::size;

/// The search line, or with a `*` in front, the command line.
///
/// Draws its own block cursor as a reversed span, because the terminal has
/// only one real cursor and the editor pane has a stronger claim on it.
pub(super) fn draw_bar(f: &mut Frame, app: &App, area: Rect) {
    let Mode::Bar(b) = &app.mode else { return };
    let pal = app.palette;
    // One bar, so the sigil is a readout rather than a mode you chose: it
    // follows what has been typed, and changes under you the moment the line
    // starts or stops with a `*`.
    let command = b.is_command();
    let sigil = if command { " * " } else { " / " };
    // The sigil is drawn as its own block, so the typed `*` is not shown a
    // second time, and the cursor has to shift back past it to match.
    let (text, cursor) = if command {
        (b.command(), b.cursor.saturating_sub(1))
    } else {
        (b.input.as_str(), b.cursor)
    };
    let (before, after) = split_at_char(text, cursor);

    // What Tab would fill in, shown in gray ahead of the cursor. Only at the
    // end of the line: in the middle of one it would read as text that is
    // already there rather than as an offer.
    let ghost = if command && b.cursor == b.input.chars().count() {
        crate::app::completion_for(
            b,
            app.tree.root_path(),
            app.config.hidden_files,
            &app.plugins.commands(),
            app.known_names(),
            &app.branch_names(),
        )
        .unwrap_or_default()
    } else {
        String::new()
    };

    // Pipes between the keys, the same as every other hint on screen.
    let hint = if command {
        "  Tab complete | Enter run | Esc close"
    } else if app.window == Window::Map {
        "  narrowing the map | Enter keep | Esc clear"
    } else if b.results.is_empty() {
        "  names and contents | * for a command | Esc close"
    } else {
        "  up/down pick | Enter jump | Esc close"
    };
    // The real cursor lives in the editor, so the bar draws its own: on the
    // next character of the line, or on the first character being offered when
    // there is nothing left of the line. Sitting it on a blank instead would
    // push the offer along by a space and break the word in half.
    let (cursor_char, ghost) = match (after.chars().next(), ghost.chars().next()) {
        (Some(c), _) => (c.to_string(), ghost),
        (None, Some(c)) => (c.to_string(), ghost.chars().skip(1).collect()),
        (None, None) => (" ".to_string(), String::new()),
    };
    let line = Line::from(vec![
        Span::styled(sigil, pal.text.add_modifier(Modifier::REVERSED)),
        Span::styled(before, pal.text),
        Span::styled(cursor_char, pal.text.add_modifier(Modifier::REVERSED)),
        Span::styled(after.chars().skip(1).collect::<String>(), pal.text),
        Span::styled(ghost, pal.dim),
        Span::styled(hint, pal.dim),
    ]);
    // Under a command, what Enter would do with it, or why it would not.
    // Read off the same plan Enter carries out, so the two cannot differ.
    let said = match &b.plan {
        Some(Ok(does)) => Some(Line::from(vec![
            Span::styled(format!("   {} ", pal.glyphs.continued), pal.dim),
            Span::styled(does.clone(), pal.text),
        ])),
        Some(Err(why)) => Some(Line::from(vec![
            Span::styled("   ? ", pal.dim),
            Span::styled(why.clone(), pal.marker),
        ])),
        None => None,
    };
    let lines: Vec<Line> = std::iter::once(line).chain(said).collect();
    f.render_widget(Paragraph::new(lines), area);
}

/// How many rows the bar wants: one for the line, and one more under a
/// command for what it would do.
pub(super) fn bar_height(app: &App) -> u16 {
    match &app.mode {
        Mode::Bar(b) if b.is_command() && b.plan.is_some() => 2,
        _ => 1,
    }
}

// ---- status line ----------------------------------------------------------

/// The status line: a question waiting for an answer, or the ordinary
/// message plus the keys that work where the keyboard is.
///
/// When the window is too narrow for everything, hints go first, one at a
/// time from the end, then the readout, so the line degrades gracefully
/// instead of wrapping or being clipped mid-word.
pub(super) fn draw_status(f: &mut Frame, app: &App, area: Rect) {
    let pal = app.palette;
    let line = match &app.mode {
        // The update question has a window of its own; under it, the line
        // only needs to say which keys answer it, and how.
        Mode::Confirm(c) if matches!(c.kind, ConfirmKind::Update { .. }) => Line::from(vec![
            Span::styled(" ! ", pal.marker.add_modifier(Modifier::REVERSED)),
            Span::styled(" y update now | n never ask again | Esc later", pal.marker),
        ]),
        Mode::Confirm(c) => Line::from(vec![
            Span::styled(" ! ", pal.marker.add_modifier(Modifier::REVERSED)),
            Span::styled(format!(" {}", c.message), pal.marker),
        ]),
        _ => {
            let hints = hints(app);
            let pos = position_readout(app);
            let room = area.width as usize;
            let mut spans = Vec::new();
            // Keys going into a recording is worth knowing about whatever the
            // status line has to say, so it gets a mark of its own.
            if app.is_recording() {
                spans.push(Span::styled(
                    " REC ",
                    pal.marker.add_modifier(Modifier::REVERSED),
                ));
            }
            // With nothing to say, the keys start where it would be said.
            spans.push(Span::raw(" "));
            if !app.status.is_empty() {
                spans.push(Span::styled(capitalized(&app.status), pal.text));
                spans.push(Span::raw("   "));
            }
            let used: usize = spans.iter().map(|s| s.content.width()).sum();
            // The first hints are the keys most worth knowing, and half of
            // one is none, so whole ones come off the end until the rest fit.
            let mut shown: Vec<&str> = hints.iter().map(String::as_str).collect();
            loop {
                let fits = shown.join(" | ");
                if fits.is_empty() || used + fits.width() + pos.width() + 3 < room {
                    spans.push(Span::styled(fits, pal.dim));
                    break;
                }
                shown.pop();
            }
            let used: usize = spans.iter().map(|s| s.content.width()).sum();
            if used + pos.width() + 1 < room {
                spans.push(Span::raw(" ".repeat(room - used - pos.width() - 1)));
                spans.push(Span::styled(pos, pal.dim));
            }
            Line::from(spans)
        }
    };
    f.render_widget(Paragraph::new(line).style(app.palette.text), area);
}

/// The words tiny's own messages open with. They get a capital on screen, as
/// a sentence does. Any other first word is a name, a file's or a branch's or
/// a setting's, and is spelled the way its owner spells it: `src already
/// exists` must not read as a folder called `Src`.
const OPENERS: &[&str] = &[
    "a",
    "added",
    "already",
    "asking",
    "back",
    "browser",
    "canceled",
    "cannot",
    "changes",
    "cloning",
    "closed",
    "committed",
    "copied",
    "could",
    "created",
    "cut",
    "delete",
    "deleted",
    "deleting",
    "fetching",
    "found",
    "hiding",
    "kept",
    "made",
    "merged",
    "moved",
    "no",
    "not",
    "nothing",
    "now",
    "only",
    "opened",
    "pasted",
    "played",
    "plugin",
    "publishing",
    "pulling",
    "pushing",
    "quit",
    "rebasing",
    "recorded",
    "redid",
    "refreshed",
    "renamed",
    "replaced",
    "reset",
    "save",
    "saved",
    "showing",
    "split",
    "staged",
    "started",
    "staying",
    "still",
    "stopped",
    "switched",
    "syncing",
    "that",
    "the",
    "there",
    "this",
    "too",
    "unchanged",
    "undid",
    "unknown",
    "unstaged",
    "wrote",
];

/// A status line with a capital to start it, when it starts with a word of
/// tiny's own, see [`OPENERS`].
fn capitalized(text: &str) -> String {
    let end = text
        .find(|c: char| !c.is_ascii_lowercase())
        .unwrap_or(text.len());
    let (word, rest) = text.split_at(end);
    // A whole word, and not a setting or a key being given a value.
    let whole = rest.is_empty()
        || rest.starts_with([' ', ',', ':', ';', '\u{2026}'])
        || rest.starts_with("...");
    if !whole || rest.starts_with(" = ") || !OPENERS.contains(&word) {
        return text.to_string();
    }
    format!("{}{}", word[..1].to_ascii_uppercase(), &text[1..])
}

/// The keys worth naming for what is on screen, the most useful first.
///
/// Read from the live keymap rather than written down here, so a rebinding
/// shows here too, and Windows' own paste key: a hint has to name the key
/// that will actually work, and one for an action with no key is left out.
/// Written out in full rather than as `^S`; this line is the first place most
/// people meet these keys, and a caret is a thing you have to already know.
///
/// They follow the screen, down to the row the cursor is on. What is worth
/// doing over a folder is not what is worth doing over a file, and Enter on a
/// staged change does not do what it does on one that is not.
fn hints(app: &App) -> Vec<String> {
    let key = |action, what: &str| Some((app.key_name(action), what.to_string()));
    let fixed = |keys: &str, what: &str| Some((keys.to_string(), what.to_string()));
    let on = |when: bool, hint: Option<(String, String)>| hint.filter(|_| when);
    let hints = match (&app.mode, app.window) {
        // These carry their own keys, along their bottom edge or beside what
        // is being typed, and saying them twice is just more to read.
        (Mode::Settings(_) | Mode::Keybinds(_) | Mode::Help(_) | Mode::Bar(_), _) => Vec::new(),
        (_, Window::Map) => vec![
            fixed("arrows", "move"),
            key(Action::Open, "open"),
            Some((map_kind_keys(app), "kinds".into())),
            key(Action::Bar, "filter"),
            key(Action::Refresh, "refresh"),
            key(Action::Back, "back"),
        ],
        // With no repository there is nothing but what can be done about it.
        (_, Window::Source) if app.git.error.is_some() => {
            let buttons = !app.git.buttons().is_empty();
            vec![
                on(buttons, fixed("arrows", "pick")),
                on(buttons, key(Action::Open, "press")),
                key(Action::Back, "back"),
            ]
        }
        (_, Window::Source) if !app.git.entered => vec![
            fixed("arrows", "pick"),
            key(Action::Open, "go in"),
            key(Action::Back, "leave"),
        ],
        (_, Window::Source) => match app.git.focus {
            GitFocus::Message => vec![
                key(Action::Save, "commit"),
                key(Action::Back, "put it down"),
            ],
            GitFocus::Diff => vec![fixed("up/down", "scroll"), key(Action::Back, "out")],
            GitFocus::Branches => {
                let branch = app.git.selected_branch();
                // Not itself: there is nothing to switch to, and it can
                // neither be deleted nor merged into itself.
                let other = branch.is_some_and(|b| !b.current);
                let here = branch.is_some_and(|b| !b.remote);
                vec![
                    on(other, key(Action::Open, "switch")),
                    on(branch.is_none(), key(Action::Open, "new branch")),
                    on(branch.is_some(), key(Action::BranchNew, "new")),
                    on(other, key(Action::BranchDelete, "delete")),
                    on(here, key(Action::BranchRename, "rename")),
                    on(other, key(Action::BranchMerge, "merge")),
                    key(Action::Back, "out"),
                ]
            }
            GitFocus::List => vec![
                on(app.git.on_the_buttons(), fixed("left/right", "pick")),
                key(Action::Open, app.git.enter_does()),
                on(app.git.current().is_some(), key(Action::SourceOpen, "open")),
                key(Action::Refresh, "refresh"),
                key(Action::Back, "out"),
            ],
        },
        // Picking a part: the arrows move the outline, and the bare keys
        // that are letters in a file are free.
        (_, Window::Main) if !app.entered => vec![
            fixed("arrows", "pick"),
            key(Action::Open, "go in"),
            key(Action::Bar, "search"),
            key(Action::Command, "command"),
            key(Action::Help, "help"),
            key(Action::Quit, "quit"),
        ],
        (_, Window::Main) => match app.focus {
            Focus::Tree => vec![
                enter_on_row(app).and_then(|what| key(Action::Open, what)),
                on(app.clipboard.is_some(), key(Action::Paste, "paste")),
                key(Action::Bar, "search"),
                key(Action::WindowSource, "git"),
                key(Action::WindowMap, "map"),
                key(Action::Help, "help"),
                key(Action::Back, "out"),
            ],
            Focus::Editor => {
                let panes = on(app.split.is_some(), key(Action::NextPane, "next pane"));
                let browser = on(app.tree_hidden, key(Action::ToggleTreePane, "browser"));
                let recording = on(app.is_recording(), key(Action::MacroRecord, "stop"));
                match app.active_buffer() {
                    // With text selected, or more cursors than one, what is
                    // worth knowing is what can be done with them, and how to
                    // let go.
                    Some(ed) if ed.has_selection() || !ed.others.is_empty() => vec![
                        recording,
                        key(Action::EditorCopy, "copy"),
                        key(Action::EditorCut, "cut"),
                        key(Action::Back, "let go"),
                    ],
                    Some(_) => vec![
                        recording,
                        key(Action::Save, "save"),
                        key(Action::EditorUndo, "undo"),
                        key(Action::EditorDeleteLine, "delete line"),
                        panes,
                        browser,
                        key(Action::Back, "out"),
                    ],
                    // The keyboard can be in a pane showing a picture or a
                    // folder, where none of those do anything.
                    None => vec![panes, browser, key(Action::Back, "out")],
                }
            }
            // Every other key is the shell's, so these are the ones worth
            // saying.
            Focus::Terminal => vec![
                key(Action::Back, "out"),
                key(Action::Terminal, "back"),
                fixed("exit", "closes it"),
            ],
        },
    };
    hints
        .into_iter()
        .flatten()
        .filter(|(keys, _)| !keys.is_empty())
        .map(|(keys, what)| format!("{keys} {what}"))
        .collect()
}

/// What Enter does to the row of the browser the cursor is on, if anything.
fn enter_on_row(app: &App) -> Option<&'static str> {
    let row = app.selected_row()?;
    match &app.preview {
        _ if row.is_dir && row.unreadable => None,
        _ if row.is_dir && row.expanded => Some("close"),
        _ if row.is_dir => Some("open"),
        Preview::Buffer { .. } => Some("edit"),
        // In the program the desktop has for it.
        Preview::Media { .. } => Some("open outside"),
        _ => None,
    }
}

/// The keys that turn the map's kinds of connection on and off: `1-4` as
/// shipped, and each of them if they are anything else.
fn map_kind_keys(app: &App) -> String {
    let keys: Vec<String> = [
        Action::MapWikilinks,
        Action::MapLinks,
        Action::MapCalls,
        Action::MapReferences,
    ]
    .into_iter()
    .map(|action| app.key_name(action))
    .filter(|key| !key.is_empty())
    .collect();
    match keys.join(" ").as_str() {
        "1 2 3 4" => "1-4".into(),
        other => other.into(),
    }
}

/// The right-hand end of the status line: how much disk the thing under the
/// cursor takes, and (while editing) where in the file the cursor is.
///
/// The size is there for every file and every folder, because "how big is
/// this" is a question you ask of anything you are looking at. What used to be
/// here was the cursor's number in the row list, which answered a question
/// nobody had: the cursor is already visible, and the rows are already
/// counted by the browser it sits in.
fn position_readout(app: &App) -> String {
    // Each window counts something different, and counting the browser's rows
    // while looking at another one is a number that means nothing.
    match app.window {
        Window::Source => match app.git.current() {
            Some((change, _)) => format!("{} ", change.code.word()),
            None => String::new(),
        },
        Window::Map => String::new(),
        Window::Main => {
            let size = app.cursor_size.map(size::human).unwrap_or_default();
            match app.active_buffer() {
                // While editing, both: the line and column move with every
                // keypress and the size hardly ever, so the steady number goes
                // on the outside where it will not be read as part of the one
                // that is moving.
                Some(ed) if app.editing() => {
                    let many = match (ed.others.len(), ed.selected_count()) {
                        (0, 0) => String::new(),
                        (0, n) => format!("{n} selected  "),
                        (n, _) => format!("{} cursors  ", n + 1),
                    };
                    format!(
                        "{many}{}:{}  {size} ",
                        ed.cursor_line + 1,
                        ed.cursor_col + 1
                    )
                }
                _ => format!("{size} "),
            }
        }
    }
}
