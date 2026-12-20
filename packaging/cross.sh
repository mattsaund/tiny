#!/bin/sh
# Build tiny and its tests on Linux for another system, with clang and against
# the system's own files. For the systems that GitHub has no machine for, and
# where building it in a virtual one takes too long, or does not work:
#
#   cross.sh <target> <folder with the system's files> [flag for clang]...
#
# It leaves the program as built/tiny. The tests stay where cargo has put them,
# which is where they expect tiny to be, with their names in tests.txt, and
# everything else is thrown away: what is left goes into the machine.
#
# From the environment, all of it optional: RUST_FLAGS and C_FLAGS for the two
# compilers, STD for the cargo flags that build Rust's own library along with it,
# and ONLY for a part of the names of the only tests wanted.
set -eu

target=$1
system=$2
shift 2

compiler=$(mktemp -d)/to-$target
{
  printf '#!/bin/sh\nexec clang --target=%s --sysroot="%s" -fuse-ld=lld' "$target" "$system"
  for flag in "$@"; do printf ' "%s"' "$flag"; done
  printf ' "$@"\n'
} > "$compiler"
chmod +x "$compiler"

env=$(echo "$target" | tr - _)
ENV=$(echo "$env" | tr '[:lower:]' '[:upper:]')
export "CC_$env=$compiler" "AR_$env=llvm-ar" "CFLAGS_$env=${C_FLAGS:-}"
# A function that comes out the same as another is kept once, for the size.
export "CARGO_TARGET_${ENV}_LINKER=$compiler" \
  "CARGO_TARGET_${ENV}_RUSTFLAGS=${RUST_FLAGS:-} -C link-arg=-Wl,--icf=all"
# Building Rust's own library is not something stable Rust does unless told that
# it is meant.
if [ -n "${STD:-}" ]; then export RUSTC_BOOTSTRAP=1; fi
# Optimized a little, as these machines are slow, or emulated. And neither with
# what only a debugger reads.
export CARGO_PROFILE_DEV_OPT_LEVEL=1 CARGO_PROFILE_DEV_DEBUG=false

# $STD is split into words on purpose: one flag for each.
cargo build --release --locked --target "$target" ${STD:-}
cargo test --no-run --locked --all-targets --target "$target" ${STD:-} 2>&1 | tee build.txt
grep -oE "\(target/$target/debug/[^)]*${ONLY:-}[^)]*\)" build.txt | tr -d '()' > tests.txt
[ -s tests.txt ]

mkdir built
cp "target/$target/release/tiny" built/
file built/tiny
# shellcheck disable=SC2046 # one name on each line
tar -cf keep.tar "target/$target/debug/tiny" $(cat tests.txt)
rm -rf target build.txt
tar -xf keep.tar
rm keep.tar
