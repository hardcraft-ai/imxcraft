// SPDX-License-Identifier: Apache-2.0
//! What the monitor's screen looks like: the scene, the trace, and how the hub's state is put on them. The board and a
//! browser (`monitor-web`) draw with this same code. Nothing here decides about alarms.
use hub_ipc::{PairPhase, PairState, State, UpdatePhase};
use panel::{Screen, Sweep, Xrgb};
use slint::ComponentHandle;
use std::collections::VecDeque;
slint::include_modules!();

/// Traces are drawn this much late, so that packets become an even movement.
const DELAY_MS: u64 = 150;

/// The one trace on the screen: the first of the profile's that keeps coming.
pub struct Trace { names: Vec<hub_ipc::TraceName>, sweep: Sweep, queue: VecDeque<(u64, f32)>, showing: String, came: u64, pen_us: u64, covered: bool }
impl Default for Trace {
    fn default() -> Self { Trace { names: vec![], sweep: Sweep::new(0, 520, 480, 127, Xrgb(0x6fe08a), Xrgb(0x1f1812), 124.0), queue: VecDeque::new(), showing: String::new(), came: 0, pen_us: 0, covered: false } }
}
impl Trace {
    pub fn wave(&mut self, ui: &Monitor, kind: &str, start_ms: u64, period_us: u32, samples: &[u16], mono: u64) {
        let rank = |k: &str| self.names.iter().position(|n| n.kind == k);
        let Some(r) = rank(kind) else { return };
        if kind != self.showing {
            if mono - self.came < 2_000 && rank(&self.showing).is_some_and(|s| s < r) { return; }
            self.queue.clear(); self.sweep.restart(); ui.set_trace(self.names[r].label.get(ui.global::<Tr>().get_fi()).into()); self.showing = kind.into();
        }
        self.came = mono;
        self.queue.extend(samples.iter().enumerate().map(|(i, v)| (start_ms * 1_000 + i as u64 * period_us as u64, *v as f32 / 1_000.0)));
    }
    /// Which traces there are; before their first samples nothing is drawn.
    pub fn know(&mut self, s: &State) { if self.names != s.traces { self.names = s.traces.clone(); self.showing.clear(); } }
    pub fn forget(&mut self) { self.queue.clear(); self.pen_us = 0; }
    /// What lies over the trace stays: nothing would paint it again.
    pub fn wipe(&mut self, screen: &mut Screen) { if self.covered { self.sweep.restart(); } else { self.sweep.wipe(screen); } }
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
pub fn silent(last: &mut State) { last.values.clear(); last.alerts.clear(); last.battery = None; last.wifi = None; last.notice = None; last.around.clear(); last.update = last.update.take().filter(|u| u.phase.busy()); last.agent.text = None; last.agent.proposal = None; }
pub fn covers(last: &State) -> bool { last.source == "none" || last.agent.text.is_some() || last.agent.proposal.is_some() || last.notice.is_some() || last.update.is_some() }

/// What stands at a place of the screen.
fn reading(s: &State, place: &str, fi: bool) -> Reading {
    let Some(v) = s.values.iter().find(|v| v.place == place) else { return Reading { value: "---".into(), ..Default::default() } };
    let limit = |l: Option<f32>| l.map_or("–".into(), |l| format!("{l:.0}"));
    let (value, unit) = match (v.status.as_str(), v.value) { ("not_measured", _) => ("---".into(), v.show.clone()), (_, Some(x)) => number(x, v, fi), _ => ("-?-".into(), v.show.clone()) };
    let age = match (v.status.as_str(), v.age_ms) { ("stale", Some(a)) => format!("{} s", a / 1_000), ("sensor_off", _) => if fi { "irti" } else { "off" }.into(), _ => String::new() };
    let limits = match (v.low, v.high) { (None, None) => String::new(), (_, None) => format!("{}–", limit(v.low)), _ => format!("{}–{}", limit(v.low), limit(v.high)) };
    let unit = if v.number > 0 { format!("{unit} #{}", v.number) } else { unit };
    Reading { value: value.into(), status: v.status.as_str().into(), age: age.into(), limits: limits.into(), label: v.label.get(fi).into(), unit: unit.into(), tint: slint::Color::from_argb_encoded(0xff00_0000 | v.tint) }
}
/// As a large number: at most three digits, decimals only while they fit. Gives the unit too: large values may be shown in thousands.
fn number(x: f32, v: &hub_ipc::Value, fi: bool) -> (String, String) {
    let (x, unit) = match &v.thousands { Some(k) if x >= 999.5 => (x / 1_000.0, k), _ => (x, &v.show) };
    let t = if v.decimals > 0 && x.abs() < 9.95 { format!("{x:.1}") } else { format!("{x:.0}") };
    (if fi { t.replace('.', ",") } else { t }.replace('-', "–"), unit.clone())
}
/// The lit half of what flashes: 2 Hz for high, 0.5 Hz for medium, steady for low (ALM-24). The same for whatever shows an alarm beside the screen.
pub fn lit(priority: &str, mono: u64) -> bool { match priority { "high" => mono % 500 < 250, "medium" => mono % 2_000 < 1_000, _ => true } }
/// Puts the pairing view on the screen; `picture` gives the camera's newest, [`hub_ipc::PREVIEW_W`] x [`hub_ipc::PREVIEW_H`] RGB.
pub fn show_pairing(ui: &Monitor, p: &PairState, shown: &mut u32, picture: impl FnOnce() -> Option<Vec<u8>>) {
    // a question of its own, in the window of those around
    if p.open && p.phase == PairPhase::Beside { if ui.get_beside() != p.sensor.as_str() { ui.set_beside(p.sensor.as_str().into()); ui.set_give_name(p.hub.as_str().into()); ui.set_give_to(p.sensor.as_str().into()); ui.set_around_since(0); ui.set_around_open(true); } ui.set_pairing(false); return; }
    ui.set_beside("".into());
    ui.set_pairing(p.open);
    if p.open { ui.set_around_open(false); }
    ui.set_pair_sensor(p.sensor.as_str().into());
    ui.set_pair_phase(match p.phase { PairPhase::Closed => "", PairPhase::Looking => "looking", PairPhase::OtherCode => "other_code", PairPhase::Connecting => "connecting", PairPhase::Paired => "paired", PairPhase::Refused => "refused", PairPhase::NotFound => "not_found", PairPhase::NoCamera => "no_camera", PairPhase::Full => "full", PairPhase::TagTied => "tag_tied", PairPhase::TagUnknown => "tag_unknown", PairPhase::TagChanges => "tag_changes", PairPhase::Already => "already", PairPhase::Moved => "moved", PairPhase::Near => "near", PairPhase::Updating => "updating", PairPhase::Giving => "giving", PairPhase::Given => "given", PairPhase::GivenPart => "given_part", PairPhase::Beside => "" }.into());
    ui.set_pair_hub(p.hub.as_str().into()); ui.set_pair_done(p.done as i32); ui.set_pair_all(p.all as i32);
    ui.set_pair_torch_there(p.torch.is_some()); ui.set_pair_torch_on(p.torch == Some(true));
    if !p.open { if ui.get_pair_seen() { ui.set_pair_seen(false); ui.set_pair_picture(Default::default()); } return; }
    if p.frame == *shown { return; }
    *shown = p.frame;
    let (w, h) = (hub_ipc::PREVIEW_W, hub_ipc::PREVIEW_H);
    if let Some(b) = picture() && b.len() == w * h * 3 {
        ui.set_pair_picture(slint::Image::from_rgb8(slint::SharedPixelBuffer::clone_from_slice(&b, w as u32, h as u32)));
        ui.set_pair_seen(true);
    }
}
pub fn ai_text(on: bool, fi: bool) -> &'static str {
    match (on, fi) { (true, true) => "Tekoäly sallittu", (false, true) => "Tekoäly pois päältä", (true, false) => "AI allowed", (false, false) => "AI switched off" }
}
fn battery_text(b: &hub_ipc::Battery, fi: bool) -> String {
    let left = match b.minutes_left {
        _ if b.charging && b.percent >= 100 => if fi { "täynnä" } else { "full" }.into(),
        // a while longer than told is worse than shorter: rounded up
        _ if b.charging => match b.minutes_full {
            None => if fi { "lataa" } else { "charging" }.into(),
            Some(m) if m <= 55 => format!("{} ~{} min", if fi { "lataa" } else { "full" }, m.div_ceil(5) * 5),
            Some(m) => { let h = format!("{:.1}", m.div_ceil(30) as f32 / 2.0); let h = h.strip_suffix(".0").unwrap_or(&h); if fi { format!("lataa ~{} h", h.replace('.', ",")) } else { format!("full ~{h} h") } }
        },
        None => String::new(), Some(m) if m < 120 => format!("~{} min", m / 5 * 5), Some(m) => format!("~{} h", m / 60) };
    format!("{} % {left}", b.percent)
}

