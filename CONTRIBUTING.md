# Contributing

**AI policy.** I am open to AI and agentic coding, but the code written needs
to follow specific guidelines:

1. MUST be human readable, acceptable variable/function names.
2. Easily traceable, following a good program flow.
3. Contributors MUST look at and document code and code changes. You need to
   understand the code that is being written.

**Tests.** The three checks CI runs, and what a change has to pass:

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --all-targets
```

CI runs the tests on every system and processor in
[docs/everywhere.md](docs/everywhere.md), half of the processors under an
emulator. It starts tiny in a terminal on each: under 28 terminal names, at
several sizes, inside tmux and GNU screen, and in ones that read no UTF-8, have no
second screen, do not know their size, or answer nothing. And in Windows' own
console, the old kind as well as the new. A change that draws something has to
work in all of them.

32 bits and 64, and either end of a number first: do not count on the size of a
`usize`, or on the order of bytes in memory.

A version is released by tagging it; see `.github/workflows/release.yml`. GitHub
locks its files and its tag once it is out, so a mistake in one is for the next to
put right.
