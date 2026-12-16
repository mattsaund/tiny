//! What a file of code defines, for `*goto function`.
//!
//! # Every language the same way
//!
//! A file is read with the grammar tiny colors it with, see
//! [`Highlighter::definitions`]. There are 221 of them, and a grammar marks
//! the name of what is defined, so no language needs a parser of its own.
//! None gets one: whatever is read here is read the same way in every
//! language. Where a grammar leaves a function given to a name, `square =
//! lambda`, as a plain variable, the same few rules find it in all of them.
//!
//! # A copy to read with, and only the answers kept
//!
//! A grammar builds its patterns the first time they are used, and keeps
//! them, along with what each thread that used them needed to run them. For
//! the one file being colored that is little. Reading a whole project, on
//! every core, it was eighty megabytes and more, held until tiny quit. So a
//! project is read with a copy of the grammars made for the reading, see
//! [`Highlighter::grammars`], and when the copy goes, everything it built goes
//! with it. What the reading found, the names and where they are, is small,
//! and `app::plan` keeps it for the next time.

use std::io::Read;
use std::path::Path;

use crate::text::highlight::{Highlighter, is_name_char};

/// Files past this size are not read: a megabyte of code is a generated file
/// or a bundled one, and nobody goes to a function in either.
const MAX_BYTES: u64 = 1024 * 1024;

/// Whether `path` is code, in a language with things to define: what is worth
/// reading for its definitions.
pub fn is_code(path: &Path, hl: &Highlighter) -> bool {
    hl.code_syntax(path, "").is_some()
}

/// Every callable thing defined in the first `lines` lines of `text`, the
/// file at `path`, as its name, line and character column: where `goto
/// function` lands. Test code is included: going to a test is a perfectly
/// good thing to want.
///
/// A file is read from its top, since what a line means depends on every line
/// above it, and as far as `lines` asks: a definition at line 20,000 is as good
/// a place to go as one at line 20, but past the last line a name is written
/// on, nothing defines it, see [`last_mention`].
pub fn defined_in(
    hl: &Highlighter,
    path: &Path,
    text: &str,
    lines: usize,
) -> Vec<(String, usize, usize)> {
    let first = text.lines().next().unwrap_or_default();
    let Some(syntax) = hl.code_syntax(path, first) else {
        return Vec::new();
    };
    hl.definitions(syntax, text, lines)
        .into_iter()
        .map(|d| (d.name, d.line, d.col))
        .collect()
}

/// The line `name` is last written on in `text`, counted from 0, as a word of
/// its own and in any case, or `None` when it is not written there at all.
///
/// A function called `name` can only be defined in a file that says it, on a
/// line that says it, so this is how far a file is worth reading for one, if
/// at all. A `$` just before it still counts, since a grammar may scope
/// `$square`'s `$` apart from the name.
pub fn last_mention(text: &str, name: &str) -> Option<usize> {
    if name.is_empty() {
        return None;
    }
    // Lowered byte for byte, so a place in one is the same place in the other.
    let text = text.to_ascii_lowercase();
    let name = name.to_ascii_lowercase();
    let at = text.rmatch_indices(&name).map(|(i, _)| i).find(|&i| {
        let before = text[..i].chars().next_back();
        let after = text[i + name.len()..].chars().next();
        !before.is_some_and(|c| is_name_char(c) && c != '$') && !after.is_some_and(is_name_char)
    })?;
    Some(
        text.as_bytes()[..at]
            .iter()
            .filter(|&&b| b == b'\n')
            .count(),
    )
}

