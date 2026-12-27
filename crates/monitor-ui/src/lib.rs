// SPDX-License-Identifier: Apache-2.0
//! What the monitor's screen looks like: the scene, the trace, and how the hub's state is put on them. The board and a
//! browser (`monitor-web`) draw with this same code. Nothing here decides about alarms.
use hub_ipc::{PairPhase, PairState, State};
use panel::{Screen, Sweep, Xrgb};
use slint::ComponentHandle;
use std::collections::VecDeque;
slint::include_modules!();

/// Traces are drawn this much late, so that packets become an even movement.
const DELAY_MS: u64 = 150;

/// The one trace on the screen: the best kind that keeps coming.
pub struct Trace { sweep: Sweep, queue: VecDeque<(u64, f32)>, showing: String, came: u64, pen_us: u64, covered: bool }
impl Default for Trace {
    fn default() -> Self { Trace { sweep: Sweep::new(0, 520, 480, 127, Xrgb(0x6fe08a), Xrgb(0x1f1812), 124.0), queue: VecDeque::new(), showing: String::new(), came: 0, pen_us: 0, covered: false } }
}
impl Trace {
    pub fn wave(&mut self, ui: &Monitor, kind: &str, start_ms: u64, period_us: u32, samples: &[u16], mono: u64) {
        let rank = |k: &str| ["ecg", "ppg", "light"].iter().position(|n| *n == k);
        let Some(r) = rank(kind) else { return };
        if kind != self.showing {
            if mono - self.came < 2_000 && rank(&self.showing).is_some_and(|s| s < r) { return; }
            self.queue.clear(); self.sweep.restart(); ui.set_trace(kind.into()); self.showing = kind.into();
        }
        self.came = mono;
        self.queue.extend(samples.iter().enumerate().map(|(i, v)| (start_ms * 1_000 + i as u64 * period_us as u64, *v as f32 / 1_000.0)));
    }
    pub fn forget(&mut self) { self.queue.clear(); self.pen_us = 0; }
    pub fn wipe(&mut self, screen: &mut Screen) { self.sweep.wipe(screen); }
    /// `cover`: something lies over the trace; it goes on behind it and returns with an empty sheet. `ok`: the hub is heard.
    pub fn draw(&mut self, last: &State, cover: bool, ok: bool, mono: u64, screen: &mut Screen) {
        if cover != self.covered { self.covered = cover; self.sweep.restart(); }
        if !ok { return; }
        let until = (last.now_ms + mono.saturating_sub(last.mono_ms)).saturating_sub(DELAY_MS) * 1_000;
        while self.queue.front().is_some_and(|s| s.0 <= until) {
            let (t, v) = self.queue.pop_front().unwrap();
            if cover { self.pen_us = t; continue; }
            if t > self.pen_us + 20_000 && self.pen_us != 0 { self.sweep.push(t, None, screen); }
            self.sweep.push(t, Some(v), screen); self.pen_us = t;
        }
        if !cover && until > self.pen_us + 20_000 { self.sweep.push(until, None, screen); }
    }
}
/// What must not stay on the screen when the hub is silent.
pub fn silent(last: &mut State) { last.values.clear(); last.alerts.clear(); last.battery = None; last.wifi = None; last.notice = None; last.agent.text = None; last.agent.proposal = None; }
pub fn covers(last: &State) -> bool { last.agent.text.is_some() || last.agent.proposal.is_some() || last.notice.is_some() }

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
pub fn show_pairing(ui: &Monitor, p: &PairState, shown: &mut u32) {
    ui.set_pairing(p.open);
    ui.set_pair_phase(match p.phase { PairPhase::Closed => "", PairPhase::Looking => "looking", PairPhase::OtherCode => "other_code", PairPhase::Connecting => "connecting", PairPhase::Paired => "paired", PairPhase::Refused => "refused", PairPhase::NotFound => "not_found", PairPhase::NoCamera => "no_camera", PairPhase::Full => "full", PairPhase::TagTied => "tag_tied", PairPhase::TagUnknown => "tag_unknown", PairPhase::TagChanges => "tag_changes", PairPhase::Already => "already" }.into());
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

pub fn ai_text(on: bool, fi: bool) -> &'static str {
    match (on, fi) { (true, true) => "Tekoäly sallittu", (false, true) => "Tekoäly pois päältä", (true, false) => "AI allowed", (false, false) => "AI switched off" }
}
fn battery_text(b: &hub_ipc::Battery, fi: bool) -> String {
    let left = match b.minutes_left { _ if b.charging => if fi { "lataa" } else { "charging" }.into(), None => String::new(), Some(m) if m < 120 => format!("~{} min", m / 5 * 5), Some(m) => format!("~{} h", m / 60) };
    format!("{} % {left}", b.percent)
}

/// Bars 0..4; the number beside them is the measurement.
fn wifi_view(w: &hub_ipc::Wifi, fi: bool) -> (i32, String) {
    match w { hub_ipc::Wifi { connected: false, .. } => (0, if fi { "ei Wi-Fiä" } else { "no Wi-Fi" }.into()), hub_ipc::Wifi { dbm: Some(d), .. } => ([-85, -75, -67, -55].iter().filter(|l| d >= *l).count() as i32, format!("{}{} dBm", if *d < 0 { "–" } else { "" }, d.abs())), _ => (0, "Wi-Fi ?".into()) }
}

