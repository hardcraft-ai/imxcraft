// SPDX-License-Identifier: Apache-2.0
//! The hub in a telephone. The alarm engine, simulator, pairing, the sensors' own language and the picture are the board's
//! code. The telephone gives what a board has around it: touches, the camera's pictures, a Bluetooth radio that is told whom to
//! connect to, a loudspeaker, and a connection to the server. It decides nothing.
//!
//! Both ways are JSON texts, [`In`] and [`Out`]. Call [`Phone::tick`] some 30 times a second also while nothing is drawn, for
//! alarms, and [`Phone::frame`] for each picture. A telephone stops programs that are not on its screen, unless they ask
//! to go on: alarms are given only while `tick` is called.
mod sensors;
use hub::{Feed, external::{Door, External}, tone::{Play, Rhythm, samples}};
use hub_core::*;
use hub_ipc::{FromHub, State, Text, ToHub};
use monitor_ui::{Monitor, Tr, Trace, covers, lit, show, show_pairing};
use panel::{Screen, Touch};
use profile::Profile;
use sensors::Sensors;
use serde::{Deserialize, Serialize};
use slint::ComponentHandle;
use std::{cell::RefCell, rc::Rc, sync::Arc};
use wasm_bindgen::prelude::*;

/// From the telephone. `handle` is its own name for a radio; bytes are hexadecimal.
#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum In {
    /// An advertisement of one of our sensors. `address` only where the telephone tells it (an iPhone does not). `free`: it can be connected to.
    /// `about`: what stands after the company's number in its advertisement (`sensor_proto::air`).
    Seen { handle: String, #[serde(default)] address: Option<String>, dbm: i32, #[serde(default)] free: bool, #[serde(default)] about: Option<String> },
    /// Another hub's advertisement: what stands after the company's number.
    SeenHub { hex: String, dbm: i32 },
    /// Connected, notifications on; `hex` is what the session characteristic holds.
    Hello { handle: String, hex: String },
    /// One notification.
    Data { handle: String, hex: String },
    Level { handle: String, dbm: i32 },
    /// The connection has ended, or none came.
    Lost { handle: String, #[serde(default)] why: String },
    Tag { uid: String },
    /// A line from a board on the telephone's USB, which gives measurements as an adapter does on `source.sock`: [`hub_ipc::FromSource`].
    /// `port`: the telephone's own name for it. Other lines are left alone. `WiredGone`: it was pulled out.
    Wired { port: String, line: String }, WiredGone { port: String },
    /// The sensor has answered a write.
    Written { handle: String },
    /// What was asked for with [`Out::Fetch`]; without `hex` it could not be had.
    File { target: String, version: String, #[serde(default)] hex: Option<String> },
    /// The program of [`Out::Flash`] is in the board and starts, or not.
    Flashed { port: String, ok: bool },
    CameraFailed,
    /// The camera that was just turned on has a lamp, or not.
    Torch { there: bool },
    /// `board`: what else the telephone measures of itself, for the record (`hub_ipc::BOARD`).
    Battery { percent: u8, charging: bool, #[serde(default)] minutes_full: Option<u32>, #[serde(default)] board: hub_ipc::Board },
    Net { up: bool },
    /// A line from the server.
    Line { text: String },
}
/// To the telephone.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Out {
    /// Pictures of it to [`Phone::look`] while on.
    Camera { on: bool },
    /// The camera's lamp; it goes out with the camera.
    Torch { on: bool },
    Connect { handle: String }, Disconnect { handle: String },
    /// To the proof characteristic, with an answer.
    Write { handle: String, hex: String },
    /// A signed program from the server the telephone tells its state to: `GET ingest?firmware=TARGET&version=VERSION`.
    Fetch { target: String, version: String },
    /// Advertise this after the company's number, so that nobody can connect to it; until the next one.
    Air { hex: String },
    /// Write this program, already looked at, into the board on the wire.
    Flash { port: String, target: String, version: String, hex: String },
    /// Play [`Phone::sound`]; ends the one before.
    Sound { priority: String }, Quiet,
    /// Something was read or paired: a short shake.
    Shake,
    /// To the server.
    Line { text: String },
    /// Keep this secretly and give it to the next [`Phone::new`].
    Keep { text: String },
    /// The label of a server was shown: connect there from now on.
    Server { url: String, token: String },
}
/// What a telephone keeps over a restart.
#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(default)]
struct Kept { ties: Option<String>, /// The hubs' common key, from the server's label.
    key: Option<String>, /// Which hub this is, for others: a number made once.
    id: Option<String>, /// Sensor's address by the telephone's own name for it, where it does not tell addresses.
    known: Vec<(String, String)> }

#[cfg(target_arch = "wasm32")]
fn random() -> [u8; 16] {
    #[wasm_bindgen] extern "C" { #[wasm_bindgen(js_namespace = crypto, js_name = getRandomValues)] fn fill(b: &mut [u8]); }
    let mut b = [0; 16]; fill(&mut b); b
}
#[cfg(not(target_arch = "wasm32"))]
fn random() -> [u8; 16] { use std::io::Read; let mut b = [0; 16]; std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).expect("/dev/urandom"); b }

fn hex(b: &[u8]) -> String { b.iter().map(|b| format!("{b:02x}")).collect() }
fn unhex(s: &str) -> Option<Vec<u8>> { if !s.is_ascii() || s.len() % 2 != 0 { return None; } (0..s.len() / 2).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok()).collect() }

