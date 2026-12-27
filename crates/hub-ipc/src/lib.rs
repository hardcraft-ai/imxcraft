// SPDX-License-Identifier: Apache-2.0
//! Protocol of `hubd`. `view.sock` only tells: the same state and waves as for the screen, for a copy of it elsewhere. Two sockets with different rights, both under `/run/imxcraft/`:
//! `ui.sock` is the person at the device. `agent.sock` may read, write text into its own panel, propose notes that
//! a person decides on the device, and start simulator scenarios. `source.sock` is where a sensor adapter, a separate
//! program, delivers measurements when `hubd` runs with `--source external`.
use serde::{Deserialize, Serialize};
#[cfg(unix)]
use std::{io::{self, Read, Write}, os::unix::net::UnixStream};

pub const DIR: &str = "/run/imxcraft";

/// Words in both languages of the screen.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Text { pub fi: String, pub en: String }
impl Text {
    pub fn new(fi: &str, en: &str) -> Text { Text { fi: fi.into(), en: en.into() } }
    pub fn get(&self, fi: bool) -> &str { if fi { &self.fi } else { &self.en } }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum FromHub {
    State(State),
    /// Samples 0..1000. A jump in `seq` is a gap.
    Wave { kind: String, start_ms: u64, period_us: u32, seq: u32, samples: Vec<u16> },
    /// Only to `view.sock`: a value that came late, for example one measured while the sensor changed hubs. Never on a screen.
    Past { name: String, at_ms: u64, value: Option<f32>, status: String },
    Refused { why: String },
    /// An agent's request was carried out.
    Done { id: Option<u32> },
    Rules { rules: Vec<Rule> },
    Scenarios { scenarios: Vec<Scenario> },
    /// Buckets of `step_s` seconds, oldest first; an empty bucket has no numbers.
    Trend { name: String, step_s: u32, buckets: Vec<Bucket> },
    /// To the screen: save the picture to [`SHOT`], then answer `ShotDone`.
    TakeShot, ShotReady,
}
pub const SHOT: &str = "/run/imxcraft/screen.ppm";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Rule { pub id: u16, pub text: Text, pub param: Option<String>, pub test: String, pub limit: Option<f32>, pub unit: Option<String>, pub delay_s: f32, pub priority: String, pub technical: bool }
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Scenario { pub id: String, pub name: Text, pub shows: String }
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Bucket { pub ago_s: u32, pub n: u32, pub min: Option<f32>, pub mean: Option<f32>, pub max: Option<f32> }
/// What an AI agent has on the screen. Always labelled there as produced by an AI (AI-14).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct AgentView {
    pub enabled: bool, pub client: Option<String>,
    pub text: Option<String>, pub model: Option<String>, pub text_at_ms: u64,
    pub highlight: Option<String>, pub proposal: Option<Proposal>,
    /// Last decided proposal and `accepted`, `rejected` or `expired`.
    pub decided: Option<(u32, String)>,
}
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Proposal { pub id: u32, pub text: String }

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct State {
    /// Hub time, and the same moment on `CLOCK_MONOTONIC`.
    pub now_ms: u64, pub mono_ms: u64,
    /// `sim`, `replay` or `live`; set by the source, never by a user interface (MOD-04).
    pub source: String, pub source_version: String, pub hub_version: String,
    pub scenario: Option<String>, pub link: bool,
    #[serde(default)] pub scenario_name: Option<Text>,
    /// Second line of the banner, the traces' names (the first is preferred) and what the width of the trace means.
    #[serde(default)] pub banner: Text, #[serde(default)] pub traces: Vec<TraceName>, #[serde(default)] pub sweep: Text,
    pub values: Vec<Value>, pub alerts: Vec<Alert>,
    pub sound: Option<String>, pub lamp: Option<String>, pub lamp_flashing: bool,
    pub audio_pause_left_s: Option<u32>,
    #[serde(default)] pub agent: AgentView,
    /// None when the board has no gauge or it has gone silent.
    #[serde(default)] pub battery: Option<Battery>,
    /// None when the board has no wireless interface or it did not answer within 10 s.
    #[serde(default)] pub wifi: Option<Wifi>,
    /// The wireless sensors in use and how each is heard; none with the simulator.
    #[serde(default)] pub sensors: Vec<Sensor>,
    /// See [`NOTICE`]. Never an alarm.
    #[serde(default)] pub notice: Option<String>,
    /// A new version of the programs, as long as the person has something to know or to decide about it.
    #[serde(default)] pub update: Option<Update>,
    /// The screen has been heard within the last two seconds.
    #[serde(default)] pub screen: bool,
}
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct TraceName { pub kind: String, pub label: Text }
/// A measurement with everything a screen needs to show it: a screen knows no quantity by name.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Value {
    /// `unit` is a UCUM code, `show` what people read.
    pub name: String, pub unit: String, pub mdc: Option<u32>,
    #[serde(default)] pub label: Text, #[serde(default)] pub show: String, #[serde(default)] pub thousands: Option<String>,
    #[serde(default)] pub decimals: u8, /// 0xrrggbb.
    #[serde(default)] pub tint: u32,
    /// `main`, `left`, `right`, `fourth`, or empty: not on the screen.
    #[serde(default)] pub place: String,
    /// 1 or 2 while two sensors measure the same quantity, else 0.
    #[serde(default)] pub number: u8,
    /// `not_measured`, `valid`, `questionable`, `stale`, `sensor_off`, `invalid` or `too_old`. Only the first
    /// three after `not_measured` come with a value.
    pub status: String, pub value: Option<f32>, pub age_ms: Option<u64>,
    pub low: Option<f32>, pub high: Option<f32>,
}
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Alert {
    pub id: u16, #[serde(default)] pub text: Text, pub priority: String, pub technical: bool,
    /// `active`, `acknowledged` or `latched`.
    pub phase: String, pub since_ms: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ToHub {
    // person at the device
    Alive, Acknowledge { id: u16 }, PauseAudio, ResumeAudio,
    AgentEnabled { on: bool }, DismissText, Decide { id: u32, accept: bool }, ShotDone,
    /// Back from a sensor to the simulator, when hubd runs with `--source auto`.
    UseSimulator,
    /// The next scenario of the simulator.
    NextScenario,
    /// Yes to the update that is offered; not now, or: seen.
    UpdateNow, UpdateLater,
    // both, simulator only
    Scenario { id: String },
    // agent
    Hello { client: String, session: String },
    /// Audit entry before every tool call (LOG-06).
    Tool { name: String, args: String },
    Say { model: String, text: String }, ClearText, Highlight { control: String }, Propose { text: String },
    GetRules, GetScenarios, GetTrend { name: String, seconds: u32 }, Shot,
}

/// Written by the board's own battery program, at least once a minute; hubd ignores an older file.
pub const BATTERY: &str = "/run/imxcraft/battery.json";
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Battery {
    pub percent: u8, pub charging: bool,
    /// The gauge's own estimate at the present load; none while charging or when it is not known.
    #[serde(default)] pub minutes_left: Option<u32>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Wifi { pub connected: bool, /// Signal level; none without a connection.
    pub dbm: Option<i32> }

/// `lost`: packets that never came, of the `sent` since pairing.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Sensor {
    pub id: String, pub dbm: Option<i32>, pub sent: u32, pub lost: u32,
    /// Set by hubd. `given_up`: the link has been down so long that it is no longer looked for; the person shows a label again.
    #[serde(default)] pub link: bool, #[serde(default)] pub given_up: bool,
}

