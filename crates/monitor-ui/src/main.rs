// SPDX-License-Identifier: Apache-2.0
//! monitor-ui [--lang fi|en] [--fb /dev/fb0] [--dim-after 60] [--off-after 300] – seconds without a touch, 0 = never
//! monitor-ui --render STATE.json OUT.ppm [--lang fi|en] – one picture without a display or a hub
use hub_ipc::{FromHub, PairPhase, PairRequest, PairState, Peer, State, ToHub};
mod light;
use light::{Light, Rest};
use panel::{Backlight, Screen, Sweep, TouchPanel, Xrgb, local_time, monotonic_ms};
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
/// Light as a large number: `(value, unit)`, at most three digits.
fn light_text(lux: f32, fi: bool) -> (String, &'static str) {
    let (v, unit) = if lux < 999.5 { (lux, "lx") } else { (lux / 1_000.0, "klx") };
    let t = if v < 9.95 { format!("{v:.1}") } else { format!("{v:.0}") };
    (if fi { t.replace('.', ",") } else { t }, unit)
}
/// Puts the pairing view on the screen; the camera's picture comes as a file.
fn show_pairing(ui: &Monitor, p: &PairState, shown: &mut u32) {
    ui.set_pairing(p.open);
    ui.set_pair_phase(match p.phase { PairPhase::Closed => "", PairPhase::Looking => "looking", PairPhase::OtherCode => "other_code", PairPhase::Connecting => "connecting", PairPhase::Paired => "paired", PairPhase::Refused => "refused", PairPhase::NotFound => "not_found", PairPhase::NoCamera => "no_camera" }.into());
    if !p.open { if ui.get_pair_seen() { ui.set_pair_seen(false); ui.set_pair_picture(Default::default()); } return; }
    if p.frame == *shown { return; }
    *shown = p.frame;
    let (w, h) = (hub_ipc::PREVIEW_W, hub_ipc::PREVIEW_H);
    if let Ok(b) = std::fs::read(hub_ipc::PREVIEW) && b.len() == w * h * 3 {
        ui.set_pair_picture(slint::Image::from_rgb8(slint::SharedPixelBuffer::clone_from_slice(&b, w as u32, h as u32)));
        ui.set_pair_seen(true);
    }
}
fn scenario_name(id: &str, fi: bool) -> &str {
    if !fi { return id; }
    match id { "stable" => "vakaa", "desaturation" => "happi laskee", "tachycardia" => "syke nousee", "sensor-off" => "anturi irti", "radio-loss" => "radiokatko", "noisy" => "häiriöitä", o => o }
}

fn battery_text(b: &hub_ipc::Battery, fi: bool) -> String {
    let left = match b.minutes_left { _ if b.charging => if fi { "lataa" } else { "charging" }.into(), None => String::new(), Some(m) if m < 120 => format!("~{} min", m / 5 * 5), Some(m) => format!("~{} h", m / 60) };
    format!("{} % {left}", b.percent)
}

/// Bars 0..4; the number beside them is the measurement.
fn wifi_view(w: &hub_ipc::Wifi, fi: bool) -> (i32, String) {
    match w { hub_ipc::Wifi { connected: false, .. } => (0, if fi { "ei Wi-Fiä" } else { "no Wi-Fi" }.into()), hub_ipc::Wifi { dbm: Some(d), .. } => ([-85, -75, -67, -55].iter().filter(|l| d >= *l).count() as i32, format!("{}{} dBm", if *d < 0 { "–" } else { "" }, d.abs())), _ => (0, "Wi-Fi ?".into()) }
}

fn render(s: &State, fi: bool) -> Screen {
    let mut screen = Screen::memory(480, 800);
    let ui = Monitor::new().unwrap();
    ui.global::<Tr>().set_fi(fi);
    ui.show().unwrap();
    show(&ui, s, 0, fi);
    screen.draw_ui();
    screen
}

