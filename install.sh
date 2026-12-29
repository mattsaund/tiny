#!/bin/sh
# Install tiny on Linux, macOS, the BSDs, Android in Termux, Solaris, illumos,
# Haiku, GNU/Hurd, or anything like them.
#
#   curl -fsSL https://raw.githubusercontent.com/mattsaund/tiny/main/install.sh | sh
#
# A BSD comes without curl, and with a program of its own that does the same:
# `fetch -qo -` on FreeBSD and DragonFly, `ftp -Vo -` on OpenBSD and NetBSD.
#
# It downloads the ready-made binary from the latest GitHub release, where
# there is one for the machine, and stops if that is not the file that was
# released. Only when there is none, or it will not run here, or this is run
# from inside a checkout, does it build from source, fetching the source itself
# when piped from the web.
#
# It puts tiny in the applications menu, with its icon, among the programs a
# file manager offers for text files. Then it offers what tiny reaches for
# while it runs (git for the git window, ffmpeg for video and audio details,
# xdg-utils to open files on a desktop) with the system's own package manager,
# in one question. tiny runs without them.
#
# Override anything with the environment:
#   TINY_REPO=...         git URL to clone
#   TINY_REF=...          branch or tag (default: main); a version tag like
#                         v0.4.5 installs that release
#   TINY_PREFIX=...       where the binary lands (default: ~/.local/bin, and in
#                         Termux and on Haiku the folder there is for programs)
#   TINY_FROM_SOURCE=1    build even where a download is available

set -eu

REPO="${TINY_REPO:-https://github.com/mattsaund/tiny.git}"
REF="${TINY_REF:-main}"

have() { command -v "$1" >/dev/null 2>&1; }

# Android goes by the name of Linux, and has little else in common with the rest
# of them. What runs this there is Termux, whose own programs say which it is.
SYSTEM="$(uname -s)"
[ "$(uname -o 2>/dev/null)" != Android ] || SYSTEM=Android

# Redox has neither an awk nor a grep, and half of this is done with them.
if [ "$SYSTEM" = Redox ]; then
    echo "On Redox, unpack this with tar xf, and put tiny wherever you like:" >&2
    echo "https://github.com/mattsaund/tiny/releases/latest/download/tiny-x86_64-unknown-redox.tar.gz" >&2
    exit 1
fi

# Termux has one folder for programs, which is on the PATH and as much yours as
# the rest of it. It is in what Termux calls PREFIX, and the programs this runs
# read that too, so nothing of the script's own goes by that name. Haiku has one
# in your home for what is not a package of its own, on the PATH as well.
case "$SYSTEM" in
    Android) BIN="${PREFIX:-/data/data/com.termux/files/usr}/bin" ;;
    Haiku) BIN="$HOME/config/non-packaged/bin" ;;
    *) BIN="$HOME/.local/bin" ;;
esac
BIN="${TINY_PREFIX:-$BIN}"

# What there is to fetch with: curl, the program the BSD came with, or wget.
# `fetch` and `ftp` are other programs altogether anywhere else.
case "$SYSTEM" in
    FreeBSD|DragonFly|MidnightBSD) fetchers="curl fetch wget" ;;
    OpenBSD|NetBSD) fetchers="curl ftp wget" ;;
    *) fetchers="curl wget" ;;
esac
FETCHER=""
for f in $fetchers; do
    if have "$f"; then FETCHER=$f; break; fi
done

# Write what is at the address `$1` to standard output.
download() {
    case "$FETCHER" in
        curl) curl -fsSL "$1" ;;
        fetch) fetch -q -o - "$1" ;;
        ftp) ftp -V -o - "$1" ;;
        wget) wget -q -O - "$1" ;;
        *) return 1 ;;
    esac
}

# --- the readout ---------------------------------------------------------------
#
# Everything the installer does goes past as a line of its own, scrolling up
# the terminal, with one progress bar for the whole install on the line below:
#
#   downloading tiny 0.7.4 for Linux (x86_64)
#     https://github.com/mattsaund/tiny/releases/download/v0.7.4/tiny-...
#     3.49 MB
#   installed /home/you/.local/bin/tiny (8.60 MB)
#     [#########################...]  90%  putting tiny in place
#
# A line is written over the bar and the bar drawn again under it, so the bar
# stays the last line however much goes past above it. The bar goes as spaces
# first, so a shorter line leaves none of it behind.
#
# Not to a terminal (a log file, a CI job, a pipe), the lines are written and
# the bar is not: a bar redrawn with carriage returns into a file is a single
# unreadable line thousands of characters long.

BAR=""
BAR_AT=0
BAR_WHAT=""
BAR_TRACK=28
BAR_LABEL=40
BAR_LEN=0
BAR_FULL='############################'
BAR_EMPTY='............................'

tty_out() { [ -t 1 ] && [ "${TERM:-dumb}" != dumb ]; }

# The bar, over the line it is on: [##########..................]  37%  what
draw_bar() {
    f=$(( BAR_AT * BAR_TRACK / 100 ))
    printf '\r  [%.*s%.*s] %3d%%  %-*.*s' "$f" "$BAR_FULL" \
        "$(( BAR_TRACK - f ))" "$BAR_EMPTY" "$BAR_AT" "$BAR_LABEL" "$BAR_LABEL" "$BAR_WHAT"
}

# The bar at `$1` percent of the whole install, beside `$2`, what is happening.
# It only goes forward: there is one bar, from the start of the install to its
# end, and a guess that runs ahead (a crate count, say) is not taken back.
#
# The first one sizes it to the terminal: a bar wider than the terminal wraps,
# and a carriage return cannot reach back up a line to draw it again. A
# terminal too narrow for any bar gets the lines alone.
progress() {
    [ "$1" -lt "$BAR_AT" ] || BAR_AT=$1
    BAR_WHAT=$2
    [ "$BAR_AT" -le 100 ] || BAR_AT=100
    tty_out || return 0
    if [ -z "$BAR" ]; then
        # Quiet before /dev/tty is opened, so a terminal without one says
        # nothing about it.
        cols=$(stty size 2>/dev/null </dev/tty | cut -d' ' -f2)
        case "$cols" in ''|*[!0-9]*|0) cols=80 ;; esac
        # The brackets, the percentage and the spaces between take 11
        # columns, and the last is left for the cursor.
        room=$(( cols - 12 ))
        [ "$room" -ge 12 ] || return 0
        BAR_TRACK=28
        [ "$room" -ge 58 ] || BAR_TRACK=$(( room / 2 ))
        BAR_LABEL=$(( room - BAR_TRACK ))
        [ "$BAR_LABEL" -le 40 ] || BAR_LABEL=40
        BAR_LEN=$(( 11 + BAR_TRACK + BAR_LABEL ))
        BAR=1
    fi
    draw_bar
}

# A line of the readout, above the bar when there is one.
say() {
    if [ -n "$BAR" ]; then
        printf '\r%*s\r%s\n' "$BAR_LEN" '' "$*"
        draw_bar
    else
        printf '%s\n' "$*"
    fi
}

# What a program says, a line at a time, into the readout.
lines() {
    while IFS= read -r line || [ -n "$line" ]; do
        say "$line"
        line=''
    done
}

# The bar left as it stands, and what comes next on the line below it.
end_bar() {
    if [ -n "$BAR" ]; then
        printf '\n'
        BAR=""
    fi
}

