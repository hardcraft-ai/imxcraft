// SPDX-License-Identifier: Apache-2.0
//! Pairing and the sensors' links, as `sensor-link` does on a board, but one step at a time: the radio is the telephone's.
//! An iPhone does not tell a sensor's address. There the label's sensor is looked for among those that can be heard, the
//! strongest first: one that does not know the label's key does not answer to it.
use crate::{In, Kept, Out, hex, random, unhex};
use hub::external::Line;
use hub_ipc::{Firmware, FromSource, Remote, Handover, NotTaken, PairPhase, PairRequest, PairState, SOURCE_PROTOCOL};
use pairing::{air::Air, for_hub, give::{Gift, Giver}, handover, near::Ear, program::{Do, Programs, Upload, Went}, tags::{self, Tags}};
use sensor_proto::{Label, Message, Session, VERSION, air::{About, AboutHub, Heard, Hub}};
use std::{cell::RefCell, collections::{HashMap, VecDeque}, rc::Rc};
use web_time::{Duration, Instant};

const MOST: usize = 4;
const LOOK: Duration = Duration::from_secs(60);
const SEARCH: Duration = Duration::from_secs(180);
/// For finding a sensor and one try to connect.
const LIMIT: Duration = Duration::from_secs(15);
/// The telephone may ask its owner whether to pair.
const PROOF: Duration = Duration::from_secs(30);
const SILENT: Duration = Duration::from_secs(2);
const TEACH: Duration = Duration::from_secs(60);
const ASK: Duration = Duration::from_millis(800);
const LAST: Duration = Duration::from_millis(400);

/// What one sensor says to the hub, which reads it at its next round.
#[derive(Default)]
struct Pipe { said: VecDeque<FromSource>, open: bool }
struct End(Rc<RefCell<Pipe>>);
impl Line for End {
    fn receive(&mut self) -> Vec<FromSource> { self.0.borrow_mut().said.drain(..).collect() }
    fn refuse(&mut self, why: String) { eprintln!("sensor: {why}"); }
    fn open(&self) -> bool { let p = self.0.borrow(); p.open || !p.said.is_empty() }
    fn end(&mut self) { self.0.borrow_mut().open = false; }
}
type Waiting = Rc<RefCell<VecDeque<Box<dyn Line>>>>;

enum Step { Seeking, Connecting(Instant), Proving { at: Instant, session: Session }, Up { last: Instant, session: Session }, /// The sensor sends what is on its way; then its link is ended.
    Ending { at: Instant, session: Session } }
struct Sensor {
    label: Label, step: Step, handle: Option<String>, pipe: Option<Rc<RefCell<Pipe>>>,
    /// Has been paired, and is ours until let go.
    held: bool, heard: Instant, count: u32, lost: u32, waves: u32, dbm: Option<i32>, told: Option<Instant>,
    /// Did not answer to the key.
    not: Vec<String>, moved: bool,
    /// A new program on its way to it. `owed`: its link has gone for the change, and the hub has not been told.
    upload: Option<Upload>, owed: bool, /// Another hub is trying to get it; until it says that it has, the sensor is ours to look after.
    lent: Option<Instant>,
}
impl Sensor {
    fn new(label: Label) -> Sensor { Sensor { label, step: Step::Seeking, handle: None, pipe: None, held: false, heard: Instant::now(), count: 0, lost: 0, waves: 0, dbm: None, told: None, not: vec![], moved: false, upload: None, owed: false, lent: None } }
    fn ours(&self) -> bool { self.held && (self.lent.is_some() || !matches!(self.step, Step::Ending { .. })) }
    fn say(&self, m: FromSource) { if let Some(p) = &self.pipe { p.borrow_mut().said.push_back(m); } }
    fn up(&self) -> bool { matches!(self.step, Step::Up { .. }) }
    fn id(&self) -> String { handover::text(&self.label.address) }
}
/// A board on a wire.
struct Wire { port: String, sensor: String, pipe: Rc<RefCell<Pipe>>, last: Instant, up: bool }
struct Seen { at: Instant, dbm: i32, address: Option<[u8; 6]> }

