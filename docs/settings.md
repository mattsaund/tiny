# Settings

`*config` opens them in tiny, where a change shows at once and `Ctrl+S` saves it.
`*set tab_width 2` changes one from anywhere, for as long as tiny is open.

They are kept in `tiny.conf`, and `tiny --config` prints where that is:

| system | file |
|---|---|
| Linux, macOS, the BSDs, the rest | `~/.config/tiny/tiny.conf` |
| Windows | `%APPDATA%\tiny\tiny.conf` |
| Haiku | `~/config/settings/tiny/tiny.conf` |

```toml
tab_width    = 2
hidden_files = false
syntax_theme = "github-light"

[theme]
heading = "cyan bold"

[keys]
editor.undo = "ctrl+u"
```

What is on is `true` and what is off is `false`. What the file leaves out is as
below. A mistake in it costs the line it is in, and tiny says which one that was when
it starts. Saving from tiny changes only the lines that are different, and the rest
stays as you wrote it, comments too.

## What tiny does

| setting | ships as | what it is |
|---|---|---|
| `hidden_files` | `true` | show files and folders that begin with a dot |
| `tab_width` | `4` | spaces to a Tab, 1 to 16 |
| `auto_reload` | `true` | pick up what other programs change |
| `update_check` | `true` | ask GitHub once per start whether there is a newer tiny |
| `prose_extensions` | `md markdown mdown mkd txt text rst org adoc asciidoc log` | files to be read first and wrapped, by how their names end |
| `search_ignore` | `.git target node_modules .venv __pycache__ .cache .dart_tool .expo .gradle .mypy_cache .next .nuxt .parcel-cache .pytest_cache .ruff_cache .svelte-kit .terraform .tox .turbo .vs` | folders that search and the commands stay out of |

A list has a space between its parts. For a folder with a space in its name, use
commas: `search_ignore = "old builds, target"`.

## How it looks

| setting | ships as | what it is |
|---|---|---|
| `browser_side` | `left` | or `right` |
| `browser_width` | `0.15` | how much of the window the browser starts with, 0.1 to 0.6 |
| `git_width` | `0.30` | the same for the list in the git window, 0.15 to 0.5 |
| `line_numbers` | `true` | without them, markdown is a page as wide as its pane |
| `line_marks` | `true` | mark the lines changed since the last commit |
| `borders` | `true` | lines around the panes |
| `glyphs` | `auto` | the characters tiny draws with: `unicode`, `console`, `vt100` or `ascii` |
| `colors` | `auto` | how many: `truecolor`, `256`, `16` or `none` |
| `cursor_shape` | `default` | the terminal's own, or `block`, `bar` or `underline` |
| `cursor_blink` | `true` | when it has one of those shapes |
| `syntax_theme` | `auto` | the colors of code |

Left at `auto`, `glyphs` and `colors` are what the terminal can show, and
`syntax_theme` is one that can be read on its background. By name there are
`ocean-dark`, `eighties-dark`, `mocha-dark` and `solarized-dark`, and for a light
terminal `github-light`, `ocean-light` and `solarized-light`.

## Colors

Everything but code is in the terminal's own colors. These go under `[theme]`, or
`*set theme.heading cyan bold`.

| setting | ships as | what it is |
|---|---|---|
| `theme.text` | `default` | text |
| `theme.dim` | `darkgray` | what matters less |
| `theme.border` | `darkgray` | the lines around the panes |
| `theme.border_focus` | `white` | around the part the arrows have picked, black on a light terminal |
| `theme.border_entered` | `green` | around the part the keyboard is in |
| `theme.selection` | `reverse` | what is selected |
| `theme.directory` | `bold` | folders |
| `theme.heading` | `bold` | headings |
| `theme.link` | `underline` | links |
| `theme.code` | `dim` | code in a line of markdown |
| `theme.marker` | `bold` | what is unsaved, and warnings |
| `theme.git_modified` | `yellow` | in the browser, changed since the last commit |
| `theme.git_added` | `green` | new |
| `theme.git_ignored` | `darkgray` | left out by `.gitignore` |
| `theme.git_conflict` | `red` | in a merge conflict |
| `theme.line_added` | `green` | beside a line number, a new line |
| `theme.line_modified` | `blue` | a changed one |
| `theme.line_deleted` | `red` | where lines were taken out |

