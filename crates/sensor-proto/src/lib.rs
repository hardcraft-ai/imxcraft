// SPDX-License-Identifier: Apache-2.0
//! One sensor, one hub, one session. The same code runs on both ends.
//!
//! The label on the sensor carries its Bluetooth address and a secret key as a QR code. Whoever shows the label to the
//! hub's camera proves to be beside the sensor. The key itself never goes over the air: each connection makes a new
//! session key from it and two random numbers, the hub proves that it has it, and every packet carries a check made
//! with it. So a stranger cannot read the sensor, another device cannot pass for it, and an old packet cannot be
//! played again. The hub keeps the key in memory only.
//!
//! There are two ways to keep the values private. In a *sealed* session, which all hubs here use, the packets themselves are
//! encrypted, with a key made for the session from the label's. In the other one Bluetooth's own encryption (LE Secure
//! Connections) is asked for before anything else: it takes a second more at every connection, and a telephone asks its owner about
//! it each time. The hub chooses by which proof it writes; it is one and the same
//! characteristic, as telephones remember a device's list of them and do not see one added later.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]
pub mod air;
use chacha20::{ChaCha20, cipher::{KeyIvInit, StreamCipher}};
use heapless::{String, Vec};
use hmac::{Hmac, Mac};
use sha2::Sha256;

pub const VERSION: u8 = 1;
/// Service, and its characteristics: session (read: version and the sensor's number), proof (write), data (notify).
pub const SERVICE: u128 = 0x5c0a0001_69d2_4f0e_9b57_1f3a8c26d4e1;
pub const SESSION: u128 = 0x5c0a0002_69d2_4f0e_9b57_1f3a8c26d4e1;
pub const PROOF: u128 = 0x5c0a0003_69d2_4f0e_9b57_1f3a8c26d4e1;
pub const DATA: u128 = 0x5c0a0004_69d2_4f0e_9b57_1f3a8c26d4e1;
pub const MAX_PACKET: usize = 128;
/// Written to the proof characteristic once paired: send no more, the hub reads what is on its way and then ends the link.
pub const STOP: &[u8] = b"stop";
/// Changing the sensor's program over the air. All of it goes through the proof characteristic, a write at a time, and only once
/// paired: first [`Session::begin`] with the head of the signed file (`firmware::Head`), then [`piece`]s in order. The sensor
/// answers each write when it is ready for the next, measures on meanwhile, and tells with [`Message::Image`] how it goes.
const BEGIN: u8 = 0xf0;
const PIECE: u8 = 0xf1;
/// Written to the proof characteristic once paired: which hub this is, for the sensor to tell in its advertisements. A sensor that
/// does not know the word leaves it alone.
const HUB_IS: u8 = 0xf2;
/// Bytes of the program in one write; fits what a telephone's link carries.
pub const PIECE_BYTES: usize = 160;
/// The longest thing the hub writes.
pub const MAX_WRITE: usize = 5 + PIECE_BYTES;
pub type Write = Vec<u8, MAX_WRITE>;
pub fn piece(from: u32, bytes: &[u8]) -> Write {
    let mut w = Write::new();
    let _ = w.push(PIECE); let _ = w.extend_from_slice(&from.to_le_bytes()); let _ = w.extend_from_slice(&bytes[..bytes.len().min(PIECE_BYTES)]);
    w
}
/// Where it belongs, and the bytes.
pub fn is_piece(w: &[u8]) -> Option<(u32, &[u8])> { let (at, b) = w.strip_prefix(&[PIECE])?.split_at_checked(4)?; Some((u32::from_le_bytes(at.try_into().ok()?), b)) }
const HEAD: usize = 7;
const TAG: usize = 8;
pub const MAX_BODY: usize = MAX_PACKET - HEAD - TAG;
pub type Packet = Vec<u8, MAX_PACKET>;

/// What the label says: `IMXC1:<address, 12 hex>:<key, 32 hex>`. Capitals only, for a small QR code.
#[derive(Clone, PartialEq)]
pub struct Label { /// Most significant byte first, as people write it.
    pub address: [u8; 6], pub key: [u8; 16] }
