// SPDX-License-Identifier: Apache-2.0
//! Alarm state machine. Conditions, limits and priorities are data; this file is only the transitions.
use crate::model::*;
use alloc::{collections::BTreeMap, vec::Vec};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Priority { Low, Medium, High }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind { Physiological, Technical }

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Condition {
    Below(Param, f32),
    Above(Param, f32),
    /// A value that has been measured is no longer usable (DAT-04).
    Missing(Param),
    /// Sensor-to-hub radio link is down (ALM-27).
    LinkDown,
    /// A fault reported by the host program, for example a user interface that stopped answering (HAL-11).
    Fault(u8),
}
impl Condition {
    pub fn kind(self) -> Kind {
        match self { Condition::Below(..) | Condition::Above(..) => Kind::Physiological, _ => Kind::Technical }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rule { pub id: u16, pub condition: Condition, pub priority: Priority, pub delay_ms: Ms }

/// Example limits of a published ward study, not a treatment recommendation (ALM-31).
/// Priorities are placeholders until a risk analysis gives them (ALM-20).
pub fn demo_rules() -> Vec<Rule> {
    use {Condition::*, Param::*, Priority::*};
    [
        (1, Below(HeartRate, 30.0), High, 5_000), (2, Above(HeartRate, 150.0), High, 5_000),
        (3, Below(SpO2, 85.0), High, 30_000), (6, Below(SpO2Second, 85.0), High, 30_000),
        (4, Below(RespRate, 4.0), High, 120_000), (5, Above(RespRate, 35.0), Medium, 120_000),
        (10, Missing(HeartRate), Medium, 0), (11, Missing(SpO2), Medium, 0), (12, Missing(RespRate), Medium, 0),
        (13, Missing(Temperature), Low, 0), (14, Missing(SpO2Second), Medium, 0), (20, LinkDown, Medium, 2_000), (21, Fault(FAULT_UI), High, 0),
    ].into_iter().map(|(id, condition, priority, delay_ms)| Rule { id, condition, priority, delay_ms }).collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Clear,
    Pending { since: Ms },
    Active { since: Ms },
    Acknowledged { since: Ms },
    /// The condition ended unseen; the message stays until somebody acknowledges it.
    Latched { since: Ms, ended: Ms },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    Raised { rule: u16, priority: Priority, value: Option<f32> },
    Ended { rule: u16 },
    Latched { rule: u16 },
    Acknowledged { rule: u16 },
    PriorityRaised { rule: u16, priority: Priority },
    AudioPaused { until: Ms },
    AudioResumed { why: Resume },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resume { TimeOut, User, NewHighAlarm }

/// One visible alarm message.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Alert { pub rule: Rule, pub phase: Phase }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lamp { pub priority: Priority, pub flashing: bool }

/// Who asks. Only a person at the device may silence or acknowledge anything (AI-05).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Actor { DeviceUser, Agent, Remote }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused { NotAtDevice, NoSuchAlarm }

pub const FAULT_UI: u8 = 0;
pub const AUDIO_PAUSE_MS: Ms = 120_000; // ALM-10
pub const REMINDER_MS: Ms = 120_000; // ALM-33

pub struct Engine {
    rules: Vec<(Rule, Phase)>,
    values: BTreeMap<Param, Metric>,
    ageing: Ageing,
    link: bool,
    faults: u32,
    paused_until: Option<Ms>,
    log: Vec<(Ms, Event)>,
}

impl Engine {
    pub fn new(rules: Vec<Rule>, ageing: Ageing) -> Self {
        Engine { rules: rules.into_iter().map(|r| (r, Phase::Clear)).collect(), values: BTreeMap::new(), ageing, link: true, faults: 0, paused_until: None, log: Vec::new() }
    }

    pub fn input(&mut self, i: &Input) {
        match i {
            // an older value never replaces a newer one
            Input::Metric(m) => if self.values.get(&m.param).is_none_or(|o| m.at >= o.at) { self.values.insert(m.param, *m); },
            Input::Link(up) => self.link = *up,
            Input::Wave(_) => {}
        }
    }

    /// `n` is below 32.
    pub fn set_fault(&mut self, n: u8, on: bool) { let b = 1u32 << (n & 31); if on { self.faults |= b } else { self.faults &= !b } }

    /// Runs every transition that time or new data has made due. Call at least every 100 ms (ALM-32).
    pub fn tick(&mut self, now: Ms) {
        if self.paused_until.is_some_and(|t| now >= t) { self.resume(now, Resume::TimeOut); }
        for i in 0..self.rules.len() {
            let (rule, phase) = self.rules[i];
            let (present, value) = self.evaluate(rule.condition, now);
            let next = match (phase, present) {
                (Phase::Clear | Phase::Latched { .. }, Some(true)) if rule.delay_ms == 0 => self.raise(rule, value, now),
                (Phase::Clear, Some(true)) => Phase::Pending { since: now },
                (Phase::Pending { since }, Some(true)) if now - since >= rule.delay_ms => self.raise(rule, value, now),
                (Phase::Pending { .. }, Some(false) | None) => Phase::Clear,
                (Phase::Active { since }, Some(false)) if rule.priority == Priority::High && rule.condition.kind() == Kind::Physiological => {
                    self.log.push((now, Event::Latched { rule: rule.id }));
                    Phase::Latched { since, ended: now }
                }
                (Phase::Active { .. } | Phase::Acknowledged { .. }, Some(false)) => {
                    self.log.push((now, Event::Ended { rule: rule.id }));
                    Phase::Clear
                }
                // the measurement vanished during an alarm: never let it disappear quietly (ALM-12)
                (Phase::Active { since } | Phase::Acknowledged { since }, None) => {
                    self.log.push((now, Event::Latched { rule: rule.id }));
                    Phase::Latched { since, ended: now }
                }
                // a latched condition that comes back alarms at once: the delay has already been served
                (Phase::Latched { .. }, Some(true)) => self.raise(rule, value, now),
                (p, _) => p,
            };
            self.rules[i].1 = next;
        }
    }

    /// `None`: cannot be judged, because there is no usable value.
    fn evaluate(&self, c: Condition, now: Ms) -> (Option<bool>, Option<f32>) {
        let usable = |p| match self.values.get(&p).map(|m| m.shown(now, self.ageing)) {
            Some(Shown::Value(v) | Shown::Questionable(v) | Shown::Stale { value: v, .. }) => Some(v),
            _ => None,
        };
        match c {
            Condition::Below(p, l) => { let v = usable(p); (v.map(|v| v < l), v) }
            Condition::Above(p, l) => { let v = usable(p); (v.map(|v| v > l), v) }
            Condition::Missing(p) => (Some(self.values.contains_key(&p) && usable(p).is_none()), None),
            Condition::LinkDown => (Some(!self.link), None),
            Condition::Fault(n) => (Some(self.faults & (1 << n) != 0), None),
        }
    }

    fn raise(&mut self, rule: Rule, value: Option<f32>, now: Ms) -> Phase {
        self.log.push((now, Event::Raised { rule: rule.id, priority: rule.priority, value }));
        if rule.priority == Priority::High && self.paused_until.is_some() { self.resume(now, Resume::NewHighAlarm); }
        Phase::Active { since: now }
    }
    fn resume(&mut self, now: Ms, why: Resume) {
        self.paused_until = None;
        self.log.push((now, Event::AudioResumed { why }));
    }

    /// Silences this one alarm. Its message stays as long as the condition does (ALM-04, ALM-08).
    pub fn acknowledge(&mut self, id: u16, who: Actor, now: Ms) -> Result<(), Refused> {
        if who != Actor::DeviceUser { return Err(Refused::NotAtDevice); }
        let (_, phase) = self.rules.iter_mut().find(|(r, _)| r.id == id).ok_or(Refused::NoSuchAlarm)?;
        *phase = match *phase {
            Phase::Active { since } => Phase::Acknowledged { since },
            Phase::Latched { .. } => Phase::Clear,
            _ => return Err(Refused::NoSuchAlarm),
        };
        self.log.push((now, Event::Acknowledged { rule: id }));
        Ok(())
    }
    pub fn pause_audio(&mut self, who: Actor, now: Ms) -> Result<(), Refused> {
        if who != Actor::DeviceUser { return Err(Refused::NotAtDevice); }
        let until = now + AUDIO_PAUSE_MS;
        self.paused_until = Some(until);
        self.log.push((now, Event::AudioPaused { until }));
        Ok(())
    }
    pub fn resume_audio(&mut self, now: Ms) { if self.paused_until.is_some() { self.resume(now, Resume::User); } }

    /// A higher priority makes an acknowledged alarm sound again (ALM-09). Lowering it changes no state.
    pub fn set_priority(&mut self, id: u16, priority: Priority, now: Ms) {
        let mut raised = false;
        if let Some((rule, phase)) = self.rules.iter_mut().find(|(r, _)| r.id == id) {
            raised = priority > rule.priority;
            rule.priority = priority;
            if let (true, Phase::Acknowledged { since }) = (raised, *phase) { *phase = Phase::Active { since }; }
        }
        if raised { self.log.push((now, Event::PriorityRaised { rule: id, priority })); }
    }

    /// Visible messages, highest priority first; not affected by audio pause (ALM-10).
    pub fn alerts(&self) -> Vec<Alert> {
        let mut a: Vec<_> = self.rules.iter().filter(|(_, p)| !matches!(p, Phase::Clear | Phase::Pending { .. })).map(|&(rule, phase)| Alert { rule, phase }).collect();
        a.sort_by_key(|a| (core::cmp::Reverse(a.rule.priority), !matches!(a.phase, Phase::Active { .. }), a.rule.id));
        a
    }
    /// The alarm sound that should be playing now (ALM-25).
    pub fn sound(&self) -> Option<Priority> {
        if self.paused_until.is_some() { return None; }
        self.rules.iter().filter(|(_, p)| matches!(p, Phase::Active { .. })).map(|(r, _)| r.priority).max()
    }
    /// A short reminder every two minutes for messages nobody has acknowledged (ALM-33).
    pub fn reminder_due(&self, prev: Ms, now: Ms) -> bool {
        self.paused_until.is_none() && self.rules.iter().any(|(_, p)| matches!(p, Phase::Latched { ended, .. } if now > *ended && (now - ended) / REMINDER_MS > prev.saturating_sub(*ended) / REMINDER_MS))
    }
    pub fn lamp(&self) -> Option<Lamp> {
        let on = |p: &Phase| matches!(p, Phase::Active { .. } | Phase::Acknowledged { .. });
        let priority = self.rules.iter().filter(|(_, p)| on(p)).map(|(r, _)| r.priority).max()?;
        let flashing = priority != Priority::Low && self.rules.iter().any(|(r, p)| r.priority == priority && matches!(p, Phase::Active { .. }));
        Some(Lamp { priority, flashing })
    }
    pub fn audio_paused_until(&self) -> Option<Ms> { self.paused_until }
    pub fn link_up(&self) -> bool { self.link }
    pub fn shown(&self, p: Param, now: Ms) -> Shown { self.values.get(&p).map_or(Shown::NotMeasured, |m| m.shown(now, self.ageing)) }
    pub fn rules(&self) -> impl Iterator<Item = &Rule> { self.rules.iter().map(|(r, _)| r) }
    pub fn take_log(&mut self) -> Vec<(Ms, Event)> { core::mem::take(&mut self.log) }

    /// State to keep over a restart (ALM-34). An audio pause is deliberately not kept.
    pub fn save(&self) -> Vec<(Rule, Phase)> { self.rules.clone() }
    /// The clock may have started again from zero, so times are set to `now`; the first tick judges every condition.
    pub fn restore(saved: Vec<(Rule, Phase)>, ageing: Ageing, now: Ms) -> Self {
        let mut e = Engine::new(Vec::new(), ageing);
        e.rules = saved.into_iter().map(|(r, p)| (r, match p {
            Phase::Clear | Phase::Pending { .. } => Phase::Clear,
            // values are gone after a restart: keep the message until it is seen or judged again
            Phase::Active { .. } | Phase::Acknowledged { .. } | Phase::Latched { .. } => Phase::Latched { since: now, ended: now },
        })).collect();
        e
    }
}
