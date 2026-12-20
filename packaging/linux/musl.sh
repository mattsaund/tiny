#!/bin/sh
# musl, the C library that goes inside tiny, for a processor that nobody has it
# ready-made for, and the one thing Rust wants beside it, an unwinder:
#
#   musl.sh <folder> <prefix of Debian's compilers> [flag for them]...
#
# <folder>/bin/cc compiles and links with it from then on. The release workflow
# runs this, in Debian, for the machines that are older than what compilers take
# for granted by now: a router has no floating point unit, and the first PowerPC
# Macs have fewer instructions than a newer one.
#
# musl's source is Debian's, and the unwinder's comes with Rust's own.
set -eu

folder=$1
gnu=$2
shift 2
flags=$*

here=$(mktemp -d)
cd "$here"
apt-get source --download-only musl
tar -xf musl_*.orig.tar.gz
cd musl-*/
./configure --prefix="$folder" --syslibdir="$folder/lib" --disable-shared \
  --enable-wrapper=gcc CROSS_COMPILE="$gnu-" CC="$gnu-gcc $flags"
make -j"$(nproc)" install > "$here/musl.txt" || { tail -50 "$here/musl.txt"; exit 1; }

# The compiler is Debian's, told that everything is here rather than where the
# library is that it was built for. musl writes down how to tell it.
specs="$folder/lib/musl-gcc.specs"
# What it writes forgets that MIPS comes in two byte orders, and that its
# compiler has to say which at every step.
sed -i -e 's/^%(cc1_cpu)/& %{EB:-meb} %{EL:-mel}/' -e 's/^-dynamic-linker/%{EB} %{EL} &/' "$specs"
printf '#!/bin/sh\nexec %s-gcc %s "$@" -specs "%s"\n' "$gnu" "$flags" "$specs" > "$folder/bin/cc"
chmod +x "$folder/bin/cc"

# The way Rust builds it for the targets it has ready-made.
source=$(rustc --print sysroot)/lib/rustlib/src/rust/src/llvm-project/libunwind
mkdir "$here/unwind"
cd "$here/unwind"
compile() {
  compiler=$1
  shift
  # shellcheck disable=SC2086 # one flag for each word of it
  "$gnu-$compiler" $flags -specs "$specs" -c -O2 -fPIC -fstrict-aliasing \
    -funwind-tables -fvisibility=hidden -D_LIBUNWIND_DISABLE_VISIBILITY_ANNOTATIONS \
    -D_LIBUNWIND_IS_NATIVE_ONLY -I"$source/include" "$@"
}
for file in Unwind-sjlj.c UnwindLevel1-gcc-ext.c UnwindLevel1.c \
  UnwindRegistersRestore.S UnwindRegistersSave.S; do
  compile gcc "$source/src/$file"
done
for file in Unwind-EHABI.cpp Unwind-seh.cpp libunwind.cpp; do
  compile g++ -std=c++17 -nostdinc++ -fno-exceptions -fno-rtti "$source/src/$file"
done
"$gnu-ar" rcs "$folder/lib/libunwind.a" ./*.o

rm -rf "$here"
