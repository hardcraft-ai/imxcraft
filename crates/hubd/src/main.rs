// SPDX-License-Identifier: Apache-2.0
//! hubd [--source sim|external|auto] [--volume 0..1] [--log FILE]
//! `auto`: the simulator until a sensor adapter comes, then the adapter until the person at the device goes back.
//! Owns values, limits, alarms and sound. Screens and agents only see its state.
mod desk;
mod external;
mod sound;
mod wifi;
use hub_ipc::{Alert, Bucket, DIR, FromHub, Peer, State, ToHub, Value};
use std::{collections::VecDeque, io::Write, os::unix::{fs::PermissionsExt, net::UnixListener}, time::Duration};
use vitals_core::*;
use vitals_sim::{Scenario, Sim};

fn mono() -> u64 {
    let mut t: libc::timespec = unsafe { std::mem::zeroed() };
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut t) };
    t.tv_sec as u64 * 1_000 + t.tv_nsec as u64 / 1_000_000
}
fn listen(name: &str, mode: u32) -> UnixListener {
    let p = format!("{DIR}/{name}");
    let _ = std::fs::remove_file(&p);
    let l = UnixListener::bind(&p).unwrap_or_else(|e| panic!("{p}: {e}"));
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(mode)).unwrap();
    l.set_nonblocking(true).unwrap();
    l
}
fn prio(p: Priority) -> String { match p { Priority::High => "high", Priority::Medium => "medium", Priority::Low => "low" }.into() }

/// The simulator is known by type: only it has scenarios, so nothing can start one on live data (AI-04).
enum Feed { Sim(Sim), External(external::External), Auto { sim: Sim, adapter: external::External, live: bool } }
impl Feed {
    fn a(&mut self) -> &mut dyn Adapter { match self { Feed::Sim(s) | Feed::Auto { sim: s, live: false, .. } => s, Feed::External(x) | Feed::Auto { adapter: x, live: true, .. } => x } }
    fn scenario(&self) -> Option<String> { if let Feed::Sim(s) | Feed::Auto { sim: s, live: false, .. } = self { Some(s.scenario().id().into()) } else { None } }
    fn sensors(&self, now: u64) -> Vec<hub_ipc::Sensor> { match self { Feed::External(x) | Feed::Auto { adapter: x, live: true, .. } => x.sensors(now), _ => vec![] } }
    /// An adapter that comes takes over. True: the source has changed, and nothing of the old one may stay on the screen (MOD-04).
    fn arrived(&mut self, now: u64) -> bool {
        let Feed::Auto { adapter, live: live @ false, .. } = self else { return false };
        adapter.poll(now); // says hello first; measurements that came with it are measured again in a moment
        *live = adapter.ready();
        *live
    }
    fn simulator(&mut self) -> bool {
        let Feed::Auto { sim, adapter, live: live @ true } = self else { return false };
        adapter.close(); *sim = Sim::new(1); *live = false;
        true
    }
    fn start(&mut self, id: &str, now: u64) -> Result<(), String> {
        let (Feed::Sim(s) | Feed::Auto { sim: s, live: false, .. }) = self else { return Err("NotASimulator".into()) };
        s.start(Scenario::from_id(id).ok_or("NoSuchScenario")?, now); Ok(())
    }
}

/// A file that nobody renews tells nothing: older than a minute is the same as none.
fn battery(path: &str) -> Option<hub_ipc::Battery> {
    let fresh = std::fs::metadata(path).ok()?.modified().ok()?.elapsed().ok()? < Duration::from_secs(60);
    let b: hub_ipc::Battery = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    (fresh && b.percent <= 100).then_some(b)
}

fn notice(path: &str) -> Option<String> {
    use std::io::Read;
    let f = std::fs::File::open(path).ok()?;
    if f.metadata().ok()?.modified().ok()?.elapsed().ok()?.as_secs() >= hub_ipc::NOTICE_S { return None; }
    let mut b = vec![]; f.take(400).read_to_end(&mut b).ok()?;
    let t: String = String::from_utf8_lossy(&b).chars().map(|c| if c.is_control() { ' ' } else { c }).take(100).collect();
    Some(t.trim().to_string()).filter(|t| !t.is_empty())
}

