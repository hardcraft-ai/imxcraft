// SPDX-License-Identifier: Apache-2.0
//! Pairing and the sensors' links, as `sensor-link` does on a board, but one step at a time: the radio is the telephone's.
//! An iPhone does not tell a sensor's address. There the label's sensor is looked for among those that can be heard, the
//! strongest first: one that does not know the label's key does not answer to it.
use crate::{In, Kept, Out, hex, random, unhex};
use hub::external::Line;
use hub_ipc::{FromSource, Handover, PairPhase, PairRequest, PairState, SOURCE_PROTOCOL};
use pairing::{for_hub, handover, near::Ear, tags::{self, Tags}};
use sensor_proto::{Label, Message, Session, VERSION};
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
}
impl Sensor {
    fn new(label: Label) -> Sensor { Sensor { label, step: Step::Seeking, handle: None, pipe: None, held: false, heard: Instant::now(), count: 0, lost: 0, waves: 0, dbm: None, told: None, not: vec![], moved: false } }
    fn say(&self, m: FromSource) { if let Some(p) = &self.pipe { p.borrow_mut().said.push_back(m); } }
    fn up(&self) -> bool { matches!(self.step, Step::Up { .. }) }
    fn id(&self) -> String { handover::text(&self.label.address) }
}
struct Seen { at: Instant, dbm: i32, address: Option<[u8; 6]> }

pub struct Sensors {
    pub state: PairState, pub camera: bool, pub server: bool, /// Something to keep has changed.
    pub keep: Option<()>,
    all: Vec<Sensor>, seen: HashMap<String, Seen>, known: Vec<(String, [u8; 6])>, waiting: Waiting,
    tags: Tags, ties: Rc<RefCell<Option<String>>>, desk: handover::Desk, ear: Ear,
    new: Option<Label>, fresh: Option<(Label, Instant)>, by_tag: bool, until: Instant,
    asked: Option<(String, Instant)>, near: Option<(String, Instant)>, offer: Option<Label>,
    out: Vec<Out>, found: Option<Label>, tag: Option<String>, was_camera: bool,
}
impl Sensors {
    pub(crate) fn new(kept: &Kept, near: i32) -> (Sensors, impl FnMut() -> Option<Box<dyn Line>> + use<>) {
        let (ties, waiting) = (Rc::new(RefCell::new(kept.ties.clone())), Waiting::default());
        let known = kept.known.iter().filter_map(|(h, a)| Some((h.clone(), handover::bytes(a)?))).collect();
        let w = waiting.clone();
        (Sensors { state: PairState::default(), camera: false, server: false, keep: None, all: vec![], seen: HashMap::new(), known, waiting, tags: Self::tags(&ties, kept.key.as_deref()), ties, desk: Default::default(), ear: Ear::new(near),
            new: None, fresh: None, by_tag: false, until: Instant::now(), asked: None, near: None, offer: None, out: vec![], found: None, tag: None, was_camera: false }, move || w.borrow_mut().pop_front())
    }
    fn tags(ties: &Rc<RefCell<Option<String>>>, key: Option<&str>) -> Tags {
        let (was, to) = (ties.borrow().clone(), ties.clone());
        Tags::load(was.as_deref(), Box::new(move |t| { *to.borrow_mut() = Some(t.into()); Ok(()) }), random, key)
    }
    pub fn key(&mut self, key: &str) { self.tags = Self::tags(&self.ties, Some(key)); }
    pub fn kept(&self) -> (Option<String>, Vec<(String, String)>) { (self.ties.borrow().clone(), self.known.iter().map(|(h, a)| (h.clone(), handover::text(a))).collect()) }
    fn learn(&mut self, id: &str, l: &Label) -> std::io::Result<()> { self.tags.learn(id, l)?; self.keep = Some(()); Ok(()) }
    fn send(&mut self, m: Handover) { if self.server { self.out.push(Out::Line { text: serde_json::to_string(&m).expect("plain data") }); } }
    fn window(&mut self, phase: PairPhase, seconds: u64) { self.state.open = true; self.state.phase = phase; self.until = Instant::now() + Duration::from_secs(seconds); }

