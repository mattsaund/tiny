# What tiny runs on

A system is on this page once tiny has been seen running on it.

![tiny on OpenBSD's own console, no desktop](console.png)

![tiny on a phone: a note, the search, and code over the terminal](phone.png)

## Systems

| system | on |
|---|---|
| Linux | PCs from the first Pentium on, ARM from the first Raspberry Pi on, RISC-V, POWER, IBM Z, LoongArch, SPARC, MIPS |
| Windows 10 and 11 | PCs with 64 bits or 32, ARM |
| macOS | Apple silicon, Intel |
| Android 7 and newer | phones, tablets, Chromebooks |
| FreeBSD, OpenBSD, NetBSD | 64-bit PCs, ARM |
| DragonFly BSD, illumos | 64-bit PCs, built as it installs |

[How big tiny is](sizes.md) on each of them.

## Terminals

Nothing to set up. tiny looks at the terminal it is in and uses all it has:

| in | it draws with |
|---|---|
| kitty, Ghostty, WezTerm, foot, Alacritty, iTerm2, Konsole, GNOME Terminal, Windows Terminal, VS Code, Termux | every color and character |
| tmux, GNU screen, ssh, xterm, PuTTY | the colors it says it has |
| the Linux, FreeBSD, illumos and Windows consoles | what their one font has |
| the OpenBSD, NetBSD and DragonFly consoles, a VT100, anything without UTF-8 | the VT100's lines or plain ones, and `e` for `é` |
| a serial line | all of it, after asking how big it is |

Every push is tested on all nine systems and each kind of processor, under 28
terminal names.