/// One value a second and parameter for an hour; `None` where nothing usable was measured.
struct History { rows: VecDeque<[Option<f32>; Param::ALL.len()]> }
impl History {
    fn trend(&self, p: Param, seconds: u32) -> (u32, Vec<Bucket>) {
        let n = (seconds as usize).clamp(10, 3_600).min(self.rows.len().max(1));
        let step = n.div_ceil(30);
        let k = Param::ALL.iter().position(|q| *q == p).unwrap();
        let rows: Vec<_> = self.rows.iter().rev().take(n).map(|r| r[k]).collect();
        let b = rows.chunks(step).enumerate().map(|(i, c)| {
            let v: Vec<f32> = c.iter().flatten().copied().collect();
            let f = |g: fn(f32, f32) -> f32| v.iter().copied().reduce(g);
            Bucket { ago_s: (i * step) as u32, n: v.len() as u32, min: f(f32::min), max: f(f32::max), mean: f(|a, b| a + b).map(|s| (s / v.len() as f32 * 10.0).round() / 10.0) }
        }).rev().collect();
        (step as u32, b)
    }
}
fn rules(e: &Engine) -> Vec<hub_ipc::Rule> {
    e.rules().map(|r| {
        let (param, test, limit) = match r.condition { Condition::Below(p, l) => (Some(p), "below", Some(l)), Condition::Above(p, l) => (Some(p), "above", Some(l)), Condition::Missing(p) => (Some(p), "no usable value", None), Condition::LinkDown => (None, "radio link down", None), Condition::Fault(_) => (None, "screen does not answer", None) };
        hub_ipc::Rule { id: r.id, param: param.map(|p| p.name().into()), test: test.into(), limit, unit: param.map(|p| p.unit().into()), delay_s: r.delay_ms as f32 / 1e3, priority: prio(r.priority), technical: r.condition.kind() == Kind::Technical }
    }).collect()
}

