//! monitor-ui [--lang fi|en] [--fb /dev/fb0]
use hub_ipc::{FromHub, Peer, State, ToHub};
use panel::{Screen, Sweep, TouchPanel, Xrgb, local_time, monotonic_ms};
use slint::ComponentHandle;
use std::{cell::RefCell, collections::VecDeque, rc::Rc};
slint::include_modules!();

const SCENARIOS: [&str; 6] = ["stable", "desaturation", "tachycardia", "sensor-off", "radio-loss", "noisy"];
/// Traces are drawn this much late, so that packets become an even movement.
const DELAY_MS: u64 = 150;

fn reading(s: &State, name: &str, fi: bool) -> Reading {
    let Some(v) = s.values.iter().find(|v| v.name == name) else { return Reading { value: "---".into(), ..Default::default() } };
    let limit = |l: Option<f32>| l.map_or("–".into(), |l| format!("{l:.0}"));
    let value = match (v.status.as_str(), v.value) { ("not_measured", _) => "---".into(), (_, Some(x)) => format!("{x:.0}"), _ => "-?-".into() };
    let age = match (v.status.as_str(), v.age_ms) { ("stale", Some(a)) => format!("{} s", a / 1_000), ("sensor_off", _) => if fi { "irti" } else { "off" }.into(), _ => String::new() };
    Reading { value: value.into(), status: v.status.as_str().into(), age: age.into(), limits: if v.high.is_none() { format!("{}–", limit(v.low)) } else { format!("{}–{}", limit(v.low), limit(v.high)) }.into() }
}
fn scenario_name(id: &str, fi: bool) -> &str {
    if !fi { return id; }
    match id { "stable" => "vakaa", "desaturation" => "happi laskee", "tachycardia" => "syke nousee", "sensor-off" => "anturi irti", "radio-loss" => "radiokatko", "noisy" => "häiriöitä", o => o }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let opt = |n: &str| args.iter().position(|a| a == n).and_then(|i| args.get(i + 1).cloned());
    let fi = opt("--lang").as_deref() != Some("en");
    let mut screen = Screen::open(&opt("--fb").unwrap_or("/dev/fb0".into())).expect("display");
    let mut touch = TouchPanel::find();
    let ui = Monitor::new().unwrap();
    ui.global::<Tr>().set_fi(fi);
    ui.show().unwrap();
    // what the person asked for, sent once per frame; the hub decides (AI-05)
    let asked = Rc::new(RefCell::new(Vec::<ToHub>::new()));
    let (a, w) = (asked.clone(), ui.as_weak());
    ui.on_acknowledge(move || a.borrow_mut().push(ToHub::Acknowledge { id: w.unwrap().get_alarm_id() as u16 }));
    let (a, w) = (asked.clone(), ui.as_weak());
    ui.on_audio(move || a.borrow_mut().push(if w.unwrap().get_pause_left() > 0 { ToHub::ResumeAudio } else { ToHub::PauseAudio }));
    let next = Rc::new(RefCell::new(0));
    let (a, n) = (asked.clone(), next.clone());
    ui.on_next_scenario(move || a.borrow_mut().push(ToHub::Scenario { id: SCENARIOS[(*n.borrow() + 1) % SCENARIOS.len()].into() }));

    let mut trace = Sweep::new(0, 520, 480, 127, Xrgb(0x6fe08a), Xrgb(0x1f1812), 124.0);
    let mut queue: VecDeque<(u64, f32)> = VecDeque::new();
    let (mut hub, mut tried, mut alive): (Option<Peer>, u64, u64) = (None, 0, 0);
    let (mut last, mut heard, mut pen_us): (State, u64, u64) = (State::default(), 0, 0);
    loop {
        screen.wait_vsync();
        let mono = monotonic_ms();
        if let Some(t) = &mut touch { for e in t.poll() { screen.dispatch(e); } }
        if hub.is_none() && mono - tried > 500 { tried = mono; hub = Peer::connect("ui.sock").ok(); queue.clear(); }
        if let Some(h) = &mut hub {
            for m in asked.borrow_mut().drain(..) { h.send(&m); }
            if mono - alive > 500 { alive = mono; h.send(&ToHub::Alive); }
            for m in h.receive::<FromHub>() { match m {
                FromHub::State(s) => { heard = mono; last = s; }
                FromHub::Wave { kind, start_ms, period_us, samples, .. } if kind == "ecg" => queue.extend(samples.iter().enumerate().map(|(i, v)| (start_ms * 1_000 + i as u64 * period_us as u64, *v as f32 / 1_000.0))),
                _ => {}
            } }
            if !h.open { hub = None; }
        }
        asked.borrow_mut().clear();
        let ok = heard != 0 && mono - heard < 1_500;
        if !ok { last.values.clear(); last.alerts.clear(); }
        *next.borrow_mut() = SCENARIOS.iter().position(|s| Some(*s) == last.scenario.as_deref()).unwrap_or(0);

        ui.set_hub_ok(ok || (heard == 0 && mono - tried < 400));
        ui.set_hr(reading(&last, "HR", fi)); ui.set_spo2(reading(&last, "SpO2", fi)); ui.set_resp(reading(&last, "RESP", fi));
        ui.set_scenario(scenario_name(last.scenario.as_deref().unwrap_or(""), fi).into());
        if !last.source.is_empty() { ui.set_source(last.source.as_str().into()); }
        let (hour, minute) = local_time();
        ui.set_clock(format!("{hour:02}{}{minute:02}", if fi { '.' } else { ':' }).into());
        ui.set_beat(last.now_ms / 500 % 2 == 0);
        // messages of the same priority and phase take turns every two seconds (ALM-25)
        let top = last.alerts.first().map(|a| (a.priority.clone(), a.phase == "active"));
        let same: Vec<_> = last.alerts.iter().filter(|a| Some((a.priority.clone(), a.phase == "active")) == top).collect();
        match same.get((mono / 2_000) as usize % same.len().max(1)) {
            Some(a) => {
                ui.set_priority(a.priority.as_str().into()); ui.set_phase(a.phase.as_str().into()); ui.set_alarm_id(a.id as i32); ui.set_more(last.alerts.len() as i32 - 1);
                // 2 Hz for high, 0.5 Hz for medium, steady for low (ALM-24)
                ui.set_blink_on(match a.priority.as_str() { "high" => mono % 500 < 250, "medium" => mono % 2_000 < 1_000, _ => true });
            }
            None => { ui.set_alarm_id(0); ui.set_phase("".into()); }
        }
        ui.set_pause_left(last.audio_pause_left_s.unwrap_or(0) as i32);
        screen.draw_ui();
        screen.renew();

        if ok {
            let until = (last.now_ms + mono.saturating_sub(last.mono_ms)).saturating_sub(DELAY_MS) * 1_000;
            while queue.front().is_some_and(|s| s.0 <= until) { let (t, v) = queue.pop_front().unwrap(); if t > pen_us + 20_000 && pen_us != 0 { trace.push(t, None, &mut screen); } trace.push(t, Some(v), &mut screen); pen_us = t; }
            if until > pen_us + 20_000 { trace.push(until, None, &mut screen); }
        }
    }
}
