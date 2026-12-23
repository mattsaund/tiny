//! Project-wide search, and the find-replace behind `*replace`.
//!
//! Deliberately plain: a scan over the text files in the project, no index.
//! For a folder of notes and source that is fast enough to run on every
//! keystroke, and it never goes stale. The files are read on every core at
//! once, in batches taken in order, so a big project costs its disk rather
//! than one core's patience, and a [`Search`] of one can be left and gone on with.
//!
//! # Patterns
//!
//! A query is text, found as it is written, unless it is written between
//! slashes: `/fn \w+/` is a regular expression, in the syntax of the `regex`
//! crate, which is Perl's without the parts that can take forever. Smart case
//! holds for a pattern too, and `(?i)` or `(?-i)` at its start overrules it.
//! A replace takes one the same way, and its replacement can use what the
//! pattern captured: `*replace /(\w+)@old/ with $1@new`.
//!
//! Matching is smart-cased: an all-lowercase query ignores case, a query
//! with any capital in it does not. Replace is always case-sensitive, because
//! rewriting files on a loose match is not a mistake worth being clever about.
//!
//! # Why no index
//!
//! An index is the obvious optimization and the wrong one here. It would need
//! building on startup, invalidating on every save, and persisting somewhere
//! on disk, which tiny does not do, since it writes nothing into a project.
//! It can also go stale, which means search can start lying.
//! A linear scan over a folder of notes and source finishes in single-digit
//! milliseconds and is correct by construction. The size caps below
//! ([`MAX_FILE_BYTES`], `max_results`) are what keep it that way; if a project
//! ever outgrows them, that is the moment to reconsider, not before.
//!
//! # Smart case
//!
//! `widget` matches `Widget`; `Widget` matches only `Widget`. This applies to
//! [`Search`] and to the `goto` commands. [`Count`] and [`replace_all`] are
//! always case-sensitive (a [`Needle`]) because a find-replace that guessed
//! at your intent across a whole project would be a very bad afternoon. What
//! a needle may ask for is whole words, so that replacing `hi` leaves `this`
//! alone, or a pattern, which says exactly what it means.
//!
//! # Shared with the commands
//!
//! [`Listing`] is `pub` because the commands look names up in the same
//! traversal, and the two must agree on what counts as part of the project;
//! otherwise a file could be searchable but not found by name, or the
//! reverse.
//!
//! # Shared with the screen
//!
//! [`Matcher`] is `pub` for the same kind of reason: `ui` marks the query in
//! the result list and again in the preview pane, and if it decided for itself
//! what a match was, the highlight could land somewhere the search did not
//! think there was one. Prepared once and reused, because the alternative is
//! an allocation per line of every file, on every keystroke.

use std::collections::{HashSet, VecDeque};
use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::Result;
use regex::{Regex, RegexBuilder};

use crate::files;
use crate::parallel::{self, par_map};

/// Whether a hit came from a file's name or from a line inside it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HitKind {
    /// The query matched the file's name.
    Name,
    /// The query matched a line inside the file.
    Content,
}

/// One match. Carries enough to jump straight to it: the file, the line, and
/// the character column, which `App::place_cursor_on` feeds to `Editor::goto`.
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub path: PathBuf,
    pub kind: HitKind,
    /// 0-based line number; 0 for name hits.
    pub line: usize,
    /// 0-based character index of the match within `text`.
    pub col: usize,
    /// The matching line, for display. Name hits carry the file name.
    pub text: String,
}

/// Hits one search will collect before it stops looking.
///
/// Five hundred is far more than anyone reads and little enough to gather
/// between keystrokes. It was a setting; nobody wants to be asked how much of
/// their own project to search, and the two answers that differ from this one
/// are "slower" and "less".
pub const MAX_RESULTS: usize = 500;

/// Traversal limits, built from the live config by `App::search_opts` so
/// `*set search_ignore ...` takes effect on the next keystroke.
#[derive(Debug, Clone)]
pub struct Opts {
    /// Stop collecting past this many hits. The search box runs on every
    /// keystroke, so an unbounded result set on a one-letter query would
    /// stall the UI.
    pub max_results: usize,
    /// Directory names never walked into, matched exactly: `target`, not
    /// `*/target/*`.
    pub ignore: Vec<String>,
    /// Whether dotfiles and dot-directories are searched at all.
    pub show_hidden: bool,
}

/// What the tests search with: the shipped config's ignore list, so a test
/// search skips what a user's does.
#[cfg(test)]
impl Default for Opts {
    fn default() -> Self {
        Self {
            max_results: MAX_RESULTS,
            ignore: crate::config::Config::default().search_ignore,
            show_hidden: false,
        }
    }
}

/// What a replace did, or what one would do. Used both to describe the change
/// afterwards and to fill in the confirmation prompt beforehand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Report {
    pub files: usize,
    pub occurrences: usize,
}

/// Version control's own folders, never walked whatever `ignore` says:
/// nothing in them is a file of the project, and a replace across the project
/// must never rewrite a repository's insides.
const NEVER_WALKED: &[&str] = &[".git", ".hg", ".svn"];

/// Files above this are skipped: a search box should not stall on a dump.
const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
/// Long lines are truncated for display, not skipped.
const MAX_LINE_DISPLAY: usize = 400;

/// A search under a folder, of the names and contents of its files or only of what is
/// in them. Name matches come first, then content matches in directory order.
///
/// The ordering is why hits are collected into two vectors: typing part of a
/// filename should surface the file itself, not the forty lines that happen to
/// mention it. Case folding is decided once from the query and applied to both.
///
/// It is as far as [`Search::go_on`] has got with it. That may be all of it at once,
/// and in a project of a usual size is before anybody could tell. In somebody's
/// whole home folder it is a while, and whoever is typing should not have to wait
/// for it.
#[derive(Debug, Clone)]
pub struct Search {
    matcher: Matcher,
    /// Whether the name of a file counts as well.
    named: bool,
    /// Whether it has to be a word of its own.
    whole: bool,
    files: Files,
    names: Vec<Hit>,
    contents: Vec<Hit>,
    most: usize,
    pub began: Instant,
}