fn state(e: &Engine, sim: &mut Feed, desk: &desk::Desk, battery: &Option<hub_ipc::Battery>, wifi: &wifi::Watch, now: u64, epoch: u64) -> State {
    let values = Param::ALL.map(|p| {
        let (status, value, age_ms) = match e.shown(p, now) {
            Shown::NotMeasured => ("not_measured", None, None),
            Shown::Value(v) => ("valid", Some(v), None),
            Shown::Questionable(v) => ("questionable", Some(v), None),
            Shown::Stale { value, age_ms } => ("stale", Some(value), Some(age_ms)),
            Shown::Missing(Reason::SensorOff) => ("sensor_off", None, None),
            Shown::Missing(Reason::Invalid) => ("invalid", None, None),
            Shown::Missing(Reason::TooOld) => ("too_old", None, None),
        };
        let limit = |f: fn(Condition) -> Option<(Param, f32)>| e.rules().find_map(|r| f(r.condition).filter(|(q, _)| *q == p).map(|(_, l)| l));
        Value { name: p.name().into(), unit: p.unit().into(), mdc: p.mdc(), status: status.into(), value, age_ms,
            low: limit(|c| if let Condition::Below(p, l) = c { Some((p, l)) } else { None }), high: limit(|c| if let Condition::Above(p, l) = c { Some((p, l)) } else { None }) }
    }).into();
    let alerts = e.alerts().into_iter().map(|a| {
        let (phase, since_ms) = match a.phase { Phase::Active { since } => ("active", since), Phase::Acknowledged { since } => ("acknowledged", since), Phase::Latched { since, .. } => ("latched", since), _ => ("", 0) };
        Alert { id: a.rule.id, priority: prio(a.rule.priority), technical: a.rule.condition.kind() == Kind::Technical, phase: phase.into(), since_ms }
    }).collect();
    State { now_ms: now, mono_ms: now + epoch, source: match sim.a().source() { Source::Sim => "sim", Source::Replay => "replay", Source::Live => "live" }.into(), source_version: sim.a().version(), hub_version: env!("CARGO_PKG_VERSION").into(),
        scenario: sim.scenario(), link: e.link_up(), values, alerts, sound: e.sound().map(prio), lamp: e.lamp().map(|l| prio(l.priority)), lamp_flashing: e.lamp().is_some_and(|l| l.flashing),
        audio_pause_left_s: e.audio_paused_until().map(|t| t.saturating_sub(now).div_ceil(1_000) as u32), agent: desk.view.clone(), battery: battery.clone(), wifi: wifi.now(), sensors: sim.sensors(now), notice: notice(hub_ipc::NOTICE) }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let opt = |n: &str| args.iter().position(|a| a == n).and_then(|i| args.get(i + 1).cloned());
    std::fs::create_dir_all(DIR).expect(DIR);
    let (ui_l, ag_l) = (listen("ui.sock", 0o600), listen("agent.sock", 0o660));
    let vi_l = listen("view.sock", 0o600);
    // the agent's own login may use its socket and nothing else here (AI-10)
    let gid = std::fs::read_to_string("/etc/group").ok().and_then(|g| g.lines().find_map(|l| l.strip_prefix("imxagent:x:")?.split(':').next()?.parse().ok()));
    if gid.is_some() { let _ = std::os::unix::fs::chown(format!("{DIR}/agent.sock"), None, gid); }
    let mut log = std::fs::File::options().create(true).append(true).open(opt("--log").unwrap_or("/var/log/imxcraft-alarms.log".into())).ok();
    let mut speaker = sound::Speaker::new(opt("--volume").and_then(|v| v.parse().ok()).unwrap_or(0.25));
    let epoch = mono();
    let mut feed = match opt("--source").as_deref() { None | Some("sim") => Feed::Sim(Sim::new(1)), Some("external") => Feed::External(external::External::new(listen("source.sock", 0o660))), Some("auto") => Feed::Auto { sim: Sim::new(1), adapter: external::External::new(listen("source.sock", 0o660)), live: false }, Some(o) => panic!("--source {o}") };
    let mut engine = Engine::new(demo_rules(), Ageing::default());
    let mut desk = desk::Desk::new();
    let mut history = History { rows: VecDeque::new() };
    let (mut uis, mut agents, mut views): (Vec<Peer>, Vec<Peer>, Vec<Peer>) = (vec![], vec![], vec![]);
    let mut charge = battery(hub_ipc::BATTERY);
    let radio = wifi::Watch::start();
    let (mut prev, mut sent, mut ui_seen) = (0, 0, None::<u64>);
    let mut told = None;
    loop {
        std::thread::sleep(Duration::from_millis(20));
        let now = mono() - epoch;
        let mut changed = false;
        let mut note = |now: u64, what: String| { let wall = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis(); if let Some(f) = &mut log { let _ = writeln!(f, "{wall} {now} {what}"); } };
        while let Ok((s, _)) = ui_l.accept() { uis.extend(Peer::new(s)); changed = true; }
        while let Ok((s, _)) = vi_l.accept() { if views.len() < 4 { views.extend(Peer::new(s)); changed = true; } }
        while let Ok((s, _)) = ag_l.accept() { if agents.len() < 4 { agents.extend(Peer::new(s)); changed = true; } }
        let mut other = feed.arrived(now);
        for i in feed.a().poll(now) {
            engine.input(&i);
            if let Input::Wave(w) = i {
                let m = FromHub::Wave { kind: match w.kind { WaveKind::Ecg => "ecg", WaveKind::Ppg => "ppg", WaveKind::Resp => "resp", WaveKind::Light => "light" }.into(), start_ms: w.start, period_us: w.period_us, seq: w.seq, samples: w.samples.iter().map(|v| (v.clamp(0.0, 1.0) * 1_000.0) as u16).collect() };
                uis.iter_mut().chain(&mut views).for_each(|p| p.send(&m));
            }
        }
        // the person at the device
        let mut shot_done = false;
        for p in &mut uis { for m in p.receive::<ToHub>() {
            let who = Actor::DeviceUser;
            let r = match m {
                ToHub::Alive => { ui_seen = Some(now); continue }
                ToHub::ShotDone => { shot_done = true; continue }
                ToHub::Acknowledge { id } => engine.acknowledge(id, who, now).map_err(|e| format!("{e:?}")),
                ToHub::PauseAudio => engine.pause_audio(who, now).map_err(|e| format!("{e:?}")),
                ToHub::ResumeAudio => { engine.resume_audio(now); Ok(()) }
                ToHub::Scenario { id } => feed.start(&id, now),
                ToHub::UseSimulator => if feed.simulator() { other = true; Ok(()) } else { Err("NoSensorInUse".into()) },
                ToHub::AgentEnabled { on } => { desk.enable(on); note(now, format!("AgentEnabled {on}")); Ok(()) }
                ToHub::DismissText => { desk.clear(); Ok(()) }
                ToHub::Decide { id, accept } => { let how = if accept { "accepted" } else { "rejected" }; let t = desk.decide(id, how); note(now, format!("Proposal {id} {how} by device user {t:?}")); Ok(()) }
                _ => Err("NotForTheScreen".into()),
            };
            changed = true;
            if let Err(why) = r { p.send(&FromHub::Refused { why }); }
        } }
        if other { engine = Engine::new(demo_rules(), Ageing::default()); history.rows.clear(); changed = true; note(now, format!("Source is now {:?}, {}", feed.a().source(), feed.a().version())); }
        // agents: everything that is not listed here is refused (AI-05)
        let mut shot = false;
        for p in &mut agents {
            if shot_done { p.send(&FromHub::ShotReady); }
            let ms = p.receive::<ToHub>();
            if ms.len() > 40 { note(now, "Agent dropped: too many requests".into()); p.open = false; continue; }
            for m in ms {
                changed = true;
                let what = format!("{m:?}");
                let r = match m {
                    _ if !desk.view.enabled => Err("AgentSwitchedOff".into()),
                    ToHub::Hello { client, .. } => { desk.view.client = Some(client.chars().filter(|c| !c.is_control()).take(24).collect()); Ok(None) }
                    ToHub::Tool { .. } => Ok(None),
                    ToHub::Say { model, text } => desk.say(&model, &text, now).map(|_| None),
                    ToHub::ClearText => { desk.clear(); Ok(None) }
                    ToHub::Highlight { control } => desk.highlight(&control, now).map(|_| None),
                    ToHub::Propose { text } => desk.propose(&text, now).map(Some),
                    ToHub::Scenario { id } => feed.start(&id, now).map(|_| None),
                    ToHub::GetRules => { p.send(&FromHub::Rules { rules: rules(&engine) }); Ok(None) }
                    ToHub::GetTrend { name, seconds } => match Param::from_name(&name) { Some(q) => { let (step_s, buckets) = history.trend(q, seconds); p.send(&FromHub::Trend { name, step_s, buckets }); Ok(None) } None => Err("NoSuchMeasurement".into()) },
                    ToHub::Shot => { shot = true; Ok(None) }
                    ToHub::Acknowledge { id } => engine.acknowledge(id, Actor::Agent, now).map(|_| None).map_err(|e| format!("{e:?}")),
                    ToHub::PauseAudio => engine.pause_audio(Actor::Agent, now).map(|_| None).map_err(|e| format!("{e:?}")),
                    _ => Err("NotAtDevice".into()),
                };
                note(now, format!("Agent {what} -> {}", match &r { Ok(_) => "done", Err(w) => w }));
                p.send(&match r { Ok(id) => FromHub::Done { id }, Err(why) => FromHub::Refused { why } });
            }
        }
        if shot { uis.iter_mut().for_each(|p| p.send(&FromHub::TakeShot)); }
        desk.tick(now);
        if agents.is_empty() && desk.view.client.is_some() { desk.view.client = None; changed = true; }
        // a screen that was there and went silent is an alarm of its own (HAL-11)
        engine.set_fault(FAULT_UI, ui_seen.is_some_and(|t| now - t > 2_000));
        engine.tick(now);
        for (t, e) in engine.take_log() { changed = true; note(t, format!("{e:?}")); }
        speaker.set(engine.sound(), now);
        if engine.reminder_due(prev, now) { speaker.remind(); }
        if now / 1_000 > prev / 1_000 {
            charge = battery(hub_ipc::BATTERY);
            if history.rows.len() == 3_600 { history.rows.pop_front(); }
            history.rows.push_back(Param::ALL.map(|p| match engine.shown(p, now) { Shown::Value(v) | Shown::Questionable(v) => Some(v), _ => None }));
        }
        prev = now;
        // a link that breaks or a value that loses its validity is told at once, not with the next regular message
        let faults = Some((engine.link_up(), Param::ALL.map(|p| std::mem::discriminant(&engine.shown(p, now)))));
        if faults != told { told = faults; changed = true; }
        if changed || now - sent >= 250 {
            sent = now;
            let m = FromHub::State(state(&engine, &mut feed, &desk, &charge, &radio, now, epoch));
            uis.iter_mut().chain(&mut views).for_each(|p| p.send(&m));
            if desk.view.enabled { agents.iter_mut().for_each(|p| p.send(&m)); }
        }
        views.retain(|p| p.open); uis.retain(|p| p.open); agents.retain(|p| p.open);
    }
}