/// Read a file if it is small enough and looks like text: `None` for one
/// that is too big, binary, or not there.
///
/// One open, and the size taken from it rather than from a second lookup by
/// path. The read stops one byte past the limit, so a file that grew after it
/// was measured is still refused rather than read whole.
pub fn read_text(path: &Path) -> Option<String> {
    let file = std::fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    if len > MAX_BYTES {
        return None;
    }
    let mut bytes = Vec::with_capacity(len as usize);
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > MAX_BYTES || bytes.contains(&0) {
        return None;
    }
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hl() -> Highlighter {
        Highlighter::grammars()
    }

    fn names(path: &str, text: &str) -> Vec<String> {
        defined_in(&hl(), Path::new(path), text, usize::MAX)
            .into_iter()
            .map(|(n, ..)| n)
            .collect()
    }

    #[test]
    fn rust_python_and_javascript_are_read_like_every_other_language() {
        assert_eq!(names("a.rs", "pub fn load() -> u8 {\n    1\n}\n"), ["load"]);
        assert_eq!(names("a.py", "def load():\n    return 1\n"), ["load"]);
        assert_eq!(names("a.js", "function load() { return 1; }\n"), ["load"]);
        assert_eq!(
            names("a.go", "package a\n\nfunc Load() int { return 1 }\n"),
            ["Load"]
        );
        assert_eq!(names("a.c", "int load(void) { return 1; }\n"), ["load"]);
    }

    #[test]
    fn a_macro_is_defined_like_a_function() {
        let rust = "macro_rules! square {\n    ($x:expr) => { $x * $x };\n}\n";
        assert_eq!(names("a.rs", rust), ["square"]);
    }

    #[test]
    fn a_long_file_is_read_to_its_end() {
        let text = "x = 1\n".repeat(12_000) + "def late():\n    pass\n";
        let found = defined_in(&hl(), Path::new("a.py"), &text, usize::MAX);
        assert_eq!(found, [("late".to_string(), 12_000, 4)]);
    }

    #[test]
    fn a_file_is_read_only_as_far_as_it_is_asked() {
        let text = "def first():\n    pass\n\ndef second():\n    pass\n";
        let hl = hl();
        let read = |lines| -> Vec<String> {
            defined_in(&hl, Path::new("a.py"), text, lines)
                .into_iter()
                .map(|(n, ..)| n)
                .collect()
        };
        assert_eq!(read(1), ["first"]);
        assert_eq!(read(3), ["first"], "the line before the second");
        assert_eq!(read(4), ["first", "second"]);
        assert_eq!(read(usize::MAX), ["first", "second"]);
    }

    #[test]
    fn a_call_is_not_a_definition() {
        let found = names("a.rs", "fn main() {\n    load();\n}\n");
        assert_eq!(found, ["main"]);
        // Dart's grammar marks a call's name the way it marks a definition's.
        // In the middle of an expression it is a call all the same.
        let dart = "void main() {\n  var x = compute(1);\n}\n";
        assert_eq!(names("a.dart", dart), ["main"]);
    }

    #[test]
    fn a_function_written_inside_a_call_is_defined_there() {
        // A callback's own functions, and one given a name inside it: the
        // call around them is not what they are part of.
        let js = "describe(\"load\", function () {\n  function helper() {}\n  \
                  var save = function () {};\n  const pick = (a) => a;\n  \
                  it(\"works\", () => { function inner() {} });\n});\nrun(other());\n";
        for path in ["a.js", "a.ts", "a.mjs", "a.cjs", "a.jsx"] {
            assert_eq!(
                names(path, js),
                ["helper", "save", "pick", "inner"],
                "{path}"
            );
        }
        let lua = "table.sort(t, function(a, b)\n  local function less(x, y) return x < y end\n  \
                   return less(a, b)\nend)\n";
        assert_eq!(names("a.lua", lua), ["less"]);
        let php = "<?php\narray_map(function ($x) {\n    function helper() {}\n    \
                   return helper();\n}, $a);\n";
        assert_eq!(names("a.php", php), ["helper"]);
    }

    #[test]
    fn a_function_given_to_a_name_is_defined_by_it() {
        // In every language whose grammar says what makes a function, by a
        // keyword or by the arrow after its parameters.
        let square: &[&str] = &["square"];
        let in_a: &[&str] = &["A", "square"];
        for (path, text, want) in [
            (
                "a.go",
                "package a\n\nfunc Main() {\n\tsquare := func() {}\n}\n",
                &["Main", "square"][..],
            ),
            (
                "b.go",
                "package a\n\nvar square = func(x int) int { return x * x }\n",
                square,
            ),
            ("a.py", "square = lambda x: x * x\n", square),
            (
                "a.php",
                "<?php\n$square = function ($x) { return $x * $x; };\n",
                square,
            ),
            ("a.pl", "my $square = sub { $_[0] * $_[0] };\n", square),
            ("a.rb", "square = lambda { |x| x * x }\n", square),
            ("a.kt", "val square = fun(x: Int) = x * x\n", square),
            ("a.ex", "square = fn x -> x * x end\n", square),
            ("a.dart", "var square = (int x) => x * x;\n", square),
            (
                "a.cs",
                "class A {\n    Func<int, int> square = x => x * x;\n}\n",
                in_a,
            ),
            (
                "A.java",
                "class A {\n    Function<Integer, Integer> square = x -> x * x;\n}\n",
                in_a,
            ),
            (
                "a.scala",
                "object A {\n  val square = (x: Int) => x * x\n}\n",
                in_a,
            ),
            (
                "a.lua",
                "local square = function(x) return x * x end\n",
                square,
            ),
            ("a.js", "const square = (x) => x * x;\n", square),
        ] {
            assert_eq!(names(path, text), want, "{path}");
        }
    }

    #[test]
    fn what_is_given_anything_else_is_not_defined() {
        // A value, a call's result, a keyword argument, a default, a
        // comparison, and the words of a string and a comment.
        let py = "x = 1\nresult = sorted(xs, key=lambda x: x)\n\
                  def f(cb=lambda: None):\n    s = \"g = lambda: 1\"  # h = lambda: 1\n";
        assert_eq!(names("a.py", py), ["f"]);
        // A type, and a default that is not a function: here the scope of the
        // `b` of a bytes string is a keyword's, inside a function's.
        let typed = "def pong(data: DataLike = b\"\"):\n    pass\n";
        assert_eq!(names("b.py", typed), ["pong"]);
        let js = "const a = b;\nconst c = d(function () {});\nif (e == function () {}) {}\n\
                  const s = \"f = function\";\n// g = function\n";
        assert!(names("a.js", js).is_empty(), "{:?}", names("a.js", js));
        // An arrow that is not a function's: C's, to a member.
        assert_eq!(
            names("a.c", "int main(void) {\n    p = q->next;\n}\n"),
            ["main"]
        );
        // And a variable that happens to be called `fn`.
        assert!(names("a.js", "const g = fn;\n").is_empty());
    }

    #[test]
    fn a_name_the_grammar_marks_in_pieces_is_one_name() {
        // CoffeeScript's grammar scopes the last letter of this one apart.
        assert_eq!(names("a.coffee", "square = (x) -> x * x\n"), ["square"]);
    }

    #[test]
    fn the_place_is_the_names_own_line_and_column() {
        let found = defined_in(
            &hl(),
            Path::new("a.py"),
            "x = 1\n\ndef  load():\n    pass\n",
            usize::MAX,
        );
        assert_eq!(found, [("load".to_string(), 2, 5)]);
    }

    #[test]
    fn what_has_nothing_to_define_is_not_code() {
        let hl = hl();
        assert!(is_code(Path::new("a.rs"), &hl));
        assert!(is_code(Path::new("a.zig"), &hl));
        assert!(!is_code(Path::new("a.json"), &hl));
        assert!(!is_code(Path::new("notes.md"), &hl));
        assert!(names("data.toml", "[a]\nb = 1\n").is_empty());
    }

    #[test]
    fn a_name_is_mentioned_as_a_word_of_its_own_in_any_case() {
        let mentions = |text: &str, name: &str| last_mention(text, name).is_some();
        assert!(mentions("fn load() {}", "load"));
        assert!(mentions("fn Load() {}", "load"), "any case");
        assert!(
            mentions("my $load = sub {};", "load"),
            "after a dollar sign"
        );
        assert!(mentions("load", "load"), "the whole text");
        assert!(!mentions("fn loader() {}", "load"), "part of a longer word");
        assert!(!mentions("fn reload() {}", "load"), "the end of one");
        assert!(!mentions("fn main() {}", "load"));
        assert!(!mentions("fn main() {}", ""));
        // Every name the reader finds is mentioned where it found it.
        let hl = hl();
        for (path, text) in [
            (
                "a.pl",
                "my $square = sub { 1 };
",
            ),
            (
                "a.coffee",
                "square = (x) -> x * x
",
            ),
            (
                "a.js",
                "const $save = function () {};
",
            ),
        ] {
            for (name, line, _) in defined_in(&hl, Path::new(path), text, usize::MAX) {
                assert!(
                    last_mention(text, &name) >= Some(line),
                    "{path}: {name} on line {line}"
                );
            }
        }
    }

    #[test]
    fn the_last_line_a_name_is_written_on_is_how_far_to_read() {
        assert_eq!(last_mention("load();\nfn load() {}\nx\n", "load"), Some(1));
        assert_eq!(
            last_mention("fn load() {}\nlet loader = 1;\n", "load"),
            Some(0),
            "a longer word after it is not it"
        );
        assert_eq!(
            last_mention("a\r\nb\r\nLOAD\r\n", "load"),
            Some(2),
            "lines ended either way, and any case"
        );
        assert_eq!(last_mention("loader\nreload\n", "load"), None);
    }

    #[test]
    fn a_file_too_big_or_binary_is_not_read() {
        let td = tempfile::tempdir().unwrap();
        let text = td.path().join("a.rs");
        std::fs::write(&text, "fn a() {}\n").unwrap();
        assert_eq!(read_text(&text).as_deref(), Some("fn a() {}\n"));
        let binary = td.path().join("b.rs");
        std::fs::write(&binary, b"fn a() {}\0\n").unwrap();
        assert_eq!(read_text(&binary), None);
        let big = td.path().join("c.rs");
        std::fs::write(&big, vec![b'a'; MAX_BYTES as usize + 1]).unwrap();
        assert_eq!(read_text(&big), None);
        assert_eq!(read_text(&td.path().join("none.rs")), None);
    }
}
