//! What the cursor is on, and what the right pane becomes because of it.
//!
//! The single seam between the two panes. The tree does not know the preview
//! exists and the preview does not know about the tree; they are coupled only
//! by [`App::sync_preview`], which runs after every cursor move and decides
//! which [`Preview`] the right pane is showing.
//!
//! # The order of the questions
//!
//! [`App::load_file_preview`] asks them in an order that matters. An already
//! open buffer wins over anything on disk, so a file with unsaved edits is
//! never re-read out from under them. Then media, which is described rather
//! than opened. Then the size ceiling. Only then is the file read, and only
//! then is it decided to be text or binary: a file that is not valid UTF-8,
//! or that holds a zero byte, is reported as binary rather than opened as
//! mojibake.
//!
//! # Prose and code are different files
//!
//! [`TextKind`] is what separates "this reads better wrapped and rendered"
//! from "this is source". It decides wrapping, and whether an unfocused
//! preview is formatted or the text itself. It never decides whether something
//! can be edited, or has line numbers: every text file opens into the editor
//! the same way, and every one is numbered.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use crate::files::{self, media, size};
use crate::text::editor::Editor;

use super::App;
use super::parts::display_name;

/// How a text file wants to be shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextKind {
    /// Rendered markdown.
    Markdown,
    /// Wrapped prose: notes, licenses, logs.
    Prose,
    /// Source, shown as it is written.
    Code,
}

impl TextKind {
    /// Whether an *unfocused* preview of this shows it rendered rather than as
    /// source. Prose and markdown read better formatted when there is no
    /// cursor in them; code is already at its most readable as itself.
    ///
    /// Says nothing about editing. Every text file opens into the editor the
    /// same way, see [`App::focus_editor`].
    pub fn reads_first(self) -> bool {
        self != TextKind::Code
    }
}

/// Extensionless files that are prose by convention rather than by suffix.
///
/// Without this, `LICENSE` and `README` would be classified as code, whose long
/// lines go on past the edge of the pane rather than being wrapped, which is
/// not what anyone wants from a license file.
pub(super) const PROSE_NAMES: &[&str] = &[
    // Not a spelling of ours: files really are named this, and matching one
    // is recognizing a name rather than writing a word.
    "LICENCE",
    "LICENSE",
    "COPYING",
    "NOTICE",
    "AUTHORS",
    "CONTRIBUTORS",
    "CHANGELOG",
    "CHANGES",
    "README",
    "TODO",
];

/// Decide how a text file should open.
///
/// Checked in order: markdown first (it is usually also in the prose list but
/// has a renderer of its own), then the configured prose extensions, then
/// anything else with an extension is code. Extensionless files fall back to
/// [`PROSE_NAMES`], and are code otherwise, which is the right default for a
/// `Makefile` or a shell script.
pub(super) fn text_kind(path: &Path, prose_exts: &[String]) -> TextKind {
    // Markdown is checked first: it is also in the prose list by default, but
    // it has a renderer of its own.
    if crate::text::markdown::is_markdown(path) {
        return TextKind::Markdown;
    }
    match path.extension().and_then(|e| e.to_str()) {
        Some(e) if prose_exts.iter().any(|p| p.eq_ignore_ascii_case(e)) => TextKind::Prose,
        Some(_) => TextKind::Code,
        None => {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_uppercase())
                .unwrap_or_default();
            if PROSE_NAMES.contains(&name.as_str()) {
                TextKind::Prose
            } else {
                TextKind::Code
            }
        }
    }
}

/// What the preview pane is showing for the current selection.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Preview {
    /// A text file with an open buffer. Notes and prose render when the tree
    /// has focus and show raw source while being edited.
    Buffer {
        path: PathBuf,
        kind: TextKind,
    },
    /// A picture, a video, a PDF or a sound. Described in words, not drawn;
    /// Enter hands it to the desktop's own viewer. See [`crate::files::media`].
    Media {
        path: PathBuf,
        kind: media::Kind,
        size: u64,
        info: media::Info,
    },
    Directory {
        path: PathBuf,
        entries: usize,
    },
    Binary {
        path: PathBuf,
        size: u64,
        kind: String,
    },
    Unreadable(String),
    #[default]
    Empty,
}

