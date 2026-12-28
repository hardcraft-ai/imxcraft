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

/// What a hub without a sensor has: no values, and so no alarms of any.
#[derive(Default)]
pub struct Nothing;
impl Adapter for Nothing {
    fn source(&self) -> Source { Source::None }
    fn version(&self) -> String { String::new() }
    fn poll(&mut self, _: Ms) -> Vec<Input> { vec![] }
}

/// The simulator is known by type: only it has scenarios, so nothing can start one on live data (AI-04).
/// `Sensors` is a hub in use: without a sensor it rests. `Auto` has the simulator in that place, for trying things without a sensor.
pub enum Feed { Sim(Sim), External(External), Auto { sim: Sim, adapter: External, live: bool, profile: Arc<Profile> }, Sensors { adapter: External, live: bool, nothing: Nothing } }
impl Feed {
    pub fn sensors_only(adapter: External) -> Feed { Feed::Sensors { adapter, live: false, nothing: Nothing } }
    pub fn a(&mut self) -> &mut dyn Adapter { match self { Feed::Sim(s) | Feed::Auto { sim: s, live: false, .. } => s, Feed::External(x) | Feed::Auto { adapter: x, live: true, .. } | Feed::Sensors { adapter: x, live: true, .. } => x, Feed::Sensors { nothing, .. } => nothing } }
    /// A sensor is in use, heard or not.
    pub fn live(&self) -> bool { match self { Feed::Sim(_) => false, Feed::External(_) => true, Feed::Auto { live, .. } | Feed::Sensors { live, .. } => *live } }
    /// There is nothing to measure, to show or to send until a sensor comes.
    pub fn rests(&self) -> bool { matches!(self, Feed::Sensors { live: false, .. }) }
    pub fn sim(&mut self) -> Option<&mut Sim> { if let Feed::Sim(s) | Feed::Auto { sim: s, live: false, .. } = self { Some(s) } else { None } }
    pub fn sensors(&self, now: u64) -> Vec<hub_ipc::Sensor> { match self { Feed::External(x) | Feed::Auto { adapter: x, live: true, .. } | Feed::Sensors { adapter: x, live: true, .. } => x.sensors(now), _ => vec![] } }
    /// An adapter that comes takes over. True: the source has changed, and nothing of the old one may stay on the screen (MOD-04).
    pub fn arrived(&mut self, now: u64) -> bool {
        let (Feed::Auto { adapter, live: live @ false, .. } | Feed::Sensors { adapter, live: live @ false, .. }) = self else { return false };
        let first = adapter.poll(now);
        adapter.emptied(); // came and was let go in the same breath: not for the next one
        *live = adapter.ready();
        if *live { adapter.hold(first); }
        *live
    }
    /// The person lets the sensors go: back to what the hub is without them. True: the source has changed.
    pub fn leave(&mut self) -> bool {
        match self {
            Feed::Auto { sim, adapter, live: live @ true, profile } => { adapter.close(); *sim = Sim::new(profile.clone(), 1); *live = false; true }
            Feed::Sensors { adapter, live: live @ true, .. } => { adapter.close(); *live = false; true }
            _ => false,
        }
    }
    /// The last sensor went to another hub: as when the person lets it go here.
    pub fn emptied(&mut self) -> bool {
        let (Feed::Auto { adapter, live: true, .. } | Feed::Sensors { adapter, live: true, .. }) = self else { return false };
        adapter.emptied() && self.leave()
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
    State { now_ms: now, mono_ms: now + epoch, source: match sim.a().source() { Source::Sim => "sim", Source::Replay => "replay", Source::Live => "live", Source::None => "none" }.into(), source_version: sim.a().version(), 
        scenario: scenario.as_ref().map(|s| s.0.clone()), scenario_name: scenario.map(|s| s.1), banner: f.banner.clone(), sweep: f.sweep.clone(), traces: f.traces.iter().map(|t| hub_ipc::TraceName { kind: t.kind.clone(), label: t.label.clone() }).collect(), link: e.link_up(), values, alerts, sound: e.sound().map(prio), lamp: e.lamp().map(|l| prio(l.priority)), lamp_flashing: e.lamp().is_some_and(|l| l.flashing),
        audio_pause_left_s: e.audio_paused_until().map(|t| t.saturating_sub(now).div_ceil(1_000) as u32), sensors: sim.sensors(now), ..rest }
}

#[cfg(test)]
mod tests {
    use super::*;
    use external::{Door, Line};
    use hub_ipc::FromSource;
    use std::{cell::RefCell, rc::Rc};
    struct Wire(Rc<RefCell<Vec<FromSource>>>, bool);
    impl Line for Wire {
        fn receive(&mut self) -> Vec<FromSource> { self.0.take() }
        fn refuse(&mut self, why: String) { panic!("{why}") }
        fn open(&self) -> bool { self.1 }
        fn end(&mut self) { self.1 = false; }
    }
    /// A hub in use: silence without a sensor, the sensor's values and alarms with it, silence again when it has been let go.
    #[test] fn without_a_sensor_nothing_is_measured_and_nothing_alarms() {
        let f = Arc::new(Profile::read(profile::GREENHOUSE).unwrap());
        let (said, mut come) = (Rc::new(RefCell::new(vec![])), None);
        let waiting = Rc::new(RefCell::new(None::<Wire>));
        let w = waiting.clone();
        let door: Door = Box::new(move || w.take().map(|w| Box::new(w) as Box<dyn Line>));
        let mut feed = Feed::sensors_only(External::new(door, f.clone()));
        let mut e = Engine::new(f.rules(), Ageing::default());
        let mut run = |feed: &mut Feed, e: &mut Engine, from: u64, to: u64| for now in (from..to).step_by(50) {
            let other = feed.arrived(now);
            for i in feed.a().poll(now) { e.input(&i); }
            if other | feed.emptied() { *e = Engine::new(f.rules(), Ageing::default()); }
            e.tick(now); come = Some(state(e, &f, feed, now, 0, State::default()));
        };
        run(&mut feed, &mut e, 0, 60_000);
        assert!(feed.rests() && !feed.live() && feed.start("stable", 0).is_err() && feed.sim().is_none());
        assert!(e.alerts().is_empty() && e.link_up());
        *waiting.borrow_mut() = Some(Wire(said.clone(), true));
        said.borrow_mut().push(FromSource::Hello { protocol: hub_ipc::SOURCE_PROTOCOL, name: "x".into(), version: "1".into(), sensor: Some("A".into()), firmware: None });
        run(&mut feed, &mut e, 60_000, 61_000);
        assert!(feed.live() && !feed.rests());
        said.borrow_mut().push(FromSource::Link { up: false });
        run(&mut feed, &mut e, 61_000, 75_000);
        assert!(!e.alerts().is_empty() && !feed.rests(), "a sensor that is lost is not a sensor that is not there");
        said.borrow_mut().push(FromSource::LetGo);
        run(&mut feed, &mut e, 75_000, 80_000);
        assert!(feed.rests() && e.alerts().is_empty());
        // let go here, while its program came once more before it knew: no alarm of a lost sensor stays
        *waiting.borrow_mut() = Some(Wire(said.clone(), true));
        said.borrow_mut().push(FromSource::Hello { protocol: hub_ipc::SOURCE_PROTOCOL, name: "x".into(), version: "1".into(), sensor: Some("A".into()), firmware: None });
        run(&mut feed, &mut e, 80_000, 81_000);
        assert!(feed.leave() && feed.rests());
        *waiting.borrow_mut() = Some(Wire(said.clone(), true));
        said.borrow_mut().extend([FromSource::Hello { protocol: hub_ipc::SOURCE_PROTOCOL, name: "x".into(), version: "1".into(), sensor: Some("A".into()), firmware: None }, FromSource::LetGo]);
        run(&mut feed, &mut e, 81_000, 90_000);
        assert!(feed.rests() && e.alerts().is_empty());
        *waiting.borrow_mut() = Some(Wire(said.clone(), true));
        said.borrow_mut().push(FromSource::Hello { protocol: hub_ipc::SOURCE_PROTOCOL, name: "x".into(), version: "1".into(), sensor: Some("B".into()), firmware: None });
        run(&mut feed, &mut e, 90_000, 91_000);
        assert!(feed.live(), "the next sensor stays");
        assert!(feed.leave());
        run(&mut feed, &mut e, 91_000, 92_000);
        let s = come.unwrap();
        assert!(s.source == "none" && s.values.iter().all(|v| v.status == "not_measured") && s.sensors.is_empty());
    }
}