pub struct Sensors {
    pub state: PairState, pub camera: bool, pub server: bool, /// Something to keep has changed.
    pub keep: Option<()>, pub programs: Programs, /// Its owner lets the server's page ask for sensors.
    pub remote: bool, afar: pairing::remote::Afar, pub notice: bool,
    wires: Vec<Wire>, all: Vec<Sensor>, seen: HashMap<String, Seen>, known: Vec<(String, [u8; 6])>, waiting: Waiting,
    tags: Tags, ties: Rc<RefCell<Option<String>>>, desk: handover::Desk, ear: Ear,
    new: Option<Label>, fresh: Option<(Label, Instant)>, by_tag: bool, until: Instant,
    asked: Option<(String, Instant)>, near: Option<(String, Instant)>, offer: Option<Label>,
    air: Air, me: Hub, called: String, pub around: Vec<hub_ipc::Around>, looked: Option<Instant>, told: String, pub percent: Option<u8>,
    out: Vec<Out>, found: Option<Label>, tag: Option<String>, was_camera: bool, /// All sensors to another hub, and one that another hub gives.
    giver: Option<Giver>, gift: Option<Gift>,
}
impl Sensors {
    pub(crate) fn new(kept: &Kept, near: i32) -> (Sensors, impl FnMut() -> Option<Box<dyn Line>> + use<>) {
        let (ties, waiting) = (Rc::new(RefCell::new(kept.ties.clone())), Waiting::default());
        let known = kept.known.iter().filter_map(|(h, a)| Some((h.clone(), handover::bytes(a)?))).collect();
        let w = waiting.clone();
        let me = kept.id.as_deref().and_then(unhex).and_then(|b| b.try_into().ok()).unwrap_or_default();
        (Sensors { state: PairState::default(), camera: false, server: false, keep: None, programs: Programs::default(), remote: false, afar: Default::default(), notice: false, wires: vec![], all: vec![], seen: HashMap::new(), known, waiting, tags: Self::tags(&ties, kept.key.as_deref()), ties, desk: Default::default(), ear: Ear::new(near),
            new: None, fresh: None, by_tag: false, until: Instant::now(), asked: None, near: None, offer: None, air: Air::new(me, ""), me, called: String::new(), around: vec![], looked: None, told: String::new(), percent: None, out: vec![], found: None, tag: None, was_camera: false, giver: None, gift: None }, move || w.borrow_mut().pop_front())
    }
    fn tags(ties: &Rc<RefCell<Option<String>>>, key: Option<&str>) -> Tags {
        let (was, to) = (ties.borrow().clone(), ties.clone());
        Tags::load(was.as_deref(), Box::new(move |t| { *to.borrow_mut() = Some(t.into()); Ok(()) }), random, key)
    }
    pub fn name(&mut self, name: &str) { self.called = AboutHub::name(name).to_string(); self.air = Air::new(self.me, &self.called); }
    /// Every second: who is around, and what this telephone tells the others.
    fn look(&mut self, now: Instant) {
        if self.looked.is_some_and(|l| now - l < Duration::from_secs(1)) { return; }
        self.looked = Some(now);
        let mine: Vec<String> = self.all.iter().filter(|s| s.ours()).map(|s| s.id()).collect();
        self.around = self.air.view(&mine, now);
        let a = hex(&AboutHub { id: self.me, sensors: mine.len() as u8, battery: self.percent, name: AboutHub::name(&self.called) }.bytes());
        if a != self.told { self.told = a.clone(); self.out.push(Out::Air { hex: a }); }
    }
    #[cfg(test)] pub fn id(&self) -> Hub { self.me }
    pub fn key(&mut self, key: &str) { self.tags = Self::tags(&self.ties, Some(key)); }
    pub fn kept(&self) -> (Option<String>, Vec<(String, String)>) { (self.ties.borrow().clone(), self.known.iter().map(|(h, a)| (h.clone(), handover::text(a))).collect()) }
    fn learn(&mut self, id: &str, l: &Label) -> std::io::Result<()> { self.tags.learn(id, l)?; self.keep = Some(()); Ok(()) }
    pub fn net(&mut self, up: bool) { if up && !self.server { self.programs.again(); } self.server = up; }
    fn send(&mut self, m: Handover) { if self.server { self.out.push(Out::Line { text: serde_json::to_string(&m).expect("plain data") }); } }
    fn window(&mut self, phase: PairPhase, seconds: u64) { self.state.open = true; self.state.phase = phase; self.until = Instant::now() + Duration::from_secs(seconds); }

