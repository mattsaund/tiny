# What tiny runs on

A system is on this page once tiny has been seen running on it.

![tiny on Windows 7](windows7.png)

![tiny in Haiku's Terminal](haiku.png)

![tiny on OpenBSD's own console, no desktop](console.png)

![tiny on a phone: a note, the search, and code over the terminal](phone.png)

## Systems

| system | on |
|---|---|
| Linux | PCs from the first Pentium on, ARM from before the first Raspberry Pi on, RISC-V, POWER, IBM Z, LoongArch, SPARC, MIPS, the PowerPC Macs, routers |
| Linux in Windows (WSL 1 and 2) | with Windows' own clipboard, browser and windows |
| Windows 7, 8, 10 and 11 | PCs with 64 bits or 32, and ARM from 11 on |
| macOS | Apple silicon, Intel |
| Android 7 and newer | phones, tablets, Chromebooks |
| FreeBSD 13 and newer, NetBSD 9 and newer, OpenBSD | 64-bit PCs, ARM |
| DragonFly BSD, MidnightBSD, illumos, Solaris 11.4 | 64-bit PCs |
| Haiku | 64-bit PCs |
| GNU/Hurd | PCs with 64 bits or 32 |
| Redox | 64-bit PCs |

[How big tiny is](sizes.md) on each of them.

## Installing it

The lines in the [README](../README.md#install) find the right build by
themselves. The first of them is for everything that is not a BSD or Windows, and
where there is no `curl`, as on GNU/Hurd, `wget` does as well:

```sh
curl -fsSL https://raw.githubusercontent.com/mattsaund/tiny/main/install.sh | sh
wget -qO - https://raw.githubusercontent.com/mattsaund/tiny/main/install.sh | sh
```

NetBSD 9 cannot fetch from GitHub until it has a `curl` and knows whom to trust:

```sh
pkgin install curl mozilla-rootcerts-openssl
export SSL_CERT_DIR=/etc/openssl/certs
```

On Windows 8, 8.1, Server 2016 and a Windows 10 from before April 2018, PowerShell
has to be told how to talk to GitHub first. Once tiny is there it updates itself as
it does anywhere else.

```powershell
[Net.ServicePointManager]::SecurityProtocol = 3072
irm https://raw.githubusercontent.com/mattsaund/tiny/main/install.ps1 | iex
```

On Windows 7 it is too old to be told. Get the zip with a browser, for
[64 bits](https://github.com/mattsaund/tiny/releases/latest/download/tiny-x86_64-win7-windows-msvc.zip)
or [32](https://github.com/mattsaund/tiny/releases/latest/download/tiny-i686-win7-windows-msvc.zip),
and put `tiny.exe` wherever you like. The next one goes in its place.

Redox has not all that the installer needs. Unpack
[this](https://github.com/mattsaund/tiny/releases/latest/download/tiny-x86_64-unknown-redox.tar.gz)
with `tar xf`, and put `tiny` wherever you like.

## Checking a download

Every release has a `SHA256SUMS`, a list of its files with the SHA-256 of each. The
installers and `tiny --update` go by it, and install nothing that does not match. For
a file you have fetched yourself, get the list as well. The first of these compares
the two, and the second is for Windows and says what the file has:

```sh
sha256sum -c --ignore-missing SHA256SUMS
certutil -hashfile tiny-x86_64-win7-windows-msvc.zip SHA256
```

From 0.9.9 on GitHub locks a release as soon as it is out, so its files and its tag stay
as they are. It also signs a record of them, which its own program, `gh`, goes by:

```sh
gh release verify-asset v0.9.9 tiny-x86_64-unknown-linux-gnu.tar.gz -R mattsaund/tiny
```

## Terminals

Nothing to set up. tiny looks at the terminal it is in and uses all it has, and on
a light one code is in a light theme. Only tmux 3.3 does not let it ask, unless
`~/.tmux.conf` has `set -g allow-passthrough on` in it.

| in | it draws with |
|---|---|
| kitty, Ghostty, WezTerm, foot, Alacritty, iTerm2, Konsole, GNOME Terminal, Windows Terminal, VS Code, Termux, Haiku's Terminal | every color and character |
| tmux, GNU screen, ssh, xterm, PuTTY | the colors it says it has |
| the Linux, FreeBSD, illumos and Windows consoles | what their one font has |
| the console of Windows 7, 8 and the first years of 10 | sixteen colors, drawn through Windows, as it reads nothing a terminal does |
| the OpenBSD, NetBSD and DragonFly consoles, a VT100, anything without UTF-8 | the VT100's lines or plain ones, and `e` for `é` |
| a serial line | all of it, after asking how big it is |

Every push is tested on these systems and each kind of processor, under 28 terminal
names. Windows 7 and 8 are the exception. Their builds are tested on a newer Windows
that still has their console, and on the real ones by hand.

A terminal in a pane is there everywhere but on Windows from before October 2018,
which has none to give.
