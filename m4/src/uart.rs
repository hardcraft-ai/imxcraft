// SPDX-License-Identifier: Apache-2.0
//! A serial port of the i.MX 7 for the M4 alone. Linux must not use the same port: leave its node disabled in the device tree,
//! and give the pins to the `remoteproc` node (`pinctrl-0`), whose driver then sets them.
use crate::power::{OURS, claim};
use crate::{read, write};

const CCM: u32 = 0x3038_0000;
const ON: u32 = 1 << 28;

pub struct Port {
    base: u32,
    clock_root: u32,
    clock_gate: u32,
    slot: u32,
    pub irq: u32,
}
pub const UART5: Port = Port { base: 0x30A7_0000, clock_root: CCM + 0xB180, clock_gate: CCM + 0x4980, slot: 71, irq: 30 };
pub const UART6: Port = Port { base: 0x30A8_0000, clock_root: CCM + 0xB200, clock_gate: CCM + 0x4990, slot: 72, irq: 16 };

pub struct Uart(Port);

impl Uart {
    /// 8N1 from the 24 MHz oscillator: `baud` = 24 MHz / 16 * up / down, both at most 65536. 1 Mbaud is 2 / 3.
    pub fn open(port: Port, up: u32, down: u32, flow_control: bool) -> Uart {
        claim(port.slot);
        write(port.clock_gate + 8, OURS | 3); // off while its source is set
        write(port.clock_root, ON); // oscillator, no division
        write(port.clock_gate + 4, OURS | 3); // whichever clock domain the core is in
        let b = port.base;
        write(b + 0x84, 0); // UCR2: reset
        while read(b + 0x84) & 1 == 0 {}
        write(b + 0x80, 1); // UCR1: on
        write(b + 0x88, 0x84); // UCR3: receive pin through the multiplexer, no autobaud
        write(b + 0x8C, 1); // UCR4: interrupt while there is something to read
        write(b + 0x90, 2 << 10 | 5 << 7 | 1); // UFCR: clock undivided
        write(b + 0xA4, up - 1); // UBIR first, then UBMR
        write(b + 0xA8, down - 1);
        let flow = if flow_control { 1 << 13 } else { 1 << 14 };
        write(b + 0x84, flow | 1 << 5 | 0b111); // UCR2: 8 bits, send and receive
        Uart(port)
    }

    /// The next received byte. One with a line error comes as it is: a checksum finds it.
    pub fn read(&self) -> Option<u8> {
        let v = read(self.0.base);
        (v & 1 << 15 != 0).then_some(v as u8)
    }

    /// False when the queue of 32 bytes filled up, for example because the other side does not take data: the rest is lost.
    pub fn write(&self, data: &[u8]) -> bool {
        data.iter().all(|&b| {
            let room = read(self.0.base + 0xB4) & 1 << 4 == 0;
            if room {
                write(self.0.base + 0x40, b as u32);
            }
            room
        })
    }

    /// For [`crate::sleep`].
    pub fn irq(&self) -> u32 {
        self.0.irq
    }
}
