// SPDX-License-Identifier: Apache-2.0
//! Looks for NFC tags with the kernel's own drivers and tells `sensor-link` the number of each: a tag that was tied to a sensor
//! pairs it. Nothing else is read from a tag, and its number goes to no log and no screen.
//!
//! The reader stays on: some chips (PN547) do not answer any more when they are switched off and on again.
mod netlink;
#[cfg(target_os = "linux")] mod reader;

#[cfg(target_os = "linux")]
fn main() {
    let e = reader::run();
    eprintln!("NFC: {e}"); // systemd starts it again
    std::process::exit(1);
}
#[cfg(not(target_os = "linux"))]
fn main() { eprintln!("nfc-tags runs on Linux only"); }
