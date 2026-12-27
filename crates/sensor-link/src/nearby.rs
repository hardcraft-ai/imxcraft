// SPDX-License-Identifier: Apache-2.0
//! A sensor held against the hub: its advertisements come so strong that nothing a metre away does, and the person is asked
//! whether to pair it. How strong is the board's own (`--nearby`): measure it. It is a convenience, not a proof: the strength
//! only chooses which sensor to ask about; the person answers, and the sensor's key decides.
//!
//! The kernel gives no strength of every advertisement, so the radio is listened to directly. The kernel does not know of that
//! and could not connect meanwhile: whoever connects first asks for [`Radio::quiet`].
use std::{collections::HashMap, os::fd::{AsRawFd, FromRawFd, OwnedFd}, sync::{Arc, atomic::{AtomicBool, AtomicU32, Ordering::SeqCst}, mpsc}, time::{Duration, Instant}};

/// This much weaker than near is away: only from there can the sensor come near again.
const AWAY: i32 = 7;
const NAME: &[u8] = b"imxCraft sensor";

struct Heard { last: Vec<(Instant, i32)>, armed: bool }
/// Tells once when a sensor comes near.
pub struct Ear { near: i32, sensors: HashMap<[u8; 6], Heard> }
impl Ear {
    pub fn new(near: i32) -> Ear { Ear { near, sensors: HashMap::new() } }
    fn of(&mut self, a: [u8; 6]) -> &mut Heard { self.sensors.entry(a).or_insert(Heard { last: vec![], armed: true }) }
    /// True when it has just come near: two strong ones one after another within two seconds.
    pub fn hear(&mut self, a: [u8; 6], dbm: i32, now: Instant) -> bool {
        if self.sensors.len() >= 32 && !self.sensors.contains_key(&a) { self.sensors.retain(|_, h| h.last.last().is_some_and(|l| now - l.0 < Duration::from_secs(60))); if self.sensors.len() >= 32 { return false; } }
        let near = self.near;
        let h = self.of(a);
        h.last.retain(|l| now - l.0 < Duration::from_secs(2));
        h.last.push((now, dbm));
        let n = h.last.len();
        if n >= 3 && h.last[n - 3..].iter().all(|l| l.1 <= near - AWAY) { h.armed = true; }
        let come = h.armed && n >= 2 && h.last[n - 2..].iter().all(|l| l.1 >= near);
        if come { h.armed = false; }
        come
    }
    /// It stays where it is, but nothing is asked before it has been away: it was just let go, or refused.
    pub fn leave(&mut self, a: [u8; 6]) { self.of(a).armed = false; }
}

/// Address and strength in an advertising report of one of our sensors.
fn report(b: &[u8]) -> Option<([u8; 6], i32)> {
    let [4, 0x3e, _, 2, 1, _, 1, rest @ ..] = b else { return None };
    let (address, rest) = rest.split_at_checked(6)?;
    let (len, rest) = rest.split_first()?;
    let (data, rest) = rest.split_at_checked(*len as usize)?;
    if !data.windows(NAME.len()).any(|w| w == NAME) { return None; }
    let mut a: [u8; 6] = address.try_into().ok()?; a.reverse();
    let dbm = *rest.first()? as i8 as i32;
    // 127: not known; the radio gives -113 now and then for what it heard well
    (dbm < 20 && dbm > -110).then_some((a, dbm))
}

#[derive(Default)]
pub struct Radio { busy: AtomicU32, silent: AtomicBool }
pub struct Quiet<'a>(&'a Radio);
impl Radio {
    /// The kernel has the radio for as long as this is kept.
    pub fn quiet(&self) -> Quiet<'_> {
        self.busy.fetch_add(1, SeqCst);
        for _ in 0..60 { if self.silent.load(SeqCst) { break; } std::thread::sleep(Duration::from_millis(5)); }
        Quiet(self)
    }
}
impl Drop for Quiet<'_> { fn drop(&mut self) { self.0.busy.fetch_sub(1, SeqCst); } }

