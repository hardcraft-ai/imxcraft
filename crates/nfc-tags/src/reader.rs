// SPDX-License-Identifier: Apache-2.0
use crate::netlink::*;
use hub_ipc::PairRequest;
use std::{io::{self, Write}, os::{fd::{AsRawFd, FromRawFd, OwnedFd}, unix::net::UnixStream}, path::Path, thread::sleep, time::{Duration, Instant}};

/// All that a reader can look for: tags of every kind.
const ALL: u32 = 0xfe;
/// A tag that stays is told once; one that was away this long is told again.
const AWAY: Duration = Duration::from_secs(5);

struct Kernel { fd: OwnedFd, nfc: u16, number: u32, found: bool }
impl Kernel {
    fn open() -> io::Result<Kernel> {
        let ok = |r: i32| if r < 0 { Err(io::Error::last_os_error()) } else { Ok(r) };
        let fd = unsafe {
            let fd = OwnedFd::from_raw_fd(ok(libc::socket(libc::AF_NETLINK, libc::SOCK_RAW | libc::SOCK_CLOEXEC, libc::NETLINK_GENERIC))?);
            let mut me: libc::sockaddr_nl = std::mem::zeroed(); me.nl_family = libc::AF_NETLINK as u16;
            ok(libc::bind(fd.as_raw_fd(), (&raw const me).cast(), size_of_val(&me) as u32))?;
            fd
        };
        let mut k = Kernel { fd, nfc: 0, number: 0, found: false };
        let (e, told) = k.ask(CONTROL, GET_FAMILY, &attribute(FAMILY_NAME, b"nfc\0"), ASK)?;
        let none = || io::Error::other(format!("the kernel has no NFC ({e})"));
        let a = attributes(told.first().and_then(|t| t.get(4..)).ok_or_else(none)?);
        k.nfc = find(&a, FAMILY_ID).and_then(|b| Some(u16::from_le_bytes(b.try_into().ok()?))).ok_or_else(none)?;
        for (_, g) in find(&a, GROUPS).map(attributes).unwrap_or_default() {
            if let Some(id) = find(&attributes(g), GROUP_ID).and_then(u32_of) { unsafe { ok(libc::setsockopt(k.fd.as_raw_fd(), libc::SOL_NETLINK, libc::NETLINK_ADD_MEMBERSHIP, (&raw const id).cast(), 4))?; } }
        }
        Ok(k)
    }
    /// What came, within `ms`; -1 waits for as long as it takes. An event among it is remembered.
    fn read(&mut self, ms: i32) -> io::Result<Vec<u8>> {
        let mut p = libc::pollfd { fd: self.fd.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        let mut b = vec![0u8; 65_536];
        let n = unsafe { match libc::poll(&mut p, 1, ms) { 0 => return Err(io::ErrorKind::TimedOut.into()), 1.. => libc::recv(p.fd, b.as_mut_ptr().cast(), b.len(), 0), _ => -1 } };
        if n < 0 { return Err(io::Error::last_os_error()); }
        b.truncate(n as usize);
        self.found |= messages(&b).iter().any(|m| m.kind == self.nfc && m.number == 0 && m.body.first() == Some(&TARGETS_FOUND));
        Ok(b)
    }
    /// The kernel's word, 0 when all went well, and what it told before that.
    fn ask(&mut self, family: u16, command: u8, with: &[u8], flags: u16) -> io::Result<(i32, Vec<Vec<u8>>)> {
        self.number += 1;
        let m = message(family, flags, self.number, command, with);
        if unsafe { libc::send(self.fd.as_raw_fd(), m.as_ptr().cast(), m.len(), 0) } < 0 { return Err(io::Error::last_os_error()); }
        let mut told = vec![];
        loop {
            let b = self.read(3_000)?;
            for m in messages(&b).into_iter().filter(|m| m.number == self.number) {
                match m.kind { ERROR => return Ok((u32_of(m.body).unwrap_or(0) as i32, told)), DONE => return Ok((0, told)), _ => told.push(m.body.to_vec()) }
            }
        }
    }
    fn nfc(&mut self, command: u8, more: &[u8], flags: u16) -> io::Result<(i32, Vec<Vec<u8>>)> { self.ask(self.nfc, command, &[&attribute(DEVICE, &0u32.to_le_bytes()), more].concat(), flags) }
    /// The kernel stops at the first tag, so this is called after each.
    fn look(&mut self) -> io::Result<()> {
        let mut e = 0;
        for _ in 0..10 {
            e = self.nfc(START_POLL, &attribute(PROTOCOLS, &ALL.to_le_bytes()), ASK)?.0;
            if e == 0 { return Ok(()); }
            self.nfc(STOP_POLL, &[], ASK)?;
            sleep(Duration::from_millis(200));
        }
        Err(io::Error::from_raw_os_error(-e))
    }
}
fn tell(uid: String) -> io::Result<()> {
    let mut s = UnixStream::connect(Path::new(hub_ipc::DIR).join(hub_ipc::PAIR))?;
    s.set_write_timeout(Some(Duration::from_secs(1)))?;
    s.write_all(format!("{}\n", serde_json::to_string(&PairRequest::Tag { uid })?).as_bytes())
}
/// Goes on until something fails.
pub fn run() -> io::Error {
    while !Path::new("/sys/class/nfc/nfc0").exists() { sleep(Duration::from_secs(1)); }
    match serve() { Err(e) => e, Ok(never) => match never {} }
}
fn serve() -> io::Result<std::convert::Infallible> {
    let mut k = Kernel::open()?;
    let e = k.nfc(DEV_UP, &[], ASK)?.0;
    if e != 0 && e != -libc::EALREADY { return Err(io::Error::from_raw_os_error(-e)); }
    k.look()?;
    eprintln!("looking for tags");
    let mut last = None::<(String, Instant)>;
    loop {
        while !k.found { k.read(-1)?; }
        k.found = false;
        for (uid, _) in k.nfc(GET_TARGET, &[], LIST)?.1.iter().filter_map(|b| tag(b)) {
            let new = last.as_ref().is_none_or(|(u, t)| *u != uid || t.elapsed() > AWAY);
            last = Some((uid.clone(), Instant::now()));
            if new { eprintln!("a tag"); if let Err(e) = tell(uid) { eprintln!("sensor-link does not answer: {e}"); } }
        }
        sleep(Duration::from_millis(500));
        k.look()?;
    }
}