/// `IMXHUB1:<token>:<tags key, 64 hex>:<wss address>`: a server that this telephone may tell its state to.
fn server(code: &str) -> Option<(&str, &str, &str)> {
    let mut p = code.trim().strip_prefix("IMXHUB1:")?.splitn(3, ':');
    let (token, key, url) = (p.next()?, p.next()?, p.next()?);
    let plain = |t: &str| !t.is_empty() && t.len() <= 200 && t.bytes().all(|b| b.is_ascii_graphic());
    (plain(token) && key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit()) && url.starts_with("wss://") && plain(url)).then_some((token, key, url))
}

const LATE_MS: u64 = 300;
/// How often the server hears of a telephone without a sensor. It does not know whether a page is open on it.
const REST_LINE_MS: u64 = 5_000;
type Asked = Rc<RefCell<Vec<Ask>>>;
enum Ask { Hub(ToHub), Pair(hub_ipc::PairRequest) }

#[wasm_bindgen]
pub struct Phone {
    f: Arc<Profile>, feed: Feed, engine: Engine, sensors: Sensors, rhythm: Rhythm,
    ui: Monitor, screen: Screen, trace: Trace, last: State, picture: Option<Vec<u8>>, shown: u32, fi: bool, rgba: Vec<u8>,
    asked: Asked, out: Vec<Out>, kept: Kept,
    battery: Option<hub_ipc::Battery>, board: hub_ipc::Board, net: bool, notice: Option<(String, u64)>,
    start: Option<f64>, prev: u64, sent: u64, lined: u64, rested: bool, told: Option<(bool, Vec<std::mem::Discriminant<Shown>>)>, looks: u32,
}

