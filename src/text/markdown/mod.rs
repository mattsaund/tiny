//! Markdown -> styled terminal lines.
//!
//! pulldown-cmark gives us the event stream; this module turns it into wrapped,
//! styled `Line`s sized to the preview pane. Wrapping happens here rather than
//! via ratatui's `Paragraph` because each line carries per-span styling that a
//! naive re-wrap would smear.
//!
//! `[[wikilinks]]` are not CommonMark, so they are scanned out of text events
//! and styled separately.
//!
//! # Two entry points
//!
//! - [`render_linked`]: full markdown. The two top heading levels get a rule
//!   and the deeper ones fade, lists get bullets, tables get drawn, fenced
//!   code is syntax-highlighted via `highlight`. Where each link was drawn
//!   comes back with the lines, so a click on one can follow it.
//! - [`render_plain`]: `.txt` and friends. Wraps long lines and picks out
//!   wikilinks and URLs, and does nothing else. A `#` at the start of a line in
//!   a text file is a hash, not a heading; a plain-text file that silently
//!   reformatted itself would be a bug, not a feature.
//!
//! # Why wrapping is done by hand
//!
//! ratatui's `Paragraph` can wrap, but it wraps a finished `Line`, and by
//! then every span already carries its own style. Re-wrapping smears those
//! styles across the break, so a bolded word split over two lines loses its
//! bold on the second half. [`wrap()`](wrap::wrap) instead breaks the styled run into
//! style-carrying tokens and reassembles them, which is also what makes the
//! per-context indentation (list continuations, blockquote gutters) possible.
//!
//! # The rendering pipeline
//!
//! ```text
//! source ──▶ pulldown-cmark events ──▶ Renderer ──▶ Rendered
//!                                        │
//!                                        ├─ spans:       the inline run being built
//!                                        ├─ style_stack: nested emphasis/strong/link
//!                                        ├─ nest:        quotes, lists and items a line is in
//!                                        └─ out:         finished lines
//! ```
//!
//! The `Renderer` is a small state machine. Inline text accumulates into
//! `spans` until something block-level begins or ends, at which point `flush`
//! wraps it into `out`, behind whatever the containers it is in put in front
//! of each line, and clears it.
//!
//! Everything is measured in *display width* (`unicode-width`), not character
//! count, so CJK text and emoji do not overflow the pane.
//!
//! # A page, or line for line
//!
//! A note can be drawn as a page, its paragraphs filled to the width of the
//! pane, or line for line, with each line of the source beginning a row of its
//! own for its number to stand beside, see [`Layout`]. Either way every row
//! says which line it shows, see [`Shown`].
//!
//! # Where things are
//!
//! - here: the public entry points, and the block splitter that lets a
//!   document be rendered a piece at a time.
//! - [`mod@render`]: the state machine that turns pulldown-cmark's events into
//!   styled rows.
//! - [`mod@wrap`]: fitting those rows into the pane without smearing their
//!   styles.

#[cfg(test)]
mod testing;

mod render;
mod wrap;

use pulldown_cmark::{BrokenLink, CowStr, Options, Parser, TextMergeWithOffset};

use crate::text::tabs;
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthStr;

use self::render::Renderer;
use self::wrap::wrap;
use crate::config::Palette;
use crate::text::highlight::Highlighter;

/// Whether a path names a markdown file, by its extension in any case.
///
/// The one list of markdown's extensions: the editor and the commands that
/// look for headings both ask here, so a `.mdown` note is a note to both or
/// to neither.
pub fn is_markdown(path: &std::path::Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        ["md", "markdown", "mdown", "mkd"]
            .iter()
            .any(|m| e.eq_ignore_ascii_case(m))
    })
}

/// Split `text` into `(start, end, Option<target>)` runs. `None` marks plain
/// text; `Some(target)` marks a wikilink whose displayed range is start..end.
///
/// The offsets are byte offsets into `text`, so callers can slice directly.
/// Returned runs are contiguous and cover the whole string, which is what lets
/// callers rebuild the text by concatenating them without losing anything.
///
/// Scanning is done over raw bytes for the `[[` and `]]` markers, which is
/// safe because both are ASCII and cannot appear inside a multi-byte UTF-8
/// sequence. An unterminated `[[` is left as ordinary text.
pub(super) fn scan_wikilinks(text: &str) -> Vec<(usize, usize, Option<String>)> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    let mut plain_start = 0;
    while i + 1 < bytes.len() {
        if bytes[i] == b'['
            && bytes[i + 1] == b'['
            && let Some(close) = text[i + 2..].find("]]")
        {
            let inner_start = i + 2;
            let inner_end = inner_start + close;
            let inner = &text[inner_start..inner_end];
            // `[[target|alias]]`: the target is what the link goes to.
            let target = inner.split('|').next().unwrap_or(inner).trim();
            if !target.is_empty() {
                if plain_start < i {
                    out.push((plain_start, i, None));
                }
                out.push((i, inner_end + 2, Some(target.to_string())));
                i = inner_end + 2;
                plain_start = i;
                continue;
            }
        }
        i += 1;
    }
    if plain_start < text.len() {
        out.push((plain_start, text.len(), None));
    }
    out
}

/// How the lines of a file become rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Layout {
    /// As a page. The lines of a paragraph are run together and filled to the
    /// width of the pane, what only marks something up is not drawn, and there
    /// is one blank row between two blocks.
    Page,
    /// Line for line, for numbers to stand beside. Every line begins a row of
    /// its own, in order and none left out, and one too long for the pane goes
    /// on below. Formatted all the same: what a row says is what the page
    /// would.
    Lines,
}

/// The line of the source a row shows, counted from the first that was
/// rendered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shown {
    pub line: usize,
    /// Whether the line begins on this row, rather than going on from the one
    /// above, or being the rule under a heading.
    pub begins: bool,
}

/// A note, or a block of one, as drawn.
#[derive(Debug, Clone, Default)]
pub struct Rendered {
    pub rows: Vec<Line<'static>>,
    /// The line each row shows, one for each.
    pub lines: Vec<Shown>,
    /// Where its links are.
    pub spots: Vec<Spot>,
}

impl Rendered {
    fn push(&mut self, row: Line<'static>, line: usize, begins: bool) {
        self.rows.push(row);
        self.lines.push(Shown { line, begins });
    }
}

