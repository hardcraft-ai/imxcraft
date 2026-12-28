// SPDX-License-Identifier: Apache-2.0
//! The few requests of Bluetooth LE's attribute protocol that one known sensor needs, over the kernel's own L2CAP socket.
//! Bluetooth's own encryption is not asked for: the packets are encrypted with a key made from the sensor's label (a sealed session
//! of `sensor-proto`). Bluetooth's pairing took more than a second at every connection and brought nothing that the label's key does not.
use std::{io::{self, Error, ErrorKind}, os::fd::{AsRawFd, FromRawFd, OwnedFd}, time::{Duration, Instant}};

#[repr(C)]
struct Address { family: u16, psm: u16, address: [u8; 6], cid: u16, kind: u8 }
const ATT_CHANNEL: u16 = 4;
const LE_PUBLIC: u8 = 1;
const LE_RANDOM: u8 = 2;

pub struct Link { fd: OwnedFd, notes: std::collections::VecDeque<(u16, Vec<u8>)> }
fn bad(what: &str) -> Error { Error::new(ErrorKind::InvalidData, what.to_string()) }

impl Link {
    /// `address`: a static random one, most significant byte first.
    ///
    /// `radio` tells when the sensor can be connected to. Where nobody listens, several tries, each a little longer: the radio reports an
    /// address once a scan, so when it has heard a sensor in use, only a new scan hears that it is free.
    pub fn connect(address: [u8; 6], limit: Duration, radio: &crate::nearby::Radio, over: impl Fn() -> bool) -> io::Result<Link> {
        let end = Instant::now() + limit;
        let mut one = Duration::from_millis(if radio.listens() { 1_500 } else { 450 });
        loop {
            let left = end.saturating_duration_since(Instant::now());
            if !radio.until_free(address, left, &over) { return Err(ErrorKind::TimedOut.into()); }
            let quiet = radio.quiet();
            crate::level::unpair(address); // also what a try that broke off has left
            let r = Link::attempt(address, one.min(left).max(Duration::from_millis(100)));
            drop(quiet);
            match r {
                Err(e) if left > one && !over() => std::thread::sleep(Duration::from_millis(if e.raw_os_error() == Some(libc::EBUSY) { 200 } else { 20 })),
                r => return r,
            }
            one = (one * 3 / 2).min(Duration::from_secs(4)); // a weak one is heard seldom
        }
    }
    fn attempt(address: [u8; 6], limit: Duration) -> io::Result<Link> {
        let ok = |r: i32| if r < 0 { Err(Error::last_os_error()) } else { Ok(r) };
        let len = size_of::<Address>() as u32;
        unsafe {
            let fd = OwnedFd::from_raw_fd(ok(libc::socket(31, libc::SOCK_SEQPACKET, 0))?);
            ok(libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC))?;
            let own = Address { family: 31, psm: 0, address: [0; 6], cid: ATT_CHANNEL.to_le(), kind: LE_PUBLIC };
            ok(libc::bind(fd.as_raw_fd(), (&raw const own).cast(), len))?;
            let t = libc::timeval { tv_sec: limit.as_secs() as _, tv_usec: limit.subsec_micros() as _ };
            ok(libc::setsockopt(fd.as_raw_fd(), libc::SOL_SOCKET, libc::SO_SNDTIMEO, (&raw const t).cast(), size_of_val(&t) as u32))?;
            let mut to = Address { family: 31, psm: 0, address, cid: ATT_CHANNEL.to_le(), kind: LE_RANDOM };
            to.address.reverse();
            ok(libc::connect(fd.as_raw_fd(), (&raw const to).cast(), len))?;
            Ok(Link { fd, notes: Default::default() })
        }
    }
    fn send(&self, b: &[u8]) -> io::Result<()> {
        let n = unsafe { libc::send(self.fd.as_raw_fd(), b.as_ptr().cast(), b.len(), libc::MSG_NOSIGNAL) };
        if n == b.len() as isize { Ok(()) } else { Err(Error::last_os_error()) }
    }
    /// One packet, or `None` when none came in time.
    fn receive(&self, limit: Duration) -> io::Result<Option<Vec<u8>>> {
        let mut p = libc::pollfd { fd: self.fd.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        match unsafe { libc::poll(&mut p, 1, limit.as_millis() as i32) } { 0 => return Ok(None), n if n < 0 => return Err(Error::last_os_error()), _ => {} }
        let mut b = vec![0; 512];
        match unsafe { libc::recv(self.fd.as_raw_fd(), b.as_mut_ptr().cast(), b.len(), 0) } {
            0 => Err(ErrorKind::ConnectionReset.into()),
            n if n < 0 => Err(Error::last_os_error()),
            n => { b.truncate(n as usize); Ok(Some(b)) }
        }
    }
    /// What the sensor sends by itself: notifications are kept, its own questions answered with "not supported".
    fn aside(&mut self, b: &[u8]) -> io::Result<bool> {
        match b {
            [0x1b, l, h, v @ ..] => { self.notes.push_back((u16::from_le_bytes([*l, *h]), v.to_vec())); Ok(true) }
            [0x02, ..] => { self.send(&[0x03, 247, 0])?; Ok(true) }
            [op, ..] if op & 1 == 0 && op & 0x40 == 0 && *op != 0x1e => { self.send(&[0x01, *op, 0, 0, 0x06])?; Ok(true) }
            _ => Ok(false),
        }
    }
    /// The answer to a request, or the error code the sensor gave as `Err(Ok(code))`.
    fn ask(&mut self, q: &[u8]) -> Result<Vec<u8>, Refusal> {
        self.send(q)?;
        let end = Instant::now() + Duration::from_secs(5);
        while let Some(left) = end.checked_duration_since(Instant::now()) {
            let Some(b) = self.receive(left)? else { break };
            if self.aside(&b)? { continue; }
            match b[..] { [0x01, op, _, _, code] if op == q[0] => return Err(Refusal::Code(code)), [op, ..] if op == q[0] + 1 => return Ok(b), _ => {} }
        }
        Err(Refusal::Broken(ErrorKind::TimedOut.into()))
    }
    pub fn mtu(&mut self) -> Result<(), Refusal> { self.ask(&[0x02, 247, 0]).map(|_| ()) }
    /// Value handles of the characteristics with these 128-bit names.
    pub fn find<const N: usize>(&mut self, names: [u128; N]) -> Result<[u16; N], Refusal> {
        let (mut at, mut out) = (1u16, [0; N]);
        loop {
            let [l, h] = at.to_le_bytes();
            let b = match self.ask(&[0x08, l, h, 0xff, 0xff, 0x03, 0x28]) { Err(Refusal::Code(0x0a)) => break, r => r? };
            let size = *b.get(1).filter(|n| **n >= 7).ok_or(bad("characteristic list"))? as usize;
            for c in b[2..].chunks_exact(size) {
                at = u16::from_le_bytes([c[0], c[1]]);
                if let Ok(n) = <[u8; 16]>::try_from(&c[5..]) && let Some(i) = names.iter().position(|x| *x == u128::from_le_bytes(n)) { out[i] = u16::from_le_bytes([c[3], c[4]]); }
            }
            let Some(next) = at.checked_add(1) else { break };
            at = next;
        }
        if out.contains(&0) { Err(bad("not an imxCraft sensor").into()) } else { Ok(out) }
    }
    pub fn read(&mut self, handle: u16) -> Result<Vec<u8>, Refusal> { let [l, h] = handle.to_le_bytes(); self.ask(&[0x0a, l, h]).map(|b| b[1..].to_vec()) }
    pub fn write(&mut self, handle: u16, v: &[u8]) -> Result<(), Refusal> { let mut q = vec![0x12]; q.extend(handle.to_le_bytes()); q.extend(v); self.ask(&q).map(|_| ()) }
    /// The next notification, or `None` when none came in time.
    pub fn note(&mut self, limit: Duration) -> io::Result<Option<(u16, Vec<u8>)>> {
        let end = Instant::now() + limit;
        loop {
            if let Some(n) = self.notes.pop_front() { return Ok(Some(n)); }
            let Some(left) = end.checked_duration_since(Instant::now()) else { return Ok(None) };
            if let Some(b) = self.receive(left)? { self.aside(&b)?; }
        }
    }
}

#[derive(Debug)]
pub enum Refusal { Code(u8), Broken(Error) }
impl From<Error> for Refusal { fn from(e: Error) -> Self { Refusal::Broken(e) } }
impl std::fmt::Display for Refusal { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { match self { Refusal::Code(c) => write!(f, "refused, code {c}"), Refusal::Broken(e) => e.fmt(f) } } }
