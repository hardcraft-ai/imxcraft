// SPDX-License-Identifier: Apache-2.0
//! A sensor from one hub to another, for example when the first one's battery is running out. The person shows the label to the
//! new hub. A sensor in use does not show itself on the radio, so the new hub also asks the others through the server:
//!
//!   new hub  -- ask: who has this sensor, my number -->  all
//!   its hub  -- held: my number -------------------->  new hub
//!   new hub  -- release: proof made with the label's key over both numbers -->  its hub, which lets the sensor go
//!
//! The holder checks the proof itself. Neither the server nor another board can free a sensor without its label, and what was
//! overheard is of no use a second time: the holder's number is new for every ask and good for one answer.
use hub_ipc::Handover;
use sensor_proto::Label;
use std::time::{Duration, Instant};

const ASKING: Duration = Duration::from_secs(15);
const OFFER: Duration = Duration::from_secs(5);
const OFFERS: usize = 8;

pub fn text(b: &[u8]) -> String { b.iter().map(|b| format!("{b:02X}")).collect() }
pub fn bytes<const N: usize>(s: &str) -> Option<[u8; N]> {
    if s.len() != 2 * N || !s.is_ascii() { return None; }
    let mut out = [0; N];
    for (i, o) in out.iter_mut().enumerate() { *o = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok()?; }
    Some(out)
}

fn number(s: &str) -> Option<[u8; 16]> { bytes(s) }

struct Offer { address: [u8; 6], asker: [u8; 16], holder: [u8; 16], at: Instant }
#[derive(Default)]
pub struct Desk { asking: Option<(Label, [u8; 16], Instant)>, offers: Vec<Offer> }
/// What to answer, and the sensor to let go.
pub type Outcome = (Option<Handover>, Option<[u8; 6]>);
impl Desk {
    /// The label was just shown here.
    pub fn ask(&mut self, l: &Label, random: [u8; 16]) -> Handover {
        self.asking = Some((l.clone(), random, Instant::now()));
        Handover::SensorAsk { sensor: text(&l.address), asker: text(&random) }
    }
    /// `held`: the sensors that have been paired here. One that is only being tried is not held: two hubs trying at the same
    /// time would each take it from the other.
    pub fn hear(&mut self, m: &Handover, held: &[Label], random: [u8; 16]) -> Outcome {
        self.offers.retain(|o| o.at.elapsed() < OFFER);
        match m {
            Handover::SensorAsk { sensor, asker } => {
                let (Some(l), Some(n)) = (held.iter().find(|l| text(&l.address) == *sensor), number(asker)) else { return (None, None) };
                if self.offers.len() == OFFERS { self.offers.remove(0); }
                self.offers.push(Offer { address: l.address, asker: n, holder: random, at: Instant::now() });
                (Some(Handover::SensorHeld { sensor: sensor.clone(), asker: asker.clone(), holder: text(&random) }), None)
            }
            Handover::SensorHeld { sensor, asker, holder } => {
                let Some((l, mine, at)) = &self.asking else { return (None, None) };
                let (true, Some(theirs)) = (at.elapsed() < ASKING && text(&l.address) == *sensor && number(asker) == Some(*mine), number(holder)) else { return (None, None) };
                let proof = text(&l.handover(mine, &theirs));
                (Some(Handover::SensorRelease { sensor: sensor.clone(), asker: asker.clone(), holder: holder.clone(), proof }), None)
            }
            Handover::SensorRelease { sensor, asker, holder, proof } => {
                let (Some(a), Some(h), Some(p)) = (number(asker), number(holder), number(proof)) else { return (None, None) };
                let Some(i) = self.offers.iter().position(|o| o.asker == a && o.holder == h && text(&o.address) == *sensor) else { return (None, None) };
                let o = self.offers.remove(i); // one try
                let Some(l) = held.iter().find(|l| l.address == o.address) else { return (None, None) };
                if !l.is_handover(&a, &h, &p) { eprintln!("{l:?}: asked for by a hub that does not know its label"); return (None, None); }
                (Some(Handover::SensorGone { sensor: sensor.clone(), asker: asker.clone() }), Some(o.address))
            }
            _ => (None, None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const L: Label = Label { address: [0xc0, 1, 2, 3, 4, 5], key: [7; 16] };
    fn say(o: Outcome) -> Handover { assert_eq!(o.1, None); o.0.expect("an answer") }
    #[test] fn a_shown_label_moves_the_sensor() {
        let (mut new, mut old, mut third) = (Desk::default(), Desk::default(), Desk::default());
        let ask = new.ask(&L, [1; 16]);
        assert_eq!(third.hear(&ask, &[], [9; 16]), (None, None));
        let held = say(old.hear(&ask, &[L], [2; 16]));
        assert_eq!(third.hear(&held, &[], [9; 16]), (None, None), "it did not ask");
        let release = say(new.hear(&held, &[], [9; 16]));
        assert!(!serde_json::to_string(&release).unwrap().contains(&text(&L.key)));
        assert!(matches!(old.hear(&release, &[L], [9; 16]), (Some(Handover::SensorGone { .. }), Some(a)) if a == L.address));
        // heard again by somebody and sent again, to a hub that has the sensor once more
        assert_eq!(old.hear(&release, &[L], [9; 16]), (None, None));
        old.hear(&ask, &[L], [3; 16]);
        assert_eq!(old.hear(&release, &[L], [9; 16]), (None, None));
    }
    #[test] fn nobody_takes_it_without_the_label() {
        let (mut thief, mut old) = (Desk::default(), Desk::default());
        let guess = Label { key: [8; 16], ..L };
        let ask = thief.ask(&guess, [1; 16]);
        let release = { let h = say(old.hear(&ask, &[L], [2; 16])); say(thief.hear(&h, &[], [9; 16])) };
        assert_eq!(old.hear(&release, &[L], [9; 16]), (None, None));
        // and one offer is one try
        let Handover::SensorRelease { sensor, asker, holder, .. } = release else { panic!() };
        let right = Handover::SensorRelease { sensor, asker, holder, proof: text(&L.handover(&[1; 16], &[2; 16])) };
        assert_eq!(old.hear(&right, &[L], [9; 16]), (None, None));
    }
    #[test] fn nonsense_is_passed_over() {
        let mut d = Desk::default();
        for bad in ["", "zz", "ääääääääääääääää", &"0".repeat(31), &"0".repeat(4_000)] {
            assert_eq!(d.hear(&Handover::SensorAsk { sensor: text(&L.address), asker: bad.into() }, &[L], [2; 16]), (None, None));
            assert_eq!(d.hear(&Handover::SensorRelease { sensor: text(&L.address), asker: bad.into(), holder: bad.into(), proof: bad.into() }, &[L], [2; 16]), (None, None));
        }
        let ask = Desk::default().ask(&L, [1; 16]);
        for _ in 0..100 { d.hear(&ask, &[L], [2; 16]); }
        assert!(d.offers.len() <= OFFERS);
    }
}
