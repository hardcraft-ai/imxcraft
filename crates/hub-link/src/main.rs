// SPDX-License-Identifier: Apache-2.0
//! hub-link – passes hubd's `view.sock` on over a WebSocket, line by line as it comes while somebody watches, once a second
//! when nobody does, and hardly at all while the hub has no sensor and rests. IMX_URL is the server, for example
//! wss://example.org/ingest, and IMX_TOKEN this board's own secret there. What the server sends is not acted on here: short lines go
//! to sensor-link's `handover.sock`, which believes them only with a proof made from the sensor's label.
//! What is measured while the network is away is not sent afterwards: the screen on the board is the one that counts.
mod quantum;
use std::{io::{ErrorKind, Read, Write}, net::TcpStream, os::{fd::{AsRawFd, RawFd}, unix::net::UnixStream}, time::{Duration, Instant}};
use tungstenite::{Error, Message, WebSocket, client::IntoClientRequest, protocol::WebSocketConfig, stream::MaybeTlsStream};

/// More than this waiting in a slow network: messages are left out instead of coming late.
const WAITING: usize = 48 * 1024;
const VIEW: &str = "/run/imxcraft/view.sock";
/// There while sensor-link runs.
const HANDOVER: &str = "/run/imxcraft/handover.sock";
/// There while the server is heard, and written again every few seconds: one older than ten seconds tells nothing. For a lamp or a
/// mark of the board's own.
const SERVER: &str = "/run/imxcraft/server.json";
fn tell_up() { let part = format!("{SERVER}.part"); let _ = std::fs::write(&part, "{\"up\":true}\n").and_then(|_| std::fs::rename(&part, SERVER)); }
const LONGEST: usize = 512;
/// With no page open at the server (the last byte of its ping says so) the lines go in one burst this often, and the radio
/// sleeps in between: a line every 16 ms kept a Wi-Fi chip awake for good, a tenth of a watt on a board that runs on a battery.
const QUIET: Duration = Duration::from_millis(1_000);
/// A hub without a sensor has nothing to tell: its newest state goes this often, for the server to know that it is there, and more
/// often while somebody looks. The server's ping comes after what the hub sends, so the network is as quiet the other way.
const REST: Duration = Duration::from_secs(30);
const REST_WATCHED: Duration = Duration::from_secs(2);
/// The server is taken for gone after this long without a word from it.
const SILENT: Duration = Duration::from_secs(8);
const SILENT_AT_REST: Duration = Duration::from_secs(75);
fn is_state(l: &str) -> bool { l.starts_with(r#"{"t":"state""#) }
/// No sensor and no alarm.
fn rests(state: &str) -> bool { state.contains(r#""source":"none""#) && state.contains(r#""alerts":[]"#) }
/// How long what has come may wait before it is sent.
fn wait(resting: bool, watched: bool) -> Duration { match (resting, watched) { (true, false) => REST, (true, true) => REST_WATCHED, (false, true) => Duration::ZERO, (false, false) => QUIET } }

fn tcp(s: &MaybeTlsStream<TcpStream>) -> &TcpStream { match s { MaybeTlsStream::Plain(t) => t, MaybeTlsStream::Rustls(t) => &t.sock, _ => unreachable!("no other TLS is built in") } }
/// A negative descriptor is never ready.
fn ready(fds: [(RawFd, i16); 3], ms: i32) -> [bool; 3] {
    let mut p = fds.map(|(fd, events)| libc::pollfd { fd, events, revents: 0 });
    unsafe { libc::poll(p.as_mut_ptr(), 3, ms) };
    p.map(|p| p.revents != 0)
}
fn again(e: Error) -> Result<(), Error> { match e { Error::Io(e) if e.kind() == ErrorKind::WouldBlock => Ok(()), e => Err(e) } }

struct Lines { from: UnixStream, buf: Vec<u8> }
impl Lines {
    fn open(path: &str) -> std::io::Result<Lines> { let from = UnixStream::connect(path)?; from.set_nonblocking(true)?; Ok(Lines { from, buf: vec![] }) }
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
    let mut lines = Lines::open(VIEW)?;
    let (hub, net) = (lines.from.as_raw_fd(), tcp(ws.get_ref()).as_raw_fd());
    let (mut aside, mut tried) = (Lines::open(HANDOVER).ok(), Instant::now());
    let (mut heard, mut left_out, mut waiting) = (Instant::now(), 0u32, false);
    // somebody watches until the server says otherwise: an older server never says
    let (mut watched, mut sent, mut kept) = (true, Instant::now(), Vec::<String>::new());
    let (mut told, mut resting) = (None::<Instant>, false);
    loop {
        if aside.is_none() && tried.elapsed() > Duration::from_secs(2) { (aside, tried) = (Lines::open(HANDOVER).ok(), Instant::now()); }
        let [from_hub, _, from_aside] = ready([(hub, libc::POLLIN), (net, libc::POLLIN | if waiting { libc::POLLOUT } else { 0 }), (aside.as_ref().map_or(-1, |a| a.from.as_raw_fd()), libc::POLLIN)], if kept.is_empty() { 1_000 } else { wait(resting, watched).saturating_sub(sent.elapsed()).as_millis().min(1_000) as i32 });
        if from_aside && let Some(a) = &mut aside { match a.take() {
            Ok(all) => for l in all.into_iter().filter(|l| l.len() <= LONGEST) { match ws.write(Message::text(l)) { Ok(()) | Err(Error::WriteBufferFull(_)) => {} Err(e) => again(e)? } },
            Err(_) => aside = None,
        } }
        let mut turned = false;
        if from_hub { for l in lines.take()? {
            if is_state(&l) {
                let now = rests(&l);
                // a sensor came or went: told at once, and the server is listened for as often as it speaks from now on
                if now != resting { (resting, turned, heard) = (now, true, Instant::now()); }
                // only the newest state is worth sending
                if resting { kept.retain(|k| !is_state(k)); }
            }
            kept.push(l);
        } }
        if !kept.is_empty() && (turned || sent.elapsed() >= wait(resting, watched)) {
            for l in kept.drain(..) { match ws.write(Message::text(l)) { Ok(()) => {} Err(Error::WriteBufferFull(_)) => left_out += 1, Err(e) => again(e)? } }
            sent = Instant::now();
        }
        waiting = match ws.flush() { Ok(()) => false, Err(e) => { again(e)?; true } };
        // pings are answered by reading; the server sends one every other second
        loop { match ws.read() { Ok(Message::Close(_)) => return Err("closed by the server".into()), Ok(m) => {
            heard = Instant::now();
            if let Message::Ping(p) = &m && let (1 | 9, Some(w)) = (p.len(), p.last()) { watched = *w != 0; }
            if let (Message::Text(t), Some(a)) = (&m, &mut aside) && t.len() <= LONGEST && !t.contains('\n') && a.from.write_all(format!("{t}\n").as_bytes()).is_err() { aside = None; }
        } Err(e) => { again(e)?; break } } }
        if told.is_none_or(|t| t.elapsed() >= Duration::from_secs(3)) && heard.elapsed() < if resting { SILENT_AT_REST } else { Duration::from_secs(3) } { tell_up(); told = Some(Instant::now()); }
        if left_out > 0 && !waiting { eprintln!("slow network: {} messages left out", std::mem::take(&mut left_out)); }
        if heard.elapsed() > if resting { SILENT_AT_REST } else { SILENT } { return Err("the server is silent".into()); }
    }
}

fn cryptography() { let _ = quantum::provider().install_default(); }
/// How the key was agreed on: to be seen in the log, as a server may not know the newest way.
fn agreed(s: &MaybeTlsStream<TcpStream>) -> String { match s { MaybeTlsStream::Rustls(t) => t.conn.negotiated_key_exchange_group().map_or("?".into(), |g| format!("{:?}", g.name())), _ => "no encryption".into() } }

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
            eprintln!("connected, {}", agreed(ws.get_ref()));
            pass(&mut ws)
        })();
        let _ = std::fs::remove_file(SERVER);
        // the same trouble is told once
        if let Err(e) = r { let e = e.to_string(); if e != said { eprintln!("{e}"); said = e; } }
        std::thread::sleep(Duration::from_secs(2));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// The words that are looked for are those that hubd writes.
    #[test] fn a_hub_without_a_sensor_or_an_alarm_rests() {
        use hub_ipc::{Alert, FromHub, State};
        let line = |source: &str, alerts| serde_json::to_string(&FromHub::State(State { source: source.into(), alerts, ..Default::default() })).unwrap();
        let (none, live, alarm) = (line("none", vec![]), line("live", vec![]), line("none", vec![Alert::default()]));
        assert!([&none, &live, &alarm].iter().all(|l| is_state(l)));
        assert_eq!([rests(&none), rests(&live), rests(&alarm)], [true, false, false]);
        assert!(!is_state(&serde_json::to_string(&FromHub::Refused { why: "x".into() }).unwrap()));
        assert_eq!([wait(true, false), wait(true, true), wait(false, true), wait(false, false)], [REST, REST_WATCHED, Duration::ZERO, QUIET]);
        assert!(SILENT_AT_REST > 2 * REST && SILENT > 2 * REST_WATCHED);
    }
    /// Without a chosen provider the first wss:// address ends the program.
    #[allow(deprecated)]
    #[test] fn tls_can_be_set_up() {
        super::cryptography();
        let _ = rustls::ClientConfig::builder().with_root_certificates(rustls::RootCertStore::empty()).with_no_client_auth();
    }
}