impl Search {
    /// One for `query`, which has not looked at anything yet, or `None` if that is
    /// nothing to look for.
    pub fn new(root: &Path, query: &str, opts: &Opts) -> Option<Self> {
        Some(Self::with(Matcher::new(query)?, root, opts))
    }

    /// One for every line with `what` on it, exactly as it is written: what `goto word`
    /// and `goto text` look through when no file is named.
    pub fn lines(root: &Path, what: &str, whole: bool, opts: &Opts) -> Option<Self> {
        Some(Self {
            named: false,
            whole,
            ..Self::with(Matcher::new(what)?, root, opts)
        })
    }

    fn with(matcher: Matcher, root: &Path, opts: &Opts) -> Self {
        Self {
            matcher,
            named: true,
            whole: false,
            files: Files::new(root, opts),
            names: Vec::new(),
            contents: Vec::new(),
            most: opts.max_results,
            began: Instant::now(),
        }
    }

    /// Everything found so far.
    pub fn hits(&self) -> Vec<Hit> {
        [&self.names[..], &self.contents].concat()
    }

    /// Go on with it until there is no more to find, or until it is `until`. Whether
    /// there is no more. It gets somewhere each time, however late it is.
    pub fn go_on(&mut self, until: Option<Instant>) -> bool {
        while self.names.len() + self.contents.len() < self.most {
            // A file only comes back when the query is somewhere in it, so splitting
            // into lines happens only where there is something to find.
            let matcher = &self.matcher;
            let having = |_: &Path, text: String| matcher.is_in(&text).then_some(text);
            let Some(some) = self.files.next(until, having) else {
                return true;
            };
            for (path, text) in some {
                self.take(&path, text);
            }
            if is_past(until) {
                return false;
            }
        }
        true
    }

    /// Look through one file, whose `text` this is if it may have something to find in
    /// it, as far as more is wanted.
    pub fn take(&mut self, path: &Path, text: Option<String>) {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if self.named
            && self.names.len() + self.contents.len() < self.most
            && let Some(col) = self.matcher.first(&name)
        {
            self.names.push(Hit {
                path: path.to_path_buf(),
                kind: HitKind::Name,
                line: 0,
                col,
                text: name,
            });
        }
        for (line, text) in text.iter().flat_map(|text| text.lines()).enumerate() {
            if self.names.len() + self.contents.len() >= self.most {
                return;
            }
            let found = match self.whole {
                true => self.matcher.first_word(text),
                false => self.matcher.first(text),
            };
            if let Some(col) = found {
                self.contents.push(Hit {
                    path: path.to_path_buf(),
                    kind: HitKind::Content,
                    line,
                    col,
                    text: truncate(text, MAX_LINE_DISPLAY),
                });
            }
        }
    }
}

/// Whether it is `until` already, if there is a limit.
pub fn is_past(until: Option<Instant>) -> bool {
    until.is_some_and(|until| Instant::now() >= until)
}

/// The files of a project, read a few at a time.
///
/// Folders are only listed as their turn comes, so whoever soon has enough never sees
/// most of them.
#[derive(Debug, Clone)]
struct Files {
    walk: Walk,
    /// Listed, and not read yet.
    listed: VecDeque<PathBuf>,
}

impl Files {
    fn new(root: &Path, opts: &Opts) -> Self {
        Self {
            walk: Walk::new(root, opts),
            listed: VecDeque::new(),
        }
    }

    /// The next of them, each with what `read` makes of its text if it has any, or `None`
    /// once there are no more.
    ///
    /// As many are read at once as keep every core busy, and come back in order, so all
    /// that is found is found where a plain loop would. When it is `until` no other is
    /// begun, and those are left for the next time. It may be so late that there were
    /// only folders to list this time.
    fn next<R: Send>(
        &mut self,
        until: Option<Instant>,
        read: impl Fn(&Path, String) -> Option<R> + Sync,
    ) -> Option<Vec<(PathBuf, Option<R>)>> {
        let batch = parallel::threads() * 32;
        while self.listed.len() < batch
            && let Some(folder) = self.walk.next()
        {
            self.listed.extend(folder.files);
            if is_past(until) {
                return Some(Vec::new());
            }
        }
        if self.listed.is_empty() {
            return None;
        }
        let some = self.listed.make_contiguous();
        let some = &some[..batch.min(some.len())];
        let read = par_map(some, |i, path| {
            (i == 0 || !is_past(until))
                .then(|| files::read_text(path, MAX_FILE_BYTES).and_then(|text| read(path, text)))
        });
        let done = read.iter().take_while(|read| read.is_some()).count();
        let paths = self.listed.drain(..done);
        Some(paths.zip(read.into_iter().flatten()).collect())
    }
}

/// What a replace looks for: exact text, case and all, and whether it has to
/// stand as a word of its own.
///
/// Whole words is what a sentence means: `replace hi with hello` is about the
/// word, and leaves `this` and `high` alone. A needle that starts or ends with
/// something that is not a letter, digit or underscore only checks the ends
/// that are, so `replace -> with →` still finds every arrow.
///
/// Written between slashes, it is a pattern instead, see the module docs.
#[derive(Debug, Clone)]
pub struct Needle {
    /// As it was written, slashes and all.
    pub text: String,
    pub whole_words: bool,
    /// The pattern, when `text` is one.
    pattern: Option<Regex>,
}

/// Two needles are the same when they were written the same: a pattern is
/// made from its text and nothing else.
impl PartialEq for Needle {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text && self.whole_words == other.whole_words
    }
}

