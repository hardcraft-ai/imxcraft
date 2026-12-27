// SPDX-License-Identifier: Apache-2.0
//! What the person sees of an update, and whether it may begin: never while a sensor is paired.
use hub_ipc::{Battery, Update, UpdateDo, UpdatePhase};

/// "Later" is this long, or until the sensors have been let go.
const LATER_MS: u64 = 4 * 3_600_000;
/// With less than this it is not begun on the battery.
const CHARGE: u8 = 20;

#[derive(Default)]
pub struct Desk { now: Option<Update>, hidden: Option<(Update, u64)> }
impl Desk {
    /// Every round: `told` is the updater's file, `sensors` how many are paired, the lost ones too.
    pub fn look(&mut self, told: Option<Update>, sensors: usize, battery: &Option<Battery>, now: u64) {
        self.now = told.map(|u| Update { blocked: if u.phase != UpdatePhase::Available { None } else if sensors > 0 { Some("sensor".into()) } else if battery.as_ref().is_some_and(|b| !b.charging && b.percent < CHARGE) { Some("battery".into()) } else { None }, ..u });
        let same = |h: &Update, u: &Update| h.phase == u.phase && h.number == u.number && (h.blocked == u.blocked || h.blocked.is_none());
        if self.hidden.as_ref().is_some_and(|(h, until)| now >= *until || self.now.as_ref().is_some_and(|u| !same(h, u))) { self.hidden = None; }
    }
    pub fn shown(&self) -> Option<Update> { self.now.clone().filter(|_| self.hidden.is_none()) }
    pub fn go(&self) -> Result<UpdateDo, String> {
        match &self.now {
            Some(Update { phase: UpdatePhase::Available, blocked: None, number, .. }) => Ok(UpdateDo::Go { number: *number }),
            Some(Update { phase: UpdatePhase::Available, blocked: Some(why), .. }) => Err(format!("Update: {why}")),
            _ => Err("NoUpdate".into()),
        }
    }
    /// The answer for the updater, when it has one to wait for.
    pub fn later(&mut self, now: u64) -> Option<UpdateDo> {
        let u = self.now.clone().filter(|u| !u.phase.busy())?;
        let seen = u.phase != UpdatePhase::Available;
        self.hidden = Some((u, now + LATER_MS));
        seen.then_some(UpdateDo::Seen)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn told(phase: UpdatePhase) -> Option<Update> { Some(Update { phase, number: 7, version: "0.2".into(), ..Default::default() }) }
    #[test] fn never_while_a_sensor_is_paired() {
        let mut d = Desk::default();
        d.look(told(UpdatePhase::Available), 1, &None, 0);
        assert_eq!(d.shown().unwrap().blocked.unwrap(), "sensor"); assert!(d.go().is_err());
        d.look(told(UpdatePhase::Available), 0, &None, 0);
        assert_eq!(d.go(), Ok(UpdateDo::Go { number: 7 }));
        d.look(told(UpdatePhase::Available), 0, &Some(Battery { percent: 19, ..Default::default() }), 0); assert!(d.go().is_err());
        d.look(told(UpdatePhase::Available), 0, &Some(Battery { percent: 19, charging: true, ..Default::default() }), 0); assert!(d.go().is_ok());
        for p in [UpdatePhase::Installing, UpdatePhase::Trial, UpdatePhase::Done, UpdatePhase::RolledBack] { d.look(told(p), 0, &None, 0); assert!(d.go().is_err(), "{p:?}"); }
        d.look(None, 0, &None, 0); assert!(d.go().is_err());
    }
    #[test] fn later_hides_it_until_the_sensors_are_gone_or_the_time_is_up() {
        let mut d = Desk::default();
        d.look(told(UpdatePhase::Available), 1, &None, 0); assert_eq!(d.later(0), None); assert_eq!(d.shown(), None);
        d.look(told(UpdatePhase::Available), 1, &None, 1_000); assert_eq!(d.shown(), None);
        d.look(told(UpdatePhase::Available), 0, &None, 2_000); assert!(d.shown().is_some());
        d.later(2_000);
        // said while it could have been installed: a sensor paired after that is no reason to ask again
        d.look(told(UpdatePhase::Available), 1, &None, 3_000); assert_eq!(d.shown(), None);
        d.look(told(UpdatePhase::Available), 1, &None, 2_000 + LATER_MS); assert!(d.shown().is_some());
        d.look(told(UpdatePhase::RolledBack), 0, &None, 0); assert_eq!(d.later(0), Some(UpdateDo::Seen));
        d.look(told(UpdatePhase::Installing), 0, &None, 0); assert_eq!(d.later(0), None); assert!(d.shown().is_some());
    }
}
