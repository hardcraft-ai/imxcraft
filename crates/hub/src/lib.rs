// SPDX-License-Identifier: Apache-2.0
//! What every hub does, whatever it runs on: `hubd` on a board, `hub-phone` in a telephone.
pub mod external;
pub mod tone;
use external::External;
use hub_core::*;
use hub_ipc::{Alert, State, Value};
use hub_sim::Sim;
use profile::Profile;
use std::sync::Arc;

pub fn prio(p: Priority) -> String { match p { Priority::High => "high", Priority::Medium => "medium", Priority::Low => "low" }.into() }

/// The simulator is known by type: only it has scenarios, so nothing can start one on live data (AI-04).
pub enum Feed { Sim(Sim), External(External), Auto { sim: Sim, adapter: External, live: bool, profile: Arc<Profile> } }
impl Feed {
    pub fn a(&mut self) -> &mut dyn Adapter { match self { Feed::Sim(s) | Feed::Auto { sim: s, live: false, .. } => s, Feed::External(x) | Feed::Auto { adapter: x, live: true, .. } => x } }
    pub fn sim(&mut self) -> Option<&mut Sim> { if let Feed::Sim(s) | Feed::Auto { sim: s, live: false, .. } = self { Some(s) } else { None } }
    pub fn sensors(&self, now: u64) -> Vec<hub_ipc::Sensor> { match self { Feed::External(x) | Feed::Auto { adapter: x, live: true, .. } => x.sensors(now), _ => vec![] } }
    /// An adapter that comes takes over. True: the source has changed, and nothing of the old one may stay on the screen (MOD-04).
    pub fn arrived(&mut self, now: u64) -> bool {
        let Feed::Auto { adapter, live: live @ false, .. } = self else { return false };
        let first = adapter.poll(now);
        *live = adapter.ready();
        if *live { adapter.hold(first); }
        *live
    }
    pub fn simulator(&mut self) -> bool {
        let Feed::Auto { sim, adapter, live: live @ true, profile } = self else { return false };
        adapter.close(); *sim = Sim::new(profile.clone(), 1); *live = false;
        true
    }
    pub fn start(&mut self, id: &str, now: u64) -> Result<(), String> {
        if self.sim().ok_or("NotASimulator")?.start(id, now) { Ok(()) } else { Err("NoSuchScenario".into()) }
    }
}

/// What the engine and the source know. What else the hub has to tell, `rest`, the caller fills in.
pub fn state(e: &Engine, f: &Profile, sim: &mut Feed, now: u64, epoch: u64, rest: State) -> State {
    let measured = |p| e.shown(p, now) != Shown::NotMeasured;
    let places = f.places(measured);
    let values = f.all().map(|p| {
        let q = f.quantity(p);
        let (status, value, age_ms) = match e.shown(p, now) {
            Shown::NotMeasured => ("not_measured", None, None),
            Shown::Value(v) => ("valid", Some(v), None),
            Shown::Questionable(v) => ("questionable", Some(v), None),
            Shown::Stale { value, age_ms } => ("stale", Some(value), Some(age_ms)),
            Shown::Missing(Reason::SensorOff) => ("sensor_off", None, None),
            Shown::Missing(Reason::Invalid) => ("invalid", None, None),
            Shown::Missing(Reason::TooOld) => ("too_old", None, None),
        };
        let limit = |of: fn(Condition) -> Option<(Param, f32)>| e.rules().find_map(|r| of(r.condition).filter(|(q, _)| *q == p).map(|(_, l)| l));
        Value { name: q.name.clone(), unit: q.ucum.clone(), mdc: q.mdc, label: q.label.clone(), show: q.unit.clone(), thousands: q.thousands.clone(), decimals: q.decimals, tint: profile::colour(&q.tint).unwrap_or(0xffffff),
            place: places.iter().position(|x| *x == Some(p)).map_or("", |i| ["main", "left", "right", "fourth"][i]).into(), number: f.number(p, measured), status: status.into(), value, age_ms,
            low: limit(|c| if let Condition::Below(p, l) = c { Some((p, l)) } else { None }), high: limit(|c| if let Condition::Above(p, l) = c { Some((p, l)) } else { None }) }
    }).collect();
    let alerts = e.alerts().into_iter().map(|a| {
        let (phase, since_ms) = match a.phase { Phase::Active { since } => ("active", since), Phase::Acknowledged { since } => ("acknowledged", since), Phase::Latched { since, .. } => ("latched", since), _ => ("", 0) };
        Alert { id: a.rule.id, text: f.alarm(a.rule.id, measured), priority: prio(a.rule.priority), technical: a.rule.condition.kind() == Kind::Technical, phase: phase.into(), since_ms }
    }).collect();
    let scenario = sim.sim().map(|s| (s.scenario().id.clone(), s.scenario().name.clone()));
    State { now_ms: now, mono_ms: now + epoch, source: match sim.a().source() { Source::Sim => "sim", Source::Replay => "replay", Source::Live => "live" }.into(), source_version: sim.a().version(), 
        scenario: scenario.as_ref().map(|s| s.0.clone()), scenario_name: scenario.map(|s| s.1), banner: f.banner.clone(), sweep: f.sweep.clone(), traces: f.traces.iter().map(|t| hub_ipc::TraceName { kind: t.kind.clone(), label: t.label.clone() }).collect(), link: e.link_up(), values, alerts, sound: e.sound().map(prio), lamp: e.lamp().map(|l| prio(l.priority)), lamp_flashing: e.lamp().is_some_and(|l| l.flashing),
        audio_pause_left_s: e.audio_paused_until().map(|t| t.saturating_sub(now).div_ceil(1_000) as u32), sensors: sim.sensors(now), ..rest }
}