    pub fn code(&mut self, t: &str) { match Label::parse(t) { Some(l) => { self.found = Some(l); self.by_tag = false; } None => self.state.phase = PairPhase::OtherCode } }
    pub fn ask(&mut self, r: PairRequest) {
        if self.giver.is_some() && !matches!(r, PairRequest::Tag { .. }) { return; } // it is soon over
        match r {
            PairRequest::Give { to } => {
                let hub = self.air.view(&[], Instant::now()).into_iter().find(|a| !a.sensor && a.id == to && a.heard_s < 20);
                let up: Vec<_> = self.all.iter().filter(|s| s.up() && s.lent.is_none()).map(|s| s.label.clone()).collect();
                if let (Some(h), Some(to), false, true) = (hub, handover::bytes(&to), up.is_empty(), self.server) { self.camera = false; self.giver = Some(Giver::new(to, if h.name.is_empty() { &h.id } else { &h.name }, &self.called, up)); }
            }
            PairRequest::Tag { uid } => match self.tags.ask(&uid).filter(|_| self.server && !tags::changes(&uid) && self.fresh.as_ref().is_none_or(|f| f.1.elapsed() >= TEACH)) {
                Some(q) => { self.send(q); self.asked = Some((uid, Instant::now())); }
                None => self.tag = Some(uid),
            },
            PairRequest::Accept => if let Some(l) = self.offer.take() { self.found = Some(l); self.by_tag = true; },
            PairRequest::Toggle => self.ask(if self.state.phase == PairPhase::Near { PairRequest::Accept } else if self.state.open { PairRequest::Close } else { PairRequest::Open }),
            PairRequest::Forget => { self.fresh = None; for i in (0..self.all.len()).rev() { self.let_go(i, false); } self.state.paired = false; }
            // who has the sensors begins; an empty one asks nothing
            PairRequest::Beside => {
                let hub = self.air.view(&[], Instant::now()).into_iter().filter(|a| !a.sensor && a.heard_s < 5).max_by_key(|a| a.dbm);
                if let Some(h) = hub && !self.state.open && self.server && self.all.iter().any(|s| s.up() && s.lent.is_none()) { self.window(PairPhase::Beside, 1); self.state.hub = if h.name.is_empty() { h.id.clone() } else { h.name }; self.state.sensor = h.id; self.out.push(Out::Shake); }
            }
            PairRequest::Open => { self.window(PairPhase::Looking, LOOK.as_secs()); self.camera = true; }
            PairRequest::Close => { self.state.open = false; self.camera = false; }
            PairRequest::Torch { on } => if self.camera && self.state.torch.is_some_and(|t| t != on) { self.state.torch = Some(on); self.out.push(Out::Torch { on }); },
        }
    }
    /// Its last packets are still heard; the radio's link ends after them.
    fn let_go(&mut self, i: usize, moved: bool) {
        let mut s = self.all.remove(i);
        self.programs.gone(&s.id());
        self.ear.leave(s.label.address); // it may lie beside the telephone
        s.moved = moved;
        let handle = s.handle.clone();
        match (std::mem::replace(&mut s.step, Step::Seeking), handle) {
            (Step::Up { session, .. }, Some(handle)) => { self.out.push(Out::Write { handle, hex: hex(&session.stop()) }); s.step = Step::Ending { at: Instant::now(), session }; self.all.push(s); }
            (step, handle) => { if !matches!(step, Step::Seeking) && let Some(handle) = handle { self.out.push(Out::Disconnect { handle }); } Self::leave(&s); }
        }
    }
    fn lend(&mut self, i: usize) {
        let s = &mut self.all[i];
        self.ear.leave(s.label.address);
        s.lent = Some(Instant::now());
        match (std::mem::replace(&mut s.step, Step::Seeking), s.handle.clone()) {
            (Step::Up { session, .. }, Some(handle)) => { self.out.push(Out::Write { handle, hex: hex(&session.stop()) }); s.step = Step::Ending { at: Instant::now(), session }; }
            (_, Some(handle)) => { s.handle = None; self.out.push(Out::Disconnect { handle }); }
            _ => {}
        }
    }
    #[cfg(test)] pub fn lent_long_ago(&mut self) { for s in &mut self.all { s.lent = s.lent.and_then(|t| t.checked_sub(handover::LENT)); } }
    fn leave(s: &Sensor) { if s.moved { s.say(FromSource::LetGo); } if let Some(p) = &s.pipe { p.borrow_mut().open = false; } }