/// A short text from one of the board's own programs, for example a tag that was read: plain UTF-8, shown for [`NOTICE_S`] seconds after it was written.
pub const NOTICE: &str = "/run/imxcraft/notice.txt";
pub const NOTICE_S: u64 = 4;

/// Written by the updater (crate `updater`), at least every ten seconds; hubd ignores an older file.
pub const UPDATE: &str = "/run/imxcraft/update.json";
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Update {
    pub phase: UpdatePhase, pub number: u64, pub version: String, #[serde(default)] pub notes: Text,
    /// While it is being installed.
    #[serde(default)] pub percent: u8,
    /// Set by hubd, why it cannot be installed now: `sensor` (one is paired; also one whose link is lost) or `battery`.
    #[serde(default)] pub blocked: Option<String>,
}
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Default)]
#[serde(rename_all = "snake_case")]
pub enum UpdatePhase { #[default] Available, Installing, /// In use, but it has yet to show that it works.
    Trial, Done, /// It did not work: the version before is in use again.
    RolledBack }
impl UpdatePhase { /// Nothing new may be begun with the board.
    pub fn busy(self) -> bool { matches!(self, UpdatePhase::Installing | UpdatePhase::Trial) } }
/// The updater's file, if somebody is renewing it.
pub fn update(path: &str) -> Option<Update> {
    let fresh = std::fs::metadata(path).ok()?.modified().ok()?.elapsed().is_ok_and(|t| t.as_secs() < 60);
    if fresh { serde_json::from_slice(&std::fs::read(path).ok()?).ok() } else { None }
}
/// The person's answer, from hubd to the updater, which takes the file away. The updater looks for paired sensors itself as well.
pub const UPDATE_DO: &str = "/run/imxcraft/update.do";
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum UpdateDo { Go { number: u64 }, Seen }