impl Eq for Needle {}

impl Needle {
    pub fn new(text: &str, whole_words: bool) -> Self {
        Self {
            text: text.to_string(),
            whole_words,
            pattern: None,
        }
    }

    /// The needle `text` says it is: a pattern when it is written between
    /// slashes, otherwise the text itself. A pattern that does not read as
    /// one says why.
    pub fn read(text: &str, whole_words: bool) -> Result<Self, String> {
        let Some(inner) = pattern_of(text) else {
            return Ok(Self::new(text, whole_words));
        };
        let pattern = Regex::new(inner).map_err(|e| not_a_pattern(&e))?;
        Ok(Self {
            text: text.to_string(),
            whole_words: false,
            pattern: Some(pattern),
        })
    }

    /// Byte ranges of every place it sits in `hay`, left to right, never
    /// overlapping. A pattern that matches nothing at all, as `/x*/` does
    /// between every two characters, is not a place.
    pub fn find_in(&self, hay: &str) -> Vec<Range<usize>> {
        if let Some(pattern) = &self.pattern {
            return pattern
                .find_iter(hay)
                .filter(|m| !m.is_empty())
                .map(|m| m.range())
                .collect();
        }
        if self.text.is_empty() {
            return Vec::new();
        }
        hay.match_indices(&self.text)
            .map(|(at, m)| at..at + m.len())
            .filter(|r| !self.whole_words || self.stands_alone(hay, r))
            .collect()
    }

    /// `hay` with every occurrence replaced, and how many there were. For a
    /// pattern, `$1` and `${name}` in `with` are what it captured.
    pub fn replace_in(&self, hay: &str, with: &str) -> (String, usize) {
        let found = self.find_in(hay);
        let mut out = String::with_capacity(hay.len());
        let mut from = 0;
        for r in &found {
            out.push_str(&hay[from..r.start]);
            match self
                .pattern
                .as_ref()
                .and_then(|p| p.captures_at(hay, r.start))
            {
                Some(caps) => caps.expand(with, &mut out),
                None => out.push_str(with),
            }
            from = r.end;
        }
        out.push_str(&hay[from..]);
        (out, found.len())
    }

    /// Whether the match at `r` is a word on its own: nothing word-like
    /// running into it at either end that is itself word-like.
    fn stands_alone(&self, hay: &str, r: &Range<usize>) -> bool {
        stands_alone(
            (self.text.chars().next(), self.text.chars().next_back()),
            (
                hay[..r.start].chars().next_back(),
                hay[r.end..].chars().next(),
            ),
        )
    }
}

/// Whether a match stands as a word of its own, given the first and last
/// characters of what was looked for and the characters either side of
/// where it was found. Only an end of the query that is word-like is
/// checked, so `->` is found between two words, see [`Needle`].
fn stands_alone(ends: (Option<char>, Option<char>), around: (Option<char>, Option<char>)) -> bool {
    let word = |c: Option<char>| c.is_some_and(is_word_char);
    !(word(ends.0) && word(around.0)) && !(word(ends.1) && word(around.1))
}

/// Letters, digits and the underscore: what a word, or a name in code, is
/// made of. And the marks that combine with a letter: `é` written as an `e`
/// and an accent is one letter, and a word does not end between the two.
pub fn is_word_char(c: char) -> bool {
    c.is_alphanumeric()
        || c == '_'
        || matches!(c, '\u{300}'..='\u{36f}' | '\u{1ab0}'..='\u{1aff}' | '\u{1dc0}'..='\u{1dff}' | '\u{20d0}'..='\u{20ff}' | '\u{fe20}'..='\u{fe2f}')
}

/// How many occurrences a `*replace` would rewrite, without touching anything, as far
/// as [`Count::go_on`] has got with it.
///
/// Runs before the confirmation prompt so the user is told the real scale of
/// what they are about to do. Deliberately a separate pass rather than a
/// dry-run flag on [`replace_all`]: the two are read by different code paths
/// and keeping them apart makes it impossible to accidentally write during a
/// count.
#[derive(Debug)]
pub struct Count {
    pub needle: Needle,
    files: Files,
    pub report: Report,
}

impl Count {
    pub fn new(root: &Path, needle: &Needle, opts: &Opts) -> Self {
        Self {
            needle: needle.clone(),
            files: Files::new(root, opts),
            report: Report::default(),
        }
    }

    /// Go on with it until everything is counted, or until it is `until`. Whether
    /// everything is.
    ///
    /// Files in `skip` are left out: the caller has a newer copy of them than
    /// the disk does (a buffer with unsaved edits) and counts that instead.
    pub fn go_on(&mut self, until: Option<Instant>, skip: &HashSet<PathBuf>) -> bool {
        if self.needle.text.is_empty() {
            return true;
        }
        let needle = &self.needle;
        let count =
            |path: &Path, text: String| (!skip.contains(path)).then(|| needle.find_in(&text).len());
        while let Some(some) = self.files.next(until, count) {
            for n in some.into_iter().filter_map(|(_, n)| n).filter(|n| *n > 0) {
                self.report.files += 1;
                self.report.occurrences += n;
            }
            if is_past(until) {
                return false;
            }
        }
        true
    }
}

