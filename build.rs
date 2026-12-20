//! What has to be there for the linker besides tiny itself: an icon on Windows,
//! and Lua on the few systems that the crate compiling it has not heard of.
//!
//! # The icon
//!
//! tiny.exe carries it, so Explorer, the Start menu and "Open with" show tiny's
//! own rather than a blank program's.
//!
//! A Windows program keeps its icon as a resource, and Microsoft's linker
//! takes resources as a `.res` file. That is usually a resource compiler's
//! job, which is one more tool to have installed; the format is simple
//! enough to write here instead, from the `.ico` that
//! `packaging/desktop/icon.py` draws. Only for Microsoft's linker, which the
//! releases are built with: anything else builds as it always did.
//!
//! # Lua
//!
//! `mlua` compiles it wherever it knows how, which is a list of systems, and
//! says no to the rest, though all it wants of any of them is what every Unix
//! has. So for those it is told to leave that to somebody else, see Cargo.toml,
//! and here it is done the way it is for Linux.

use std::env;
use std::fs;
use std::path::PathBuf;

const ICO: &str = "packaging/desktop/tiny.ico";

/// What a `.res` file calls an icon's picture, and the directory of them.
const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={ICO}");
    let system = env::var("CARGO_CFG_TARGET_OS").expect("cargo says what it builds for");
    let msvc = env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|e| e == "msvc");
    match system.as_str() {
        "windows" if msvc => icon(),
        "cygwin" | "haiku" | "hurd" | "redox" => lua(),
        _ => {}
    }
}

/// Compile Lua as if for Linux, with the compiler for the system it is for.
fn lua() {
    let target = env::var("TARGET").expect("cargo sets TARGET");
    let machine = target.split('-').next().unwrap_or(&target);
    let linux = format!("{machine}-unknown-linux-gnu");
    // What has been said about the compiler for the one goes for the other.
    let said = |what: &str| {
        let name = format!("{what}_{}", target.replace('-', "_"));
        println!("cargo:rerun-if-env-changed={name}");
        env::var(name).ok()
    };
    let say = |what: &str, value: &str| {
        // SAFETY: there is nobody else here to read it meanwhile.
        unsafe { env::set_var(format!("{what}_{}", linux.replace('-', "_")), value) };
    };
    for tool in ["CC", "AR"] {
        if let Some(value) = said(tool) {
            say(tool, &value);
        }
    }
    // But not the flags that go with Linux, which are its own idea. These are
    // all there is to it.
    let flags = said("CFLAGS").unwrap_or_default();
    say("CFLAGS", &format!("-Os -fPIC {flags}"));
    // SAFETY: as above.
    unsafe { env::set_var("CRATE_CC_NO_DEFAULTS", "1") };
    let made = lua_src::Build::new()
        .host(&linux)
        .target(&linux)
        .build(lua_src::Lua54);
    // Given to the linker by name, and so behind everything that calls it. The
    // oldest kind of linker looks a library through once, for what it has been
    // asked for by then.
    for library in made.libs() {
        let file = made.lib_dir().join(format!("lib{library}.a"));
        println!("cargo:rustc-link-arg-bins={}", file.display());
    }
    println!("cargo:rustc-link-arg-bins=-lm");
}

/// Give tiny.exe its icon.
fn icon() {
    let ico = fs::read(ICO).unwrap_or_else(|e| panic!("cannot read {ICO}: {e}"));
    let res = resources(&ico).unwrap_or_else(|| panic!("{ICO} is not an icon file"));
    let out = PathBuf::from(env::var("OUT_DIR").expect("cargo sets OUT_DIR")).join("tiny.res");
    fs::write(&out, res).unwrap_or_else(|e| panic!("cannot write {}: {e}", out.display()));
    // The linker takes a `.res` among its inputs as it would an object.
    println!("cargo:rustc-link-arg-bins={}", out.display());
}

/// One resource as a `.res` file holds it: a header giving its type and its
/// number, then its bytes, padded out to a multiple of four.
fn resource(out: &mut Vec<u8>, kind: u16, id: u16, flags: u16, data: &[u8]) {
    let size = u32::try_from(data.len()).expect("an icon is smaller than 4 GB");
    out.extend_from_slice(&size.to_le_bytes());
    // The header's own length: these fields, with the type and the name
    // given as numbers rather than spelled out.
    out.extend_from_slice(&32u32.to_le_bytes());
    for number in [kind, id] {
        out.extend_from_slice(&0xFFFFu16.to_le_bytes());
        out.extend_from_slice(&number.to_le_bytes());
    }
    // The data's version, the memory flags, the language (neutral), the
    // version and the characteristics, all as a resource compiler writes
    // them.
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(data);
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
}

/// The `.res` for an `.ico`: an empty resource first, which is how a `.res`
/// says it is the 32-bit kind, then each picture as an icon of its own, then
/// the group of them that Explorer takes for the program's icon.
fn resources(ico: &[u8]) -> Option<Vec<u8>> {
    let u16_at = |at: usize| Some(u16::from_le_bytes(ico.get(at..at + 2)?.try_into().ok()?));
    let u32_at = |at: usize| Some(u32::from_le_bytes(ico.get(at..at + 4)?.try_into().ok()?));
    if u16_at(0)? != 0 || u16_at(2)? != 1 {
        return None;
    }
    let count = u16_at(4)?;
    let mut out = Vec::new();
    resource(&mut out, 0, 0, 0, &[]);
    let mut group = Vec::new();
    for word in [0, 1, count] {
        group.extend_from_slice(&u16::to_le_bytes(word));
    }
    for i in 0..count {
        let entry = 6 + 16 * usize::from(i);
        let size = usize::try_from(u32_at(entry + 8)?).ok()?;
        let at = usize::try_from(u32_at(entry + 12)?).ok()?;
        let picture = ico.get(at..at.checked_add(size)?)?;
        let id = i + 1;
        resource(&mut out, RT_ICON, id, 0x1010, picture);
        // The group's entry is the icon file's, with where the picture was
        // in the file swapped for the number of the resource it is now.
        group.extend_from_slice(ico.get(entry..entry + 12)?);
        group.extend_from_slice(&id.to_le_bytes());
    }
    resource(&mut out, RT_GROUP_ICON, 1, 0x1030, &group);
    Some(out)
}
