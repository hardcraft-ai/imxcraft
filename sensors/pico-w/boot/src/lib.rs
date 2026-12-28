// SPDX-License-Identifier: Apache-2.0
//! Where things are in the sensor's flash, and the book of which program is in use. The boot loader and the program share it.
//!
//! | from | |
//! |---|---|
//! | 0 | boot loader, 60 kB |
//! | 60 kB | the book, 4 kB |
//! | 64 kB, 256 kB | two places for a program: the head of its signed file and, 4 kB on, the program |
//! | 1 MB | what the radio chip is given at every start: it does not change with the program |
//! | the last 4 kB | the label's address and key |
//!
//! The boot loader copies the program into RAM and starts it there. So the program can write the flash and measure at the same time.
#![no_std]
use firmware::Head;

pub const FLASH: usize = 0x1000_0000;
pub const SECTOR: usize = 4096;
pub const PAGE: usize = 256;
pub const BOOK: usize = 60 * 1024;
pub const SLOTS: [usize; 2] = [64 * 1024, 256 * 1024];
pub const RADIO: usize = 1024 * 1024;
/// Where a program is linked to run, and the most that it can be.
pub const RUN: usize = 0x2000_0000;
pub const LARGEST: usize = 188 * 1024;

pub fn flash(at: usize, len: usize) -> &'static [u8] {
    assert!(at + len <= 2 * 1024 * 1024);
    // SAFETY: the flash is mapped for reading; who writes it does not hold on to what it read there
    unsafe { core::slice::from_raw_parts((FLASH + at) as *const u8, len) }
}
/// The head in a place. Not looked at for its signature: that is the boot loader's.
pub fn head(slot: usize) -> Option<Head> { Head::read(flash(SLOTS[slot], firmware::HEAD)).filter(|h| h.size as usize <= LARGEST) }
pub fn program(slot: usize, h: &Head) -> &'static [u8] { flash(SLOTS[slot] + SECTOR, h.size as usize) }

/// One line of the book: a page of the flash. Bits go from one to zero without erasing, so it is filled in as things happen.
#[derive(Clone, Copy, PartialEq)]
pub struct Line { pub slot: usize, /// The boot loader has started it once.
    pub tried: bool, /// It has worked with its hub: this is the one to run from now on.
    pub good: bool, /// It was put back in place of one that did not work, and nobody has been told yet.
    pub back: bool }
const MAGIC: u32 = 0x424b_4d49;
impl Line {
    pub fn page(&self) -> [u8; PAGE] {
        let mut p = [0xff; PAGE];
        for (i, w) in [MAGIC, self.slot as u32, if self.tried { 0 } else { u32::MAX }, if self.good { 0 } else { u32::MAX }, if self.back { 0xffff } else { 0 }].iter().enumerate() { p[4 * i..4 * i + 4].copy_from_slice(&w.to_le_bytes()); }
        p
    }
    fn read(p: &[u8]) -> Option<Line> {
        let w = |i: usize| u32::from_le_bytes([p[4 * i], p[4 * i + 1], p[4 * i + 2], p[4 * i + 3]]);
        (w(0) == MAGIC && w(1) < 2).then(|| Line { slot: w(1) as usize, tried: w(2) == 0, good: w(3) == 0, back: w(4) == 0xffff })
    }
}
/// The newest line and its number.
pub fn last() -> Option<(usize, Line)> { flash(BOOK, SECTOR).chunks(PAGE).enumerate().map_while(|(i, p)| Some((i, Line::read(p)?))).last() }

/// Writing. `Flash` is the caller's way: the boot loader runs from the flash and the program does not.
pub trait Flash { fn erase(&mut self, at: usize); fn write(&mut self, at: usize, page: &[u8; PAGE]); }
/// The same line, filled in further.
pub fn mark(f: &mut impl Flash, number: usize, l: Line) { f.write(BOOK + number * PAGE, &l.page()); }
pub fn add(f: &mut impl Flash, l: Line) {
    let n = last().map_or(0, |(n, _)| n + 1);
    let clean = |n: usize| flash(BOOK + n * PAGE, PAGE).iter().all(|b| *b == 0xff);
    // without a line the boot loader takes the first place that holds a good program
    let n = if n < SECTOR / PAGE && clean(n) { n } else { f.erase(BOOK); 0 };
    mark(f, n, l);
}

/// For a program that runs from RAM: interrupts go on while the flash is busy, for nothing they need is there.
pub struct FromRam;
impl Flash for FromRam {
    fn erase(&mut self, at: usize) { busy(|| unsafe { embassy_rp::rom_data::flash_range_erase(at as u32, SECTOR, 1 << 16, 0xd8) }) }
    fn write(&mut self, at: usize, page: &[u8; PAGE]) { busy(|| unsafe { embassy_rp::rom_data::flash_range_program(at as u32, page.as_ptr(), PAGE) }) }
}
fn busy(f: impl FnOnce()) {
    use embassy_rp::rom_data::*;
    // SAFETY: no code or constant of a program linked to `RUN` is in the flash, and it reads the flash only where it writes it
    unsafe { connect_internal_flash(); flash_exit_xip(); f(); flash_flush_cache(); flash_enter_cmd_xip(); }
}