/// Rewrite every occurrence across the project. Case-sensitive, literal.
/// Files that fail to write are reported rather than silently skipped.
///
/// There is no undo for this; it edits files on disk, not buffers. The
/// question a replace puts up first (see `app::plan`) is the only guard,
/// which is why it quotes the exact counts from [`Count`].
///
/// On partial failure it keeps going and returns an error naming every file it
/// could not write, so the user knows exactly what state the project is in.
/// `App::do_replace` then brings clean buffers up to date with what it wrote.
///
/// Files `skip` names are not touched: a buffer with unsaved edits is the
/// newer copy of its file, and writing under it would be undone by its next
/// save. The caller replaces in those buffers instead.
pub fn replace_all(
    root: &Path,
    needle: &Needle,
    replacement: &str,
    opts: &Opts,
    skip: &HashSet<PathBuf>,
) -> Result<Report> {
    if needle.text.is_empty() {
        return Ok(Report::default());
    }
    let mut report = Report::default();
    let mut failures: Vec<String> = Vec::new();
    let listing = Listing::whole(root, opts);
    for path in listing.files {
        if skip.contains(&path) {
            continue;
        }
        let Some(text) = files::read_text(&path, MAX_FILE_BYTES) else {
            continue;
        };
        let (changed, n) = needle.replace_in(&text, replacement);
        if n == 0 {
            continue;
        }
        match files::write(&path, &changed) {
            Ok(()) => {
                report.files += 1;
                report.occurrences += n;
            }
            Err(e) => {
                let name = path.strip_prefix(root).unwrap_or(&path);
                failures.push(format!("{}: {e}", name.display()));
            }
        }
    }
    if !failures.is_empty() {
        return Err(anyhow::anyhow!(
            "changed {} file(s); {} could not be written: {}",
            report.files,
            failures.len(),
            failures.join(", ")
        ));
    }
    Ok(report)
}

/// A prepared literal query.
///
/// Built once per search and reused for every line. That is the whole reason
/// it is a type rather than a function: a search runs over every line of every
/// file in the project on every keystroke, so anything allocated per call is
/// allocated tens of thousands of times per keypress.
///
/// Smart case is decided once, at construction, from the query, see
/// [`folds_case`].
#[derive(Debug, Clone)]
pub struct Matcher {
    /// The pattern, when the query is one, see the module docs. Everything
    /// below is for plain text, and unused then.
    pattern: Option<Regex>,
    /// The query as characters, for the case-folding scan.
    pat: Vec<char>,
    /// The query as it was written, for the case-sensitive path, where
    /// `str::find` beats anything character-by-character and allocates nothing.
    needle: String,
    /// The query as bytes, when it is ASCII (nearly always). Folding case is
    /// then a byte comparison rather than a Unicode lowercasing per
    /// character, which was most of what a lowercase search cost.
    ascii: Option<Vec<u8>>,
    fold: bool,
}

impl Matcher {
    /// Prepare a query. `None` for an empty one, which matches nothing rather
    /// than everything.
    pub fn new(query: &str) -> Option<Self> {
        let query = query.trim();
        if query.is_empty() {
            return None;
        }
        let pattern = match pattern_of(query) {
            Some(inner) => Some(
                RegexBuilder::new(inner)
                    .case_insensitive(folds_case(&without_escapes(inner)))
                    .build()
                    .ok()?,
            ),
            None => None,
        };
        Some(Self {
            pattern,
            pat: query.chars().collect(),
            needle: query.to_string(),
            ascii: query.is_ascii().then(|| query.as_bytes().to_vec()),
            fold: folds_case(query),
        })
    }

    /// Character index of the first match, if there is one.
    ///
    /// A *character* index, not a byte offset, because it ends up as an
    /// `Editor` cursor column, see the note on character indexing in
    /// `editor`.
    pub fn first(&self, haystack: &str) -> Option<usize> {
        if self.pattern.is_some() {
            return self.all(haystack).first().map(|&(start, _)| start);
        }
        let byte = match self.folded_ascii(haystack) {
            _ if !self.fold => haystack.find(&self.needle)?,
            Some(pat) => find_folded(haystack.as_bytes(), pat)?,
            None => {
                return haystack
                    .char_indices()
                    .position(|(byte, _)| self.at(haystack, byte));
            }
        };
        Some(haystack[..byte].chars().count())
    }

    /// Character column of the first place the query stands as a word of its
    /// own: the same match as [`Matcher::first`], with the ones inside a
    /// longer word passed over. What `goto word` looks for.
    pub fn first_word(&self, haystack: &str) -> Option<usize> {
        let chars: Vec<char> = haystack.chars().collect();
        let ends = (self.pat.first().copied(), self.pat.last().copied());
        self.all(haystack).into_iter().find_map(|(start, end)| {
            let around = (
                start.checked_sub(1).map(|i| chars[i]),
                chars.get(end).copied(),
            );
            stands_alone(ends, around).then_some(start)
        })
    }

    /// Whether the query is anywhere in `haystack`: [`Matcher::first`]
    /// without the counting of characters up to it. How a whole file is
    /// checked before it is split into lines.
    pub fn is_in(&self, haystack: &str) -> bool {
        if let Some(pattern) = &self.pattern {
            return pattern.is_match(haystack);
        }
        match self.folded_ascii(haystack) {
            _ if !self.fold => haystack.contains(&self.needle),
            Some(pat) => find_folded(haystack.as_bytes(), pat).is_some(),
            None => haystack
                .char_indices()
                .any(|(byte, _)| self.at(haystack, byte)),
        }
    }

    /// The query's bytes, when folding case can be done on bytes.
    ///
    /// That takes an ASCII query, and nothing else: an ASCII byte never
    /// appears inside a longer UTF-8 character, so a byte-wise match is a
    /// character-wise one, whatever else the text has in it. The one thing
    /// outside ASCII that lowercases *into* it is the Kelvin sign, `K` → `k`,
    /// and text with one in it takes the long way round so it still matches.
    fn folded_ascii(&self, haystack: &str) -> Option<&[u8]> {
        self.ascii
            .as_deref()
            .filter(|_| !haystack.contains('\u{212A}'))
    }

