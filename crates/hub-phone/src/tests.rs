// SPDX-License-Identifier: Apache-2.0
use super::*;
use hub_ipc::{Handover, PairPhase};
use sensor_proto::{LIGHT, Label, Message, Session, Validity};
use std::{thread::sleep, time::{Duration, Instant}};

const L: Label = Label { address: [0xc0, 1, 2, 3, 4, 5], key: [7; 16] };
/// A sensor at the other end of the telephone's radio.
struct Sensor { label: Label, number: [u8; 16], s: Option<Session>, address: bool, stopped: bool }
struct Rig { p: Phone, s: Sensor, t: Instant, orders: Vec<Out> }
impl Rig {
    fn new(kept: &str, address: bool) -> Rig { let mut p = Phone::new(true, kept, -35); p.tick(0.0); Rig { p, s: Sensor { label: L, number: [9; 16], s: None, address, stopped: false }, t: Instant::now(), orders: vec![] } }
    fn tell(&mut self, i: In) { assert!(self.p.tell(&serde_json::to_string(&i).unwrap())); }
    /// Some rounds of the hub, with the sensor answering as the real one.
    fn run(&mut self, rounds: u32) {
        for _ in 0..rounds {
            sleep(Duration::from_millis(5));
            if self.s.s.is_none() { let a = self.s.address.then(|| "C0:01:02:03:04:05".into()); self.tell(In::Seen { handle: "h".into(), address: a, dbm: -60, free: true }); }
            self.p.tick(self.t.elapsed().as_millis() as f64);
            for o in serde_json::from_str::<Vec<Out>>(&self.p.orders()).unwrap() {
                match &o {
                    Out::Connect { handle } => { assert_eq!(handle, "h"); let hex = hex(&[&[1][..], &self.s.number].concat()); self.tell(In::Hello { handle: "h".into(), hex }); }
                    Out::Write { hex, .. } if self.s.s.as_ref().map_or(false, |s| s.is_stop(&unhex(hex).unwrap())) => self.s.stopped = true,
                    Out::Write { hex, .. } => self.s.s = Session::accept_sealed(&self.s.label.key, &self.s.number, &unhex(hex).unwrap()),
                    Out::Disconnect { .. } => self.s.s = None,
                    _ => {}
                }
                self.orders.push(o);
            }
            if !self.s.stopped && let Some(s) = &mut self.s.s { let hex = hex(&s.seal(&Message::Value { what: LIGHT, validity: Validity::Valid, milli: 364_000 }, 5)); self.tell(In::Data { handle: "h".into(), hex }); }
        }
    }
    fn pair(&mut self) { self.p.sensors.ask(hub_ipc::PairRequest::Open); self.run(1); assert_eq!(self.orders.last(), Some(&Out::Camera { on: true })); self.p.code(&L.text()); self.run(8); }
    fn light(&self) -> Option<f32> { self.p.last.values.iter().find(|v| v.value == Some(364.0)).and_then(|v| v.value) }
    fn phase(&self) -> PairPhase { self.p.sensors.state.phase }
    fn kept(&self) -> String { self.orders.iter().rev().find_map(|o| if let Out::Keep { text } = o { Some(text.clone()) } else { None }).unwrap() }
}