    pub fn code(&mut self, t: &str) { match Label::parse(t) { Some(l) => { self.found = Some(l); self.by_tag = false; } None => self.state.phase = PairPhase::OtherCode } }
    pub fn ask(&mut self, r: PairRequest) {
        match r {
            PairRequest::Tag { uid } => match self.tags.ask(&uid).filter(|_| self.server && !tags::changes(&uid) && self.fresh.as_ref().is_none_or(|f| f.1.elapsed() >= TEACH)) {
                Some(q) => { self.send(q); self.asked = Some((uid, Instant::now())); }
                None => self.tag = Some(uid),
            },
            PairRequest::Accept => if let Some(l) = self.offer.take() { self.found = Some(l); self.by_tag = true; },
            PairRequest::Toggle => self.ask(if self.state.phase == PairPhase::Near { PairRequest::Accept } else if self.state.open { PairRequest::Close } else { PairRequest::Open }),
            PairRequest::Forget => { self.fresh = None; for i in (0..self.all.len()).rev() { self.let_go(i, false); } self.state.paired = false; }
            PairRequest::Open => { self.window(PairPhase::Looking, LOOK.as_secs()); self.camera = true; }
            PairRequest::Close => { self.state.open = false; self.camera = false; }
        }
    }
    /// Its last packets are still heard; the radio's link ends after them.
    fn let_go(&mut self, i: usize, moved: bool) {
        let mut s = self.all.remove(i);
        self.ear.leave(s.label.address); // it may lie beside the telephone
        s.moved = moved;
        let handle = s.handle.clone();
        match (std::mem::replace(&mut s.step, Step::Seeking), handle) {
            (Step::Up { session, .. }, Some(handle)) => { self.out.push(Out::Write { handle, hex: hex(&session.stop()) }); s.step = Step::Ending { at: Instant::now(), session }; self.all.push(s); }
            (step, handle) => { if !matches!(step, Step::Seeking) && let Some(handle) = handle { self.out.push(Out::Disconnect { handle }); } Self::leave(&s); }
        }
    }
    fn leave(s: &Sensor) { if s.moved { s.say(FromSource::LetGo); } if let Some(p) = &s.pipe { p.borrow_mut().open = false; } }

