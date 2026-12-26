// SPDX-License-Identifier: Apache-2.0
//! sensor-link --camera COMMAND
//! A person asks for a new sensor on the screen or with the board's button; the camera is on until the QR code of a
//! sensor's label is read, or a minute has passed. The sensor is then paired and its measurements go to hubd.
//! The label's key is only in this program's memory: after a restart the label is shown again.
//!
//! COMMAND is the board's own: it writes 640 x 480 UYVY frames to its standard output until it is stopped.
mod agent;
mod att;
mod level;
use att::{Link, Refusal};
use hub_ipc::{DIR, FromSource, PAIR, PREVIEW, PREVIEW_H, PREVIEW_W, PairPhase, PairRequest, PairState, Peer, SOURCE_PROTOCOL};
use sensor_proto::{Label, Message, Quantity, Session, Trace, Validity};
use std::{io::Read, os::unix::{fs::PermissionsExt, net::UnixListener, process::CommandExt}, process::{Child, Command, Stdio}, sync::{Arc, Mutex, atomic::{AtomicBool, AtomicU32, Ordering::Relaxed}, mpsc}, time::{Duration, Instant}};

const W: usize = 640;
const H: usize = 480;
const NOT_ENCRYPTED: u8 = 0x0f;
const LOOK: Duration = Duration::from_secs(60);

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

fn random() -> [u8; 16] { let mut b = [0; 16]; std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).expect("/dev/urandom"); b }

/// What came from the sensor, as hubd wants it.
fn for_hub(seq: u32, age_ms: u16, m: &Message) -> FromSource {
    let age_ms = age_ms as u64;
    match m {
        Message::Value { what, validity, milli } => FromSource::Metric {
            name: match what { Quantity::HeartRate => "HR", Quantity::SpO2 => "SpO2", Quantity::Light => "LUX" }.into(),
            value: matches!(validity, Validity::Valid | Validity::Questionable).then_some(*milli as f32 / 1_000.0),
            validity: match validity { Validity::Valid => "valid", Validity::Questionable => "questionable", Validity::Invalid => "invalid", Validity::SensorOff => "sensor_off" }.into(), age_ms },
        Message::Wave { what, period_us, samples } => FromSource::Wave { kind: match what { Trace::Ppg => "ppg", Trace::Light => "light" }.into(), age_ms, period_us: *period_us, seq, samples: samples.to_vec() },
    }
}

enum Event { Paired, Refused, NotFound, Lost }
/// One paired sensor, kept until dropped: a link that breaks is made again with the same label.
struct Sensor { stop: Arc<AtomicBool>, events: mpsc::Receiver<Event> }
impl Sensor {
    fn start(label: Label) -> Sensor {
        let (stop, (tell, events)) = (Arc::new(AtomicBool::new(false)), mpsc::channel());
        let over = stop.clone();
        std::thread::spawn(move || {
            let (mut hub, mut known): (Option<Peer>, bool) = (None, false);
            let expected = agent::Expected::default();
            let name = label.address.map(|b| format!("{b:02X}")).join(":");
            *expected.lock().unwrap() = Some(name.clone());
            let mut agent = None;
            while !over.load(Relaxed) {
                // again after bluetoothd has been restarted
                if let Err(e) = { drop(agent.take()); agent::register(expected.clone()).map(|a| agent = Some(a)) } { eprintln!("pairing agent: {e}"); }
                // the last session's pairing is of no use to the sensor, which keeps none
                let _ = Command::new("bluetoothctl").args(["remove", &name]).stdout(Stdio::null()).stderr(Stdio::null()).status();
                let r = session(&label, &over, &mut hub, || { known = true; let _ = tell.send(Event::Paired); });
                if over.load(Relaxed) { break; }
                eprintln!("{label:?}: {}", match &r { Ok(()) => "silent".into(), Err(e) => e.to_string() });
                if let Some(h) = &mut hub { h.send(&FromSource::Link { up: false }); }
                let _ = tell.send(match r { Err(Refusal::Code(_)) => Event::Refused, _ if known => Event::Lost, _ => Event::NotFound });
                if !known { break; }
                std::thread::sleep(Duration::from_millis(500));
            }
        });
        Sensor { stop, events }
    }
}
impl Drop for Sensor { fn drop(&mut self) { self.stop.store(true, Relaxed); } }

