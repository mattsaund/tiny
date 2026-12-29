# Changelog

Each version is a `v` tag, with ready-made binaries on its
[release page](https://github.com/mattsaund/tiny/releases).

## 0.9.9 - 2026-12-29

Installing and updating check what they download.

- **Installing.** Every release has a list of its files with the SHA-256 of each, and
  nothing went by it. Both installers do now. A download that is not the file that was
  released is not installed, and they say so. The tiny you have stays as it is. Thanks
  for [the report](https://github.com/mattsaund/tiny/issues/1).
- **Updating.** The Update button and `tiny --update` ran the newest installer there was
  on GitHub. They now run the one that belongs to the release they are installing.
- **Releases stay as they are.** From this one on GitHub locks the files and the tag of a
  release as soon as it is out, and signs a record of them. How to check a file you have
  fetched yourself is [written down](docs/everywhere.md#checking-a-download) as well.
- **illumos and Solaris.** Closing tiny took 15 seconds or more when something long had
  been pasted into the terminal in a pane and the program there had not read it.

## 0.9.8 - 2026-12-23

What the terminal pastes goes in as it was copied, a full disk no longer costs you the
file, and a search in a very big folder holds nothing up.

- **Pastes.** Several lines pasted with the terminal's own key, `Ctrl+Shift+V` in
  most, ended up on one. That was in xterm, Konsole, GNOME Terminal, tmux, GNU screen
  and others, as they end a line in another way than kitty does. On Windows, and on
  the consoles of Linux and the BSDs, every line went in further than the last, and a
  tab became spaces. A paste goes in as it was everywhere now, and a long one at once.
- **Typing on Windows.** What is typed with AltGr was dropped. On a German keyboard
  that is `{`, `[`, `]`, `}`, `\`, `@`, `|`, `~` and `€`, and on a Polish one `ą`. So
  was a character typed by its number, as `Alt` and `0233` is `é`, and in Windows' own
  console an emoji. All of it goes into the text now.
- **Full disks.** With no room left, or over a quota, saving cut the file off, and what
  it had said before was gone. On a drive in another computer, over NFS or `sshfs`,
  tiny even said that it was saved. The file stays as it was now, and tiny says why it
  could not be saved. The same goes for a replace in many files and for the settings.
  A copy that does not fit leaves no half of it behind.
- **Big folders.** With `/` or a whole home folder as the project, a search or a command
  kept every key waiting until tiny had been through all of it. What you type shows at
  once now. What is found is listed while tiny goes on looking, and `Esc` ends a search
  at any time.
- **The terminal in a pane.** On Windows before 11, closing it in the first moment after
  it was opened, or closing tiny then, left tiny hanging for good.
- **Light terminals in an older tmux.** From 2.7 on tiny learns what is behind the text
  there too, and on a light terminal code is in a light theme. Version 3.3 has to be
  [told to let it ask](docs/everywhere.md#terminals).
- **Links that lead nowhere** counted as nothing. Another file could take the place of
  one, and one could not be renamed or deleted by its name.
- **Updates.** Windows keeps the program that was replaced until it is closed, and it lay
  beside the new one until the update after that. The next start clears it away. And
  a system without `curl` no longer has to ask GitHub in a way that only works sixty
  times an hour for everyone behind the same address.

## 0.9.7 - 2026-12-22

Code that can be read on a light terminal, older Windows that updates itself, several
ways to hang or crash tiny gone, and a last look at every setting and every plugin
call before 1.0.
[All the settings and keys](docs/settings.md) and
[all a plugin can do](docs/plugins.md) have a page each now.

- **Light terminals.** The colors of code were made for a dark screen, and on white
  most of them were hardly there. tiny asks the terminal what is behind the text
  now, and on a light one code is in GitHub's light colors. Faint text, bars and
  git's yellow and green are darker there as well. A terminal that turns light or
  dark while tiny is open takes it along. This works in most terminals on Linux,
  macOS and the BSDs, inside GNU screen and tmux 3.4 and newer as well, in Windows
  Terminal from 1.22 on, and in Windows' own console. A color you have set stays
  what you set it to.
- **Solarized.** Its dark half has the background where others have dark gray, and
  that is what tiny drew line numbers, borders and titles in. Nobody could see them.
  tiny asks for that color too, and has a gray of its own where it is of no use.
- **Updating on older Windows.** Windows 8, 8.1, Server 2016 and a Windows 10 from
  before April 2018 have no `curl`, so tiny never learned of a newer one there, let
  alone got it. It has Windows do both now. To get this one, use the
  [install line](docs/everywhere.md#installing-it) once more. Windows 7 does not
  trust GitHub's certificate, so there it stays a matter for a browser, and tiny
  says so.
- **`tiny.conf`.** One mistake in it used to cost all of it, and saving from tiny then
  wrote everything back as it ships. A mistake costs the line it is in now, and tiny
  says which. Saving changes only the lines that are different, so your comments
  stay. Words can go without quotes, and `on` and `off` are read too.
- **Settings that did something else than they said.** Changed in tiny,
  `search_ignore` lost the dots in front of its folders and `.git` was searched. A
  key you had chosen could still do what it shipped with. It is yours now, and what
  had it before gives it up.
- **Names.** `tree_side` is `browser_side` now, and under `[keys]` `tree.hidden` is
  `hidden_files` and `source.open` is `edit`. The code themes have names that can be
  typed, like `github-light` and `ocean-dark`. The old names are still read.
  `default_root` is gone, as all it did was say what your home folder is.
- **Plugins.** What a plugin changes in a file as you save it is saved with it, where
  it used to leave the file unsaved. With several of those each works on what the
  one before made of it, where only the last one counted. `tiny.get` reads a
  setting. `print` says something at the bottom left and no longer writes across the
  screen. All that a plugin changes at once is one step for undo.
- **In some terminals.** GNU screen has 256 colors, whatever the terminal around it
  has, and in one with more of them code and line numbers could hardly be seen. It
  also shows italics as if they were selected, so comments were gray blocks. With
  only 16 colors, text on white is in those that can be read there. Bold text on a
  white Windows console was gray, and after a `color f0` in it tiny was black where
  there was text and white where there was none. On Windows 10 the right side of the
  frame could go missing in a terminal other than Windows' own.
- **The terminal in a pane.** A program that prints faster than tiny takes it in, as
  `yes` does, froze tiny for as long as it ran and took ever more memory. A long
  paste into a program that does not read froze it as well. Neither holds up
  anything now. Some emoji in the last column of the bottom line, `⚠️` for one,
  could crash tiny along with all that was not saved. Before Windows 11 a command
  longer than the pane is wide was drawn over itself, as the shell had missed how
  large the pane is. And of a long paste most never arrived on the Hurd, and the end
  could be missing on NetBSD.
- **Pipes, devices and huge files.** The browser's cursor coming to a named pipe was
  enough to stop tiny for good, along with all that was not saved, and so was a
  search or a copy with one in the project. tiny says what it is now and leaves it
  alone. With `/` as the project, a search goes around `/dev`, `/proc` and `/sys`.
  And the git window read the whole of a new file just to show it, which took two
  gigabytes of memory for a file of one.
- **`tiny --update`** ends with an error when it cannot reach GitHub, for scripts to
  go by. It used to say so and end as if all was well.
- The [third-party notices](THIRD-PARTY-NOTICES.md) left out a library that only the
  build for Redox has in it. Every build is checked for that now.

## 0.9.6 - 2026-12-20

The rest of the systems: Windows 7 and 8, Solaris, Haiku, GNU/Hurd and Redox, and
Linux on a router, a PowerPC Mac and the oldest ARMs. And a smaller, quicker tiny
on all of them.
[Everything tiny runs on](docs/everywhere.md), and
[how big it is there](docs/sizes.md).

- **Windows 7 and 8.** Their console understands nothing of what terminals are
  told by now, so tiny draws on it through Windows. The same goes for Windows 10
  from before 2017 and Windows Server 2016, where the title of a file and its
  first line number had gone missing, and for a newer console that is set to be
  like the old ones. There is no terminal in a pane on these.
- **Linux on older machines.** 32-bit PowerPC, 32-bit MIPS, which is most routers,
  and ARM from before the first Raspberry Pi have builds of their own.
- **Solaris 11.4, Haiku, GNU/Hurd and Redox** have them too. On Haiku tiny uses the
  system's clipboard, opens files and links in its programs, and is in the
  Deskbar's menu.
- **DragonFly BSD and illumos** no longer have to build tiny first. FreeBSD 13,
  NetBSD 9 and MidnightBSD get the build for the newer ones, which runs there.
  NetBSD 9 needs `curl` and its certificates
  [before it can fetch it](docs/everywhere.md#installing-it).
- **Linux in Windows (WSL).** What you copy goes to Windows' clipboard, and what is
  there can be pasted. Links and pictures open in Windows' programs, and `Ctrl+N`
  opens another window. Nothing has to be installed for any of it.
- **Smaller.** 5.89 MB on Linux (x86_64), where it was 6.35, with everything still
  in it. Every other build shrank as well.
- **Quicker.** A long note opens in half the time and takes 4 MB less memory. Code
  opens with a tenth to two fifths less work, depending on the language, and a key
  in it takes a little less too. A file that is all on one line, as a web page's
  scripts often are, no longer stalls at every key.
- **The terminal in a pane** is tiny's own on every system now, rather than a
  library's, which is what let it on the new ones. On Windows the shell in it
  has the `PATH` tiny was started with, so an environment you have activated stays
  active there. It used to get Windows' own instead. And a `COLUMNS` or `LINES`
  set outside no longer tells a program in there the wrong size.
- **`tiny --uninstall`** left the menu entry and the icons behind where `/home` is a
  link to another folder, as it is on FreeBSD 13 and on some Linux systems.
- **A commit made outside of tiny** was missed now and then on a disk that keeps
  time in whole seconds, and the marks beside the line numbers stayed.

## 0.9.5 - 2026-12-20

tiny runs on much more: Android, 32-bit Windows, seven more kinds of processor
under Linux, and the BSDs on ARM. The install line finds the right build by
itself, and all of tiny's tests run on every one of them.

- **Android**, from 7 on, in [Termux](https://termux.dev). The install line is the
  one for Linux. Touch a file to see it and swipe to scroll. Esc, Ctrl and the
  arrows are in the row above the keyboard, and what you copy goes to the phone's
  own clipboard.
- **32-bit Windows 10.** Opening the terminal would have crashed tiny there, as
  the library behind it called Windows in a way that only works with 64 bits.
  tiny does that part itself now.
- **Linux on more processors.** PCs from before the Pentium 4, POWER, IBM Z,
  LoongArch, SPARC and 64-bit MIPS have builds of their own.
- **FreeBSD, OpenBSD and NetBSD on ARM** no longer have to build tiny first.
- **On every Windows,** opening the terminal could run a `conpty.dll`, and in some
  cases a `pwsh.exe`, out of the folder tiny was started in. In a project that came
  from somebody else, that is somebody else's program. Now it is only ever what
  Windows has, and the PowerShell that is installed.

## 0.9.4 - 2026-12-20

- **Older Windows.** On Windows 10 from before October 2018, and on Windows
  Server 2016, opening the terminal closed tiny, and what was not saved went
  with it. Those have no way to run a shell in a pane, so tiny says so now, and
  carries on.

## 0.9.3 - 2026-12-19

The bare consoles, done properly. This version was tried beside 0.9.2, key by
key, on those of Linux, each of the BSDs and illumos. tiny reads the keyboard
itself now, everywhere but on Windows, and knows more of the ways terminals have
of spelling a key.

- **Keys that arrive in pieces.** On DragonFly BSD, and over a slow serial line,
  an arrow or a click could be taken for Esc and a few letters. tiny waits a
  moment for the rest of a key. That makes Esc itself a fortieth of a second
  late, and a tenth on DragonFly, which is what it takes in Vim.
- **OpenBSD's console** had question marks for a frame on any machine newer than
  a VGA card, since its fonts have no lines. There it gets plain ones.
- **Accented letters on the consoles of OpenBSD and NetBSD** were lost, and took
  the next key with them. Now they are typed, and saved as what they are. `Alt`
  with a letter sends the very same thing there, so it types one too.
- **DragonFly's console** had stray `25h`s all over it, and F1 to F12, Page Up,
  Page Down, Insert and Delete did nothing. It prints whatever it is asked for
  and does not know, so it is asked for nothing of the kind.
- **On illumos' console** tiny starts at once rather than after two seconds, has
  real lines and accents, and takes Home, End, Page Up, Page Down, Insert,
  Delete, the function keys and the number pad.
- **Shift+Tab** takes an indent off on Linux's console too, whichever way it is
  set up to say so.
- Also understood now: rxvt's way of saying Shift or Ctrl with a key, PuTTY's
  function keys in its `VT100+` mode, and Alt with an arrow where that is an Esc
  before it.
- When the terminal goes away and nothing tells tiny so, it leaves quietly
  rather than with a crash.

## 0.9.2 - 2026-12-19

tiny works on any system and in any terminal, and every push is now tested on
each one it names: Linux with either C library, 64 bits or 32, macOS, Windows,
FreeBSD, OpenBSD, NetBSD, DragonFly BSD and illumos.

- **Line numbers in every file.** Markdown, licenses, text files and logs had
  none until you went into them, and markdown then had gaps where its lines ran
  together. Now every line has its number, everywhere and looking the same, and
  going into a note moves none of it. Lines changed since the last commit are
  marked one by one in markdown as well, and a click in a file being read goes
  to the line it lands on. With `*set line_numbers false`, markdown fills the
  width of the pane as it did.
- **The BSDs.** The install line works with what each comes with (`fetch` or
  `ftp`, no curl and no git needed), and there are ready-made builds for
  FreeBSD 14 and newer, OpenBSD 8.0, and NetBSD 10 and newer. Elsewhere the
  installer builds tiny with the system's own Rust. Updating works the same
  way. OpenBSD does not say where a program is installed, so tiny finds itself,
  and updating, uninstalling and `Ctrl+N` work there.
- **Any Linux.** There are builds that need no library at all, for Alpine,
  NixOS, containers, and distributions older than the usual build's. Also for
  32-bit ARM, from the first Raspberry Pi on, 32-bit Intel and RISC-V.
- **Consoles with no desktop.** Those of FreeBSD, OpenBSD and NetBSD are known
  by the device they are on, whatever they call themselves, and get sixteen
  colors spelled the way they read them, and only characters they have.
  OpenBSD's took tiny's red for bold, and FreeBSD's drew question marks for
  rules and bullets. Old text no longer shows through, and quitting leaves an
  empty screen rather than tiny's last frame.
- **Terminals that do not read UTF-8** get a character for a character. `é` is
  `e` on the screen, where it used to be two characters of something else that
  pushed the rest of the line along. The frame is drawn with the lines the
  VT100 had, which `*set glyphs vt100` asks for anywhere. Your files are not
  touched. Where the locale says one thing and the terminal may say another, as
  in a container with `LANG=C`, tiny asks the terminal.
- **Sixteen colors keep their hue.** Code came out nearly all gray on a
  terminal with sixteen, since gray is the nearest to most soft colors.
- **Serial lines.** The system does not know how big the terminal at the other
  end is, and tiny drew nothing. Now it asks.
- **A terminal that answers no questions** no longer closes tiny when its
  window changes size.
- **Nothing typed is left behind.** A paste of more than a kilobyte stopped
  there until the next key, in a terminal that does not mark where a paste
  begins and ends, as a console does not. And a key pressed just as the window
  changed size could be held back until the one after it.
- **`*save` and `*quit`.** GNU screen as it comes, and old terminals, keep
  `Ctrl+S` and `Ctrl+Q` to themselves, which left no way to save or to leave.
- **Copying inside tmux and GNU screen** reaches the clipboard of the terminal
  around them, over ssh too.
- **`Ctrl+N`** opens a window of screen's or zellij's inside them. It knows
  Ptyxis, Terminator, Terminology, Rio, urxvt and st as well, and falls back on
  plain xterm.
- **Every color over ssh** from kitty, Ghostty, Alacritty, foot, WezTerm and
  others by their name alone, and in macOS 26's own Terminal.
- Building from source uses the version of every library that tiny was tested
  with, rather than the newest.

## 0.9.1 - 2026-12-16

- **`*goto function` is quicker.** A file is read only as far as the last line
  that says the name, since no line after it can define it. Enter goes by what
  the bar read while the name was typed, and what was found is kept from one
  command to the next, so running the same `goto` again to go on to the next
  place reads nothing at all. A file that has changed since is read again. On
  a website's JavaScript, Enter takes 0.13 s rather than 0.35 s, on tiny's own
  code 0.06 s rather than 0.20 s, and going on to the next of 16 functions
  called `new` takes 0.06 s rather than 0.35 s.
- **Less memory while a name is typed.** The bar reads code on no more than
  eight threads while the name is typed. On a machine with 28, it held 120 MB
  at most rather than 230 MB. Enter still reads on every core, and what the
  reading built is handed back when the bar closes.

## 0.9.0 - 2026-12-15

- **The map is gone.** The window `Ctrl+L` opened, `*map` and `*goto map`,
  its keys and its two colors are taken out, and `Ctrl+L` does nothing now. A
  `tiny.conf` that still names the map's colors or keys loads as before, and
  they are let go of without a word.
- **Every language is read the same way.** tiny no longer carries tree-sitter,
  which read Rust, Python and JavaScript for the map and for `*goto function`.
  `*goto function` reads every file with the grammar that colors it, all 221
  of them, so no language comes before another. Rust, Python and JavaScript
  lose nothing by it: every definition tree-sitter found in tiny's own code
  and in a website's is found. tiny is about 2.3 MB smaller for it.
- **`*goto function` finds more, in every language.** A function written
  inside a call, as a callback or a test's body, is found where it is
  written. So is a function given to a name, `save = function`, `helper :=
  func`, `square = lambda`, `my $run = sub`, `pick = (a) =>`, in every
  language whose grammar says what makes a function. A name a grammar marks
  in two pieces, as CoffeeScript's does, is found whole.
- **`*goto function` reads only what can answer.** A file can only define a
  name it says, so only the code files that say it, as a word of its own,
  are parsed, on all of the machine's cores. While the name is typed, what
  has been read is kept until the bar closes, and a pause in typing parses
  no more than a moment's worth; past that, the bar says Enter will look.
  When the bar closes, everything the reading built goes and its memory is
  handed back, so tiny is near where it was before, rather than holding
  about 100 MB until it quits.
- **No more freezing on some JavaScript.** A `return` with no semicolon and a
  block comment after it, `return x` and then `/* ... */`, sent the grammar
  round in a circle: tiny stopped drawing, and its memory grew until it was
  closed. The grammars are bat 0.27.0's now, which read it, and which add
  COBOL, Caddyfile, CUE and JCL, color Rust's `async` and `await` as
  keywords, and read Kotlin better.
- **`.mjs`, `.cjs` and `.jsx` files are JavaScript.** They are colored as it,
  and `*goto function` reads them, as 0.8.1 did for the map.

## 0.8.1 - 2026-11-30

- **A no to the update question is for good.** Answer `n` and tiny never asks
  about a new version again. Esc puts the question away until the next start.
  To update after a no, press Enter on the Update button in the settings, which
  asks right there, or run `tiny --update`, `*update` or the install line. The
  answer is the `update_check` setting, kept by changing that one line of
  `tiny.conf`, so your comments and everything else in it stay. The question
  says what each key does.
- **The browser starts at 15% of the window.** How wide it starts is
  `browser_width` in the settings and `tiny.conf`. It is never drawn narrower
  than 14 columns. The git window's list, which shared its width, has its own
  as `git_width` and starts at 30% as before. The two take the place of
  `tree_width`. A width you had set there is kept for both, and the 30% tiny
  wrote there by itself makes way for the new one. `*set tree_width` still
  works.
- **Hidden files show.** `.gitignore`, `.env`, `.github`, `.claude` and the rest
  are in the browser from the start, and a search, the map and Tab look in
  them too. `.` still hides and shows them, and `hidden_files = false` starts
  without them. It takes the place of `show_hidden`, which tiny wrote into
  `tiny.conf` as off by itself, so the old one is no longer read. Only `.git`,
  `.hg`, `.svn` and `.DS_Store` stay out of the browser. `search_ignore` also
  leaves out the caches that tools keep in hidden folders, `.cache`,
  `.mypy_cache`, `.next` and `.gradle` among them, unless you had a list of
  your own.
- **The bottom line says what was just done.** `Moved a.md to notes/a.md`,
  `Deleted line 12`, `Moved to line 40`, `Found 7 matches for main`, `Undid the
  last change`. The words that said where you were, or what a key would do,
  are gone from it. The gray keys beside it follow the screen you are on, down
  to the row the cursor is on. On a staged change Enter unstages, on a folder
  it opens or closes, and with text selected the keys are the ones for that.
- **The wheel over a file you are not typing in just scrolls it.** It moved
  that file's cursor, which is not drawn there, so nothing was seen to move
  until the cursor came to an edge, and turning round cost a screenful again.
  The same goes for the other panes of a split and for a commit message put
  down. In the file you are typing in the wheel moves the cursor, as before.
- **A file open in two panes.** A second Tab put in spaces where it should have
  put in the next way of finishing the word.
- **A file made a moment ago opens by name,** with `*open` or a link, before the
  browser has looked at its folder again.
- **The third-party notices are Markdown,** as THIRD-PARTY-NOTICES.md: a
  heading for each crate with its license and copyright under it, and each
  license's text in a block of its own, word for word. `tiny --licenses`
  prints the same.

## 0.7.4 - 2026-11-29

- **The install readout.** Installing shows everything as it happens:
  what is downloaded and from where, how big it is, and each file put in
  place. Built from source, every crate cargo fetches and compiles goes
  past too. One progress bar sits on the last line under it all, for the
  whole install, and only moves forward. The same readout shows when tiny
  updates itself.

## 0.7.3 - 2026-11-17

- **Uninstalling on Windows.** `tiny --uninstall` removed everything but
  tiny.exe and said it could not delete that, as Windows will not delete a
  program while it runs and the tiny uninstalling always is. Now tiny.exe is
  moved aside, which Windows allows, and deleted the moment tiny closes,
  along with the old copy an update leaves beside it. A tiny installed with
  cargo is dropped from cargo's records too. Linux and macOS were not
  affected.
- **A window resized as tiny starts.** A change of size in the moment tiny
  drew its first frame went unnoticed on Linux and macOS, and the frame
  stayed the old size until a key was pressed.

## 0.7.2 - 2026-11-11

- **Scrollbars.** The browser, a file and the git window's list, branches,
  diff and commit message show one on their right edge, but only while
  there is more than fits. It sits on the border, so a part that fits looks
  as it always did. A click on a scrollbar scrolls there and the thumb can
  be dragged. Where the view follows a cursor, as in the browser or a file,
  the cursor comes along into view.

## 0.7.1 - 2026-11-09

- **From the applications menu, tiny opens on the browser again**, in your
  home folder (Desktop, Documents, Pictures and the rest), to go wherever
  you need to or `*cd` somewhere else. A file opened from a file manager
  still fills the window, the way `tiny <file>` always has. The
  launchers no longer pass `--hide-browser`, which stays for a terminal,
  and `tiny --update` puts them right.
- **The gray offer in the command line shows from the first letter.** It
  used to wait until what was typed could only be one word; now `*c`
  offers `copy`, and Tab puts in just what was offered, as before.

## 0.7.0 - 2026-11-09

- **`*cd` opens another folder as the project**, without leaving tiny. A
  name is a folder in the project, `..` the one above it, `~` home (and
  `*cd` alone goes there), a full path goes there, and `*cd -` goes back to
  the project before. Tab finishes the folder's name. `*project ~/notes`
  and `*open project ~/notes` say the same. Open files stay open, unsaved
  changes and all.
- **From the desktop, tiny opens as an editor would.** Started from the
  applications menu, its icon, or a file opened from a file manager, it
  opens with the browser hidden: the file across the whole window, or with
  no file, the folder, with how to bring the browser back (`Ctrl+T`) and
  `*cd` for another one. The launchers ask for it with the new
  `--hide-browser`, which works from a terminal too.

## 0.6.9 - 2026-11-05

- **tiny is in the applications menu**, with an icon of its own: the green
  disk and the t from msaunders.dev, in white. The installers put it in the
  Linux menu, in Launchpad on a Mac (as tiny.app, in `~/Applications`) and
  in the Start menu on Windows. Opened from there, it starts in a terminal:
  the one the desktop is set to use on Linux, the one tiny was installed
  from on a Mac, Windows' own on Windows.
- **And among the programs that open text files.** A file manager's "Open
  with" offers tiny for text, Markdown and code, and choosing it there once,
  as the program for a kind of file, makes a double-click open those in
  tiny. tiny never makes itself the default for anything.
- `tiny --update` brings both along, and `tiny --uninstall` takes them away
  again with the rest.

## 0.6.8 - 2026-11-02

- **Changed lines are marked beside their numbers.** In a file in a git
  repository, a line new since the last commit is marked green, a changed
  one blue, and a red mark at the foot of a line says lines after it were
  deleted, the way other editors mark them. The marks follow what you type,
  saved or not, and go once it is committed, whatever made the commit.
  `*set line_marks false` turns them off, and `theme.line_added`,
  `theme.line_modified` and `theme.line_deleted` color them.

## 0.6.7 - 2026-11-02

- **Branches in the git window.** Under the changes, the branches: the ones
  here, with a `*` on the one checked out, and the ones on a remote that no
  branch here follows yet. Enter switches to one, making it here if it is
  on a remote, and the row at the top makes a new one. `n` makes a branch,
  `d` deletes one (asking first, and again if its commits are on no other
  branch), `R` renames one and `m` merges one into the branch checked out.
  The same from the bar: `*branch`, `*switch`, `*delete branch`,
  `*rename branch` and `*merge`, and Tab finishes a branch's name.
  Switching and merging wait until every file is saved. The history is
  beside the branches.
- **Ready for the AUR**, as `tiny-ide-bin`, the prebuilt release, and
  `tiny-ide`, built from source; see `packaging/aur`. A tiny that a package
  manager installed leaves updating and removing it to that manager.

## 0.6.6 - 2026-11-01

- **The arrows stay in the part you are in.** With the browser gone into,
  right on a file no longer jumps into the file, and in the git window right
  and left no longer cross between the list and the diff. Moving between
  parts is Esc and the arrows; Enter still opens a file.
- **The browser opens files into the pane you were last in.** With two
  panes, picking the other one on the way to the browser no longer takes it
  over: the browser's cursor shows its files in the pane last gone into,
  green, until another pane is gone into. Going into the terminal does not
  change which pane that is.

## 0.6.5 - 2026-11-01

- **Pick a part, then go in.** Esc steps out of the browser, a file or the
  terminal, and the arrows pick another part, outlined in white; Enter goes
  into it, and the outline turns green. Esc no longer quits; `Ctrl+Q` does.
  A click goes straight into the part it lands on, and the wheel scrolls
  whatever it is over. While picking, `/` searches and the new `*` starts a
  command, whatever is picked. The git window's list and diff work the same
  way, and both outline colors are settings: `theme.border_focus` and
  `theme.border_entered`.
- **Git in the browser.** In a repository, a file changed since the last
  commit is yellow, a new one green, one `.gitignore` leaves out gray, and a
  conflict red. A folder takes the color of what is inside it. These are
  settings too.
- **Initialize, publish, clone.** A project with no repository gets three
  buttons in the git window. Initialize makes it one. Publish makes it one if
  it is not, commits everything as the first commit, and pushes it: to a new
  private GitHub repository, made with `gh` (`*publish public` for a public
  one), or to any address typed after it. Clone brings a repository into the
  project, or into a folder of its own if the project has files. A branch
  with nowhere to push to yet gets a publish button too. `*init`,
  `*publish` and `*clone` do the same from the bar.
- In the terminal, Esc at the shell's prompt steps out, like everywhere
  else; a program that takes the whole screen still gets it.

## 0.6.4 - 2026-10-31

- **The map reads any language.** It used to know the calls in Rust, Python
  and JavaScript and nothing else. Now it finds them in C, C++, Go, Java,
  C#, Ruby, PHP, Kotlin, Swift, Lua, shell and most other languages tiny
  colors, and draws a fourth kind of link: a file that names another by its
  path, as an include, an import, a stylesheet or a script does. `4` shows
  or hides those. What `.gitignore` names is left out, and the map opens a
  second time at once.
- **It is called the map**, everywhere, rather than the project map.
- **Links are clickable.** A click on a link in a note follows it: a web
  address opens in your browser, and a link to a file, or a wikilink, opens
  that file in tiny, at the heading it names. In text being edited, where a
  click places the cursor, Ctrl and a click follows it.
- **Outside a git repository**, the git window simply says "no git
  repository".

## 0.6.3 - 2026-10-27

- **Typing is many times quicker.** Each key used to color every line on
  screen over again, and up to fifty lines above them. Now it colors the
  line it changed, and the lines after it only as far as the change reaches.
  In a file of Rust a key now reaches the screen in about a quarter of a
  millisecond, where it took 2 to 4, and sooner than in micro.

## 0.6.2 - 2026-10-27

- **Colors in files of any length.** A file past 20,000 lines used to show
  no colors at all, and the first jump to the end of a long one could hold
  tiny up for a second or more. Now every file has its colors, however
  long, and a jump anywhere in it shows them at once.
- **Resize with the mouse.** Drag the border between any two parts of the
  window: the browser's edge, the border between two panes or above the
  terminal, and in the git window the list's edge and the border between the
  halves of a diff. The parts always fill the window, and neither gets
  smaller than leaves room for what it holds.
- **Smaller and quicker.** Between 0.5 and 0.8 MB smaller, whatever the
  system, and a key reaches the screen a little sooner, now that the program
  is optimized as one piece. A long file's colors keep one copy of each state the parser
  comes back to, rather than one every fifty lines.

## 0.6.1 - 2026-10-23

- **The mouse.** A click puts the cursor anywhere and a drag selects. A
  double click takes a word, a triple click or the line numbers a line, and
  Alt with a click adds a cursor. In the browser, the map and the git window
  the first click picks and the second opens; a search result opens with
  one. A click on a pane or the terminal gives it the keyboard, and a
  program in the terminal that asks for the mouse gets it.
- **Tab finishes words.** At the end of a word, Tab finishes it from the
  words in the file, the nearest first, and again gives the next. Anywhere
  else it indents, as it did.
- **Tab in the bar** knows `split`, `close` and the values of a setting, and
  on a word with several endings goes round them.

## 0.6.0 - 2026-10-23

- **Select, copy and paste.** Shift with any key that moves selects, and
  `Ctrl+A` selects everything. `Ctrl+C`, `Ctrl+X` and `Ctrl+V` copy, cut and
  paste through your system's clipboard (over SSH, the terminal's), or the
  whole line with nothing selected. A paste from the terminal goes in as it
  was copied, indents and all.
- **More cursors.** `Alt+N` selects the word and adds a cursor at each next
  place it is, and `Alt+Shift+Up` and `Down` add one above or below.
  Typing, deleting, pasting and moving happen at every cursor; `Esc` lets
  go.
- **Any number of panes**, side by side and stacked in any mix: `*split`,
  `*split down` and `*close`. `Ctrl+W` goes to the next one, and with one,
  splits it.
- **A terminal.** `Ctrl+O` runs your shell in the project, under the panes,
  and `Ctrl+O` comes back.
- **Patterns.** A search between slashes, `/fn \w+/`, is a regular
  expression, and so is a `*replace`, whose replacement can use what it
  captured: `*replace /(\w+)@a/ with $1@b`.
- **Macros.** `Ctrl+R` records keys and `Ctrl+P` plays them back. `*play 20`
  plays them twenty times.
- **The cursor's shape**, with `cursor_shape` (`block`, `bar`, `underline`)
  and `cursor_blink`.
- **A manual page.** `man tiny` has every key, and the installer puts it
  beside tiny.
- **Keys that moved:** `Ctrl+A` selects all, so `Home` is the start of a
  line. `Shift+Left` and `Shift+Right` select, so `Ctrl+W` moves between
  panes. `Ctrl+C` and `Ctrl+V` copy text in a file and files in the browser.
- Undo puts back what was selected, and each pane keeps its own selection.

## 0.5.6 - 2026-10-23

- **The best each terminal can do.** Windows' own console (around Command
  Prompt or PowerShell) and the Linux console draw box lines, arrows and
  bullets from the characters every console font has, where 0.5.5 drew
  plain ASCII. ASCII is left for terminals not reading UTF-8.
- **Faint, said another way.** Windows' own console draws faint text at full
  strength, so there it is dark gray, and headings still fade. With
  `NO_COLOR`, dark gray text is faint instead of plain.
- `glyphs` takes `console` too.

## 0.5.5 - 2026-10-23

- **Any font, any terminal.** tiny looks at the terminal it is running in
  and draws to suit it: line drawing where the font has it and plain ASCII
  where it may not (the Linux console, a vt100, Windows' own console), and
  as many colors as the terminal shows, down to none for `NO_COLOR`. The
  `glyphs` and `colors` settings override it, and plugins can set them with
  the new `tiny.set`.
- **Two panes.** `Ctrl+W` splits the space beside the browser in two, on
  every OS. `Shift+Left` and `Shift+Right` move between them.
- **Windows on Arm** has its own build, and the installer picks it.
- **Sizes** read in KiB, MiB and GiB, to two decimal places.
- **Git:** the change list and the message box scroll, git never stops to
  ask for a password, and Sync pushes after it pulls.
- **Notes:** headings fade one step per level. Lists, quotes and code in
  lists render the way they are written, and wikilinks, footnotes, HTML,
  front matter and table alignment draw properly. Editing a long note keeps
  your place.
- **Map:** sees all of a Rust file, and links land where they point
  (`[[note#heading]]`, `My%20note.md`, part of a path).
- **Files:** renaming a folder keeps the unsaved edits inside it, a replace
  changes open files where you can undo it, and mixed line endings are
  saved as they were read.
- **Commands:** a commit message keeps every word, Tab works after every
  spelling of a verb, and hidden files open by name.
- **Lighter:** files you only look at are not kept in memory, minified files
  no longer stall the editor, undo has a memory limit, and idle tiny draws
  nothing.
- **Fixes:** Backspace works on terminals that send it as Ctrl+H, Shift+Tab
  works in the map, tabs and wide characters keep the cursor on its text,
  Ctrl+C stops the installer, and running the tests no longer resets your
  `tiny.conf`.

## 0.5.1 - 2026-10-21

- **Every heading level renders.** `###` and deeper used to show their
  hashes. They fade by depth now, bold to dim, with no markup showing through
  and no extra rules on the page.
- **Tabs are drawn.** A tab reached the screen as a cell holding nothing, so
  a tab indented file lost its shape and a tab between two words joined them.
  Tabs now expand to their stops everywhere: the editor, the preview, markdown
  and the git diff. Makefiles and Go keep their indentation.

## 0.5.0 - 2026-10-11

- **Commands are sentences.** `*copy temp.txt to notes`, `*goto function
  main`, `*goto word todo in notes.md`, `*replace hi with hello`. Many ways to
  say each (`go to`, `open`, `jump to`; `remove`, `rm`; `change … to`), and
  every older spelling still works.
- **The bar says what Enter will do** on the line under it, with counts,
  before anything happens.
- **Names from anywhere.** `notes` is the folder called notes wherever it is;
  `readme` finds README.md. Two with one name are listed, not guessed.
- **goto** a line, function, word, text, heading, file or folder, in one file
  with `in a.md`, otherwise across the project. Again goes to the next one.
- **replace** is whole words. With no `in` it does the whole project and asks
  first; `in a.md` changes that file, and `Ctrl+Z` undoes it.
- `*open map`, `*show git`, `*help` open those windows.
- Updating no longer prints the first-install advice.
- **Third-party notices.** `tiny --licenses`, and every download, carry the
  copyright and license of everything compiled in: each crate, Lua, and the
  color themes.

## 0.4.6 - 2026-10-11

- **A much faster project map.** Opening it reads files on every core and
  skips the ones with nothing to find in them, like pictures. A 20,000-note
  vault opens in half a second instead of three, and a 25,000-file code
  folder in about five instead of thirty. Moving around it takes
  milliseconds, not two seconds a key.
- **Faster search.** Files are read on every core, a lowercase search is no
  slower than one with capitals, and fast typing searches once rather than
  once a letter. Up to 10× quicker on big folders.
- **Faster notes.** Code blocks in markdown draw quicker.
- **Fixes:** maps of very large projects lay out correctly; `tiny
  --licenses` lists the crates only the Windows build uses.

## 0.4.5 - 2026-10-10

- **Releases.** Ready-made tiny for macOS, Linux and Windows, Intel and ARM.
  The install line downloads it; no Rust needed. The installers also offer
  git and ffmpeg (and xdg-utils on Linux) if they are missing, and Windows
  needs no Visual C++ runtime.
- **Updates.** tiny says when a new version is out, and `y` installs it.
  Also `tiny --update` and `*update`. `update_check = false` stops it asking.
- **Plugins.** Lua files in the plugins folder add commands and react to
  opening and saving. Settings → `Plugins` opens the folder; `*reload` loads
  new ones.
- **Keys that work on every terminal**, macOS Terminal included: `?` help,
  `Ctrl+G` git, `Ctrl+L` map, `Ctrl+T` browser, `Ctrl+F` search, `Ctrl+A` /
  `Ctrl+E` line ends, `Ctrl+U` / `Ctrl+D` page, `⌥←` / `⌥→` words, `<` / `>`
  browser width. No function keys, Ctrl+digits or Ctrl+arrows needed.
- **`Ctrl+N`** opens another tiny on the same project, in a new window.
- **Windows:** file paste is `Ctrl+P`, since Windows Terminal keeps `Ctrl+V`.
- **PDFs and audio** open in your own viewer on Enter, like pictures and video.
- **Keybinds, settings and help:** fewer words, no duplicate keys. Key names
  from older configs still work.

## 0.3.1 and earlier

Before releases, see the git history.