/// Render plain text: wrap long lines to the pane, keep the line structure
/// the author chose, and pick out `[[wikilinks]]` and bare URLs.
///
/// Deliberately not markdown: a `.txt` file with a `#` at the start of a line
/// means a hash, not a heading. Each source line wraps on its own, and
/// continuations keep its indentation, so hand-made lists and tables survive.
///
/// Tabs go to `tab_width`'s stops, the setting the editor draws this same file
/// with: CommonMark's fixed four is a rule about markdown, and this is not.
///
/// As a page it ends with its last word; line for line, the blank lines after
/// that are lines too.
pub fn render_plain(
    lines: &[String],
    width: usize,
    pal: &Palette,
    tab_width: usize,
    layout: Layout,
) -> Rendered {
    let width = width.max(8);
    let mut out = Rendered::default();
    for (n, line) in lines.iter().enumerate() {
        // Before anything measures this line: a tab is zero columns wide to
        // `unicode-width` and nothing at all on screen, so the indent a text
        // file was written with would simply vanish.
        let line = tabs::expand(line, tab_width, 0);
        let line: &str = &line;
        if line.trim().is_empty() {
            out.push(Line::from(""), n, true);
            continue;
        }
        // Spaces only: the tabs became spaces just above.
        let indent: String = line.chars().take_while(|c| *c == ' ').collect();
        let indent_w = indent.width().min(width.saturating_sub(4));
        let body = &line[indent.len()..];

        let mut spans: Vec<Span<'static>> = Vec::new();
        for (s, e, target) in scan_wikilinks(body) {
            let slice = &body[s..e];
            if target.is_some() {
                spans.push(Span::styled(slice.to_string(), pal.link));
            } else {
                spans.extend(scan_urls(slice, pal));
            }
        }
        let first = vec![Span::styled(indent.clone(), pal.text)];
        let cont = vec![Span::raw(" ".repeat(indent_w))];
        for (i, row) in wrap(&spans, width, first, cont).into_iter().enumerate() {
            out.push(row, n, i == 0);
        }
    }
    if layout == Layout::Page {
        trim_end(&mut out);
    }
    out
}

/// Take the blank rows off the end, so the pane does not close with dead space.
fn trim_end(out: &mut Rendered) {
    while out.rows.last().is_some_and(is_blank) {
        out.rows.pop();
        out.lines.pop();
    }
}

/// Split a run of plain text so bare `http(s)://` URLs get the link style.
///
/// Only used by [`render_plain`]; real markdown has `Tag::Link` for this.
/// Trailing sentence punctuation is trimmed off the URL, which is what makes
/// `see https://example.com.` underline the address and not the full stop.
pub(super) fn scan_urls(text: &str, pal: &Palette) -> Vec<Span<'static>> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("http") {
        if !rest[at..].starts_with("http://") && !rest[at..].starts_with("https://") {
            // Not a scheme, just the letters. Emit up to here and carry on.
            let (before, after) = rest.split_at(at + 4);
            out.push(Span::styled(before.to_string(), pal.text));
            rest = after;
            continue;
        }
        if at > 0 {
            out.push(Span::styled(rest[..at].to_string(), pal.text));
        }
        let tail = &rest[at..];
        // A URL ends at whitespace; trailing sentence punctuation is not part
        // of it, which is what makes "see https://x.com." behave.
        let end = tail.find(char::is_whitespace).unwrap_or(tail.len());
        let url = tail[..end].trim_end_matches(['.', ',', ')', ']', '>', ';', ':']);
        out.push(Span::styled(url.to_string(), pal.link));
        rest = &tail[url.len()..];
    }
    if !rest.is_empty() {
        out.push(Span::styled(rest.to_string(), pal.text));
    }
    out
}

/// One markdown block: a run of source lines that renders as a unit.
///
/// The unit the live editor swaps between formatted and raw. `end` is
/// exclusive, and the blocks of a file tile it completely (every source line
/// belongs to exactly one) so a cursor line always names a block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Block {
    pub start: usize,
    pub end: usize,
}

impl Block {
    pub fn contains(&self, line: usize) -> bool {
        line >= self.start && line < self.end
    }
}

/// Split markdown source into the blocks the live editor formats one at a time.
///
/// Four rules, in order of precedence:
///
/// 1. A fenced code block runs from its opening fence to the matching closing
///    one, blank lines and all. Splitting inside a fence would render half a
///    code block, which is not a code block.
/// 2. A blank line is its own block, so the gap between paragraphs survives.
/// 3. An ATX heading is its own block. CommonMark lets a heading interrupt a
///    paragraph, so `text / # Heading / text` is three blocks even with no
///    blank lines around it; otherwise editing the heading would unformat the
///    paragraphs either side of it.
/// 4. Anything else groups with the non-blank lines next to it.
///
/// One exception to the second rule: a list item goes on past a blank line
/// when what follows is indented under it, its second paragraph or a fence
/// inside it, all of it one block. Split at the blank line, the indented
/// paragraph would be drawn alone, as the code block four spaces make it.
///
/// Deliberately *not* a rule: a `---` under a line of text stays with it.
/// That is a setext heading, and pulling the underline into its own block
/// would turn a title into a paragraph plus a horizontal rule.
pub fn blocks(lines: &[String]) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::new();
    let mut start: Option<usize> = None;
    let mut fence: Option<(char, usize)> = None;
    // Whether the open fence is inside the list item `start` began, rather
    // than a block of its own.
    let mut fence_in_item = false;
    let mut i = 0;
    // Front matter is one block however it is spaced inside: a blank line or
    // a `# comment` in it is YAML, not a paragraph break or a heading.
    if let Some(end) = front_matter_end(lines) {
        out.push(Block { start: 0, end });
        i = end;
    }
    let in_item = |start: Option<usize>| start.is_some_and(|s| is_list_item(&lines[s]));

    let close = |out: &mut Vec<Block>, start: &mut Option<usize>, at: usize| {
        if let Some(s) = start.take() {
            out.push(Block { start: s, end: at });
        }
    };

    while i < lines.len() {
        let line = &lines[i];
        if let Some((ch, len)) = fence {
            if closes_fence(line, ch, len) {
                fence = None;
                // A fence in a list item goes on as the item's; any other
                // is a block of its own, and ends here.
                if !fence_in_item {
                    out.push(Block {
                        start: start.take().expect("a fence opened a block"),
                        end: i + 1,
                    });
                }
            }
            i += 1;
            continue;
        }
        if let Some((ch, len)) = opens_fence(line) {
            fence_in_item = in_item(start) && is_item_body(line);
            if !fence_in_item {
                close(&mut out, &mut start, i);
                start = Some(i);
            }
            fence = Some((ch, len));
            i += 1;
            continue;
        }
        if line.trim().is_empty() {
            let more_of_the_item = in_item(start)
                && lines[i + 1..]
                    .iter()
                    .find(|l| !l.trim().is_empty())
                    .is_some_and(|l| is_item_body(l));
            if more_of_the_item {
                i += 1;
                continue;
            }
            close(&mut out, &mut start, i);
            out.push(Block {
                start: i,
                end: i + 1,
            });
            i += 1;
            continue;
        }
        // A heading indented under a list item is the item's, drawn under
        // its text; anywhere else it is a block of its own.
        if is_atx_heading(line) && !(in_item(start) && is_item_body(line)) {
            close(&mut out, &mut start, i);
            out.push(Block {
                start: i,
                end: i + 1,
            });
            i += 1;
            continue;
        }
        start.get_or_insert(i);
        i += 1;
    }
    // An unclosed fence, or the last paragraph, runs to the end of the file.
    close(&mut out, &mut start, lines.len());
    out
}

