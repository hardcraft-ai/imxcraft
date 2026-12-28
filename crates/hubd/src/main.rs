// SPDX-License-Identifier: Apache-2.0
//! hubd [--source sensors|auto|sim|external] [--volume 0..1] [--log FILE] [--profile FILE]
//! hubd --check FILE – reads a profile, runs its scenarios and tells which alarms each gives and when
//! What is measured, and its limits, come from the profile: `--profile`, else /etc/imxcraft/profile.json, else the greenhouse built in.
//! `sensors`: a hub in use. Until a sensor adapter comes there is nothing to measure or to alarm, and the hub rests.
//! `auto`: the simulator in that place, for trying things without a sensor; then the adapter until the person at the device goes back.
//! Owns values, limits, alarms and sound. Screens and agents only see its state.
mod desk;
mod sound;
mod update;
mod wifi;
use hub::{Feed, external::{External, door}, prio};
use hub_ipc::{Bucket, DIR, FromHub, Peer, State, ToHub};
use hub_core::*;
use hub_sim::Sim;
use profile::Profile;
use std::{collections::VecDeque, io::Write, os::unix::{fs::PermissionsExt, net::UnixListener}, sync::Arc, time::Duration};

const PROFILE: &str = "/etc/imxcraft/profile.json";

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

/// Older than this when it comes, a value is told to the views by itself: the state, once a second there, would miss it.
const LATE_MS: u64 = 300;
/// The loop and the state while there is no sensor; a sensor that comes is seen at once all the same. The screen takes 1.5 s without a state for a fault.
const REST_LOOP: Duration = Duration::from_millis(50);
const REST_STATE_MS: u64 = 500;
/// A file that nobody renews tells nothing: older than a minute is the same as none.
fn fresh_file<T: serde::de::DeserializeOwned>(path: &str, s: u64) -> Option<T> {
    if std::fs::metadata(path).ok()?.modified().ok()?.elapsed().ok()? >= Duration::from_secs(s) { return None; }
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}
fn battery(path: &str) -> Option<hub_ipc::Battery> { fresh_file(path, 60).filter(|b: &hub_ipc::Battery| b.percent <= 100) }

/// For the updater; whole or not at all.
fn answer(d: &hub_ipc::UpdateDo) {
    let part = format!("{}.part", hub_ipc::UPDATE_DO);
    let _ = std::fs::write(&part, serde_json::to_vec(d).expect("plain data")).and_then(|_| std::fs::rename(&part, hub_ipc::UPDATE_DO));
}

fn notice(path: &str) -> Option<String> {
    use std::io::Read;
    let f = std::fs::File::open(path).ok()?;
    if f.metadata().ok()?.modified().ok()?.elapsed().ok()?.as_secs() >= hub_ipc::NOTICE_S { return None; }
    let mut b = vec![]; f.take(400).read_to_end(&mut b).ok()?;
    let t: String = String::from_utf8_lossy(&b).chars().map(|c| if c.is_control() { ' ' } else { c }).take(100).collect();
    Some(t.trim().to_string()).filter(|t| !t.is_empty())
}