    /// Its hello opens a source; the hub takes it as it takes any adapter.
    fn wired(&mut self, port: String, line: &str) {
        let Ok(m) = serde_json::from_str::<FromSource>(line) else { return };
        let mut other = false;
        if let FromSource::Hello { version, sensor, firmware, .. } = &m {
            let id = sensor.clone().unwrap_or_default();
            self.close(&port);
            other = self.wires.iter().all(|w| w.sensor != id) && firmware.as_ref().is_some_and(|target| !id.is_empty() && self.programs.runs(&id, target, version, false, true));
            let pipe = Rc::new(RefCell::new(Pipe { open: true, ..Default::default() }));
            self.waiting.borrow_mut().push_back(Box::new(End(pipe.clone())));
            self.wires.push(Wire { port: port.clone(), sensor: id, pipe, last: Instant::now(), up: true });
        }
        let Some(w) = self.wires.iter_mut().find(|w| w.port == port && w.pipe.borrow().open) else { return };
        let mut p = w.pipe.borrow_mut();
        if !w.up { p.said.push_back(FromSource::Link { up: true }); }
        (w.last, w.up) = (Instant::now(), true);
        p.said.push_back(m);
        if other { p.said.push_back(FromSource::Anew); }
    }
    fn wired_gone(&mut self, port: &str) { if let Some(w) = self.wires.iter().find(|w| w.port == port) { self.programs.gone(&w.sensor.clone()); } self.close(port); }
    fn close(&mut self, port: &str) { self.wires.retain(|w| w.port != port || { w.pipe.borrow_mut().open = false; false }); }

