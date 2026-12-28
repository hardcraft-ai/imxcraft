// SPDX-License-Identifier: Apache-2.0
use super::*;
use hub_ipc::{Handover, PairPhase};
use sensor_proto::{LIGHT, Label, Message, Session, Validity};
use std::{thread::sleep, time::{Duration, Instant}};

const L: Label = Label { address: [0xc0, 1, 2, 3, 4, 5], key: [7; 16] };
/// A sensor at the other end of the telephone's radio.
struct Sensor { label: Label, number: [u8; 16], s: Option<Session>, address: bool, stopped: bool, hub: Option<[u8; 3]> }
struct Rig { p: Phone, s: Sensor, t: Instant, orders: Vec<Out> }
impl Rig {
    fn new(kept: &str, address: bool) -> Rig { let mut p = Phone::new(true, kept, -35); p.tick(0.0); Rig { p, s: Sensor { label: L, number: [9; 16], s: None, address, stopped: false, hub: None }, t: Instant::now(), orders: vec![] } }
    fn tell(&mut self, i: In) { assert!(self.p.tell(&serde_json::to_string(&i).unwrap())); }
    /// Some rounds of the hub, with the sensor answering as the real one.
    fn run(&mut self, rounds: u32) {
        for _ in 0..rounds {
            sleep(Duration::from_millis(5));
            if self.s.s.is_none() { let a = self.s.address.then(|| "C0:01:02:03:04:05".into()); self.tell(In::Seen { handle: "h".into(), address: a, dbm: -60, free: true, about: None }); }
            self.p.tick(self.t.elapsed().as_millis() as f64);
            for o in serde_json::from_str::<Vec<Out>>(&self.p.orders()).unwrap() {
                match &o {
                    Out::Connect { handle } => { assert_eq!(handle, "h"); let hex = hex(&[&[1][..], &self.s.number].concat()); self.tell(In::Hello { handle: "h".into(), hex }); }
                    Out::Write { hex, .. } if self.s.s.as_ref().map_or(false, |s| s.is_stop(&unhex(hex).unwrap())) => self.s.stopped = true,
                    Out::Write { hex, .. } if self.s.s.is_some() => self.s.hub = self.s.s.as_ref().and_then(|s| s.is_hub(&unhex(hex).unwrap())),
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

#[test] fn alarms_sound_and_are_drawn() {
    let mut p = Phone::new(true, "", -35);
    p.feed = Feed::Sim(hub_sim::Sim::new(p.f.clone(), 1));
    let mut sounds = vec![];
    for t in 0..12_000 { p.tick(t as f64 * 20.0); if t % 1_500 == 0 { p.asked.borrow_mut().push(Ask::Hub(ToHub::NextScenario)); } sounds.extend(serde_json::from_str::<Vec<Out>>(&p.orders()).unwrap()); }
    p.frame(12, 0);
    assert!(sounds.iter().any(|o| matches!(o, Out::Sound { .. })) && sounds.contains(&Out::Quiet), "{sounds:?}");
    assert!(p.last.source == "sim" && p.rgba.chunks(4).any(|c| c[0] > 200) && !Phone::sound("high", 1.0).is_empty());
    if let Ok(d) = std::env::var("PICTURES") { std::fs::write(format!("{d}/phone.ppm"), [b"P6 480 800 255\n".to_vec(), p.rgba.chunks(4).flat_map(|c| [c[0], c[1], c[2]]).collect()].concat()).unwrap(); }
}
#[test] fn without_a_sensor_nothing_is_made_up_and_the_server_hears_little() {
    let mut p = Phone::new(true, "", -35);
    assert!(p.tell(&serde_json::to_string(&In::Net { up: true }).unwrap()));
    let mut said = vec![];
    for t in 0..3_000 { p.tick(t as f64 * 20.0); said.extend(serde_json::from_str::<Vec<Out>>(&p.orders()).unwrap()); }
    let states: Vec<_> = lines::<FromHub>(&said).into_iter().map(|m| if let FromHub::State(s) = m { s } else { panic!("{m:?}") }).collect();
    assert!(states.iter().all(|s| s.source == "none" && s.alerts.is_empty() && s.values.iter().all(|v| v.status == "not_measured" && v.value.is_none())));
    assert!((12..=14).contains(&states.len()), "{} in a minute", states.len());
    assert!(!said.iter().any(|o| matches!(o, Out::Sound { .. })));
}
#[test] fn label_pairs_the_sensor_whether_or_not_the_telephone_tells_addresses() {
    for address in [true, false] {
        let mut r = Rig::new("", address); r.pair();
        assert_eq!((r.phase(), r.light(), r.p.last.source.as_str(), r.p.last.link), (PairPhase::Paired, Some(364.0), "live", true));
        assert!(r.orders.contains(&Out::Shake) && r.orders.contains(&Out::Camera { on: false }));
    }
}
#[test] fn a_silent_sensor_is_told_in_words_until_it_is_back() {
    let mut r = Rig::new("", true); r.pair();
    assert_eq!(r.p.alarm(), "");
    r.tell(In::Lost { handle: "h".into(), why: "gone".into() }); r.s.s = None;
    let t = r.t.elapsed().as_millis() as f64;
    for i in 0..60 { r.p.tick(t + i as f64 * 100.0); }
    assert_eq!(r.p.alarm(), "Radioyhteys poikki");
}
#[test] fn a_board_on_the_wire_measures_and_its_silence_and_absence_are_alarms() {
    let mut p = Phone::new(true, "", -35);
    let t = Instant::now();
    let say = |p: &mut Phone, line: &str| { assert!(p.tell(&serde_json::to_string(&In::Wired { port: "u".into(), line: line.into() }).unwrap())); p.tick(t.elapsed().as_millis() as f64); };
    let wait = |p: &mut Phone, ms: u64| for _ in 0..ms / 20 { sleep(Duration::from_millis(20)); p.tick(t.elapsed().as_millis() as f64); };
    let (hello, air) = (r#"{"t":"hello","protocol":1,"name":"board","version":"1","sensor":"ab"}"#, r#"{"t":"metric","name":"AIR","value":21.5,"validity":"valid"}"#);
    p.tick(0.0);
    say(&mut p, air); say(&mut p, "boot: something else");
    assert_eq!(p.last.source, "none", "nothing before its hello");
    say(&mut p, hello); say(&mut p, air); wait(&mut p, 300);
    assert!(p.last.source == "live" && p.last.link && p.last.values.iter().any(|v| v.name == "AIR" && v.value == Some(21.5)));
    wait(&mut p, 5_000);
    assert!(!p.last.link && p.alarm().contains("Radioyhteys poikki"), "silent: {}", p.alarm());
    say(&mut p, air); wait(&mut p, 300);
    assert!(p.last.link, "and it goes on by itself");
    assert!(p.tell(r#"{"t":"wired_gone","port":"u"}"#)); wait(&mut p, 300);
    assert!(!p.last.link);
    say(&mut p, hello); say(&mut p, air); wait(&mut p, 300);
    assert!(p.last.link && p.last.source == "live", "plugged in again");
}
#[test] fn a_sensor_with_another_key_is_not_taken() {
    let mut r = Rig::new("", true); r.s.label.key = [8; 16]; r.pair();
    assert!(r.light().is_none() && r.p.last.source == "none");
    r.tell(In::Lost { handle: "h".into(), why: "ended by the sensor".into() });
    assert!(r.p.sensors.state.open && !r.p.sensors.state.paired);
}
#[test] fn a_link_that_breaks_is_an_alarm_and_is_made_again() {
    let mut r = Rig::new("", true); r.pair();
    r.tell(In::Lost { handle: "h".into(), why: String::new() }); r.p.tick(r.t.elapsed().as_millis() as f64);
    assert!(!r.p.last.link);
    r.s.s = None; r.run(8); assert!(r.p.last.link && r.light().is_some());
}
#[test] fn who_is_around_is_told_and_heard() {
    use sensor_proto::air::{About, AboutHub, Use};
    let mut r = Rig::new("", true);
    let told = |r: &Rig| r.orders.iter().rev().find_map(|o| if let Out::Air { hex } = o { AboutHub::read(&unhex(hex).unwrap()) } else { None });
    r.p.name("Model 7");
    r.tell(In::Battery { percent: 80, charging: true, minutes_full: Some(30), board: [("BATTERY_MA".to_string(), 500.0)].into() });
    r.pair();
    let me = r.s.hub.expect("the sensor was told whose it is");
    for _ in 0..12 { sleep(Duration::from_millis(90)); r.run(1); }
    assert_eq!(told(&r), Some(AboutHub { id: me, sensors: 1, battery: Some(80), name: AboutHub::name("Model 7") }));
    // the same number after a restart
    assert_eq!(Rig::new(&r.kept(), true).p.kept.id, Some(hex(&me)));
    r.tell(In::Seen { handle: "h".into(), address: Some("C0:01:02:03:04:05".into()), dbm: -50, free: false, about: Some(hex(&About { state: Use::InUse, hub: Some(me), since_s: 3, dbm: Some(-52) }.bytes())) });
    r.tell(In::SeenHub { hex: hex(&AboutHub { id: [1; 3], name: AboutHub::name("other"), ..Default::default() }.bytes()), dbm: -70 });
    for _ in 0..12 { sleep(Duration::from_millis(90)); r.run(1); }
    let (a, b) = (&r.p.last.around, &r.p.last.board);
    assert_eq!((a.len(), a[0].mine, a[0].hub_name.as_deref(), a[1].name.as_str(), b.len()), (2, true, Some("Model 7"), "other", 1));
}
#[test] fn letting_go_leaves_nothing_to_measure() {
    let mut r = Rig::new("", true); r.pair();
    for a in [Ask::Pair(hub_ipc::PairRequest::Forget), Ask::Pair(hub_ipc::PairRequest::Close), Ask::Hub(ToHub::UseSimulator)] { r.p.asked.borrow_mut().push(a); }
    r.run(100);
    assert!(r.s.stopped && r.orders.contains(&Out::Disconnect { handle: "h".into() }) && r.p.last.source == "none" && r.p.last.alerts.is_empty(), "{:?}", r.p.last.alerts);
}
#[test] fn a_tag_and_nearness_pair_after_a_restart() {
    let mut r = Rig::new("", false); r.pair();
    r.tell(In::Tag { uid: "04a1b2c3".into() }); r.run(3); assert_eq!(r.phase(), PairPhase::TagTied);
    let kept = r.kept(); assert!(!kept.contains("04a1b2c3"));
    let mut t = Rig::new(&kept, false); t.tell(In::Tag { uid: "04a1b2c3".into() }); t.run(8); assert_eq!((t.phase(), t.light()), (PairPhase::Paired, Some(364.0)));
    // an iPhone knows whose advertisement it is from the first pairing
    let mut n = Rig::new(&kept, false);
    for _ in 0..2 { n.tell(In::Seen { handle: "h".into(), address: None, dbm: -30, free: true, about: None }); }
    n.run(1); assert_eq!(n.phase(), PairPhase::Near);
    n.p.asked.borrow_mut().push(Ask::Pair(hub_ipc::PairRequest::Accept)); n.run(8); assert_eq!(n.phase(), PairPhase::Paired);
}
#[test] fn another_hub_takes_the_sensor_over() {
    let mut r = Rig::new("", true); r.tell(In::Net { up: true }); r.pair();
    let mut other = pairing::handover::Desk::default();
    let say = |r: &mut Rig, m: &Handover| { let n = r.orders.len(); r.tell(In::Line { text: serde_json::to_string(m).unwrap() }); r.run(1); r.orders[n..].iter().find_map(|o| if let Out::Line { text } = o { serde_json::from_str::<Handover>(text).ok() } else { None }) };
    let held = say(&mut r, &other.ask(&L, "other", [3; 16])).expect("it is held here");
    let release = other.hear(&held, &[], [0; 16]).0.unwrap();
    assert_eq!(say(&mut r, &release), None, "lent, not gone");
    for _ in 0..12 { sleep(Duration::from_millis(50)); r.run(1); }
    assert!(r.s.stopped && r.p.last.source == "live" && r.s.s.is_none(), "it is free for the other hub, and still watched over here");
    let taken = other.taken(&L).unwrap();
    assert!(matches!(say(&mut r, &taken), Some(Handover::SensorGone { .. })));
    r.run(100);
    assert!(r.p.last.source == "none" && r.p.last.alerts.is_empty());
}
#[test] fn a_sensor_the_other_hub_did_not_get_is_looked_for_again() {
    let mut r = Rig::new("", true); r.tell(In::Net { up: true }); r.pair();
    let mut other = pairing::handover::Desk::default();
    let say = |r: &mut Rig, m: &Handover| { let n = r.orders.len(); r.tell(In::Line { text: serde_json::to_string(m).unwrap() }); r.run(1); r.orders[n..].iter().find_map(|o| if let Out::Line { text } = o { serde_json::from_str::<Handover>(text).ok() } else { None }) };
    let held = say(&mut r, &other.ask(&L, "other", [3; 16])).unwrap();
    let release = other.hear(&held, &[], [0; 16]).0.unwrap();
    say(&mut r, &release);
    for _ in 0..12 { sleep(Duration::from_millis(50)); r.run(1); }
    assert!(r.s.s.is_none());
    r.p.sensors.lent_long_ago();
    r.run(20);
    assert!(r.s.s.is_some() && r.p.last.source == "live", "it is here again");
}
fn lines<T: serde::de::DeserializeOwned>(o: &[Out]) -> Vec<T> { o.iter().filter_map(|o| if let Out::Line { text } = o { serde_json::from_str(text).ok() } else { None }).collect() }
#[test] fn all_sensors_go_to_a_hub_that_is_heard() {
    let mut r = Rig::new("", true); r.tell(In::Net { up: true }); r.pair();
    let give = || hub_ipc::PairRequest::Give { to: "070809".into() };
    r.p.sensors.ask(give()); r.run(1); assert_ne!(r.phase(), PairPhase::Giving, "it is not heard");
    r.tell(In::SeenHub { hex: hex(&sensor_proto::air::AboutHub { id: [7, 8, 9], name: sensor_proto::air::AboutHub::name("other"), ..Default::default() }.bytes()), dbm: -50 });
    r.orders.clear(); r.p.sensors.ask(give()); r.run(1);
    let m = lines::<Handover>(&r.orders).into_iter().find(|m| matches!(m, Handover::SensorGive { .. })).unwrap();
    assert!(pairing::give::Gift::offered(&m, [7, 8, 9]).unwrap().is_sound(&L));
    assert_eq!((r.phase(), r.p.sensors.state.hub.as_str(), r.p.sensors.state.all, r.p.last.source.as_str()), (PairPhase::Giving, "other", 1, "live"));
    // the other hub does as if the label had been shown to it
    let mut other = pairing::handover::Desk::default();
    let say = |r: &mut Rig, m: &Handover| { r.orders.clear(); r.tell(In::Line { text: serde_json::to_string(m).unwrap() }); r.run(1); lines::<Handover>(&r.orders).into_iter().find(|m| matches!(m, Handover::SensorHeld { .. })) };
    let held = say(&mut r, &other.ask(&L, "other", [3; 16])).unwrap();
    let release = other.hear(&held, &[], [0; 16]).0.unwrap(); say(&mut r, &release); r.run(10);
    assert_eq!(r.phase(), PairPhase::Giving);
    let taken = other.taken(&L).unwrap(); say(&mut r, &taken); r.run(100);
    assert_eq!((r.phase(), r.p.sensors.state.done), (PairPhase::Given, 1));
    assert!(r.p.last.source == "none" && r.p.last.alerts.is_empty());
}
#[test] fn who_has_the_sensors_asks_when_another_hub_is_beside_it() {
    let mut r = Rig::new("", true); r.tell(In::Net { up: true });
    let beside = |r: &mut Rig, dbm| for _ in 0..12 { r.tell(In::SeenHub { hex: hex(&sensor_proto::air::AboutHub { id: [7, 8, 9], name: sensor_proto::air::AboutHub::name("other"), ..Default::default() }.bytes()), dbm }); };
    beside(&mut r, -60); beside(&mut r, -33); r.run(1); assert_ne!(r.phase(), PairPhase::Beside, "nothing to give");
    r.pair(); r.p.sensors.ask(hub_ipc::PairRequest::Close); r.run(1); beside(&mut r, -60); beside(&mut r, -33); r.run(1);
    assert_eq!((r.phase(), r.p.sensors.state.hub.as_str(), r.p.sensors.state.sensor.as_str()), (PairPhase::Beside, "other", "070809"));
    r.orders.clear(); r.run(5); assert!(!lines::<Handover>(&r.orders).iter().any(|m| matches!(m, Handover::SensorGive { .. })), "nothing moves without a touch");
}
#[test] fn what_the_other_hub_does_not_take_stays() {
    let mut r = Rig::new("", true); r.tell(In::Net { up: true }); r.pair();
    r.tell(In::SeenHub { hex: hex(&sensor_proto::air::AboutHub { id: [7, 8, 9], ..Default::default() }.bytes()), dbm: -50 });
    r.orders.clear(); r.p.sensors.ask(hub_ipc::PairRequest::Give { to: "070809".into() }); r.run(1);
    let m = lines::<Handover>(&r.orders).into_iter().find(|m| matches!(m, Handover::SensorGive { .. })).unwrap();
    let no = pairing::give::Gift::offered(&m, [7, 8, 9]).unwrap().not_taken(hub_ipc::NotTaken::Full);
    r.tell(In::Line { text: serde_json::to_string(&no).unwrap() }); r.run(5);
    assert_eq!((r.phase(), r.p.sensors.state.done, r.p.last.source.as_str(), r.light()), (PairPhase::GivenPart, 0, "live", Some(364.0)));
}
#[test] fn a_given_sensor_comes_when_its_label_is_known_here() {
    let mut r = Rig::new("", true); r.tell(In::Net { up: true }); r.pair(); // now its label is known
    r.p.sensors.ask(hub_ipc::PairRequest::Forget); r.run(100); assert!(!r.p.sensors.state.paired);
    r.s.stopped = false;
    let me = r.p.sensors.id();
    let offer = |l: Label| pairing::give::Giver::new(me, "", "other", vec![l]).next(|| [5; 16]).unwrap();
    r.orders.clear(); r.tell(In::Line { text: serde_json::to_string(&offer(Label { key: [1; 16], ..L })).unwrap() }); r.run(170);
    assert!(lines::<Handover>(&r.orders).iter().any(|m| matches!(m, Handover::SensorNotTaken { why: hub_ipc::NotTaken::Unknown, .. })) && !r.p.sensors.state.paired, "a false proof");
    r.tell(In::Line { text: serde_json::to_string(&offer(L)).unwrap() }); r.run(180);
    assert_eq!((r.p.last.source.as_str(), r.light(), r.p.sensors.state.hub.as_str()), ("live", Some(364.0), "other"));
}
#[test] fn server_label_is_taken_and_nonsense_is_not() {
    let key = "5a".repeat(32); let l = format!("IMXHUB1:tok-1:{key}:wss://example.org/ingest");
    assert_eq!(server(&l), Some(("tok-1", key.as_str(), "wss://example.org/ingest")));
    for bad in ["IMXHUB1:", "IMXHUB1:a:b:wss://x", &l.replace("wss", "ws"), &l.replace("5a5a", "zz5a")] { assert_eq!(server(bad), None); }
    let mut r = Rig::new("", true); r.p.code(&l); r.run(1);
    assert!(r.orders.contains(&Out::Server { url: "wss://example.org/ingest".into(), token: "tok-1".into() }) && r.kept().contains(&key) && r.p.last.notice.is_some());
}