/// One value a second and quantity for an hour; `None` where nothing usable was measured.
struct History { rows: VecDeque<Vec<Option<f32>>> }
impl History {
    fn trend(&self, p: Param, seconds: u32) -> (u32, Vec<Bucket>) {
        let n = (seconds as usize).clamp(10, 3_600).min(self.rows.len().max(1));
        let step = n.div_ceil(30);
        let rows: Vec<_> = self.rows.iter().rev().take(n).map(|r| r[p.0 as usize]).collect();
        let b = rows.chunks(step).enumerate().map(|(i, c)| {
            let v: Vec<f32> = c.iter().flatten().copied().collect();
            let f = |g: fn(f32, f32) -> f32| v.iter().copied().reduce(g);
            Bucket { ago_s: (i * step) as u32, n: v.len() as u32, min: f(f32::min), max: f(f32::max), mean: f(|a, b| a + b).map(|s| (s / v.len() as f32 * 10.0).round() / 10.0) }
        }).rev().collect();
        (step as u32, b)
    }
}
fn rules(e: &Engine, f: &Profile) -> Vec<hub_ipc::Rule> {
    e.rules().map(|r| {
        let (param, test, limit) = match r.condition { Condition::Below(p, l) => (Some(p), "below", Some(l)), Condition::Above(p, l) => (Some(p), "above", Some(l)), Condition::Missing(p) => (Some(p), "no usable value", None), Condition::LinkDown => (None, "radio link down", None), Condition::Fault(_) => (None, "screen does not answer", None) };
        hub_ipc::Rule { id: r.id, text: f.alarm(r.id, |_| false), param: param.map(|p| f.quantity(p).name.clone()), test: test.into(), limit, unit: param.map(|p| f.quantity(p).ucum.clone()), delay_s: r.delay_ms as f32 / 1e3, priority: prio(r.priority), technical: r.condition.kind() == Kind::Technical }
    }).collect()
}