#[test] fn simulator_runs_sounds_and_draws() {
    let mut p = Phone::new(true, "", -35);
    let mut sounds = vec![];
    for t in 0..12_000 { p.tick(t as f64 * 20.0); if t % 1_500 == 0 { p.asked.borrow_mut().push(Ask::Hub(ToHub::NextScenario)); } sounds.extend(serde_json::from_str::<Vec<Out>>(&p.orders()).unwrap()); }
    p.frame(12, 0);
    assert!(sounds.iter().any(|o| matches!(o, Out::Sound { .. })) && sounds.contains(&Out::Quiet), "{sounds:?}");
    assert!(p.last.source == "sim" && p.rgba.chunks(4).any(|c| c[0] > 200) && !Phone::sound("high", 1.0).is_empty());
    if let Ok(d) = std::env::var("PICTURES") { std::fs::write(format!("{d}/phone.ppm"), [b"P6 480 800 255\n".to_vec(), p.rgba.chunks(4).flat_map(|c| [c[0], c[1], c[2]]).collect()].concat()).unwrap(); }
}
#[test] fn label_pairs_the_sensor_whether_or_not_the_telephone_tells_addresses() {
    for address in [true, false] {
        let mut r = Rig::new("", address); r.pair();
        assert_eq!((r.phase(), r.light(), r.p.last.source.as_str(), r.p.last.link), (PairPhase::Paired, Some(364.0), "live", true));
        assert!(r.orders.contains(&Out::Shake) && r.orders.contains(&Out::Camera { on: false }));
    }
}
#[test] fn a_sensor_with_another_key_is_not_taken() {
    let mut r = Rig::new("", true); r.s.label.key = [8; 16]; r.pair();
    assert!(r.light().is_none() && r.p.last.source == "sim");
    r.tell(In::Lost { handle: "h".into(), why: "ended by the sensor".into() });
    assert!(r.p.sensors.state.open && !r.p.sensors.state.paired);
}
#[test] fn a_link_that_breaks_is_an_alarm_and_is_made_again() {
    let mut r = Rig::new("", true); r.pair();
    r.tell(In::Lost { handle: "h".into(), why: String::new() }); r.p.tick(r.t.elapsed().as_millis() as f64);
    assert!(!r.p.last.link);
    r.s.s = None; r.run(8); assert!(r.p.last.link && r.light().is_some());
}
#[test] fn letting_go_returns_to_the_simulator() {
    let mut r = Rig::new("", true); r.pair();
    for a in [Ask::Pair(hub_ipc::PairRequest::Forget), Ask::Pair(hub_ipc::PairRequest::Close), Ask::Hub(ToHub::UseSimulator)] { r.p.asked.borrow_mut().push(a); }
    r.run(100);
    assert!(r.s.stopped && r.orders.contains(&Out::Disconnect { handle: "h".into() }) && r.p.last.source == "sim" && r.p.last.alerts.is_empty(), "{:?}", r.p.last.alerts);
}
#[test] fn a_tag_and_nearness_pair_after_a_restart() {
    let mut r = Rig::new("", false); r.pair();
    r.tell(In::Tag { uid: "04a1b2c3".into() }); r.run(3); assert_eq!(r.phase(), PairPhase::TagTied);
    let kept = r.kept(); assert!(!kept.contains("04a1b2c3"));
    let mut t = Rig::new(&kept, false); t.tell(In::Tag { uid: "04a1b2c3".into() }); t.run(8); assert_eq!((t.phase(), t.light()), (PairPhase::Paired, Some(364.0)));
    // an iPhone knows whose advertisement it is from the first pairing
    let mut n = Rig::new(&kept, false);
    for _ in 0..2 { n.tell(In::Seen { handle: "h".into(), address: None, dbm: -30, free: true }); }
    n.run(1); assert_eq!(n.phase(), PairPhase::Near);
    n.p.asked.borrow_mut().push(Ask::Pair(hub_ipc::PairRequest::Accept)); n.run(8); assert_eq!(n.phase(), PairPhase::Paired);
}
#[test] fn another_hub_takes_the_sensor_over() {
    let mut r = Rig::new("", true); r.tell(In::Net { up: true }); r.pair();
    let mut other = pairing::handover::Desk::default();
    let say = |r: &mut Rig, m: &Handover| { let n = r.orders.len(); r.tell(In::Line { text: serde_json::to_string(m).unwrap() }); r.run(1); r.orders[n..].iter().find_map(|o| if let Out::Line { text } = o { serde_json::from_str::<Handover>(text).ok() } else { None }) };
    let held = say(&mut r, &other.ask(&L, [3; 16])).expect("it is held here");
    let release = other.hear(&held, &[], [0; 16]).0.unwrap();
    assert!(matches!(say(&mut r, &release), Some(Handover::SensorGone { .. })));
    r.run(100);
    assert!(r.s.stopped && r.p.last.source == "sim" && r.p.last.alerts.is_empty());
}
#[test] fn server_label_is_taken_and_nonsense_is_not() {
    let key = "5a".repeat(32); let l = format!("IMXHUB1:tok-1:{key}:wss://example.org/ingest");
    assert_eq!(server(&l), Some(("tok-1", key.as_str(), "wss://example.org/ingest")));
    for bad in ["IMXHUB1:", "IMXHUB1:a:b:wss://x", &l.replace("wss", "ws"), &l.replace("5a5a", "zz5a")] { assert_eq!(server(bad), None); }
    let mut r = Rig::new("", true); r.p.code(&l); r.run(1);
    assert!(r.orders.contains(&Out::Server { url: "wss://example.org/ingest".into(), token: "tok-1".into() }) && r.kept().contains(&key) && r.p.last.notice.is_some());
}