#[cfg(test)]
mod tests {
    #[test] fn notice_is_short_clean_and_passes_away() {
        let p = std::env::temp_dir().join(format!("notice-{}.txt", std::process::id())); let f = p.to_str().unwrap();
        assert_eq!(super::notice(f), None);
        std::fs::write(f, " NFC\n04a1\u{7} ").unwrap(); assert_eq!(super::notice(f).unwrap(), "NFC 04a1");
        std::fs::write(f, "ä".repeat(500)).unwrap(); assert_eq!(super::notice(f).unwrap().chars().count(), 100);
        std::fs::File::options().write(true).open(f).unwrap().set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(5)).unwrap();
        assert_eq!(super::notice(f), None); std::fs::remove_file(f).unwrap();
    }
    #[test] fn battery_needs_a_fresh_and_sound_file() {
        let p = std::env::temp_dir().join(format!("battery-{}.json", std::process::id())); let f = p.to_str().unwrap();
        assert_eq!(super::battery(f), None);
        std::fs::write(f, r#"{"percent":84,"charging":false,"minutes_left":408}"#).unwrap();
        assert_eq!(super::battery(f), Some(hub_ipc::Battery { percent: 84, charging: false, minutes_left: Some(408) }));
        std::fs::File::options().write(true).open(f).unwrap().set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(61)).unwrap();
        assert_eq!(super::battery(f), None);
        for bad in ["", r#"{"percent":101,"charging":false}"#, r#"{"percent":-1,"charging":false}"#] { std::fs::write(f, bad).unwrap(); assert_eq!(super::battery(f), None); }
        std::fs::remove_file(f).unwrap();
    }
}
