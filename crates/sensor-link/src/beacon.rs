// SPDX-License-Identifier: Apache-2.0
//! The hub tells of itself: a small advertisement that nobody can connect to. The kernel sends it and keeps it going between
//! its own work on the radio, so it is asked for through the kernel's own management socket, not past it.
use sensor_proto::air::{AboutHub, Hub};
use std::{io, os::fd::{AsRawFd, FromRawFd, OwnedFd}, time::{Duration, Instant}};

/// Once in a while also when nothing has changed: the radio may have been started again.
const AGAIN: Duration = Duration::from_secs(60);
/// Our own among the kernel's few places for advertisements.
const PLACE: u8 = 1;
const ADD: u16 = 0x003e;
const DEFAULTS: u16 = 0x004c;

#[repr(C)] struct Address { family: u16, device: u16, channel: u16 }
fn socket(channel: u16, device: u16) -> io::Result<OwnedFd> {
    let ok = |r: i32| if r < 0 { Err(io::Error::last_os_error()) } else { Ok(r) };
    unsafe {
        let fd = OwnedFd::from_raw_fd(ok(libc::socket(31, libc::SOCK_RAW | libc::SOCK_CLOEXEC, 1))?);
        let to = Address { family: 31, device, channel };
        ok(libc::bind(fd.as_raw_fd(), (&raw const to).cast(), size_of::<Address>() as u32))?;
        Ok(fd)
    }
}
/// The end of the radio's address.
pub fn me() -> io::Result<Hub> {
    const NONE: u16 = 0xffff;
    let fd = socket(0, NONE)?;
    let mut info = [0u8; 256]; // struct hci_dev_info: number, name of 8, address of 6 with its end first, and more
    if unsafe { libc::ioctl(fd.as_raw_fd(), 0x800448d3u32 as _, info.as_mut_ptr()) } < 0 { return Err(io::Error::last_os_error()); }
    Ok([info[12], info[11], info[10]])
}

/// Low energy with secure connections only, then power. In this order: the kernel takes the first ones only from a radio that is off
/// or already so, and low energy has to be there before classic Bluetooth can go.
const START: [(u16, &str); 4] = [(0x000d, "low energy"), (0x002a, "classic Bluetooth off"), (0x002d, "secure connections"), (0x0005, "power")];
fn switch(command: u16) -> [u8; 7] { let c = command.to_le_bytes(); [c[0], c[1], 0, 0, 1, 0, (command != 0x002a) as u8] }
/// Starts the radio on a board that has no bluetoothd (`--own-radio`). What is not started cannot be attacked: classic Bluetooth stays off.
pub fn start(limit: Duration) {
    let began = Instant::now();
    loop {
        // power takes seconds: the radio gets its program then
        let failed = match socket(3, 0xffff) { Ok(fd) => START.iter().find_map(|(c, what)| ask_for(&fd, &switch(*c), 10_000).filter(|s| *s == 0).is_none().then_some(*what)), Err(_) => Some("no Bluetooth in the kernel") };
        match failed {
            None => return eprintln!("the radio started in {:.1} s", began.elapsed().as_secs_f32()),
            Some(what) if began.elapsed() > limit => return eprintln!("the radio did not start: {what}"),
            _ => std::thread::sleep(Duration::from_millis(200)),
        }
    }
}