# The bar wiped away, for a question to have its line, or for another way of
# installing to start a bar of its own.
drop_bar() {
    if [ -n "$BAR" ]; then
        printf '\r%*s\r' "$BAR_LEN" ''
        BAR=""
    fi
    BAR_AT=0
}

die() {
    end_bar
    printf 'install: %s\n' "$*" >&2
    exit 1
}

# `$1` bytes, in the README's units.
bytes() {
    awk -v b="$1" 'BEGIN {
        if (b >= 1000000) printf "%.2f MB\n", b / 1000000
        else if (b >= 1000) printf "%.1f KB\n", b / 1000
        else printf "%d bytes\n", b
    }'
}

# The size of the file `$1`, in bytes.
size_of() { wc -c < "$1" | tr -d ' '; }

# A yes-or-no question, where Enter means yes. It reads from the terminal
# rather than stdin, because piped from the web stdin is this script, and a
# `read` from there would take its next line as the answer. With no terminal to
# ask, the answer is no.
ask() {
    drop_bar
    printf '  [Y/n] '
    if [ -t 0 ]; then reply_src=/dev/stdin; else reply_src=/dev/tty; fi
    { read -r reply < "$reply_src"; } 2>/dev/null || { reply=n; printf '\n'; }
    case "${reply:-y}" in [Nn]*) return 1 ;; esac
}

# A temporary directory.
#
# `mktemp -d` with no template is a GNU extension. BSD's (which is macOS's)
# wants either a template or `-t`, and exits with a usage message otherwise, so
# a script that only knows the GNU spelling dies on a Mac before it has done
# anything. Try the short form, fall back to the form both understand.
temp_dir() { mktemp -d 2>/dev/null || mktemp -d -t tiny; }

# Everything to clean up on the way out, however we leave. One EXIT trap,
# because a second would silently replace the first. Ctrl+C and a kill exit
# (which runs it): a handler that only cleaned up would return, and the script
# would carry on from where it was, using the files it had just deleted. A
# bar still drawn is finished first, so the shell's prompt has a line of its
# own after a Ctrl+C.
SRC=""
SRC_IS_TEMP=""
ROOT=""
WATCHER=""
cleanup() {
    [ -z "$WATCHER" ] || kill "$WATCHER" 2>/dev/null || true
    end_bar
    [ -n "$SRC_IS_TEMP" ] && [ -n "$SRC" ] && rm -rf "$SRC"
    [ -n "$ROOT" ] && rm -rf "$ROOT"
    return 0
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

# Put the binary at $1 in $BIN, over whatever tiny is already there.
#
# Copied in beside the old one and renamed over it. A rename replaces a program
# even while it runs (which it is, when tiny is updating itself) without
# touching the copy it is running from; writing over it in place would not,
# and a copy from a temporary directory on another disk is a write.
put_in_place() {
    mkdir -p "$BIN" \
        && cp "$1" "$BIN/.tiny.new" \
        && chmod +x "$BIN/.tiny.new" \
        && mv -f "$BIN/.tiny.new" "$BIN/tiny" \
        || { rm -f "$BIN/.tiny.new"; return 1; }
}

# Put the manual page at $1 where `man tiny` finds it: share/man/man1 beside
# the folder the binary is in, so ~/.local/share/man for ~/.local/bin. man
# looks there by itself, for every bin on the PATH, and on Haiku where Haiku
# keeps them. A page that cannot be put in place costs only `man tiny`, so it is
# never a reason to stop.
put_man() {
    [ -f "$1" ] || return 0
    man_dir="$(dirname "$BIN")/share/man/man1"
    [ "$SYSTEM" != Haiku ] || man_dir="$(dirname "$BIN")/documentation/man/man1"
    if { mkdir -p "$man_dir" && cp "$1" "$man_dir/tiny.1"; } 2>/dev/null; then
        say "installed $man_dir/tiny.1"
    fi
}

# --- the applications menu ---------------------------------------------------
#
# tiny where the system keeps its programs, with its icon, and among the
# programs a file manager offers to open a text file with: a menu entry on
# Linux, and an app in ~/Applications on a Mac. From the folder `$1`, which is
# the release's `desktop` folder or the source's `packaging/desktop`. Like the
# manual page, none of it is a reason to stop: tiny runs from the terminal
# without it. `tiny --uninstall` takes it away again.

# Set once tiny is in the menu, for `finish` to say so.
MENU=""

# With the bar at `$2` percent while it does it.
put_desktop() {
    [ -d "$1" ] || [ "$SYSTEM" = Haiku ] || return 0
    case "$SYSTEM" in
        Darwin)
            progress "$2" "tiny.app"
            put_app "$1" ;;
        # Android's menu is of apps, and Termux is the one there.
        Android) ;;
        Haiku)
            progress "$2" "the Deskbar"
            put_deskbar_entry ;;
        *)
            progress "$2" "the applications menu"
            put_menu_entry "$1" ;;
    esac
}

# tiny in the menu of Haiku's Deskbar, which starts what is in a folder of its
# own in your home: a script, as tiny is for a terminal and has to be given one.
put_deskbar_entry() {
    script="$HOME/config/settings/deskbar/menu/Applications/tiny"
    quoted="$(printf '%s\n' "$BIN/tiny" | sed "s/'/'\\\\''/g")"
    if { mkdir -p "$(dirname "$script")" \
        && printf '%s\n' '#!/bin/sh' \
            "exec Terminal -t tiny -w \"\$HOME\" '$quoted' \"\$@\"" > "$script" \
        && chmod +x "$script"; } 2>/dev/null; then
        say "installed $script"
        MENU=1
    fi
}