impl core::fmt::Debug for Label { // the key stays out of every log
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result { f.write_str("Label ")?; self.address.iter().try_for_each(|b| write!(f, "{b:02X}")) }
}
impl Label {
    pub fn parse(s: &str) -> Option<Label> {
        let (a, k) = s.trim().strip_prefix("IMXC1:")?.split_once(':')?;
        Some(Label { address: hex(a)?, key: hex(k)? })
    }
    pub fn text(&self) -> String<64> {
        use core::fmt::Write;
        let mut s = String::new();
        let _ = s.push_str("IMXC1:");
        for b in self.address { let _ = write!(s, "{b:02X}"); }
        let _ = s.push(':');
        for b in self.key { let _ = write!(s, "{b:02X}"); }
        s
    }
}
impl Label {
    /// Shows a hub that has the sensor that the asking one has its label. Both numbers are random and used once.
    pub fn handover(&self, asker: &[u8; 16], holder: &[u8; 16]) -> [u8; 16] {
        mac(&self.key, &[b"handover", &self.address, asker, holder]).finalize().into_bytes()[..16].try_into().expect("16 bytes")
    }
    pub fn is_handover(&self, asker: &[u8; 16], holder: &[u8; 16], proof: &[u8; 16]) -> bool {
        mac(&self.key, &[b"handover", &self.address, asker, holder]).verify_truncated_left(proof).is_ok()
    }
    /// Shows the hub `to` that who gives the sensor has its label. `giver`: a random number, used once.
    pub fn give(&self, to: &[u8; 3], giver: &[u8; 16]) -> [u8; 16] {
        mac(&self.key, &[b"give", &self.address, to, giver]).finalize().into_bytes()[..16].try_into().expect("16 bytes")
    }
    pub fn is_give(&self, to: &[u8; 3], giver: &[u8; 16], proof: &[u8; 16]) -> bool {
        mac(&self.key, &[b"give", &self.address, to, giver]).verify_truncated_left(proof).is_ok()
    }
    /// Shows the hub that lent the sensor that the asking one has it now.
    pub fn taken(&self, asker: &[u8; 16], holder: &[u8; 16]) -> [u8; 16] {
        mac(&self.key, &[b"taken", &self.address, asker, holder]).finalize().into_bytes()[..16].try_into().expect("16 bytes")
    }
    pub fn is_taken(&self, asker: &[u8; 16], holder: &[u8; 16], proof: &[u8; 16]) -> bool {
        mac(&self.key, &[b"taken", &self.address, asker, holder]).verify_truncated_left(proof).is_ok()
    }
}
fn hex<const N: usize>(s: &str) -> Option<[u8; N]> {
    let b = s.as_bytes();
    if b.len() != 2 * N { return None; }
    let mut out = [0; N];
    for (o, p) in out.iter_mut().zip(b.chunks(2)) { *o = ((p[0] as char).to_digit(16)? << 4 | (p[1] as char).to_digit(16)?) as u8; }
    Some(out)
}

fn mac(key: &[u8], parts: &[&[u8]]) -> Hmac<Sha256> {
    let mut m = <Hmac<Sha256> as Mac>::new_from_slice(key).expect("any length");
    parts.iter().for_each(|p| m.update(p));
    m
}

