// SPDX-License-Identifier: Apache-2.0
//! Boot loader of the wireless sensor. It starts only a program whose head is signed with our key and whose bytes are what the head
//! says, looked at again at every start. A new program gets one try: unless it has found its hub, the next start is the one before.
//! This is not changed over the air.
#![no_std]
#![no_main]
use cortex_m_rt::entry;
use embassy_rp::{flash::{self, Blocking}, watchdog::Watchdog};
use pico_boot::*;

include!(concat!(env!("OUT_DIR"), "/key.rs"));

struct FromFlash<'d>(flash::Flash<'d, embassy_rp::peripherals::FLASH, Blocking, { 2 * 1024 * 1024 }>);
impl Flash for FromFlash<'_> {
    fn erase(&mut self, at: usize) { let _ = self.0.blocking_erase(at as u32, (at + SECTOR) as u32); }
    fn write(&mut self, at: usize, page: &[u8; PAGE]) { let _ = self.0.blocking_write(at as u32, page); }
}
fn good(slot: usize) -> Option<&'static [u8]> {
    let h = firmware::Head::open(flash(SLOTS[slot], firmware::HEAD), &PUBLIC).filter(|h| h.size as usize <= LARGEST && h.target() == "pico-w-sensor")?;
    let p = program(slot, &h);
    h.fits(p).then_some(p)
}

#[entry]
fn main() -> ! {
    let p = embassy_rp::init(Default::default());
    let mut f = FromFlash(flash::Flash::new_blocking(p.FLASH));
    let mut slot = 0;
    if let Some((n, l)) = last() {
        slot = l.slot;
        if !l.good && l.tried { slot = 1 - l.slot; add(&mut f, Line { slot, tried: true, good: true, back: true }); }
        else if !l.good { mark(&mut f, n, Line { tried: true, ..l }); }
    }
    let run = good(slot).or_else(|| {
        let other = good(1 - slot)?;
        add(&mut f, Line { slot: 1 - slot, tried: true, good: true, back: true });
        Some(other)
    });
    let Some(run) = run else { embassy_rp::rom_data::reset_to_usb_boot(0, 0); loop {} };
    // a program that hangs before it has got going is started again by this, and then the one before it
    let mut dog = Watchdog::new(p.WATCHDOG);
    dog.start(embassy_time::Duration::from_secs(8));
    // SAFETY: our own memory is above `RUN + LARGEST`; from here on nothing of ours is used
    unsafe {
        cortex_m::interrupt::disable();
        core::ptr::copy_nonoverlapping(run.as_ptr(), RUN as *mut u8, run.len());
        let c = cortex_m::Peripherals::steal();
        c.NVIC.icer[0].write(!0); c.NVIC.icpr[0].write(!0);
        c.SCB.vtor.write(RUN as u32);
        cortex_m::interrupt::enable();
        cortex_m::asm::bootload(RUN as *const u32)
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! { cortex_m::peripheral::SCB::sys_reset() }
