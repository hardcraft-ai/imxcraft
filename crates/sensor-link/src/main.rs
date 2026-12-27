// SPDX-License-Identifier: Apache-2.0
//! sensor-link --camera COMMAND
//! A person asks for a new sensor on the screen or with the board's button; the camera is on until the QR code of a
//! sensor's label is read, or a minute has passed. The sensor is then paired and its measurements go to hubd.
//! The label's key is only in this program's memory: after a restart the label is shown again. The exception is a label that an NFC
//! tag stands for (`tags.rs`): that one is on the disk, and showing the tag pairs its sensor without the camera.
//!
//! COMMAND is the board's own: it writes 640 x 480 UYVY frames to its standard output until it is stopped.
mod agent;
mod att;
mod level;
mod nearby;
use att::{Link, Refusal};
use pairing::{for_hub, handover, near::Ear, tags};
use hub_ipc::{DIR, FromSource, HANDOVER, Handover, PAIR, PREVIEW, PREVIEW_H, PREVIEW_W, PairPhase, PairRequest, PairState, Peer, SOURCE_PROTOCOL};
use sensor_proto::{Label, Message, Session};
use std::{io::{Read, Write}, os::unix::{fs::{OpenOptionsExt, PermissionsExt}, net::UnixListener, process::CommandExt}, process::{Child, Command, Stdio}, sync::{Arc, Mutex, atomic::{AtomicBool, AtomicU32, Ordering::Relaxed}, mpsc}, time::{Duration, Instant}};

const W: usize = 640;
const H: usize = 480;
const NOT_ENCRYPTED: u8 = 0x0f;
const LOOK: Duration = Duration::from_secs(60);
/// One try to connect.
const LIMIT: Duration = Duration::from_secs(15);
/// As many as hubd takes.
const MOST: usize = 4;
/// A tag shown this soon after a label was read is tied to the label's sensor.
const TEACH: Duration = Duration::from_secs(60);
const TAGS: &str = "/var/lib/imxcraft/tags.json";
/// The hubs' common key for sharing ties through the server.
const TAGS_KEY: &str = "/etc/imxcraft/tags.key";
/// How long the server is waited for before a tag is taken for what is known here.
const ASK: Duration = Duration::from_millis(800);

/// The middle of the picture as RGB for the screen. A camera that is mounted turned is the board's command's business.
fn preview(yuv: &[u8], out: &mut [u8]) {
    let (x0, y0) = ((W - PREVIEW_W) / 2, (H - PREVIEW_H) / 2);
    let clip = |v: i32| v.clamp(0, 255) as u8;
    for (line, row) in out.chunks_exact_mut(PREVIEW_W * 3).zip(yuv.chunks_exact(W * 2).skip(y0)) {
        for (two, p) in line.chunks_exact_mut(6).zip(row[x0 * 2..].chunks_exact(4)) {
            let (u, v) = (p[0] as i32 - 128, p[2] as i32 - 128);
            let (r, g, b) = (359 * v >> 8, 88 * u + 183 * v >> 8, 454 * u >> 8);
            for (px, l) in two.chunks_exact_mut(3).zip([p[1] as i32, p[3] as i32]) { px.copy_from_slice(&[clip(l + r), clip(l - g), clip(l + b)]); }
        }
    }
}
/// The first QR code in a brightness picture.
fn code(luma: &[u8]) -> Option<String> {
    let mut p = rqrr::PreparedImage::prepare_from_greyscale(W, H, |x, y| luma[y * W + x]);
    p.detect_grids().into_iter().find_map(|g| g.decode().ok()).map(|(_, t)| t)
}