/// How long, in one unit.
fn span(s: u32, fi: bool) -> String { match s { s if s < 60 => format!("{s} s"), s if s < 3_600 => format!("{} min", s / 60), s if s < 172_800 => format!("{} h", s / 3_600), s => format!("{} {}", s / 86_400, if fi { "pv" } else { "d" }) } }
/// One that has been silent this long says so.
const SILENT_S: u32 = 15;
/// How many fit the list.
const ROWS: usize = 5;
/// One sensor or hub of those around.
fn neighbour(a: &hub_ipc::Around, give: usize, fi: bool) -> Neighbour {
    use hub_ipc::{Distance as D, Usage as U};
    let w = |f: &'static str, e: &'static str| if fi { f } else { e };
    let how = if a.heard_s >= SILENT_S { format!("{} {}", w("ei kuulu", "silent"), span(a.heard_s, fi)) } else {
        format!("{} –{} dBm", match a.distance { D::Here => w("vieressä", "here"), D::Near => w("lähellä", "near"), D::Room => w("huone", "room"), D::Far => w("kaukana", "far") }, a.dbm.abs()) };
    let note = if a.sensor {
        let hub = a.hub_name.clone().or_else(|| a.hub.as_ref().map(|h| format!("hub {h}"))).unwrap_or_else(|| w("hubi", "a hub").into());
        let t = a.since_s.map(|s| span(s, fi)).unwrap_or_default();
        match a.usage {
            None => if a.mine { w("tässä hubissa", "paired here") } else { w("ei kerro tilaansa", "does not tell") }.into(),
            Some(U::Free) => w("vapaa", "free").into(),
            Some(U::InUse) => { let q = match a.hub_dbm { None => String::new(), Some(d) => format!(", {}", match d { d if d >= -75 => w("hyvä yhteys", "good link"), d if d >= -88 => w("heikko yhteys", "weak link"), _ => w("katkeamassa", "nearly lost") }) }; format!("{hub}{q}, {t}") }
            Some(U::Lost) => if fi { format!("katkesi {t} sitten: {hub}") } else { format!("lost {t} ago: {hub}") },
            Some(U::LetGo) => format!("{} {t}, {} {hub}", w("vapaa", "free"), w("oli", "was")),
        }
    } else {
        let n = a.sensors.unwrap_or(0);
        let s = match n { 0 => w("ei antureita", "no sensors").into(), 1 => w("1 anturi", "1 sensor").into(), n => format!("{n} {}", w("anturia", "sensors")) };
        // who has the sensors begins
        if give == 0 && n > 0 && a.heard_s < SILENT_S { format!("{s}, {}", w("siirto alkaa sieltä", "give from there")) } else { match a.battery { Some(b) => format!("{s}, {} {b} %", w("akku", "battery")), None => s } }
    };
    let title = if a.sensor { format!("{} {}", w("Anturi", "Sensor"), &a.id[a.id.len().saturating_sub(4)..]) } else if a.name.is_empty() { format!("hub {}", a.id) } else { a.name.clone() };
    Neighbour { title: title.into(), how: how.into(), note: note.into(), bright: a.sensor && a.heard_s < SILENT_S, id: a.id.as_str().into(), takes: !a.sensor && give > 0 && a.heard_s < SILENT_S }
}
/// `give`: how many sensors are here to give to another hub.
fn show_around(ui: &Monitor, all: &[hub_ipc::Around], give: usize, mono: u64, fi: bool) {
    use slint::Model;
    ui.set_give_count(give as i32);
    if !ui.get_around_open() { ui.set_around_since(0); ui.set_give_to("".into()); return; }
    // the measurements are covered: not for long
    let s = (mono / 1_000) as i32 + 1;
    if ui.get_around_since() == 0 { ui.set_around_since(s); }
    if s - ui.get_around_since() >= 30 { ui.set_around_open(false); return; }
    // when there is something to give, those who can take it first
    let mut all: Vec<_> = all.iter().collect();
    if give > 0 { all.sort_by_key(|a| a.sensor); }
    let rows: Vec<Neighbour> = all.iter().take(ROWS).map(|a| neighbour(a, give, fi)).collect();
    // a list that is the same is not drawn again
    if !ui.get_around().iter().eq(rows.iter().cloned()) { ui.set_around(std::rc::Rc::new(slint::VecModel::from(rows)).into()); }
    ui.set_around_more(if all.len() > ROWS { format!("+{} {}", all.len() - ROWS, if fi { "muuta" } else { "more" }) } else { String::new() }.into());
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
        [s] => s.dbm.map_or("BT".into(), |d| format!("BT –{}", d.abs())),
        _ => format!("BT {}/{}", all.iter().filter(|s| s.link).count(), all.len()),
    })
}