Each is a color, a way of writing, or both, in any order: `cyan bold`,
`white on blue`, `#7dcfff italic`. On a light terminal the greens and the yellow
that ship are darker ones, to be read on it. And where a terminal's dark gray is
the background, as in Solarized, what ships as `darkgray` has another gray.

- Colors: `black` `red` `green` `yellow` `blue` `magenta` `cyan` `gray`
  `darkgray` `white`, `lightred` and the like, `#7dcfff`, a number from 0 to 255,
  or `default`
- Ways of writing: `bold` `dim` `italic` `underline` `reverse` `strike`

## Keys

These go under `[keys]`. Under `Keybinds` in the settings, tiny takes the next key
you press. For more than one key put a space between them, and for none leave
nothing between the quotes.

A key is `ctrl+`, `alt+` and `shift+`, as many as there are, and then a character
or one of `enter` `esc` `tab` `space` `backspace` `delete` `insert` `up` `down`
`left` `right` `home` `end` `pageup` `pagedown` `f1` to `f12`. A capital letter is
the letter with Shift. A key you choose is taken from whatever had it in the same
place.

| key for | ships as | in | what it does |
|---|---|---|---|
| `save` | `ctrl+s` | anywhere | save this file, or all of a folder |
| `quit` | `ctrl+q` | anywhere | quit, asking first if something is unsaved |
| `search` | `/ ctrl+f` | anywhere | search |
| `command` | `*` | anywhere | start a command |
| `help` | `? f1` | anywhere | every key there is |
| `git` | `ctrl+g` | anywhere | the git window |
| `browser` | `ctrl+t` | anywhere | hide the browser, or show it |
| `new_window` | `ctrl+n` | anywhere | another tiny, in a window of its own |
| `next_pane` | `ctrl+w` | anywhere | the next pane, or a second one if there is one |
| `terminal` | `ctrl+o` | anywhere | the terminal, and back |
| `up` | `up i` | browser, git | up |
| `down` | `down k` | browser, git | down |
| `left` | `left j` | browser, git | left, or out of a folder |
| `right` | `right l` | browser, git | right, or into a folder |
| `first` | `home I` | browser, git | the first one |
| `last` | `end K` | browser, git | the last one |
| `page_up` | `pageup ctrl+u` | browser, git, a file | a screen up |
| `page_down` | `pagedown ctrl+d` | browser, git, a file | a screen down |
| `open` | `enter` | browser, git | open it, or stage it |
| `back` | `esc` | browser, git, a file | step out, to pick another part |
| `narrower` | `<` | browser, git | a narrower browser |
| `wider` | `>` | browser, git | a wider one |
| `hidden_files` | `.` | browser | hide files that begin with a dot, or show them |
| `copy` | `ctrl+c` | browser | copy this file |
| `paste` | `ctrl+v` | browser | paste it into this folder |
| `editor.undo` | `ctrl+z` | a file | undo |
| `editor.redo` | `ctrl+y` | a file | redo |
| `editor.copy` | `ctrl+c` | a file | copy what is selected, or the line |
| `editor.cut` | `ctrl+x` | a file | cut it |
| `editor.paste` | `ctrl+v` | a file | paste |
| `editor.select_all` | `ctrl+a` | a file | select all of it |
| `editor.delete_line` | `ctrl+k` | a file | delete the line |
| `editor.word_left` | `ctrl+left alt+left` | a file | a word to the left |
| `editor.word_right` | `ctrl+right alt+right` | a file | a word to the right |
| `editor.line_start` | `home` | a file | the start of the line |
| `editor.line_end` | `end ctrl+e` | a file | the end of it |
| `editor.start` | `ctrl+home` | a file | the first line |
| `editor.end` | `ctrl+end` | a file | the last line |
| `editor.next_match` | `alt+n` | a file | select the next of the same as well |
| `editor.cursor_up` | `alt+shift+up` | a file | one more cursor, above |
| `editor.cursor_down` | `alt+shift+down` | a file | one more, below |
| `macro.record` | `ctrl+r` | a file | record keys, and stop |
| `macro.play` | `ctrl+p` | a file | play them |
| `refresh` | `r` | git | look again |
| `edit` | `tab` | git | edit the file |
| `branch.new` | `n` | git | a new branch, from the one that is checked out |
| `branch.delete` | `d` | git | delete it, asking first |
| `branch.rename` | `R` | git | rename it |
| `branch.merge` | `m` | git | merge it into the one that is checked out, asking first |

On Windows, and in Windows Terminal, `paste` ships as `ctrl+p`, as `ctrl+v` never
reaches tiny there.
