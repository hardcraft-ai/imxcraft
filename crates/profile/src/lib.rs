// SPDX-License-Identifier: Apache-2.0
//! What the monitor measures: names, units, places on the screen, limits, texts and the simulator's scenarios, all from one
//! file. No program knows any quantity by name. The format is documented by `profiles/greenhouse.json` and by the types here.
#![forbid(unsafe_code)]
use hub_core::{Condition, FAULT_UI, Param, Priority, Rule, WaveKind};
use hub_ipc::Text;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};

pub const GREENHOUSE: &str = include_str!("../../../profiles/greenhouse.json");
/// Rules of the platform itself, the same whatever is measured.
pub const LINK: u16 = 20;
pub const SCREEN: u16 = 21;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    /// The second line of the banner that is on every picture, for example what the demo must not be used for.
    pub banner: Text,
    pub quantities: Vec<Quantity>,
    /// The first that keeps coming is drawn.
    pub traces: Vec<Trace>,
    /// Beside the trace: what its width means.
    #[serde(default)] pub sweep: Text,
    pub screen: Places,
    pub rules: Vec<Limit>,
    pub simulator: Simulator,
}
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Quantity {
    /// Short name in messages, the database and for agents.
    pub name: String,
    pub label: Text,
    /// UCUM code (MOD-06), and what people read.
    pub ucum: String, pub unit: String,
    #[serde(default)] pub decimals: u8,
    /// Unit of a thousand, when large values are shown in thousands.
    #[serde(default)] pub thousands: Option<String>,
    /// `#rrggbb`; never one of the alarm colours.
    pub tint: String,
    /// Number of the quantity in a wireless sensor's packets.
    #[serde(default)] pub code: Option<u8>,
    /// The same quantity from a second sensor, at another place: the name of that other quantity.
    #[serde(default)] pub second: Option<String>,
    /// A code of IEEE 11073-10101, where one has been confirmed (MOD-05).
    #[serde(default)] pub mdc: Option<u32>,
}
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Trace { pub kind: String, pub label: Text, #[serde(default)] pub code: Option<u8> }

/// For each place the quantities that may take it, best first: the first that is measured and not already elsewhere.
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Places { pub main: Vec<String>, pub left: Vec<String>, pub right: Vec<String>, #[serde(default)] pub fourth: Vec<String> }

#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Level { Low, Medium, High }
#[derive(Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Test { Below(f32), Above(f32), Missing }
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Limit { /// Never used again for another condition.
    pub id: u16, pub of: String, pub when: Test, #[serde(default)] pub delay_s: f32, pub priority: Level,
    /// `{n}` becomes the number of the sensor when there are two of them.
    pub text: Text }

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Simulator { pub values: HashMap<String, Value>, #[serde(default)] pub waves: Vec<Wave>, /// The first one is calm.
    pub scenarios: Vec<Scenario> }
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Value { pub at: f64, #[serde(default)] pub noise: f64, /// The noise changes this seldom.
    #[serde(default = "one")] pub every_s: u64 }
fn one() -> u64 { 1 }
/// How often a wave repeats: a number, or as often as a quantity says.
#[derive(Deserialize, Clone, Debug)]
#[serde(untagged)]
pub enum Pace { Fixed(f64), Of(String) }
/// A wave 0..1 as a sum over one repetition: `base`, a sine, and bells of `[centre, width, height]`.
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Wave { pub kind: String, pub per_minute: Pace, pub base: f64, #[serde(default)] pub sine: f64, #[serde(default)] pub bells: Vec<[f64; 3]>, #[serde(default)] pub noise: f64,
    /// Comes from the same sensor as this quantity: is off and disturbed with it.
    pub with: String }
#[derive(Deserialize, Clone, Debug, Default)]
#[serde(deny_unknown_fields)]
pub struct Scenario {
    pub id: String, pub name: Text, /// For an agent.
    pub shows: String,
    /// Quantity: how much it changes, and in how many seconds.
    #[serde(default)] pub change: HashMap<String, (f64, f64)>,
    #[serde(default)] pub off: Vec<String>, #[serde(default)] pub disturbed: Vec<String>, #[serde(default)] pub link_lost: bool,
}

impl Profile {
    /// A file that says something doubtful is refused as a whole: other limits than the ones written must never be in use.
    pub fn read(json: &str) -> Result<Profile, String> {
        let p: Profile = serde_json::from_str(json).map_err(|e| e.to_string())?;
        p.check()?;
        Ok(p)
    }
    fn check(&self) -> Result<(), String> {
        let once = |what: &str, all: Vec<String>| { let mut s = HashSet::new(); all.into_iter().find(|n| !s.insert(n.clone())).map_or(Ok(()), |n| Err(format!("{what} {n} twice"))) };
        let q = &self.quantities;
        if q.is_empty() || q.len() > 32 || self.traces.len() > 32 { return Err("1 to 32 quantities, at most 32 traces".into()); }
        once("quantity", q.iter().map(|q| q.name.clone()).collect())?;
        once("quantity's code", q.iter().filter_map(|q| q.code).map(|c| c.to_string()).collect())?;
        once("trace", self.traces.iter().map(|t| t.kind.clone()).collect())?;
        once("trace's code", self.traces.iter().filter_map(|t| t.code).map(|c| c.to_string()).collect())?;
        once("rule", self.rules.iter().map(|r| r.id.to_string()).chain([LINK.to_string(), SCREEN.to_string()]).collect())?;
        once("scenario", self.simulator.scenarios.iter().map(|s| s.id.clone()).collect())?;
        let known = |n: &String| if self.find(n).is_some() { Ok(()) } else { Err(format!("unknown quantity {n}")) };
        let (s, l) = (&self.simulator, &self.screen);
        q.iter().filter_map(|q| q.second.as_ref()).chain(self.rules.iter().map(|r| &r.of)).chain(l.main.iter().chain(&l.left).chain(&l.right).chain(&l.fourth)).chain(s.values.keys())
            .chain(s.waves.iter().flat_map(|w| [Some(&w.with), if let Pace::Of(n) = &w.per_minute { Some(n) } else { None }]).flatten())
            .chain(s.scenarios.iter().flat_map(|c| c.change.keys().chain(&c.off).chain(&c.disturbed))).try_for_each(known)?;
        if [&l.main, &l.left, &l.right].iter().any(|p| p.is_empty()) { return Err("a place on the screen has no quantity".into()); }
        if let Some(q) = q.iter().find(|q| colour(&q.tint).is_none_or(|c| [0xb00020, 0xffd400, 0x00c8dc].contains(&c))) { return Err(format!("{}: tint {} is not a colour, or it is an alarm's", q.name, q.tint)); }
        for r in &self.rules {
            if !(0.0..=3_600.0).contains(&r.delay_s) { return Err(format!("rule {}: delay {} s", r.id, r.delay_s)); }
            if matches!(r.when, Test::Below(l) | Test::Above(l) if !l.is_finite()) { return Err(format!("rule {}: no limit", r.id)); }
        }
        // a value that could vanish without anybody being told
        if let Some(q) = q.iter().find(|q| !self.rules.iter().any(|r| r.of == q.name && r.when == Test::Missing)) { return Err(format!("{} has no rule for a missing value", q.name)); }
        if let Some(w) = s.waves.iter().find(|w| self.trace(&w.kind).is_none()) { return Err(format!("unknown trace {}", w.kind)); }
        if s.scenarios.is_empty() { return Err("no scenario".into()); }
        if let Some(v) = s.values.values().find(|v| v.every_s == 0) { return Err(format!("every_s of {v:?}")); }
        Ok(())
    }
    pub fn all(&self) -> impl Iterator<Item = Param> + use<> { (0..self.quantities.len() as u8).map(Param) }
    pub fn quantity(&self, p: Param) -> &Quantity { &self.quantities[p.0 as usize] }
    pub fn find(&self, name: &str) -> Option<Param> { self.quantities.iter().position(|q| q.name == name).map(|i| Param(i as u8)) }
    /// As a sensor's adapter calls it: by name, or `#` and the number in the sensor's packets.
    pub fn told(&self, name: &str) -> Option<Param> { by_code(name, self.quantities.iter().map(|q| q.code)).map(Param).or_else(|| self.find(name)) }
    pub fn trace(&self, kind: &str) -> Option<WaveKind> { by_code(kind, self.traces.iter().map(|t| t.code)).or_else(|| self.traces.iter().position(|t| t.kind == kind).map(|i| i as u8)).map(WaveKind) }
    pub fn second(&self, p: Param) -> Option<Param> { self.find(self.quantity(p).second.as_ref()?) }
    pub fn is_second(&self, p: Param) -> bool { self.quantities.iter().any(|q| q.second.as_ref() == Some(&self.quantity(p).name)) }

    pub fn rules(&self) -> Vec<Rule> {
        self.rules.iter().map(|r| {
            let p = self.find(&r.of).expect("checked");
            let condition = match r.when { Test::Below(l) => Condition::Below(p, l), Test::Above(l) => Condition::Above(p, l), Test::Missing => Condition::Missing(p) };
            Rule { id: r.id, condition, priority: match r.priority { Level::Low => Priority::Low, Level::Medium => Priority::Medium, Level::High => Priority::High }, delay_ms: (r.delay_s * 1_000.0) as u64 }
        }).chain([Rule { id: LINK, condition: Condition::LinkDown, priority: Priority::Medium, delay_ms: 2_000 }, Rule { id: SCREEN, condition: Condition::Fault(FAULT_UI), priority: Priority::High, delay_ms: 0 }]).collect()
    }
    /// The words for an alarm. `measured`: is this quantity being measured.
    pub fn alarm(&self, id: u16, measured: impl Fn(Param) -> bool) -> Text {
        if id == LINK { return Text::new("Radioyhteys poikki", "Radio link lost"); }
        if id == SCREEN { return Text::new("Näyttö ei vastannut", "Screen did not answer"); }
        let Some(r) = self.rules.iter().find(|r| r.id == id) else { return Text::new(&format!("Hälytys {id}"), &format!("Alarm {id}")) };
        let n = match self.number(self.find(&r.of).expect("checked"), measured) { 0 => String::new(), n => format!(" #{n}") };
        Text { fi: r.text.fi.replace("{n}", &n), en: r.text.en.replace("{n}", &n) }
    }
    /// 1 or 2 while two sensors measure the same quantity, else 0.
    pub fn number(&self, p: Param, measured: impl Fn(Param) -> bool) -> u8 { if self.is_second(p) { 2 } else if self.second(p).is_some_and(measured) { 1 } else { 0 } }
    /// What is shown where: main, left, right and perhaps a fourth.
    pub fn places(&self, measured: impl Fn(Param) -> bool) -> [Option<Param>; 4] {
        let mut out = [None; 4];
        for (i, names) in [&self.screen.main, &self.screen.left, &self.screen.right, &self.screen.fourth].into_iter().enumerate() {
            let mut free = names.iter().filter_map(|n| self.find(n)).filter(|p| !out.contains(&Some(*p)));
            let first = free.clone().next();
            // an empty place is shown, except the fourth
            out[i] = free.find(|p| measured(*p)).or(if i < 3 { first } else { None });
        }
        out
    }
}
fn by_code(name: &str, codes: impl Iterator<Item = Option<u8>>) -> Option<u8> { let n: u8 = name.strip_prefix('#')?.parse().ok()?; codes.enumerate().find(|(_, c)| *c == Some(n)).map(|(i, _)| i as u8) }
pub fn colour(t: &str) -> Option<u32> { let h = t.strip_prefix('#').filter(|h| h.len() == 6)?; u32::from_str_radix(h, 16).ok() }

#[cfg(test)]
mod tests {
    use super::*;
    fn profile() -> Profile { Profile::read(GREENHOUSE).unwrap() }
    #[test] fn a_doubtful_file_is_refused() {
        for (from, to, why) in [(r##""#9dbbff""##, r##""#ffd400""##, "alarm's"), (r#""id": 1,"#, r#""id": 20,"#, "rule 20 twice"), (r#""of": "AIR", "when": "missing""#, r#""of": "RH", "when": "missing""#, "AIR has no rule"), (r#""below": 5"#, r#""belov": 5"#, "belov"), (r#""with": "LUX""#, r#""with": "LUZ""#, "unknown quantity LUZ")] {
            assert!(GREENHOUSE.contains(from), "{from}");
            let e = Profile::read(&GREENHOUSE.replacen(from, to, 1)).unwrap_err();
            assert!(e.contains(why), "{e}");
        }
    }
    #[test] fn places_follow_what_is_measured() {
        let p = profile(); let q = |n: &str| p.find(n);
        let at = |names: &[&str]| p.places(|m| names.contains(&p.quantity(m).name.as_str()));
        assert_eq!(at(&["AIR", "RH", "SOIL"]), [q("AIR"), q("SOIL"), q("RH"), None]);
        assert_eq!(at(&["LUX"]), [q("LUX"), q("SOIL"), q("RH"), None]);
        assert_eq!(at(&["AIR", "RH", "SOIL", "LUX"])[3], q("LUX"));
        assert_eq!(at(&["AIR", "RH", "SOIL", "LUX", "SOIL 2"])[3], q("SOIL 2"));
    }
    #[test] fn a_sensor_is_numbered_only_when_there_are_two() {
        let p = profile(); let dry = p.rules.iter().find(|r| r.of == "SOIL" && r.when != Test::Missing).unwrap().id;
        assert!(!p.alarm(dry, |_| false).fi.contains('#') && p.alarm(dry, |_| true).fi.contains("#1"));
    }
    #[test] fn a_sensor_may_use_its_packet_numbers() {
        let p = profile(); assert_eq!((p.told("#5"), p.told("LUX"), p.told("#99"), p.trace("#5")), (p.find("LUX"), p.find("LUX"), None, p.trace("light")));
    }
}