    /// Every non-overlapping match, as character ranges.
    ///
    /// Character ranges rather than byte ranges because the caller is `ui`,
    /// which cuts drawn spans at character boundaries. Non-overlapping because
    /// these become highlights on screen, and two overlapping highlights are
    /// one highlight to look at.
    pub fn all(&self, haystack: &str) -> Vec<(usize, usize)> {
        if let Some(pattern) = &self.pattern {
            // Bytes to characters, counted as the matches come, left to right.
            let (mut byte, mut chars) = (0, 0);
            let mut to_chars = |at: usize| {
                chars += haystack[byte..at].chars().count();
                byte = at;
                chars
            };
            return pattern
                .find_iter(haystack)
                .filter(|m| !m.is_empty())
                .map(|m| (to_chars(m.start()), to_chars(m.end())))
                .collect();
        }
        let mut out = Vec::new();
        let mut resume = 0;
        for (i, (byte, _)) in haystack.char_indices().enumerate() {
            if i < resume {
                continue;
            }
            if self.at(haystack, byte) {
                resume = i + self.pat.len();
                out.push((i, resume));
            }
        }
        out
    }

    /// Whether the query sits at this byte offset. Compares characters as they
    /// come rather than folding the line first, so nothing is allocated and a
    /// character whose lowercase form is a different length cannot shift the
    /// answer.
    fn at(&self, haystack: &str, byte: usize) -> bool {
        let mut chars = haystack[byte..].chars();
        self.pat.iter().all(|&want| match chars.next() {
            Some(c) if self.fold => c.to_lowercase().eq(want.to_lowercase()),
            Some(c) => c == want,
            None => false,
        })
    }
}

/// Byte offset of the first place `pat` sits in `hay`, ignoring ASCII case.
/// `pat` is lowercase already: a query that folds has no capitals in it.
fn find_folded(hay: &[u8], pat: &[u8]) -> Option<usize> {
    let (&first, rest) = pat.split_first()?;
    let upper = first.to_ascii_uppercase();
    let last = hay.len().checked_sub(pat.len())?;
    (0..=last).find(|&i| {
        (hay[i] == first || hay[i] == upper) && hay[i + 1..i + pat.len()].eq_ignore_ascii_case(rest)
    })
}

/// What is between the slashes of a query written as a pattern, `/like
/// this/`, see the module docs.
pub fn pattern_of(query: &str) -> Option<&str> {
    let inner = query.trim().strip_prefix('/')?.strip_suffix('/')?;
    (!inner.is_empty()).then_some(inner)
}

/// Why a query written as a pattern is not one, or `None` when it is, or is
/// not written as one at all.
pub fn pattern_error(query: &str) -> Option<String> {
    Regex::new(pattern_of(query)?)
        .err()
        .map(|e| not_a_pattern(&e))
}

/// A pattern's error, in a line: the regex crate's own message draws the
/// pattern with a caret under the trouble, over several lines.
fn not_a_pattern(e: &regex::Error) -> String {
    let said = e.to_string();
    let why = said
        .lines()
        .rev()
        .find_map(|l| l.trim().strip_prefix("error: "))
        .unwrap_or("it does not read as one");
    format!("not a pattern: {why}")
}

/// A pattern without its escapes, for smart case to look at: `\W` and `\S`
/// are kinds of character, not capitals.
fn without_escapes(pattern: &str) -> String {
    let mut out = String::new();
    let mut chars = pattern.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            chars.next();
        } else {
            out.push(c);
        }
    }
    out
}

/// Whether a query is matched case-insensitively.
///
/// Smart case, in one place: all-lowercase ignores case, any capital does not.
/// Every match in the program goes through [`Matcher`], which asks here, so
/// the preview pane cannot disagree with the result list about what counts.
fn folds_case(query: &str) -> bool {
    !query.chars().any(char::is_uppercase)
}

/// Cut a line down for display. Long lines are shortened, never skipped: the
/// hit is still real, there is just no room to show all of it.
fn truncate(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        s.chars().take(max_chars).collect()
    }
}

/// Every folder under a root, that one first, and the files in each, in sorted order.
/// Each is looked into when it is asked for.
///
/// Shared with the commands, so the two always agree on what the project
/// contains. Iterative with an explicit stack rather than recursive, so a
/// pathologically deep tree cannot blow the call stack.
///
/// Symlinks are skipped entirely, not just not-followed. A link pointing back
/// up its own tree would otherwise loop forever, and there is no sane way to
/// present the same file twice under two paths.
///
/// Directories are pushed reversed so the stack pops them in sorted order,
/// which is what makes results stable between runs.
#[derive(Debug, Clone)]
struct Walk {
    root: PathBuf,
    opts: Opts,
    stack: Vec<PathBuf>,
}

/// One of them.
struct Folder {
    path: PathBuf,
    files: Vec<PathBuf>,
}

impl Walk {
    fn new(root: &Path, opts: &Opts) -> Self {
        Self {
            root: root.to_path_buf(),
            opts: opts.clone(),
            stack: vec![root.to_path_buf()],
        }
    }
}

impl Iterator for Walk {
    type Item = Folder;

    fn next(&mut self) -> Option<Folder> {
        let path = self.stack.pop()?;
        let mut files = Vec::new();
        let mut dirs = Vec::new();
        let beyond = path != self.root && files::made_up(&path);
        let entries = (!beyond).then(|| fs::read_dir(&path).ok()).flatten();
        for entry in entries.into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if self.opts.ignore.contains(&name) || NEVER_WALKED.contains(&name.as_str()) {
                continue;
            }
            if !self.opts.show_hidden && name.starts_with('.') {
                continue;
            }
            // Do not follow symlinks: a link back up the tree would loop.
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            match ft.is_dir() {
                true => dirs.push(entry.path()),
                false => files.push(entry.path()),
            }
        }
        files.sort();
        dirs.sort();
        // Pushed reversed so the stack pops them in sorted order.
        self.stack.extend(dirs.into_iter().rev());
        Some(Folder { path, files })
    }
}

