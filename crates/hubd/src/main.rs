//! hubd [--volume 0..1] [--log FILE] – owns values, limits, alarms and sound. Screens and agents only see its state.
mod sound;
use hub_ipc::{Alert, DIR, FromHub, Peer, State, ToHub, Value};
use std::{io::Write, os::unix::{fs::PermissionsExt, net::UnixListener}, time::Duration};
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

fn state(e: &Engine, sim: &Sim, now: u64, epoch: u64) -> State {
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
    State { now_ms: now, mono_ms: now + epoch, source: match sim.source() { Source::Sim => "sim", Source::Replay => "replay", Source::Live => "live" }.into(), source_version: sim.version(), hub_version: env!("CARGO_PKG_VERSION").into(),
        scenario: Some(sim.scenario().id().into()), link: e.link_up(), values, alerts, sound: e.sound().map(prio), lamp: e.lamp().map(|l| prio(l.priority)), lamp_flashing: e.lamp().is_some_and(|l| l.flashing),
        audio_pause_left_s: e.audio_paused_until().map(|t| t.saturating_sub(now).div_ceil(1_000) as u32) }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let opt = |n: &str| args.iter().position(|a| a == n).and_then(|i| args.get(i + 1).cloned());
    std::fs::create_dir_all(DIR).expect(DIR);
    let (ui_l, ag_l) = (listen("ui.sock", 0o600), listen("agent.sock", 0o660));
    let mut log = std::fs::File::options().create(true).append(true).open(opt("--log").unwrap_or("/var/log/imxcraft-alarms.log".into())).ok();
    let mut speaker = sound::Speaker::new(opt("--volume").and_then(|v| v.parse().ok()).unwrap_or(0.25));
    let epoch = mono();
    let (mut sim, mut engine) = (Sim::new(1), Engine::new(demo_rules(), Ageing::default()));
    let (mut uis, mut agents): (Vec<Peer>, Vec<Peer>) = (vec![], vec![]);
    let (mut prev, mut sent, mut ui_seen) = (0, 0, None::<u64>);
    loop {
        std::thread::sleep(Duration::from_millis(20));
        let now = mono() - epoch;
        let mut changed = false;
        while let Ok((s, _)) = ui_l.accept() { uis.extend(Peer::new(s)); changed = true; }
        while let Ok((s, _)) = ag_l.accept() { if agents.len() < 4 { agents.extend(Peer::new(s)); changed = true; } }
        for i in sim.poll(now) {
            engine.input(&i);
            if let Input::Wave(w) = i {
                let m = FromHub::Wave { kind: match w.kind { WaveKind::Ecg => "ecg", WaveKind::Ppg => "ppg", WaveKind::Resp => "resp" }.into(), start_ms: w.start, period_us: w.period_us, seq: w.seq, samples: w.samples.iter().map(|v| (v.clamp(0.0, 1.0) * 1_000.0) as u16).collect() };
                uis.iter_mut().for_each(|p| p.send(&m));
            }
        }
        let ask = |peers: &mut Vec<Peer>, who: Actor, engine: &mut Engine, sim: &mut Sim, seen: &mut Option<u64>| {
            let mut any = false;
            for p in peers.iter_mut() { for m in p.receive::<ToHub>() {
                let r = match m {
                    ToHub::Alive => { if who == Actor::DeviceUser { *seen = Some(now); } continue }
                    ToHub::Acknowledge { id } => engine.acknowledge(id, who, now).map_err(|e| format!("{e:?}")),
                    ToHub::PauseAudio => engine.pause_audio(who, now).map_err(|e| format!("{e:?}")),
                    ToHub::ResumeAudio if who == Actor::DeviceUser => { engine.resume_audio(now); Ok(()) }
                    ToHub::ResumeAudio => Err("NotAtDevice".into()),
                    ToHub::Scenario { id } if sim.source() == Source::Sim => Scenario::from_id(&id).map(|s| sim.start(s, now)).ok_or("NoSuchScenario".into()),
                    ToHub::Scenario { .. } => Err("NotASimulator".into()),
                };
                any = true;
                if let Err(why) = r { p.send(&FromHub::Refused { why }); }
            } }
            any
        };
        changed |= ask(&mut uis, Actor::DeviceUser, &mut engine, &mut sim, &mut ui_seen);
        changed |= ask(&mut agents, Actor::Agent, &mut engine, &mut sim, &mut ui_seen);
        // a screen that was there and went silent is an alarm of its own (HAL-11)
        engine.set_fault(FAULT_UI, ui_seen.is_some_and(|t| now - t > 2_000));
        engine.tick(now);
        for (t, e) in engine.take_log() { changed = true; let wall = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis(); if let Some(f) = &mut log { let _ = writeln!(f, "{wall} {t} {e:?}"); } }
        speaker.set(engine.sound(), now);
        if engine.reminder_due(prev, now) { speaker.remind(); }
        prev = now;
        if changed || now - sent >= 250 {
            sent = now;
            let m = FromHub::State(state(&engine, &sim, now, epoch));
            uis.iter_mut().chain(agents.iter_mut()).for_each(|p| p.send(&m));
        }
        uis.retain(|p| p.open); agents.retain(|p| p.open);
    }
}