# `$1` as one argument on a desktop entry's Exec line: in double quotes, with
# the four characters that mean something inside them escaped; then every
# backslash doubled, which the file's own rules for strings take back out;
# and `%`, which starts a field code, doubled. It is given as a whole line here,
# and wherever else it goes through sed: Solaris' leaves out a last one that has
# no end.
desktop_quote() {
    printf '"%s"' "$(printf '%s\n' "$1" \
        | sed -e 's/[\\"`$]/\\&/g' -e 's/\\/\\\\/g' -e 's/%/%%/g')"
}

# A menu entry, in share/applications beside the folder the binary is in
# (so ~/.local/share for ~/.local/bin, where the desktop looks), and the icon
# in every size, in the hicolor theme every desktop falls back on. The entry
# names the binary by its full path, since what a desktop finds on its PATH
# is not always what a terminal does, and keeps any arguments the release's
# own entry gives it (0.7.0's gave --hide-browser). Terminal=true, so the
# desktop opens it in the terminal it is set to use.
#
# Started from the menu with no file, tiny opens the folder it starts in,
# and that is the home folder, with Desktop, Documents and the rest in it:
# Path says so, rather than leaving it to whatever started the terminal.
# Not for an install as root, which is everyone's and has no one home.
put_menu_entry() {
    [ -f "$1/tiny.desktop" ] || return 0
    share="$(dirname "$BIN")/share"
    apps="$share/applications"
    exe="$(desktop_quote "$BIN/tiny")"
    home=""
    if [ "$(id -u)" -ne 0 ] && [ -n "${HOME:-}" ]; then
        home="$(printf '%s\n' "$HOME" | sed 's/\\/\\\\/g')"
    fi
    if ! { mkdir -p "$apps" \
        && EXE="$exe" HOMEDIR="$home" awk '
            /^Path=/ && ENVIRON["HOMEDIR"] != "" { next }
            /^Exec=tiny / {
                print "Exec=" ENVIRON["EXE"] substr($0, 10)
                if (ENVIRON["HOMEDIR"] != "") print "Path=" ENVIRON["HOMEDIR"]
                next
            }
            { print }' \
            "$1/tiny.desktop" > "$apps/.tiny.desktop.new" \
        && mv -f "$apps/.tiny.desktop.new" "$apps/tiny.desktop"; } 2>/dev/null; then
        rm -f "$apps/.tiny.desktop.new"
        return 0
    fi
    say "installed $apps/tiny.desktop"
    if [ -d "$1/icons" ] \
        && { mkdir -p "$share/icons" && cp -R "$1/icons/." "$share/icons/"; } 2>/dev/null; then
        # Smallest first, the drawing that scales to any size before them.
        (cd "$1/icons/hicolor" 2>/dev/null && find . -type f) | sed 's#^\./##' | sort -n \
            | while IFS= read -r icon; do say "installed $share/icons/hicolor/$icon"; done
    fi
    # Desktops that keep a cache of these, rather than looking each time,
    # are told: GNOME's of which programs open which files, GTK's of icons
    # (only where there already is one: one made here would hide every icon
    # it did not list), and KDE's of everything.
    if have update-desktop-database; then
        update-desktop-database -q "$apps" >/dev/null 2>&1 || true
        say "updated the list of programs for each kind of file"
    fi
    if [ -f "$share/icons/hicolor/icon-theme.cache" ] && have gtk-update-icon-cache; then
        gtk-update-icon-cache -q -t -f "$share/icons/hicolor" >/dev/null 2>&1 || true
        say "updated the icon cache"
    fi
    for sycoca in kbuildsycoca6 kbuildsycoca5; do
        if have "$sycoca"; then
            "$sycoca" >/dev/null 2>&1 || true
            say "updated KDE's menu"
            break
        fi
    done
    MENU=1
}

# `$1` in single quotes, for a shell to read back as it is.
sh_quote() {
    printf "'%s'" "$(printf '%s\n' "$1" | sed "s/'/'\\\\''/g")"
}

# The terminal a Mac opens tiny in from Finder and Launchpad: the one this is
# being installed from, when it is one that can be told to run a program, and
# otherwise Terminal, which every Mac has.
mac_terminal() {
    case "${TERM_PROGRAM:-}" in
        iTerm.app) echo iTerm; return ;;
        WezTerm) echo WezTerm; return ;;
        ghostty) echo Ghostty; return ;;
    esac
    if [ -n "${KITTY_WINDOW_ID:-}" ]; then
        echo kitty
    elif [ -n "${ALACRITTY_WINDOW_ID:-}${ALACRITTY_SOCKET:-}" ]; then
        echo Alacritty
    else
        echo Terminal
    fi
}

# What tiny.app runs: tiny on the file it was handed, or on none, in a new
# window of the terminal from `mac_terminal`. A program Finder starts gets
# none of a shell's settings, so this one carries the PATH tiny was
# installed with (git and ffmpeg are often in Homebrew's folder) and the
# language, for tiny to know it may draw beyond ASCII.
mac_launcher() {
    term=$1
    q_tiny=$(sh_quote "$BIN/tiny")
    q_path=$(sh_quote "PATH=$PATH")
    q_lang=""
    if [ -n "${LANG:-}" ]; then q_lang=" $(sh_quote "LANG=$LANG")"; fi
    cat <<EOF
#!/bin/sh
# Opens tiny on the file named, in a new window of $term. Written by tiny's
# install.sh; tiny.app runs it.
set -eu
run="cd && exec /usr/bin/env $q_path$q_lang $q_tiny"
if [ -n "\${1:-}" ]; then
    run="\$run '\$(printf '%s' "\$1" | sed "s/'/'\\\\\\\\''/g")'"
fi
EOF
    case "$term" in
        Terminal|iTerm)
            # A .command file is a script both of these run in a window of
            # their own, and opening one asks no permission of anybody: the
            # way Ctrl+N opens its window (see terminal.rs). It deletes
            # itself as it starts.
            cat <<'EOF'
script="$(mktemp "${TMPDIR:-/tmp}/tiny.XXXXXX")"
mv "$script" "$script.command"
script="$script.command"
printf '#!/bin/sh\nrm -f "$0"\n%s\n' "$run" > "$script"
chmod +x "$script"
EOF
            printf 'open -a %s "$script"\n' "$term"
            ;;
        *)
            case "$term" in
                WezTerm) args="start -- /bin/sh -c" ;;
                kitty) args="/bin/sh -c" ;;
                *) args="-e /bin/sh -c" ;;
            esac
            printf 'open -na %s --args %s "$run"\n' "$term" "$args"
            ;;
    esac
}

# tiny.app, in ~/Applications, where Launchpad and Spotlight find it and a
# Mac's "Open With" can offer it for text. An AppleScript applet, because
# Finder hands an app the files to open as events rather than as arguments
# and AppleScript is what every Mac can build one from; all it does is run
# the launcher above, kept in the app beside it.
put_app() {
    have osacompile || return 0
    apps="$HOME/Applications"
    if [ "$(id -u)" -eq 0 ]; then apps=/Applications; fi
    work="$(temp_dir)" || return 0
    app="$work/tiny.app"
    cat > "$work/tiny.applescript" <<'EOF'
-- tiny, from Finder, Launchpad or the Dock: open-tiny runs it in a window of
-- a terminal, on each file it was given, or on none.
on run
	openTiny("")
end run

on open theItems
	repeat with anItem in theItems
		openTiny(POSIX path of anItem)
	end repeat
end open

on openTiny(thePath)
	set launcher to POSIX path of (path to resource "open-tiny")
	do shell script quoted form of launcher & " " & quoted form of thePath
end openTiny
EOF
    if ! osacompile -o "$app" "$work/tiny.applescript" >/dev/null 2>&1; then
        rm -rf "$work"
        return 0
    fi
    res="$app/Contents/Resources"
    plist="$app/Contents/Info.plist"
    term="$(mac_terminal)"
    mac_launcher "$term" > "$res/open-tiny"
    chmod +x "$res/open-tiny"
    if [ -f "$1/tiny.icns" ]; then
        cp "$1/tiny.icns" "$res/applet.icns"
        # A newer osacompile puts the icon in an asset catalog as well,
        # which a Mac would show instead.
        rm -f "$res/Assets.car"
        plutil -remove CFBundleIconName "$plist" >/dev/null 2>&1 || true
    fi
    version="$("$BIN/tiny" --version 2>/dev/null | sed 's/^tiny //')"
    # What it is called, what it opens (text of every kind, offered rather
    # than taken: it is never the default for anything until you say), and
    # which tiny it starts, for `tiny --uninstall` to know it.
    plutil -replace CFBundleIdentifier -string dev.msaunders.tiny "$plist" \
        && plutil -replace CFBundleName -string tiny "$plist" \
        && plutil -replace CFBundleDisplayName -string tiny "$plist" \
        && plutil -replace CFBundleShortVersionString -string "${version:-0}" "$plist" \
        && plutil -replace TinyBinary -string "$BIN/tiny" "$plist" \
        && plutil -replace CFBundleDocumentTypes -json '[{
            "CFBundleTypeName": "Text",
            "CFBundleTypeRole": "Editor",
            "LSHandlerRank": "Alternate",
            "LSItemContentTypes": ["public.text", "public.plain-text",
                "public.source-code", "public.script", "public.shell-script",
                "public.json", "public.xml", "public.yaml",
                "net.daringfireball.markdown",
                "public.comma-separated-values-text",
                "public.tab-separated-values-text", "public.log"]
        }]' "$plist" >/dev/null 2>&1 \
        || { rm -rf "$work"; return 0; }
    # Changed after it was signed, so signed again, ad hoc: a Mac with Apple
    # silicon runs nothing unsigned.
    codesign --force --sign - "$app" >/dev/null 2>&1 || true
    if ! { mkdir -p "$apps" && rm -rf "$apps/tiny.app" && mv "$app" "$apps/tiny.app"; } 2>/dev/null; then
        rm -rf "$work"
        return 0
    fi
    rm -rf "$work"
    say "installed $apps/tiny.app, which opens tiny in $term"
    lsregister=/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister
    if [ -x "$lsregister" ]; then
        "$lsregister" -f "$apps/tiny.app" >/dev/null 2>&1 || true
        say "told Launchpad and Open With about it"
    fi
    MENU=1
}

# --- the system's package manager ---------------------------------------------

# The package manager this system has, by the name of its command: the
# system's own first, Homebrew last. Nothing when there is none. Termux has
# apt too, but its `pkg` is the one that knows there is no root on a phone.
package_manager() {
    case "$SYSTEM" in
        FreeBSD|DragonFly|Android) managers="pkg" ;;
        Haiku) managers="pkgman" ;;
        OpenBSD) managers="pkg_add" ;;
        NetBSD) managers="pkgin" ;;
        *) managers="apt-get dnf pacman zypper apk xbps-install emerge eopkg pkgin brew" ;;
    esac
    for pm in $managers; do
        if have "$pm"; then
            echo "$pm"
            return 0
        fi
    done
}

# Run a command as root: directly when we are, and when we are not, through
# sudo, or OpenBSD's doas if it has been set up, or su, which every system has.
# Each asks for its password on the terminal, which works piped from the web.
as_root() {
    if [ "$(id -u)" -eq 0 ] || [ "$SYSTEM" = Android ]; then
        "$@"
    elif have sudo; then
        sudo "$@"
    elif have doas && [ -f /etc/doas.conf ]; then
        doas "$@"
    elif have su; then
        say "installing needs root's password"
        # One string for root's shell, of words that are ours: commands,
        # options and the names of packages.
        su root -c "$*" </dev/tty
    else
        say "installing needs root, and there is no sudo, doas or su"
        return 1
    fi
}

# What `$2` is called by the package manager `$1`, where it is not the same
# word everywhere. `cc` stands for "a C compiler", whatever provides one.
package_name() {
    case "$1:$2" in
        dnf:ffmpeg) echo ffmpeg-free ;;
        apt-get:cc) echo build-essential ;;
        pacman:cc) echo base-devel ;;
        apk:cc) echo build-base ;;
        pkg:cc) echo clang ;;
        emerge:git) echo dev-vcs/git ;;
        emerge:ffmpeg) echo media-video/ffmpeg ;;
        emerge:xdg-utils) echo x11-misc/xdg-utils ;;
        pkgin:git) echo git-base ;;
        # By what is in the package, which is called something else.
        pkgman:ffmpeg) echo cmd:ffprobe ;;
        pkgman:cc) echo cmd:gcc ;;
        # One package for every version, and the newest wanted.
        pkgin:ffmpeg)
            pkgin avail 2>/dev/null | sed -n 's/^\(ffmpeg[0-9][0-9]*\)-[0-9].*/\1/p' \
                | sort -t g -k 2n | tail -n 1 ;;
        *:cc) echo gcc ;;
        *) echo "$2" ;;
    esac
}

# Install packages, by tiny's names for them, with the package manager `$1`.
install_packages() {
    pm=$1
    shift
    names=""
    for p in "$@"; do names="$names $(package_name "$pm" "$p")"; done
    # `$names` is split into words on purpose: one package per word.
    case "$pm" in
        apt-get) as_root apt-get update -qq && as_root apt-get install -y $names ;;
        dnf) as_root dnf install -y $names ;;
        pacman) as_root pacman -S --needed --noconfirm $names ;;
        zypper) as_root zypper --non-interactive install $names ;;
        apk) as_root apk add $names ;;
        xbps-install) as_root xbps-install -Sy $names ;;
        emerge) as_root emerge --ask=n $names ;;
        eopkg) as_root eopkg install -y $names ;;
        pkg)
            # Termux's programs are built for the newest of each other, and one
            # added to older ones does not start. So all of it is made new first,
            # with your settings kept. Neither is given anything to read, which
            # would be the rest of this script when it is piped.
            if [ "$SYSTEM" = Android ]; then
                DPKG_FORCE=confold pkg upgrade -y </dev/null \
                    && pkg install -y $names </dev/null
                return
            fi
            as_root pkg install -y $names ;;
        pkg_add) as_root pkg_add -I $names ;;
        pkgin) as_root pkgin -y install $names ;;
        pkgman) pkgman install -y $names ;;
        # Homebrew refuses to run as root, and does not need to.
        brew) brew install $names ;;
        *) return 1 ;;
    esac
}

# --- what tiny reaches for while it runs ----------------------------------------
#
# tiny runs on its own. Three programs make parts of it work, and those that
# are missing are offered together, in one question:
#
#   git        the git window
#   ffprobe    the size and length of a video or a song (part of ffmpeg)
#   xdg-open   handing a picture or a PDF to the desktop (but on a Mac)
#
# A no, or no way to install them, leaves tiny working without them. Not asked
# again when tiny is updating itself: that was answered when it was installed.
offer_extras() {
    [ -z "${TINY_UPDATE:-}" ] || return 0
    nl='
'
    missing=""
    why=""
    if [ "$SYSTEM" = Darwin ]; then
        # The git a fresh Mac has is a stand-in that asks for Apple's command
        # line tools, so their presence is the question to ask.
        if ! xcode-select -p >/dev/null 2>&1 && ! [ -x /opt/homebrew/bin/git ] \
            && ! [ -x /usr/local/bin/git ]; then
            say ""
            say "The git window needs git, which comes with Apple's command line"
            say "tools. Install them now?"
            if ask; then
                xcode-select --install >/dev/null 2>&1 || true
                say "finish in the window that opened; tiny works meanwhile"
            fi
        fi
    else
        if ! have git; then
            missing="$missing git"
            why="$why${nl}  git        the git window"
        fi
        if [ -n "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ] && ! have xdg-open; then
            missing="$missing xdg-utils"
            why="$why${nl}  xdg-utils  opening pictures and PDFs"
        fi
    fi
    # Not for a phone, where it brings a compiler and Python along, and fills
    # 800 MB with them.
    if ! have ffprobe && [ "$SYSTEM" != Android ]; then
        missing="$missing ffmpeg"
        why="$why${nl}  ffmpeg     the size and length of videos and songs"
    fi
    [ -n "$missing" ] || return 0

    say ""
    say "tiny can also use these, which are not installed:$why"
    pm=$(package_manager)
    if [ -z "$pm" ]; then
        say "install them to turn those on; tiny works without them"
        return 0
    fi
    say "Install them with $pm?"
    if ! ask; then
        say "skipped; tiny works without them"
        return 0
    fi
    # `$missing` is split into words on purpose: one package per word.
    install_packages "$pm" $missing \
        || say "not all of them installed; tiny works without them"
}

# What to say once there is a binary, from either route to one.
finish() {
    end_bar
    offer_extras
    say ""
    say "installed $BIN/tiny"
    # tiny updating itself already knows where it is and how to start; it
    # says so itself, straight after this.
    [ -z "${TINY_UPDATE:-}" ] || return 0
    # It is offered for text files, never made the program for them: that
    # is the person's to choose, once, and here is how.
    if [ -n "$MENU" ]; then
        if [ "$SYSTEM" = Darwin ]; then
            say "tiny is in Launchpad. To open text files with it, Get Info on one,"
            say "choose tiny under Open with, then Change All."
        elif [ "$SYSTEM" = Haiku ]; then
            say "tiny is in the Deskbar's menu, under Applications."
        else
            say "tiny is in your applications menu. To open text files with it:"
            say "  xdg-mime default tiny.desktop text/plain text/markdown"
        fi
    fi
    case ":$PATH:" in
        *":$BIN:"*)
            say "run it with:      tiny ~/notes"
            say "remove it with:   tiny --uninstall"
            ;;
        *)
            say "$BIN is not on your PATH. Add it:"
            say ""
            # A container or a job that runs at night has none.
            shell=${SHELL:-}
            case "${shell##*/}" in
                fish) say "  fish_add_path $BIN" ;;
                zsh)  say "  echo 'export PATH=\"$BIN:\$PATH\"' >> ~/.zshrc" ;;
                bash) say "  echo 'export PATH=\"$BIN:\$PATH\"' >> ~/.bashrc" ;;
                csh|tcsh) say "  echo 'set path = ($BIN \$path)' >> ~/.cshrc" ;;
                # sh and ksh, which is what the BSDs give a new user.
                *)    say "  echo 'export PATH=\"$BIN:\$PATH\"' >> ~/.profile" ;;
            esac
            say ""
            say "then run:  tiny ~/notes"
            say ""
            say "to remove tiny later:  tiny --uninstall"
            ;;
    esac
}

# --- a ready-made binary -----------------------------------------------------
#
# Building needs Rust, and on a Mac the Xcode command line tools as well (a
# large download to try a small program), so this takes the binary the release
# workflow built, and only builds when there is none to take.

# What the README calls each machine.
machine_name() {
    case "$1" in
        x86_64-unknown-linux-gnu) echo "Linux (x86_64)" ;;
        aarch64-unknown-linux-gnu) echo "Linux (arm64)" ;;
        x86_64-unknown-linux-musl) echo "any Linux (x86_64)" ;;
        aarch64-unknown-linux-musl) echo "any Linux (arm64)" ;;
        arm-unknown-linux-musleabihf) echo "any Linux (32-bit ARM)" ;;
        armv5te-unknown-linux-musleabi) echo "any Linux (older 32-bit ARM)" ;;
        i686-unknown-linux-musl) echo "any Linux (32-bit Intel)" ;;
        i586-unknown-linux-musl) echo "any Linux (older than the Pentium 4)" ;;
        riscv64gc-unknown-linux-musl) echo "any Linux (RISC-V)" ;;
        loongarch64-unknown-linux-musl) echo "any Linux (LoongArch)" ;;
        powerpc64le-unknown-linux-musl) echo "any Linux (POWER)" ;;
        powerpc64-unknown-linux-musl) echo "any Linux (POWER, big-endian)" ;;
        powerpc-unknown-linux-musl) echo "any Linux (32-bit PowerPC)" ;;
        s390x-unknown-linux-gnu) echo "any Linux (IBM Z)" ;;
        sparc64-unknown-linux-gnu) echo "Linux (SPARC)" ;;
        mips64el-unknown-linux-gnuabi64) echo "Linux (64-bit MIPS)" ;;
        mips-unknown-linux-musl) echo "any Linux (MIPS, big-endian)" ;;
        mipsel-unknown-linux-musl) echo "any Linux (MIPS)" ;;
        aarch64-linux-android) echo "Android (arm64)" ;;
        armv7-linux-androideabi) echo "Android (32-bit ARM)" ;;
        x86_64-linux-android) echo "Android (x86_64)" ;;
        i686-linux-android) echo "Android (32-bit Intel)" ;;
        x86_64-apple-darwin) echo "macOS (Intel)" ;;
        aarch64-apple-darwin) echo "macOS (Apple silicon)" ;;
        x86_64-unknown-freebsd) echo "FreeBSD (x86_64)" ;;
        aarch64-unknown-freebsd) echo "FreeBSD (arm64)" ;;
        x86_64-unknown-openbsd) echo "OpenBSD (x86_64)" ;;
        aarch64-unknown-openbsd) echo "OpenBSD (arm64)" ;;
        x86_64-unknown-netbsd) echo "NetBSD (x86_64)" ;;
        aarch64-unknown-netbsd) echo "NetBSD (arm64)" ;;
        x86_64-unknown-dragonfly) echo "DragonFly BSD" ;;
        x86_64-unknown-illumos) echo "illumos" ;;
        x86_64-pc-solaris) echo "Solaris" ;;
        x86_64-unknown-haiku) echo "Haiku" ;;
        x86_64-unknown-hurd-gnu) echo "GNU/Hurd (x86_64)" ;;
        i686-unknown-hurd-gnu) echo "GNU/Hurd (32-bit)" ;;
        *) echo "$1" ;;
    esac
}

# Fetch `$1` into the file `$2`, which the server said is `$3` bytes, the bar
# going from `$4` to `$5` percent as it arrives.
#
# The fetcher's own meter would be a second bar, so it works quietly and a
# watcher in the background measures the file as it grows. It stops when told, and on
# its own should the installer be gone without telling it: a shell runs a
# background job deaf to Ctrl+C, and it would go on drawing over the prompt.
fetch_file() {
    progress "$4" "downloading tiny"
    if [ -n "$BAR" ] && [ "$3" -gt 0 ]; then
        (
            trap - EXIT TERM
            while kill -0 "$$" 2>/dev/null; do
                got=$({ size_of "$2"; } 2>/dev/null) || got=0
                progress $(( $4 + ${got:-0} * ($5 - $4) / $3 )) "downloading tiny"
                sleep 0.1 2>/dev/null || sleep 1
            done
        ) &
        WATCHER=$!
    fi
    status=0
    download "$1" > "$2" 2>/dev/null || status=$?
    if [ -n "$WATCHER" ]; then
        kill "$WATCHER" 2>/dev/null || true
        wait "$WATCHER" 2>/dev/null || true
        WATCHER=""
    fi
    [ "$status" -eq 0 ] || return 1
    progress "$5" "downloading tiny"
}

# Whether this Linux has GNU's C library, by the program that loads it.
has_glibc() {
    for loader in /lib64/ld-linux* /lib/ld-linux* /lib/*/ld-linux*; do
        [ ! -e "$loader" ] || return 0
    done
    return 1
}

# Whether this machine keeps the low end of a number first. Two kinds of MIPS
# differ in nothing else and go by the same name, but every program says it.
little_endian() {
    [ "$(dd if=/bin/sh bs=1 skip=5 count=1 2>/dev/null)" = "$(printf '\001')" ]
}

# The releases' names for this machine, the best first, and nothing for one there
# is no build for. Linux has two on the two usual kinds of machine: one for the C
# library nearly every distribution has, and one that needs no library at all,
# for the rest, like Alpine, and for one too old for the first.
targets() {
    arch=$(uname -m)
    case "$arch" in
        arm64) arch=aarch64 ;;
        # NetBSD's name for every ARM there is, which it says more about here.
        evbarm) arch=$(uname -p) ;;
        amd64) arch=x86_64 ;;
        # The Hurd says what kind of PC it is after that.
        i?86|i?86-*) arch=i686 ;;
        # And Sun called every PC this, and has another program say how many bits.
        i86pc) [ "$(isainfo -k 2>/dev/null)" != amd64 ] || arch=x86_64 ;;
        ppc64le) arch=powerpc64le ;;
        ppc64) arch=powerpc64 ;;
        ppc) arch=powerpc ;;
        mips|mips64) ! little_endian || arch=${arch}el ;;
    esac
    case "$SYSTEM:$arch" in
        Darwin:aarch64|Darwin:x86_64) echo "$arch-apple-darwin" ;;
        Linux:aarch64|Linux:x86_64)
            ! has_glibc || echo "$arch-unknown-linux-gnu"
            echo "$arch-unknown-linux-musl" ;;
        Linux:armv[5678]*)
            # The first is compiled for a floating point unit, which the older
            # ones have none of, and some newer ones in routers neither.
            ! grep -qw vfp /proc/cpuinfo 2>/dev/null || echo arm-unknown-linux-musleabihf
            echo armv5te-unknown-linux-musleabi ;;
        Linux:i686)
            # The first is compiled for what the Pentium 4 brought.
            ! grep -qw sse2 /proc/cpuinfo 2>/dev/null || echo i686-unknown-linux-musl
            echo i586-unknown-linux-musl ;;
        Linux:riscv64) echo riscv64gc-unknown-linux-musl ;;
        Linux:loongarch64|Linux:powerpc64le|Linux:powerpc64|Linux:powerpc) echo "$arch-unknown-linux-musl" ;;
        Linux:s390x|Linux:sparc64) echo "$arch-unknown-linux-gnu" ;;
        # The 64-bit ones run what is for the others, where it is all they have.
        Linux:mips|Linux:mips64) echo mips-unknown-linux-musl ;;
        Linux:mipsel) echo mipsel-unknown-linux-musl ;;
        Linux:mips64el)
            echo mips64el-unknown-linux-gnuabi64
            echo mipsel-unknown-linux-musl ;;
        # A release from before there was one for Android has those that need no
        # library, which run there as well.
        Android:aarch64|Android:x86_64|Android:i686)
            echo "$arch-linux-android"
            echo "$arch-unknown-linux-musl" ;;
        Android:armv[78]*)
            echo armv7-linux-androideabi
            echo arm-unknown-linux-musleabihf ;;
        # MidnightBSD is a FreeBSD that went its own way, and runs what is for it.
        FreeBSD:aarch64|FreeBSD:x86_64|MidnightBSD:x86_64) echo "$arch-unknown-freebsd" ;;
        OpenBSD:aarch64|OpenBSD:x86_64) echo "$arch-unknown-openbsd" ;;
        NetBSD:aarch64|NetBSD:x86_64) echo "$arch-unknown-netbsd" ;;
        Haiku:x86_64) echo x86_64-unknown-haiku ;;
        GNU:x86_64|GNU:i686) echo "$arch-unknown-hurd-gnu" ;;
        # illumos, which Solaris became when it was open, has the same name. There
        # the version is called something else, and here it is a number.
        SunOS:x86_64)
            case "$(uname -v)" in
                11.*) echo x86_64-pc-solaris ;;
                *) echo x86_64-unknown-illumos ;;
            esac ;;
        DragonFly:x86_64) echo x86_64-unknown-dragonfly ;;
    esac
}

# Take one part of the release out of what was downloaded, into the folder that is
# in. `tar -C` would do, if Solaris' did not take it to be for packing only, and
# unpack wherever it is.
unpack() { (cd "$1" && tar -xzf tiny.tar.gz "$2") 2>/dev/null; }

# The SHA-256 of the file `$1`, from the first of these programs that is here and
# can tell, and nothing where none can. Each writes it in a way of its own, but
# with nothing else beside it that is 64 letters long.
sha256_of() {
    for program in sha256sum 'shasum -a 256' 'sha256 -q' 'digest -a sha256' \
        'cksum -a sha256' 'openssl dgst -sha256'; do
        have "${program%% *}" || continue
        # Split into words on purpose: the program, and what it is told.
        sum=$($program < "$1" 2>/dev/null | awk '{
            for (i = 1; i <= NF; i++) if (length($i) == 64) { print tolower($i); exit } }')
        if [ -n "$sum" ]; then
            echo "$sum"
            return 0
        fi
    done
}

# Stop unless the archive in the folder `$1` is the file `$2` of the release at
# `$3`, going by the list every release has of its files and their SHA-256.
#
# Anything else that goes wrong with a download is a reason to try another
# build, or the source. This is not. The file came whole and is something else,
# and whoever is installing it should know. Only where no program can tell is it
# used unchecked, and that is nothing that somebody who swaps a file can bring
# about.
check_download() {
    sum=$(sha256_of "$1/tiny.tar.gz")
    if [ -z "$sum" ]; then
        say "not checked, as nothing here can work out its SHA-256"
        return 0
    fi
    released=$(download "$3/SHA256SUMS" 2>/dev/null \
        | awk -v file="$2" '$2 == file || $2 == "*" file { print $1; exit }')
    if [ "$sum" = "$released" ]; then
        say "checked it against the release's SHA256SUMS"
        return 0
    fi
    rm -rf "$1"
    [ -n "$released" ] || die "could not check the download, so it was not installed.
Its SHA-256 should be in this, which could not be fetched or does not have it:
  $3/SHA256SUMS
Run this again in a while."
    say "  its SHA-256 is  $sum"
    say "  and should be   $released"
    die "the download is not the file that was released, so it was not installed.
Run this again, and if it says the same, please report it:
  https://github.com/$slug/issues"
}

# The first of this machine's builds that there is and that runs here.
prebuilt() {
    for target in $(targets); do
        ! install_build "$target" || return 0
    done
    # NetBSD 9's own ftp fetches this script and gives up on the release, as GitHub's
    # answer has a line longer than it reads. And a curl there trusts nobody.
    case "$SYSTEM:$(uname -r):${TINY_FROM_SOURCE:-}" in
        NetBSD:9.*:)
            die "NetBSD 9 cannot fetch from GitHub as it is. As root:
  pkgin install curl mozilla-rootcerts-openssl
and then, before running this again:
  export SSL_CERT_DIR=/etc/openssl/certs" ;;
    esac
    return 1
}

# The release's binary for `$1`, put in place with its manual page and its
# place in the menu.
#
# A Linux binary is linked against the C library of the system that built it,
# and will not start on an older one, or on a different one, like Alpine's musl.
# OpenBSD changes its own with every release, so a binary is for the one it was
# built on. So it is asked its version before it replaces anything, and a
# binary that cannot answer is a reason to try another, or to build instead.
#
# Not when asked to build, and not for a branch: a branch today is not what any
# release was. A version tag names its release exactly, and `main` means the
# newest one.
install_build() {
    target=$1
    [ -z "${TINY_FROM_SOURCE:-}" ] || return 1
    case "$REF" in
        main) release=latest/download ;;
        v[0-9]*) release="download/$REF" ;;
        *) return 1 ;;
    esac
    [ -n "$FETCHER" ] || return 1
    slug=$(github_slug)
    [ -n "$slug" ] || return 1
    file="tiny-$target.tar.gz"
    url="https://github.com/$slug/releases/$release/$file"
    dir="$(temp_dir)" || return 1
    progress 0 "finding the release"
    # Asked for first, without the file: how big it is, for the bar, and which
    # version `latest` is, which GitHub says on the way to it. Only curl asks
    # that much. Without it the bar waits, and the version is said at the end.
    head=""
    if [ "$FETCHER" = curl ]; then
        head=$(curl -fsSLI "$url" 2>/dev/null | tr -d '\r') || head=""
    fi
    size=$(printf '%s\n' "$head" \
        | awk 'tolower($1) == "content-length:" { n = $2 } END { print n + 0 }')
    tag=$(printf '%s\n' "$head" | awk 'tolower($1) == "location:" \
        && match($2, /\/releases\/download\/[^\/]+\//) {
            print substr($2, RSTART + 19, RLENGTH - 20); exit }')
    case "$REF" in v[0-9]*) tag=$REF ;; esac
    if [ -n "$tag" ]; then
        # By its name from here on, and not as the latest, which another can
        # become before the list of its files is fetched.
        release="download/$tag"
        say "downloading tiny ${tag#v} for $(machine_name "$target")"
    else
        say "downloading tiny for $(machine_name "$target")"
    fi
    from="https://github.com/$slug/releases/$release"
    say "  from $from"
    if ! fetch_file "$from/$file" "$dir/tiny.tar.gz" "$size" 0 80; then
        say "none published for it"
        drop_bar
        rm -rf "$dir"
        return 1
    fi
    say "  $file, $(bytes "$(size_of "$dir/tiny.tar.gz")")"
    progress 81 "checking the download"
    check_download "$dir" "$file" "$from"
    progress 82 "unpacking"
    if ! unpack "$dir" tiny; then
        say "could not unpack it"
        drop_bar
        rm -rf "$dir"
        return 1
    fi
    say "unpacked $file"
    progress 85 "checking that it runs"
    if ! runs=$("$dir/tiny" --version 2>/dev/null); then
        say "it does not run on this system"
        drop_bar
        rm -rf "$dir"
        return 1
    fi
    say "checked that it runs here: $runs"
    progress 88 "putting tiny in place"
    if ! put_in_place "$dir/tiny"; then
        rm -rf "$dir"
        die "could not put tiny in $BIN"
    fi
    say "installed $BIN/tiny ($(bytes "$(size_of "$BIN/tiny")"))"
    # Releases before 0.6.0 carry no manual page, and before 0.6.9 no menu
    # entry or icon.
    progress 92 "the manual page"
    if unpack "$dir" tiny.1; then
        put_man "$dir/tiny.1"
    fi
    if unpack "$dir" desktop || [ "$SYSTEM" = Haiku ]; then
        put_desktop "$dir/desktop" 95
    fi
    rm -rf "$dir"
    progress 100 "done"
    end_bar
}

# `owner/name` on GitHub of what is being installed, or nothing if it is kept
# somewhere else.
github_slug() {
    slug=${REPO#https://github.com/}
    slug=${slug%.git}
    case "$slug" in
        *://*|*/*/*) ;;
        */*) echo "$slug" ;;
    esac
}

# Running from inside a checkout means "build this", so a checkout never
# downloads.
if ! { [ -f "./Cargo.toml" ] && grep -q 'name = "tiny"' ./Cargo.toml 2>/dev/null; } \
    && prebuilt; then
    finish
    exit 0
fi
say "building tiny from source"

# --- a compiler -------------------------------------------------------------
#
# Rust compiles tiny, but it links with the system's C toolchain, which on a
# Mac is Apple's command line tools. macOS answers to `cc` either way: without
# the tools it is a stub, and the build fails at the very end, after every
# crate has compiled, with "invalid active developer path". So ask before
# building, and install them the way macOS itself offers to.
if [ "$SYSTEM" = Darwin ] \
    && ! { dev=$(xcode-select -p 2>/dev/null) && [ -d "$dev" ]; }; then
    say "Building tiny needs Apple's command line tools: the compiler and linker"
    say "macOS installs on request. They are a free download from Apple and"
    say "install in a window of their own. Install them now?"
    ask || die "the command line tools are needed to build: xcode-select --install"
    xcode-select --install >/dev/null 2>&1 || true
    die "finish installing the command line tools in the window that opened, then run this again"
fi

# Linux links with its C compiler too, and tiny compiles a little C of its
# own: Lua, for plugins. A minimal system often has none, and the build would
# fail at the first crate that needs it.
if [ "$SYSTEM" != Darwin ] && ! { have cc || have gcc || have clang; }; then
    say "Building tiny needs a C compiler, and this system has none."
    # OpenBSD and NetBSD bring theirs, in a part of the system that can be
    # left out when it is installed. It is no package.
    case "$SYSTEM" in
        OpenBSD|NetBSD) die "add the system's comp set, then run this again" ;;
    esac
    pm=$(package_manager)
    [ -n "$pm" ] || die "install gcc (or clang) with your package manager, then run this again"
    say "Install one with $pm now?"
    ask || die "a C compiler is needed to build tiny: install gcc, then run this again"
    install_packages "$pm" cc || die "could not install a C compiler"
fi

# --- rust -------------------------------------------------------------------

if ! have cargo; then
    if [ -x "$HOME/.cargo/bin/cargo" ]; then
        PATH="$HOME/.cargo/bin:$PATH"
    elif [ "$SYSTEM" != Linux ] && [ "$SYSTEM" != Darwin ]; then
        # rustup does not know every one of these systems, and their own
        # packages have a Rust patched to work there.
        say "tiny is written in Rust, and cargo is not installed."
        pm=$(package_manager)
        [ -n "$pm" ] || die "install the rust package, then run this again"
        say "Install the rust package with $pm now?"
        ask || die "cargo is required: install the rust package, then run this again"
        install_packages "$pm" rust || die "could not install Rust"
    else
        say "tiny is written in Rust, and cargo is not installed."
        say "Install the Rust toolchain now? It goes in ~/.rustup and ~/.cargo,"
        # Single quotes inside: backquotes in a double-quoted string are a
        # command substitution, so this line used to *run* the uninstaller.
        say "and 'rustup self uninstall' removes it again."
        ask || die "cargo is required: see https://rustup.rs"
        [ -n "$FETCHER" ] || die "curl is required to fetch rustup"
        progress 0 "installing Rust"
        say "installing Rust with rustup"
        # Into the readout, a line a step. Not writing to a terminal, rustup
        # draws no bars of its own, and the readout's is the only one.
        { download https://sh.rustup.rs \
            | sh -s -- -y --profile minimal --default-toolchain stable; } 2>&1 | lines
        PATH="$HOME/.cargo/bin:$PATH"
    fi
fi
have cargo || die "cargo still not on PATH"

# --- source -----------------------------------------------------------------

if [ -f "./Cargo.toml" ] && grep -q 'name = "tiny"' ./Cargo.toml 2>/dev/null; then
    SRC="$(pwd)"
    say "building from $SRC"
else
    SRC="$(temp_dir)" || die "could not make a temporary directory"
    SRC_IS_TEMP=1
    progress 1 "fetching the source"
    say "fetching the source: $REPO ($REF)"
    if have git; then
        git clone --depth 1 --branch "$REF" "$REPO" "$SRC" >/dev/null 2>&1 \
            || die "could not clone $REPO"
        commit=$(git -C "$SRC" log -1 --oneline --no-decorate 2>/dev/null) || commit=""
        [ -z "$commit" ] || say "  at $commit"
    else
        # The same files as an archive, which GitHub makes of any branch or
        # tag: all in one folder, whose name is left off.
        slug=$(github_slug)
        [ -n "$slug" ] && [ -n "$FETCHER" ] || die "git is required to fetch the source"
        download "https://github.com/$slug/archive/$REF.tar.gz" > "$SRC/source.tar.gz" 2>/dev/null \
            && (cd "$SRC" && tar -xzf source.tar.gz && rm source.tar.gz && mv ./*/* .) 2>/dev/null \
            && [ -f "$SRC/Cargo.toml" ] || die "could not fetch $REPO"
    fi
fi

# --- build ------------------------------------------------------------------

mkdir -p "$BIN"

# Cargo's running commentary, into the readout a line at a time, with the bar
# under it filling crate by crate.
#
# With no total (an old cargo, or a `cargo tree` that failed) the bar cannot
# say how far along it is, so it stays put and says what is being compiled,
# rather than invent a denominator.
#
# What cargo says about where it was told to install goes unshown: that is a
# folder of the installer's own, thrown away after, and the line telling you to
# add it to your PATH is advice nobody should take. The readout says where tiny
# went instead.
#
# This was an awk script, and the bar arrived in one burst at the end of the
# build. The output was already flushed every frame, so it was not awk's
# writing that was buffered; it was awk's *reading*. mawk, which is `awk` on
# Debian and Ubuntu, fills a several-kilobyte input buffer before it runs a
# single rule, so nothing reached the screen until cargo had printed enough to
# fill it, which for a build is somewhere near the end. A `while read` loop has
# no such buffer: the shell takes one line at a time, which is what a progress
# bar needs and is cheap at the few hundred lines cargo prints.
watch_build() {
    n=0
    failed=""
    # `|| [ -n "$line" ]` catches a last line with no newline on the end,
    # which `read` reports as failure even though it read something.
    while IFS= read -r line || [ -n "$line" ]; do
        # Cargo indents its verbs by a variable amount to line them up.
        rest=${line#"${line%%[! ]*}"}
        case "$rest" in
            # The sentinel is bookkeeping, not something to show anyone.
            tiny-install-failed*) failed=1; line=''; continue ;;
            Installing\ /*|Installed\ package*|"warning: be sure to add"*) line=''; continue ;;
        esac
        say "$line"
        case "$rest" in
            Updating\ *) progress "$BAR_AT" "updating the crate index" ;;
            Downloading\ *|Downloaded\ *) progress "$BAR_AT" "fetching crates" ;;
            Compiling\ *)
                n=$(( n + 1 ))
                name=${rest#Compiling }
                name=${name%% *}
                # tiny's own line comes partway through, when its build
                # script starts, so it says nothing of how far along the
                # build is. The end is near once every crate but the last
                # few has started: what is left is mostly tiny itself,
                # compiled last and linked whole, which takes a while and
                # writes nothing.
                if [ "$TOTAL" -le 0 ]; then
                    progress 4 "compiling $name"
                elif [ "$n" -ge $(( TOTAL - 2 )) ]; then
                    progress 93 "compiling tiny"
                else
                    progress $(( 4 + n * 89 / TOTAL )) "compiling $name"
                fi
                ;;
            # The end of the build, and the only honest marker of it.
            # `cargo install` prints `Installing tiny v0.3.1` when it
            # *starts* as well as `Installing <path>` when it finishes, so
            # matching on that drew a full bar before the first crate had
            # compiled.
            Finished\ *) progress 95 "installing" ;;
        esac
        line=''
    done
    [ -z "$failed" ]
}

# How many crates the bar is counting against.
#
# `cargo tree` lists the packages actually reachable at build time (normal and
# build dependencies, no dev-dependencies) and cargo prints one `Compiling`
# line for each. Asking cargo rather than writing a number down means the bar
# stays right when the dependency list changes, and an old cargo that does not
# know the command just leaves this empty, which leaves the bar to say what it
# is compiling.
progress 3 "reading the dependency list"
say "building tiny (this takes a minute the first time)"
TOTAL=$(cargo tree --manifest-path "$SRC/Cargo.toml" \
            -e normal,build --prefix none --no-dedupe 2>/dev/null \
        | awk 'NF' | sort -u | wc -l | tr -d ' ')
case "$TOTAL" in ''|*[!0-9]*|0) TOTAL=0 ;; esac
[ "$TOTAL" -eq 0 ] || say "$TOTAL crates to build"

# Cargo says what it is doing on stderr, a line per crate.
#
# The sentinel is how a POSIX shell gets the exit status of the first command
# in a pipeline: `$?` is the last one's, and there is no `PIPESTATUS` here.
#
# Cargo installs into `<root>/bin` and keeps its own records in `<root>`, so it
# is given a root of its own, thrown away afterwards, and the binary is moved to
# where it was asked for. Handing it the prefix's parent instead only put the
# binary in the prefix when the prefix happened to be called `bin`.
#
# `--locked` builds the versions of every crate that tiny was tested with,
# rather than whichever are newest today.
#
# A BSD gives a program less memory than it may ask for, and NetBSD's quarter of
# a gigabyte is not enough to compile tiny in, so it is asked for, first.
build() {
    { ulimit -d "$(ulimit -H -d)"; } 2>/dev/null || true
    { cargo install --locked --path "$SRC" --bin tiny --root "$ROOT" 2>&1 \
        || echo "tiny-install-failed"; } | watch_build
}

ROOT="$(temp_dir)" || die "could not make a temporary directory"
# All cargo said is on the screen already, the error with it.
build || die "build failed: the output above says why"

[ -x "$ROOT/bin/tiny" ] || die "the build finished without leaving a binary"
progress 96 "putting tiny in place"
put_in_place "$ROOT/bin/tiny" || die "could not put tiny in $BIN"
say "installed $BIN/tiny ($(bytes "$(size_of "$BIN/tiny")"))"
progress 97 "the manual page"
put_man "$SRC/docs/tiny.1"
put_desktop "$SRC/packaging/desktop" 98
progress 100 "done"
end_bar
finish
