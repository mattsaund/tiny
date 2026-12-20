//! A terminal for a program to run in: what kitty has for the shell in its
//! window, tiny has for the one in its pane (see `shell`).
//!
//! The system makes one that nobody sees, a pseudo-terminal, with two sides. The
//! program has the one, and takes it for a terminal like any other. tiny has the
//! other: what the program draws is read from it, and what is written to it are
//! keys to the program.
//!
//! tiny opens it by itself, rather than with a library, to have one wherever it
//! runs: the libraries there are know the systems most people use, and no others.
//! On Unix it takes a few calls to the C library, the same ones everywhere. On
//! Windows it is a ConPTY, which Windows has had since October 2018.
//!
//! The tests in `tests/terminals.rs` run tiny in one of these as well, so nothing
//! in here needs the rest of tiny.

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(unix)]
pub use unix::Pty;
#[cfg(windows)]
pub use windows::{Pty, exists};