fn add(data: &[u8]) -> Vec<u8> {
    let mut p = vec![PLACE, 0, 0, 0, 0, 0, 0, 0, 0, data.len() as u8, 0]; // no flags: not to be connected to; for as long as it is wanted
    p.extend(data);
    [&ADD.to_le_bytes()[..], &0u16.to_le_bytes(), &(p.len() as u16).to_le_bytes(), &p].concat()
}
/// Sends a command and gives the status of its answer.
fn ask(fd: &OwnedFd, m: &[u8]) -> Option<u8> { ask_for(fd, m, 50) }
/// `ms`: how long each of the messages that come before the answer may take.
fn ask_for(fd: &OwnedFd, m: &[u8], ms: i32) -> Option<u8> {
    // the answers, and whatever else the kernel tells there, are read away
    let mut b = [0u8; 512];
    let mut read = |wait| { let mut p = libc::pollfd { fd: fd.as_raw_fd(), events: libc::POLLIN, revents: 0 }; if unsafe { libc::poll(&mut p, 1, wait) } <= 0 { return None; } let n = unsafe { libc::recv(fd.as_raw_fd(), b.as_mut_ptr().cast(), b.len(), 0) }; (n > 0).then(|| b[..n as usize].to_vec()) };
    while read(0).is_some() {}
    let sent = unsafe { libc::send(fd.as_raw_fd(), m.as_ptr().cast(), m.len(), 0) } == m.len() as isize;
    if sent { (0..8).find_map(|_| answer(&read(ms)?, [m[0], m[1]])) } else { None }
}
/// Every 250 ms, not the kernel's 1.28 s: another hub is to find out quickly that it was brought beside this one.
fn often() -> Vec<u8> {
    const EVERY: [u8; 2] = 400u16.to_le_bytes(); // of 0.625 ms
    let p = [&[0x0a, 0, 2][..], &EVERY, &[0x0b, 0, 2], &EVERY].concat();
    [&DEFAULTS.to_le_bytes()[..], &0u16.to_le_bytes(), &(p.len() as u16).to_le_bytes(), &p].concat()
}
#[derive(Default)]
pub struct Beacon { fd: Option<OwnedFd>, last: Option<(Vec<u8>, Instant)>, told: bool }
impl Beacon {
    pub fn say(&mut self, a: &AboutHub) {
        let data = a.packet().to_vec();
        if self.last.as_ref().is_some_and(|(d, t)| *d == data && t.elapsed() < AGAIN) { return; }
        if self.fd.is_none() { self.fd = socket(3, 0xffff).ok(); }
        let Some(fd) = &self.fd else { return };
        let m = add(&data);
        // before the first: how often. A kernel that does not know it keeps its own.
        if self.last.is_none() && let Some(s) = ask(fd, &often()).filter(|s| *s != 0) { eprintln!("the hub's advertisement stays slow, status {s}"); }
        let answer = ask(fd, &m);
        if answer.is_some_and(|a| a != 0) && !std::mem::replace(&mut self.told, true) { eprintln!("the hub's own advertisement was refused, status {}", answer.unwrap_or(0)); }
        self.last = Some((data, Instant::now()));
    }
}
/// The status in the kernel's answer to the command `to`; none: it is about something else.
fn answer(b: &[u8], to: [u8; 2]) -> Option<u8> { match b { [1 | 2, 0, _, _, _, _, a, c, status, ..] if [*a, *c] == to => Some(*status), _ => None } }

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn starts_low_energy_only() {
        assert_eq!(START.map(|(c, _)| switch(c)), [[0x0d, 0, 0, 0, 1, 0, 1], [0x2a, 0, 0, 0, 1, 0, 0], [0x2d, 0, 0, 0, 1, 0, 1], [5, 0, 0, 0, 1, 0, 1]]);
    }
    #[test] fn asks_as_the_kernel_reads() {
        let d = AboutHub { id: [1, 2, 3], ..Default::default() }.packet();
        let m = add(&d);
        assert_eq!(&m[..6], &[0x3e, 0, 0, 0, 11 + d.len() as u8, 0]);
        assert_eq!((m[6], m[15] as usize, m[16], &m[17..]), (PLACE, d.len(), 0, &d[..]));
        assert_eq!([answer(&[1, 0, 0, 0, 4, 0, 0x3e, 0, 0, 1], ADD.to_le_bytes()), answer(&[2, 0, 0, 0, 3, 0, 0x3e, 0, 13], ADD.to_le_bytes()), answer(&[0x0b, 0, 0, 0], ADD.to_le_bytes()), answer(&[1, 0, 0, 0, 4, 0, 0x3f, 0, 0], ADD.to_le_bytes())], [Some(0), Some(13), None, None]);
    }
}