fn signed(target: &str, version: &str, program: &[u8]) -> (String, Vec<u8>) {
    use ed25519_dalek::{Signer, SigningKey};
    let key = SigningKey::from_bytes(&[3; 32]); let h = firmware::Head::new(target, version, program).unwrap();
    (hex(&key.verifying_key().to_bytes()), [&h.bytes()[..], &key.sign(&h.to_sign()).to_bytes(), program].concat())
}
fn told(orders: &[Out]) -> Vec<(hub_ipc::FirmwarePhase, String, u8)> {
    orders.iter().filter_map(|o| if let Out::Line { text } = o { serde_json::from_str(text).ok() } else { None }).filter_map(|m| if let hub_ipc::Firmware::FirmwareIs { phase, version, percent, .. } = m { Some((phase, version, percent)) } else { None }).collect()
}
#[test] fn a_new_program_goes_to_the_sensor_while_it_measures() {
    use hub_ipc::FirmwarePhase as F; use sensor_proto::{ImageState, is_piece};
    let program: Vec<u8> = (0..500u32).map(|i| (i * 7) as u8).collect();
    let (key, file) = signed("board", "1.1", &program);
    let mut r = Rig::new("", true); r.p.firmware_key(&key); r.tell(In::Net { up: true }); r.pair();
    let say = |r: &mut Rig, m: Message| { let hex = hex(&r.s.s.as_mut().unwrap().seal(&m, 0)); r.tell(In::Data { handle: "h".into(), hex }); };
    let runs = |v: &str, back| Message::Runs { back, name: format!("board {v}").as_str().try_into().unwrap() };
    say(&mut r, runs("1.0", false)); r.orders.clear();
    r.tell(In::Line { text: r#"{"t":"firmware_set","sensor":"C00102030405","target":"board","version":"1.1"}"#.into() });
    let (mut got, mut asked, mut values) = (vec![], false, 0);
    for i in 0..80 {
        sleep(Duration::from_millis(10)); r.p.tick(r.t.elapsed().as_millis() as f64);
        for o in serde_json::from_str::<Vec<Out>>(&r.p.orders()).unwrap() {
            match &o {
                Out::Fetch { target, version } => { assert_eq!((target.as_str(), version.as_str()), ("board", "1.1")); asked = true; r.tell(In::File { target: target.clone(), version: version.clone(), hex: Some(hex(&file)) }); }
                Out::Write { hex, .. } => {
                    let w = unhex(hex).unwrap(); r.tell(In::Written { handle: "h".into() });
                    if let Some((at, b)) = is_piece(&w) { assert_eq!(at as usize, got.len()); got.extend_from_slice(b); } else { assert_eq!(r.s.s.as_ref().unwrap().is_begin(&w), Some(&file[..firmware::HEAD])); }
                    say(&mut r, Message::Image { state: if got.len() == program.len() { ImageState::Starts } else { ImageState::Taking }, done: got.len() as u32 });
                }
                _ => {}
            }
            r.orders.push(o);
        }
        if i % 8 == 0 { values += 1; say(&mut r, Message::Value { what: LIGHT, validity: Validity::Valid, milli: 364_000 }); assert!(r.p.last.link && r.p.alarm().is_empty()); }
    }
    assert!(asked && values == 10 && got == program);
    // it starts again: a short silence that was asked for is no alarm
    r.tell(In::Lost { handle: "h".into(), why: String::new() }); r.s.s = None; r.p.tick(r.t.elapsed().as_millis() as f64); assert!(r.p.last.link);
    r.run(6); assert!(r.s.s.is_some()); say(&mut r, runs("1.1", false)); r.run(1);
    assert_eq!(told(&r.orders).last().unwrap().0, F::Starting);
    for _ in 0..100 { sleep(Duration::from_millis(95)); say(&mut r, Message::Value { what: LIGHT, validity: Validity::Valid, milli: 364_000 }); r.run(1); }
    let t = told(&r.orders); let phases: Vec<_> = t.iter().map(|x| x.0).collect();
    assert_eq!((&phases[..3], t.last().unwrap()), (&[F::Runs, F::Fetching, F::Sending][..], &(F::Runs, "1.1".into(), 0)));
    assert!(phases.contains(&F::Starting) && t.iter().any(|x| x.0 == F::Sending && x.2 > 30));
}
#[test] fn a_board_on_the_wire_gets_its_old_program_back_when_the_new_one_is_silent() {
    use hub_ipc::FirmwarePhase as F;
    let (key, new) = signed("board", "1.1", b"new"); let (_, old) = signed("board", "1.0", b"old");
    let mut p = Phone::new(true, "", -35); p.firmware_key(&key); p.tick(0.0);
    let t = Instant::now(); let mut all: Vec<Out> = vec![];
    let hello = |p: &mut Phone, v: &str| assert!(p.tell(&serde_json::to_string(&In::Wired { port: "u".into(), line: format!(r#"{{"t":"hello","protocol":1,"name":"board","version":"{v}","sensor":"ab","firmware":"board"}}"#) }).unwrap()));
    assert!(p.tell(r#"{"t":"net","up":true}"#)); hello(&mut p, "1.0"); p.tick(1.0);
    assert!(p.tell(&serde_json::to_string(&In::Line { text: r#"{"t":"firmware_set","sensor":"ab","target":"board","version":"1.1"}"#.into() }).unwrap()));
    let mut flashed = vec![];
    while t.elapsed() < Duration::from_secs(14) {
        sleep(Duration::from_millis(20)); p.tick(t.elapsed().as_millis() as f64);
        for o in serde_json::from_str::<Vec<Out>>(&p.orders()).unwrap() {
            match &o {
                Out::Fetch { version, .. } => { let f = if version == "1.1" { &new } else { &old }; assert!(p.tell(&serde_json::to_string(&In::File { target: "board".into(), version: version.clone(), hex: Some(hex(f)) }).unwrap())); }
                Out::Flash { port, version, hex, .. } => { flashed.push(unhex(hex).unwrap()); assert!(p.tell(&serde_json::to_string(&In::Flashed { port: port.clone(), ok: true }).unwrap())); if version == "1.0" { hello(&mut p, "1.0"); } }
                _ => {}
            }
            all.push(o);
        }
        if flashed.len() == 2 && told(&all).last().is_some_and(|x| x.0 == F::Back) { break; }
    }
    assert_eq!(flashed, [b"new", b"old"]);
    assert_eq!(told(&all).last().unwrap(), &(F::Back, "1.0".into(), 0));
}

#[test] fn the_cameras_lamp_has_a_button_and_goes_out_with_the_camera() {
    use hub_ipc::PairRequest as P;
    let mut r = Rig::new("", true);
    r.p.sensors.ask(P::Open); r.run(1);
    assert_eq!(r.p.sensors.state.torch, None, "not before the telephone has told");
    r.p.sensors.ask(P::Torch { on: true }); r.run(1); assert!(!r.orders.contains(&Out::Torch { on: true }));
    r.tell(In::Torch { there: true }); assert_eq!(r.p.sensors.state.torch, Some(false));
    for on in [true, true, false, true] { r.p.sensors.ask(P::Torch { on }); }
    r.run(1);
    assert_eq!(r.orders.iter().filter_map(|o| if let Out::Torch { on } = o { Some(*on) } else { None }).collect::<Vec<_>>(), [true, false, true]);
    assert_eq!(r.p.sensors.state.torch, Some(true));
    r.p.sensors.ask(P::Close); r.run(1);
    assert_eq!((r.orders.last(), r.p.sensors.state.torch), (Some(&Out::Camera { on: false }), None));
    // a camera without a lamp: no button
    r.p.sensors.ask(P::Open); r.run(1); r.tell(In::Torch { there: false }); assert_eq!(r.p.sensors.state.torch, None);
}
#[test] fn the_lamp_for_the_page_keeps_the_screens_time() {
    let mut p = Phone::new(true, "", -35); p.tick(0.0);
    assert_eq!(p.lamp(), "");
    p.last.lamp = Some("high".into()); p.last.lamp_flashing = true;
    assert_eq!([0, 249, 250, 499, 500].map(|t| { p.prev = t; p.lamp() }), ["high", "high", "high dark", "high dark", "high"]);
    p.last.lamp = Some("medium".into()); assert_eq!([999, 1_000].map(|t| { p.prev = t; p.lamp() }), ["medium", "medium dark"]);
    p.last.lamp_flashing = false; assert_eq!(p.lamp(), "medium");
    p.last.lamp = Some("low".into()); p.last.lamp_flashing = true; assert_eq!(p.lamp(), "low");
}