/// Puts one state of the hub on the screen. Nothing here decides about alarms.
pub fn show(ui: &Monitor, last: &State, mono: u64, (hour, minute): (i32, i32), fi: bool) {
    ui.set_main(reading(last, "main", fi)); ui.set_left(reading(last, "left", fi)); ui.set_right(reading(last, "right", fi)); ui.set_fourth(reading(last, "fourth", fi));
    ui.set_four(last.values.iter().any(|v| v.place == "fourth"));
    ui.set_banner(last.banner.get(fi).into()); ui.set_sweep(last.sweep.get(fi).into());
    let heard = sensors_text(&last.sensors, fi);
    ui.set_scenario(heard.as_deref().or(last.scenario_name.as_ref().map(|t| t.get(fi))).unwrap_or("").into());
    if !last.source.is_empty() { ui.set_source(last.source.as_str().into()); }
    ui.set_clock(format!("{hour:02}{}{minute:02}", if fi { '.' } else { ':' }).into());
    ui.set_beat(last.now_ms / 500 % 2 == 0);
    // messages of the same priority and phase take turns every two seconds (ALM-25)
    let top = last.alerts.first().map(|a| (a.priority.clone(), a.phase == "active"));
    let same: Vec<_> = last.alerts.iter().filter(|a| Some((a.priority.clone(), a.phase == "active")) == top).collect();
    match same.get((mono / 2_000) as usize % same.len().max(1)) {
        Some(a) => {
            ui.set_priority(a.priority.as_str().into()); ui.set_phase(a.phase.as_str().into()); ui.set_alarm_id(a.id as i32); ui.set_alarm_text(a.text.get(fi).into()); ui.set_more(last.alerts.len() as i32 - 1);
            ui.set_blink_on(lit(&a.priority, mono));
        }
        None => { ui.set_alarm_id(0); ui.set_phase("".into()); }
    }
    ui.set_battery(last.battery.as_ref().map_or(-1, |b| b.percent as i32)); ui.set_battery_text(last.battery.as_ref().map(|b| battery_text(b, fi)).unwrap_or_default().into());
    let (bars, text) = last.wifi.as_ref().map_or((-1, String::new()), |w| wifi_view(w, fi)); ui.set_wifi_bars(bars); ui.set_wifi_text(text.into());
    show_around(ui, &last.around, last.sensors.iter().filter(|s| s.link).count(), mono, fi);
    ui.set_notice(last.notice.as_deref().unwrap_or("").into());
    let u = last.update.as_ref();
    ui.set_update_phase(u.map_or("", |u| match u.phase { UpdatePhase::Available => "available", UpdatePhase::Installing => "installing", UpdatePhase::Trial => "trial", UpdatePhase::Done => "done", UpdatePhase::RolledBack => "rolled_back" }).into());
    if let Some(u) = u { ui.set_update_version(u.version.as_str().into()); ui.set_update_notes(u.notes.get(fi).into()); ui.set_update_percent(u.percent as i32); }
    ui.set_update_blocked(u.and_then(|u| u.blocked.as_deref()).unwrap_or("").into());
    ui.set_pause_left(last.audio_pause_left_s.unwrap_or(0) as i32);
    ui.set_ai_on(last.agent.enabled); ui.set_ai_here(last.agent.client.is_some());
    ui.set_ai_text(last.agent.text.as_deref().map(|t| format!("{t} ({})", last.agent.model.as_deref().unwrap_or("?"))).unwrap_or_default().into());
    ui.set_highlight(last.agent.highlight.as_deref().unwrap_or("").into());
    ui.set_proposal(last.agent.proposal.as_ref().map_or("", |p| p.text.as_str()).into());
}

