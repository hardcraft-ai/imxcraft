// SPDX-License-Identifier: Apache-2.0
//! A sensor held against the hub: its advertisements come so strong that nothing a metre away does, and the person is asked
//! whether to pair it. It is a convenience, not a proof: the strength only chooses which sensor to ask about; the person
//! answers, and the sensor's key decides.
use std::collections::HashMap;
use web_time::{Duration, Instant};

/// This much weaker than near is away: only from there can the sensor come near again.
const AWAY: i32 = 7;

struct Heard { last: Vec<(Instant, i32)>, armed: bool }
/// Tells once when a sensor comes near.
pub struct Ear { near: i32, sensors: HashMap<[u8; 6], Heard> }
impl Ear {
    pub fn new(near: i32) -> Ear { Ear { near, sensors: HashMap::new() } }
    fn of(&mut self, a: [u8; 6]) -> &mut Heard { self.sensors.entry(a).or_insert(Heard { last: vec![], armed: true }) }
    /// True when it has just come near: two strong ones one after another within two seconds.
    pub fn hear(&mut self, a: [u8; 6], dbm: i32, now: Instant) -> bool {
        if self.sensors.len() >= 32 && !self.sensors.contains_key(&a) { self.sensors.retain(|_, h| h.last.last().is_some_and(|l| now - l.0 < Duration::from_secs(60))); if self.sensors.len() >= 32 { return false; } }
        let near = self.near;
        let h = self.of(a);
        h.last.retain(|l| now - l.0 < Duration::from_secs(2));
        h.last.push((now, dbm));
        let n = h.last.len();
        if n >= 3 && h.last[n - 3..].iter().all(|l| l.1 <= near - AWAY) { h.armed = true; }
        let come = h.armed && n >= 2 && h.last[n - 2..].iter().all(|l| l.1 >= near);
        if come { h.armed = false; }
        come
    }
    /// It stays where it is, but nothing is asked before it has been away: it was just let go, or refused.
    pub fn leave(&mut self, a: [u8; 6]) { self.of(a).armed = false; }
}

#[cfg(test)]
mod tests {
    use super::*;
    const A: [u8; 6] = [0xc0, 1, 2, 3, 4, 5];
    #[test] fn asks_once_when_a_sensor_comes_near() {
        let (mut e, t) = (Ear::new(-35), Instant::now());
        // what was measured: 1 m, 10 cm, against the hub, away
        let run = [-51, -58, -48, -42, -41, -40, -32, -24, -23, -22, -44, -23, -24, -36, -31, -30, -45, -52, -50, -23, -22];
        let asked: Vec<usize> = run.iter().enumerate().filter(|(i, d)| e.hear(A, **d, t + Duration::from_millis(300 * *i as u64))).map(|(i, _)| i).collect();
        assert_eq!(asked, [7, 20], "and again only after it has been away");
    }
    #[test] fn one_strong_or_old_one_is_not_near_and_a_sensor_let_go_is_left_alone() {
        let (mut e, t) = (Ear::new(-35), Instant::now());
        let at = |s| t + Duration::from_secs(s);
        assert!(!e.hear(A, -20, at(0)) && !e.hear(A, -20, at(3)) && !e.hear([9; 6], -20, at(3)));
        e.leave(A);
        for s in 4..20 { assert!(!e.hear(A, -20, at(s))); }
    }
}
