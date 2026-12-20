#!/usr/bin/env python3
"""Take a flag that an older Android warns about out of a program.

    quiet.py <program>...

The linker marks a program that can be loaded at any address. Every program for
Android is one, and nothing there reads the mark, but until some years ago
Android did not know it either: it started the program all the same, and printed
two lines about it first, every time. The release workflow runs this on each
build for Android.
"""

import struct
import sys

# The header that says where the table of a program's settings is, the setting
# in it that holds flags, and the flag.
DYNAMIC = 2
FLAGS_1 = 0x6FFFFFFB
PIE = 0x08000000


def quiet(path):
    with open(path, "rb") as file:
        program = bytearray(file.read())
    if program[:4] != b"\x7fELF":
        sys.exit(f"{path} is not a program for Android")

    # A word is 64 bits or 32, and that moves everything in the headers.
    if program[4] == 2:
        word, headers, header_size, start, length = "<Q", 32, 54, 8, 32
    else:
        word, headers, header_size, start, length = "<I", 28, 42, 4, 16

    def read(kind, at):
        return struct.unpack_from(kind, program, at)[0]

    first, size = read(word, headers), read("<H", header_size)
    for header in range(first, first + size * read("<H", header_size + 2), size):
        if read("<I", header) != DYNAMIC:
            continue
        step = struct.calcsize(word)
        table = read(word, header + start)
        for entry in range(table, table + read(word, header + length), 2 * step):
            if read(word, entry) == FLAGS_1:
                flags = read(word, entry + step)
                struct.pack_into(word, program, entry + step, flags & ~PIE)

    with open(path, "wb") as file:
        file.write(program)


for name in sys.argv[1:]:
    quiet(name)