    pub fn tell(&mut self, i: In) {
        let now = Instant::now();
        match i {
            In::Wired { port, line } => self.wired(port, &line),
            In::WiredGone { port } => self.wired_gone(&port),
            In::SeenHub { hex, dbm } => if let Some(h) = unhex(&hex).and_then(|b| AboutHub::read(&b)) { self.air.hear("", Heard::Hub(h), dbm, now); if self.air.beside(now).is_some() { self.ask(PairRequest::Beside); } },
            In::Seen { handle, address, dbm, free, about } => {
                let address = address.and_then(|a| handover::bytes(&a.replace(':', ""))).or_else(|| self.known.iter().find(|k| k.0 == handle).map(|k| k.1));
                if free { self.seen.insert(handle, Seen { at: now, dbm, address }); if self.seen.len() > 32 { self.seen.retain(|_, s| s.at.elapsed() < Duration::from_secs(10)); } }
                let Some(a) = address else { return };
                self.air.hear(&handover::text(&a), Heard::Sensor(about.and_then(|b| unhex(&b)).and_then(|b| About::read(&b))), dbm, now);
                if !(-110..20).contains(&dbm) || !self.ear.hear(a, dbm, now) || self.state.open || self.asked.is_some() || self.near.is_some() || self.all.iter().any(|s| s.label.address == a) { return; }
                let id = handover::text(&a);
                match self.tags.ask(&id).filter(|_| self.server) { Some(q) => { self.send(q); self.near = Some((id, now)); } None => self.near = Some((id, now.checked_sub(ASK).unwrap_or(now))) }
            }
            In::Hello { handle, hex: h } => {
                let (Some(s), Some(b)) = (self.all.iter_mut().find(|s| s.handle.as_ref() == Some(&handle)), unhex(&h)) else { return };
                let Some(theirs) = b.strip_prefix(&[VERSION]).and_then(|t| <[u8; 16]>::try_from(t).ok()) else { eprintln!("{:?}: another protocol version", s.label); self.out.push(Out::Disconnect { handle }); return };
                let mine = random();
                // sealed, so that the telephone does not ask its owner about pairing at every connection
                let session = Session::sealed(&s.label.key, &theirs, &mine);
                self.out.push(Out::Write { handle, hex: hex(&session.proof(&mine)) });
                s.step = Step::Proving { at: now, session };
            }
            In::Data { handle, hex: h } => if let (Some(i), Some(b)) = (self.all.iter().position(|s| s.handle.as_ref() == Some(&handle)), unhex(&h)) { self.data(i, b, now); },
            In::Written { handle } => if let Some(u) = self.all.iter_mut().find(|s| s.handle.as_ref() == Some(&handle)).and_then(|s| s.upload.as_mut()) { u.written(); },
            In::File { target, version, hex } => self.programs.file(&target, &version, hex.and_then(|h| unhex(&h)), now),
            In::Flashed { port, ok } => if let Some(w) = self.wires.iter_mut().find(|w| w.port == port) { w.last = now; let id = w.sensor.clone(); if ok { self.programs.starts(&id, now) } else { self.programs.restore(&id, now) } },
            In::Level { handle, dbm } => if let Some(s) = self.all.iter_mut().find(|s| s.handle.as_ref() == Some(&handle)) { s.dbm = Some(dbm).filter(|d| (-110..20).contains(d)); },
            In::Lost { handle, why } => {
                self.seen.remove(&handle);
                if let Some(i) = self.all.iter().position(|s| s.handle.as_ref() == Some(&handle)) { if !why.is_empty() { eprintln!("{:?}: {why}", self.all[i].label); } self.lost(i, false); }
            }
            In::Tag { uid } => { self.out.push(Out::Shake); self.ask(PairRequest::Tag { uid }); }
            In::CameraFailed => { self.camera = false; self.window(PairPhase::NoCamera, 4); }
            In::Torch { there } => if self.camera { self.state.torch = there.then_some(false); },
            In::Line { text } => if let Ok(m) = serde_json::from_str(&text) { self.hear(m); } else if let Ok(m) = serde_json::from_str::<Firmware>(&text) { self.programs.hear(&m, now); } else if let Ok(m) = serde_json::from_str::<Remote>(&text) { self.asked_afar(m); },
            In::Battery { .. } | In::Net { .. } => {}
        }
    }
    fn asked_afar(&mut self, m: Remote) {
        use hub_ipc::{RemotePhase as P, RemoteWhat as W};
        let Remote::RemoteDo { id, what, sensor } = m else { return };
        let phase = match what {
            _ if !self.remote => P::No,
            W::Pair => match sensor.filter(|s| s.len() == 12 && s.bytes().all(|b| b.is_ascii_hexdigit())) { Some(uid) => { self.fresh = None; self.ask(PairRequest::Tag { uid }); return self.afar.begins(id) } None => P::Unknown },
            W::Release => match self.all.iter().position(|s| Some(s.id()) == sensor) { Some(i) => { self.let_go(i, true); self.state.paired = self.all.iter().any(|s| s.ours()); P::Done } None => P::NotFound },
            W::Show => { self.notice = true; self.out.push(Out::Shake); P::Done }
            _ => P::No, // the telephone's camera and the telephone itself are its owner's
        };
        self.told_afar(Remote::RemoteIs { id, phase });
    }
    fn told_afar(&mut self, m: Remote) { if self.server { self.out.push(Out::Line { text: serde_json::to_string(&m).expect("plain data") }); } }
    fn data(&mut self, i: usize, b: Vec<u8>, now: Instant) {
        let s = &mut self.all[i];
        let id = s.id();
        let (session, first) = match &mut s.step { Step::Proving { session, .. } => (session, true), Step::Up { session, .. } | Step::Ending { session, .. } => (session, false), _ => return };
        // only now is it known that the sensor has the key too
        let Some((count, age, m)) = session.open(&b) else { return };
        let mut other = false;
        match &m {
            Message::Runs { back, name } => { s.upload = None; if let Some((target, version)) = name.split_once(' ') { other = self.programs.runs(&id, target, version, *back, false); } }
            Message::Image { state, done } => match s.upload.as_mut().map(|u| u.heard(*state, *done)) {
                Some(Went::On(done, all)) => self.programs.progress(&id, done, all),
                Some(Went::Starts) => { s.upload = None; self.programs.starts(&id, now); }
                Some(Went::No) => { s.upload = None; self.programs.failed(&id); }
                None => {}
            },
            _ => {}
        }
        if first {
            let Step::Proving { session, .. } = std::mem::replace(&mut s.step, Step::Seeking) else { return };
            // it then tells others whose it is
            if let Some(handle) = s.handle.clone() { self.out.push(Out::Write { handle, hex: hex(&session.hub_is(&self.me)) }); }
            s.step = Step::Up { last: now, session };
            (s.count, s.lost, s.told, s.owed) = (0, 0, None, false);
            let new = !s.held; s.held = true; s.not.clear();
            // the hub's end may have been closed by the hub itself
            if s.pipe.as_ref().is_none_or(|p| !p.borrow().open) {
                let p = Rc::new(RefCell::new(Pipe { said: [FromSource::Hello { protocol: SOURCE_PROTOCOL, name: "hub-phone".into(), version: env!("CARGO_PKG_VERSION").into(), sensor: Some(id.clone()), firmware: None }].into(), open: true }));
                self.waiting.borrow_mut().push_back(Box::new(End(p.clone())));
                s.pipe = Some(p);
            }
            s.say(FromSource::Link { up: true });
            let (label, handle) = (s.label.clone(), s.handle.clone().unwrap_or_default());
            if !self.known.iter().any(|k| k.0 == handle && k.1 == label.address) { self.known.retain(|k| k.0 != handle && k.1 != label.address); if self.known.len() >= 32 { self.known.remove(0); } self.known.push((handle, label.address)); self.keep = Some(()); }
            self.state.paired = true;
            if let Some(m) = self.desk.taken(&label) { self.send(m); }
            self.gift.take_if(|g| g.sensor == id);
            if new {
                if self.shows(&label) { if !self.by_tag { self.fresh = Some((label.clone(), now)); } self.window(PairPhase::Paired, 2); self.out.push(Out::Shake); }
                // for finding it nearby, here and at the other hubs
                if self.tags.find(&id).as_ref() != Some(&label) && let Err(e) = self.learn(&id, &label) { eprintln!("{label:?}: {e}"); }
                if let Some(t) = self.tags.tie(&id) { self.send(t); }
            }
        }
        let s = &mut self.all[i];
        if let Step::Up { last, .. } = &mut s.step { *last = now; }
        s.heard = now;
        let gap = count - s.count - 1;
        s.lost += gap; s.waves += gap + matches!(m, Message::Wave { .. }) as u32; s.count = count;
        if other { s.say(FromSource::Anew); }
        if let Some(m) = for_hub(s.waves, age, &m) { s.say(m); }
        if s.told.is_none_or(|t| t.elapsed() > Duration::from_secs(3)) { s.told = Some(now); s.say(FromSource::Sensor(hub_ipc::Sensor { id, dbm: s.dbm, sent: count, lost: s.lost, ..Default::default() })); }
    }
    fn shows(&self, l: &Label) -> bool { self.state.phase == PairPhase::Connecting && self.new.as_ref().is_some_and(|n| n.address == l.address) }
    /// The link is no more. `refused`: it was there, but the key was not answered.
    fn lost(&mut self, i: usize, refused: bool) {
        let s = &mut self.all[i];
        if matches!(s.step, Step::Ending { .. }) && s.lent.is_some() { (s.handle, s.step) = (None, Step::Seeking); return; }
        if matches!(s.step, Step::Ending { .. }) { Self::leave(&self.all.remove(i)); return; }
        let handle = s.handle.take();
        let tried = refused || matches!(s.step, Step::Proving { .. });
        if s.up() { if self.programs.quiet(&s.id(), Instant::now()) { s.owed = true; } else { s.say(FromSource::Link { up: false }); } }
        s.step = Step::Seeking;
        let sure = handle.as_ref().and_then(|h| self.seen.get(h)).is_some_and(|x| x.address.is_some());
        if tried && !s.held && let Some(h) = handle { s.not.push(h); if sure { let l = s.label.clone(); self.all.remove(i); self.failed(&l, PairPhase::Refused); } }
    }
    fn failed(&mut self, l: &Label, phase: PairPhase) {
        if let Some(g) = self.gift.take_if(|g| g.sensor == handover::text(&l.address)) { let no = g.not_taken(NotTaken::NotFound); self.send(no); }
        if self.shows(l) { self.window(phase, 5); } }