#[cfg(test)]
mod tests {
    use super::*;
    use hub_ipc::{AgentView, Alert, Proposal, Text, Value};
    fn value(place: &str, v: Option<f32>, status: &str) -> Value { Value { place: place.into(), label: Text::new("Lämpö", "Air"), show: "°C".into(), tint: 0x6fe08a, status: status.into(), value: v, low: Some(5.0), high: Some(150.0), ..Default::default() } }
    fn state(alert: Option<(&str, &str)>, agent: AgentView) -> State {
        State { source: "sim".into(), scenario: Some("stable".into()), scenario_name: Some(Text::new("tasaista", "stable")), banner: Text::new("EI OHJAUSKÄYTTÖÖN", "NOT FOR CONTROL"), link: true, values: vec![value("main", Some(188.0), "valid"), value("left", None, "sensor_off"), value("right", Some(16.0), "questionable")],
            alerts: alert.map(|(p, f)| Alert { id: 2, text: Text::new("Liian kuuma", "Too hot"), priority: p.into(), phase: f.into(), ..Default::default() }).into_iter().collect(), agent, ..Default::default() }
    }
    #[test] fn numbers_fit_the_tile() {
        let v = Value { thousands: Some("klx".into()), show: "lx".into(), decimals: 1, ..Default::default() };
        assert_eq!([0.0, 9.96, 364.2, 999.6, 12_345.0, -3.24].map(|x| number(x, &v, true)), [("0,0", "lx"), ("10", "lx"), ("364", "lx"), ("1,0", "klx"), ("12", "klx"), ("–3,2", "lx")].map(|(a, b)| (a.to_string(), b.to_string())));
    }
    #[test] fn the_lamp_has_a_button_where_there_is_one_while_the_camera_looks() {
        let s = State { source: "live".into(), ..state(None, AgentView::default()) };
        let (mut screen, ui, asked) = (Screen::memory(480, 800), Monitor::new().unwrap(), std::rc::Rc::new(std::cell::RefCell::new(vec![])));
        let a = asked.clone(); ui.on_torch(move |on| a.borrow_mut().push(Some(on)));
        let a = asked.clone(); ui.on_pair(move |_| a.borrow_mut().push(None));
        ui.show().unwrap();
        let draw = |screen: &mut Screen, phase, torch, name: &str| { show(&ui, &s, 0, (12, 0), true); show_pairing(&ui, &PairState { open: true, phase, torch, ..Default::default() }, &mut 0, || None); screen.draw_ui(); if let Ok(d) = std::env::var("PICTURES") && !name.is_empty() { screen.save_ppm(&format!("{d}/{name}.ppm")).unwrap(); } screen.ram.clone() };
        let touch = |screen: &mut Screen, x: f32, y: f32| { screen.dispatch(panel::Touch::Down(x, y)); screen.dispatch(panel::Touch::Up(x, y)); };
        let none = draw(&mut screen, PairPhase::Looking, None, "");
        let off = draw(&mut screen, PairPhase::Looking, Some(false), "torch-off");
        touch(&mut screen, 390.0, 500.0);
        let on = draw(&mut screen, PairPhase::Looking, Some(true), "torch-on");
        touch(&mut screen, 390.0, 500.0);
        // the button asks for the other state and leaves the window open
        assert_eq!(*asked.borrow(), [Some(true), Some(false)]);
        // nothing but the button's own place changes: 150 x 80 at (314, 461)
        for (a, b) in [(&none, &off), (&off, &on)] {
            let d: Vec<_> = (0..800 * 480).filter(|&i| a[i] != b[i]).map(|i| (i % 480, i / 480)).collect();
            assert!(!d.is_empty() && d.iter().all(|&(x, y)| (314..464).contains(&x) && (461..541).contains(&y)), "{:?}", d.first());
        }
        // no button once the camera is done, whatever the lamp does
        assert!(draw(&mut screen, PairPhase::Connecting, Some(true), "") == draw(&mut screen, PairPhase::Connecting, None, ""));
        assert_eq!((lit("high", 249), lit("high", 250), lit("medium", 999), lit("medium", 1_000), lit("low", 1_234)), (true, false, true, false, true));
    }
    #[test] fn pairing_leaves_alarms_and_buttons_uncovered() {
        for (p, colour) in ALARM {
            let s = State { source: "live".into(), ..state(Some((p, "active")), AgentView::default()) };
            let draw = |phase| { let mut screen = Screen::memory(480, 800); let ui = Monitor::new().unwrap(); ui.show().unwrap(); show(&ui, &s, 0, (12, 0), true); show_pairing(&ui, &PairState { open: phase != PairPhase::Closed, phase, sensor: "4455".into(), ..Default::default() }, &mut 0, || None); screen.draw_ui(); screen };
            let plain = draw(PairPhase::Closed);
            for phase in [PairPhase::Looking, PairPhase::OtherCode, PairPhase::Connecting, PairPhase::Paired, PairPhase::Refused, PairPhase::NotFound, PairPhase::NoCamera, PairPhase::TagTied, PairPhase::TagUnknown, PairPhase::TagChanges, PairPhase::Already, PairPhase::Moved, PairPhase::Near, PairPhase::Updating, PairPhase::Giving, PairPhase::Given, PairPhase::GivenPart] {
                let q = draw(phase);
                assert!(q.ram[..227 * 480] == plain.ram[..227 * 480] && q.ram[649 * 480..] == plain.ram[649 * 480..] && q.ram != plain.ram, "{phase:?}");
                assert_eq!(count(&q, colour, 226..800), 0);
                if phase == PairPhase::Near && let Ok(p) = std::env::var("PICTURES") { q.save_ppm(&format!("{p}/near.ppm")).unwrap(); }
            }
        }
    }
    #[test] fn sensors_are_given_to_a_hub_that_is_heard_after_a_question() {
        use hub_ipc::{Around, Sensor};
        let hub = |id: &str, name: &str, heard_s| Around { id: id.into(), name: name.into(), dbm: -50, sensors: Some(1), battery: Some(60), heard_s, ..Default::default() };
        let mut st = State { source: "live".into(), sensors: ["4455", "7788"].map(|i| Sensor { id: i.into(), link: true, ..Default::default() }).into(), around: vec![Around { sensor: true, id: "C01122334455".into(), dbm: -40, mine: true, ..Default::default() }, hub("0A1B2C", "HUB-3", 1), hub("0A0B0C", "gone", 60)], ..state(Some(("medium", "active")), AgentView::default()) };
        let (mut screen, ui, asked) = (Screen::memory(480, 800), Monitor::new().unwrap(), std::rc::Rc::new(std::cell::RefCell::new(vec![])));
        let a = asked.clone(); ui.on_give(move |to| a.borrow_mut().push(to.to_string()));
        ui.show().unwrap(); ui.set_around_open(true);
        let draw = |screen: &mut Screen, st: &State, name: &str| { show(&ui, st, 1_000, (12, 0), true); screen.draw_ui(); if let Ok(d) = std::env::var("PICTURES") && !name.is_empty() { screen.save_ppm(&format!("{d}/{name}.ppm")).unwrap(); } screen.ram.clone() };
        let touch = |screen: &mut Screen, x: f32, y: f32| { screen.dispatch(panel::Touch::Down(x, y)); screen.dispatch(panel::Touch::Up(x, y)); };
        let list = draw(&mut screen, &st, "give-list");
        // the one that has gone silent takes nothing; the one that is heard is first
        touch(&mut screen, 240.0, 228.0 + 52.0 + 72.0 + 30.0); assert!(ui.get_give_to().is_empty() && !ui.get_around_open());
        ui.set_around_open(true); draw(&mut screen, &st, "");
        touch(&mut screen, 240.0, 228.0 + 52.0 + 30.0); assert_eq!((ui.get_give_to().as_str(), ui.get_give_name().as_str(), asked.borrow().len()), ("0A1B2C", "HUB-3", 0));
        let ask = draw(&mut screen, &st, "give-ask");
        assert!(ask != list && ask[..227 * 480] == list[..227 * 480] && ask[649 * 480..] == list[649 * 480..]);
        touch(&mut screen, 350.0, 520.0); assert!(ui.get_give_to().is_empty() && ui.get_around_open() && asked.borrow().is_empty(), "no");
        touch(&mut screen, 240.0, 310.0); draw(&mut screen, &st, ""); touch(&mut screen, 100.0, 520.0);
        assert_eq!((asked.borrow().as_slice(), ui.get_around_open()), (&["0A1B2C".to_string()][..], false));
        for (name, phase, done) in [("give-giving", PairPhase::Giving, 1), ("give-given", PairPhase::Given, 2), ("give-part", PairPhase::GivenPart, 1), ("give-comes", PairPhase::Connecting, 0), ("give-came", PairPhase::Paired, 0)] { show_pairing(&ui, &PairState { open: true, paired: true, phase, hub: "HUB-3".into(), done, all: 2, ..Default::default() }, &mut 0, || None); draw(&mut screen, &st, name); }
        // two hubs held together: the same question at once, and once
        let beside = PairState { open: true, paired: true, phase: PairPhase::Beside, hub: "HUB-3".into(), sensor: "0A1B2C".into(), ..Default::default() };
        show_pairing(&ui, &beside, &mut 0, || None); assert_eq!(draw(&mut screen, &st, ""), ask);
        touch(&mut screen, 350.0, 520.0); show_pairing(&ui, &beside, &mut 0, || None); assert!(ui.get_give_to().is_empty());
        // nothing to give: nobody to choose
        show_pairing(&ui, &PairState::default(), &mut 0, || None);
        st.sensors.clear(); ui.set_around_open(true); draw(&mut screen, &st, ""); for y in [310.0, 382.0, 454.0] { touch(&mut screen, 100.0, y); assert_eq!(ui.get_give_to(), ""); ui.set_around_open(true); }
    }
    #[test] fn an_update_covers_only_the_trace_and_never_a_question() {
        use hub_ipc::Update;
        let u = |phase, blocked: Option<&str>| Some(Update { phase, number: 7, version: "0.2.0".into(), notes: Text::new("Nopeampi paritus", "Faster pairing"), percent: 40, blocked: blocked.map(str::to_string) });
        for (n, up) in [("free", u(UpdatePhase::Available, None)), ("sensor", u(UpdatePhase::Available, Some("sensor"))), ("battery", u(UpdatePhase::Available, Some("battery"))), ("installing", u(UpdatePhase::Installing, None)), ("trial", u(UpdatePhase::Trial, None)), ("done", u(UpdatePhase::Done, None)), ("back", u(UpdatePhase::RolledBack, None))] {
            for (p, _) in ALARM { for fi in [true, false] {
                let plain = render(&state(Some((p, "active")), AgentView::default()), fi);
                let q = render(&State { update: up.clone(), ..state(Some((p, "active")), AgentView::default()) }, fi);
                assert!(q.ram[..486 * 480] == plain.ram[..486 * 480] && q.ram[649 * 480..] == plain.ram[649 * 480..] && q.ram != plain.ram, "{n}");
                if fi && p == "low" && let Ok(d) = std::env::var("PICTURES") { q.save_ppm(&format!("{d}/update-{n}.ppm")).unwrap(); }
            } }
        }
        let ask = AgentView { proposal: Some(Proposal { id: 1, text: "Ovi avattiin".into() }), ..Default::default() };
        assert!(render(&State { update: u(UpdatePhase::Available, None), ..state(None, ask.clone()) }, true).ram == render(&state(None, ask), true).ram);
    }
    #[test] fn without_a_sensor_the_screen_tells_how_to_bring_one() {
        for fi in [true, false] {
            let bare = State { source: "none".into(), scenario: None, scenario_name: None, battery: Some(hub_ipc::Battery { percent: 73, charging: false, minutes_left: Some(900), minutes_full: None }), wifi: Some(hub_ipc::Wifi { connected: true, dbm: Some(-52) }), ..state(None, AgentView::default()) };
            let q = render(&bare, fi);
            if let Ok(p) = std::env::var("PICTURES") { q.save_ppm(&format!("{p}/no-sensor-{}.ppm", if fi { "fi" } else { "en" })).unwrap(); }
            // no number of an earlier sensor shows through, whatever the values say
            let mut other = bare.clone(); other.values[0].value = Some(12.0);
            assert!(q.ram[228 * 480..648 * 480] == render(&other, fi).ram[228 * 480..648 * 480] && covers(&bare));
            // the device's own words, an alarm and a hub that is silent are seen all the same
            assert!(render(&State { notice: Some("x".into()), ..bare.clone() }, fi).ram != q.ram);
            assert!(render(&State { alerts: state(Some(("high", "active")), AgentView::default()).alerts, ..bare }, fi).ram[130 * 480..226 * 480] != q.ram[130 * 480..226 * 480]);
        }
    }
    /// The screen goes dark with an empty sheet for the trace. What lay over the trace must be there when the light comes back.
    #[test] fn going_dark_leaves_what_lies_over_the_trace() {
        let bare = State { source: "none".into(), ..state(None, AgentView::default()) };
        let (mut q, mut t) = (render(&bare, true), Trace::default());
        let before = q.ram.clone();
        t.draw(&bare, covers(&bare), true, 100, &mut q); t.wipe(&mut q);
        assert!(q.ram == before);
        let live = state(None, AgentView::default());
        t.draw(&live, covers(&live), true, 200, &mut q); t.wipe(&mut q);
        assert!(q.ram != before);
    }
    #[test] fn a_fourth_value_takes_a_place_of_its_own() {
        let with = |second| { let mut s = state(None, AgentView::default()); s.values[1] = value("left", Some(100.0), "valid"); if let Some((v, how)) = second { s.values.push(Value { number: 2, ..value("fourth", v, how) }); } render(&s, true) };
        let differ = |a: &Screen, b: &Screen, x: std::ops::Range<usize>, y: std::ops::Range<usize>| y.clone().any(|r| a.ram[r * 480 + x.start..r * 480 + x.end] != b.ram[r * 480 + x.start..r * 480 + x.end]);
        let one = with(None);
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
    #[test] fn who_is_around_covers_only_the_measurements_and_closes_by_itself() {
        use hub_ipc::{Around, Battery, Distance as D, Usage as U};
        let s = |id: &str, usage, distance, dbm, since, heard_s| Around { sensor: true, id: format!("C0112233{id}"), dbm, distance, heard_s, usage, hub: usage.map(|_| "0A1B2C".into()), hub_name: usage.map(|_| "HUB-3".into()), hub_dbm: Some(-61), since_s: Some(since), ..Default::default() };
        let all = vec![Around { mine: true, ..s("4455", Some(U::InUse), D::Here, -34, 740, 0) }, s("7788", Some(U::Lost), D::Near, -58, 185, 1), s("0011", Some(U::LetGo), D::Room, -70, 7_300, 40), s("9A9A", None, D::Far, -91, 0, 3),
            Around { id: "0A1B2C".into(), name: "HUB-3".into(), dbm: -48, distance: D::Near, sensors: Some(1), battery: Some(26), ..Default::default() }, Around { id: "0A0B0C".into(), name: "Telephone 1".into(), dbm: -55, ..Default::default() }];
        for (p, colour) in ALARM { for fi in [true, false] { for list in [vec![], all.clone()] {
            let st = State { around: list.clone(), battery: Some(Battery { percent: 100, charging: true, minutes_full: None, minutes_left: None }), wifi: Some(hub_ipc::Wifi { connected: true, dbm: Some(-101) }), ..state(Some((p, "active")), AgentView::default()) };
            let mut screen = Screen::memory(480, 800); let ui = Monitor::new().unwrap(); ui.global::<Tr>().set_fi(fi); ui.show().unwrap();
            let draw = |screen: &mut Screen, mono| { show(&ui, &st, mono, (12, 0), fi); screen.draw_ui(); screen.ram.clone() };
            let plain = draw(&mut screen, 0);
            ui.set_around_open(true);
            let q = draw(&mut screen, 4_000);
            assert!(q[..227 * 480] == plain[..227 * 480] && q[649 * 480..] == plain[649 * 480..] && q != plain);
            assert_eq!(count(&screen, colour, 226..800), 0);
            if p == "low" && !list.is_empty() && let Ok(d) = std::env::var("PICTURES") { screen.save_ppm(&format!("{d}/around-{}.ppm", if fi { "fi" } else { "en" })).unwrap(); }
            draw(&mut screen, 33_900); assert!(ui.get_around_open());
            draw(&mut screen, 34_100); assert!(!ui.get_around_open());
            show_pairing(&ui, &PairState::default(), &mut 0, || None);
            ui.set_around_open(true); show_pairing(&ui, &PairState { open: true, ..Default::default() }, &mut 0, || None); assert!(!ui.get_around_open());
        } } }
        // the longest texts of the second status row
        for (n, fi, m) in [("a", true, 150), ("b", false, 150), ("c", true, 55)] { let q = render(&State { battery: Some(Battery { percent: 88, charging: true, minutes_full: Some(m), minutes_left: None }), wifi: Some(hub_ipc::Wifi { connected: n != "c", dbm: Some(-88) }), sensors: if n == "a" { vec![hub_ipc::Sensor { id: "A".into(), dbm: Some(-104), link: true, ..Default::default() }] } else { vec![] }, source: if n == "a" { "live" } else { "sim" }.into(), ..state(None, AgentView::default()) }, fi); if let Ok(d) = std::env::var("PICTURES") { q.save_ppm(&format!("{d}/row-{n}.ppm")).unwrap(); } }
    }
    #[test] fn wifi_bars_follow_the_level() {
        let w = |connected, dbm| wifi_view(&hub_ipc::Wifi { connected, dbm }, true);
        assert_eq!([w(true, Some(-46)), w(true, Some(-58)), w(true, Some(-90)), w(false, None)], [(4, "–46 dBm".into()), (3, "–58 dBm".into()), (0, "–90 dBm".into()), (0, "ei Wi-Fiä".into())]);
    }
    #[test] fn battery_time_is_rounded_down() {
        let t = |m, charging, fi| battery_text(&hub_ipc::Battery { percent: 84, charging, minutes_left: m, ..Default::default() }, fi);
        assert_eq!([t(Some(408), false, true), t(Some(119), false, true), t(None, false, true).trim().into(), t(None, true, true), t(None, true, false)], ["84 % ~6 h", "84 % ~115 min", "84 %", "84 % lataa", "84 % charging"]);
        let f = |percent, m, fi| battery_text(&hub_ipc::Battery { percent, charging: true, minutes_left: None, minutes_full: Some(m) }, fi);
        assert_eq!([f(23, 151, true), f(23, 121, false), f(70, 150, true), f(90, 56, true), f(90, 115, false), f(99, 46, true), f(100, 3, true)], ["23 % lataa ~3 h", "23 % full ~2.5 h", "70 % lataa ~2,5 h", "90 % lataa ~1 h", "90 % full ~2 h", "99 % lataa ~50 min", "100 % täynnä"]);
    }
    fn count(s: &Screen, c: u32, y: std::ops::Range<usize>) -> usize { s.ram[y.start * s.w..y.end * s.w].iter().filter(|p| p.0 == c).count() }
    const BANNER: u32 = 0x3b3f5c;
    const ALARM: [(&str, u32); 3] = [("high", 0xb00020), ("medium", 0xffd400), ("low", 0x00c8dc)];

    /// CHK-06, CHK-13, UI-02: banner in every picture, alarm colours only in the alarm area, agent only in the trace area.
    #[test] fn every_screen_keeps_its_rules() {
        let ai = AgentView { enabled: true, client: Some("MCP".into()), model: Some("model".into()), text: Some("x ".repeat(65).trim().into()), ..Default::default() };
        let ask = AgentView { proposal: Some(Proposal { id: 1, text: "Kasvihuoneen ovi avattiin klo 14.05, anturi tarkistettu".into() }), ..ai.clone() };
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