    pub fn tell(&mut self, i: In) {
        let now = Instant::now();
        match i {
            In::Seen { handle, address, dbm, free } => {
                let address = address.and_then(|a| handover::bytes(&a.replace(':', ""))).or_else(|| self.known.iter().find(|k| k.0 == handle).map(|k| k.1));
                if free { self.seen.insert(handle, Seen { at: now, dbm, address }); if self.seen.len() > 32 { self.seen.retain(|_, s| s.at.elapsed() < Duration::from_secs(10)); } }
                let Some(a) = address else { return };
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
            In::Level { handle, dbm } => if let Some(s) = self.all.iter_mut().find(|s| s.handle.as_ref() == Some(&handle)) { s.dbm = Some(dbm).filter(|d| (-110..20).contains(d)); },
            In::Lost { handle, why } => {
                self.seen.remove(&handle);
                if let Some(i) = self.all.iter().position(|s| s.handle.as_ref() == Some(&handle)) { if !why.is_empty() { eprintln!("{:?}: {why}", self.all[i].label); } self.lost(i, false); }
            }
            In::Tag { uid } => { self.out.push(Out::Shake); self.ask(PairRequest::Tag { uid }); }
            In::CameraFailed => { self.camera = false; self.window(PairPhase::NoCamera, 4); }
            In::Line { text } => if let Ok(m) = serde_json::from_str(&text) { self.hear(m); },
            In::Battery { .. } | In::Net { .. } => {}
        }
    }
    fn data(&mut self, i: usize, b: Vec<u8>, now: Instant) {
        let s = &mut self.all[i];
        let id = s.id();
        let (session, first) = match &mut s.step { Step::Proving { session, .. } => (session, true), Step::Up { session, .. } | Step::Ending { session, .. } => (session, false), _ => return };
        // only now is it known that the sensor has the key too
        let Some((count, age, m)) = session.open(&b) else { return };
        if first {
            let Step::Proving { session, .. } = std::mem::replace(&mut s.step, Step::Seeking) else { return };
            s.step = Step::Up { last: now, session };
            (s.count, s.lost, s.told) = (0, 0, None);
            let new = !s.held; s.held = true; s.not.clear();
            // the hub's end may have been closed by the hub itself
            if s.pipe.as_ref().is_none_or(|p| !p.borrow().open) {
                let p = Rc::new(RefCell::new(Pipe { said: [FromSource::Hello { protocol: SOURCE_PROTOCOL, name: "hub-phone".into(), version: env!("CARGO_PKG_VERSION").into(), sensor: Some(id.clone()) }].into(), open: true }));
                self.waiting.borrow_mut().push_back(Box::new(End(p.clone())));
                s.pipe = Some(p);
            }
            s.say(FromSource::Link { up: true });
            let (label, handle) = (s.label.clone(), s.handle.clone().unwrap_or_default());
            if !self.known.iter().any(|k| k.0 == handle && k.1 == label.address) { self.known.retain(|k| k.0 != handle && k.1 != label.address); if self.known.len() >= 32 { self.known.remove(0); } self.known.push((handle, label.address)); self.keep = Some(()); }
            self.state.paired = true;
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
        s.say(for_hub(s.waves, age, &m));
        if s.told.is_none_or(|t| t.elapsed() > Duration::from_secs(3)) { s.told = Some(now); s.say(FromSource::Sensor(hub_ipc::Sensor { id, dbm: s.dbm, sent: count, lost: s.lost, ..Default::default() })); }
    }
    fn shows(&self, l: &Label) -> bool { self.state.phase == PairPhase::Connecting && self.new.as_ref().is_some_and(|n| n.address == l.address) }
    /// The link is no more. `refused`: it was there, but the key was not answered.
    fn lost(&mut self, i: usize, refused: bool) {
        let s = &mut self.all[i];
        if matches!(s.step, Step::Ending { .. }) { Self::leave(&self.all.remove(i)); return; }
        let handle = s.handle.take();
        let tried = refused || matches!(s.step, Step::Proving { .. });
        if s.up() { s.say(FromSource::Link { up: false }); }
        s.step = Step::Seeking;
        let sure = handle.as_ref().and_then(|h| self.seen.get(h)).is_some_and(|x| x.address.is_some());
        if tried && !s.held && let Some(h) = handle { s.not.push(h); if sure { let l = s.label.clone(); self.all.remove(i); self.failed(&l, PairPhase::Refused); } }
    }
    fn failed(&mut self, l: &Label, phase: PairPhase) { if self.shows(l) { self.window(phase, 5); } }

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
        let held: Vec<_> = self.all.iter().filter(|s| s.held && !matches!(s.step, Step::Ending { .. })).map(|s| s.label.clone()).collect();
        let (answer, gone) = self.desk.hear(&m, &held, random());
        if let Some(i) = gone.and_then(|a| self.all.iter().position(|s| s.label.address == a)) {
            self.let_go(i, true);
            self.state.paired = self.all.iter().any(|s| s.held && !matches!(s.step, Step::Ending { .. }));
            if !self.state.open { self.window(PairPhase::Moved, 6); }
        }
        if let Some(a) = answer { self.send(a); }
    }

    pub fn tick(&mut self, out: &mut Vec<Out>) {
        let now = Instant::now();
        if let Some(a) = self.asked.take_if(|a| a.1.elapsed() > ASK) { self.tag = Some(a.0); }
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
                let m = self.desk.ask(&l, random()); self.send(m);
                self.all.push(Sensor::new(l));
            }
        }
        self.steps(now);
        if self.state.open && now > self.until { self.state.open = false; self.camera = false; }
        if !self.state.open && !self.camera && self.state.phase != PairPhase::Connecting { self.state.phase = PairPhase::Closed; }
        if self.state.phase != PairPhase::Near { self.offer = None; }
        if self.camera != self.was_camera { self.was_camera = self.camera; self.out.push(Out::Camera { on: self.camera }); }
        out.append(&mut self.out);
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
                    if s.heard.elapsed() > if s.held { SEARCH } else { LIMIT } {
                        let s = self.all.remove(i);
                        if s.held { s.say(FromSource::GivenUp); } else { self.failed(&s.label, if s.not.is_empty() { PairPhase::NotFound } else { PairPhase::Refused }); }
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