    fn hear(&mut self, m: Handover) {
        if let (Handover::TagIs { tag, sealed }, Some((uid, _))) = (&m, &self.asked) && let Some(ours) = self.tags.heard(uid, tag, sealed.as_deref()) {
            self.keep = Some(());
            if let Some(t) = ours { self.send(t); }
            self.tag = self.asked.take().map(|a| a.0);
            return;
        }
        if let (Handover::TagIs { tag, sealed }, Some((id, at))) = (&m, &mut self.near) && let Some(ours) = self.tags.heard(id, tag, sealed.as_deref()) {
            *at = at.checked_sub(ASK).unwrap_or(*at);
            self.keep = Some(());
            if let Some(t) = ours { self.send(t); }
            return;
        }
        if let Some(g) = Gift::offered(&m, self.me) {
            if self.all.iter().any(|s| s.id() == g.sensor) { return; }
            let why = if self.all.len() >= MOST { Some(NotTaken::Full) } else if self.camera || self.asked.is_some() || self.giver.is_some() || self.gift.as_ref().is_some_and(|g| !g.old()) || self.state.phase == PairPhase::Connecting { Some(NotTaken::Busy) } else { None };
            if let Some(why) = why { return self.send(g.not_taken(why)); }
            self.fresh = None; // the sensor's own address is not a tag to be tied
            self.ask(PairRequest::Tag { uid: g.sensor.clone() });
            self.gift = Some(g);
            return;
        }
        if let Some(g) = &mut self.giver { g.hear(&m); }
        let held: Vec<_> = self.all.iter().filter(|s| s.ours()).map(|s| s.label.clone()).collect();
        let (answer, gone) = self.desk.hear(&m, &held, random());
        if let Some(handover::Move::Lend(a)) = gone && let Some(i) = self.all.iter().position(|s| s.label.address == a) { self.lend(i); if let Some(g) = &mut self.giver { g.lent(a); } }
        // had it come back to us meanwhile, the word would be an old one
        if let Some(handover::Move::Go(a)) = gone && let Some(i) = self.all.iter().position(|s| s.label.address == a && (s.lent.is_some() || !s.up() || matches!(m, Handover::SensorRelease { .. }))) {
            self.let_go(i, true);
            self.state.paired = self.all.iter().any(|s| s.ours());
            if let Some(g) = &mut self.giver { g.gone(a); } else if !self.state.open { self.state.hub = self.desk.to.clone(); self.window(PairPhase::Moved, 6); }
        }
        if let Some(a) = answer { self.send(a); }
    }

