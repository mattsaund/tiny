//! Text, and what can be done to it.
//!
//! Everything here works on strings and knows nothing about panes, keys, or
//! the filesystem. That is the whole reason the folder exists: these are the
//! pieces with real algorithms in them, and keeping them free of `App` is
//! what lets each one be tested against plain input and plain output.
//!
//! - [`ascii`]: text for a terminal that does not read UTF-8.
//! - [`definitions`]: what a file of code defines, for `goto function`, read
//!   the same way in every language.
//! - [`editor`]: the buffer: lines, a cursor, and undo.
//! - [`markdown`]: markdown to styled terminal lines.
//! - [`highlight`]: syntax colors, and the parser-state cache that keeps
//!   them cheap.
//! - [`linediff`]: which lines differ from another version of the file,
//!   for the marks beside the line numbers.
//! - [`search`]: finding a string, in one file or in a whole project.
//! - [`tabs`]: the one rule for drawing a tab, shared by everything that
//!   draws text.
//!
//! [`search::Matcher`] is the one piece shared sideways: both the search
//! itself and the marking of hits in the preview go through it, so "what
//! counts as a match" is decided in exactly one place.

pub mod ascii;
pub mod definitions;
pub mod editor;
pub mod highlight;
pub mod linediff;
pub mod markdown;
pub mod search;
pub mod tabs;