pub fn render(s: &State, fi: bool) -> Screen {
    let mut screen = Screen::memory(480, 800);
    let ui = Monitor::new().unwrap();
    ui.global::<Tr>().set_fi(fi);
    ui.show().unwrap();
    show(&ui, s, 0, (12, 0), fi);
    screen.draw_ui();
    screen
}

/// One sensor: its level, or that it is being looked for or has been let go. Several: how many are heard.
fn sensors_text(all: &[hub_ipc::Sensor], fi: bool) -> Option<String> {
    Some(match all {
        [] => return None,
        [hub_ipc::Sensor { given_up: true, .. }] => if fi { "BT irrotettu" } else { "BT let go" }.into(),
        [hub_ipc::Sensor { link: false, .. }] => if fi { "BT etsii" } else { "BT search" }.into(),
        [s] => s.dbm.map_or("BT".into(), |d| format!("BT –{} dBm", d.abs())),
        _ => format!("BT {}/{}", all.iter().filter(|s| s.link).count(), all.len()),
    })
}

/// Puts one state of the hub on the screen. Nothing here decides about alarms.
pub fn show(ui: &Monitor, last: &State, mono: u64, (hour, minute): (i32, i32), fi: bool) {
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
    ui.set_spo2(reading(last, "SpO2", fi)); ui.set_spo2_second(reading(last, "SpO2 2", fi)); ui.global::<Tr>().set_two(is("SpO2 2")); ui.set_resp(reading(last, "RESP", fi));
    let heard = sensors_text(&last.sensors, fi);
    ui.set_scenario(heard.as_deref().unwrap_or(scenario_name(last.scenario.as_deref().unwrap_or(""), fi)).into());
    if !last.source.is_empty() { ui.set_source(last.source.as_str().into()); }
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
            let draw = |phase| { let mut screen = Screen::memory(480, 800); let ui = Monitor::new().unwrap(); ui.show().unwrap(); show(&ui, &s, 0, (12, 0), true); show_pairing(&ui, &PairState { open: phase != PairPhase::Closed, phase, ..Default::default() }, &mut 0); screen.draw_ui(); screen };
            let plain = draw(PairPhase::Closed);
            for phase in [PairPhase::Looking, PairPhase::OtherCode, PairPhase::Connecting, PairPhase::Paired, PairPhase::Refused, PairPhase::NotFound, PairPhase::NoCamera, PairPhase::TagTied, PairPhase::TagUnknown, PairPhase::TagChanges, PairPhase::Already] {
                let q = draw(phase);
                assert!(q.ram[..227 * 480] == plain.ram[..227 * 480] && q.ram[649 * 480..] == plain.ram[649 * 480..] && q.ram != plain.ram, "{phase:?}");
                assert_eq!(count(&q, colour, 226..800), 0);
            }
        }
    }
    #[test] fn a_second_saturation_takes_a_place_of_its_own() {
        let with = |second| { let mut s = state(None, AgentView::default()); s.values[1] = value("SpO2", Some(100.0), "valid"); if let Some((v, how)) = second { s.values.push(value("SpO2 2", v, how)); } render(&s, true) };
        let differ = |a: &Screen, b: &Screen, x: std::ops::Range<usize>, y: std::ops::Range<usize>| y.clone().any(|r| a.ram[r * 480 + x.start..r * 480 + x.end] != b.ram[r * 480 + x.start..r * 480 + x.end]);
        let (one, none) = (with(None), with(Some((None, "not_measured")))); assert!(one.ram == none.ram);
        let (a, b) = (with(Some((Some(100.0), "valid"))), with(Some((None, "too_old"))));
        // only its own quarter tells the two apart, and nothing outside the values has moved
        assert!(differ(&a, &b, 240..480, 389..486) && !differ(&a, &b, 0..480, 0..389) && !differ(&a, &b, 0..240, 389..486) && !differ(&a, &b, 0..480, 486..800));
        assert!(differ(&a, &one, 0..480, 230..486) && !differ(&a, &one, 0..480, 0..228) && !differ(&a, &one, 0..480, 487..800));
        if let Ok(p) = std::env::var("PICTURES") { a.save_ppm(&format!("{p}/two.ppm")).unwrap(); b.save_ppm(&format!("{p}/two-lost.ppm")).unwrap(); one.save_ppm(&format!("{p}/one.ppm")).unwrap(); }
    }
    #[test] fn a_switched_off_agent_is_seen_from_the_status_row() {
        let with = |enabled, here: bool| render(&state(None, AgentView { enabled, client: here.then(|| "MCP".into()), ..Default::default() }), true);
        let (off, idle, here) = (with(false, false), with(true, false), with(true, true));
        assert!(off.ram != idle.ram && idle.ram != here.ram && off.ram[128 * 480..] == here.ram[128 * 480..]);
        if let Ok(p) = std::env::var("PICTURES") { off.save_ppm(&format!("{p}/ai-off.ppm")).unwrap(); idle.save_ppm(&format!("{p}/ai-idle.ppm")).unwrap(); }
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