/// Every file and folder of a project by name, as far as [`Listing::go_on`] has got:
/// what a command looks a name up in.
#[derive(Debug)]
pub struct Listing {
    walk: Walk,
    pub files: Vec<PathBuf>,
    /// Empty ones too, since `goto folder notes` has to find a folder with nothing in
    /// it as well. The root itself is not one of them.
    pub folders: Vec<PathBuf>,
}

impl Listing {
    pub fn new(root: &Path, opts: &Opts) -> Self {
        Self {
            walk: Walk::new(root, opts),
            files: Vec::new(),
            folders: Vec::new(),
        }
    }

    /// All of one at once.
    pub fn whole(root: &Path, opts: &Opts) -> Self {
        let mut listing = Self::new(root, opts);
        listing.go_on(None);
        listing
    }

    /// Go on with it until everything is listed, or until it is `until`. Whether
    /// everything is.
    pub fn go_on(&mut self, until: Option<Instant>) -> bool {
        while let Some(folder) = self.walk.next() {
            self.files.extend(folder.files);
            if folder.path != self.walk.root {
                self.folders.push(folder.path);
            }
            if is_past(until) {
                return false;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Everything a search finds.
    fn search(root: &Path, query: &str, opts: &Opts) -> Vec<Hit> {
        let mut search = Search::new(root, query, opts).expect("something to look for");
        assert!(search.go_on(None));
        search.hits()
    }

    fn count(root: &Path, needle: &Needle, opts: &Opts) -> Report {
        let mut count = Count::new(root, needle, opts);
        assert!(count.go_on(None, &HashSet::new()));
        count.report
    }

    #[test]
    fn a_query_between_slashes_is_a_pattern() {
        let m = Matcher::new("/fn \\w+/").unwrap();
        assert_eq!(m.first("pub fn main() {}"), Some(4));
        assert_eq!(m.all("fn a(); fn bc();"), [(0, 4), (8, 13)]);
        assert!(!m.is_in("function"), "a space is a space");
        // Smart case, escapes aside: `\w` is no capital.
        assert!(Matcher::new("/FN/").unwrap().first("fn").is_none());
        assert!(Matcher::new("/fn/").unwrap().first("FN").is_some());
        // Columns are characters, wherever the match is.
        assert_eq!(
            Matcher::new("/b+/").unwrap().all("ébb é b"),
            [(1, 3), (6, 7)]
        );
    }

    #[test]
    fn a_pattern_that_does_not_read_says_why_and_finds_nothing() {
        assert!(Matcher::new("/(oops/").is_none());
        let why = pattern_error("/(oops/").unwrap();
        assert!(
            why.starts_with("not a pattern: ") && !why.contains('\n'),
            "{why}"
        );
        assert_eq!(pattern_error("/fine/"), None);
        assert_eq!(pattern_error("plain"), None);
        assert_eq!(pattern_of("/"), None, "a slash alone is a slash");
        assert_eq!(pattern_of("//"), None);
    }

    #[test]
    fn a_pattern_replaces_with_what_it_captured() {
        let n = Needle::read("/(\\w+)@old/", true).unwrap();
        let (out, count) = n.replace_in("ann@old, bob@old, cy@new", "$1@new");
        assert_eq!(out, "ann@new, bob@new, cy@new");
        assert_eq!(count, 2);
        assert!(
            Needle::read("/x*/", false)
                .unwrap()
                .find_in("abc")
                .is_empty(),
            "nothing is not a place"
        );
        assert!(Needle::read("/[/", false).is_err());
    }

    fn fixture() -> tempfile::TempDir {
        let td = tempfile::tempdir().unwrap();
        let r = td.path();
        fs::create_dir_all(r.join("notes")).unwrap();
        fs::create_dir_all(r.join("src")).unwrap();
        fs::create_dir_all(r.join("target")).unwrap();
        fs::write(
            r.join("notes/design.md"),
            "# Design\n\nthe Widget plan\nwidget again\n",
        )
        .unwrap();
        fs::write(r.join("src/widget.py"), "class Widget:\n    pass\n").unwrap();
        fs::write(r.join("README.md"), "nothing to see\n").unwrap();
        fs::write(r.join("target/widget.o"), "widget widget widget\n").unwrap();
        fs::write(r.join(".hidden.md"), "widget in a dotfile\n").unwrap();
        fs::write(r.join("blob.bin"), [b'w', b'i', 0, b'd']).unwrap();
        td
    }

    fn names(hits: &[Hit]) -> Vec<String> {
        hits.iter()
            .map(|h| h.path.file_name().unwrap().to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn a_word_does_not_end_at_an_accent() {
        // `cafe` and then a combining acute is `café`, not `cafe` followed by
        // something else.
        let whole = Needle::new("cafe", true);
        assert!(whole.find_in("cafe\u{301} au lait").is_empty());
        assert_eq!(whole.find_in("cafe au lait").len(), 1);
        let m = Matcher::new("cafe").unwrap();
        assert_eq!(m.first_word("un cafe\u{301}"), None);
        assert_eq!(m.first_word("un cafe"), Some(3));
    }

    #[test]
    fn finds_matches_in_names_and_contents_with_names_first() {
        let td = fixture();
        let hits = search(td.path(), "widget", &Opts::default());
        assert_eq!(hits[0].kind, HitKind::Name);
        assert_eq!(hits[0].text, "widget.py");
        assert!(hits[1..].iter().all(|h| h.kind == HitKind::Content));
    }

    #[test]
    fn a_search_that_is_left_again_and_again_finds_the_same() {
        let td = fixture();
        for n in 0..40 {
            let folder = td.path().join(format!("folder{:02}", n % 8));
            fs::create_dir_all(&folder).unwrap();
            fs::write(
                folder.join(format!("widget{n}.md")),
                "a widget\nanother widget\n",
            )
            .unwrap();
        }
        for max_results in [MAX_RESULTS, 25] {
            let opts = Opts {
                max_results,
                ..Opts::default()
            };
            let all = search(td.path(), "widget", &opts);
            let mut bit_by_bit = Search::new(td.path(), "widget", &opts).unwrap();
            let mut before = Vec::new();
            let mut left = 0;
            while !bit_by_bit.go_on(Some(Instant::now())) {
                let now = bit_by_bit.hits();
                assert!(
                    before.iter().all(|hit| now.contains(hit)),
                    "none goes again"
                );
                (before, left) = (now, left + 1);
            }
            assert!(left > 10, "it got to the end in {left} steps");
            assert_eq!(bit_by_bit.hits(), all);
        }
    }

    #[test]
    fn lowercase_queries_ignore_case_but_mixed_case_does_not() {
        let td = fixture();
        let loose = search(td.path(), "widget", &Opts::default());
        assert!(
            loose.iter().any(|h| h.text.contains("the Widget plan")),
            "a lowercase query matches the capitalised line"
        );
        let strict = search(td.path(), "Widget", &Opts::default());
        assert!(
            !strict.iter().any(|h| h.text == "widget again"),
            "a capitalised query does not match lowercase text"
        );
    }

    #[test]
    fn reports_the_line_and_column_of_each_match() {
        let td = fixture();
        let hits = search(td.path(), "again", &Opts::default());
        let hit = hits.iter().find(|h| h.kind == HitKind::Content).unwrap();
        assert_eq!(hit.line, 3, "0-based line number");
        assert_eq!(hit.col, 7, "character index within the line");
        assert_eq!(hit.text, "widget again");
    }

    #[test]
    fn skips_ignored_directories_dotfiles_and_binaries() {
        let td = fixture();
        let found = names(&search(td.path(), "widget", &Opts::default()));
        assert!(!found.iter().any(|n| n == "widget.o"), "target/ is ignored");
        assert!(!found.iter().any(|n| n == ".hidden.md"), "dotfiles skipped");
        assert!(!found.iter().any(|n| n == "blob.bin"), "binaries skipped");
    }

    #[test]
    fn show_hidden_brings_dotfiles_into_the_search() {
        let td = fixture();
        let opts = Opts {
            show_hidden: true,
            ..Opts::default()
        };
        let found = names(&search(td.path(), "widget", &opts));
        assert!(found.iter().any(|n| n == ".hidden.md"));
    }

    #[test]
    fn a_matcher_finds_every_occurrence_not_just_the_first() {
        let m = Matcher::new("wid").unwrap();
        assert_eq!(m.all("wid a wid b wid"), [(0, 3), (6, 9), (12, 15)]);
        assert_eq!(m.first("wid a wid"), Some(0));
        assert_eq!(m.first("nothing here"), None);
    }

    #[test]
    fn a_matcher_never_returns_overlapping_ranges() {
        // "aa" in "aaaa" is two matches, not three: they become highlights,
        // and overlapping highlights are one highlight to look at.
        let m = Matcher::new("aa").unwrap();
        assert_eq!(m.all("aaaa"), [(0, 2), (2, 4)]);
    }

    #[test]
    fn a_matcher_is_smart_cased_the_same_way_the_search_is() {
        let lower = Matcher::new("widget").unwrap();
        assert_eq!(lower.all("Widget widget WIDGET").len(), 3, "all of them");

        let mixed = Matcher::new("Widget").unwrap();
        assert_eq!(mixed.all("Widget widget WIDGET"), [(0, 6)], "only the one");
    }

    #[test]
    fn a_matcher_reports_character_positions_not_byte_positions() {
        let m = Matcher::new("plan").unwrap();
        // Four characters, ten bytes, before the match.
        assert_eq!(m.all("日本語です the plan"), [(10, 14)]);
        assert_eq!(m.first("日本語です the plan"), Some(10));
    }

    #[test]
    fn a_matcher_folds_case_beyond_ascii() {
        let m = Matcher::new("straße").unwrap();
        assert_eq!(m.all("die STRASSE").len(), 0, "not the same characters");
        assert_eq!(m.all("die Straße"), [(4, 10)]);
    }

    #[test]
    fn an_empty_query_matches_nothing_rather_than_everything() {
        assert!(Matcher::new("").is_none());
        assert!(Matcher::new("   ").is_none());
    }

    #[test]
    fn an_empty_query_finds_nothing() {
        let td = fixture();
        assert!(Search::new(td.path(), "", &Opts::default()).is_none());
        assert!(Search::new(td.path(), "   ", &Opts::default()).is_none());
    }

    #[test]
    fn results_are_capped() {
        let td = tempfile::tempdir().unwrap();
        let body: String = (0..200).map(|_| "needle\n").collect();
        fs::write(td.path().join("many.txt"), body).unwrap();
        let opts = Opts {
            max_results: 10,
            ..Opts::default()
        };
        assert!(search(td.path(), "needle", &opts).len() <= 10);
    }

    #[test]
    fn count_reports_files_and_occurrences_without_changing_anything() {
        let td = fixture();
        let before = fs::read_to_string(td.path().join("notes/design.md")).unwrap();
        let needle = Needle::new("widget", false);
        let report = count(td.path(), &needle, &Opts::default());
        assert_eq!(report.files, 1, "only the lowercase spelling, in one file");
        assert_eq!(report.occurrences, 1);
        assert_eq!(
            fs::read_to_string(td.path().join("notes/design.md")).unwrap(),
            before
        );
    }

    #[test]
    fn replace_rewrites_every_occurrence_across_the_project() {
        let td = fixture();
        let report = replace_all(
            td.path(),
            &Needle::new("widget", false),
            "gadget",
            &Opts::default(),
            &HashSet::new(),
        )
        .unwrap();
        assert_eq!(report.occurrences, 1);
        let design = fs::read_to_string(td.path().join("notes/design.md")).unwrap();
        assert!(design.contains("gadget again"));
        assert!(
            design.contains("the Widget plan"),
            "replace is case-sensitive"
        );
    }

    #[test]
    fn replace_leaves_ignored_and_binary_files_alone() {
        let td = fixture();
        replace_all(
            td.path(),
            &Needle::new("widget", false),
            "gadget",
            &Opts::default(),
            &HashSet::new(),
        )
        .unwrap();
        assert_eq!(
            fs::read_to_string(td.path().join("target/widget.o")).unwrap(),
            "widget widget widget\n",
            "an ignored directory is never rewritten"
        );
        assert_eq!(
            fs::read(td.path().join("blob.bin")).unwrap(),
            [b'w', b'i', 0, b'd'],
            "a binary file is never rewritten"
        );
    }

    #[test]
    fn replacing_nothing_is_a_no_op() {
        let td = fixture();
        let report = replace_all(
            td.path(),
            &Needle::new("", false),
            "x",
            &Opts::default(),
            &HashSet::new(),
        )
        .unwrap();
        assert_eq!(report, Report::default());
        let report = replace_all(
            td.path(),
            &Needle::new("absent-string", false),
            "x",
            &Opts::default(),
            &HashSet::new(),
        )
        .unwrap();
        assert_eq!(report.files, 0);
    }

    #[test]
    fn a_symlink_loop_does_not_hang_the_walk() {
        let td = tempfile::tempdir().unwrap();
        let root = td.path();
        fs::write(root.join("a.txt"), "needle\n").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(root, root.join("loop")).unwrap();
        let hits = search(root, "needle", &Opts::default());
        assert_eq!(hits.len(), 1);
    }

    // ---- whole words -------------------------------------------------------

    #[test]
    fn a_whole_word_needle_leaves_longer_words_alone() {
        let n = Needle::new("hi", true);
        let (out, count) = n.replace_in("hi there, this is high. Hi! (hi)", "hello");
        assert_eq!(out, "hello there, this is high. Hi! (hello)");
        assert_eq!(count, 2, "case-sensitive, and only where it stands alone");
    }

    #[test]
    fn a_needle_of_symbols_still_matches_between_words() {
        let n = Needle::new("->", true);
        let (out, count) = n.replace_in("a->b and c -> d", "→");
        assert_eq!(out, "a→b and c → d");
        assert_eq!(count, 2, "only the word-like ends are held to a boundary");
    }

    #[test]
    fn a_text_needle_matches_inside_words() {
        let n = Needle::new("ing", false);
        assert_eq!(n.replace_in("sing a song of singing", "ung").1, 3);
    }

    #[test]
    fn a_whole_word_count_and_replace_agree() {
        let td = fixture();
        fs::write(td.path().join("notes/words.md"), "hi this hi\nhigh hi\n").unwrap();
        let n = Needle::new("hi", true);
        let report = count(td.path(), &n, &Opts::default());
        assert_eq!((report.files, report.occurrences), (1, 3));
        replace_all(td.path(), &n, "hey", &Opts::default(), &HashSet::new()).unwrap();
        assert_eq!(
            fs::read_to_string(td.path().join("notes/words.md")).unwrap(),
            "hey this hey\nhigh hey\n"
        );
    }

    #[test]
    fn a_word_is_found_on_its_own_and_not_inside_another() {
        let m = Matcher::new("test").unwrap();
        assert_eq!(m.first_word("testing the test"), Some(12));
        assert_eq!(m.first_word("attest, contest"), None);
        assert_eq!(m.first_word("Test it"), Some(0), "smart case still applies");
    }

    #[test]
    fn walking_with_folders_lists_empty_ones_too() {
        let td = fixture();
        fs::create_dir_all(td.path().join("empty/inner")).unwrap();
        let listing = Listing::whole(td.path(), &Opts::default());
        let names: Vec<String> = listing
            .folders
            .iter()
            .map(|p| {
                p.strip_prefix(td.path())
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        assert!(names.contains(&"empty".to_string()), "{names:?}");
        assert!(names.contains(&"empty/inner".to_string()), "{names:?}");
        assert!(
            !names.contains(&"target".to_string()),
            "ignored stays ignored"
        );
    }

    #[test]
    fn lines_are_found_with_a_word_or_with_anything_in_it() {
        let td = fixture();
        fs::write(td.path().join("notes/words.md"), "hi this hi\nthis\n hi\n").unwrap();
        let found = |what: &str, whole| -> Vec<(String, usize, usize)> {
            let opts = Opts::default();
            let mut lines = Search::lines(td.path(), what, whole, &opts).unwrap();
            assert!(lines.go_on(None));
            let hits = lines.hits();
            assert!(hits.iter().all(|h| h.kind == HitKind::Content));
            let place = |(h, name): (&Hit, String)| (name, h.line, h.col);
            hits.iter().zip(names(&hits)).map(place).collect()
        };
        let words = |places: &[(usize, usize)]| -> Vec<(String, usize, usize)> {
            let place = |&(line, col): &(usize, usize)| ("words.md".to_string(), line, col);
            places.iter().map(place).collect()
        };
        assert_eq!(found("hi", true), words(&[(0, 0), (2, 1)]));
        assert_eq!(found("his", false), words(&[(0, 4), (1, 1)]));
        let design = |line, col| ("design.md".to_string(), line, col);
        let widgets = found("widget", true);
        assert_eq!(widgets[..2], [design(2, 4), design(3, 0)]);
        assert_eq!(widgets.len(), 3, "and a class in widget.py: {widgets:?}");
    }
}