/// Whether a line begins a list item: `-`, `*` or `+`, or a number and `.` or
/// `)`, then a space.
fn is_list_item(line: &str) -> bool {
    let t = line.trim_start();
    if let Some(rest) = t.strip_prefix(['-', '*', '+']) {
        return rest.starts_with([' ', '\t']);
    }
    let digits = t.chars().take_while(char::is_ascii_digit).count();
    (1..=9).contains(&digits)
        && t[digits..]
            .strip_prefix(['.', ')'])
            .is_some_and(|rest| rest.starts_with([' ', '\t']))
}

/// Whether a line is indented as the body of a list item, under its text.
fn is_item_body(line: &str) -> bool {
    line.starts_with("  ") || line.starts_with('\t')
}

/// The fence character and its length, for a line that opens a code fence.
/// Up to three leading spaces, then three or more backticks or tildes.
fn opens_fence(line: &str) -> Option<(char, usize)> {
    let trimmed = line.trim_start();
    if line.len() - trimmed.len() > 3 {
        return None;
    }
    let ch = trimmed.chars().next()?;
    if ch != '`' && ch != '~' {
        return None;
    }
    let len = trimmed.chars().take_while(|c| *c == ch).count();
    (len >= 3).then_some((ch, len))
}

/// Whether a line closes an open fence: the same character, at least as many
/// of them, and nothing else on the line.
fn closes_fence(line: &str, ch: char, len: usize) -> bool {
    let trimmed = line.trim();
    trimmed.chars().count() >= len && trimmed.chars().all(|c| c == ch) && trimmed.starts_with(ch)
}

/// `# Heading` through `###### Heading`, and a bare `#` on its own.
fn is_atx_heading(line: &str) -> bool {
    let trimmed = line.trim_start();
    if line.len() - trimmed.len() > 3 {
        return false;
    }
    let hashes = trimmed.chars().take_while(|c| *c == '#').count();
    (1..=6).contains(&hashes)
        && trimmed
            .chars()
            .nth(hashes)
            .is_none_or(|c| c.is_whitespace())
}

/// Render one block of source, as [`blocks`] carved it out.
///
/// As a page, a blank-line block renders to nothing ([`render_linked`] trims
/// trailing blanks) so it comes back as one empty line instead, because the gap
/// between two paragraphs is a row on the screen and has to stay one.
///
/// `labels` are the note's link reference definitions, from [`link_labels`]:
/// a block alone does not know about a `[1]: https://...` further down the
/// note, and without them `[the spec][1]` would be drawn as it was typed.
///
/// `top` says the block begins the note, the one place front matter can be:
/// a `---`, `key: value`, `---` further down is a rule and a heading.
pub fn render_block(
    lines: &[String],
    width: usize,
    pal: &Palette,
    hl: &Highlighter,
    labels: &[(String, String)],
    top: bool,
    layout: Layout,
) -> Rendered {
    let mut made = render_with(&lines.join("\n"), width, pal, hl, labels, top, layout);
    if made.rows.is_empty() {
        made.push(Line::default(), 0, true);
    }
    made
}

/// Where a link in a note goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// A web address, or anything else with a scheme: what a browser opens.
    Web(String),
    /// A path, the way a markdown link writes one, relative to its note.
    Path(String),
    /// A `[[wikilink]]`: a note's name, wherever in the project it is.
    Wiki(String),
}

impl Target {
    /// What a markdown link's destination is: a web address when it starts
    /// with a scheme, `https:` or `mailto:`, and otherwise a path.
    pub fn of(dest: &str) -> Self {
        let scheme = dest.split_once(':').is_some_and(|(scheme, _)| {
            scheme.len() > 1
                && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
                && scheme
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'))
        });
        if scheme {
            Target::Web(dest.to_string())
        } else {
            Target::Path(dest.to_string())
        }
    }
}

/// Where one link was drawn: the row, the columns on it, and where it goes.
/// A link wrapped onto two rows is two of these.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spot {
    pub row: usize,
    pub cols: std::ops::Range<u16>,
    pub target: Target,
}

/// The links in one line of text as it is written, not drawn: the bytes each
/// covers and where it goes. What a click on the text of a file being edited
/// finds: `[text](path)`, `[[wikilinks]]`, `<https://...>` and web addresses
/// written on their own, in a note or anywhere else.
pub fn links_in(line: &str) -> Vec<(std::ops::Range<usize>, Target)> {
    let mut out: Vec<(std::ops::Range<usize>, Target)> = Vec::new();
    for (s, e, target) in scan_wikilinks(line) {
        if let Some(target) = target {
            out.push((s..e, Target::Wiki(target)));
        }
    }
    let taken = |out: &[(std::ops::Range<usize>, Target)], at: usize| {
        out.iter().any(|(r, _)| r.contains(&at))
    };
    // `[text](dest)`: from its `[` to its `)`.
    let mut from = 0;
    while let Some(seam) = line[from..].find("](") {
        let seam = from + seam;
        from = seam + 2;
        let Some(close) = line[seam + 2..].find(')') else {
            break;
        };
        let end = seam + 2 + close + 1;
        let Some(open) = line[..seam].rfind('[') else {
            continue;
        };
        let dest = line[seam + 2..end - 1].trim();
        let dest = dest
            .strip_prefix('<')
            .and_then(|d| d.strip_suffix('>'))
            .unwrap_or_else(|| dest.split_whitespace().next().unwrap_or(""));
        if !dest.is_empty() && !taken(&out, open) {
            // A picture's `!` is part of it.
            let open = if line[..open].ends_with('!') {
                open - 1
            } else {
                open
            };
            out.push((open..end, Target::of(dest)));
        }
        from = end;
    }
    // Web addresses on their own, and in `<...>`.
    for scheme in ["https://", "http://"] {
        let mut from = 0;
        while let Some(at) = line[from..].find(scheme) {
            let at = from + at;
            let rest = &line[at..];
            let len = rest
                .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '`'))
                .unwrap_or(rest.len());
            // What a sentence puts after an address is not part of it.
            let url = rest[..len]
                .trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']', '\'', '*', '_']);
            if url.len() > scheme.len() && !taken(&out, at) {
                out.push((at..at + url.len(), Target::Web(url.to_string())));
            }
            from = at + len.max(1);
        }
    }
    out.sort_by_key(|(r, _)| r.start);
    out
}

