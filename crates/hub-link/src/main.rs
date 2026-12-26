// SPDX-License-Identifier: Apache-2.0
//! hub-link – passes hubd's `view.sock` on over a WebSocket, line by line as it comes. IMX_URL is the server, for example
//! wss://example.org/ingest, and IMX_TOKEN this board's own secret there. Nothing that the server sends is acted on.
//! What is measured while the network is away is not sent afterwards: the screen on the board is the one that counts.
use std::{io::{ErrorKind, Read}, net::TcpStream, os::{fd::{AsRawFd, RawFd}, unix::net::UnixStream}, time::{Duration, Instant}};
use tungstenite::{Error, Message, WebSocket, client::IntoClientRequest, protocol::WebSocketConfig, stream::MaybeTlsStream};

/// More than this waiting in a slow network: messages are left out instead of coming late.
const WAITING: usize = 48 * 1024;
const VIEW: &str = "/run/imxcraft/view.sock";

fn tcp(s: &MaybeTlsStream<TcpStream>) -> &TcpStream { match s { MaybeTlsStream::Plain(t) => t, MaybeTlsStream::Rustls(t) => &t.sock, _ => unreachable!("no other TLS is built in") } }
fn ready(fds: [(RawFd, i16); 2], ms: i32) -> [bool; 2] {
    let mut p = fds.map(|(fd, events)| libc::pollfd { fd, events, revents: 0 });
    unsafe { libc::poll(p.as_mut_ptr(), 2, ms) };
    p.map(|p| p.revents != 0)
}
fn again(e: Error) -> Result<(), Error> { match e { Error::Io(e) if e.kind() == ErrorKind::WouldBlock => Ok(()), e => Err(e) } }

struct Lines { from: UnixStream, buf: Vec<u8> }
impl Lines {
    /// Whole lines that have come; `Err` when hubd is gone.
    fn take(&mut self) -> std::io::Result<Vec<String>> {
        let mut b = [0; 16384];
        loop { match self.from.read(&mut b) { Ok(0) => return Err(ErrorKind::UnexpectedEof.into()), Ok(n) => self.buf.extend(&b[..n]), Err(e) if e.kind() == ErrorKind::WouldBlock => break, Err(e) => return Err(e) } }
        let Some(end) = self.buf.iter().rposition(|c| *c == b'\n') else { return Ok(vec![]) };
        let rest = self.buf.split_off(end + 1);
        let whole = std::mem::replace(&mut self.buf, rest);
        Ok(String::from_utf8_lossy(&whole).lines().map(str::to_string).collect())
    }
}

fn pass(ws: &mut WebSocket<MaybeTlsStream<TcpStream>>) -> Result<(), Box<dyn std::error::Error>> {
    let from = UnixStream::connect(VIEW)?;
    from.set_nonblocking(true)?;
    let (hub, net) = (from.as_raw_fd(), tcp(ws.get_ref()).as_raw_fd());
    let mut lines = Lines { from, buf: vec![] };
    let (mut heard, mut left_out, mut waiting) = (Instant::now(), 0u32, false);
    loop {
        let [from_hub, _] = ready([(hub, libc::POLLIN), (net, libc::POLLIN | if waiting { libc::POLLOUT } else { 0 })], 1_000);
        if from_hub { for l in lines.take()? {
            match ws.write(Message::text(l)) { Ok(()) => {} Err(Error::WriteBufferFull(_)) => left_out += 1, Err(e) => again(e)? }
        } }
        waiting = match ws.flush() { Ok(()) => false, Err(e) => { again(e)?; true } };
        // pings are answered by reading; the server sends one every other second
        loop { match ws.read() { Ok(Message::Close(_)) => return Err("closed by the server".into()), Ok(_) => heard = Instant::now(), Err(e) => { again(e)?; break } } }
        if left_out > 0 && !waiting { eprintln!("slow network: {} messages left out", std::mem::take(&mut left_out)); }
        if heard.elapsed() > Duration::from_secs(8) { return Err("the server is silent".into()); }
    }
}

#[allow(deprecated)] // ring has no post-quantum key exchange, but it builds for Armv7 with nothing but clang
fn cryptography() { let _ = rustls::crypto::ring::default_provider().install_default(); }

fn main() {
    let get = |n: &str| std::env::var(n).unwrap_or_else(|_| panic!("{n} is not set"));
    let (url, token) = (get("IMX_URL"), get("IMX_TOKEN"));
    cryptography();
    let mut said = String::new();
    loop {
        let r = (|| -> Result<(), Box<dyn std::error::Error>> {
            let mut q = url.as_str().into_client_request()?;
            q.headers_mut().insert("authorization", format!("Bearer {token}").parse()?);
            let config = WebSocketConfig::default().write_buffer_size(0).max_write_buffer_size(WAITING);
            let (mut ws, _) = tungstenite::client::connect_with_config(q, Some(config), 0)?;
            tcp(ws.get_ref()).set_nodelay(true)?;
            tcp(ws.get_ref()).set_nonblocking(true)?;
            eprintln!("connected");
            pass(&mut ws)
        })();
        // the same trouble is told once
        if let Err(e) = r { let e = e.to_string(); if e != said { eprintln!("{e}"); said = e; } }
        std::thread::sleep(Duration::from_secs(2));
    }
}

#[cfg(test)]
mod tests {
    /// Without a chosen provider the first wss:// address ends the program.
    #[allow(deprecated)]
    #[test] fn tls_can_be_set_up() {
        super::cryptography();
        let _ = rustls::ClientConfig::builder().with_root_certificates(rustls::RootCertStore::empty()).with_no_client_auth();
    }
}
