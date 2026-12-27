// SPDX-License-Identifier: Apache-2.0
//! Measurements from separate adapter programs over `source.sock` (HAL-01), one connection for each sensor.
use hub_ipc::{FromHub, FromSource, Peer, SOURCE_PROTOCOL};
use std::{collections::HashMap, os::unix::net::UnixListener};
use vitals_core::*;

pub const MOST: usize = 4;
/// An adapter that has gone is waited for this long; after that a new sensor takes its place.
const WAIT_MS: Ms = 180_000;

struct One { peer: Option<Peer>, id: Option<String>, greeted: bool, version: String, link: bool, given_up: bool, down: Ms, last: [Option<(u32, Ms)>; 4], heard: Option<(Ms, hub_ipc::Sensor)> }
pub struct External {
    listener: UnixListener, all: Vec<One>, link: bool,
    /// Which sensor a measurement or a trace is taken from: the first that gives it, until its link breaks.
    giver: HashMap<String, Option<String>>,
    /// Oxygen saturation is measured at two places at a time. Each sensor keeps its number until it is let go: the values of two places are never mixed.
    spo2: [Option<Option<String>>; 2],
}
impl External {
    pub fn new(listener: UnixListener) -> Self { External { listener, all: vec![], link: true, giver: HashMap::new(), spo2: [None, None] } }
    /// An adapter has said hello and is still there.
    pub fn ready(&self) -> bool { self.all.iter().any(|o| o.greeted && o.peer.is_some()) }
    /// A level that nobody has told for ten seconds is not known.
    pub fn sensors(&self, now: Ms) -> Vec<hub_ipc::Sensor> {
        self.all.iter().filter(|o| o.greeted).filter_map(|o| {
            let (at, s) = o.heard.clone().or_else(|| Some((0, hub_ipc::Sensor { id: o.id.clone()?, ..Default::default() })))?;
            Some(hub_ipc::Sensor { dbm: s.dbm.filter(|_| o.link && now - at < 10_000), link: o.link, given_up: o.given_up, ..s })
        }).collect()
    }
    pub fn close(&mut self) { self.all.clear(); self.giver.clear(); self.spo2 = [None, None]; self.link = true; }
}
/// May `id` give `what`? A sensor that is silent loses its place to another one.
fn gives(giver: &mut HashMap<String, Option<String>>, silent: &[Option<String>], what: &str, id: &Option<String>) -> bool {
    match giver.get(what) { Some(g) if g != id && !silent.contains(g) => false, _ => { giver.insert(what.into(), id.clone()); true } }
}
/// The number of `id` among the two saturations: its own, or the first that is free.
fn place(spo2: &mut [Option<Option<String>>; 2], id: &Option<String>) -> Option<usize> {
    if let Some(i) = spo2.iter().position(|s| s.as_ref() == Some(id)) { return Some(i); }
    let i = spo2.iter().position(|s| s.is_none())?;
    spo2[i] = Some(id.clone());
    Some(i)
}
impl Adapter for External {
    fn source(&self) -> Source { Source::Live }
    fn version(&self) -> String { self.all.iter().find(|o| o.greeted).map_or("no adapter".into(), |o| o.version.clone()) }
    fn poll(&mut self, now: Ms) -> Vec<Input> {
        let mut out = vec![];
        while let Ok((s, _)) = self.listener.accept() {
            if let Ok(p) = Peer::new(s) && self.all.len() < 2 * MOST { self.all.push(One { peer: Some(p), id: None, greeted: false, version: String::new(), link: true, given_up: false, down: now, last: [None; 4], heard: None }); }
        }
        let mut came = vec![];
        let silent: Vec<_> = self.all.iter().filter(|o| o.greeted && !o.link).map(|o| o.id.clone()).collect();
        let mut room = MOST.saturating_sub(self.all.iter().filter(|o| o.greeted && !o.given_up).count());
        let known: Vec<_> = self.all.iter().filter(|o| o.greeted && !o.given_up).map(|o| o.id.clone()).collect();
        for s in &mut self.spo2 { if s.as_ref().is_some_and(|s| !known.contains(s)) { *s = None; } }
        for (i, o) in self.all.iter_mut().enumerate() {
            let Some(p) = &mut o.peer else { continue };
            for m in p.receive::<FromSource>() {
                match m {
                    FromSource::Hello { protocol: SOURCE_PROTOCOL, name, version, sensor } => {
                        if !o.greeted && !known.contains(&sensor) { if room == 0 { p.send(&FromHub::Refused { why: format!("{MOST} sensors already") }); p.open = false; break; } room -= 1; }
                        o.greeted = true; o.link = true; o.version = format!("{name} {version}"); o.id = sensor; came.push(i);
                    }
                    FromSource::Hello { protocol, .. } => { p.send(&FromHub::Refused { why: format!("protocol {protocol}, this hub speaks {SOURCE_PROTOCOL}") }); p.open = false; }
                    _ if !o.greeted => { p.send(&FromHub::Refused { why: "say hello first".into() }); p.open = false; }
                    FromSource::Link { up } => { if o.link && !up { o.down = now; } o.link = up; o.given_up &= !up; }
                    FromSource::GivenUp => { if o.link { o.down = now; } o.link = false; o.given_up = true; }
                    FromSource::Sensor(s) => o.heard = Some((now, s)),
                    FromSource::Metric { name, value, validity, age_ms } => {
                        // which of the two saturations it is, the hub decides
                        let Some(mut param) = Param::from_name(&name).filter(|p| *p != Param::SpO2Second) else { p.send(&FromHub::Refused { why: format!("unknown measurement {name}") }); continue };
                        if param == Param::SpO2 { match place(&mut self.spo2, &o.id) { Some(0) => {} Some(_) => param = Param::SpO2Second, None => continue } }
                        else if !gives(&mut self.giver, &silent, &name, &o.id) { continue; }
                        let validity = match (validity.as_str(), value) { ("sensor_off", _) => Validity::SensorOff, ("valid", Some(_)) => Validity::Valid, ("questionable", Some(_)) => Validity::Questionable, _ => Validity::Invalid };
                        out.push(Input::Metric(Metric { param, value: value.unwrap_or(f32::NAN), validity, at: now.saturating_sub(age_ms), source: Source::Live }));
                    }
                    FromSource::Wave { kind, age_ms, period_us, seq, samples } => {
                        let Some(k) = ["ecg", "ppg", "resp", "light"].iter().position(|n| *n == kind) else { continue };
                        if !gives(&mut self.giver, &silent, &kind, &o.id) { continue; }
                        // consecutive packets are joined by sample count, which removes the jitter of their arrival
                        let arrived = now.saturating_sub(age_ms);
                        let start = match o.last[k] { Some((s, end)) if seq == s.wrapping_add(1) && end.abs_diff(arrived) < 200 => end, _ => arrived };
                        o.last[k] = Some((seq, start + samples.len() as u64 * period_us as u64 / 1_000));
                        out.push(Input::Wave(WaveChunk { kind: [WaveKind::Ecg, WaveKind::Ppg, WaveKind::Resp, WaveKind::Light][k], start, period_us, seq, samples: samples.iter().map(|v| *v as f32 / 1_000.0).collect() }));
                    }
                }
            }
            if !p.open { o.peer = None; if o.link { o.down = now; } o.link = false; }
        }
        // the person has brought a sensor: it takes the place of its own earlier connection and of those that were given up
        if !came.is_empty() {
            let new: Vec<_> = came.iter().map(|i| self.all[*i].id.clone()).collect();
            let mut i = 0;
            self.all.retain(|o| { i += 1; came.contains(&(i - 1)) || !o.greeted || !(o.given_up || new.contains(&o.id)) });
        }
        self.all.retain(|o| o.greeted || o.peer.is_some());
        for o in &mut self.all { if o.peer.is_none() && now - o.down >= WAIT_MS { o.given_up = true; } }
        let link = self.all.iter().all(|o| o.link || !o.greeted) && self.all.iter().any(|o| o.greeted);
        if link != self.link { self.link = link; out.push(Input::Link(link)); }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::Write, os::unix::net::UnixStream};
    struct Rig { x: External, path: std::path::PathBuf, now: Ms }
    impl Rig {
        fn new(n: &str) -> Rig {
            let path = std::env::temp_dir().join(format!("imx-{n}-{}", std::process::id())); let _ = std::fs::remove_file(&path);
            let l = UnixListener::bind(&path).unwrap(); l.set_nonblocking(true).unwrap();
            Rig { x: External::new(l), path, now: 1_000 }
        }
        fn sensor(&mut self, id: &str) -> UnixStream { let mut s = UnixStream::connect(&self.path).unwrap(); writeln!(s, r#"{{"t":"hello","protocol":1,"name":"x","version":"1","sensor":"{id}"}}"#).unwrap(); s }
        fn poll(&mut self, ms: Ms) -> (Vec<f32>, Vec<bool>) {
            self.now += ms;
            let i = self.x.poll(self.now);
            (i.iter().filter_map(|i| if let Input::Metric(m) = i { Some(m.value) } else { None }).collect(), i.iter().filter_map(|i| if let Input::Link(l) = i { Some(*l) } else { None }).collect())
        }
        fn seen(&self) -> Vec<(String, bool, bool)> { self.x.sensors(self.now).into_iter().map(|s| (s.id, s.link, s.given_up)).collect() }
    }
    impl Drop for Rig { fn drop(&mut self) { let _ = std::fs::remove_file(&self.path); } }
    fn says(s: &mut UnixStream, l: &str) { writeln!(s, "{l}").unwrap(); }
    const HR: &str = r#"{"t":"metric","name":"HR","value":70,"validity":"valid"}"#;

    #[test] fn either_link_that_breaks_is_told_and_one_does_not_hide_the_other() {
        let mut r = Rig::new("two"); let (mut a, _b) = (r.sensor("A"), r.sensor("B"));
        assert!(r.poll(20).1.is_empty());
        says(&mut a, r#"{"t":"link","up":false}"#); assert_eq!(r.poll(20).1, [false]);
        assert_eq!(r.seen(), [("A".into(), false, false), ("B".into(), true, false)]);
        says(&mut a, r#"{"t":"link","up":true}"#); assert_eq!(r.poll(20).1, [true]);
    }
    #[test] fn a_measurement_comes_from_one_sensor_until_that_one_is_silent() {
        let mut r = Rig::new("giver"); let (mut a, mut b) = (r.sensor("A"), r.sensor("B")); r.poll(20);
        says(&mut a, HR); r.poll(20);
        says(&mut b, &HR.replace("70", "90")); assert!(r.poll(20).0.is_empty());
        says(&mut a, r#"{"t":"link","up":false}"#); r.poll(20);
        says(&mut b, &HR.replace("70", "90")); assert_eq!(r.poll(20).0, [90.0]);
    }
    #[test] fn two_saturations_keep_their_numbers_and_are_never_mixed() {
        let mut r = Rig::new("spo2"); let (mut a, mut b, mut c) = (r.sensor("A"), r.sensor("B"), r.sensor("C")); r.poll(20);
        let says_o2 = |s: &mut UnixStream, v: u32| says(s, &HR.replace("HR", "SpO2").replace("70", &v.to_string()));
        let got = |r: &mut Rig| { r.now += 20; r.x.poll(r.now).iter().filter_map(|i| if let Input::Metric(m) = i { Some((m.param, m.value as u32)) } else { None }).collect::<Vec<_>>() };
        says_o2(&mut a, 97); got(&mut r);
        says_o2(&mut b, 93); says_o2(&mut c, 80); assert_eq!(got(&mut r), [(Param::SpO2Second, 93)]);
        // the first is silent: its place stays empty
        says(&mut a, r#"{"t":"link","up":false}"#); r.poll(20);
        says_o2(&mut b, 92); says_o2(&mut c, 80); assert_eq!(got(&mut r), [(Param::SpO2Second, 92)]);
        // given up: a new one gets its number, with its very first word
        says(&mut a, r#"{"t":"given_up"}"#); drop((a, c)); r.poll(20);
        let mut d = r.sensor("D"); says_o2(&mut d, 99); says_o2(&mut b, 91);
        assert_eq!(got(&mut r), [(Param::SpO2Second, 91), (Param::SpO2, 99)]);
        says(&mut d, &HR.replace("HR", "SpO2 2")); assert!(got(&mut r).is_empty());
    }
    #[test] fn two_saturations_that_start_at_the_same_moment_get_a_number_each() {
        let mut r = Rig::new("both"); let (mut a, mut b) = (r.sensor("A"), r.sensor("B"));
        for _ in 0..3 {
            says(&mut a, &HR.replace("HR", "SpO2")); says(&mut b, &HR.replace("HR", "SpO2").replace("70", "90")); r.now += 20;
            let got: Vec<_> = r.x.poll(r.now).iter().filter_map(|i| if let Input::Metric(m) = i { Some((m.param, m.value as u32)) } else { None }).collect();
            assert_eq!(got, [(Param::SpO2, 70), (Param::SpO2Second, 90)]);
        }
    }
    #[test] fn giving_up_does_not_end_the_alarm_but_a_new_sensor_does() {
        let mut r = Rig::new("up"); let mut a = r.sensor("A"); r.poll(20);
        says(&mut a, r#"{"t":"link","up":false}"#); r.poll(20);
        says(&mut a, r#"{"t":"given_up"}"#); drop(a);
        assert!(r.poll(20).1.is_empty()); assert_eq!(r.seen(), [("A".into(), false, true)]);
        let _b = r.sensor("B");
        assert_eq!(r.poll(20).1, [true]); assert_eq!(r.seen(), [("B".into(), true, false)]);
    }
    #[test] fn an_adapter_that_dies_is_waited_for_and_its_return_replaces_it() {
        let mut r = Rig::new("dies"); let (a, _b) = (r.sensor("A"), r.sensor("B")); r.poll(20); drop(a);
        assert_eq!(r.poll(20).1, [false]);
        let a = r.sensor("A"); assert_eq!(r.poll(20).1, [true]); assert_eq!(r.seen().len(), 2);
        drop(a); r.poll(20); assert!(!r.seen().iter().any(|s| s.2)); r.poll(WAIT_MS); assert!(r.seen().contains(&("A".into(), false, true)));
    }
    #[test] fn a_fifth_sensor_is_refused() {
        let mut r = Rig::new("five"); let _s: Vec<_> = ["A", "B", "C", "D", "E"].iter().map(|n| r.sensor(n)).collect(); r.poll(20); r.poll(20);
        assert_eq!(r.seen().len(), MOST);
    }
}
