// SPDX-License-Identifier: Apache-2.0
//! Cortex-M4 side of an i.MX 7: start-up, a millisecond clock, a log that Linux can read and one message channel (rpmsg).
//! Linux loads the program with `remoteproc` and shows a channel named `rpmsg-tty` as `/dev/ttyRPMSG0`.
#![no_std]

pub mod power;
pub mod uart;

use core::arch::asm;
use core::ptr::{addr_of, addr_of_mut, read_volatile, write_volatile};
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// arm_m4_root_clk as the clock driver of Linux leaves it.
pub const CLOCK: u32 = 240_000_000;
const TICK_MS: u32 = 10;
const MU: u32 = 0x30AB_0000; // our side of the messaging unit
const MU_SR: u32 = MU + 0x20;
const MU_CR: u32 = MU + 0x24;
const FULL0: u32 = 1 << 27;
const EMPTY0: u32 = 1 << 23;
const MU_IRQ: u32 = 97;
const N: u32 = 64; // buffers in a ring
const OUR_ADDRESS: u32 = 30;
const NAME_SERVICE: u32 = 53;
const HEADER: u32 = 16;
/// The longest message.
pub const LONGEST: usize = 496;

pub fn read(a: u32) -> u32 {
    unsafe { read_volatile(a as *const u32) }
}
pub fn write(a: u32, v: u32) {
    unsafe { write_volatile(a as *mut u32, v) }
}
fn read16(a: u32) -> u16 {
    unsafe { read_volatile(a as *const u16) }
}
fn write16(a: u32, v: u16) {
    unsafe { write_volatile(a as *mut u16, v) }
}
fn barrier() {
    unsafe { asm!("dsb", options(nostack, preserves_flags)) }
}

#[repr(C)]
struct Ring {
    address: u32,
    align: u32,
    buffers: u32,
    notify: u32,
    physical: u32,
}
/// What Linux reads before it starts us, and fills in: the ring addresses and the status.
#[repr(C)]
struct Table {
    version: u32,
    entries: u32,
    zero: [u32; 2],
    offsets: [u32; 2],
    kind: u32,
    id: u32,
    notify: u32,
    features: u32,
    agreed: u32,
    config: u32,
    status: u8,
    rings: u8,
    pad: [u8; 2],
    ring: [Ring; 2],
    trace_kind: u32,
    trace: *const [u8; LOG],
    trace_len: u32,
    trace_zero: u32,
    trace_name: [u8; 32],
}
const _: () = assert!(size_of::<Table>() == 24 + 68 + 48);

const LOG: usize = 512;
static mut TRACE: [u8; LOG] = [0; LOG];
static TRACE_USED: AtomicU32 = AtomicU32::new(0);
static MILLIS: AtomicU32 = AtomicU32::new(0);

const fn ring(notify: u32) -> Ring {
    Ring { address: u32::MAX, align: 4096, buffers: N, notify, physical: 0 }
}
const fn name() -> [u8; 32] {
    let mut n = [0; 32];
    n[0] = b'm';
    n[1] = b'4';
    n
}
#[used]
#[unsafe(link_section = ".resource_table")]
static mut TABLE: Table = Table {
    version: 1,
    entries: 2,
    zero: [0; 2],
    offsets: [24, 24 + 68],
    kind: 3, // a virtio device ...
    id: 7,   // ... for messages
    notify: 0,
    features: 1, // announces its channels
    agreed: 0,
    config: 0,
    status: 0,
    rings: 2,
    pad: [0; 2],
    ring: [ring(0), ring(1)],
    trace_kind: 2,
    trace: addr_of!(TRACE),
    trace_len: LOG as u32,
    trace_zero: 0,
    trace_name: name(),
};

fn ring_address(q: usize) -> u32 {
    unsafe { read_volatile(addr_of!(TABLE.ring[q].address)) }
}

/// Adds to the log at `/sys/kernel/debug/remoteproc/remoteproc0/trace0`. A full log takes no more.
pub fn log(s: &str) {
    for &b in s.as_bytes() {
        let i = TRACE_USED.load(Relaxed) as usize;
        if i < LOG - 1 {
            unsafe { write_volatile((addr_of_mut!(TRACE) as *mut u8).add(i), b) };
            TRACE_USED.store(i as u32 + 1, Relaxed);
        }
    }
}

/// Time since the start in steps of 10 ms.
pub fn millis() -> u32 {
    MILLIS.load(Relaxed)
}

/// Stops the core until something happens: a message, one of the interrupts `also`, or the next tick. The handler only
/// switches the interrupt off again, so the main loop does the work: look at every source after each sleep.
pub fn sleep(also: &[u32]) {
    // Masked: an interrupt that comes just before `wfi` still ends it
    unsafe { asm!("cpsid i") };
    for irq in also.iter().chain(&[MU_IRQ]) {
        write(0xE000_E100 + 4 * (irq / 32), 1 << (irq % 32));
    }
    unsafe { asm!("dsb", "wfi", "cpsie i", "isb") };
}

/// A message channel to Linux.
pub struct Channel {
    seen: [u16; 2],
    linux: u32,
}

impl Channel {
    /// Waits for Linux and announces the channel; `name` chooses the driver there.
    pub fn open(name: &str) -> Channel {
        loop {
            if let Some(c) = Channel::try_open(name) {
                return c;
            }
            sleep(&[]);
        }
    }

