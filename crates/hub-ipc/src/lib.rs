//! Protocol of `hubd`. Two sockets with different rights, both under `/run/imxcraft/`:
//! `ui.sock` is the person at the device; `agent.sock` may read, and start simulator scenarios, nothing else.
use serde::{Deserialize, Serialize};
use std::{io::{self, Read, Write}, os::unix::net::UnixStream};

pub const DIR: &str = "/run/imxcraft";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum FromHub {
    State(State),
    /// Samples 0..1000. A jump in `seq` is a gap.
    Wave { kind: String, start_ms: u64, period_us: u32, seq: u32, samples: Vec<u16> },
    Refused { why: String },
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct State {
    /// Hub time, and the same moment on `CLOCK_MONOTONIC`.
    pub now_ms: u64, pub mono_ms: u64,
    /// `sim`, `replay` or `live`; set by the source, never by a user interface (MOD-04).
    pub source: String, pub source_version: String, pub hub_version: String,
    pub scenario: Option<String>, pub link: bool,
    pub values: Vec<Value>, pub alerts: Vec<Alert>,
    pub sound: Option<String>, pub lamp: Option<String>, pub lamp_flashing: bool,
    pub audio_pause_left_s: Option<u32>,
}
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Value {
    pub name: String, pub unit: String, pub mdc: Option<u32>,
    /// `not_measured`, `valid`, `questionable`, `stale`, `sensor_off`, `invalid` or `too_old`. Only the first
    /// three after `not_measured` come with a value.
    pub status: String, pub value: Option<f32>, pub age_ms: Option<u64>,
    pub low: Option<f32>, pub high: Option<f32>,
}
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Alert {
    pub id: u16, pub priority: String, pub technical: bool,
    /// `active`, `acknowledged` or `latched`.
    pub phase: String, pub since_ms: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ToHub { Alive, Acknowledge { id: u16 }, PauseAudio, ResumeAudio, Scenario { id: String } }

/// One end of a connection; never blocks.
pub struct Peer { s: UnixStream, buf: Vec<u8>, pub open: bool }
impl Peer {
    pub fn new(s: UnixStream) -> io::Result<Peer> { s.set_nonblocking(true)?; Ok(Peer { s, buf: vec![], open: true }) }
    pub fn connect(name: &str) -> io::Result<Peer> { Peer::new(UnixStream::connect(format!("{DIR}/{name}"))?) }
    /// A reader too slow to take a whole message is dropped: it must never hold up the alarm engine.
    pub fn send<T: Serialize>(&mut self, m: &T) {
        let mut b = serde_json::to_vec(m).expect("plain data"); b.push(b'\n');
        if !matches!(self.s.write(&b), Ok(n) if n == b.len()) { self.open = false; }
    }
    pub fn receive<T: for<'a> Deserialize<'a>>(&mut self) -> Vec<T> {
        let mut b = [0u8; 16384];
        loop { match self.s.read(&mut b) { Ok(0) => { self.open = false; break } Ok(n) => self.buf.extend(&b[..n]), Err(e) if e.kind() == io::ErrorKind::WouldBlock => break, Err(_) => { self.open = false; break } }
            if self.buf.len() > 1 << 20 { self.open = false; self.buf.clear(); break } }
        let Some(end) = self.buf.iter().rposition(|&c| c == b'\n') else { return vec![] };
        let rest = self.buf.split_off(end + 1);
        let lines = std::mem::replace(&mut self.buf, rest);
        lines.split(|&c| c == b'\n').filter_map(|l| serde_json::from_slice(l).ok()).collect()
    }
}
