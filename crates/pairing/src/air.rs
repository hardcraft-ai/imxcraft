// SPDX-License-Identifier: Apache-2.0
//! Who is around: what sensors and hubs tell in their advertisements, kept while they are heard and for a while after.
use hub_ipc::{Around, Distance, Usage};
use sensor_proto::air::{About, AboutHub, Heard, Hub, Use};
use std::collections::HashMap;
use web_time::{Duration, Instant};

/// Silent for this long: no longer around.
const GONE: Duration = Duration::from_secs(300);
const MOST: usize = 32;

#[derive(Clone, PartialEq, Eq, Hash)]
enum Who { Sensor(String), Hub(Hub) }
/// `beside`: it was told already that this hub lies beside this one.
struct One { at: Instant, dbm: f32, about: Option<About>, hub: Option<AboutHub>, beside: bool }
pub struct Air { me: Hub, name: String, all: HashMap<Who, One> }

pub fn hub_text(h: &Hub) -> String { h.iter().map(|b| format!("{b:02X}")).collect() }
/// From trials with a palm-sized board: against the hub over -35 dBm, a metre away about -50, through a wall under -75.
fn distance(dbm: f32) -> Distance { match dbm { d if d >= -40.0 => Distance::Here, d if d >= -62.0 => Distance::Near, d if d >= -78.0 => Distance::Room, _ => Distance::Far } }

/// Two hubs held together hear each other at -31 to -38 dBm, side by side on a table at about -58.
const BESIDE: f32 = -43.0;
/// Only from here can it come beside this one again.
const APART: f32 = -50.0;