pub const SOURCE_PROTOCOL: u32 = 1;
/// From a sensor adapter. Ages are relative, so that the adapter needs no common clock.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum FromSource {
    /// First message; another protocol number is refused (HAL-03). `sensor`: whose measurements these are. Several adapters may
    /// be there at a time, each for a sensor of its own; one with the same sensor replaces the earlier one.
    Hello { protocol: u32, name: String, version: String, #[serde(default)] sensor: Option<String> },
    /// `name`: as in the hub's profile, or `#` and the number it has there. Where the profile knows a second of the same quantity,
    /// another sensor's values become that one. `validity`: valid, questionable, invalid, sensor_off.
    Metric { name: String, value: Option<f32>, validity: String, #[serde(default)] age_ms: u64 },
    /// `kind`: a trace of the profile, by name or number. Samples 0..1000 for display; `age_ms` is the age of the first one.
    Wave { kind: String, #[serde(default)] age_ms: u64, period_us: u32, seq: u32, samples: Vec<u16> },
    /// Radio link between sensors and hub.
    Link { up: bool },
    /// The sensor is no longer looked for. The alarm stays until the person pairs a sensor or lets this one go.
    GivenUp,
    /// The sensor was handed over to another hub on purpose: nothing of it stays here, and its silence is no alarm.
    LetGo,
    /// How the sensor is heard, every few seconds.
    Sensor(Sensor),
}

/// Between the `sensor-link` programs of two hubs, through `hub-link` and the server: see `sensor-link`'s `handover.rs`.
/// Addresses, numbers and proofs in hexadecimal.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Handover {
    SensorAsk { sensor: String, asker: String },
    SensorHeld { sensor: String, asker: String, holder: String },
    SensorRelease { sensor: String, asker: String, holder: String, proof: String },
    SensorGone { sensor: String, asker: String },
    /// Hub to server: this tag stands for this sensor. `tag` is not the tag's number, and `sealed` only the hubs can open.
    TagTie { tag: String, sensor: String, at_ms: u64, sealed: String }, TagFind { tag: String },
    /// The server's answer; without a tie `sealed` is missing.
    TagIs { tag: String, sealed: Option<String> },
}
/// Socket of `sensor-link`, in [`DIR`], for `hub-link` only.
pub const HANDOVER: &str = "handover.sock";

/// Socket of `sensor-link`, in [`DIR`]: only the screen and the board's button may use it, never an agent.
pub const PAIR: &str = "pair.sock";
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum PairRequest { Open, Close, /// Yes, the sensor that is held against the hub.
    Accept, /// The button: opens, or closes what is open; yes to a sensor nearby.
    Toggle, /// The paired sensor is let go.
    Forget, /// An NFC tag was seen: its number in hexadecimal.
    Tag { uid: String } }
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Default)]
#[serde(rename_all = "snake_case")]
pub enum PairPhase { #[default] Closed, Looking, /// A QR code, but not a sensor's label.
    OtherCode, Connecting, Paired, /// The sensor does not know the label's key.
    Refused, NotFound, NoCamera, /// Another sensor does not fit.
    Full, /// The tag just shown stands for the sensor from now on.
    TagTied, /// Not tied to any sensor.
    TagUnknown, /// Its number is another one every time.
    TagChanges, /// The tag's sensor is connected already.
    Already, /// The label was shown to another hub, which has the sensor now.
    Moved, /// `sensor` is held against the hub: pair it?
    Near, /// The programs are being updated: no sensor is paired meanwhile.
    Updating }
/// `frame` moves when there is a new picture in [`PREVIEW`].
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct PairState { pub open: bool, pub paired: bool, pub phase: PairPhase, pub frame: u32, #[serde(default)] pub sensor: String }
/// Camera picture for the screen, 24-bit RGB; there only while the camera is on.
pub const PREVIEW: &str = "/run/imxcraft/preview.rgb";
pub const PREVIEW_W: usize = 472;
pub const PREVIEW_H: usize = 420;

/// One end of a connection; never blocks.
#[cfg(unix)]
pub struct Peer { s: UnixStream, buf: Vec<u8>, pub open: bool }
#[cfg(unix)]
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn documented_adapter_messages_parse() {
        for l in [r#"{"t":"hello","protocol":1,"name":"x","version":"1"}"#, r#"{"t":"metric","name":"AIR","value":72,"validity":"valid"}"#, r#"{"t":"metric","name":"AIR","value":null,"validity":"sensor_off","age_ms":5}"#, r##"{"t":"wave","kind":"#5","period_us":4000,"seq":1,"samples":[1,2]}"##, r#"{"t":"link","up":false}"#] { serde_json::from_str::<FromSource>(l).unwrap(); }
    }
}
