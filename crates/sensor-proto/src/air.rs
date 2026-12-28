// SPDX-License-Identifier: Apache-2.0
//! What sensors and hubs tell of themselves to everybody who listens: in an advertisement, without a connection. So any hub knows
//! which sensors are around, whether each is free or whose it is, how good that link is, and when one was lost and by whom.
//!
//! It is there to be read, not to be believed: nobody proves anything in an advertisement, and nothing is done because of one.
//! Everybody near can hear it; it has no measurements, no keys and no names of people.
use heapless::Vec;

/// "No company": for trials within one's own walls. A product needs a number of its own from the Bluetooth SIG.
pub const COMPANY: u16 = 0xffff;
/// Longest name of a hub that fits.
pub const NAME: usize = 18;
/// Which hub, short: the end of its Bluetooth address, or for a telephone, which does not know its own, a random number that it keeps.
pub type Hub = [u8; 3];
/// All of one legacy advertisement.
pub type Packet = Vec<u8, 31>;
const SENSOR: u8 = 0x10;
const HUB: u8 = 0x20;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Use { /// No hub since the power came.
    #[default] Free, InUse, /// The link went without a goodbye.
    Lost, /// Its hub let it go.
    LetGo }
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct About { pub state: Use, /// The hub that has it, or had it last.
    pub hub: Option<Hub>, /// For how long it has been so.
    pub since_s: u32, /// How strongly the sensor hears that hub, or heard it last.
    pub dbm: Option<i8> }
impl About {
    pub fn bytes(&self) -> [u8; 7] {
        let h = self.hub.unwrap_or_default();
        // seconds for nine hours, minutes for three weeks
        let t = if self.since_s < 0x8000 { self.since_s as u16 } else { 0x8000 | (self.since_s / 60).min(0x7fff) as u16 }.to_le_bytes();
        [SENSOR | self.state as u8, h[0], h[1], h[2], t[0], t[1], self.dbm.unwrap_or(127) as u8]
    }
    pub fn read(b: &[u8]) -> Option<About> {
        let &[k, a, b, c, t0, t1, d, ..] = b else { return None };
        if k & 0xf0 != SENSOR { return None; }
        let (h, t) = ([a, b, c], u16::from_le_bytes([t0, t1]) as u32);
        Some(About { state: [Use::Free, Use::InUse, Use::Lost, Use::LetGo][k as usize & 3], hub: (h != [0; 3]).then_some(h), since_s: if t < 0x8000 { t } else { (t & 0x7fff) * 60 }, dbm: Some(d as i8).filter(|d| *d != 127) })
    }
    /// The sensor's advertisement. `name` is what hubs look for.
    pub fn packet(&self, name: &str) -> Packet {
        let mut p = Packet::new();
        let _ = p.extend_from_slice(&[2, 1, 6, name.len() as u8 + 1, 9]); let _ = p.extend_from_slice(name.as_bytes());
        let _ = p.extend_from_slice(&[10, 0xff, COMPANY as u8, (COMPANY >> 8) as u8]); let _ = p.extend_from_slice(&self.bytes());
        p
    }
}
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct AboutHub { pub id: Hub, /// Paired to it.
    pub sensors: u8, pub battery: Option<u8>, pub name: heapless::String<NAME> }
impl AboutHub {
    /// A longer name is cut.
    pub fn name(t: &str) -> heapless::String<NAME> { let mut s = heapless::String::new(); for c in t.trim().chars().filter(|c| !c.is_control()) { if s.push(c).is_err() { break; } } s }
    /// After the company's number.
    pub fn bytes(&self) -> Vec<u8, 27> {
        let mut p = Vec::new();
        let _ = p.extend_from_slice(b"iX"); let _ = p.extend_from_slice(&[HUB, self.id[0], self.id[1], self.id[2], self.sensors, self.battery.unwrap_or(255)]);
        let _ = p.extend_from_slice(self.name.as_bytes());
        p
    }
    pub fn read(b: &[u8]) -> Option<AboutHub> {
        let [k, x, y, z, sensors, battery, name @ ..] = b.strip_prefix(b"iX")? else { return None };
        (k & 0xf0 == HUB).then(|| AboutHub { id: [*x, *y, *z], sensors: *sensors, battery: Some(*battery).filter(|b| *b <= 100), name: Self::name(core::str::from_utf8(name).unwrap_or("")) })
    }
    pub fn packet(&self) -> Packet {
        let b = self.bytes();
        let mut p = Packet::new();
        let _ = p.extend_from_slice(&[b.len() as u8 + 3, 0xff, COMPANY as u8, (COMPANY >> 8) as u8]); let _ = p.extend_from_slice(&b);
        p
    }
}

/// One of ours, in the data of an advertisement.
#[derive(Clone, PartialEq, Debug)]
pub enum Heard { /// `None`: a program that does not tell yet.
    Sensor(Option<About>), Hub(AboutHub) }
/// `name`: the sensors' own.
pub fn heard(mut data: &[u8], name: &str) -> Option<Heard> {
    let (mut ours, mut about) = (false, None);
    while let [n, rest @ ..] = data {
        let Some((field, after)) = rest.split_at_checked(*n as usize) else { break };
        match field {
            [9, n @ ..] => ours = n == name.as_bytes(),
            [0xff, a, b, v @ ..] if u16::from_le_bytes([*a, *b]) == COMPANY => about = Some(v),
            _ => {}
        }
        data = after;
    }
    if ours { Some(Heard::Sensor(about.and_then(About::read))) } else { about.and_then(AboutHub::read).map(Heard::Hub) }
}

#[cfg(test)]
mod tests {
    use super::*;
    const N: &str = "imxCraft sensor";
    #[test] fn a_sensor_says_the_same_as_is_heard() {
        for a in [About::default(), About { state: Use::InUse, hub: Some([1, 2, 3]), since_s: 32_767, dbm: Some(-63) }, About { state: Use::Lost, hub: Some([0, 0, 9]), since_s: 36_000, dbm: None }, About { state: Use::LetGo, hub: None, since_s: 12, dbm: Some(-128) }] {
            let p = a.packet(N);
            assert!(p.len() <= 31 && p.ends_with(&a.bytes()));
            assert_eq!(heard(&p, N), Some(Heard::Sensor(Some(a))));
            assert_eq!(heard(&p, "another"), None);
            // cut anywhere it is no more than less
            for n in 0..p.len() { assert!(matches!(heard(&p[..n], N), None | Some(Heard::Sensor(None)))); }
        }
        assert_eq!(About::read(&About { since_s: u32::MAX, ..Default::default() }.bytes()).unwrap().since_s, 0x7fff * 60);
    }
    #[test] fn a_hub_says_the_same_as_is_heard_and_an_old_sensor_is_still_one() {
        for name in ["HUB-2", "", "a name that is longer than fits", "Ääkkösiäääääääääää"] {
            let h = AboutHub { id: [7, 8, 9], sensors: 2, battery: Some(80), name: AboutHub::name(name) };
            assert!(h.packet().len() <= 31 && name.starts_with(h.name.as_str()));
            assert_eq!(heard(&h.packet(), N), Some(Heard::Hub(h)));
        }
        let mut old = Packet::new(); old.extend_from_slice(&[2, 1, 6, 16, 9]).unwrap(); old.extend_from_slice(N.as_bytes()).unwrap();
        assert_eq!(heard(&old, N), Some(Heard::Sensor(None)));
        // somebody else's trial with the same number
        assert_eq!(heard(&[5, 0xff, 0xff, 0xff, 0x20, 1], N), None);
    }
}
