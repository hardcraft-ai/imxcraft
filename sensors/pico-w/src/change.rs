// SPDX-License-Identifier: Apache-2.0
//! A new program over the air, while this one goes on measuring: it runs from RAM and keeps interrupts on as the flash is written.
//! The hub sends a piece at a time (sensor-proto). The place that is not in use fills up; when all of it is there and right, the
//! book says "try that one" and the sensor starts again. The boot loader looks at the signature and gives the new program one try:
//! it has to go on for a while with its hub, or the next start is this one again.
use core::{cell::RefCell, sync::atomic::{AtomicU32, Ordering::Relaxed}};
use embassy_sync::{blocking_mutex::{Mutex, raw::CriticalSectionRawMutex as M}, channel::Channel};
use embassy_time::Instant;
use firmware::{HEAD, Head};
use pico_boot::{Flash, FromRam, LARGEST, Line, PAGE, SECTOR, SLOTS, add, flash, head, last, mark, program};
use sensor_proto::{ImageState, Message, Session, is_piece};
use sha2::{Digest, Sha256};

/// To the hub, before measurements.
pub static NEWS: Channel<M, Message, 4> = Channel::new();
/// A new program has this long to find its hub.
const TRIAL_S: u64 = 40;
/// …and has to go on this long with it. A hub may find it in two seconds, before a fault shows.
const STEADY_S: u32 = 8;
/// When the hub came, in seconds from the start; 0 while there is none.
static SINCE: AtomicU32 = AtomicU32::new(0);

struct Coming { head: [u8; HEAD], h: Option<Head>, done: usize, sum: Option<Sha256>, buf: [u8; SECTOR] }
static COMING: Mutex<M, RefCell<Coming>> = Mutex::new(RefCell::new(Coming { head: [0; HEAD], h: None, done: 0, sum: None, buf: [0; SECTOR] }));

/// Without a line in the book the boot loader starts the first place.
fn line() -> (Option<usize>, Line) { last().map_or((None, Line { slot: 0, tried: true, good: true, back: false }), |(n, l)| (Some(n), l)) }
pub fn running() -> Option<Head> { head(line().1.slot) }

fn seconds() -> u32 { Instant::now().as_secs() as u32 }
/// The hub is there, or has gone.
pub fn hub(here: bool) { SINCE.store(if here { seconds().max(1) } else { 0 }, Relaxed); }
/// Tells the hub what runs here, and once that a new one did not.
pub fn hello() {
    let (n, l) = line();
    let mut name = heapless::String::new();
    if let Some(h) = running() { let _ = core::fmt::write(&mut name, format_args!("{} {}", h.target(), h.version())); }
    while NEWS.try_receive().is_ok() {}
    let _ = NEWS.try_send(Message::Runs { back: l.back, name });
    if let Some(n) = n && l.back { mark(&mut FromRam, n, Line { back: false, ..l }); }
}
/// Every second: a new program that works is the one to run from now on, and one that finds no hub gives up its place.
pub fn watch() {
    let (Some(n), l) = line() else { return };
    // a line that the boot loader has not tried yet is of the program that comes after this one: not ours to call good
    if l.good || !l.tried { return; }
    match SINCE.load(Relaxed) {
        0 => if Instant::now().as_secs() > TRIAL_S { cortex_m::peripheral::SCB::sys_reset(); },
        t => if seconds() - t >= STEADY_S { mark(&mut FromRam, n, Line { good: true, ..l }); },
    }
}

fn tell(state: ImageState, done: usize) { let _ = NEWS.try_send(Message::Image { state, done: done as u32 }); }

/// What the hub wrote. True: the new program is there, start again.
pub fn take(hub: &Session, w: &[u8]) -> bool {
    let to = 1 - line().1.slot;
    COMING.lock(|c| {
        let c = &mut *c.borrow_mut();
        if let Some(new) = hub.is_begin(w) { return begin(c, new, to); }
        let (Some(h), Some((at, b))) = (c.h, is_piece(w)) else { return false };
        let size = h.size as usize;
        if at as usize != c.done || b.is_empty() || c.done + b.len() > size { tell(ImageState::Taking, c.done); return false; }
        if let Some(s) = &mut c.sum { s.update(b); }
        for x in b {
            c.buf[c.done % SECTOR] = *x; c.done += 1;
            if c.done % SECTOR == 0 || c.done == size {
                let from = (c.done - 1) / SECTOR * SECTOR;
                c.buf[c.done - from..].fill(0xff);
                if !sector(SLOTS[to] + SECTOR + from, &c.buf) { c.h = None; tell(ImageState::Broken, from); return false; }
                if c.done < size { tell(ImageState::Taking, c.done); }
            }
        }
        if c.done < size { return false; }
        c.h = None;
        if c.sum.take().is_none_or(|s| s.finalize()[..] != h.sha256) { tell(ImageState::Broken, 0); return false; }
        // last, so that a place with a head is a whole program
        let mut page = [0xff; PAGE]; page[..HEAD].copy_from_slice(&c.head);
        FromRam.write(SLOTS[to], &page);
        start(to, size)
    })
}
fn begin(c: &mut Coming, new: &[u8], to: usize) -> bool {
    let Some((h, raw)) = Head::read(new).zip(<[u8; HEAD]>::try_from(new).ok()) else { tell(ImageState::Refused, 0); return false };
    // one still on trial has the only program known to work in the other place
    if !line().1.good || running().is_none_or(|r| r.target() != h.target()) || h.size == 0 || h.size as usize > LARGEST { tell(ImageState::Refused, 0); return false; }
    // the one that was here before this: nothing needs to be sent
    if flash(SLOTS[to], HEAD) == raw && h.fits(program(to, &h)) { return start(to, h.size as usize); }
    // the link went in the middle: on from there
    if c.h.is_none() || c.head != raw { *c = Coming { head: raw, h: Some(h), done: 0, sum: Some(Sha256::new()), buf: c.buf }; FromRam.erase(SLOTS[to]); }
    tell(ImageState::Taking, c.done);
    false
}
fn start(to: usize, size: usize) -> bool { add(&mut FromRam, Line { slot: to, tried: false, good: false, back: false }); tell(ImageState::Starts, size); true }
fn sector(at: usize, b: &[u8; SECTOR]) -> bool {
    FromRam.erase(at);
    for (i, p) in b.chunks_exact(PAGE).enumerate() { FromRam.write(at + i * PAGE, p.try_into().unwrap()); }
    flash(at, SECTOR) == b
}