#[wasm_bindgen]
impl Phone {
    /// `kept`: the last [`Out::Keep`], or empty. `near`: how strong, in dBm, is a sensor held against this telephone.
    #[wasm_bindgen(constructor)]
    pub fn new(fi: bool, kept: &str, near: i32) -> Phone {
        let f = Arc::new(Profile::read(profile::GREENHOUSE).expect("built in"));
        let mut kept: Kept = serde_json::from_str(kept).unwrap_or_default();
        let new = kept.id.is_none();
        kept.id.get_or_insert_with(|| hex(&random()[..3]));
        let (sensors, mut lines) = Sensors::new(&kept, near);
        let door: Door = Box::new(move || lines());
        let feed = Feed::sensors_only(External::new(door, f.clone()));
        let screen = Screen::memory(480, 800);
        let ui = Monitor::new().unwrap();
        ui.global::<Tr>().set_fi(fi);
        ui.show().unwrap();
        let asked = Asked::default();
        let ask = |a: &Asked| { let a = a.clone(); move |x: Ask| a.borrow_mut().push(x) };
        use hub_ipc::PairRequest as P;
        let (a, w) = (ask(&asked), ui.as_weak()); ui.on_acknowledge(move || a(Ask::Hub(ToHub::Acknowledge { id: w.unwrap().get_alarm_id() as u16 })));
        let (a, w) = (ask(&asked), ui.as_weak()); ui.on_audio(move || a(Ask::Hub(if w.unwrap().get_pause_left() > 0 { ToHub::ResumeAudio } else { ToHub::PauseAudio })));
        let a = ask(&asked); ui.on_next_scenario(move || a(Ask::Hub(ToHub::NextScenario)));
        let a = ask(&asked); ui.on_ai_switch(move |on| a(Ask::Hub(ToHub::AgentEnabled { on })));
        let a = ask(&asked); ui.on_pair(move |on| a(Ask::Pair(if on { P::Open } else { P::Close })));
        let a = ask(&asked); ui.on_give(move |to| a(Ask::Pair(P::Give { to: to.into() })));
        let a = ask(&asked); ui.on_pair_near(move || a(Ask::Pair(P::Accept)));
        let a = ask(&asked); ui.on_torch(move |on| a(Ask::Pair(P::Torch { on })));
        let a = ask(&asked); ui.on_unpair(move || { a(Ask::Pair(P::Forget)); a(Ask::Pair(P::Close)); a(Ask::Hub(ToHub::UseSimulator)); });
        let out = if new { vec![Out::Keep { text: serde_json::to_string(&kept).expect("plain data") }] } else { vec![] };
        Phone { engine: Engine::new(f.rules(), Ageing::default()), f, feed, sensors, rhythm: Rhythm::default(), ui, screen, trace: Trace::default(), last: State::default(), picture: None, shown: 0, fi, rgba: vec![255; 480 * 800 * 4],
            asked, out, kept, battery: None, board: Default::default(), net: false, notice: None, start: None, prev: 0, sent: 0, lined: 0, rested: false, told: None, looks: 0 }
    }
    /// 0 down, 1 moved, 2 up; on the picture of 480 x 800.
    pub fn touch(&self, what: u8, x: f32, y: f32) { self.screen.dispatch(match what { 0 => Touch::Down(x, y), 1 => Touch::Move(x, y), _ => Touch::Up(x, y) }); }
    /// One [`In`]. False: not understood.
    pub fn tell(&mut self, text: &str) -> bool {
        match serde_json::from_str(text) {
            Ok(In::Battery { percent, charging, minutes_full, board }) => { self.battery = (percent <= 100).then_some(hub_ipc::Battery { percent, charging, minutes_left: None, minutes_full }); self.sensors.percent = Some(percent).filter(|p| *p <= 100); self.board = board; }
            Ok(In::Net { up }) => { if up && !self.net { self.rested = false; } self.net = up; self.sensors.net(up); }
            Ok(i) => self.sensors.tell(i),
            Err(_) => return false,
        }
        true
    }
    /// What people call this telephone, for the screens of others: its model, not its owner.
    pub fn name(&mut self, name: &str) { self.sensors.name(name); }
    /// Its owner lets those signed in at the server's page pair sensors to this telephone and let them go.
    pub fn remote(&mut self, on: bool) { self.sensors.remote = on; }
    /// The public key, 64 hexadecimal, of those whose programs are given to sensors. Without it none is.
    pub fn firmware_key(&mut self, key: &str) { self.sensors.programs = pairing::program::Programs::new(unhex(key).and_then(|k| k.try_into().ok())); }
    /// The camera's picture, [`Phone::look_width`] x [`Phone::look_height`] RGBA, whichever comes: codes are looked for in every third.
    pub fn look(&mut self, rgba: &[u8]) {
        let (w, h) = (hub_ipc::PREVIEW_W, hub_ipc::PREVIEW_H);
        if rgba.len() != w * h * 4 || !self.sensors.camera { return; }
        self.picture = Some(rgba.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect());
        self.sensors.state.frame = self.sensors.state.frame.wrapping_add(1);
        self.looks += 1;
        if self.looks % 3 != 0 { return; }
        let mut p = rqrr::PreparedImage::prepare_from_greyscale(w, h, |x, y| { let i = (y * w + x) * 4; ((rgba[i] as u32 * 77 + rgba[i + 1] as u32 * 150 + rgba[i + 2] as u32 * 29) >> 8) as u8 });
        if let Some((_, t)) = p.detect_grids().into_iter().find_map(|g| g.decode().ok()) { self.code(&t); }
    }
    pub fn look_width() -> usize { hub_ipc::PREVIEW_W }
    pub fn look_height() -> usize { hub_ipc::PREVIEW_H }
    /// Everything but the picture. `ms`: a clock that only goes forward.
    pub fn tick(&mut self, ms: f64) {
        let now = (ms - *self.start.get_or_insert(ms)).max(self.prev as f64) as u64;
        let mut changed = false;
        let asked = self.asked.take();
        for a in asked { changed = true; match a { Ask::Pair(r) => self.sensors.ask(r), Ask::Hub(m) => self.hub(m, now) } }
        self.sensors.tick(&mut self.out);
        for (sensor, phase, version) in std::mem::take(&mut self.sensors.programs.news) {
            use hub_ipc::FirmwarePhase as F;
            let s = &sensor[sensor.len().saturating_sub(4)..];
            match phase {
                F::Sending => self.say(Text::new(&format!("Anturille {s} siirtyy ohjelma {version}. Mittaus jatkuu."), &format!("Program {version} goes to sensor {s}. Measuring goes on."))),
                F::Starting => self.say(Text::new(&format!("Anturi {s} vaihtaa ohjelmaan {version}"), &format!("Sensor {s} changes to program {version}"))),
                F::Back => self.say(Text::new(&format!("Uusi ohjelma ei toiminut. Anturi {s} palasi edelliseen."), &format!("The new program did not work. Sensor {s} went back."))),
                F::Failed => self.say(Text::new(&format!("Anturin {s} ohjelma ei vaihtunut"), &format!("The program of sensor {s} was not changed"))),
                _ => {}
            }
        }
        if std::mem::take(&mut self.sensors.notice) { self.say(Text::new("Etäkäyttö: tämä puhelin", "Remote use: this telephone")); }
        if self.sensors.keep.take().is_some() { self.keep(); }
        let mut other = self.feed.arrived(now);
        let (mut waves, mut late) = (vec![], vec![]);
        for i in self.feed.a().poll(now) {
            self.engine.input(&i);
            match i {
                Input::Metric(m) if m.source == Source::Live && now - m.at.min(now) > LATE_MS => {
                    let status = match m.validity { Validity::Valid => "valid", Validity::Questionable => "questionable", Validity::Invalid => "invalid", Validity::SensorOff => "sensor_off" };
                    late.push(FromHub::Past { name: self.f.quantity(m.param).name.clone(), at_ms: m.at, value: Some(m.value).filter(|v| v.is_finite()), status: status.into() });
                }
                Input::Wave(w) => waves.push(FromHub::Wave { kind: self.f.traces[w.kind.0 as usize].kind.clone(), start_ms: w.start, period_us: w.period_us, seq: w.seq, samples: w.samples.iter().map(|v| (v.clamp(0.0, 1.0) * 1_000.0) as u16).collect() }),
                _ => {}
            }
        }
        other |= self.feed.emptied();
        if other { self.engine = Engine::new(self.f.rules(), Ageing::default()); self.trace.forget(); changed = true; }
        self.engine.tick(now);
        changed |= !self.engine.take_log().is_empty();
        let mut play = self.rhythm.set(self.engine.sound(), now);
        if self.engine.reminder_due(self.prev, now) { play = play.or(self.rhythm.remind()); }
        match play { Some(Play::Sound(p)) => self.out.push(Out::Sound { priority: hub::prio(p) }), Some(Play::Stop) => self.out.push(Out::Quiet), None => {} }
        self.prev = now;
        let faults = Some((self.engine.link_up(), self.f.all().map(|p| std::mem::discriminant(&self.engine.shown(p, now))).collect::<Vec<_>>()));
        if faults != self.told { self.told = faults; changed = true; }
        if self.notice.as_ref().is_some_and(|n| now >= n.1) { self.notice = None; changed = true; }
        if changed || now - self.sent >= 250 || self.last.source.is_empty() {
            self.sent = now;
            let rest = State { hub_version: env!("CARGO_PKG_VERSION").into(), battery: self.battery.clone(), board: self.board.clone(), around: self.sensors.around.clone(), notice: self.notice.as_ref().map(|n| n.0.clone()), screen: true, remote: { use hub_ipc::RemoteWhat::*; if self.sensors.remote { vec![Pair, Release, Show] } else { vec![] } }, ..Default::default() };
            self.last = hub::state(&self.engine, &self.f, &mut self.feed, now, 0, rest);
            self.trace.know(&self.last);
            // without a sensor there is hardly anything to tell the server
            let rests = self.feed.rests() && self.last.alerts.is_empty();
            if self.net && (!rests || !self.rested || now - self.lined >= REST_LINE_MS) { self.lined = now; self.line(&FromHub::State(self.last.clone())); }
            self.rested = rests;
        }
        // a source that has just changed is told before its first samples
        for w in &waves {
            if let FromHub::Wave { kind, start_ms, period_us, samples, .. } = w { self.trace.wave(&self.ui, kind, *start_ms, *period_us, samples, now); }
        }
        if self.net { for m in waves.iter().chain(&late) { self.line(m); } }
    }
    /// Draws the picture of the last tick; the wall clock is the telephone's.
    pub fn frame(&mut self, hour: i32, minute: i32) {
        let now = self.prev;
        self.ui.set_hub_ok(true);
        show(&self.ui, &self.last, now, (hour, minute), self.fi);
        let picture = &mut self.picture;
        show_pairing(&self.ui, &self.sensors.state, &mut self.shown, || picture.take());
        self.screen.draw_ui();
        self.trace.draw(&self.last, covers(&self.last) || self.sensors.state.open || self.ui.get_around_open(), true, now, &mut self.screen);
        for (o, p) in self.rgba.chunks_exact_mut(4).zip(&self.screen.ram) { o[..3].copy_from_slice(&[(p.0 >> 16) as u8, (p.0 >> 8) as u8, p.0 as u8]); }
    }
    /// Where the picture is in the module's memory: 480 x 800 RGBA.
    pub fn pixels(&self) -> *const u8 { self.rgba.as_ptr() }
    /// What the telephone is to do now, a JSON array of [`Out`].
    pub fn orders(&mut self) -> String { if self.out.is_empty() { "[]".into() } else { serde_json::to_string(&std::mem::take(&mut self.out)).expect("plain data") } }
    /// What is alarming and not acknowledged, for the telephone's own notice while the screen is out of sight; empty: nothing.
    pub fn alarm(&self) -> String { self.last.alerts.iter().filter(|a| a.phase != "acknowledged").map(|a| a.text.get(self.fi)).collect::<Vec<_>>().join(", ") }
    /// The hub's alarm lamp, for a strip of light at the edge of the page: empty, or `low`, `medium` or `high`, with ` dark` after it in the
    /// dark half of its flashing, which keeps the screen's time.
    pub fn lamp(&self) -> String {
        let Some(l) = &self.last.lamp else { return String::new() };
        if self.last.lamp_flashing && !lit(l, self.prev) { format!("{l} dark") } else { l.clone() }
    }
    /// 48 000 samples a second, -1..1.
    pub fn sound(priority: &str, volume: f32) -> Vec<f32> { samples(match priority { "high" => Priority::High, "medium" => Priority::Medium, _ => Priority::Low }, volume) }
}
impl Phone {
    /// The person at the device.
    fn hub(&mut self, m: ToHub, now: u64) {
        let who = Actor::DeviceUser;
        match m {
            ToHub::Acknowledge { id } => { let _ = self.engine.acknowledge(id, who, now); }
            ToHub::PauseAudio => { let _ = self.engine.pause_audio(who, now); }
            ToHub::ResumeAudio => self.engine.resume_audio(now),
            ToHub::NextScenario => if let Some(s) = self.feed.sim() { s.next(now); },
            ToHub::UseSimulator => if self.feed.leave() { self.engine = Engine::new(self.f.rules(), Ageing::default()); self.trace.forget(); },
            // an agent has no way into a telephone
            ToHub::AgentEnabled { .. } => self.say(Text::new("Tekoäly ei pääse puhelimeen", "No AI in the telephone")),
            _ => {}
        }
    }
    fn say(&mut self, t: Text) { self.notice = Some((t.get(self.fi).into(), self.prev + hub_ipc::NOTICE_S * 1_000)); self.told = None; }
    fn line(&mut self, m: &FromHub) { self.out.push(Out::Line { text: serde_json::to_string(m).expect("plain data") }); }
    fn code(&mut self, t: &str) {
        let Some((token, key, url)) = server(t).map(|(a, b, c)| (a.to_string(), b.to_string(), c.to_string())) else { return self.sensors.code(t) };
        self.sensors.ask(hub_ipc::PairRequest::Close);
        self.sensors.key(&key);
        self.kept.key = Some(key);
        self.out.extend([Out::Server { url, token }, Out::Shake]);
        self.keep();
        self.say(Text::new("Palvelin otettu käyttöön", "The server is in use"));
    }
    fn keep(&mut self) {
        (self.kept.ties, self.kept.known) = self.sensors.kept();
        self.out.push(Out::Keep { text: serde_json::to_string(&self.kept).expect("plain data") });
    }
}

#[cfg(test)]
mod tests;
