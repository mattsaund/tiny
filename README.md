# tiny

Tiny is an IDE, text editor, and file browser that lives in the terminal.
Search, git, a terminal and plugins are built in. Plain files in plain folders;
nothing proprietary.

Runs on Linux, macOS, Windows, Android, the BSDs and [more](#high-portability), in
any terminal.

**Full installation size:**\
5.82 MB Linux (x86_64), 5.24 MB Linux (arm64), 4.98 MB Linux (32-bit ARM), 5.13 MB Linux (32-bit), 4.80 MB Linux (RISC-V)\
4.85 MB macOS (Apple silicon), 5.40 MB macOS (Intel)\
5.74 MB Windows (x86_64), 5.09 MB Windows (arm64), 5.08 MB Windows (32-bit)\
[Every other system and build](docs/sizes.md)

[Benchmarks](docs/benchmarks.md) against micro and Neovim.

Try it here: https://msaunders.dev/tiny/

![tiny editing its own source](docs/browser.png)

## Install

**Linux, macOS, Android in [Termux](https://termux.dev)**

```sh
curl -fsSL https://raw.githubusercontent.com/mattsaund/tiny/main/install.sh | sh
```

**FreeBSD, DragonFly BSD**

```sh
fetch -qo - https://raw.githubusercontent.com/mattsaund/tiny/main/install.sh | sh
```

**OpenBSD, NetBSD**

```sh
ftp -Vo - https://raw.githubusercontent.com/mattsaund/tiny/main/install.sh | sh
```

**Windows**

```powershell
irm https://raw.githubusercontent.com/mattsaund/tiny/main/install.ps1 | iex
```

[Anything else](docs/everywhere.md#installing-it), from Windows 7 to Haiku

Downloads the newest [release](https://github.com/mattsaund/tiny/releases) for
your machine and [checks it](docs/everywhere.md#checking-a-download) (or builds it),
puts it in your applications menu and among the programs that open text files, and
offers git and ffmpeg if they are missing. tiny tells you when a new version is out.
`y` updates it, and `n` means it never asks again. Update any time with the Update
button in the settings, `tiny --update` or the install line. `tiny --uninstall`
removes tiny and leaves your files alone. What changed: [CHANGELOG](CHANGELOG.md).

**Arch Linux**: AUR Package Coming Soon

## Use

```sh
tiny                 # this folder
tiny ~/notes         # that folder, made if it is missing
tiny ~/code/main.py  # that file
```

`*cd ~/notes` opens another folder without leaving tiny.

## High Portability

- **Linux** on PCs from the first Pentium on, ARM from before the first Raspberry
  Pi on, RISC-V, POWER, IBM mainframes, LoongArch, SPARC, PowerPC Macs and routers
- **Windows** 7, 8, 10 and 11, with 64 bits, 32 bits or ARM, and the Linux in it
- **macOS** on Apple silicon and Intel
- **Android** 7 and newer
- **FreeBSD, OpenBSD, NetBSD, DragonFly BSD** and **MidnightBSD**
- **Solaris, illumos, Haiku, GNU/Hurd** and **Redox**
- any terminal, over ssh, or on the bare console of a machine with no desktop

[More on all of them](docs/everywhere.md)

## Moving around

Esc steps out of the part you are in, the arrows pick another (white), and
Enter goes in (green). A click goes straight in. Esc never quits; `Ctrl+Q`
does.

## Search everything

![searching the project](docs/search.png)

`/` searches names and contents as you type. `/fn \w+/` is a regex. `*` starts
a command.

## Editing

![six cursors, each with a word selected](docs/cursors.png)

Click anywhere, drag or Shift to select. `Ctrl+C` `Ctrl+X` `Ctrl+V` use your
system's clipboard. `Tab` finishes words. `Alt+N` and `Alt+Shift+Up`/`Down` add
cursors. `Ctrl+R` records keys, `Ctrl+P` plays them.

## Panes

![three panes, side by side and stacked](docs/split.png)

`Ctrl+W` next pane. `*split`, `*split down`, `*close`. Drag a border between
any two parts to resize them.

## Terminal

![a shell under the panes](docs/terminal.png)

`Ctrl+O` opens your shell under the panes, and comes back.

## Git

![the git window](docs/git.png)

`Ctrl+G`. `Enter` stages, `commit` commits, with the git you already have.
The branches are under the changes: `Enter` switches, `n` makes one, `d`
deletes, `m` merges. The browser shows changed files in yellow, new ones in
green and ignored ones in gray. Beside the line numbers, lines new since the
last commit are marked green, changed ones blue, and red marks where lines were
deleted. No repository yet: initialize, publish or clone from the same window.

## Notes, pictures, PDFs

![markdown, rendered](docs/markdown.png)

Markdown renders as you read it; `Enter` edits. Headings at every level,
tables, fenced code with syntax colors, quotes and task lists. Pictures, video,
audio and PDFs open in your own viewer. Click a link to follow it: web
addresses open in your browser, links to files open in tiny.

## Keys

`?` shows every key, and so does `man tiny`.

| key | does |
|---|---|
| arrows, `i` `j` `k` `l` | move, pick a part |
| `Enter`, `Esc` | go in, step out |
| `Ctrl+S` | save (on a folder, all of it) |
| `/`, `Ctrl+F` | search |
| `*` | a command |
| click, drag | place the cursor, select |
| `Ctrl` and a click | follow a link |
| click or drag a scrollbar | scroll there |
| `Shift` and a move, `Ctrl+A` | select, select all |
| `Tab` | finish a word, or a command |
| `Ctrl+C`, `Ctrl+X`, `Ctrl+V` | copy, cut, paste |
| `Alt+N`, `Alt+Shift+Up`/`Down` | more cursors |
| `Ctrl+R`, `Ctrl+P` | record keys, play them |
| `Ctrl+G` | git |
| `Ctrl+W`, `Ctrl+O` | next pane, terminal |
| `Ctrl+T`, `<` `>` | hide the browser, its width |
| `.` | hide hidden files, or show them |
| drag a border | resize |
| `Ctrl+N` | another tiny window |
| `Ctrl+Q` | quit |

## Commands

Say it in words; `Tab` finishes them. The line under the bar says what Enter
will do.

```
*goto line 42                 *copy temp.txt to notes
*goto function main           *move temp.txt to notes
*goto word todo in a.md       *rename old.md to new.md
*goto file notes.md           *new notes/today.md
*replace hi with hello        *delete old.md
*replace hi with hey in a.md  *set tab_width to 2
*replace /(\w+)@a/ with $1@b  *split down
*play 20                      *close
*save                         *quit
```

Names are found anywhere in the project. No `in` means everywhere. `go to`,
`open`, `cp`, `rm`, `*42` and the rest work too. `*save` and `*quit` are for
terminals that keep `Ctrl+S` and `Ctrl+Q` to themselves.

## Plugins

A plugin is a Lua file in the plugins folder, which `Plugins` in settings
opens. Drop one in and `*reload`.

```lua
-- words.lua: *words counts them
tiny.command("words", function()
  local n = 0
  for _ in (tiny.text() or ""):gmatch("%S+") do n = n + 1 end
  tiny.status(n .. " words")
end)
```

`tiny.command` `tiny.on("open"/"save")` `tiny.status` `tiny.text`
`tiny.set_text` `tiny.insert` `tiny.cursor` `tiny.go` `tiny.path` `tiny.root`
`tiny.open` `tiny.get` `tiny.set` `tiny.version`

[What each of them does](docs/plugins.md)

## Config

`*config` opens the settings; `tiny --config` prints where `tiny.conf` is.
tiny uses your terminal's font and colors, and picks its characters and
colors to suit the terminal it is in, light or dark. `glyphs` (`unicode`,
`console`, `vt100`, `ascii`), `colors` (`truecolor`, `256`, `16`, `none`) and
`syntax_theme` (`github-light`, `ocean-dark` and more) override that.
`cursor_shape` (`block`, `bar`, `underline`) and `cursor_blink` set the
cursor. `browser_width` is how wide the browser starts (`0.15` is 15% of the
window), and `hidden_files = false` starts without dotfiles. Keys go in
`[keys]`:

```toml
glyphs = "ascii"

[keys]
down        = "z"
editor.undo = "ctrl+u"
```

[Every setting and every key](docs/settings.md)

## License and credits

Created by Matthew Saunders, https://msaunders.dev

MIT. See [LICENSE](LICENSE). Everything compiled in (every crate, Lua, the
color themes) is permissive, with its copyright and license in
[THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md); `tiny --licenses` prints
it, with the syntax definitions from [bat](https://github.com/sharkdp/bat) via
[two-face](https://codeberg.org/CosmicHarper/two-face).
