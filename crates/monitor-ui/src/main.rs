// SPDX-License-Identifier: Apache-2.0
//! monitor-ui [--lang fi|en] [--fb /dev/fb0] [--dim-after 60] [--off-after 300] [--bare-off-after 20] – seconds without a touch, 0 = never; `bare`: no sensor
//! monitor-ui --render STATE.json OUT.ppm [--lang fi|en] – one picture without a display or a hub
use hub_ipc::{FromHub, PairRequest, PairState, Peer, State, ToHub};
mod light;
use light::{Light, Rest};
use monitor_ui::*;
use panel::{Backlight, Screen, TouchPanel, local_time, monotonic_ms};
use slint::ComponentHandle;
use std::{cell::RefCell, rc::Rc};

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
    let (mut rest, mut lamp) = (Rest::new(seconds("--dim-after", 60), seconds("--off-after", 300), seconds("--bare-off-after", 20), monotonic_ms()), Backlight::find());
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
    let a = asked.clone(); ui.on_next_scenario(move || a.borrow_mut().push(ToHub::NextScenario));

    // the switch answers with a word, for the row it is on is small
    let switched = Rc::new(RefCell::new(None::<(bool, u64)>));
    let (a, w) = (asked.clone(), switched.clone()); ui.on_ai_switch(move |on| { a.borrow_mut().push(ToHub::AgentEnabled { on }); *w.borrow_mut() = Some((on, monotonic_ms())); });
    let a = asked.clone(); ui.on_update(move |yes| a.borrow_mut().push(if yes { ToHub::UpdateNow } else { ToHub::UpdateLater }));
    let a = asked.clone(); ui.on_dismiss(move || a.borrow_mut().push(ToHub::DismissText));
    let waiting = Rc::new(RefCell::new(0));
    let (a, n) = (asked.clone(), waiting.clone()); ui.on_decide(move |accept| a.borrow_mut().push(ToHub::Decide { id: *n.borrow(), accept }));

    let pairs = Rc::new(RefCell::new(Vec::<PairRequest>::new()));
    let a = pairs.clone(); ui.on_pair(move |on| a.borrow_mut().push(if on { PairRequest::Open } else { PairRequest::Close }));
    let a = pairs.clone(); ui.on_pair_near(move || a.borrow_mut().push(PairRequest::Accept));
    let a = pairs.clone(); ui.on_torch(move |on| a.borrow_mut().push(PairRequest::Torch { on }));
    let a = pairs.clone(); ui.on_give(move |to| a.borrow_mut().push(PairRequest::Give { to: to.into() }));
    let (a, h) = (pairs.clone(), asked.clone()); ui.on_unpair(move || { a.borrow_mut().extend([PairRequest::Forget, PairRequest::Close]); h.borrow_mut().push(ToHub::UseSimulator); });
    let (mut door, mut pair, mut picture): (Option<Peer>, PairState, u32) = (None, PairState::default(), 0);

    let mut trace = Trace::default();
    let (mut hub, mut tried, mut alive): (Option<Peer>, u64, u64) = (None, 0, 0);
    let (mut last, mut heard): (State, u64) = (State { agent: hub_ipc::AgentView { enabled: true, ..Default::default() }, ..Default::default() }, 0);
    let (mut shot, mut looked) = (false, 0);
    let mut knocked = 0;
    loop {
        // in the dark nothing is drawn; alarms and touches are still looked at 20 times a second
        if lit == Light::Off { std::thread::sleep(std::time::Duration::from_millis(50)); } else { screen.wait_vsync(); }
        let mono = monotonic_ms();
        // the touch driver may load after us
        if (touch.is_none() || lamp.is_none()) && mono - looked > 500 { looked = mono; if touch.is_none() { touch = TouchPanel::find(); } if lamp.is_none() { lamp = Backlight::find(); } }
        if let Some(t) = &mut touch { for e in t.poll() { if rest.touch(e, mono) { screen.dispatch(e); } } }
        if hub.is_none() && mono - tried > 500 { tried = mono; hub = Peer::connect("ui.sock").ok(); trace.forget(); }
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
                FromHub::State(s) => { heard = mono; trace.know(&s); last = s; }
                FromHub::Wave { kind, start_ms, period_us, samples, .. } => trace.wave(&ui, &kind, start_ms, period_us, &samples, mono),
                FromHub::TakeShot => shot = true,
                _ => {}
            } }
            if !h.open { hub = None; }
        }
        asked.borrow_mut().clear();
        let ok = heard != 0 && mono - heard < 1_500;
        if !ok { silent(&mut last); }
        *waiting.borrow_mut() = last.agent.proposal.as_ref().map_or(0, |p| p.id);

        ui.set_hub_ok(ok || (heard == 0 && mono - tried < 400));
        show(&ui, &last, mono, local_time(), fi);
        let word = switched.borrow().filter(|(on, at)| *on == last.agent.enabled && mono - at < 3_000 && last.notice.is_none());
        if let Some((on, _)) = word { ui.set_notice(ai_text(on, fi).into()); }
        show_pairing(&ui, &pair, &mut picture, || std::fs::read(hub_ipc::PREVIEW).ok());
        // without a lamp to put out, the picture goes on
        let want = if lamp.is_some() { rest.light(&last, ok, mono) } else { Light::Full };
        if want == Light::Off && !shot { if want != lit { lit = want; if let Some(l) = &lamp { l.off(); } screen.power(false); trace.wipe(&mut screen); } trace.forget(); continue; }
        screen.draw_ui();
        screen.renew();
        // the new picture first, then the light
        if want != lit { if lit == Light::Off { screen.renew_all(); screen.power(true); } lit = want; if let Some(l) = &lamp { match want { Light::Full => l.full(), Light::Dim => l.dim(), Light::Off => l.off() } } }

        trace.draw(&last, covers(&last) || word.is_some() || pair.open || ui.get_around_open(), ok, mono, &mut screen);
        if std::mem::take(&mut shot) && screen.save_ppm(hub_ipc::SHOT).is_ok() && let Some(h) = &mut hub { h.send(&ToHub::ShotDone); }
    }
}
