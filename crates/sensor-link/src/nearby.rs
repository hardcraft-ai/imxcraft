// SPDX-License-Identifier: Apache-2.0
//! How strongly each sensor is heard, for `pairing::near`. How strong is near is the board's own (`--nearby`): measure it.
//!
//! The kernel gives no strength of every advertisement, so the radio is listened to directly. The kernel does not know of that
//! and could not connect meanwhile: whoever connects first asks for [`Radio::quiet`].
use std::{os::fd::{AsRawFd, FromRawFd, OwnedFd}, sync::{Arc, atomic::{AtomicBool, AtomicU32, Ordering::SeqCst}, mpsc}, time::{Duration, Instant}};

const NAME: &[u8] = b"imxCraft sensor";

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
    #[test] fn reads_reports_of_our_sensors_only() {
        let with = |name: &[u8], dbm: i8| [&[4, 0x3e, 0, 2, 1, 3, 1, 5, 4, 3, 2, 1, 0xc0, name.len() as u8 + 2, name.len() as u8 + 1, 9][..], name, &[dbm as u8]].concat();
        assert_eq!(report(&with(NAME, -23)), Some((A, -23)));
        assert_eq!((report(&with(b"headphones", -23)), report(&with(NAME, 127)), report(&with(NAME, -113))), (None, None, None));
        let b = with(NAME, -23); for n in 0..b.len() { assert_eq!(report(&b[..n]), None); }
    }
}