/// One connection's key and packet counter. `cipher`: of a sealed session.
pub struct Session { key: [u8; 32], cipher: Option<[u8; 32]>, count: u32 }
impl Session {
    pub fn new(label_key: &[u8; 16], sensor: &[u8; 16], hub: &[u8; 16]) -> Session {
        Session { key: mac(label_key, &[b"session", sensor, hub]).finalize().into_bytes().into(), cipher: None, count: 0 }
    }
    pub fn sealed(label_key: &[u8; 16], sensor: &[u8; 16], hub: &[u8; 16]) -> Session {
        let key: [u8; 32] = mac(label_key, &[b"sealed session", sensor, hub]).finalize().into_bytes().into();
        Session { cipher: Some(mac(&key, &[b"cipher"]).finalize().into_bytes().into()), key, count: 0 }
    }
    /// The hub's side: its number and the proof, to write to the sensor.
    pub fn proof(&self, hub: &[u8; 16]) -> [u8; 32] {
        let mut out = [0; 32];
        out[..16].copy_from_slice(hub);
        out[16..].copy_from_slice(&mac(&self.key, &[b"hub"]).finalize().into_bytes()[..16]);
        out
    }
    fn proven(self, written: &[u8]) -> Option<Session> {
        mac(&self.key, &[b"hub"]).verify_truncated_left(written.get(16..32)?).ok()?;
        (written.len() == 32).then_some(self)
    }
    /// The sensor's side: a session only for a hub that has the key.
    pub fn accept(label_key: &[u8; 16], sensor: &[u8; 16], written: &[u8]) -> Option<Session> { Session::new(label_key, sensor, &written.get(..16)?.try_into().ok()?).proven(written) }
    pub fn accept_sealed(label_key: &[u8; 16], sensor: &[u8; 16], written: &[u8]) -> Option<Session> { Session::sealed(label_key, sensor, &written.get(..16)?.try_into().ok()?).proven(written) }
    /// Knows what this session's hub writes, and nothing more: for the part of the sensor that listens while another sends.
    pub fn reader(&self) -> Session { Session { key: self.key, cipher: None, count: 0 } }
    pub fn is_sealed(&self) -> bool { self.cipher.is_some() }
    /// What ends a sealed session, written where the proof was. As nobody else can make it, nobody else can end it.
    pub fn stop(&self) -> [u8; 16] { mac(&self.key, &[b"stop"]).finalize().into_bytes()[..16].try_into().expect("16 bytes") }
    pub fn is_stop(&self, written: &[u8]) -> bool { written.len() == 16 && mac(&self.key, &[b"stop"]).verify_truncated_left(written).is_ok() }
    pub fn hub_is(&self, hub: &air::Hub) -> Write {
        let mut w = Write::new();
        let _ = w.push(HUB_IS); let _ = w.extend_from_slice(hub);
        let _ = w.extend_from_slice(&mac(&self.key, &[b"hub is", hub]).finalize().into_bytes()[..TAG]);
        w
    }
    pub fn is_hub(&self, w: &[u8]) -> Option<air::Hub> {
        let (hub, tag) = w.strip_prefix(&[HUB_IS])?.split_at_checked(3)?;
        mac(&self.key, &[b"hub is", hub]).verify_truncated_left(tag).ok().filter(|_| tag.len() == TAG)?;
        hub.try_into().ok()
    }
    /// A new program is coming: `head` is the start of its file. Shows that it is this session's hub that asks.
    pub fn begin(&self, head: &[u8]) -> Write {
        let mut w = Write::new();
        let _ = w.push(BEGIN); let _ = w.extend_from_slice(head);
        let _ = w.extend_from_slice(&mac(&self.key, &[b"begin", head]).finalize().into_bytes()[..TAG]);
        w
    }
    /// The sensor's side of [`Session::begin`]: the head, if this hub sent it.
    pub fn is_begin<'a>(&self, w: &'a [u8]) -> Option<&'a [u8]> {
        let b = w.strip_prefix(&[BEGIN])?;
        let (head, tag) = b.split_at_checked(b.len().checked_sub(TAG)?)?;
        mac(&self.key, &[b"begin", head]).verify_truncated_left(tag).ok()?;
        Some(head)
    }
    /// The packet's number is what makes each one's key stream different; only the sensor sends any.
    fn cover(&self, count: u32, p: &mut [u8]) {
        let Some(key) = &self.cipher else { return };
        let mut nonce = [0; 12]; nonce[..4].copy_from_slice(&count.to_le_bytes());
        ChaCha20::new(key.into(), &nonce.into()).apply_keystream(p);
    }
    /// `age_ms`: how old the first sample or the value is now. The number comes second and stays readable; the kind before it does too.
    pub fn seal(&mut self, m: &Message, age_ms: u16) -> Packet {
        let mut p = Packet::new();
        self.count += 1;
        let _ = p.push(m.kind());
        let _ = p.extend_from_slice(&self.count.to_le_bytes());
        let _ = p.extend_from_slice(&age_ms.to_le_bytes());
        m.write(&mut p);
        self.cover(self.count, &mut p[5..]);
        let tag = mac(&self.key, &[b"data", &p]).finalize().into_bytes();
        let _ = p.extend_from_slice(&tag[..TAG]);
        p
    }
    /// `None` for anything not made by the sensor in this session, or already seen. Gives the count, for finding gaps.
    pub fn open(&mut self, p: &[u8]) -> Option<(u32, u16, Message)> {
        let (data, tag) = p.split_at_checked(p.len().checked_sub(TAG)?)?;
        mac(&self.key, &[b"data", data]).verify_truncated_left(tag).ok()?;
        let count = u32::from_le_bytes(data.get(1..5)?.try_into().ok()?);
        if count <= self.count { return None; }
        self.count = count;
        let mut plain = Packet::from_slice(data).ok()?;
        self.cover(count, plain.get_mut(5..)?);
        Some((count, u16::from_le_bytes(plain.get(5..HEAD)?.try_into().ok()?), Message::read(plain[0], &plain[HEAD..])?))
    }
}

/// What is measured, as a number that the hub's profile knows (`code`). Values and traces have numbers of their own.
pub const LIGHT: u8 = 5;
pub const AIR: u8 = 6;
/// The sensor's own chip: warmer than the air round it.
pub const CHIP: u8 = 9;
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(u8)]
pub enum Validity { Valid = 0, Questionable = 1, Invalid = 2, SensorOff = 3 }