/// Every link reference definition in a note, `[1]: https://...`: its label
/// as markdown compares them (case and runs of spaces ignored) and where it
/// goes, which a picture shows.
pub fn link_labels(lines: &[String]) -> Vec<(String, String)> {
    lines
        .iter()
        .filter_map(|line| {
            let t = line.trim_start();
            if line.len() - t.len() > 3 {
                return None;
            }
            let (label, rest) = t.strip_prefix('[')?.split_once("]:")?;
            if label.starts_with('^') || label.trim().is_empty() {
                return None;
            }
            let dest = rest.split_whitespace().next().unwrap_or("");
            let dest = dest
                .strip_prefix('<')
                .and_then(|d| d.strip_suffix('>'))
                .unwrap_or(dest);
            Some((same_label(label), dest.to_string()))
        })
        .collect()
}

/// A link label as markdown matches it.
fn same_label(label: &str) -> String {
    label
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// [`render_linked`], without the links: what the tests look at.
#[cfg(test)]
pub fn render(source: &str, width: usize, pal: &Palette, hl: &Highlighter) -> Vec<Line<'static>> {
    render_with(source, width, pal, hl, &[], true, Layout::Page).rows
}

/// Render markdown to styled lines fitted to `width`, and say where each
/// link was drawn.
///
/// The enabled extensions are strikethrough, tables, task lists and footnotes:
/// GitHub-flavored markdown minus the parts with no sensible terminal
/// representation. `hl` is threaded through only for fenced code blocks.
///
/// As a page, trailing blank lines are trimmed so a note does not open with
/// dead space at the bottom of the pane.
pub fn render_linked(
    lines: &[String],
    width: usize,
    pal: &Palette,
    hl: &Highlighter,
    layout: Layout,
) -> Rendered {
    render_with(&lines.join("\n"), width, pal, hl, &[], true, layout)
}

/// [`render_linked`], with link labels defined somewhere else in the note, see
/// [`render_block`].
fn render_with(
    source: &str,
    width: usize,
    pal: &Palette,
    hl: &Highlighter,
    labels: &[(String, String)],
    top: bool,
    layout: Layout,
) -> Rendered {
    let width = width.max(8);
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_TASKLISTS);
    opts.insert(Options::ENABLE_FOOTNOTES);

    let mut r = Renderer::new(width, pal, hl, layout);
    let (yaml, body) = if top {
        front_matter(source)
    } else {
        (None, source)
    };
    if let Some(yaml) = yaml {
        r.front_matter(yaml);
    }
    // Where each line of the body starts, to say which one an event is on: the
    // parser counts in bytes, from where the body does.
    let before = source[..source.len() - body.len()].matches('\n').count();
    let starts: Vec<usize> = std::iter::once(0)
        .chain(body.match_indices('\n').map(|(i, _)| i + 1))
        .collect();
    let line_of = |at: usize| before + starts.partition_point(|&s| s <= at).saturating_sub(1);
    // Adjacent text merged into one event: the parser hands over each `[`
    // and `]` of a `[[wikilink]]` on its own, and the renderer has to see the
    // link whole to draw it as one.
    // A label this text does not define, but the note does, is a link (the
    // renderer draws the text it covers) or a picture (which says where it
    // is, so it needs the destination too).
    let mut known = |link: BrokenLink<'_>| {
        let wanted = same_label(&link.reference);
        labels
            .iter()
            .find(|(label, _)| *label == wanted)
            .map(|(_, dest)| (CowStr::from(dest.clone()), CowStr::from("")))
    };
    let parser = Parser::new_with_broken_link_callback(body, opts, Some(&mut known));
    for (event, range) in TextMergeWithOffset::new(parser.into_offset_iter()) {
        let last = range.end.max(range.start + 1) - 1;
        r.event(event, (line_of(range.start), line_of(last)));
    }
    r.flush();
    match layout {
        Layout::Page => {
            let mut out = Rendered {
                spots: r.spots,
                ..Rendered::default()
            };
            for (row, begins) in r.out.into_iter().zip(r.begins) {
                let above = out.lines.last().map_or(0, |shown| shown.line);
                out.push(row, begins.unwrap_or(above), begins.is_some());
            }
            trim_end(&mut out);
            out
        }
        Layout::Lines => every_line(r, source, width, pal),
    }
}

/// What `r` drew, with a row put in for every line of `source` that it drew
/// nothing for, so that each has one.
///
/// They are the blank lines, the definition of what `[1]` links to, and the odd
/// piece of markup alone on a line. A blank one stays blank, but for the bar of
/// a quote it is in, and the rest are shown as they are written, and dim.
fn every_line(r: Renderer<'_>, source: &str, width: usize, pal: &Palette) -> Rendered {
    let source: Vec<&str> = source.split('\n').collect();
    let mut out = Rendered::default();
    // Where each row drawn is now.
    let mut moved = Vec::with_capacity(r.out.len());
    // The first line with no row yet.
    let mut next = 0;
    let put_in = |out: &mut Rendered, lines: std::ops::Range<usize>| {
        for n in lines {
            let row = if r.joined.contains(&n) {
                Line::default()
            } else {
                undrawn(source.get(n).copied().unwrap_or(""), width, pal)
            };
            out.push(row, n, true);
        }
    };
    for (row, begins) in r.out.into_iter().zip(r.begins) {
        if let Some(n) = begins {
            put_in(&mut out, next..n);
            next = n + 1;
        }
        moved.push(out.rows.len());
        out.push(row, next.saturating_sub(1), begins.is_some());
    }
    put_in(&mut out, next..source.len());
    out.spots = r.spots;
    for spot in &mut out.spots {
        spot.row = moved[spot.row];
    }
    out
}

