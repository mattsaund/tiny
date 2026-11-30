//! The update question: a newer tiny is out, and do you want it now.
//!
//! Every other yes-or-no in tiny is asked on the status line, because it is
//! about something you just did and you are already looking there. This one
//! arrives on its own, about nothing you did, so it gets a window in the middle
//! of the screen: the only place sure to be seen.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph};
use unicode_width::UnicodeWidthStr;

use super::parts::centered;

use crate::app::App;

/// How many cells are between one key of the question and the next.
const KEY_GAP: usize = 3;

/// Draw the question for `version`, centered over whatever is on screen.
pub(super) fn draw_update(f: &mut Frame, app: &App, area: Rect, version: &str) {
    let pal = app.palette;
    let lines = [
        format!("tiny has been updated to version {version},"),
        "would you like to update now?".to_string(),
    ];
    // What each key does, a no being for good and Esc for later.
    let keys = [("y", "yes"), ("n", "no, never ask"), ("Esc", "later")];
    let keys_w = keys
        .iter()
        .map(|(k, what)| k.width() + 1 + what.width())
        .sum::<usize>()
        + KEY_GAP * (keys.len() - 1);
    let text_w = lines
        .iter()
        .map(|l| l.width())
        .chain([keys_w])
        .max()
        .unwrap_or(0);
    // Two cells of air on either side of the text, and the border.
    let popup = centered(area, text_w as u16 + 6, 7);
    f.render_widget(Clear, popup);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_set(pal.glyphs.border)
        .border_style(pal.border_focus)
        .title(Line::from(Span::styled(
            " Update ",
            pal.text.add_modifier(Modifier::BOLD),
        )));
    let inner = block.inner(popup);
    f.render_widget(block, popup);

    let mut body: Vec<Line> = vec![Line::from("")];
    body.extend(
        lines
            .iter()
            .map(|l| Line::from(Span::styled(format!("  {l}"), pal.text))),
    );
    body.push(Line::from(""));
    let mut answers = vec![Span::raw("  ")];
    for (i, (key, what)) in keys.iter().enumerate() {
        if i > 0 {
            answers.push(Span::raw(" ".repeat(KEY_GAP)));
        }
        answers.push(Span::styled(*key, pal.text.add_modifier(Modifier::BOLD)));
        answers.push(Span::styled(format!(" {what}"), pal.dim));
    }
    body.push(Line::from(answers));
    f.render_widget(Paragraph::new(body), inner);
}