pub const SAMPLES: usize = (MAX_BODY - 5) / 2;
#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    /// In thousandths of the unit; without a meaning unless `Valid` or `Questionable`.
    Value { what: u8, validity: Validity, milli: i32 },
    /// 0..1000, for display.
    Wave { what: u8, period_us: u32, samples: Vec<u16, SAMPLES> },
    /// The first thing in a session: the program that runs, `target version`. `back`: a newer one did not work, and this is the one before.
    Runs { back: bool, name: String<48> },
    /// How the new program does. `done`: bytes that are safely there, and where the next piece begins.
    Image { state: ImageState, done: u32 },
}
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(u8)]
pub enum ImageState { /// Send on from `done`.
    Taking = 0, /// All of it is there and right: the sensor starts again with it.
    Starts = 1, /// Not for this sensor, or too long.
    Refused = 2, /// What came is not what the head says.
    Broken = 3 }
impl Message {
    fn kind(&self) -> u8 { match self { Message::Value { .. } => 1, Message::Wave { .. } => 2, Message::Runs { .. } => 3, Message::Image { .. } => 4 } }
    fn write(&self, p: &mut Packet) {
        match self {
            Message::Value { what, validity, milli } => { let _ = p.extend_from_slice(&[*what, *validity as u8]); let _ = p.extend_from_slice(&milli.to_le_bytes()); }
            Message::Wave { what, period_us, samples } => { let _ = p.push(*what); let _ = p.extend_from_slice(&period_us.to_le_bytes()); for s in samples { let _ = p.extend_from_slice(&s.to_le_bytes()); } }
            Message::Runs { back, name } => { let _ = p.push(*back as u8); let _ = p.extend_from_slice(name.as_bytes()); }
            Message::Image { state, done } => { let _ = p.push(*state as u8); let _ = p.extend_from_slice(&done.to_le_bytes()); }
        }
    }
    fn read(kind: u8, b: &[u8]) -> Option<Message> {
        match (kind, b) {
            (1, &[q, v, a, b, c, d]) => Some(Message::Value {
                what: q,
                validity: match v { 0 => Validity::Valid, 1 => Validity::Questionable, 2 => Validity::Invalid, 3 => Validity::SensorOff, _ => return None },
                milli: i32::from_le_bytes([a, b, c, d]) }),
            (2, &[t, a, b, c, d, ref s @ ..]) if s.len() % 2 == 0 => Some(Message::Wave {
                what: t, period_us: u32::from_le_bytes([a, b, c, d]), samples: s.chunks(2).map(|x| u16::from_le_bytes([x[0], x[1]])).collect() }),
            (3, &[back, ref name @ ..]) => Some(Message::Runs { back: back == 1, name: String::try_from(core::str::from_utf8(name).ok()?).ok()? }),
            (4, &[s, a, b, c, d]) => Some(Message::Image { state: match s { 0 => ImageState::Taking, 1 => ImageState::Starts, 2 => ImageState::Refused, 3 => ImageState::Broken, _ => return None }, done: u32::from_le_bytes([a, b, c, d]) }),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn only_this_sessions_hub_says_which_hub_it_is() {
        let (a, b) = (Session::sealed(&[1; 16], &[2; 16], &[3; 16]), Session::sealed(&[1; 16], &[2; 16], &[4; 16]));
        let w = a.hub_is(&[5, 6, 7]);
        assert_eq!((a.reader().is_hub(&w), b.is_hub(&w)), (Some([5, 6, 7]), None));
        for n in 0..w.len() { assert_eq!(a.is_hub(&w[..n]), None); }
        assert!(a.is_begin(&w).is_none() && is_piece(&w).is_none() && !a.is_stop(&w));
    }
    const K: [u8; 16] = [7; 16];
    fn pair() -> (Session, Session) {
        let hub = Session::new(&K, &[1; 16], &[2; 16]);
        (Session::accept(&K, &[1; 16], &hub.proof(&[2; 16])).unwrap(), hub)
    }
    #[test] fn label_goes_round_and_hides_its_key() {
        let l = Label { address: [0xc0, 0x11, 0x22, 0x33, 0x44, 0x55], key: [0xab; 16] };
        assert_eq!(Label::parse(&l.text()), Some(l.clone()));
        assert_eq!(format!("{l:?}"), "Label C01122334455");
        for bad in ["", "IMXC1:", "IMXC2:C01122334455:ABABABABABABABABABABABABABABABAB", "IMXC1:C01122334455:AB", "IMXC1:C0112233445ä:ABABABABABABABABABABABABABABABAB", "https://example.org"] { assert_eq!(Label::parse(bad), None); }
    }
    #[test] fn only_the_label_opens_a_session() {
        let wrong = Session::new(&[8; 16], &[1; 16], &[2; 16]).proof(&[2; 16]);
        assert!(Session::accept(&K, &[1; 16], &wrong).is_none());
        let right = Session::new(&K, &[1; 16], &[2; 16]).proof(&[2; 16]);
        assert!(Session::accept(&K, &[3; 16], &right).is_none(), "an old proof does not fit a new connection");
        for n in 0..32 { assert!(Session::accept(&K, &[1; 16], &right[..n]).is_none()); }
        assert!(Session::accept(&K, &[1; 16], &right).is_some());
    }
    #[test] fn a_new_program_is_begun_only_by_this_sessions_hub() {
        let (sensor, hub) = pair();
        let head = [9; 148];
        let w = hub.begin(&head);
        assert_eq!(sensor.is_begin(&w), Some(&head[..]));
        assert!(Session::new(&[8; 16], &[1; 16], &[2; 16]).is_begin(&w).is_none());
        let mut bad = w.clone(); bad[20] ^= 1; assert!(sensor.is_begin(&bad).is_none());
        assert_eq!(is_piece(&piece(4_096, &[5; 200])), Some((4_096, &[5; PIECE_BYTES][..])));
        assert!(is_piece(&w).is_none() && is_piece(&hub.stop()[..3]).is_none());
    }
    #[test] fn how_the_program_does_goes_through() {
        let (mut sensor, mut hub) = pair();
        for m in [Message::Runs { back: true, name: String::try_from("pico-w-sensor 1.0").unwrap() }, Message::Image { state: ImageState::Broken, done: 70_000 }] {
            assert_eq!(hub.open(&sensor.seal(&m, 0)).unwrap().2, m);
        }
    }
    #[test] fn packets_open_once_and_only_untouched() {
        let (mut sensor, mut hub) = pair();
        let v = Message::Value { what: LIGHT, validity: Validity::Valid, milli: 364_200 };
        let w = Message::Wave { what: LIGHT, period_us: 20_000, samples: (0..SAMPLES as u16).collect() };
        let (a, b) = (sensor.seal(&v, 12), sensor.seal(&w, 200));
        assert!(b.len() <= MAX_PACKET);
        for i in 0..a.len() { let mut x = a.clone(); x[i] ^= 1; assert!(hub.open(&x).is_none()); }
        for n in 0..a.len() { assert!(hub.open(&a[..n]).is_none()); }
        assert_eq!(hub.open(&a), Some((1, 12, v)));
        assert_eq!(hub.open(&a), None, "played again");
        assert_eq!(hub.open(&b), Some((2, 200, w)));
    }
    #[test] fn a_sealed_session_hides_the_values_and_ends_by_its_own_word() {
        let hub = Session::sealed(&K, &[1; 16], &[2; 16]);
        let proof = hub.proof(&[2; 16]);
        assert!(Session::accept(&K, &[1; 16], &proof).is_none() && Session::accept_sealed(&K, &[1; 16], &pair().1.proof(&[2; 16])).is_none(), "neither passes for the other");
        assert!(Session::accept_sealed(&[8; 16], &[1; 16], &proof).is_none() && Session::accept_sealed(&K, &[3; 16], &proof).is_none());
        let (mut sensor, mut hub) = (Session::accept_sealed(&K, &[1; 16], &proof).unwrap(), hub);
        let v = Message::Value { what: LIGHT, validity: Validity::Valid, milli: 364_000 };
        let (a, b, open) = (sensor.seal(&v, 12), sensor.seal(&v, 12), pair().0.seal(&v, 12));
        assert_eq!(a.len(), open.len());
        assert!(a[5..a.len() - TAG] != b[5..b.len() - TAG] && a[5..a.len() - TAG] != open[5..open.len() - TAG]);
        for i in 0..a.len() { let mut x = a.clone(); x[i] ^= 1; assert!(hub.open(&x).is_none()); }
        assert_eq!((hub.open(&a), hub.open(&a), hub.open(&b)), (Some((1, 12, v.clone())), None, Some((2, 12, v))));
        assert!(sensor.is_stop(&hub.stop()) && !sensor.is_stop(STOP) && !sensor.is_stop(&[]) && !pair().0.is_stop(&hub.stop()));
    }
}