/// The row for a line that formatting leaves nothing of, see [`every_line`].
fn undrawn(line: &str, width: usize, pal: &Palette) -> Line<'static> {
    let line = tabs::expand(line, tabs::MARKDOWN, 0);
    let mut spans = Vec::new();
    if line.chars().all(|c| c == ' ' || c == '>') {
        let indent = line.len() - line.trim_start().len();
        let bars = pal.glyphs.gutter.repeat(line.matches('>').count());
        if !bars.is_empty() {
            spans.push(Span::raw(" ".repeat(indent)));
            spans.push(Span::styled(bars.trim_end().to_string(), pal.dim));
        }
    } else {
        spans.push(Span::styled(wrap::clip(&line, width), pal.dim));
    }
    Line::from(spans)
}

/// The YAML front matter at the top of a note, and the rest of it.
///
/// Obsidian, Jekyll and Hugo keep a note's settings there: a `---` line, then
/// `key: value` lines, then `---` or `...`. Read as markdown it is a rule and
/// a heading underlined by the closing fence. The first line inside has to
/// look like a key, or a note that simply starts with a rule would lose its
/// first section to this.
fn front_matter(source: &str) -> (Option<&str>, &str) {
    let open = ["---\n", "---\r\n"]
        .iter()
        .find_map(|fence| source.strip_prefix(fence));
    let Some(rest) = open else {
        return (None, source);
    };
    if !looks_like_key(rest.lines().next().unwrap_or("")) {
        return (None, source);
    }
    let mut at = 0;
    for line in rest.split_inclusive('\n') {
        if matches!(line.trim_end(), "---" | "...") {
            let after = source.len() - rest.len() + at + line.len();
            return (Some(&rest[..at]), &source[after..]);
        }
        at += line.len();
    }
    (None, source)
}

/// Whether a line reads as a YAML `key: value`: what has to follow a note's
/// opening `---` for it to be front matter rather than a rule.
fn looks_like_key(line: &str) -> bool {
    line.split_once(':').is_some_and(|(k, _)| {
        !k.is_empty() && k.chars().all(|c| c.is_alphanumeric() || "_-".contains(c))
    })
}

/// Just past the closing fence of the front matter a note starts with, by
/// line, the way [`front_matter`] finds it in the text.
fn front_matter_end(lines: &[String]) -> Option<usize> {
    if lines.first()?.trim_end_matches('\r') != "---" || !looks_like_key(lines.get(1)?) {
        return None;
    }
    lines
        .iter()
        .skip(1)
        .position(|l| matches!(l.trim_end(), "---" | "..."))
        .map(|n| n + 2)
}

