// SPDX-License-Identifier: Apache-2.0
//! One test per row of the alarm state machine in the requirement list; the name carries the number.
use hub_core::{Actor::*, Condition::*, Phase, Priority::*, *};

const HEAT: Param = Param(0);
const DAMP: Param = Param(1);
const SOIL: Param = Param(2);

const HI: Rule = Rule { id: 1, condition: Above(HEAT, 50.0), priority: High, delay_ms: 5_000 };
const MED: Rule = Rule { id: 2, condition: Above(DAMP, 35.0), priority: Medium, delay_ms: 1_000 };
const MISS: Rule = Rule { id: 3, condition: Missing(HEAT), priority: Medium, delay_ms: 0 };

struct Rig { e: Engine, now: Ms, heat: f32, damp: f32, send: bool }
impl Rig {
    fn new() -> Self { Rig { e: Engine::new(vec![HI, MED, MISS], Ageing::default()), now: 1_000, heat: 20.0, damp: 15.0, send: true } }
    fn m(&self, param: Param, value: f32) -> Input { Input::Metric(Metric { param, value, validity: Validity::Valid, at: self.now, source: Source::Sim }) }
    /// Runs the clock in 100 ms steps with a new value every second.
    fn run(&mut self, ms: Ms) {
        let end = self.now + ms;
        while self.now < end {
            if self.send && self.now % 1_000 == 0 { let (a, b) = (self.m(HEAT, self.heat), self.m(DAMP, self.damp)); self.e.input(&a); self.e.input(&b); }
            self.e.tick(self.now);
            self.now += 100;
        }
    }
    fn phase(&self, id: u16) -> Phase { self.e.save().iter().find(|(r, _)| r.id == id).unwrap().1 }
    fn alarming() -> Self { let mut r = Rig::new(); r.heat = 70.0; r.run(6_000); assert!(matches!(r.phase(1), Phase::Active { .. })); r }
}
fn events(r: &mut Rig) -> Vec<Event> { r.e.take_log().into_iter().map(|e| e.1).collect() }

