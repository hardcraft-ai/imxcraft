// SPDX-License-Identifier: Apache-2.0
//! When the display may dim or go dark. An alarm that nobody has acknowledged always lights it.
//! Without a sensor there is nothing to see: it goes dark soon, on the charger as well, and a sensor that comes lights it.
use hub_ipc::State;
use panel::Touch;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Light { Full, Dim, Off }

pub struct Rest { pub dim_ms: u64, pub off_ms: u64, pub bare_ms: u64, used: u64, woke: u64, now: Light, eaten: bool, text: Option<String>, source: String }
impl Rest {
    /// Seconds without a touch before each step, `bare_s` before the dark without a sensor (dim half way there); 0 = never.
    pub fn new(dim_s: u64, off_s: u64, bare_s: u64, mono: u64) -> Rest { Rest { dim_ms: dim_s * 1_000, off_ms: off_s * 1_000, bare_ms: bare_s * 1_000, source: String::new(), used: mono, woke: 0, now: Light::Full, eaten: false, text: None } }

    /// True if the touch may reach the buttons. One that lands on a dark screen only wakes it: nobody could see what was under it.
    pub fn touch(&mut self, e: Touch, mono: u64) -> bool {
        if let Touch::Down(..) = e { self.eaten = self.now == Light::Off || (self.woke != 0 && mono < self.woke + 500); }
        self.used = mono;
        !self.eaten
    }
    /// Something for the person to look at has opened by itself, for example with the board's own button.
    pub fn wake(&mut self, mono: u64) { self.used = mono; }
    /// `ok` = the hub is heard. Call once per frame.
    pub fn light(&mut self, s: &State, ok: bool, mono: u64) -> Light {
        if s.agent.text != self.text { self.text = s.agent.text.clone(); if self.text.is_some() { self.used = mono; } }
        // a sensor came or went: there is something to see
        if s.source != self.source { self.source = s.source.clone(); self.used = mono; }
        let urgent = !ok || s.agent.proposal.is_some() || s.notice.is_some() || s.alerts.iter().any(|a| a.phase != "acknowledged");
        if urgent { self.used = mono; }
        let idle = mono.saturating_sub(self.used);
        // dark only on battery, and never while an alarm condition lasts, acknowledged or not
        // without a sensor there is nothing to read from it either: dark on the charger too
        let bare = s.source == "none";
        let dark = s.alerts.is_empty() && (bare || s.battery.as_ref().is_some_and(|b| !b.charging));
        let past = |limit: u64| limit != 0 && idle >= limit;
        let (dim, off) = if bare && self.bare_ms != 0 { (self.bare_ms / 2, self.bare_ms) } else { (self.dim_ms, self.off_ms) };
        let next = if past(off) && dark { Light::Off } else if past(dim) { Light::Dim } else { Light::Full };
        if self.now == Light::Off && next != Light::Off { self.woke = mono; }
        self.now = next;
        next
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hub_ipc::{Alert, Battery};
    fn on_battery() -> State { State { battery: Some(Battery { percent: 50, charging: false, ..Default::default() }), ..Default::default() } }
    fn alarm(phase: &str) -> State { State { alerts: vec![Alert { id: 1, text: Default::default(), priority: "low".into(), technical: false, phase: phase.into(), since_ms: 0 }], ..on_battery() } }
    fn dark() -> Rest { let mut r = Rest::new(60, 300, 20, 0); assert_eq!(r.light(&on_battery(), true, 300_000), Light::Off); r }

    #[test] fn dims_then_goes_dark_on_battery_only() {
        let mut r = Rest::new(60, 300, 20, 0);
        assert_eq!([59_999, 60_000, 299_999, 300_000].map(|t| r.light(&on_battery(), true, t)), [Light::Full, Light::Dim, Light::Dim, Light::Off]);
        let mut mains = on_battery(); mains.battery.as_mut().unwrap().charging = true;
        assert_eq!(r.light(&mains, true, 900_000), Light::Dim);
        assert_eq!(r.light(&State::default(), true, 900_000), Light::Dim, "power source unknown");
        assert_eq!(Rest::new(0, 0, 0, 0).light(&on_battery(), true, 9_000_000), Light::Full);
    }
    #[test] fn without_a_sensor_it_goes_dark_soon_and_a_sensor_lights_it() {
        let bare = |charging| State { source: "none".into(), battery: Some(Battery { percent: 50, charging, ..Default::default() }), ..Default::default() };
        for charging in [false, true] {
            let mut r = Rest::new(60, 300, 20, 0);
            assert_eq!([0, 9_999, 10_000, 19_999, 20_000].map(|t| r.light(&bare(charging), true, t)), [Light::Full, Light::Full, Light::Dim, Light::Dim, Light::Off]);
            assert_eq!(r.light(&State { source: "live".into(), ..bare(charging) }, true, 90_000), Light::Full);
            // when the last one has gone its farewell is seen first
            assert_eq!([90_100, 110_099, 110_100].map(|t| r.light(&bare(charging), true, t)), [Light::Full, Light::Dim, Light::Off]);
            assert_eq!(r.light(&State { alerts: alarm("active").alerts, ..bare(charging) }, true, 120_000), Light::Full);
        }
        let mut never = Rest::new(0, 0, 0, 0); never.light(&bare(false), true, 0); assert_eq!(never.light(&bare(false), true, 9_000_000), Light::Full);
    }
    #[test] fn whatever_needs_a_person_lights_it_at_once() {
        for phase in ["active", "latched"] { assert_eq!(dark().light(&alarm(phase), true, 300_016), Light::Full, "{phase}"); }
        assert_eq!(dark().light(&on_battery(), false, 300_016), Light::Full, "hub silent");
        assert_eq!(dark().light(&State { notice: Some("x".into()), ..on_battery() }, true, 300_016), Light::Full);
        assert_eq!(dark().light(&alarm("acknowledged"), true, 300_016), Light::Dim, "a lasting condition stays readable");
    }
    #[test] fn a_touch_in_the_dark_presses_nothing() {
        let (down, up) = (Touch::Down(1.0, 1.0), Touch::Up(1.0, 1.0));
        let mut r = dark();
        assert!(!r.touch(down, 300_010));
        assert_eq!(r.light(&on_battery(), true, 300_010), Light::Full);
        assert!(!r.touch(up, 301_000), "the same touch");
        assert!(r.touch(down, 301_100) && r.touch(up, 301_200));
        // an alarm lights the screen just before the finger lands
        let mut r = dark(); r.light(&alarm("active"), true, 300_016);
        assert!(!r.touch(down, 300_200));
        // dimmed is still readable: the touch counts
        let mut r = Rest::new(60, 300, 20, 0); assert_eq!(r.light(&on_battery(), true, 70_000), Light::Dim);
        assert!(r.touch(down, 70_010));
    }
}