impl Air {
    /// `me`: this hub, whose sensors tell of it too.
    pub fn new(me: Hub, name: &str) -> Air { Air { me, name: name.into(), all: HashMap::new() } }
    /// `sensor`: its address, for a hub's advertisement not used.
    pub fn hear(&mut self, sensor: &str, h: Heard, dbm: i32, now: Instant) {
        if !(-110..20).contains(&dbm) { return; }
        let (who, about, hub) = match h { Heard::Sensor(a) => (Who::Sensor(sensor.into()), a, None), Heard::Hub(h) if h.id == self.me => return, Heard::Hub(h) => (Who::Hub(h.id), None, Some(h)) };
        if self.all.len() >= MOST && !self.all.contains_key(&who) {
            // in a crowd the one that has been silent longest gives way
            let Some(old) = self.all.iter().min_by_key(|(_, o)| o.at).map(|(w, _)| w.clone()) else { return };
            self.all.remove(&old);
        }
        let dbm = dbm as f32;
        let o = self.all.entry(who).or_insert(One { at: now, dbm, about, hub: None, beside: false });
        o.dbm = if now - o.at > Duration::from_secs(5) { dbm } else { o.dbm + (dbm - o.dbm) * 0.25 };
        (o.at, o.about, o.hub) = (now, about, hub);
        if o.dbm <= APART { o.beside = false; }
    }
    /// The nearest hub, if it has just been brought against this one: told once, and again only after it has been away.
    pub fn beside(&mut self, now: Instant) -> Option<String> {
        let (w, o) = self.all.iter_mut().filter(|(w, o)| matches!(w, Who::Hub(_)) && now - o.at < Duration::from_secs(3) && o.dbm >= BESIDE).max_by(|a, b| a.1.dbm.total_cmp(&b.1.dbm))?;
        if std::mem::replace(&mut o.beside, true) { return None; }
        let Who::Hub(h) = w else { return None };
        Some(hub_text(h))
    }
    /// `mine`: the sensors paired here. Sensors first, the nearest first; of equals always in the same order.
    pub fn view(&mut self, mine: &[String], now: Instant) -> Vec<Around> {
        self.all.retain(|_, o| now - o.at < GONE);
        let name = |h: &Hub| if *h == self.me { Some(self.name.clone()) } else { self.all.get(&Who::Hub(*h)).and_then(|o| o.hub.as_ref()).map(|h| h.name.to_string()) }.filter(|n| !n.is_empty());
        let mut v: Vec<Around> = self.all.iter().map(|(w, o)| {
            let heard_s = (now - o.at).as_secs() as u32;
            let base = Around { dbm: o.dbm.round() as i32, distance: distance(o.dbm), heard_s, ..Default::default() };
            match (w, &o.hub) {
                (Who::Hub(id), h) => Around { id: hub_text(id), name: h.as_ref().map(|h| h.name.to_string()).unwrap_or_default(), sensors: h.as_ref().map(|h| h.sensors), battery: h.as_ref().and_then(|h| h.battery), ..base },
                (Who::Sensor(id), _) => {
                    let a = o.about;
                    Around { sensor: true, id: id.clone(), mine: mine.contains(id), usage: a.map(|a| match a.state { Use::Free => Usage::Free, Use::InUse => Usage::InUse, Use::Lost => Usage::Lost, Use::LetGo => Usage::LetGo }),
                        hub: a.and_then(|a| a.hub).map(|h| hub_text(&h)), hub_name: a.and_then(|a| a.hub).and_then(|h| name(&h)), hub_dbm: a.and_then(|a| a.dbm).map(|d| d as i32),
                        since_s: a.map(|a| a.since_s + heard_s), ..base }
                }
            }
        }).collect();
        v.sort_by(|a, b| (!a.sensor, !a.mine, a.distance, &a.id).cmp(&(!b.sensor, !b.mine, b.distance, &b.id)));
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn a_hub_brought_beside_this_one_is_told_once() {
        let (mut a, t) = (Air::new([9; 3], "me"), Instant::now());
        // on the table, against each other, a little apart, away, and back
        let run = [(-58, 12), (-33, 12), (-46, 12), (-33, 12), (-60, 12), (-33, 12)];
        let mut told = vec![]; let mut i = 0;
        for (n, (dbm, times)) in run.iter().enumerate() { for _ in 0..*times {
            i += 1; let now = t + Duration::from_millis(200 * i);
            a.hear("", Heard::Hub(AboutHub { id: [1; 3], ..Default::default() }), *dbm, now); a.hear("AA", Heard::Sensor(None), -20, now);
            if let Some(h) = a.beside(now) { told.push((n, h)); }
        } }
        assert_eq!(told, [(1, "010101".to_string()), (5, "010101".to_string())]);
    }
    #[test] fn tells_whose_a_sensor_is_and_when_it_was_lost() {
        let (t, s) = (Instant::now(), |n| Duration::from_secs(n));
        let mut a = Air::new([1; 3], "here");
        let hub = |id, name: &str| Heard::Hub(AboutHub { id: [id; 3], sensors: 1, battery: Some(50), name: AboutHub::name(name) });
        let say = |state, hub, since_s| Heard::Sensor(Some(About { state, hub: Some([hub; 3]), since_s, dbm: Some(-60) }));
        a.hear("AA", say(Use::InUse, 1, 10), -55, t); a.hear("BB", say(Use::Lost, 2, 100), -30, t); a.hear("CC", Heard::Sensor(None), -90, t);
        a.hear("", hub(1, "here"), -20, t); // its own echo
        let v = a.view(&["AA".into()], t);
        assert_eq!(v.iter().map(|x| (x.id.as_str(), x.mine, x.distance)).collect::<Vec<_>>(), [("AA", true, Distance::Near), ("BB", false, Distance::Here), ("CC", false, Distance::Far)]);
        assert_eq!((v[0].hub_name.as_deref(), v[1].hub_name.as_deref(), v[1].hub.as_deref(), v[2].usage), (Some("here"), None, Some("020202"), None));
        a.hear("", hub(2, "other"), -50, t + s(5));
        let v = a.view(&[], t + s(20));
        assert_eq!((v[0].id.as_str(), v[0].hub_name.as_deref(), v[0].since_s, v[0].heard_s), ("BB", Some("other"), Some(120), 20));
        assert_eq!((v[3].sensor, v[3].name.as_str(), v[3].sensors, v[3].heard_s), (false, "other", Some(1), 15));
        assert_eq!(a.view(&[], t + s(302)).len(), 1);
        assert!(a.view(&[], t + s(400)).is_empty());
    }
    #[test] fn strength_is_evened_out_and_a_crowd_is_bounded() {
        let t = Instant::now(); let mut a = Air::new([0; 3], "");
        for d in [-50, -50, -80, -50] { a.hear("AA", Heard::Sensor(None), d, t); }
        a.hear("AA", Heard::Sensor(None), 127, t);
        assert_eq!(a.view(&[], t)[0].dbm, -56);
        for i in 0..100 { a.hear(&format!("{i}"), Heard::Sensor(None), -50, t + Duration::from_millis(i)); }
        assert_eq!(a.view(&[], t + Duration::from_secs(1)).len(), MOST);
    }
}