/// The camera, on from here until dropped.
struct Camera { child: Child, seen: mpsc::Receiver<Seen> }
enum Seen { Frame, Code(String), Ended }
impl Camera {
    fn start(command: &str, count: Arc<AtomicU32>) -> std::io::Result<Camera> {
        // a process group of its own, so that everything the command started ends with it
        let mut child = Command::new("/bin/sh").args(["-c", command]).stdout(Stdio::piped()).process_group(0).spawn()?;
        let mut pipe = child.stdout.take().expect("piped");
        let (tell, seen) = mpsc::channel();
        let newest = Arc::new(Mutex::new(None::<Vec<u8>>));
        let (over, look, say) = (Arc::new(AtomicBool::new(false)), newest.clone(), tell.clone());
        let done = over.clone();
        // reading a code takes longer than a frame: always the newest one, the rest are passed over
        std::thread::spawn(move || while !done.load(Relaxed) {
            let Some(l) = look.lock().unwrap().take() else { std::thread::sleep(Duration::from_millis(10)); continue };
            if let Some(t) = code(&l) && say.send(Seen::Code(t)).is_err() { return; }
        });
        std::thread::spawn(move || {
            let (mut yuv, mut rgb) = (vec![0; W * H * 2], vec![0; PREVIEW_W * PREVIEW_H * 3]);
            while pipe.read_exact(&mut yuv).is_ok() {
                *newest.lock().unwrap() = Some(yuv.iter().skip(1).step_by(2).copied().collect());
                preview(&yuv, &mut rgb);
                let part = format!("{PREVIEW}.part");
                if std::fs::write(&part, &rgb).and_then(|_| std::fs::rename(&part, PREVIEW)).is_ok() { count.fetch_add(1, Relaxed); }
                if tell.send(Seen::Frame).is_err() { break; }
            }
            over.store(true, Relaxed);
            let _ = std::fs::remove_file(PREVIEW); // also what was written while the camera was being stopped
            let _ = tell.send(Seen::Ended);
        });
        Ok(Camera { child, seen })
    }
}
impl Drop for Camera {
    fn drop(&mut self) { unsafe { libc::kill(-(self.child.id() as i32), libc::SIGTERM) }; let _ = self.child.wait(); }
}

fn updating() -> bool { hub_ipc::update(hub_ipc::UPDATE).is_some_and(|u| u.phase.busy()) }
/// For root only, for the labels' keys are in it.
fn keep(path: &str, text: &str) -> std::io::Result<()> {
    let (path, part) = (std::path::Path::new(path), format!("{path}.part"));
    if let Some(d) = path.parent() { std::fs::create_dir_all(d)?; }
    let _ = std::fs::remove_file(&part);
    let mut f = std::fs::File::options().write(true).create_new(true).mode(0o600).open(&part)?;
    f.write_all(text.as_bytes())?;
    f.sync_all()?;
    std::fs::rename(&part, path)
}
fn random() -> [u8; 16] { let mut b = [0; 16]; std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).expect("/dev/urandom"); b }

enum Event { Paired, Refused, NotFound, GivenUp }
/// One paired sensor, kept until dropped: a link that breaks is made again with the same label, for `search` at most.
struct Sensor { label: Label, stop: Arc<AtomicBool>, up: Arc<AtomicBool>, /// Has been paired here, and is ours until let go.
    held: Arc<AtomicBool>, moved: Arc<AtomicBool>, /// Let go so that another hub may have it at once.
    free: Arc<AtomicBool>, events: mpsc::Receiver<Event> }