/// Files larger than this are not loaded into the editor. Shown as a
/// "large file" preview instead: the undo model snapshots whole buffers, so
/// there is a real ceiling on what can be edited comfortably.
pub(super) const MAX_EDIT_BYTES: u64 = 8 * 1024 * 1024;

/// A file's text, if the editor would open it: small enough to edit, and
/// text rather than bytes that happen to decode. What a command that works
/// on a file reads it with when it is not open, so it agrees with opening it.
pub(super) fn read_editable(path: &Path) -> Option<String> {
    String::from_utf8(files::read(path, MAX_EDIT_BYTES).ok()?)
        .ok()
        .filter(|text| !text.contains('\0'))
}

/// A human word for a non-text file, so the preview can say "archive" instead
/// of just "binary". PDFs and sound are not here: they are media, described
/// and opened by [`media`].
pub(super) fn binary_kind(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_lowercase)
        .as_deref()
    {
        Some("zip" | "gz" | "tar" | "xz" | "zst" | "7z") => "archive",
        Some("so" | "dll" | "dylib" | "o" | "a") => "object file",
        _ => "binary",
    }
}

impl Preview {
    /// The file or folder this shows, if it shows one.
    pub fn path(&self) -> Option<&Path> {
        match self {
            Preview::Buffer { path, .. }
            | Preview::Media { path, .. }
            | Preview::Directory { path, .. }
            | Preview::Binary { path, .. } => Some(path),
            Preview::Unreadable(_) | Preview::Empty => None,
        }
    }

    /// Follow a rename: what this shows, if it was `from` or inside it, is
    /// now in the same place under `to`.
    pub fn moved(&mut self, from: &Path, to: &Path) {
        if let Preview::Buffer { path, .. }
        | Preview::Media { path, .. }
        | Preview::Directory { path, .. }
        | Preview::Binary { path, .. } = self
            && path.starts_with(from)
        {
            *path = super::fileops::moved(path, from, to);
        }
    }
}

impl App {
    // ---- selection & preview ---------------------------------------------

    /// Re-flatten the tree and keep the cursor on the same *file*, not the same
    /// index.
    ///
    /// This is the difference between a refresh feeling stable and feeling like
    /// the list jumped: rows shift whenever anything above them is added,
    /// removed, expanded or collapsed, so the path is remembered and looked up
    /// again afterwards. Only when the file is genuinely gone does the index
    /// get clamped instead.
    pub(super) fn rebuild_rows(&mut self) {
        // Anything that rebuilds the rows can have changed what a folder
        // holds, and a remembered size is only worth having while it is true.
        self.size_cache.clear();
        let want = self.selected_path().map(Path::to_path_buf);
        self.rows = self.tree.flatten();
        if let Some(want) = want {
            if let Some(i) = self.rows.iter().position(|r| r.path == want) {
                self.selected = i;
            } else {
                self.selected = self.selected.min(self.rows.len().saturating_sub(1));
            }
        }
        // Whatever just changed about the tree, these rows are what is drawn
        // now, so this is what the disk should be compared against next.
        self.note_dirs();
        self.sync_preview();
    }