#[test] fn alm01_limit_starts_delay_without_signals() {
    let mut r = Rig::new(); r.heat = 70.0; r.run(4_900);
    assert!(matches!(r.phase(1), Phase::Pending { .. }));
    assert!(r.e.alerts().is_empty() && r.e.sound().is_none() && r.e.lamp().is_none());
}
#[test] fn alm02_short_excursion_never_alarms() {
    let mut r = Rig::new(); r.heat = 70.0; r.run(4_000); r.heat = 20.0; r.run(1_100);
    assert_eq!(r.phase(1), Phase::Clear);
    r.heat = 70.0; r.run(4_900); // the delay starts again from zero
    assert!(matches!(r.phase(1), Phase::Pending { .. }));
}
#[test] fn alm03_alarm_after_delay() {
    let mut r = Rig::new(); r.heat = 70.0; r.run(5_100);
    assert_eq!(r.e.sound(), Some(High));
    assert_eq!(r.e.lamp(), Some(Lamp { priority: High, flashing: true }));
    assert_eq!(events(&mut r), [Event::Raised { rule: 1, priority: High, value: Some(70.0) }]);
}
#[test] fn alm04_acknowledge_silences_only_this_alarm_and_message_stays() {
    let mut r = Rig::alarming(); r.damp = 40.0; r.run(3_000);
    r.e.acknowledge(1, DeviceUser, r.now).unwrap();
    assert_eq!(r.e.sound(), Some(Medium));
    assert_eq!(r.e.alerts().len(), 2);
    assert!(!r.e.lamp().unwrap().flashing);
}
#[test] fn alm05_acknowledgement_lapses_with_the_condition() {
    let mut r = Rig::alarming(); r.e.acknowledge(1, DeviceUser, r.now).unwrap();
    r.heat = 20.0; r.run(1_100); assert_eq!(r.phase(1), Phase::Clear);
    r.heat = 70.0; r.run(6_100); assert_eq!(r.e.sound(), Some(High));
}
#[test] fn alm06_medium_ends_by_itself() {
    let mut r = Rig::new(); r.damp = 40.0; r.run(2_100); assert_eq!(r.e.sound(), Some(Medium));
    r.damp = 15.0; r.run(1_100); assert!(r.e.alerts().is_empty());
    assert_eq!(events(&mut r).last(), Some(&Event::Ended { rule: 2 }));
}
#[test] fn alm07_alm08_high_latches_until_acknowledged() {
    let mut r = Rig::alarming(); r.heat = 20.0; r.run(1_100);
    assert!(matches!(r.phase(1), Phase::Latched { .. }));
    assert!(r.e.sound().is_none() && r.e.lamp().is_none() && r.e.alerts().len() == 1);
    r.e.acknowledge(1, DeviceUser, r.now).unwrap();
    assert!(r.e.alerts().is_empty());
}
#[test] fn alm07_latched_alarm_that_returns_sounds_at_once() {
    let mut r = Rig::alarming(); r.heat = 20.0; r.run(2_000); r.heat = 70.0; r.run(1_100);
    assert_eq!(r.e.sound(), Some(High));
}
#[test] fn alm09_raised_priority_sounds_again() {
    let mut r = Rig::new(); r.damp = 40.0; r.run(2_100); r.e.acknowledge(2, DeviceUser, r.now).unwrap(); assert!(r.e.sound().is_none());
    r.e.set_priority(2, High, r.now); assert_eq!(r.e.sound(), Some(High));
}
#[test] fn alm10_audio_pause_keeps_everything_visible() {
    let mut r = Rig::alarming(); r.e.pause_audio(DeviceUser, r.now).unwrap(); r.run(1_000);
    assert!(r.e.sound().is_none());
    assert_eq!(r.e.alerts().len(), 1);
    assert!(r.e.lamp().unwrap().flashing);
}
#[test] fn alm11_pause_ends_by_time_user_and_new_high_alarm() {
    let mut r = Rig::alarming(); r.e.pause_audio(DeviceUser, r.now).unwrap();
    r.run(AUDIO_PAUSE_MS - 200); assert!(r.e.sound().is_none());
    r.run(400); assert_eq!(r.e.sound(), Some(High));
    r.e.pause_audio(DeviceUser, r.now).unwrap(); r.e.resume_audio(r.now); assert_eq!(r.e.sound(), Some(High));
    let mut r = Rig::new(); r.damp = 40.0; r.run(2_100); r.e.pause_audio(DeviceUser, r.now).unwrap();
    r.heat = 70.0; r.run(6_100); assert_eq!(r.e.sound(), Some(High));
    assert!(events(&mut r).contains(&Event::AudioResumed { why: Resume::NewHighAlarm }));
}
#[test] fn alm12_lost_measurement_never_ends_an_alarm_quietly() {
    for ack in [false, true] {
        let mut r = Rig::alarming(); if ack { r.e.acknowledge(1, DeviceUser, r.now).unwrap(); }
        r.send = false; r.run(12_000);
        assert!(matches!(r.phase(1), Phase::Latched { .. }), "ack {ack}");
        assert!(matches!(r.phase(3), Phase::Active { .. }));
        assert_eq!(r.e.sound(), Some(Medium));
    }
}
#[test] fn alm33_reminder_every_two_minutes_for_unseen_alarm() {
    let mut r = Rig::alarming(); r.heat = 20.0; r.run(1_100);
    let (mut n, mut prev) = (0, r.now);
    for _ in 0..500 { r.run(1_000); n += r.e.reminder_due(prev, r.now) as u32; prev = r.now; }
    assert_eq!(n, 4);
}
#[test] fn alm34_unseen_alarm_survives_restart() {
    let r = Rig::alarming(); let mut e = Engine::restore(r.e.save(), Ageing::default(), 0); e.tick(0);
    assert_eq!(e.alerts().len(), 1);
    e.input(&Input::Metric(Metric { param: HEAT, value: 70.0, validity: Validity::Valid, at: 100, source: Source::Sim })); e.tick(100);
    assert_eq!(e.sound(), Some(High)); // no second delay
}
#[test] fn ai05_agent_and_remote_can_silence_nothing() {
    let mut r = Rig::alarming();
    for who in [Agent, Remote] {
        assert_eq!(r.e.acknowledge(1, who, r.now), Err(Refused::NotAtDevice));
        assert_eq!(r.e.pause_audio(who, r.now), Err(Refused::NotAtDevice));
    }
    assert_eq!(r.e.sound(), Some(High));
}
#[test] fn dat_validity_and_age_decide_what_is_shown() {
    let m = |validity, value| Metric { param: SOIL, value, validity, at: 1_000, source: Source::Sim };
    let a = Ageing::default();
    assert_eq!(m(Validity::Valid, 97.0).shown(4_000, a), Shown::Value(97.0));
    assert_eq!(m(Validity::Valid, 97.0).shown(4_001, a), Shown::Stale { value: 97.0, age_ms: 3_001 });
    assert_eq!(m(Validity::Questionable, 97.0).shown(11_001, a), Shown::Missing(Reason::TooOld));
    assert_eq!(m(Validity::Questionable, 97.0).shown(1_000, a), Shown::Questionable(97.0));
    assert_eq!(m(Validity::SensorOff, 97.0).shown(1_000, a), Shown::Missing(Reason::SensorOff));
    assert_eq!(m(Validity::Valid, f32::NAN).shown(1_000, a), Shown::Missing(Reason::Invalid));
}
#[test] fn dat_old_value_never_replaces_a_newer_one() {
    let mut r = Rig::new(); r.run(3_000); let mut old = r.m(HEAT, 70.0); if let Input::Metric(m) = &mut old { m.at = 500; }
    r.e.input(&old); assert_eq!(r.e.shown(HEAT, r.now), Shown::Value(20.0));
}
