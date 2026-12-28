// SPDX-License-Identifier: Apache-2.0
//! IMX_FIRMWARE_PUB: file with the public key, 64 hexadecimal, of those whose programs this sensor runs (`imxcraft-update keys`).
use std::{env, fs, path::PathBuf};
fn main() {
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    // another name here: the linker would take a memory.x of the folder it is started in before this one
    fs::copy("flash.x", out.join("memory.x")).unwrap();
    println!("cargo:rustc-link-arg-bins=-L{}", out.display());
    for a in ["--nmagic", "-Tlink.x", "-Tlink-rp.x"] { println!("cargo:rustc-link-arg-bins={a}"); }
    println!("cargo:rerun-if-changed=flash.x\ncargo:rerun-if-env-changed=IMX_FIRMWARE_PUB");
    // the library alone, as the program uses it, needs no key
    let key = env::var("IMX_FIRMWARE_PUB").map(|f| { println!("cargo:rerun-if-changed={f}"); fs::read_to_string(&f).unwrap_or_else(|e| panic!("{f}: {e}")) }).unwrap_or("0".repeat(64));
    let key = key.trim(); assert!(key.len() == 64, "IMX_FIRMWARE_PUB: 64 hexadecimal");
    let bytes: Vec<u8> = (0..32).map(|i| u8::from_str_radix(&key[2 * i..2 * i + 2], 16).unwrap()).collect();
    fs::write(out.join("key.rs"), format!("pub const PUBLIC: [u8; 32] = {bytes:?};")).unwrap();
}
