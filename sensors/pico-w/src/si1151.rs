// SPDX-License-Identifier: Apache-2.0
//! Silicon Labs Si1151 light sensor (Grove "Sunlight Sensor" 2.0): white and infrared, one forced measurement at a time.
use embassy_rp::i2c::{Blocking, I2c, Instance};
use embassy_time::{Duration, Instant, Timer};

const ADDR: u8 = 0x53;
const HOSTIN0: u8 = 0x0a; const COMMAND: u8 = 0x0b; const RESPONSE1: u8 = 0x10; const RESPONSE0: u8 = 0x11; const HOSTOUT0: u8 = 0x13;
const CLEAR: u8 = 0x00; const RESET: u8 = 0x01; const FORCE: u8 = 0x11; const SET: u8 = 0x80;
const ERROR: u8 = 0x10; const SATURATED: u8 = 0x12;

/// Most sensitive first: (less sensitive diode mode, 2^n times 48.8 us of integration). Longer ones do not keep up with 50 samples a second.
const RANGES: [(u8, u8); 4] = [(0, 5), (0, 3), (0, 1), (1, 1)];

pub enum Fault { NoAnswer, Saturated }
/// Lux is an estimate from the datasheet's typical response, not a calibrated value.
pub struct Light { pub lux: f32, pub over: bool }

pub struct Si1151<'d, T: Instance> { bus: I2c<'d, T, Blocking>, range: usize }
impl<'d, T: Instance> Si1151<'d, T> {
    /// The bus back when nothing answers, or it is another part.
    pub async fn new(bus: I2c<'d, T, Blocking>) -> Result<Self, I2c<'d, T, Blocking>> {
        let mut s = Si1151 { bus, range: 0 };
        Timer::after_millis(25).await;
        if s.start().await.is_ok() { Ok(s) } else { Err(s.bus) }
    }
    pub fn release(self) -> I2c<'d, T, Blocking> { self.bus }
    async fn start(&mut self) -> Result<(), Fault> {
        let mut id = [0];
        self.get(0, &mut id)?;
        if !(0x51..=0x53).contains(&id[0]) { return Err(Fault::NoAnswer); }
        self.put(COMMAND, RESET)?;
        Timer::after_millis(25).await;
        // channel 0: large white diode, channel 1: small infrared diode, both 24 bits
        for (p, v) in [(0x01, 0x03), (0x02, 0x0d), (0x04, 0x40), (0x05, 0), (0x06, 0), (0x08, 0x40), (0x09, 0)] { self.set(p, v).await?; }
        self.go_to(self.range).await
    }
    fn put(&mut self, r: u8, v: u8) -> Result<(), Fault> { self.bus.blocking_write(ADDR, &[r, v]).map_err(|_| Fault::NoAnswer) }
    fn get(&mut self, r: u8, b: &mut [u8]) -> Result<(), Fault> { self.bus.blocking_write_read(ADDR, &[r], b).map_err(|_| Fault::NoAnswer) }
    /// A command is done when the part's counter moves. An error stays, and fails every later command, until cleared.
    async fn command(&mut self, c: u8) -> Result<(), Fault> {
        let mut r = [0];
        self.get(RESPONSE0, &mut r)?;
        if r[0] & ERROR != 0 { self.put(COMMAND, CLEAR)?; self.get(RESPONSE0, &mut r)?; }
        let before = r[0] & 0x0f;
        self.put(COMMAND, c)?;
        let limit = Instant::now() + Duration::from_millis(100);
        loop {
            self.get(RESPONSE0, &mut r)?;
            if r[0] & ERROR != 0 { self.put(COMMAND, CLEAR)?; return Err(if r[0] & 0x1f == SATURATED { Fault::Saturated } else { Fault::NoAnswer }); }
            if r[0] & 0x0f != before { return Ok(()); }
            if Instant::now() > limit { return Err(Fault::NoAnswer); }
            Timer::after_micros(300).await;
        }
    }
    async fn set(&mut self, p: u8, v: u8) -> Result<(), Fault> {
        self.put(HOSTIN0, v)?;
        self.command(SET | p).await?;
        let mut b = [0];
        self.get(RESPONSE1, &mut b)?;
        if b[0] == v { Ok(()) } else { Err(Fault::NoAnswer) }
    }
    async fn go_to(&mut self, range: usize) -> Result<(), Fault> {
        let v = RANGES[range].0 << 7 | RANGES[range].1;
        self.set(0x03, v).await?;
        self.set(0x07, v).await?;
        self.range = range;
        Ok(())
    }
    /// One measurement. A reading near either end of the range moves the next one to a better range.
    pub async fn read(&mut self) -> Result<Light, Fault> {
        match self.command(FORCE).await {
            Err(Fault::Saturated) => {
                if self.range + 1 < RANGES.len() { self.go_to(self.range + 1).await?; }
                return Ok(Light { lux: 0.0, over: true });
            }
            r => r?,
        }
        let mut b = [0; 6];
        self.get(HOSTOUT0, &mut b)?;
        let s24 = |b: &[u8]| i32::from_be_bytes([b[0], b[1], b[2], 0]) >> 8;
        let (white, ir) = (s24(&b[..3]), s24(&b[3..]));
        let (less, gain) = RANGES[self.range];
        // typical counts at gain 0 for 1 W/m2 at 525 nm (540 lx): white 320, infrared 260; the white diode sees 0.087 of the infrared one
        let scale = (1u32 << gain) as f32 / if less == 1 { 14.5 } else { 1.0 };
        let lux = ((white as f32 - 0.087 * ir as f32) / scale * (540.0 / (320.0 - 0.087 * 260.0))).max(0.0);
        if white > 4_000_000 && self.range + 1 < RANGES.len() { self.go_to(self.range + 1).await?; }
        else if white < 3_000 && self.range > 0 { self.go_to(self.range - 1).await?; }
        Ok(Light { lux, over: false })
    }
}
