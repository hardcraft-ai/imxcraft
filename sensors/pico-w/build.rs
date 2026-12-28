// SPDX-License-Identifier: Apache-2.0
//! Puts ram.x where the linker looks for it, fetches the radio chip's firmware and makes it one file, `radio.bin`.
//!
//! The CYW43439 on a Pico W runs Infineon's firmware, which the program loads into the chip at every start. It has a place
//! of its own in the flash (boot/src/lib.rs), so that a new program over the air is without it.
//! It is not in this repository: it is fetched once, from the commit of Embassy's repository that cyw43 0.7 was
//! published from, and checked against its SHA-256. Its licence (the Permissive Binary License 1.0) comes with it into
//! the build folder; anyone passing a built program on passes that on too.
use sha2::{Digest, Sha256};
use std::{env, fs, path::PathBuf, process::Command};

const FROM: &str = "https://raw.githubusercontent.com/embassy-rs/embassy/50c6aac5b9b3b0af18f5a7d61725cc8e4d1f7acb/cyw43-firmware";
const FILES: [(&str, &str); 5] = [
    ("43439A0.bin", "5555e0261da2610a500d68c18d895cace0152bbefbf76f4aa683ebce77e3d7eb"),
    ("43439A0_clm.bin", "e712b3d218e8b1e2747b092e03b8b0afcb8c8c8e355d2a4a0d47b493800f3f89"),
    ("nvram_rp2040.bin", "4904bdbb0c937bd0ac2eb2a1d62f2da4dd90e32082384e02874e8d671b0f330d"),
    ("43439A0_btfw.bin", "ce1992c1a6a16ae51bc012439486e9fb212623eca92d9e82a8090c2acf7ef1df"),
    ("LICENSE-permissive-binary-license-1.0.txt", ""),
];

fn main() {
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    // another name here: the linker would take a memory.x of the folder it is started in before this one
    fs::copy("ram.x", out.join("memory.x")).unwrap();
    println!("cargo:rustc-link-arg-bins=-L{}", out.display());
    for a in ["--nmagic", "-Tlink.x"] { println!("cargo:rustc-link-arg-bins={a}"); }
    println!("cargo:rerun-if-changed=ram.x");
    println!("cargo:rerun-if-changed=build.rs");
    let sum = |d: &[u8]| Sha256::digest(d).iter().map(|b| format!("{b:02x}")).collect::<String>();
    for (name, want) in FILES {
        let at = out.join(name);
        if fs::read(&at).is_ok_and(|d| want.is_empty() || sum(&d) == want) { continue; }
        let ok = Command::new("curl").args(["-sSfL", "--retry", "2", "-o"]).arg(&at).arg(format!("{FROM}/{name}")).status().is_ok_and(|s| s.success());
        assert!(ok, "could not fetch {FROM}/{name}");
        let got = sum(&fs::read(&at).unwrap());
        assert!(want.is_empty() || got == want, "{name}: SHA-256 {got}, not the {want} expected");
    }
    // "IMXCRAD1", four lengths, then the four, each from a multiple of four
    let parts: Vec<Vec<u8>> = FILES[..4].iter().map(|(n, _)| fs::read(out.join(n)).unwrap()).collect();
    let mut all = b"IMXCRAD1".to_vec();
    for p in &parts { all.extend((p.len() as u32).to_le_bytes()); }
    for p in &parts { all.extend(p); while all.len() % 4 != 0 { all.push(0xff); } }
    fs::write(out.join("radio.bin"), all).unwrap();
}
