// SPDX-License-Identifier: Apache-2.0
//! Going on while Linux is in suspend-to-RAM.
use crate::{barrier, read, write};

const CCM: u32 = 0x3038_0000;
const GPC_LPCR_M4: u32 = 0x303A_0008;
const GPC_SLPCR: u32 = 0x303A_0014;
const RDC_M4: u32 = 0x303D_0204;
const RDC_PERIPHERALS: u32 = 0x303D_0400;
/// "Always needed" for clock domain 1. The Cortex-A7 is domain 0, whose needs end when Linux sleeps.
pub(crate) const OURS: u32 = 3 << 4;

/// What the M4 lives on, as PLL outputs (`CCM_PLL_CTRLn`): the slow clock, and the system PLL with its fractional outputs, from which the
/// core and the AHB and IPG buses take their clocks.
const PLLS: [(u32, u32); 2] = [(0, 0), (6, 20)];

/// Gives the M4 a clock domain of its own and a say in the low-power mode of the chip, so that it runs on while Linux sleeps.
/// Keeps every clock gate that is on at the moment of the call; one switched on later needs another call (or [`crate::uart`], which does
/// its own). Of the PLLs it keeps the system PLL only: those of the Cortex-A7, the memory, Ethernet, sound and video are Linux's, needed
/// while it is awake, and one kept on through its sleep runs everything behind it at full speed ([`keep_pll`] for a program that needs one).
/// Call it first of all: what is opened later then belongs to the M4 alone and goes on too.
///
/// What the sleep of one i.MX 7Dual board took from its battery with the M4 running: 99 mA with every PLL kept, 74 mA with these, and
/// 40 mA when Linux also takes the buses from the oscillator before it sleeps (the kernel module `imx7-rest`). Without the M4: 30 mA.
pub fn outlive_linux() {
    // First of all: a core can write only the needs of its own domain, and the clock controller ignores the others without a word
    write(RDC_M4, 1);
    barrier();
    for (first, last) in PLLS {
        (first..=last).for_each(keep_pll);
    }
    for gate in 0..191 {
        let g = CCM + 0x4000 + 16 * gate;
        if read(g) & 3 != 0 {
            write(g + 4, OURS);
        }
    }
    // Bit 31 hides the M4 from the decision (boot loaders set it); mode 0 = running
    write(GPC_LPCR_M4, read(GPC_LPCR_M4) & !(1 << 31 | 0xf));
}

/// One more PLL output that runs through Linux's sleep, for a program that makes sound or drives a display by itself. After
/// [`outlive_linux`]. Numbers as in `CCM_PLL_CTRLn` of the reference manual: 0 slow clock, 1-2 Cortex-A7, 3-5 memory, 6-9 system,
/// 10-20 its fractional outputs, 21-28 Ethernet, 29-30 audio, 31-32 video.
pub fn keep_pll(output: u32) {
    write(CCM + 0x800 + 16 * output + 4, OURS);
}

/// Makes a peripheral ours alone. Without this the i.MX 7 stops it whenever *either* core sleeps: its registers answer, but nothing moves. NXP
/// calls this a fault of the chip, and it concerns SIM, UART, SAI, WDOG, GPT, PWM and ENET. `slot` is the peripheral's number in the RDC (the
/// PDAP table of the reference manual). Linux can no longer use it, until a reset. [`crate::uart`] does this by itself.
pub fn claim(slot: u32) {
    let domain = read(RDC_M4) & 3;
    write(RDC_PERIPHERALS + 4 * slot, 0b11 << (2 * domain));
    barrier();
}

/// True from the last steps before Linux sleeps until it wakes. The external memory is then in self-refresh, and a core that touches it stands
/// still until Linux wakes: [`crate::Channel`] keeps away by itself, and so must a program with data there.
pub fn linux_asleep() -> bool {
    read(GPC_SLPCR) & 1 << 31 != 0
}
