// SPDX-License-Identifier: Apache-2.0
//! The kernel's Bluetooth management socket: how strongly the sensor is heard, and letting it go at once.
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

/// dBm. `None` when the kernel does not tell: no connection, or a radio that does not measure.
pub fn dbm(address: [u8; 6]) -> Option<i32> { signal(&ask(0x31, address, &[])?) } // Get Connection Information
/// Ends the link now. Closing the socket leaves it up for two seconds more, and so does BlueZ when it forgets a device:
/// the sensor would go on sending to nobody, and no other hub would find it.
pub fn disconnect(address: [u8; 6]) -> bool { ask(0x14, address, &[]).is_some_and(|a| a[0] == 0) }
/// The kernel forgets the key of the last session, and a link that is still up. The sensor keeps no key, so with an old one it
/// ends every link at once. BlueZ removes a device it knows, but after the radio has been started again it may not know this
/// one while the kernel still has the key: the hub then never got its sensor back.
pub fn unpair(address: [u8; 6]) { ask(0x1b, address, &[1]); }

/// The answer from its status byte on.
fn ask(command: u8, address: [u8; 6], more: &[u8]) -> Option<Vec<u8>> {
    #[repr(C)]
    struct Address { family: u16, device: u16, channel: u16 }
    let mut ask = vec![command, 0, 0, 0, 7 + more.len() as u8, 0]; // controller 0
    ask.extend(address.iter().rev()); ask.push(2); ask.extend(more); // LE random
    unsafe {
        let fd = libc::socket(31, libc::SOCK_RAW, 1);
        if fd < 0 { return None; }
        let fd = OwnedFd::from_raw_fd(fd);
        let control = Address { family: 31, device: 0xffff, channel: 3 };
        if libc::bind(fd.as_raw_fd(), (&raw const control).cast(), size_of::<Address>() as u32) < 0 || libc::send(fd.as_raw_fd(), ask.as_ptr().cast(), ask.len(), 0) < 0 { return None; }
        for _ in 0..20 { // other events may come between
            let mut p = libc::pollfd { fd: fd.as_raw_fd(), events: libc::POLLIN, revents: 0 };
            if libc::poll(&mut p, 1, 300) <= 0 { return None; }
            let mut b = [0u8; 256];
            let n = libc::recv(fd.as_raw_fd(), b.as_mut_ptr().cast(), b.len(), 0);
            if n < 0 { return None; }
            if let Some(a) = answer(command, &b[..n as usize]) { return Some(a.to_vec()); }
        }
    }
    None
}
/// `Some` once it is the answer to our question; never empty.
fn answer(command: u8, b: &[u8]) -> Option<&[u8]> {
    match b { [1 | 2, 0, _, _, _, _, c, 0, rest @ ..] if *c == command && !rest.is_empty() => Some(rest), _ => None }
}
fn signal(answer: &[u8]) -> Option<i32> {
    match answer { [0, rest @ ..] => rest.get(7).map(|v| *v as i8 as i32).filter(|v| *v != 127), _ => None }
}

#[cfg(test)]
mod tests {
    use super::{answer, signal};
    #[test] fn reads_only_its_own_answer() {
        let told = |b: &[u8]| answer(0x31, b).map(signal);
        assert_eq!(told(&[1, 0, 0, 0, 13, 0, 0x31, 0, 0, 1, 2, 3, 4, 5, 6, 2, 0xc4, 127, 127]), Some(Some(-60)));
        assert_eq!(told(&[1, 0, 0, 0, 13, 0, 0x31, 0, 0, 1, 2, 3, 4, 5, 6, 2, 127, 127, 127]), Some(None));
        assert_eq!(told(&[1, 0, 0, 0, 3, 0, 0x31, 0, 2]), Some(None), "not connected");
        assert_eq!(told(&[0x0b, 0, 0, 0, 0, 0, 0, 0, 0]), None);
        assert_eq!(told(&[1, 0, 0, 0, 10, 0, 0x14, 0, 0, 1, 2, 3, 4, 5, 6, 2]), None, "another command's");
    }
}