impl Sensor {
    fn start(label: Label, agent: Arc<agent::Keeper>, radio: Arc<nearby::Radio>, search: Duration) -> Sensor {
        let (stop, (tell, events)) = (Arc::new(AtomicBool::new(false)), mpsc::channel());
        let (over, l) = (stop.clone(), label.clone());
        let on = Arc::new(AtomicBool::new(false)); let up_now = on.clone();
        let (held, moved) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false))); let (ours, went) = (held.clone(), moved.clone());
        let free = Arc::new(AtomicBool::new(false)); let freed = free.clone();
        std::thread::spawn(move || {
            let (label, mut hub, mut known, mut heard) = (l, None::<Peer>, false, Instant::now());
            let name = label.address.map(|b| format!("{b:02X}")).join(":");
            while !over.load(Relaxed) {
                agent.expect(&name);
                // the last session's pairing is of no use to the sensor, which keeps none
                let _ = Command::new("bluetoothctl").args(["remove", &name]).stdout(Stdio::null()).stderr(Stdio::null()).status();
                let left = if known { search.saturating_sub(heard.elapsed()) } else { LIMIT };
                let mut up = false;
                let r = session(&label, &radio, &over, &mut hub, left.clamp(Duration::from_secs(1), LIMIT), || { up = true; on.store(true, Relaxed); ours.store(true, Relaxed); let _ = tell.send(Event::Paired); });
                on.store(false, Relaxed);
                if over.load(Relaxed) { if went.load(Relaxed) && let Some(h) = &mut hub { h.send(&FromSource::LetGo); } break; }
                eprintln!("{label:?}: {}", match &r { Ok(()) => "silent".into(), Err(e) => e.to_string() });
                if up { known = true; heard = Instant::now(); }
                if let Some(h) = &mut hub { h.send(&FromSource::Link { up: false }); }
                if !known { let _ = tell.send(if matches!(r, Err(Refusal::Code(_))) { Event::Refused } else { Event::NotFound }); break; }
                if heard.elapsed() >= search {
                    eprintln!("{label:?}: not found in {} s, given up", search.as_secs());
                    if let Some(h) = &mut hub { h.send(&FromSource::GivenUp); }
                    let _ = tell.send(Event::GivenUp);
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            if freed.load(Relaxed) {
                if !level::disconnect(label.address) { eprintln!("{label:?}: had no link to end"); }
                let _ = Command::new("bluetoothctl").args(["remove", &name]).stdout(Stdio::null()).stderr(Stdio::null()).status();
            }
        });
        Sensor { label, stop, up: up_now, held, moved, free, events }
    }
}
impl Drop for Sensor { fn drop(&mut self) { self.stop.store(true, Relaxed); } }

/// The kernel's own 30 to 50 ms between two radio moments makes a pairing of some twenty messages slow, and every measurement
/// wait. Set each time: a radio that has been started again has its defaults back. In units of 1.25 ms, 15 to 20 ms.
fn short_interval() { for (n, v) in [("min", "12"), ("max", "16")] { let _ = std::fs::write(format!("/sys/kernel/debug/bluetooth/hci0/conn_{n}_interval"), v); } }
/// At start-up the board's Bluetooth may come some seconds after us.
fn first_radio() -> (std::sync::Arc<nearby::Radio>, std::sync::mpsc::Receiver<([u8; 6], i32)>) {
    let start = Instant::now();
    loop { match nearby::listen() { Ok(r) => return r, Err(_) if start.elapsed() < Duration::from_secs(60) => std::thread::sleep(Duration::from_millis(200)), Err(e) => panic!("Bluetooth: {e}") } }
}