    /// The same for a program that has other work meanwhile: `None` until Linux is ready.
    pub fn try_open(name: &str) -> Option<Channel> {
        if unsafe { read_volatile(addr_of!(TABLE.status)) } & 4 == 0 {
            return None;
        }
        write(MU_CR, (read(MU_CR) & !0xfff8_0000) | FULL0);
        let mut c = Channel { seen: [0; 2], linux: 0 };
        let mut hello = [0; 40];
        for (h, &b) in hello[..31].iter_mut().zip(name.as_bytes()) {
            *h = b;
        }
        hello[32..36].copy_from_slice(&OUR_ADDRESS.to_le_bytes());
        c.send_to(NAME_SERVICE, &hello).then_some(c)
    }

    /// The next buffer Linux has offered on a ring: its number and address.
    fn take(&self, q: usize) -> Option<(u16, u32)> {
        if power::linux_asleep() {
            return None;
        }
        let base = ring_address(q);
        let offered = base + N * 16;
        if read16(offered + 2) == self.seen[q] {
            return None;
        }
        barrier();
        let id = read16(offered + 4 + 2 * (self.seen[q] as u32 % N));
        Some((id, read(base + 16 * (id as u32 % N))))
    }

    fn give(&mut self, q: usize, id: u16, len: u32) {
        let used = (ring_address(q) + N * 16 + 6 + 2 * N + 4095) & !4095;
        let slot = used + 4 + 8 * (self.seen[q] as u32 % N);
        write(slot, id as u32);
        write(slot + 4, len);
        barrier();
        self.seen[q] = self.seen[q].wrapping_add(1);
        write16(used + 2, self.seen[q]);
        barrier();
        // A full box: Linux has yet to look, and will then see this message too. Never wait for a Linux that may have stopped
        if read(MU_SR) & EMPTY0 != 0 {
            write(MU, (q as u32) << 16);
        }
    }

    fn send_to(&mut self, to: u32, data: &[u8]) -> bool {
        let data = &data[..data.len().min(LONGEST)];
        let Some((id, m)) = self.take(0) else { return false };
        write(m, OUR_ADDRESS);
        write(m + 4, to);
        write(m + 8, 0);
        write(m + 12, data.len() as u32); // length and no flags
        for (i, &b) in data.iter().enumerate() {
            unsafe { write_volatile((m + HEADER + i as u32) as *mut u8, b) };
        }
        self.give(0, id, HEADER + data.len() as u32);
        true
    }

    /// False when Linux has no room, sleeps or has not written to us yet: the message is lost.
    pub fn send(&mut self, data: &[u8]) -> bool {
        self.linux != 0 && self.send_to(self.linux, data)
    }

    /// Copies the next message to `to` and tells its length.
    pub fn receive(&mut self, to: &mut [u8; LONGEST]) -> Option<usize> {
        while read(MU_SR) & FULL0 != 0 {
            read(MU + 0x10);
        }
        let (id, m) = self.take(1)?;
        self.linux = read(m);
        let len = (read16(m + 12) as usize).min(LONGEST);
        for (i, b) in to[..len].iter_mut().enumerate() {
            *b = unsafe { read_volatile((m + HEADER + i as u32) as *const u8) };
        }
        self.give(1, id, 0);
        Some(len)
    }
}

unsafe extern "Rust" {
    /// The program: `#[unsafe(no_mangle)] fn m4_main() -> !`
    safe fn m4_main() -> !;
}
unsafe extern "C" {
    static mut bss_start: u32;
    static mut bss_end: u32;
    static stack_top: u32;
}

#[unsafe(no_mangle)]
unsafe extern "C" fn start() -> ! {
    unsafe {
        let mut p = addr_of_mut!(bss_start);
        while p < addr_of_mut!(bss_end) {
            write_volatile(p, 0);
            p = p.add(1);
        }
    }
    write(0xE000_ED08, addr_of!(VECTORS) as u32);
    write(0xE000_E014, CLOCK / 1000 * TICK_MS - 1);
    write(0xE000_E018, 0);
    write(0xE000_E010, 7);
    unsafe { asm!("cpsie i") };
    m4_main()
}
unsafe extern "C" fn tick() {
    MILLIS.store(MILLIS.load(Relaxed).wrapping_add(TICK_MS), Relaxed);
}
/// Every peripheral interrupt: off until the main loop has dealt with its cause.
unsafe extern "C" fn quiet() {
    let n = (read(0xE000_ED04) & 0x1ff) - 16;
    write(0xE000_E180 + 4 * (n / 32), 1 << (n % 32));
    barrier();
}
unsafe extern "C" fn fault() {
    log("fault\n");
    loop {
        unsafe { asm!("wfi") };
    }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    log("panic\n");
    loop {
        unsafe { asm!("wfi") };
    }
}

#[derive(Clone, Copy)]
union Vector {
    stack: *const u32,
    start: unsafe extern "C" fn() -> !,
    handler: unsafe extern "C" fn(),
}
unsafe impl Sync for Vector {}
#[repr(C, align(1024))]
struct Vectors([Vector; 16 + 128]);

#[used]
#[unsafe(link_section = ".boot")]
static BOOT: [Vector; 2] = [Vector { stack: addr_of!(stack_top) }, Vector { start }];
#[used]
#[unsafe(link_section = ".vectors")]
static VECTORS: Vectors = {
    let mut v = [Vector { handler: quiet }; 16 + 128];
    v[0] = Vector { stack: addr_of!(stack_top) };
    v[1] = Vector { start };
    let mut i = 2;
    while i < 15 {
        v[i] = Vector { handler: fault };
        i += 1;
    }
    v[15] = Vector { handler: tick };
    Vectors(v)
};