/// Without listening the radio is always the kernel's.
pub fn off() -> Arc<Radio> { Arc::new(Radio { silent: true.into(), ..Default::default() }) }
pub fn listen() -> std::io::Result<(Arc<Radio>, mpsc::Receiver<([u8; 6], i32)>)> {
    let fd = open()?;
    let radio = Arc::new(Radio { silent: true.into(), ..Default::default() });
    let (tell, heard) = mpsc::channel();
    let r = radio.clone();
    std::thread::spawn(move || {
        let command = |op: u16, b: &[u8]| {
            let p = [&[1, op as u8, (op >> 8) as u8, b.len() as u8][..], b].concat();
            unsafe { libc::send(fd.as_raw_fd(), p.as_ptr().cast(), p.len(), 0) };
            std::thread::sleep(Duration::from_millis(10));
        };
        let (mut on, mut last) = (false, Instant::now());
        command(0x200c, &[0, 0]); // whatever an earlier run left on
        loop {
            if r.busy.load(SeqCst) > 0 {
                if on { command(0x200c, &[0, 0]); on = false; }
                r.silent.store(true, SeqCst);
                std::thread::sleep(Duration::from_millis(5));
                continue;
            }
            // something else may have stopped the radio; there is nearly always somebody to hear
            if !on || last.elapsed() > Duration::from_secs(3) {
                r.silent.store(false, SeqCst);
                if r.busy.load(SeqCst) > 0 { continue; }
                command(0x200c, &[0, 0]);
                command(0x200b, &[0, 0x60, 0, 0x30, 0, 0, 0]); // passive, 30 ms of every 60: Wi-Fi has the same antenna
                command(0x200c, &[1, 0]); // each one, also when heard before
                (on, last) = (true, Instant::now());
            }
            let mut p = libc::pollfd { fd: fd.as_raw_fd(), events: libc::POLLIN, revents: 0 };
            if unsafe { libc::poll(&mut p, 1, 20) } <= 0 { continue; }
            let mut b = [0u8; 300];
            let n = unsafe { libc::recv(fd.as_raw_fd(), b.as_mut_ptr().cast(), b.len(), 0) };
            if n <= 0 { std::thread::sleep(Duration::from_millis(200)); continue; }
            let b = &b[..n as usize];
            if matches!(b, [4, 0x3e, _, 2, ..]) { last = Instant::now(); }
            if let Some(h) = report(b) && tell.send(h).is_err() { command(0x200c, &[0, 0]); return; }
        }
    });
    Ok((radio, heard))
}
fn open() -> std::io::Result<OwnedFd> {
    #[repr(C)] struct Address { family: u16, device: u16, channel: u16 }
    #[repr(C)] struct Filter { kinds: u32, events: [u32; 2], opcode: u16 }
    let ok = |r: i32| if r < 0 { Err(std::io::Error::last_os_error()) } else { Ok(r) };
    unsafe {
        let fd = OwnedFd::from_raw_fd(ok(libc::socket(31, libc::SOCK_RAW, 1))?);
        ok(libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC))?;
        let to = Address { family: 31, device: 0, channel: 0 };
        ok(libc::bind(fd.as_raw_fd(), (&raw const to).cast(), size_of::<Address>() as u32))?;
        let only = Filter { kinds: 1 << 4, events: [0, 1 << (0x3e - 32)], opcode: 0 };
        ok(libc::setsockopt(fd.as_raw_fd(), 0, 2, (&raw const only).cast(), size_of::<Filter>() as u32))?;
        Ok(fd)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const A: [u8; 6] = [0xc0, 1, 2, 3, 4, 5];
    #[test] fn asks_once_when_a_sensor_comes_near() {
        let (mut e, t) = (Ear::new(-35), Instant::now());
        // what was measured: 1 m, 10 cm, against the hub, away
        let run = [-51, -58, -48, -42, -41, -40, -32, -24, -23, -22, -44, -23, -24, -36, -31, -30, -45, -52, -50, -23, -22];
        let asked: Vec<usize> = run.iter().enumerate().filter(|(i, d)| e.hear(A, **d, t + Duration::from_millis(300 * *i as u64))).map(|(i, _)| i).collect();
        assert_eq!(asked, [7, 20], "and again only after it has been away");
    }
    #[test] fn one_strong_or_old_one_is_not_near_and_a_sensor_let_go_is_left_alone() {
        let (mut e, t) = (Ear::new(-35), Instant::now());
        let at = |s| t + Duration::from_secs(s);
        assert!(!e.hear(A, -20, at(0)) && !e.hear(A, -20, at(3)) && !e.hear([9; 6], -20, at(3)));
        e.leave(A);
        for s in 4..20 { assert!(!e.hear(A, -20, at(s))); }
    }
    #[test] fn reads_reports_of_our_sensors_only() {
        let with = |name: &[u8], dbm: i8| [&[4, 0x3e, 0, 2, 1, 3, 1, 5, 4, 3, 2, 1, 0xc0, name.len() as u8 + 2, name.len() as u8 + 1, 9][..], name, &[dbm as u8]].concat();
        assert_eq!(report(&with(NAME, -23)), Some((A, -23)));
        assert_eq!((report(&with(b"headphones", -23)), report(&with(NAME, 127)), report(&with(NAME, -113))), (None, None, None));
        let b = with(NAME, -23); for n in 0..b.len() { assert_eq!(report(&b[..n]), None); }
    }
}