pub(super) fn is_blank(l: &Line<'_>) -> bool {
    l.spans.iter().all(|s| s.content.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::markdown::testing::*;

    #[test]
    fn every_source_line_belongs_to_exactly_one_block() {
        let src = "# Title\n\npara one\nstill one\n\n- a\n- b\n\n```rs\n\ncode\n```\n";
        let lines = lines_of(src);
        let bs = blocks(&lines);
        let mut covered = vec![0usize; lines.len()];
        for b in &bs {
            for c in covered.iter_mut().take(b.end).skip(b.start) {
                *c += 1;
            }
        }
        assert!(
            covered.iter().all(|c| *c == 1),
            "blocks must tile the file: {covered:?}"
        );
        for (n, _) in lines.iter().enumerate() {
            assert!(bs.iter().any(|b| b.contains(n)), "line {n} has no block");
        }
    }

    #[test]
    fn a_fence_is_one_block_however_many_blank_lines_are_in_it() {
        let src = "before\n\n```python\nx = 1\n\ny = 2\n```\n\nafter\n";
        let bs = split(src);
        assert!(
            bs.contains(&(2, 7)),
            "the fence and everything in it is one block: {bs:?}"
        );
    }

    #[test]
    fn an_unclosed_fence_runs_to_the_end_of_the_file() {
        let src = "para\n\n```\nstill code\nand more\n";
        let bs = split(src);
        assert_eq!(bs.last(), Some(&(2, 5)), "{bs:?}");
    }

    #[test]
    fn a_heading_is_its_own_block_even_with_no_blank_line_round_it() {
        let bs = split("text above\n# Heading\ntext below\n");
        assert_eq!(bs, [(0, 1), (1, 2), (2, 3)]);
    }

    #[test]
    fn a_setext_underline_stays_with_the_line_it_underlines() {
        // `---` after text is an H2, not a horizontal rule. Splitting it off
        // would turn the title into a paragraph and a stray line.
        let bs = split("Title\n---\n\nbody\n");
        assert_eq!(bs[0], (0, 2), "{bs:?}");
    }

    #[test]
    fn a_hash_that_is_not_a_heading_does_not_split() {
        // Seven hashes is not a heading, and neither is one with no space.
        let bs = split("a\n####### seven\n#nospace\nb\n");
        assert_eq!(bs, [(0, 4)], "{bs:?}");
    }

    #[test]
    fn a_list_item_goes_on_past_a_blank_line_when_more_of_it_follows() {
        // Split at the blank line, the indented paragraph would be drawn on
        // its own, as the code block four spaces of indent make it.
        let lines = lines_of("1. Step\n\n    details\n\nAfter");
        let got = blocks(&lines);
        assert_eq!(got[0], Block { start: 0, end: 3 }, "{got:?}");
        assert_eq!(got.last(), Some(&Block { start: 4, end: 5 }));

        // A fence inside the item, blank line and all, is the item's too.
        let lines = lines_of("- item\n\n  ```\n  code\n\n  more\n  ```\n\nnext");
        let got = blocks(&lines);
        assert_eq!(got[0], Block { start: 0, end: 7 }, "{got:?}");
    }

    #[test]
    fn a_block_knows_the_link_labels_the_rest_of_the_note_defines() {
        let pal = Palette::default();
        let hl = Highlighter::new();
        let note = lines_of("See [the spec][1].\n\n[1]: https://example.com");
        let labels = link_labels(&note);
        assert_eq!(
            labels,
            [("1".to_string(), "https://example.com".to_string())]
        );
        let linked = |labels: &[(String, String)]| -> Vec<String> {
            render_block(&note[..1], 40, &pal, &hl, labels, false, Layout::Page).rows[0]
                .spans
                .iter()
                .filter(|s| s.style == pal.text.patch(pal.link))
                .map(|s| s.content.to_string())
                .collect()
        };
        assert_eq!(linked(&labels), ["the spec"]);
        assert!(linked(&[]).is_empty(), "with nothing defined, it is text");
    }

    #[test]
    fn a_picture_by_reference_says_where_it_is_from_another_block() {
        let pal = Palette::default();
        let hl = Highlighter::new();
        let note = lines_of("![d][d]\n\n[d]: <docs/d.png> \"title\"");
        let labels = link_labels(&note);
        let out = render_block(&note[..1], 40, &pal, &hl, &labels, true, Layout::Page).rows;
        let text: String = out[0].spans.iter().map(|s| s.content.as_ref()).collect();
        assert!(text.contains("[image: docs/d.png]"), "{text}");
    }

    #[test]
    fn front_matter_is_one_block_and_only_at_the_top() {
        let pal = Palette::default();
        let hl = Highlighter::new();
        let text = |ls: &[Line]| -> Vec<String> {
            ls.iter()
                .map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect())
                .collect()
        };
        // A blank line and a comment inside it are YAML, not a paragraph
        // break and a heading.
        let note = lines_of("---\ntitle: x\n\n# a comment\ntags: [a]\n---\n\nBody");
        let got = blocks(&note);
        assert_eq!(got[0], Block { start: 0, end: 6 }, "{got:?}");
        let top = render_block(&note[0..6], 40, &pal, &hl, &[], true, Layout::Page).rows;
        assert_eq!(text(&top)[0], "---", "drawn as written: {:?}", text(&top));
        // Further down, the same three lines are a rule and a heading, the
        // way the whole note renders them.
        let mid = lines_of("---\nStatus: done\n---");
        let alone = text(&render_block(&mid, 40, &pal, &hl, &[], false, Layout::Page).rows);
        let whole = text(&render("Intro\n\n---\nStatus: done\n---", 40, &pal, &hl));
        assert!(whole.ends_with(&alone), "{whole:?} vs {alone:?}");
    }

    #[test]
    fn a_heading_indented_in_a_list_item_stays_with_the_item() {
        let lines = lines_of("- item\n  ## inside\n  more\n\nafter");
        let got = blocks(&lines);
        assert_eq!(got[0], Block { start: 0, end: 3 }, "{got:?}");
    }

    #[test]
    fn a_blank_line_block_still_renders_as_a_row() {
        let pal = Palette::default();
        let hl = Highlighter::new();
        let out = render_block(&[String::new()], 40, &pal, &hl, &[], false, Layout::Page).rows;
        assert_eq!(out.len(), 1, "the gap between paragraphs is a row");
    }

    #[test]
    fn a_block_renders_the_same_alone_as_it_does_in_the_file() {
        let pal = Palette::default();
        let hl = Highlighter::new();
        let text = |ls: &[Line]| {
            ls.iter()
                .map(|l| {
                    l.spans
                        .iter()
                        .map(|s| s.content.as_ref())
                        .collect::<String>()
                })
                .collect::<Vec<_>>()
        };
        let whole = render("# Title\n\n- a\n- b\n", 40, &pal, &hl);
        let heading =
            render_block(&lines_of("# Title"), 40, &pal, &hl, &[], true, Layout::Page).rows;
        let list = render_block(
            &lines_of("- a\n- b"),
            40,
            &pal,
            &hl,
            &[],
            false,
            Layout::Page,
        )
        .rows;
        assert_eq!(
            text(&heading),
            text(&whole)[..2],
            "the heading and its rule"
        );
        assert_eq!(text(&list), text(&whole)[3..], "the list");
    }

    #[test]
    fn plain_text_wraps_but_keeps_the_authors_line_breaks() {
        let src = "alpha bravo charlie delta echo foxtrot\n\nsecond paragraph\n";
        let out = flat(src, 20);
        for l in &out {
            assert!(l.width() <= 20, "{l:?}");
        }
        assert_eq!(out.iter().filter(|l| l.trim().is_empty()).count(), 1);
        assert!(out.last().unwrap().contains("second paragraph"));
    }

    #[test]
    fn plain_text_is_not_treated_as_markdown() {
        // A hash in a .txt file is a hash, not a heading.
        let out = flat("# not a heading\n- not a bullet\n", 40);
        assert_eq!(out[0], "# not a heading");
        assert_eq!(out[1], "- not a bullet");
    }

    #[test]
    fn wrapped_plain_lines_keep_their_indentation() {
        let out = flat(
            "    a deeply indented line that has to wrap somewhere\n",
            24,
        );
        assert!(out.len() > 1);
        assert!(out[0].starts_with("    "));
        assert!(
            out[1].starts_with("    "),
            "the continuation lines up under the first: {:?}",
            out[1]
        );
    }

    #[test]
    fn plain_text_picks_out_wikilinks_and_urls() {
        let pal = Palette::default();
        let lines = render_plain(
            &lines_of("see [[design]] at https://example.com/spec now"),
            80,
            &pal,
            4,
            Layout::Page,
        )
        .rows;
        let linked: Vec<&str> = lines[0]
            .spans
            .iter()
            .filter(|s| s.style == pal.link)
            .map(|s| s.content.as_ref())
            .collect();
        assert_eq!(linked, ["[[design]]", "https://example.com/spec"]);
    }

    #[test]
    fn a_url_does_not_swallow_the_punctuation_after_it() {
        let pal = Palette::default();
        let lines = render_plain(
            &lines_of("go to https://example.com/x. then stop"),
            80,
            &pal,
            4,
            Layout::Page,
        )
        .rows;
        let linked: Vec<&str> = lines[0]
            .spans
            .iter()
            .filter(|s| s.style == pal.link)
            .map(|s| s.content.as_ref())
            .collect();
        assert_eq!(linked, ["https://example.com/x"]);
        let all: String = lines[0].spans.iter().map(|s| s.content.as_ref()).collect();
        assert_eq!(
            all, "go to https://example.com/x. then stop",
            "nothing lost"
        );
    }

    #[test]
    fn the_word_http_alone_is_not_a_link() {
        let pal = Palette::default();
        let lines = render_plain(
            &lines_of("we discussed http and https at length"),
            80,
            &pal,
            4,
            Layout::Page,
        )
        .rows;
        assert!(lines[0].spans.iter().all(|s| s.style != pal.link));
    }

    #[test]
    fn empty_plain_input_renders_nothing() {
        assert!(flat("", 40).is_empty());
        assert!(flat("\n\n\n", 40).is_empty());
    }

    /// The targets of the wikilinks in `src`, in order, an alias left off.
    fn wikilinks(src: &str) -> Vec<String> {
        scan_wikilinks(src)
            .into_iter()
            .filter_map(|(_, _, t)| t)
            .collect()
    }

    #[test]
    fn extracts_wikilinks_including_aliases() {
        let src = "See [[architecture]] and [[notes/daily|today]].";
        assert_eq!(wikilinks(src), ["architecture", "notes/daily"]);
    }

    #[test]
    fn ignores_malformed_or_empty_wikilinks() {
        assert!(wikilinks("an unclosed [[link").is_empty());
        assert!(wikilinks("empty [[]] one").is_empty());
        assert!(wikilinks("a single [bracket] link").is_empty());
    }

    #[test]
    fn wikilink_text_survives_rendering() {
        let out = plain("Go to [[design]] now.", 40);
        assert!(out.iter().any(|l| l.contains("[[design]]")));
    }

    /// What [`links_in`] found, as the text each covers and where it goes.
    fn found(line: &str) -> Vec<(&str, Target)> {
        links_in(line)
            .into_iter()
            .map(|(r, t)| (&line[r], t))
            .collect()
    }

    #[test]
    fn links_in_text_as_written_cover_the_whole_link() {
        let line =
            "see [the plan](docs/plan.md), [[design|the design]] and <https://example.com/a?b=1>.";
        assert_eq!(
            found(line),
            [
                (
                    "[the plan](docs/plan.md)",
                    Target::Path("docs/plan.md".into())
                ),
                ("[[design|the design]]", Target::Wiki("design".into())),
                (
                    "https://example.com/a?b=1",
                    Target::Web("https://example.com/a?b=1".into())
                ),
            ]
        );
    }

    #[test]
    fn a_picture_and_an_address_with_a_scheme_are_links_too() {
        assert_eq!(
            found("![shot](img/a.png) and [mail](mailto:me@example.com)"),
            [
                ("![shot](img/a.png)", Target::Path("img/a.png".into())),
                (
                    "[mail](mailto:me@example.com)",
                    Target::Web("mailto:me@example.com".into())
                ),
            ]
        );
    }

    #[test]
    fn an_address_in_a_link_is_not_found_twice() {
        let line = "[site](https://example.com) then https://example.org/x.";
        assert_eq!(
            found(line),
            [
                (
                    "[site](https://example.com)",
                    Target::Web("https://example.com".into())
                ),
                (
                    "https://example.org/x",
                    Target::Web("https://example.org/x".into())
                ),
            ]
        );
    }

    #[test]
    fn brackets_that_are_not_a_link_are_not_one() {
        assert!(found("an array[i] and a call f(x)").is_empty());
        assert!(found("unclosed [text](nowhere").is_empty());
        assert!(found("we discussed http and https").is_empty());
    }

    #[test]
    fn a_windows_drive_is_a_path_and_a_scheme_is_a_web_address() {
        assert_eq!(
            Target::of("C:/notes/a.md"),
            Target::Path("C:/notes/a.md".into())
        );
        assert_eq!(
            Target::of("notes/a.md#top"),
            Target::Path("notes/a.md#top".into())
        );
        assert_eq!(
            Target::of("https://x.org"),
            Target::Web("https://x.org".into())
        );
        assert_eq!(Target::of("ftp://x.org"), Target::Web("ftp://x.org".into()));
    }

    /// Where the renderer drew each link: the text under it on its line.
    fn drawn(source: &str, width: usize) -> Vec<(usize, String, Target)> {
        let pal = Palette::default();
        let hl = Highlighter::new();
        let made = render_linked(&lines_of(source), width, &pal, &hl, Layout::Page);
        let text: Vec<String> = made
            .rows
            .iter()
            .map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect())
            .collect();
        made.spots
            .into_iter()
            .map(|s| {
                let under: String = text[s.row]
                    .chars()
                    .skip(s.cols.start as usize)
                    .take((s.cols.end - s.cols.start) as usize)
                    .collect();
                (s.row, under, s.target)
            })
            .collect()
    }

    #[test]
    fn a_drawn_link_is_where_its_text_is() {
        let spots = drawn("Read [the plan](plan.md) first.", 40);
        assert_eq!(
            spots,
            [(0, "the plan".to_string(), Target::Path("plan.md".into()))]
        );
    }

    #[test]
    fn a_link_wrapped_onto_two_lines_is_clickable_on_both() {
        let spots = drawn("Some words [a link with a long text](far.md) after.", 20);
        assert!(spots.len() >= 2, "{spots:?}");
        assert!(
            spots
                .iter()
                .all(|(_, _, t)| *t == Target::Path("far.md".into()))
        );
        let lines: Vec<usize> = spots.iter().map(|(l, _, _)| *l).collect();
        assert!(
            lines.windows(2).all(|w| w[0] < w[1]),
            "one spot per line: {lines:?}"
        );
        let words: String = spots
            .iter()
            .map(|(_, text, _)| text.trim())
            .collect::<Vec<_>>()
            .join(" ");
        assert_eq!(words, "a link with a long text");
    }

    #[test]
    fn wikilinks_and_bare_addresses_are_drawn_as_links() {
        let spots = drawn("Go to [[design]] or <https://example.com>.", 60);
        let targets: Vec<&Target> = spots.iter().map(|(_, _, t)| t).collect();
        assert_eq!(
            targets,
            [
                &Target::Wiki("design".into()),
                &Target::Web("https://example.com".into())
            ]
        );
        assert!(spots[0].1.contains("design"), "{spots:?}");
        assert!(spots[1].1.contains("example.com"), "{spots:?}");
    }

    #[test]
    fn a_link_in_a_list_or_quote_is_found_past_the_bullet() {
        let spots = drawn("- see [here](a.md)\n\n> and [there](b.md)", 40);
        let under: Vec<&str> = spots.iter().map(|(_, t, _)| t.as_str()).collect();
        assert_eq!(under, ["here", "there"], "{spots:?}");
    }

    /// Everything a note can be made of, and some of it made badly.
    const NOTE: &str = "\
---
title: a note
tags: [a, b]
---
# One
Directly under it, with no line between.