    /// Open every folder on the way to `path` and put the cursor on it.
    ///
    /// Necessary because the tree loads lazily: a file three directories deep
    /// does not exist as a row until its parents have been expanded. Returns
    /// false when the path is outside the project or could not be found, and
    /// still syncs the preview either way so the pane never shows something
    /// stale.
    ///
    /// A hidden path (`.env`, `.github/workflows/ci.yml`) is asked for by
    /// name, so hidden files are shown, the way `.` would show them: there
    /// is no row to put the cursor on otherwise, and opening the file is
    /// what was asked.
    pub(super) fn reveal(&mut self, path: &Path) -> bool {
        let root = self.tree.root_path().to_path_buf();
        // Two spellings of the same place. The tree's root has been through
        // `canonical`, and a path from somewhere else (git's idea of where a
        // file is, say) may not have been; or the other way round. A temp
        // directory under a symlink on macOS and an 8.3 short name such as
        // `RUNNER~1` on Windows both do this. Resolving *both* sides is the only
        // comparison that holds everywhere, and the part after the root is then
        // spelled the root's way, because that is how the rows are spelled.
        let rel: std::path::PathBuf = match path.strip_prefix(&root) {
            Ok(rel) => rel.to_path_buf(),
            Err(_) => {
                let resolved = crate::files::project::canonical(path);
                let root_resolved = crate::files::project::canonical(&root);
                let (Ok(p), Ok(r)) = (resolved, root_resolved) else {
                    return false;
                };
                match p.strip_prefix(&r) {
                    Ok(rel) => rel.to_path_buf(),
                    Err(_) => return false,
                }
            }
        };
        let path = root.join(&rel);
        let hidden = rel
            .components()
            .any(|c| c.as_os_str().to_string_lossy().starts_with('.'));
        if hidden && !self.tree.show_hidden() {
            self.tree.set_show_hidden(true);
            self.config.hidden_files = true;
        }
        let mut cur = root.clone();
        let mut way = vec![root];
        let parts: Vec<_> = rel.components().collect();
        for part in parts.iter().take(parts.len().saturating_sub(1)) {
            cur.push(part);
            self.tree.expand(&cur);
            way.push(cur.clone());
        }
        self.rows = self.tree.flatten();
        // A folder is read when it is opened, so a file made since, in another
        // window or by another program, is on disk and not in it yet. Asking
        // for the file by name is no reason to miss it.
        if path.exists() && !self.rows.iter().any(|r| r.path == path) {
            self.tree.refresh(&way);
            self.rows = self.tree.flatten();
        }
        // Opening folders on the way here read them; that reading is what the
        // disk watcher compares against from now on.
        self.note_dirs();
        match self.rows.iter().position(|r| r.path == path) {
            Some(i) => {
                self.selected = i;
                self.sync_preview();
                true
            }
            None => {
                self.sync_preview();
                false
            }
        }
    }

    /// Point the preview at whatever the cursor is now on, and reset its
    /// scroll.
    ///
    /// Measure what the cursor is on, for the end of the status line.
    ///
    /// A file is one `stat` and is measured every time, so saving one shows
    /// the new size immediately. A folder is a walk of everything under it,
    /// so it is measured once and remembered, see [`size`] for the budget
    /// that keeps the walk from being felt, and `size_cache` for how long the
    /// answer is kept.
    pub(super) fn note_size(&mut self) {
        let Some(row) = self.selected_row() else {
            self.cursor_size = None;
            return;
        };
        if !row.is_dir {
            self.cursor_size = size::of(&row.path);
            return;
        }
        let path = row.path.clone();
        if let Some(known) = self.size_cache.get(&path) {
            self.cursor_size = Some(*known);
            return;
        }
        let measured = size::of(&path);
        if let Some(size) = measured {
            self.size_cache.insert(path, size);
        }
        self.cursor_size = measured;
    }

    /// Called after every cursor move. This is the single seam between the two
    /// panes: the tree does not know about the preview and vice versa; they
    /// are coupled only here.
    ///
    /// A file only looked at in passing is let go of on the way past, so that
    /// arrowing down a folder of large files does not keep every one of them
    /// in memory, and on the watcher's list, for the rest of the session.
    pub(super) fn sync_preview(&mut self) {
        let leaving = match &self.preview {
            Preview::Buffer { path, .. } => Some(path.clone()),
            _ => None,
        };
        self.preview_selection();
        if let Some(path) = leaving {
            self.let_go_if_untouched(&path);
        }
    }

    /// Let go of the buffer for `path` when it holds nothing that reading the
    /// file again would not give back (see [`Editor::untouched`]) and no pane
    /// is showing it.
    fn let_go_if_untouched(&mut self, path: &Path) {
        let shown = self.preview.path() == Some(path)
            || self.split.as_ref().is_some_and(|s| {
                s.pinned
                    .iter()
                    .any(|(_, pane)| pane.preview.path() == Some(path))
            });
        if !shown && self.buffers.get(path).is_some_and(Editor::untouched) {
            self.buffers.remove(path);
        }
    }