fn session(label: &Label, radio: &nearby::Radio, over: &AtomicBool, hub: &mut Option<Peer>, limit: Duration, mut paired: impl FnMut()) -> Result<(), Refusal> {
    let started = Instant::now();
    let id = label.address.map(|b| format!("{b:02X}")).concat();
    let quiet = radio.quiet();
    short_interval();
    let mut link = Link::connect(label.address, limit)?;
    drop(quiet);
    let connected = started.elapsed();
    link.mtu()?;
    let [hello, proof, data] = link.find([sensor_proto::SESSION, sensor_proto::PROOF, sensor_proto::DATA])?;
    let theirs = link.read(hello)?;
    let Some((&sensor_proto::VERSION, theirs)) = theirs.split_first() else { return Err(std::io::Error::other("another protocol version").into()) };
    let (mine, theirs) = (random(), theirs.try_into().map_err(|_| std::io::Error::other("short number"))?);
    let mut s = Session::new(&label.key, &theirs, &mine);
    link.write(data + 1, &[1, 0])?; // notifications on; the configuration follows its value in our sensors
    // the sensor listens to the proof only once the link is encrypted, which goes on meanwhile
    while let Err(e) = link.write(proof, &s.proof(&mine)) {
        if !matches!(e, Refusal::Code(NOT_ENCRYPTED)) || started.elapsed() > Duration::from_secs(20) { return Err(e); }
        std::thread::sleep(Duration::from_millis(20));
    }
    let proven = started.elapsed();
    let (mut first, mut last, mut waves) = (true, 0, 0u32);
    let (mut lost, mut told) = (0, None::<Instant>);
    let mut stopped = None::<Instant>;
    // what is on its way when the sensor is let go still comes to us: no other hub will get it
    while stopped.is_none_or(|t| t.elapsed() < Duration::from_millis(400)) {
        if stopped.is_none() && over.load(Relaxed) { link.write(proof, sensor_proto::STOP)?; stopped = Some(Instant::now()); }
        // some twelve packets a second: two seconds without one is a lost link
        let Some((h, p)) = link.note(Duration::from_millis(if stopped.is_some() { 60 } else { 2_000 }))? else { return Ok(()) };
        if h != data { continue; }
        // only now is it known that the sensor has the key too
        let Some((count, age, m)) = s.open(&p) else { eprintln!("{label:?}: a packet that is not the sensor's"); continue };
        if hub.as_ref().is_none_or(|h| !h.open) {
            // hubd was started again; had the person let the sensor go, `over` would be set in a moment
            if hub.take().is_some() { std::thread::sleep(Duration::from_millis(300)); continue; }
            let Ok(mut h) = Peer::connect("source.sock") else { continue };
            h.send(&FromSource::Hello { protocol: SOURCE_PROTOCOL, name: "sensor-link".into(), version: env!("CARGO_PKG_VERSION").into(), sensor: Some(id.clone()) });
            *hub = Some(h);
        }
        let h = hub.as_mut().unwrap();
        if std::mem::take(&mut first) { eprintln!("{label:?}: paired in {:.2} s (connected at {:.2}, encrypted and proven at {:.2})", started.elapsed().as_secs_f32(), connected.as_secs_f32(), proven.as_secs_f32()); h.send(&FromSource::Link { up: true }); paired(); }
        // hubd counts waves only: a number is passed over just when a packet was lost
        lost += count - last - 1;
        waves += count - last - 1 + matches!(m, Message::Wave { .. }) as u32;
        last = count;
        h.send(&for_hub(waves, age, &m));
        if told.is_none_or(|t| t.elapsed() > Duration::from_secs(3)) {
            told = Some(Instant::now());
            h.send(&FromSource::Sensor(hub_ipc::Sensor { id: id.clone(), dbm: level::dbm(label.address), sent: count, lost, ..Default::default() }));
        }
        let _ = h.receive::<hub_ipc::FromHub>(); // notices when hubd has closed
    }
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    // sensor-link --decode FILE: one 640 x 480 UYVY frame, for trying a camera and a label
    if let Some(i) = args.iter().position(|a| a == "--decode") {
        let f = std::fs::read(&args[i + 1]).expect("frame");
        let t = Instant::now();
        let c = code(&f.iter().skip(1).step_by(2).copied().collect::<Vec<_>>()).map(|c| Label::parse(&c).map_or(format!("another code, {} characters", c.len()), |l| format!("{l:?}")));
        println!("{} in {} ms", c.unwrap_or("no code".into()), t.elapsed().as_millis());
        return;
    }
    let command = args.iter().position(|a| a == "--camera").and_then(|i| args.get(i + 1).cloned()).expect("--camera COMMAND");
    let search = Duration::from_secs(args.iter().position(|a| a == "--search").map_or(180, |i| args.get(i + 1).and_then(|v| v.parse().ok()).expect("--search SECONDS")));
    let path = format!("{DIR}/{PAIR}");
    std::fs::create_dir_all(DIR).expect(DIR);
    let _ = std::fs::remove_file(&path);
    let door = UnixListener::bind(&path).expect(PAIR);
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap(); // the person at the device, not an agent
    door.set_nonblocking(true).unwrap();
    let aside = format!("{DIR}/{HANDOVER}");
    let _ = std::fs::remove_file(&aside);
    let other_hubs = UnixListener::bind(&aside).expect(HANDOVER);
    std::fs::set_permissions(&aside, std::fs::Permissions::from_mode(0o600)).unwrap();
    other_hubs.set_nonblocking(true).unwrap();
    let (mut desk, mut links) = (handover::Desk::default(), Vec::<Peer>::new());
    let count = Arc::new(AtomicU32::new(0));
    let agent = Arc::new(agent::Keeper::new());
    // `new`: the sensor whose label was just shown; the window tells how it goes
    let (mut clients, mut camera, mut sensors, mut new): (Vec<Peer>, Option<Camera>, Vec<Sensor>, Option<Label>) = (vec![], None, vec![], None);
    // `fresh`: whose label was read, and when it was paired
    let (mut tags, mut fresh, mut by_tag) = (tags::Tags::load(std::fs::read_to_string(TAGS).ok().as_deref(), Box::new(|t| keep(TAGS, t)), random, std::fs::read_to_string(TAGS_KEY).ok().as_deref()), None::<(Label, Instant)>, false);
    let mut asked = None::<(String, Instant)>; // a tag, until the server has told what it stands for
    let (radio, heard, mut ear) = match args.iter().position(|a| a == "--nearby") {
        Some(i) => { let (r, h) = first_radio(); (r, Some(h), Ear::new(args.get(i + 1).and_then(|v| v.parse().ok()).expect("--nearby DBM"))) }
        None => (nearby::off(), None, Ear::new(0)),
    };
    // a sensor nearby: asked from the server as a tag that has the sensor's address for its number, which no tag has; then the person
    let (mut near, mut offer) = (None::<(String, Instant)>, None::<Label>);
    let (mut state, mut sent, mut until) = (PairState::default(), PairState::default(), Instant::now());
    loop {
        std::thread::sleep(Duration::from_millis(if camera.is_some() { 15 } else { 50 }));
        while let Ok((c, _)) = door.accept() { if clients.len() < 4 && let Ok(mut p) = Peer::new(c) { p.send(&state); clients.push(p); } }
        let (mut found, mut shown) = (None, None);
        for r in clients.iter_mut().flat_map(|p| p.receive::<PairRequest>()).collect::<Vec<_>>() {
            if let PairRequest::Tag { uid } = r {
                // a tag that is being tied now needs no asking
                match tags.ask(&uid).filter(|_| !links.is_empty() && !tags::changes(&uid) && fresh.as_ref().is_none_or(|f| f.1.elapsed() >= TEACH)) {
                    Some(q) => { links.iter_mut().for_each(|p| p.send(&q)); asked = Some((uid, Instant::now())); }
                    None => shown = Some(uid),
                }
                continue;
            }
            if matches!(r, PairRequest::Accept) || matches!(r, PairRequest::Toggle) && state.phase == PairPhase::Near {
                if let Some(l) = offer.take() { found = Some(l); by_tag = true; }
                continue;
            }
            let open = matches!(r, PairRequest::Open) || matches!(r, PairRequest::Toggle) && !state.open;
            if matches!(r, PairRequest::Forget) { fresh = None; for s in sensors.drain(..) { ear.leave(s.label.address); s.free.store(true, Relaxed); agent.forget(&s.label.address.map(|b| format!("{b:02X}")).join(":")); } state.paired = false; }
            state.open = open;
            if !open { camera = None; }
            else if updating() { state.phase = PairPhase::Updating; until = Instant::now() + Duration::from_secs(4); }
            else if camera.is_none() {
                until = Instant::now() + LOOK;
                state.phase = PairPhase::Looking;
                camera = Camera::start(&command, count.clone()).map_err(|e| eprintln!("camera: {e}")).ok();
                if camera.is_none() { state.phase = PairPhase::NoCamera; }
            }
        }
        while let Ok((c, _)) = other_hubs.accept() { if links.len() < 2 { links.extend(Peer::new(c)); } }
        for m in links.iter_mut().flat_map(|p| p.receive::<Handover>()).collect::<Vec<_>>() {
            let held: Vec<_> = sensors.iter().filter(|s| s.held.load(Relaxed)).map(|s| s.label.clone()).collect();
            if let (Handover::TagIs { tag, sealed }, Some((uid, _))) = (&m, &asked) && let Some(ours) = tags.heard(uid, tag, sealed.as_deref()) {
                if let Some(t) = ours { links.iter_mut().for_each(|p| p.send(&t)); }
                shown = asked.take().map(|a| a.0);
                continue;
            }
            if let (Handover::TagIs { tag, sealed }, Some((id, at))) = (&m, &mut near) && let Some(ours) = tags.heard(id, tag, sealed.as_deref()) {
                if let Some(t) = ours { links.iter_mut().for_each(|p| p.send(&t)); }
                *at -= ASK; // no need to wait longer
                continue;
            }
            let (answer, gone) = desk.hear(&m, &held, random());
            if let Some(i) = gone.and_then(|a| sensors.iter().position(|s| s.label.address == a)) {
                let s = sensors.remove(i);
                eprintln!("{:?}: handed over to another hub", s.label);
                ear.leave(s.label.address); // the hubs may lie side by side
                s.free.store(true, Relaxed);
                s.moved.store(true, Relaxed); // before it is dropped, which stops it
                agent.forget(&s.label.address.map(|b| format!("{b:02X}")).join(":"));
                state.paired = sensors.iter().any(|s| s.held.load(Relaxed));
                if !state.open { state.open = true; state.phase = PairPhase::Moved; until = Instant::now() + Duration::from_secs(6); }
            }
            if let Some(a) = answer { links.iter_mut().for_each(|p| p.send(&a)); }
        }
        links.retain(|p| p.open);
        if let Some(a) = asked.take_if(|a| a.1.elapsed() > ASK) { eprintln!("tag: no answer from the server"); shown = Some(a.0); }
        if let Some(uid) = shown {
            let known = tags.find(&uid);
            let teach = fresh.take_if(|(_, t)| t.elapsed() < TEACH).filter(|(l, _)| known.as_ref() != Some(l));
            state.open = true;
            camera = None;
            until = Instant::now() + Duration::from_secs(4);
            state.phase = match (teach, known) {
                _ if tags::changes(&uid) => PairPhase::TagChanges,
                (Some((l, _)), _) => match tags.learn(&uid, &l) { Ok(()) => { eprintln!("{l:?}: a tag stands for it now"); if let Some(t) = tags.tie(&uid) { links.iter_mut().for_each(|p| p.send(&t)); } PairPhase::TagTied } Err(e) => { eprintln!("tag: {e}"); PairPhase::TagUnknown } },
                (None, Some(l)) if sensors.iter().any(|s| s.label.address == l.address && s.up.load(Relaxed)) => { if let Some(t) = tags.tie(&uid) { links.iter_mut().for_each(|p| p.send(&t)); } PairPhase::Already }
                (None, Some(l)) => { found = Some(l); by_tag = true; PairPhase::Connecting }
                (None, None) => PairPhase::TagUnknown,
            };
        }
        for (a, dbm) in heard.iter().flat_map(|h| h.try_iter()) {
            if !ear.hear(a, dbm, Instant::now()) || state.open || asked.is_some() || near.is_some() || sensors.iter().any(|s| s.label.address == a) { continue; }
            let id = handover::text(&a);
            eprintln!("Label {id}: nearby, {dbm} dBm");
            match tags.ask(&id).filter(|_| !links.is_empty()) {
                Some(q) => { links.iter_mut().for_each(|p| p.send(&q)); near = Some((id, Instant::now())); }
                None => near = Some((id, Instant::now() - ASK)),
            }
        }
        if let Some((id, _)) = near.take_if(|n| n.1.elapsed() >= ASK) && !state.open {
            match tags.find(&id) {
                Some(l) => { (state.open, state.phase, state.sensor) = (true, PairPhase::Near, id[8..].into()); offer = Some(l); until = Instant::now() + Duration::from_secs(10); }
                None => eprintln!("Label {id}: never paired here, its label is needed"),
            }
        }
        let mut ended = false;
        if let Some(c) = &camera { for s in c.seen.try_iter() { match s { Seen::Frame => {} Seen::Ended => ended = true, Seen::Code(t) => match Label::parse(&t) { Some(l) => { found = Some(l); by_tag = false; } None => state.phase = PairPhase::OtherCode } } } }
        if ended { camera = None; state.phase = PairPhase::NoCamera; until = Instant::now() + Duration::from_secs(4); }
        // the label was read in time, but the hub is about to be started again: the sensor would be cut off at once
        if found.is_some() && updating() { (found, camera) = (None, None); (state.open, state.phase, until) = (true, PairPhase::Updating, Instant::now() + Duration::from_secs(4)); }
        if let Some(l) = found {
            camera = None;
            sensors.retain(|s| s.label.address != l.address);
            if sensors.len() == MOST { state.phase = PairPhase::Full; until = Instant::now() + Duration::from_secs(5); }
            else { state.phase = PairPhase::Connecting; new = Some(l.clone()); let m = desk.ask(&l, random()); links.iter_mut().for_each(|p| p.send(&m)); sensors.push(Sensor::start(l, agent.clone(), radio.clone(), search)); until = Instant::now() + Duration::from_secs(30); }
        }
        sensors.retain(|s| s.events.try_iter().all(|e| {
            let shown = new.as_ref().is_some_and(|n| n.address == s.label.address) && state.phase == PairPhase::Connecting;
            let (phase, seconds, stays) = match e { Event::Paired => { state.paired = true; if shown && !by_tag { fresh = Some((s.label.clone(), Instant::now())); } (PairPhase::Paired, 2, true) } Event::Refused => (PairPhase::Refused, 5, false), Event::NotFound => (PairPhase::NotFound, 5, false), Event::GivenUp => return false };
            // for finding it nearby, here and at the other hubs
            if phase == PairPhase::Paired && heard.is_some() {
                let id = handover::text(&s.label.address);
                if tags.find(&id).as_ref() != Some(&s.label) && let Err(e) = tags.learn(&id, &s.label) { eprintln!("{:?}: {e}", s.label); }
                if let Some(t) = tags.tie(&id) { links.iter_mut().for_each(|p| p.send(&t)); }
            }
            if shown { state.phase = phase; until = Instant::now() + Duration::from_secs(seconds); }
            stays
        }));
        if state.open && Instant::now() > until { state.open = false; camera = None; }
        if !state.open && camera.is_none() && state.phase != PairPhase::Connecting { state.phase = PairPhase::Closed; }
        if state.phase != PairPhase::Near { offer = None; }
        state.frame = count.load(Relaxed);
        if state != sent { sent = state.clone(); clients.iter_mut().for_each(|p| p.send(&state)); }
        clients.retain(|p| p.open);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn preview_is_the_middle_of_the_picture() {
        // grey, with a white mark at the upper left corner of what is shown
        let mut yuv = [128, 60].repeat(W * H);
        for y in 30..40 { for x in 84..94 { yuv[(y * W + x) * 2 + 1] = 250; } }
        let mut rgb = vec![0; PREVIEW_W * PREVIEW_H * 3];
        preview(&yuv, &mut rgb);
        let at = |x: usize, y: usize| rgb[(y * PREVIEW_W + x) * 3..][..3].to_vec();
        assert_eq!([at(0, 0), at(9, 9), at(10, 0), at(0, 10), at(PREVIEW_W - 1, PREVIEW_H - 1)], [vec![250; 3], vec![250; 3], vec![60; 3], vec![60; 3], vec![60; 3]]);
    }
    #[test] fn ties_are_for_root_only_and_replace_the_old_ones() {
        let d = std::env::temp_dir().join(format!("tags-{}", std::process::id())); let p = d.join("tags.json");
        for x in ["one", "two"] { keep(p.to_str().unwrap(), x).unwrap(); assert_eq!(std::fs::read_to_string(&p).unwrap(), x); }
        assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
        std::fs::remove_dir_all(d).unwrap();
    }
}
