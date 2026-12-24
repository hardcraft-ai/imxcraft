// SPDX-License-Identifier: Apache-2.0
fn main() {
    // musl has dlopen in libc itself; an empty libdl.a satisfies crates that ask for -ldl
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("musl") {
        let out = std::env::var("OUT_DIR").unwrap();
        std::fs::write(format!("{out}/libdl.a"), "!<arch>\n").unwrap();
        println!("cargo:rustc-link-search=native={out}");
    }
}
