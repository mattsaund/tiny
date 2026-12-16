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

CI runs them on Linux, macOS and Windows, and starts tiny in a terminal there:
under eleven terminal names, at several sizes, and inside tmux and GNU screen.
A version is released by tagging it; see `.github/workflows/release.yml`.