    /// Make the preview whatever the browser's cursor is on.
    fn preview_selection(&mut self) {
        self.preview_scroll = 0;
        self.note_size();
        self.sync_pinned();
        let Some(row) = self.selected_row().cloned() else {
            self.preview = Preview::Empty;
            return;
        };
        if row.is_dir {
            if row.unreadable {
                self.preview = Preview::Unreadable(format!("cannot read {}", row.name));
                return;
            }
            let entries = crate::files::tree::entries(&row.path);
            self.preview = Preview::Directory {
                path: row.path,
                entries,
            };
            return;
        }
        self.preview = self.load_file_preview(&row.path);
    }

    /// Classify a file and, if it is text, open a buffer for it.
    ///
    /// Order matters. An already-open buffer wins over anything on disk, so a
    /// file with unsaved edits is never re-read out from under them. Then what is
    /// no file at all, whatever it is called. Then media, then the size ceiling,
    /// then a decode attempt: a file that is not valid UTF-8, or that contains a
    /// zero byte, is reported as binary rather than opened as mojibake.
    ///
    /// The `\0` check catches UTF-16 and similar, which decode as valid UTF-8
    /// often enough to slip past `from_utf8` alone.
    pub(super) fn load_file_preview(&mut self, path: &Path) -> Preview {
        // A buffer already open, possibly with unsaved edits, wins over disk.
        if self.buffers.contains_key(path) {
            return Preview::Buffer {
                path: path.to_path_buf(),
                kind: text_kind(path, &self.config.prose_extensions),
            };
        }
        let meta = match fs::metadata(path) {
            Ok(m) => m,
            Err(e) => return Preview::Unreadable(format!("{}: {e}", display_name(path))),
        };
        let size = meta.len();
        let binary = |kind: &str| Preview::Binary {
            path: path.to_path_buf(),
            size,
            kind: kind.into(),
        };
        if let Some(kind) = files::special(&meta) {
            return binary(kind);
        }

        let kind = media::classify(path);
        if kind != media::Kind::Other {
            return Preview::Media {
                path: path.to_path_buf(),
                kind,
                size,
                info: media::probe(path, kind),
            };
        }
        match files::read(path, MAX_EDIT_BYTES) {
            Ok(bytes) => match String::from_utf8(bytes) {
                Ok(text) if !text.contains('\0') => {
                    // A fresh buffer reports no edits, so the highlight cache
                    // would go on believing whatever it last knew about this
                    // path, which, after a rename or a delete, is a different
                    // file's contents.
                    self.highlight_cache.clear();
                    self.buffers.insert(
                        path.to_path_buf(),
                        Editor::from_str(path.to_path_buf(), &text),
                    );
                    // Stamped as it is read, so a write landing a moment later
                    // is a change and not the new normal, see `watch`.
                    self.note_file(path);
                    Preview::Buffer {
                        path: path.to_path_buf(),
                        kind: text_kind(path, &self.config.prose_extensions),
                    }
                }
                _ => binary(binary_kind(path)),
            },
            Err(e) if e.kind() == ErrorKind::FileTooLarge => binary("large file"),
            Err(e) => Preview::Unreadable(format!("{}: {e}", display_name(path))),
        }
    }

    /// Move the tree cursor by `delta` rows, clamped to the list. Only syncs
    /// the preview when the cursor actually moved, so holding a key at the end
    /// of the list does not re-read the same file repeatedly.
    pub(super) fn move_selection(&mut self, delta: isize) {
        if self.rows.is_empty() {
            return;
        }
        let last = self.rows.len() - 1;
        let next = (self.selected as isize + delta).clamp(0, last as isize) as usize;
        if next != self.selected {
            self.selected = next;
            self.sync_preview();
        }
    }

    pub(super) fn select_index(&mut self, i: usize) {
        let i = i.min(self.rows.len().saturating_sub(1));
        if i != self.selected {
            self.selected = i;
            self.sync_preview();
        }
    }
}
