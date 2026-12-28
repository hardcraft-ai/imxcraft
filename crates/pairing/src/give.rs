// SPDX-License-Identifier: Apache-2.0
//! All sensors of a hub to another one, when a person asks so where they are: for a battery that runs out, or a hub that is to be
//! updated or put away. The other hub is chosen among those that are heard, so it is in the same place.
//!
//!   this hub   -- give: sensor, to whom, proof made with its label's key -->  that hub
//!   that hub   gets the label, from its own memory or the server, looks at the proof, and does as if the label had been shown to it
//!              (`handover.rs`), or says why not
//!
//! One at a time, so that at most one sensor is without a hub, and that for a second. One that does not go over stays here as it was.
use crate::handover::{bytes, text};
use hub_ipc::{Handover, NotTaken, PairPhase};
use sensor_proto::{Label, air::Hub};
use web_time::{Duration, Instant};

/// A hub that is there asks for the sensor at once.
const ANSWER: Duration = Duration::from_secs(4);
/// `handover::LENT` and a little.
const GO: Duration = Duration::from_secs(22);

#[derive(PartialEq)]
enum At { Offered, Asked }
/// The side that gives.
pub struct Giver { to: Hub, pub hub: String, name: String, waiting: Vec<Label>, now: Option<(Label, [u8; 16], Instant, At)>, pub done: u8, pub all: u8 }
impl Giver {
    /// `name`: this hub's own.
    pub fn new(to: Hub, hub: &str, name: &str, sensors: Vec<Label>) -> Giver { Giver { to, hub: hub.into(), name: name.into(), all: sensors.len() as u8, waiting: sensors, now: None, done: 0 } }
    /// Call at every round: something to send now and then. `None` twice in a row is no end; see [`Giver::over`].
    pub fn next(&mut self, random: impl FnOnce() -> [u8; 16]) -> Option<Handover> {
        if self.now.as_ref().is_some_and(|(l, _, at, how)| { let late = at.elapsed() > if *how == At::Offered { ANSWER } else { GO }; if late { eprintln!("{l:?}: did not go to {}", self.hub); } late }) { self.now = None; }
        if self.now.is_some() || self.waiting.is_empty() { return None; }
        let (l, n) = (self.waiting.remove(0), random());
        let m = Handover::SensorGive { sensor: text(&l.address), to: text(&self.to), giver: text(&n), name: self.name.clone(), proof: text(&l.give(&self.to, &n)) };
        self.now = Some((l, n, Instant::now(), At::Offered));
        Some(m)
    }
    /// The other hub has asked for it: it is being fetched.
    pub fn lent(&mut self, address: [u8; 6]) { if let Some((l, _, at, how)) = &mut self.now && l.address == address { (*at, *how) = (Instant::now(), At::Asked); } }
    pub fn gone(&mut self, address: [u8; 6]) { if self.now.take_if(|n| n.0.address == address).is_some() { self.done += 1; } }
    pub fn hear(&mut self, m: &Handover) {
        if let Handover::SensorNotTaken { sensor, giver, why } = m && let Some((l, ..)) = self.now.take_if(|(l, n, ..)| text(&l.address) == *sensor && text(n) == *giver) {
            eprintln!("{l:?}: {} did not take it: {why:?}", self.hub);
            // the next one would fare no better
            if matches!(why, NotTaken::Full | NotTaken::Updating | NotTaken::Busy) { self.waiting.clear(); }
        }
    }
    pub fn over(&self) -> bool { self.now.is_none() && self.waiting.is_empty() }
    pub fn phase(&self) -> PairPhase { if !self.over() { PairPhase::Giving } else if self.done == self.all { PairPhase::Given } else { PairPhase::GivenPart } }
}