A paragraph that was written
over three lines, the `last of
them` with code going over the end.

## Two

- an item
- another one, long enough that it has to go on below in any narrow pane there is
  - nested

  its second paragraph
- [ ] to do

1. first
2. second

> quoted, over
> two lines
>
> > and deeper
>
> ```sh
> in a quote
> ```

```rust
fn main() {

    println!(\"hi\");
}
```

    indented code

    with a gap in it

| a | b |
|---|--:|
| 1 | 2 |
| a much longer cell than the pane has any room for | 3 |

Underlined
==========

Also
over two
--------

***

<details>
<summary>html</summary>
</details>

<!-- a comment

with a gap -->

See [the spec][1] and [^n]. A hard\\
break, and ![a picture](p.png).

[1]: https://example.com/spec
[2]: <https://example.com/other>

[^n]: a footnote,
    of two lines

-

#

```
left open
";

    /// The line each row begins with, if it begins one, and what it says.
    fn line_for_line(source: &str, width: usize) -> Vec<(Option<usize>, String)> {
        let made = render_linked(
            &source.split('\n').map(str::to_string).collect::<Vec<_>>(),
            width,
            &Palette::default(),
            &Highlighter::new(),
            Layout::Lines,
        );
        assert_eq!(made.rows.len(), made.lines.len());
        let text = |l: &Line<'_>| l.spans.iter().map(|s| s.content.as_ref()).collect();
        made.rows
            .iter()
            .zip(&made.lines)
            .map(|(row, shown)| (shown.begins.then_some(shown.line), text(row)))
            .collect()
    }

    #[test]
    fn every_line_of_a_note_has_one_row_to_number_and_they_are_in_order() {
        let lines = NOTE.split('\n').count();
        for width in [8, 20, 34, 60, 130] {
            let numbered: Vec<usize> = line_for_line(NOTE, width)
                .into_iter()
                .filter_map(|(line, _)| line)
                .collect();
            assert_eq!(numbered, (0..lines).collect::<Vec<_>>(), "at {width}");
        }
        assert_eq!(line_for_line("", 40), [(Some(0), String::new())]);
    }

    #[test]
    fn a_block_alone_is_line_for_line_what_it_is_in_the_note() {
        // The editor draws a note a block at a time, and the pane being read
        // all of it at once. Going in must not move anything.
        let pal = Palette::default();
        let hl = Highlighter::new();
        // Less what only the whole note knows: that a comment, or code set apart
        // by its indentation, goes on past a blank line.
        let note = NOTE
            .replace("comment\n\nwith", "comment\nwith")
            .replace("code\n\n    with", "code\n    with");
        let lines: Vec<String> = note.split('\n').map(str::to_string).collect();
        let labels = link_labels(&lines);
        for width in [30, 80] {
            let mut blockwise = Vec::new();
            for b in blocks(&lines) {
                let block = &lines[b.start..b.end];
                let made = render_block(
                    block,
                    width,
                    &pal,
                    &hl,
                    &labels,
                    b.start == 0,
                    Layout::Lines,
                );
                for (row, shown) in made.rows.iter().zip(&made.lines) {
                    let text: String = row.spans.iter().map(|s| s.content.as_ref()).collect();
                    blockwise.push((shown.begins.then_some(b.start + shown.line), text));
                }
            }
            for (alone, whole) in blockwise.iter().zip(line_for_line(&note, width)) {
                assert_eq!(*alone, whole, "at {width}");
            }
        }
    }

    #[test]
    fn a_paragraph_keeps_its_lines_where_they_fit_and_flows_where_they_do_not() {
        let note = "the first line of it\nand the second one\nthird";
        let row = |line: Option<usize>, text: &str| (line, text.to_string());
        assert_eq!(
            line_for_line(note, 40),
            [
                row(Some(0), "the first line of it"),
                row(Some(1), "and the second one"),
                row(Some(2), "third"),
            ]
        );
        // Too narrow for them: the rest of one and the start of the next share
        // a row, and the number is beside the row where the line starts.
        assert_eq!(
            line_for_line(note, 16),
            [
                row(Some(0), "the first line"),
                row(Some(1), "of it and the"),
                row(Some(2), "second one third"),
            ]
        );
    }

    #[test]
    fn what_draws_nothing_as_a_page_still_has_its_line() {
        let drawn = |note: &str| -> Vec<String> {
            line_for_line(note, 40)
                .into_iter()
                .map(|(_, t)| t)
                .collect()
        };
        // A code block's fences, the first with its language.
        assert_eq!(drawn("```sh\nls\n```"), ["│ sh", "│ ls", "│"]);
        // Where a reference goes, and as many blank lines as there are.
        assert_eq!(
            drawn("[a][1]\n\n\n[1]: https://x.org"),
            ["a", "", "", "[1]: https://x.org"]
        );
        // The line that makes a heading of the one above it is its rule, and a
        // blank line in a quote keeps the quote's bar.
        assert_eq!(
            drawn("Title\n---\n> a\n>\n> b"),
            ["Title", "─────", "│ a", "│", "│ b"]
        );
        // None of which a page has.
        assert_eq!(plain("```sh\nls\n```", 40), ["│ ls"]);
        assert_eq!(plain("[a][1]\n\n\n[1]: https://x.org", 40), ["a"]);
    }

    #[test]
    fn a_link_is_still_where_its_text_is_once_rows_are_put_in_above_it() {
        let lines = lines_of("```\ncode\n```\n\n\nsee [the plan](plan.md)");
        let made = render_linked(
            &lines,
            40,
            &Palette::default(),
            &Highlighter::new(),
            Layout::Lines,
        );
        assert_eq!(made.spots.len(), 1);
        assert_eq!((made.spots[0].row, made.spots[0].cols.clone()), (5, 4..12));
    }

    #[test]
    fn plain_text_is_numbered_by_the_line_and_keeps_its_last_blank_ones() {
        let text = lines_of("one\n\na line too long for it\n\n");
        let made = render_plain(&text, 12, &Palette::default(), 4, Layout::Lines);
        let begins: Vec<Option<usize>> = made
            .lines
            .iter()
            .map(|s| s.begins.then_some(s.line))
            .collect();
        assert_eq!(begins, [Some(0), Some(1), Some(2), None, Some(3)]);
        let page = render_plain(&text, 12, &Palette::default(), 4, Layout::Page);
        assert_eq!(page.rows.len(), 4, "a page ends with its last word");
    }
}