    pub fn tick(&mut self, out: &mut Vec<Out>) {
        // plugged in but silent: its program has stopped
        for w in &mut self.wires { if w.up && w.last.elapsed() > SILENT && !self.programs.quiet(&w.sensor, Instant::now()) { w.up = false; w.pipe.borrow_mut().said.push_back(FromSource::Link { up: false }); } }
        let now = Instant::now();
        for s in &mut self.all { if s.owed && !self.programs.quiet(&s.id(), now) { s.owed = false; s.say(FromSource::Link { up: false }); } }
        self.change(now);
        if let Some(a) = self.asked.take_if(|a| a.1.elapsed() > ASK) { self.tag = Some(a.0); }
        if let Some(g) = self.gift.as_mut().filter(|g| !g.taken && Some(&g.sensor) == self.tag.as_ref()) {
            if self.tags.find(&g.sensor).is_some_and(|l| g.is_sound(&l)) { g.taken = true; } else { let no = g.not_taken(NotTaken::Unknown); (self.gift, self.tag) = (None, None); self.send(no); }
        }
        if let Some(uid) = self.tag.take() { self.shown(uid); }
        if let Some((id, _)) = self.near.take_if(|n| n.1.elapsed() >= ASK) && !self.state.open && let Some(l) = self.tags.find(&id) {
            self.window(PairPhase::Near, 10); self.state.sensor = id[8..].into(); self.offer = Some(l); self.out.push(Out::Shake);
        }
        if let Some(l) = self.found.take() {
            self.camera = false;
            if let Some(i) = self.all.iter().position(|s| s.label.address == l.address) { let s = self.all.remove(i); if let Some(handle) = s.handle.clone() { self.out.push(Out::Disconnect { handle }); } Self::leave(&s); }
            if self.all.iter().filter(|s| !matches!(s.step, Step::Ending { .. })).count() >= MOST { self.window(PairPhase::Full, 5); }
            else {
                self.window(PairPhase::Connecting, 50);
                self.new = Some(l.clone());
                self.state.hub = self.gift.as_ref().filter(|g| g.taken).map(|g| g.hub.clone()).unwrap_or_default();
                let m = self.desk.ask(&l, &self.called, random()); self.send(m);
                self.all.push(Sensor::new(l));
            }
        }
        self.steps(now);
        self.look(now);
        if let Some(g) = &mut self.giver {
            let m = g.next(random);
            (self.state.hub, self.state.done, self.state.all) = (g.hub.clone(), g.done, g.all);
            let (phase, over) = (g.phase(), g.over());
            if over { self.giver = None; self.out.push(Out::Shake); }
            self.window(phase, 5);
            if let Some(m) = m { self.send(m); }
        }
        if self.state.open && now > self.until { self.state.open = false; self.camera = false; }
        if !self.state.open && !self.camera && self.state.phase != PairPhase::Connecting { self.state.phase = PairPhase::Closed; }
        if self.state.phase != PairPhase::Near { self.offer = None; }
        if self.camera != self.was_camera { self.was_camera = self.camera; self.out.push(Out::Camera { on: self.camera }); }
        if !self.camera { self.state.torch = None; } // the telephone puts its lamp out with the camera
        if let Some(n) = self.afar.news(self.state.open, self.state.phase) { self.told_afar(n); }
        out.append(&mut self.out);
    }
    /// Programs on their way to sensors and boards.
    fn change(&mut self, now: Instant) {
        self.programs.tick(now);
        for d in std::mem::take(&mut self.programs.todo) { match d {
            Do::Fetch { target, version } => self.out.push(Out::Fetch { target, version }),
            Do::Send { sensor, file } => {
                if let Some(w) = self.wires.iter().find(|w| w.sensor == sensor) && let Some(h) = firmware::Head::read(&file) { self.out.push(Out::Flash { port: w.port.clone(), target: h.target().into(), version: h.version().into(), hex: hex(&file[firmware::HEAD..]) }); }
                else if let Some(s) = self.all.iter_mut().find(|s| s.id() == sensor) { s.upload = Some(Upload::new(file)); }
                else { self.programs.failed(&sensor); }
            }
        } }
        for s in &mut self.all { if let (Step::Up { session, .. }, Some(u), Some(handle)) = (&s.step, &mut s.upload, &s.handle) && let Some(w) = u.next(session, now) { self.out.push(Out::Write { handle: handle.clone(), hex: hex(&w) }); } }
        let say = std::mem::take(&mut self.programs.say);
        if self.server { self.out.extend(say.iter().map(|m| Out::Line { text: serde_json::to_string(m).expect("plain data") })); }
    }
    fn steps(&mut self, now: Instant) {
        let mut busy: Vec<String> = self.all.iter().filter_map(|s| s.handle.clone()).collect();
        // the radio makes one connection at a time
        let mut connecting = self.all.iter().any(|s| matches!(s.step, Step::Connecting(_)));
        let mut i = 0;
        while i < self.all.len() {
            let s = &mut self.all[i];
            let end = match &s.step {
                Step::Connecting(at) => at.elapsed() > LIMIT,
                Step::Proving { at, .. } => at.elapsed() > PROOF,
                Step::Up { last, .. } => last.elapsed() > SILENT,
                Step::Ending { at, .. } => at.elapsed() > LAST,
                Step::Seeking => {
                    if let Some(t) = s.lent {
                        if t.elapsed() < handover::LENT { i += 1; continue; }
                        eprintln!("{:?}: the other hub did not get it, looked for again", s.label);
                        (s.lent, s.heard) = (None, now);
                        s.say(FromSource::Link { up: false });
                    }
                    if s.heard.elapsed() > if s.held { SEARCH } else { LIMIT } {
                        let s = self.all.remove(i);
                        if s.held { s.say(FromSource::GivenUp); self.programs.gone(&s.id()); } else { self.failed(&s.label, if s.not.is_empty() { PairPhase::NotFound } else { PairPhase::Refused }); }
                        Self::leave(&s);
                        continue;
                    }
                    if !connecting {
                        let best = self.seen.iter().filter(|(h, x)| x.at.elapsed() < Duration::from_secs(3) && !busy.contains(h) && !s.not.contains(h) && x.address.is_none_or(|a| a == s.label.address)).max_by_key(|(_, x)| (x.address.is_some(), x.dbm));
                        if let Some((h, _)) = best { let h = h.clone(); s.handle = Some(h.clone()); s.step = Step::Connecting(now); busy.push(h.clone()); connecting = true; self.out.push(Out::Connect { handle: h }); }
                    }
                    false
                }
            };
            if end {
                if let Some(handle) = self.all[i].handle.clone() { self.out.push(Out::Disconnect { handle }); }
                let (before, proving) = (self.all.len(), matches!(self.all[i].step, Step::Proving { .. }));
                self.lost(i, proving);
                if self.all.len() < before { continue; }
            }
            i += 1;
        }
    }
    /// A tag was read, and what the server knows of it has come.
    fn shown(&mut self, uid: String) {
        let known = self.tags.find(&uid);
        let teach = self.fresh.take_if(|(_, t)| t.elapsed() < TEACH).filter(|(l, _)| known.as_ref() != Some(l));
        self.camera = false;
        let tie = |me: &mut Self| if let Some(t) = me.tags.tie(&uid) { me.send(t); };
        let phase = match (teach, known) {
            _ if tags::changes(&uid) => PairPhase::TagChanges,
            (Some((l, _)), _) => match self.learn(&uid, &l) { Ok(()) => { tie(self); PairPhase::TagTied } Err(e) => { eprintln!("tag: {e}"); PairPhase::TagUnknown } },
            (None, Some(l)) if self.all.iter().any(|s| s.label.address == l.address && s.up()) => { tie(self); PairPhase::Already }
            (None, Some(l)) => { self.found = Some(l); self.by_tag = true; PairPhase::Connecting }
            (None, None) => PairPhase::TagUnknown,
        };
        self.window(phase, 4);
    }
}