fn session(label: &Label, over: &AtomicBool, hub: &mut Option<Peer>, mut paired: impl FnMut()) -> Result<(), Refusal> {
    let started = Instant::now();
    let mut link = Link::connect(label.address, Duration::from_secs(15))?;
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
        std::thread::sleep(Duration::from_millis(100));
    }
    let (mut first, mut last, mut waves) = (true, 0, 0u32);
    let (mut lost, mut told) = (0, None::<Instant>);
    while !over.load(Relaxed) {
        // five packets a second: two seconds without one is a lost link
        let Some((h, p)) = link.note(Duration::from_secs(2))? else { return Ok(()) };
        if h != data { continue; }
        // only now is it known that the sensor has the key too
        let Some((count, age, m)) = s.open(&p) else { eprintln!("{label:?}: a packet that is not the sensor's"); continue };
        if hub.as_ref().is_none_or(|h| !h.open) {
            // hubd was started again; had the person let the sensor go, `over` would be set in a moment
            if hub.take().is_some() { std::thread::sleep(Duration::from_millis(300)); continue; }
            let Ok(mut h) = Peer::connect("source.sock") else { continue };
            h.send(&FromSource::Hello { protocol: SOURCE_PROTOCOL, name: "sensor-link".into(), version: env!("CARGO_PKG_VERSION").into() });
            *hub = Some(h);
        }
        let h = hub.as_mut().unwrap();
        if std::mem::take(&mut first) { eprintln!("{label:?}: paired in {:.1} s", started.elapsed().as_secs_f32()); h.send(&FromSource::Link { up: true }); paired(); }
        // hubd counts waves only: a number is passed over just when a packet was lost
        lost += count - last - 1;
        waves += count - last - 1 + matches!(m, Message::Wave { .. }) as u32;
        last = count;
        h.send(&for_hub(waves, age, &m));
        if told.is_none_or(|t| t.elapsed() > Duration::from_secs(3)) {
            told = Some(Instant::now());
            let id = label.address.map(|b| format!("{b:02X}")).concat();
            h.send(&FromSource::Sensor(hub_ipc::Sensor { id, dbm: level::dbm(label.address), sent: count, lost }));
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
    let path = format!("{DIR}/{PAIR}");
    std::fs::create_dir_all(DIR).expect(DIR);
    let _ = std::fs::remove_file(&path);
    let door = UnixListener::bind(&path).expect(PAIR);
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap(); // the person at the device, not an agent
    door.set_nonblocking(true).unwrap();
    let count = Arc::new(AtomicU32::new(0));
    let (mut clients, mut camera, mut sensor): (Vec<Peer>, Option<Camera>, Option<Sensor>) = (vec![], None, None);
    let (mut state, mut sent, mut until) = (PairState::default(), PairState::default(), Instant::now());
    loop {
        std::thread::sleep(Duration::from_millis(if camera.is_some() { 15 } else { 50 }));
        while let Ok((c, _)) = door.accept() { if clients.len() < 4 && let Ok(mut p) = Peer::new(c) { p.send(&state); clients.push(p); } }
        for r in clients.iter_mut().flat_map(|p| p.receive::<PairRequest>()) {
            let open = matches!(r, PairRequest::Open) || matches!(r, PairRequest::Toggle) && !state.open;
            if matches!(r, PairRequest::Forget) { sensor = None; state.paired = false; }
            state.open = open;
            if !open { camera = None; }
            else if camera.is_none() {
                until = Instant::now() + LOOK;
                state.phase = PairPhase::Looking;
                camera = Camera::start(&command, count.clone()).map_err(|e| eprintln!("camera: {e}")).ok();
                if camera.is_none() { state.phase = PairPhase::NoCamera; }
            }
        }
        let mut found = None;
        let mut ended = false;
        if let Some(c) = &camera { for s in c.seen.try_iter() { match s { Seen::Frame => {} Seen::Ended => ended = true, Seen::Code(t) => match Label::parse(&t) { Some(l) => found = Some(l), None => state.phase = PairPhase::OtherCode } } } }
        if ended { camera = None; state.phase = PairPhase::NoCamera; until = Instant::now() + Duration::from_secs(4); }
        if let Some(l) = found { camera = None; state.phase = PairPhase::Connecting; state.paired = false; sensor = Some(Sensor::start(l)); until = Instant::now() + Duration::from_secs(30); }
        if let Some(s) = &sensor { for e in s.events.try_iter() { match e {
            Event::Paired => { state.paired = true; if state.phase == PairPhase::Connecting { state.phase = PairPhase::Paired; until = Instant::now() + Duration::from_secs(2); } }
            Event::Lost => {}
            Event::Refused | Event::NotFound if state.phase == PairPhase::Connecting => { state.phase = if matches!(e, Event::Refused) { PairPhase::Refused } else { PairPhase::NotFound }; until = Instant::now() + Duration::from_secs(5); }
            _ => {}
        } } }
        if state.open && Instant::now() > until { state.open = false; camera = None; }
        if !state.open && camera.is_none() && state.phase != PairPhase::Connecting { state.phase = PairPhase::Closed; }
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
    #[test] fn a_value_without_validity_is_no_value() {
        let m = for_hub(1, 5, &Message::Value { what: Quantity::Light, validity: Validity::SensorOff, milli: 0 });
        assert_eq!(m, FromSource::Metric { name: "LUX".into(), value: None, validity: "sensor_off".into(), age_ms: 5 });
    }
}
