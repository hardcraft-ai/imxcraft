// SPDX-License-Identifier: Apache-2.0
//! How strongly the sensor is heard: asked from the kernel's Bluetooth management socket, dBm.
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

/// `None` when the kernel does not tell: no connection, or a radio that does not measure.
pub fn dbm(address: [u8; 6]) -> Option<i32> {
    #[repr(C)]
    struct Address { family: u16, device: u16, channel: u16 }
    let mut ask = vec![0x31, 0, 0, 0, 7, 0]; // Get Connection Information, controller 0, 7 bytes
    ask.extend(address.iter().rev()); ask.push(2); // LE random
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
            if let Some(a) = answer(&b[..n as usize]) { return a; }
        }
    }
    None
}
/// `Some` once it is the answer to our question.
fn answer(b: &[u8]) -> Option<Option<i32>> {
    match b { [1 | 2, 0, _, _, _, _, 0x31, 0, status, rest @ ..] => Some((*status == 0).then(|| rest.get(7).map(|v| *v as i8 as i32)).flatten().filter(|v| *v != 127)), _ => None }
}

#[cfg(test)]
mod tests {
    use super::answer;
    #[test] fn reads_only_its_own_answer() {
        assert_eq!(answer(&[1, 0, 0, 0, 13, 0, 0x31, 0, 0, 1, 2, 3, 4, 5, 6, 2, 0xc4, 127, 127]), Some(Some(-60)));
        assert_eq!(answer(&[1, 0, 0, 0, 13, 0, 0x31, 0, 0, 1, 2, 3, 4, 5, 6, 2, 127, 127, 127]), Some(None));
        assert_eq!(answer(&[1, 0, 0, 0, 3, 0, 0x31, 0, 2]), Some(None), "not connected");
        assert_eq!(answer(&[0x0b, 0, 0, 0, 0, 0, 0, 0, 0]), None);
    }
}