/// Puts one state of the hub on the screen. Nothing here decides about alarms.
fn show(ui: &Monitor, last: &State, mono: u64, fi: bool) {
    let is = |n: &str| last.values.iter().any(|v| v.name == n && v.status != "not_measured");
    let light = is("LUX") && !is("HR");
    ui.set_light(light);
    if light {
        let v = last.values.iter().find(|v| v.name == "LUX").and_then(|v| v.value);
        let (t, unit) = light_text(v.unwrap_or(0.0), fi);
        let r = reading(last, "LUX", fi);
        ui.set_light_unit(unit.into());
        ui.set_hr(Reading { value: if v.is_some() { t.into() } else { r.value }, limits: "".into(), ..r });
    } else { ui.set_hr(reading(last, "HR", fi)); }
    ui.set_spo2(reading(last, "SpO2", fi)); ui.set_resp(reading(last, "RESP", fi));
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
    ui.set_battery(last.battery.as_ref().map_or(-1, |b| b.percent as i32)); ui.set_battery_text(last.battery.as_ref().map(|b| battery_text(b, fi)).unwrap_or_default().into());
    let (bars, text) = last.wifi.as_ref().map_or((-1, String::new()), |w| wifi_view(w, fi)); ui.set_wifi_bars(bars); ui.set_wifi_text(text.into());
    ui.set_notice(last.notice.as_deref().unwrap_or("").into());
    ui.set_pause_left(last.audio_pause_left_s.unwrap_or(0) as i32);
    ui.set_ai_on(last.agent.enabled); ui.set_ai_here(last.agent.client.is_some());
    ui.set_ai_text(last.agent.text.as_deref().map(|t| format!("{t} ({})", last.agent.model.as_deref().unwrap_or("?"))).unwrap_or_default().into());
    ui.set_highlight(last.agent.highlight.as_deref().unwrap_or("").into());
    ui.set_proposal(last.agent.proposal.as_ref().map_or("", |p| p.text.as_str()).into());
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let opt = |n: &str| args.iter().position(|a| a == n).and_then(|i| args.get(i + 1).cloned());
    let fi = opt("--lang").as_deref() != Some("en");
    if let Some(i) = args.iter().position(|a| a == "--render") {
        let s: State = serde_json::from_slice(&std::fs::read(&args[i + 1]).expect("state file")).expect("state");
        render(&s, fi).save_ppm(&args[i + 2]).expect("picture");
        return;
    }
    let fb = opt("--fb").unwrap_or("/dev/fb0".into());
    // the display driver may load after us: wait for it, but let any other fault, or a display that never comes, be seen
    let started = std::time::Instant::now();
    let mut screen = loop {
        match Screen::open(&fb) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && started.elapsed().as_secs() < 60 => std::thread::sleep(std::time::Duration::from_millis(100)),
            r => break r.expect("display"),
        }
    };
    let mut touch = TouchPanel::find();
    let seconds = |n: &str, d: u64| opt(n).map_or(d, |v| v.parse().expect("seconds"));
    let (mut rest, mut lamp) = (Rest::new(seconds("--dim-after", 60), seconds("--off-after", 300), monotonic_ms()), Backlight::find());
    let mut lit = Light::Full;
    screen.power(true);
    if let Some(l) = &lamp { l.full(); }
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

    let a = asked.clone(); ui.on_ai_switch(move |on| a.borrow_mut().push(ToHub::AgentEnabled { on }));
    let a = asked.clone(); ui.on_dismiss(move || a.borrow_mut().push(ToHub::DismissText));
    let waiting = Rc::new(RefCell::new(0));
    let (a, n) = (asked.clone(), waiting.clone()); ui.on_decide(move |accept| a.borrow_mut().push(ToHub::Decide { id: *n.borrow(), accept }));

    let pairs = Rc::new(RefCell::new(Vec::<PairRequest>::new()));
    let a = pairs.clone(); ui.on_pair(move |on| a.borrow_mut().push(if on { PairRequest::Open } else { PairRequest::Close }));
    let (a, h) = (pairs.clone(), asked.clone()); ui.on_unpair(move || { a.borrow_mut().extend([PairRequest::Forget, PairRequest::Close]); h.borrow_mut().push(ToHub::UseSimulator); });
    let (mut door, mut pair, mut picture): (Option<Peer>, PairState, u32) = (None, PairState::default(), 0);
    let (mut showing, mut came) = (String::new(), 0);

    let mut trace = Sweep::new(0, 520, 480, 127, Xrgb(0x6fe08a), Xrgb(0x1f1812), 124.0);
    let mut queue: VecDeque<(u64, f32)> = VecDeque::new();
    let (mut hub, mut tried, mut alive): (Option<Peer>, u64, u64) = (None, 0, 0);
    let (mut last, mut heard, mut pen_us): (State, u64, u64) = (State { agent: hub_ipc::AgentView { enabled: true, ..Default::default() }, ..Default::default() }, 0, 0);
    let (mut shot, mut covered, mut looked) = (false, false, 0);
    let mut knocked = 0;
    loop {
        // in the dark nothing is drawn; alarms and touches are still looked at 20 times a second
        if lit == Light::Off { std::thread::sleep(std::time::Duration::from_millis(50)); } else { screen.wait_vsync(); }
        let mono = monotonic_ms();
        // the touch driver may load after us
        if (touch.is_none() || lamp.is_none()) && mono - looked > 500 { looked = mono; if touch.is_none() { touch = TouchPanel::find(); } if lamp.is_none() { lamp = Backlight::find(); } }
        if let Some(t) = &mut touch { for e in t.poll() { if rest.touch(e, mono) { screen.dispatch(e); } } }
        if hub.is_none() && mono - tried > 500 { tried = mono; hub = Peer::connect("ui.sock").ok(); queue.clear(); }
        if door.is_none() && mono - knocked > 1_000 { knocked = mono; door = Peer::connect(hub_ipc::PAIR).ok(); }
        if let Some(d) = &mut door {
            for m in pairs.borrow_mut().drain(..) { d.send(&m); }
            for s in d.receive::<PairState>() { pair = s; }
            if pair.open { rest.wake(mono); }
            if !d.open { door = None; pair = PairState::default(); }
        }
        pairs.borrow_mut().clear();
        if let Some(h) = &mut hub {
            for m in asked.borrow_mut().drain(..) { h.send(&m); }
            if mono - alive > 500 { alive = mono; h.send(&ToHub::Alive); }
            for m in h.receive::<FromHub>() { match m {
                FromHub::State(s) => { heard = mono; last = s; }
                FromHub::Wave { kind, start_ms, period_us, samples, .. } => {
                    // one trace on the screen: the best kind that keeps coming
                    let rank = |k: &str| ["ecg", "ppg", "light"].iter().position(|n| *n == k);
                    let Some(r) = rank(&kind) else { continue };
                    if kind != showing { if mono - came < 2_000 && rank(&showing).is_some_and(|s| s < r) { continue; } queue.clear(); trace.restart(); ui.set_trace(kind.as_str().into()); showing = kind; }
                    came = mono;
                    queue.extend(samples.iter().enumerate().map(|(i, v)| (start_ms * 1_000 + i as u64 * period_us as u64, *v as f32 / 1_000.0)));
                }
                FromHub::TakeShot => shot = true,
                _ => {}
            } }
            if !h.open { hub = None; }
        }
        asked.borrow_mut().clear();
        let ok = heard != 0 && mono - heard < 1_500;
        if !ok { last.values.clear(); last.alerts.clear(); last.battery = None; last.wifi = None; last.notice = None; last.agent.text = None; last.agent.proposal = None; }
        *waiting.borrow_mut() = last.agent.proposal.as_ref().map_or(0, |p| p.id);
        *next.borrow_mut() = SCENARIOS.iter().position(|s| Some(*s) == last.scenario.as_deref()).unwrap_or(0);

        ui.set_hub_ok(ok || (heard == 0 && mono - tried < 400));
        show(&ui, &last, mono, fi);
        show_pairing(&ui, &pair, &mut picture);
        // without a lamp to put out, the picture goes on
        let want = if lamp.is_some() { rest.light(&last, ok, mono) } else { Light::Full };
        if want == Light::Off && !shot { if want != lit { lit = want; if let Some(l) = &lamp { l.off(); } screen.power(false); trace.wipe(&mut screen); } queue.clear(); pen_us = 0; continue; }
        screen.draw_ui();
        screen.renew();
        // the new picture first, then the light
        if want != lit { if lit == Light::Off { screen.renew_all(); screen.power(true); } lit = want; if let Some(l) = &lamp { match want { Light::Full => l.full(), Light::Dim => l.dim(), Light::Off => l.off() } } }

        // the agent's panel lies over the trace; the trace goes on behind it and returns with an empty sheet
        let cover = last.agent.text.is_some() || last.agent.proposal.is_some() || last.notice.is_some() || pair.open;
        if cover != covered { covered = cover; trace.restart(); }
        if ok {
            let until = (last.now_ms + mono.saturating_sub(last.mono_ms)).saturating_sub(DELAY_MS) * 1_000;
            while queue.front().is_some_and(|s| s.0 <= until) { let (t, v) = queue.pop_front().unwrap(); if cover { pen_us = t; continue; } if t > pen_us + 20_000 && pen_us != 0 { trace.push(t, None, &mut screen); } trace.push(t, Some(v), &mut screen); pen_us = t; }
            if !cover && until > pen_us + 20_000 { trace.push(until, None, &mut screen); }
        }
        if std::mem::take(&mut shot) && screen.save_ppm(hub_ipc::SHOT).is_ok() && let Some(h) = &mut hub { h.send(&ToHub::ShotDone); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hub_ipc::{AgentView, Alert, Proposal, Value};
    fn value(name: &str, v: Option<f32>, status: &str) -> Value { Value { name: name.into(), unit: "/min".into(), mdc: None, status: status.into(), value: v, age_ms: None, low: Some(30.0), high: Some(150.0) } }
    fn state(alert: Option<(&str, &str)>, agent: AgentView) -> State {
        State { source: "sim".into(), scenario: Some("stable".into()), link: true, values: vec![value("HR", Some(188.0), "valid"), value("SpO2", None, "sensor_off"), value("RESP", Some(16.0), "questionable")],
            alerts: alert.map(|(p, f)| Alert { id: 2, priority: p.into(), technical: false, phase: f.into(), since_ms: 0 }).into_iter().collect(), agent, ..Default::default() }
    }
    #[test] fn light_fits_the_tile() {
        assert_eq!([0.0, 9.96, 364.2, 999.6, 12_345.0].map(|l| light_text(l, true)), [("0,0".into(), "lx"), ("10".into(), "lx"), ("364".into(), "lx"), ("1,0".into(), "klx"), ("12".into(), "klx")]);
    }
    #[test] fn pairing_leaves_alarms_and_buttons_uncovered() {
        for (p, colour) in ALARM {
            let s = State { source: "live".into(), ..state(Some((p, "active")), AgentView::default()) };
            let draw = |phase| { let mut screen = Screen::memory(480, 800); let ui = Monitor::new().unwrap(); ui.show().unwrap(); show(&ui, &s, 0, true); show_pairing(&ui, &PairState { open: phase != PairPhase::Closed, phase, ..Default::default() }, &mut 0); screen.draw_ui(); screen };
            let plain = draw(PairPhase::Closed);
            for phase in [PairPhase::Looking, PairPhase::OtherCode, PairPhase::Connecting, PairPhase::Paired, PairPhase::Refused, PairPhase::NotFound, PairPhase::NoCamera] {
                let q = draw(phase);
                assert!(q.ram[..227 * 480] == plain.ram[..227 * 480] && q.ram[649 * 480..] == plain.ram[649 * 480..] && q.ram != plain.ram, "{phase:?}");
                assert_eq!(count(&q, colour, 226..800), 0);
            }
        }
    }
    #[test] fn wifi_bars_follow_the_level() {
        let w = |connected, dbm| wifi_view(&hub_ipc::Wifi { connected, dbm }, true);
        assert_eq!([w(true, Some(-46)), w(true, Some(-58)), w(true, Some(-90)), w(false, None)], [(4, "–46 dBm".into()), (3, "–58 dBm".into()), (0, "–90 dBm".into()), (0, "ei Wi-Fiä".into())]);
    }
    #[test] fn battery_time_is_rounded_down() {
        let t = |m, charging, fi| battery_text(&hub_ipc::Battery { percent: 84, charging, minutes_left: m }, fi);
        assert_eq!([t(Some(408), false, true), t(Some(119), false, true), t(None, false, true).trim().into(), t(None, true, true), t(None, true, false)], ["84 % ~6 h", "84 % ~115 min", "84 %", "84 % lataa", "84 % charging"]);
    }
    fn count(s: &Screen, c: u32, y: std::ops::Range<usize>) -> usize { s.ram[y.start * s.w..y.end * s.w].iter().filter(|p| p.0 == c).count() }
    const BANNER: u32 = 0x3b3f5c;
    const ALARM: [(&str, u32); 3] = [("high", 0xb00020), ("medium", 0xffd400), ("low", 0x00c8dc)];

    /// CHK-06, CHK-13, UI-02: banner in every picture, alarm colours only in the alarm area, agent only in the trace area.
    #[test] fn every_screen_keeps_its_rules() {
        let ai = AgentView { enabled: true, client: Some("MCP".into()), model: Some("model".into()), text: Some("x ".repeat(65).trim().into()), ..Default::default() };
        let ask = AgentView { proposal: Some(Proposal { id: 1, text: "Potilas käännettiin kyljelleen klo 14.05, anturi tarkistettu".into() }), ..ai.clone() };
        let pointed = AgentView { highlight: Some("acknowledge".into()), ..Default::default() };
        for fi in [true, false] {
            let plain = render(&state(None, AgentView::default()), fi);
            for (_, c) in ALARM { assert_eq!(count(&plain, c, 0..800), 0); }
            for agent in [AgentView::default(), ai.clone(), ask.clone(), pointed.clone()] { for (p, colour) in ALARM { for phase in ["active", "acknowledged", "latched"] {
                let s = render(&state(Some((p, phase)), agent.clone()), fi);
                assert!(count(&s, BANNER, 0..72) > 20_000, "banner");
                assert!(count(&s, colour, 130..226) > 20_000, "{p} {phase}");
                for (_, c) in ALARM { assert_eq!(count(&s, c, 0..130) + count(&s, c, 226..800), 0, "alarm colour outside the alarm area"); }
                let noted = render(&State { notice: Some("Tagi luettu ".repeat(8)), ..state(Some((p, phase)), agent.clone()) }, fi);
                assert!(noted.ram[..486 * 480] == s.ram[..486 * 480] && noted.ram[649 * 480..] == s.ram[649 * 480..], "the notice covered something it must not");
                if agent.proposal.is_some() { assert!(noted.ram == s.ram, "a question to the person stays"); } else { assert!(noted.ram != s.ram); }
                let base = render(&state(Some((p, phase)), AgentView { highlight: agent.highlight.clone(), client: agent.client.clone(), enabled: agent.enabled, ..Default::default() }), fi);
                let same = |y: std::ops::Range<usize>| s.ram[y.start * 480..y.end * 480] == base.ram[y.start * 480..y.end * 480];
                assert!(same(0..486) && same(649..800), "the agent covered something it must not");
            } } }
        }
    }
}
