// SPDX-License-Identifier: Apache-2.0
//! Answers lines on /dev/ttyRPMSG0: `info` tells uptime and messages, `quiet` keeps off the channel for
//! 18 s, on the M4's own clock domain, to show that the core goes on while Linux sleeps; anything else comes back after a question mark.
#![no_std]
#![no_main]

use core::fmt::Write;
use imx7_m4::{CLOCK, Channel, LONGEST, log, millis, power, sleep};

struct Line {
    text: [u8; 160],
    len: usize,
}
impl Line {
    const fn new() -> Line {
        Line { text: [0; 160], len: 0 }
    }
    fn push(&mut self, b: u8) {
        if self.len < self.text.len() {
            self.text[self.len] = b;
            self.len += 1;
        }
    }
    fn bytes(&self) -> &[u8] {
        &self.text[..self.len]
    }
}
impl Write for Line {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        s.bytes().for_each(|b| self.push(b));
        Ok(())
    }
}

#[unsafe(no_mangle)]
fn m4_main() -> ! {
    log("waiting for Linux\n");
    let mut linux = Channel::open("rpmsg-tty");
    log("announced\n");
    let (mut data, mut line, mut messages) = ([0; LONGEST], Line::new(), 0u32);
    loop {
        while let Some(n) = linux.receive(&mut data) {
            messages += 1;
            for &b in &data[..n] {
                if b != b'\n' && b != b'\r' {
                    if line.len < 100 {
                        line.push(b);
                    }
                    continue;
                }
                let mut out = Line::new();
                match line.bytes() {
                    b"" => continue,
                    b"info" => _ = write!(out, "m4 up_ms={} clock={CLOCK} messages={messages}", millis()),
                    b"quiet" => {
                        power::outlive_linux();
                        let (start, mut rounds) = (millis(), 0u32);
                        while millis().wrapping_sub(start) < 18_000 {
                            sleep(&[]);
                            rounds += 1;
                        }
                        _ = write!(out, "quiet over, {rounds} rounds");
                    }
                    other => {
                        out.push(b'?');
                        out.push(b' ');
                        other.iter().for_each(|&b| out.push(b));
                    }
                }
                out.push(b'\n');
                linux.send(out.bytes());
                line.len = 0;
            }
        }
        sleep(&[]);
    }
}