/// What somebody who changes a limit wants to know: which alarms come, and when.
fn check(f: &Arc<Profile>) {
    println!("{} quantities, {} rules", f.quantities.len(), f.rules.len());
    for s in &f.simulator.scenarios {
        let all: Vec<_> = hub_sim::alarms(f, &s.id, 300).into_iter().map(|(t, id)| format!("{id} {} at {t:.1} s", f.alarm(id, |_| false).en)).collect();
        println!("{}: {}", s.id, if all.is_empty() { "no alarms".into() } else { all.join(", ") });
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let opt = |n: &str| args.iter().position(|a| a == n).and_then(|i| args.get(i + 1).cloned());
    let read = |file: &str| std::fs::read_to_string(file).map_err(|e| e.to_string()).and_then(|t| Profile::read(&t)).map(Arc::new).unwrap_or_else(|e| { eprintln!("{file}: {e}"); std::process::exit(1) });
    if let Some(file) = opt("--check") { check(&read(&file)); return; }
    // a profile that is there but cannot be used is never replaced by another one: its limits would be somebody else's
    let f = match opt("--profile") { Some(p) => read(&p), None if std::fs::exists(PROFILE).unwrap_or(true) => read(PROFILE), None => Arc::new(Profile::read(profile::GREENHOUSE).expect("built in")) };
    std::fs::create_dir_all(DIR).expect(DIR);
    let (ui_l, ag_l) = (listen("ui.sock", 0o600), listen("agent.sock", 0o660));
    let vi_l = listen("view.sock", 0o600);
    // the agent's own login may use its socket and nothing else here (AI-10)
    let gid = std::fs::read_to_string("/etc/group").ok().and_then(|g| g.lines().find_map(|l| l.strip_prefix("imxagent:x:")?.split(':').next()?.parse().ok()));
    if gid.is_some() { let _ = std::os::unix::fs::chown(format!("{DIR}/agent.sock"), None, gid); }
    let mut log = std::fs::File::options().create(true).append(true).open(opt("--log").unwrap_or("/var/log/imxcraft-alarms.log".into())).ok();
    let mut speaker = sound::Speaker::new(opt("--volume").and_then(|v| v.parse().ok()).unwrap_or(0.25));
    let epoch = mono();
    let mut feed = match opt("--source").as_deref() { None | Some("sim") => Feed::Sim(Sim::new(f.clone(), 1)), Some("external") => Feed::External(External::new(door(listen("source.sock", 0o660)), f.clone())), Some("sensors") => Feed::sensors_only(External::new(door(listen("source.sock", 0o660)), f.clone())), Some("auto") => Feed::Auto { sim: Sim::new(f.clone(), 1), adapter: External::new(door(listen("source.sock", 0o660)), f.clone()), live: false, profile: f.clone() }, Some(o) => panic!("--source {o}") };
    let mut engine = Engine::new(f.rules(), Ageing::default());
    let (mut desk, mut fresh) = (desk::Desk::new(), update::Desk::default());
    let mut history = History { rows: VecDeque::new() };
    let (mut uis, mut agents, mut views): (Vec<Peer>, Vec<Peer>, Vec<Peer>) = (vec![], vec![], vec![]);
    let mut charge = battery(hub_ipc::BATTERY);
    let (mut around, mut board, mut remote) = (Vec::<hub_ipc::Around>::new(), hub_ipc::Board::new(), vec![]);
    let radio = wifi::Watch::start();
    let (mut prev, mut sent, mut ui_seen) = (0, 0, None::<u64>);
    let mut told = None;
    loop {
        std::thread::sleep(if feed.rests() { REST_LOOP } else { Duration::from_millis(20) });
        let now = mono() - epoch;
        let mut changed = false;
        let mut note = |now: u64, what: String| { let wall = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis(); if let Some(f) = &mut log { let _ = writeln!(f, "{wall} {now} {what}"); } };
        while let Ok((s, _)) = ui_l.accept() { uis.extend(Peer::new(s)); changed = true; }
        while let Ok((s, _)) = vi_l.accept() { if views.len() < 4 { views.extend(Peer::new(s)); changed = true; } }
        while let Ok((s, _)) = ag_l.accept() { if agents.len() < 4 { agents.extend(Peer::new(s)); changed = true; } }
        let mut other = feed.arrived(now);
        // what a sensor that has just come brings along is told after the state that names it as the source
        let (hold, mut later) = (other, vec![]);
        for i in feed.a().poll(now) {
            engine.input(&i);
            if let Input::Metric(m) = &i && m.source == Source::Live && now - m.at.min(now) > LATE_MS {
                let status = match m.validity { Validity::Valid => "valid", Validity::Questionable => "questionable", Validity::Invalid => "invalid", Validity::SensorOff => "sensor_off" };
                let p = FromHub::Past { name: f.quantity(m.param).name.clone(), at_ms: m.at, value: Some(m.value).filter(|v| v.is_finite()), status: status.into() };
                if hold { later.push(p); } else { views.iter_mut().for_each(|v| v.send(&p)); }
            }
            if let Input::Wave(w) = i {
                let m = FromHub::Wave { kind: f.traces[w.kind.0 as usize].kind.clone(), start_ms: w.start, period_us: w.period_us, seq: w.seq, samples: w.samples.iter().map(|v| (v.clamp(0.0, 1.0) * 1_000.0) as u16).collect() };
                if hold { later.push(m); } else { uis.iter_mut().chain(&mut views).for_each(|p| p.send(&m)); }
            }
        }
        other |= feed.emptied();
        // A sensor that was paired before hubd was started again takes a moment to come back: nothing is offered before that.
        if now / 200 > prev / 200 {
            let old = fresh.shown();
            let sensors = feed.sensors(now).len().max(feed.live() as usize);
            fresh.look(hub_ipc::update(hub_ipc::UPDATE).filter(|u| u.phase != hub_ipc::UpdatePhase::Available || now > 10_000), sensors, &charge, now);
            changed |= fresh.shown() != old;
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
                ToHub::NextScenario => feed.sim().map(|s| s.next(now)).ok_or("NotASimulator".into()),
                ToHub::UpdateNow => { let r = fresh.go(); note(now, format!("Update by device user: {r:?}")); r.map(|d| answer(&d)) }
                ToHub::UpdateLater => { if let Some(d) = fresh.later(now) { answer(&d); } Ok(()) }
                ToHub::UseSimulator => if feed.leave() { other = true; Ok(()) } else { Err("NoSensorInUse".into()) },
                ToHub::AgentEnabled { on } => { desk.enable(on); note(now, format!("AgentEnabled {on}")); Ok(()) }
                ToHub::DismissText => { desk.clear(); Ok(()) }
                ToHub::Decide { id, accept } => { let how = if accept { "accepted" } else { "rejected" }; let t = desk.decide(id, how); note(now, format!("Proposal {id} {how} by device user {t:?}")); Ok(()) }
                _ => Err("NotForTheScreen".into()),
            };
            changed = true;
            if let Err(why) = r { p.send(&FromHub::Refused { why }); }
        } }
        if other { engine = Engine::new(f.rules(), Ageing::default()); history.rows.clear(); changed = true; note(now, format!("Source is now {:?}, {}", feed.a().source(), feed.a().version())); }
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
                    ToHub::GetRules => { p.send(&FromHub::Rules { rules: rules(&engine, &f) }); Ok(None) }
                    ToHub::GetScenarios => { p.send(&FromHub::Scenarios { scenarios: f.simulator.scenarios.iter().map(|s| hub_ipc::Scenario { id: s.id.clone(), name: s.name.clone(), shows: s.shows.clone() }).collect() }); Ok(None) }
                    ToHub::GetTrend { name, seconds } => match f.find(&name) { Some(q) => { let (step_s, buckets) = history.trend(q, seconds); p.send(&FromHub::Trend { name, step_s, buckets }); Ok(None) } None => Err("NoSuchMeasurement".into()) },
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
            around = fresh_file(hub_ipc::AROUND, 10).unwrap_or_default();
            board = fresh_file(hub_ipc::BOARD, 60).unwrap_or_default();
            remote = { use hub_ipc::RemoteWhat::*; if std::path::Path::new(hub_ipc::REMOTE).exists() { vec![Pair, Release, Camera, Close, Show, Update, Restart, Log] } else { vec![] } };
            if history.rows.len() == 3_600 { history.rows.pop_front(); }
            history.rows.push_back(f.all().map(|p| match engine.shown(p, now) { Shown::Value(v) | Shown::Questionable(v) => Some(v), _ => None }).collect());
        }
        prev = now;
        // a link that breaks or a value that loses its validity is told at once, not with the next regular message
        let faults = Some((engine.link_up(), f.all().map(|p| std::mem::discriminant(&engine.shown(p, now))).collect::<Vec<_>>()));
        if faults != told { told = faults; changed = true; }
        if changed || now - sent >= if feed.rests() { REST_STATE_MS } else { 250 } {
            sent = now;
            let m = FromHub::State(hub::state(&engine, &f, &mut feed, now, epoch, State { hub_version: env!("CARGO_PKG_VERSION").into(), agent: desk.view.clone(), battery: charge.clone(), around: around.clone(), board: board.clone(), remote: remote.clone(), wifi: radio.now(), notice: notice(hub_ipc::NOTICE), update: fresh.shown(), screen: ui_seen.is_some_and(|t| now - t <= 2_000), ..Default::default() }));
            uis.iter_mut().chain(&mut views).for_each(|p| p.send(&m));
            if desk.view.enabled { agents.iter_mut().for_each(|p| p.send(&m)); }
        }
        for m in &later { if matches!(m, FromHub::Wave { .. }) { uis.iter_mut().for_each(|p| p.send(m)); } views.iter_mut().for_each(|p| p.send(m)); }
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
        assert_eq!(super::battery(f), Some(hub_ipc::Battery { percent: 84, charging: false, minutes_left: Some(408), minutes_full: None }));
        std::fs::File::options().write(true).open(f).unwrap().set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(61)).unwrap();
        assert_eq!(super::battery(f), None);
        for bad in ["", r#"{"percent":101,"charging":false}"#, r#"{"percent":-1,"charging":false}"#] { std::fs::write(f, bad).unwrap(); assert_eq!(super::battery(f), None); }
        std::fs::remove_file(f).unwrap();
    }
}