/// The side that gets: a sensor that was offered, until its label is known.
pub struct Gift { pub sensor: String, giver: String, proof: String, pub hub: String, me: Hub, pub taken: bool, at: Instant }
impl Gift {
    pub fn offered(m: &Handover, me: Hub) -> Option<Gift> {
        let Handover::SensorGive { sensor, to, giver, name, proof } = m else { return None };
        (*to == text(&me) && bytes::<6>(sensor).is_some() && bytes::<16>(giver).is_some() && bytes::<16>(proof).is_some())
            .then(|| Gift { sensor: sensor.clone(), giver: giver.clone(), proof: proof.clone(), hub: sensor_proto::air::AboutHub::name(name).to_string(), me, taken: false, at: Instant::now() })
    }
    /// Did somebody who has this label give it.
    pub fn is_sound(&self, l: &Label) -> bool { text(&l.address) == self.sensor && matches!((bytes(&self.giver), bytes(&self.proof)), (Some(n), Some(p)) if l.is_give(&self.me, &n, &p)) }
    /// Nothing has come of it.
    pub fn old(&self) -> bool { self.at.elapsed() > Duration::from_secs(30) }
    pub fn not_taken(&self, why: NotTaken) -> Handover { Handover::SensorNotTaken { sensor: self.sensor.clone(), giver: self.giver.clone(), why } }
}

#[cfg(test)]
mod tests {
    use super::*;
    const ME: Hub = [1, 2, 3];
    fn l(n: u8) -> Label { Label { address: [0xc0, 0, 0, 0, 0, n], key: [n; 16] } }
    #[test] fn one_at_a_time_and_all_of_them() {
        let mut g = Giver::new(ME, "there", "here", vec![l(1), l(2)]);
        for n in 1..=2 {
            assert_eq!(g.phase(), PairPhase::Giving);
            let m = g.next(|| [n; 16]).unwrap();
            assert!(g.next(|| panic!("the first is on its way")).is_none());
            let gift = Gift::offered(&m, ME).unwrap();
            assert!(gift.is_sound(&l(n)) && gift.hub == "here" && Gift::offered(&m, [9; 3]).is_none());
            g.lent(l(n).address); g.gone(l(9).address); assert!(!g.over());
            g.gone(l(n).address);
        }
        assert_eq!((g.phase(), g.done, g.all), (PairPhase::Given, 2, 2));
    }
    #[test] fn only_who_has_the_label_gives() {
        let m = Giver::new(ME, "", "", vec![Label { key: [7; 16], ..l(1) }]).next(|| [1; 16]).unwrap();
        let g = Gift::offered(&m, ME).unwrap();
        assert!(!g.is_sound(&l(1)) && !g.is_sound(&l(2)));
        // the same proof for another hub or with another number is none
        let Handover::SensorGive { sensor, name, proof, .. } = Giver::new([9; 3], "", "", vec![l(1)]).next(|| [1; 16]).unwrap() else { panic!() };
        assert!(!Gift::offered(&Handover::SensorGive { sensor, name, proof, to: text(&ME), giver: text(&[1; 16]) }, ME).unwrap().is_sound(&l(1)));
        for bad in ["", "zz", "ää"] { assert!(Gift::offered(&Handover::SensorGive { sensor: bad.into(), name: bad.into(), proof: bad.into(), to: text(&ME), giver: bad.into() }, ME).is_none()); }
    }
    #[test] fn what_does_not_go_stays() {
        let mut g = Giver::new(ME, "there", "here", vec![l(1), l(2), l(3)]);
        let no = |m: &Handover, why| Gift::offered(m, ME).unwrap().not_taken(why);
        let m = g.next(|| [1; 16]).unwrap();
        g.hear(&no(&m, NotTaken::Unknown));
        let m = g.next(|| [2; 16]).expect("the next one is tried"); g.gone(l(2).address);
        g.hear(&no(&m, NotTaken::Full)); // late
        let m = g.next(|| [3; 16]).unwrap(); g.hear(&no(&m, NotTaken::Full));
        assert_eq!((g.phase(), g.done, g.all), (PairPhase::GivenPart, 1, 3));
    }
}
