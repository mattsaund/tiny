# Benchmarks

tiny against micro and Neovim, two other editors that live in the terminal
and color code as they show it. Each runs as it ships, in the same terminal,
on the same three files. Lower is better everywhere.

Measured on 2026-12-20 with tiny 0.9.6, micro 2.0.15 and Neovim 0.13.0, on
an Intel Core i7-14700K (20 cores, 28 threads) running Arch Linux. Each number
is the median of five runs.

## Memory

What the editor holds once the file is open and it has settled.

| file | tiny | micro | Neovim |
|---|---|---|---|
| 47 KB, 1,218 lines | **15.0 MB** | 26.5 MB | 24.3 MB |
| 3.1 MB, 100,000 lines | **22.1 MB** | 65.9 MB | 27.9 MB |
| 5 MB, 100,002 lines | **23.2 MB** | 70.2 MB | 29.7 MB |

## Opening a file

From starting the editor to the file's first line on screen.

| file | tiny | micro | Neovim |
|---|---|---|---|
| 47 KB | 14 ms | **11 ms** | 13 ms |
| 3.1 MB | 24 ms | 19 ms | **17 ms** |
| 5 MB | 24 ms | **18 ms** | **18 ms** |

## Typing

From a key reaching the editor to its letter on screen, at the top of the
file and at its end.

| file | tiny | micro | Neovim |
|---|---|---|---|
| 47 KB | 0.25 ms, 0.19 ms | 0.47 ms, 0.46 ms | **0.12 ms, 0.13 ms** |
| 3.1 MB | 0.22 ms, 0.19 ms | 0.37 ms, 0.36 ms | **0.15 ms, 0.13 ms** |
| 5 MB | 0.24 ms, 0.24 ms | 0.39 ms, 0.47 ms | **0.13 ms, 0.09 ms** |

## Doing nothing

CPU used over five seconds with the file open and nobody typing: none, for
all three, except micro on the 5 MB file, which kept 17% of a core busy.

## Size

| | tiny | micro | Neovim |
|---|---|---|---|
| the program | **5.89 MB** | 13.66 MB | 5.96 MB |
| with all it needs to run | **5.89 MB** | 13.66 MB | 39.46 MB |

tiny and micro are one file each. Neovim also needs its runtime files and 15
libraries (LuaJIT, libuv, tree-sitter and its grammars among them): 39.46 MB
in all, as Arch Linux installs them. tiny's size is its Linux x86_64 build;
the [README](../README.md) has every platform's.

## How it was measured

- Each editor runs in a pseudo-terminal of 120 by 40 that calls itself
  `xterm-256color`, and answers what an editor asks a terminal (where the
  cursor is, what kind of terminal it is, its colors) the way xterm does, so
  none of them sits waiting for an answer.
- Each has a home folder of its own, so nobody's settings are read. tiny runs
  with its defaults (the update check off), micro with an empty settings
  folder, and Neovim with `--clean` (no settings, no plugins) and `-n` (no
  swap file).
- The files are tiny's `src/app/plan.rs` as of 0.6.3 (47 KB), 100,000 lines of
  Rust from syn, regex-syntax, ratatui-core and syntect (3.1 MB), and a
  generated Rust file of 100,002 lines (5 MB).
- Memory is the resident memory of the editor and every process it started,
  1.5 seconds after the first screen. Neovim draws in one process and keeps
  the file in another, and both count.
- Idle CPU is counted over the five seconds after that.
- Typing is 20 keys at the top of the file (Neovim after `i`), then
  `Ctrl+End` to the end and, once the editor is quiet, 10 more. Each cell is
  the median of every key in the five runs.
