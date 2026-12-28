// SPDX-License-Identifier: Apache-2.0
//! sensor-link --camera COMMAND [--torch COMMAND]
//! A person asks for a new sensor on the screen or with the board's button; the camera is on until the QR code of a
//! sensor's label is read, or a minute has passed. The sensor is then paired and its measurements go to hubd.
//! The label's key is only in this program's memory: after a restart the label is shown again. The exception is a label that an NFC
//! tag stands for (`tags.rs`): that one is on the disk, and showing the tag pairs its sensor without the camera.
//!
//! COMMAND is the board's own: it writes 640 x 480 UYVY frames to its standard output until it is stopped.
//! The one of `--torch` lights the board's lamp beside the camera: it is run with `on` or `off` after it, and the screen then has
//! a button for it while the camera looks. The lamp goes out with the camera.
mod att;
mod beacon;
mod level;
mod nearby;
use att::{Link, Refusal};
use pairing::{air::Air, for_hub, give::{Gift, Giver}, handover, near::Ear, program::{Do, Programs, Upload, Went}, tags};
use hub_ipc::{DIR, Firmware, FromSource, HANDOVER, Handover, NotTaken, PAIR, PREVIEW, PREVIEW_H, PREVIEW_W, PairPhase, PairRequest, PairState, Peer, Remote, SOURCE_PROTOCOL, server};
use sensor_proto::{Label, Message, Session, air::{AboutHub, Heard, Hub}};
use std::{io::{Read, Write}, os::unix::{fs::{OpenOptionsExt, PermissionsExt}, net::UnixListener, process::CommandExt}, process::{Child, Command, Stdio}, sync::{Arc, Mutex, atomic::{AtomicBool, AtomicU32, Ordering::Relaxed}, mpsc}, time::{Duration, Instant}};

const W: usize = 640;
const H: usize = 480;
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
/// The key of those whose programs sensors get, the same as for the board's own updates.
const PUBLIC: &str = "/etc/imxcraft/update.pub";
/// A sensor that starts a new program is silent for some seconds. Only after this is it a broken link.
const CHANGE: Duration = Duration::from_secs(10);
/// What people call this hub, on the screens of others; one line.
const NAME: &str = "/etc/imxcraft/name";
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

/// The board's lamp beside the camera: a command that is given `on` or `off`. The commands run aside, one at a time and in
/// order, so that one that hangs holds up nothing here.
struct Torch { orders: mpsc::Sender<bool>, on: bool }
impl Torch {
    fn new(command: String) -> Torch {
        let (orders, todo) = mpsc::channel::<bool>();
        std::thread::spawn(move || for on in todo {
            let word = if on { "on" } else { "off" };
            match Command::new("/bin/sh").args(["-c", &format!("{command} {word}")]).status() { Ok(s) if s.success() => {} r => eprintln!("torch {word}: {r:?}") }
        });
        let _ = orders.send(false); // a start that ended badly may have left it burning
        Torch { orders, on: false }
    }
    fn set(&mut self, on: bool) { if on != self.on { self.on = on; let _ = self.orders.send(on); } }
}

/// A signed program from the server. Its names are plain: `Programs` asks for no others.
fn fetch(target: &str, version: &str) -> std::io::Result<Vec<u8>> {
    let (url, token) = server::settings(&std::fs::read_to_string(server::SETTINGS)?).ok_or_else(|| std::io::Error::other("no server"))?;
    server::get(&format!("{url}?firmware={target}&version={version}"), &token)
}
/// For all to read, whole or not at all.
fn tell<T: serde::Serialize>(path: &str, what: &T) { let part = format!("{path}.part"); let _ = std::fs::write(&part, serde_json::to_vec(what).expect("plain data")).and_then(|_| std::fs::rename(&part, path)); }
/// Names of services, with spaces or lines between them.
const LOG_ALSO: &str = "/etc/imxcraft/log-units";
fn percent() -> Option<u8> { let b: hub_ipc::Battery = serde_json::from_slice(&std::fs::read(hub_ipc::BATTERY).ok()?).ok()?; Some(b.percent) }
/// The last lines of this project's own programs, and of the board's own services that are named in [`LOG_ALSO`].
fn log() -> Vec<String> {
    let mut c = Command::new("journalctl");
    c.args(["-n", "250", "--no-pager", "-o", "short-iso"]);
    for u in ["hubd", "sensor-link", "monitor-ui", "hub-link", "imxcraft-update"] { c.args(["-u", u]); }
    for u in std::fs::read_to_string(LOG_ALSO).unwrap_or_default().split_whitespace().filter(|u| !u.starts_with('-')) { c.args(["-u", u]); }
    // a line has to fit in a message
    c.output().map(|o| String::from_utf8_lossy(&o.stdout).lines().map(|l| l.chars().filter(|c| !c.is_control()).take(300).collect()).collect()).unwrap_or_default()
}
/// The board's screen shows it for a moment.
fn show(text: &str) { let _ = std::fs::write(hub_ipc::NOTICE, text); }
/// Yes to the update that is offered. The updater looks itself that no sensor is paired.
fn update_now() -> bool {
    let Some(u) = hub_ipc::update(hub_ipc::UPDATE).filter(|u| u.phase == hub_ipc::UpdatePhase::Available) else { return false };
    let part = format!("{}.part", hub_ipc::UPDATE_DO);
    std::fs::write(&part, serde_json::to_vec(&hub_ipc::UpdateDo::Go { number: u.number }).expect("plain data")).and_then(|_| std::fs::rename(&part, hub_ipc::UPDATE_DO)).is_ok()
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

enum Event { Paired, Refused, NotFound, GivenUp, /// What the sensor said of its program.
    Runs { back: bool, name: String }, Moves(Went) }
/// From the server, through hub-link.
#[derive(serde::Deserialize)]
#[serde(untagged)]
enum Word { Program(Firmware), Handover(Handover), Remote(Remote) }
/// The sensor's program, from its thread's side.
struct Program { tell: mpsc::Sender<Event>, /// A file to send.
    file: Arc<Mutex<Option<Vec<u8>>>>, ran: Option<String>, /// It said that it starts a new one.
    changing: Option<Instant> }
/// One paired sensor, kept until dropped: a link that breaks is made again with the same label, for `search` at most.
type Lent = Arc<Mutex<Option<Instant>>>;
struct Sensor { label: Label, stop: Arc<AtomicBool>, up: Arc<AtomicBool>, /// Has been paired here, and is ours until let go.
    held: Arc<AtomicBool>, /// hubd is told that it was let go, here or to another hub: not lost.
    moved: Arc<AtomicBool>, /// Let go so that another hub may have it at once.
    free: Arc<AtomicBool>, /// Another hub is trying to get it; until it says that it has, the sensor is ours to look after.
    lent: Lent, events: mpsc::Receiver<Event>, file: Arc<Mutex<Option<Vec<u8>>>> }
impl Sensor {
    fn start(label: Label, radio: Arc<nearby::Radio>, search: Duration, me: Hub) -> Sensor {
        let (stop, (tell, events)) = (Arc::new(AtomicBool::new(false)), mpsc::channel());
        let (over, l) = (stop.clone(), label.clone());
        let on = Arc::new(AtomicBool::new(false)); let up_now = on.clone();
        let (held, moved) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false))); let (ours, went) = (held.clone(), moved.clone());
        let free = Arc::new(AtomicBool::new(false)); let freed = free.clone();
        let lent = Lent::default(); let away = lent.clone();
        let file = Arc::new(Mutex::new(None)); let mut program = Program { tell: tell.clone(), file: file.clone(), ran: None, changing: None };
        std::thread::spawn(move || {
            let (label, mut hub, mut known, mut heard, mut owed) = (l, None::<Peer>, false, Instant::now(), false);
            let name = label.address.map(|b| format!("{b:02X}")).join(":");
            let part = || {
                if !level::disconnect(label.address) { eprintln!("{label:?}: had no link to end"); }
                let _ = Command::new("bluetoothctl").args(["remove", &name]).stdout(Stdio::null()).stderr(Stdio::null()).status();
            };
            let mut parted = false;
            while !over.load(Relaxed) {
                let since = *away.lock().unwrap();
                if let Some(t) = since {
                    if t.elapsed() < handover::LENT { if !std::mem::replace(&mut parted, true) { part(); } std::thread::sleep(Duration::from_millis(50)); continue; }
                    eprintln!("{label:?}: the other hub did not get it, looked for again");
                    *away.lock().unwrap() = None;
                    (parted, heard) = (false, Instant::now());
                    if let Some(h) = &mut hub { h.send(&FromSource::Link { up: false }); }
                }
                let left = if known { search.saturating_sub(heard.elapsed()) } else { LIMIT };
                // while it changes its program a try is no longer than what is left of the silence it is allowed
                let left = if owed { left.min(CHANGE.saturating_sub(heard.elapsed())) } else { left };
                let mut up = false;
                let r = session(&label, &me, &radio, &over, &away, &mut hub, left.clamp(Duration::from_secs(1), LIMIT), &mut program, || { up = true; on.store(true, Relaxed); ours.store(true, Relaxed); let _ = tell.send(Event::Paired); });
                on.store(false, Relaxed);
                if over.load(Relaxed) { break; }
                if away.lock().unwrap().is_some() { if up { (known, heard) = (true, Instant::now()); } continue; }
                eprintln!("{label:?}: {}", match &r { Ok(()) => "silent".into(), Err(e) => e.to_string() });
                if up { known = true; heard = Instant::now(); }
                owed = known && program.changing.is_some_and(|t| t.elapsed() < CHANGE);
                if !owed { program.changing = None; if let Some(h) = &mut hub { h.send(&FromSource::Link { up: false }); } }
                if !known { let _ = tell.send(if matches!(r, Err(Refusal::Code(_))) { Event::Refused } else { Event::NotFound }); break; }
                if heard.elapsed() >= search {
                    eprintln!("{label:?}: not found in {} s, given up", search.as_secs());
                    if let Some(h) = &mut hub { h.send(&FromSource::GivenUp); }
                    let _ = tell.send(Event::GivenUp);
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            if over.load(Relaxed) && went.load(Relaxed) && let Some(h) = &mut hub { h.send(&FromSource::LetGo); }
            if freed.load(Relaxed) && !parted { part(); }
        });
        Sensor { label, stop, up: up_now, held, moved, free, lent, events, file }
    }
}
impl Drop for Sensor { fn drop(&mut self) { self.stop.store(true, Relaxed); } }

/// The kernel's own 30 to 50 ms between two radio moments makes the dozen messages of a pairing slow, and every measurement
/// wait. Set each time: a radio that has been started again has its defaults back. In units of 1.25 ms, 15 to 20 ms.
fn short_interval() { for (n, v) in [("min", "12"), ("max", "16")] { let _ = std::fs::write(format!("/sys/kernel/debug/bluetooth/hci0/conn_{n}_interval"), v); } }
/// At start-up the board's Bluetooth may come some seconds after us.
fn first_radio() -> (std::sync::Arc<nearby::Radio>, std::sync::mpsc::Receiver<nearby::Report>) {
    let start = Instant::now();
    loop { match nearby::listen() { Ok(r) => return r, Err(_) if start.elapsed() < Duration::from_secs(60) => std::thread::sleep(Duration::from_millis(200)), Err(e) => panic!("Bluetooth: {e}") } }
}

fn session(label: &Label, me: &Hub, radio: &nearby::Radio, over: &AtomicBool, lent: &Lent, hub: &mut Option<Peer>, limit: Duration, program: &mut Program, mut paired: impl FnMut()) -> Result<(), Refusal> {
    let started = Instant::now();
    let id = label.address.map(|b| format!("{b:02X}")).concat();
    short_interval();
    let away = || over.load(Relaxed) || lent.lock().unwrap().is_some();
    let mut link = Link::connect(label.address, limit, radio, away)?;
    if away() { return Ok(()); }
    let connected = started.elapsed();
    link.mtu()?;
    let [hello, proof, data] = link.find([sensor_proto::SESSION, sensor_proto::PROOF, sensor_proto::DATA])?;
    let theirs = link.read(hello)?;
    let Some((&sensor_proto::VERSION, theirs)) = theirs.split_first() else { return Err(std::io::Error::other("another protocol version").into()) };
    let (mine, theirs) = (random(), theirs.try_into().map_err(|_| std::io::Error::other("short number"))?);
    let mut s = Session::sealed(&label.key, &theirs, &mine);
    link.write(data + 1, &[1, 0])?; // notifications on; the configuration follows its value in our sensors
    link.write(proof, &s.proof(&mine))?;
    let proven = started.elapsed();
    let (mut first, mut last, mut waves) = (true, 0, 0u32);
    let (mut lost, mut told) = (0, None::<Instant>);
    let (mut stopped, mut upload, mut anew) = (None::<Instant>, None::<Upload>, false);
    program.file.lock().unwrap().take(); // meant for the link that broke: it is asked for again when the sensor has said what it runs
    // what is on its way when the sensor is let go still comes to us: no other hub will get it
    while stopped.is_none_or(|t| t.elapsed() < Duration::from_millis(400)) {
        if stopped.is_none() && away() { link.write(proof, &s.stop())?; stopped = Some(Instant::now()); }
        // some twelve packets a second: two seconds without one is a lost link
        let Some((h, p)) = link.note(Duration::from_millis(if stopped.is_some() { 60 } else { 2_000 }))? else { return Ok(()) };
        if stopped.is_none() {
            if let Some(f) = program.file.lock().unwrap().take() { upload = Some(Upload::new(f)); }
            // a write at a time, between measurements
            if let Some(u) = &mut upload && let Some(w) = u.next(&s, Instant::now()) { link.write(proof, &w)?; u.written(); }
        }
        if h != data { continue; }
        // only now is it known that the sensor has the key too
        let Some((count, age, m)) = s.open(&p) else { eprintln!("{label:?}: a packet that is not the sensor's"); continue };
        match &m {
            Message::Runs { back, name } => { program.changing = None; upload = None; anew |= program.ran.replace(name.to_string()).is_some_and(|r| r != name.as_str()); let _ = program.tell.send(Event::Runs { back: *back, name: name.to_string() }); }
            Message::Image { state, done } => if let Some(went) = upload.as_mut().map(|u| u.heard(*state, *done)) {
                if went == Went::Starts { program.changing = Some(Instant::now()); }
                if !matches!(went, Went::On(..)) { upload = None; }
                let _ = program.tell.send(Event::Moves(went));
            },
            _ => {}
        }
        if hub.as_ref().is_none_or(|h| !h.open) {
            // the person let the sensor go and hubd has closed: to come again now would make it a sensor that is lost, and an alarm
            if stopped.is_some() { continue; }
            // hubd was started again; had the person let the sensor go, `over` would be set in a moment
            if hub.take().is_some() { std::thread::sleep(Duration::from_millis(300)); continue; }
            let Ok(mut h) = Peer::connect("source.sock") else { continue };
            h.send(&FromSource::Hello { protocol: SOURCE_PROTOCOL, name: "sensor-link".into(), version: env!("CARGO_PKG_VERSION").into(), sensor: Some(id.clone()), firmware: None });
            *hub = Some(h);
        }
        let h = hub.as_mut().unwrap();
        if std::mem::take(&mut first) { eprintln!("{label:?}: paired in {:.2} s (connected at {:.2}, proven at {:.2})", started.elapsed().as_secs_f32(), connected.as_secs_f32(), proven.as_secs_f32()); h.send(&FromSource::Link { up: true }); paired();
            // the sensor then tells others whose it is; one that does not take the word is as good
            match link.write(proof, &s.hub_is(me)) { Err(Refusal::Broken(e)) => return Err(e.into()), _ => {} } }
        if std::mem::take(&mut anew) { h.send(&FromSource::Anew); }
        // hubd counts waves only: a number is passed over just when a packet was lost
        lost += count - last - 1;
        waves += count - last - 1 + matches!(m, Message::Wave { .. }) as u32;
        last = count;
        if let Some(f) = for_hub(waves, age, &m) { h.send(&f); }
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
    let mut torch = args.iter().position(|a| a == "--torch").and_then(|i| args.get(i + 1)).filter(|c| !c.trim().is_empty()).map(|c| Torch::new(c.clone()));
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
    // without the key no program is given to a sensor
    let mut programs = Programs::new(std::fs::read_to_string(PUBLIC).ok().and_then(|t| { let t = t.trim(); let b = (0..32).map(|i| u8::from_str_radix(t.get(2 * i..2 * i + 2)?, 16).ok()).collect::<Option<Vec<_>>>()?; b.try_into().ok() }));
    let (fetched, files) = mpsc::channel::<(String, String, Option<Vec<u8>>)>();
    let mut has_program = Vec::<String>::new();
    let (mut desk, mut links) = (handover::Desk::default(), Vec::<Peer>::new());
    let count = Arc::new(AtomicU32::new(0));
    // `new`: the sensor whose label was just shown; the window tells how it goes
    let (mut clients, mut camera, mut sensors, mut new): (Vec<Peer>, Option<Camera>, Vec<Sensor>, Option<Label>) = (vec![], None, vec![], None);
    // `fresh`: whose label was read, and when it was paired
    let (mut tags, mut fresh, mut by_tag) = (tags::Tags::load(std::fs::read_to_string(TAGS).ok().as_deref(), Box::new(|t| keep(TAGS, t)), random, std::fs::read_to_string(TAGS_KEY).ok().as_deref()), None::<(Label, Instant)>, false);
    let logged = mpsc::channel::<Remote>();
    let (mut asked_afar, mut afar) = (Vec::<PairRequest>::new(), pairing::remote::Afar::default());
    // all sensors to another hub, and one that another hub gives
    let (mut giver, mut gift) = (None::<Giver>, None::<Gift>);
    let mut asked = None::<(String, Instant)>; // a tag, until the server has told what it stands for
    if args.iter().any(|a| a == "--own-radio") { beacon::start(Duration::from_secs(60)); }
    let (radio, heard, mut ear) = match args.iter().position(|a| a == "--nearby") {
        Some(i) => { let (r, h) = first_radio(); (r, Some(h), Ear::new(args.get(i + 1).and_then(|v| v.parse().ok()).expect("--nearby DBM"))) }
        None => (nearby::off(), None, Ear::new(0)),
    };
    // who is around, and what this hub tells the others
    let me = beacon::me().unwrap_or_default();
    let name = std::fs::read_to_string(NAME).ok().map(|n| AboutHub::name(&n)).filter(|n| !n.is_empty()).unwrap_or_else(|| AboutHub::name(&format!("hub {}", pairing::air::hub_text(&me))));
    let (mut air, mut beacon, mut looked) = (Air::new(me, &name), beacon::Beacon::default(), Instant::now());
    // a sensor nearby: asked from the server as a tag that has the sensor's address for its number, which no tag has; then the person
    let (mut near, mut offer) = (None::<(String, Instant)>, None::<Label>);
    let (mut state, mut sent, mut until) = (PairState::default(), PairState::default(), Instant::now());
    loop {
        std::thread::sleep(Duration::from_millis(if camera.is_some() { 15 } else { 50 }));
        while let Ok((c, _)) = door.accept() { if clients.len() < 4 && let Ok(mut p) = Peer::new(c) { p.send(&state); clients.push(p); } }
        let (mut found, mut shown) = (None, None);
        for r in clients.iter_mut().flat_map(|p| p.receive::<PairRequest>()).chain(asked_afar.drain(..)).collect::<Vec<_>>() {
            if let PairRequest::Tag { uid } = r {
                // a tag that is being tied now needs no asking
                match tags.ask(&uid).filter(|_| !links.is_empty() && !tags::changes(&uid) && fresh.as_ref().is_none_or(|f| f.1.elapsed() >= TEACH)) {
                    Some(q) => { links.iter_mut().for_each(|p| p.send(&q)); asked = Some((uid, Instant::now())); }
                    None => shown = Some(uid),
                }
                continue;
            }
            if let PairRequest::Torch { on } = r { if let Some(t) = &mut torch { t.set(on && camera.is_some()); } continue; }
            if giver.is_some() { continue; } // it is soon over
            if let PairRequest::Give { to } = &r {
                let hub = air.view(&[], Instant::now()).into_iter().find(|a| !a.sensor && a.id == *to && a.heard_s < 20);
                let up: Vec<_> = sensors.iter().filter(|s| s.up.load(Relaxed) && s.lent.lock().unwrap().is_none()).map(|s| s.label.clone()).collect();
                if let (Some(h), Some(to), false, false) = (hub, handover::bytes(to), up.is_empty(), updating()) {
                    camera = None;
                    giver = Some(Giver::new(to, if h.name.is_empty() { &h.id } else { &h.name }, &name, up));
                }
                continue;
            }
            if matches!(r, PairRequest::Beside) { // NFC or the strength of its advertisement
                let hub = air.view(&[], Instant::now()).into_iter().filter(|a| !a.sensor && a.heard_s < 5 && matches!(a.distance, hub_ipc::Distance::Here | hub_ipc::Distance::Near)).max_by_key(|a| a.dbm);
                let up = sensors.iter().filter(|s| s.up.load(Relaxed)).count();
                let Some(h) = hub else { eprintln!("a hub is held against this one, but none is heard near"); continue };
                let called = if h.name.is_empty() { h.id.clone() } else { h.name.clone() };
                eprintln!("held against {called}, {} dBm", h.dbm);
                if state.open { continue; }
                if up == 0 { show(&format!("✓ {called}")); }
                else { (state.open, state.phase, state.hub, state.sensor, until) = (true, PairPhase::Beside, called, h.id, Instant::now() + Duration::from_secs(1)); }
                continue;
            }
            if matches!(r, PairRequest::Accept) || matches!(r, PairRequest::Toggle) && state.phase == PairPhase::Near {
                if let Some(l) = offer.take() { found = Some(l); by_tag = true; }
                continue;
            }
            let open = matches!(r, PairRequest::Open) || matches!(r, PairRequest::Toggle) && !state.open;
            if matches!(r, PairRequest::Forget) { fresh = None; for s in sensors.drain(..) { ear.leave(s.label.address); s.free.store(true, Relaxed); s.moved.store(true, Relaxed); } state.paired = false; }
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
        while let Ok((c, _)) = other_hubs.accept() { if links.len() < 2 { links.extend(Peer::new(c)); programs.again(); } }
        for m in links.iter_mut().flat_map(|p| p.receive::<Word>()).collect::<Vec<_>>() {
            let m = match m {
                // the board itself is about to start again: a sensor's program waits for a better moment
                Word::Program(f) => { if programs.hear(&f, Instant::now()) && updating() && let Firmware::FirmwareSet { sensor, .. } = &f { programs.failed(sensor); } continue }
                Word::Handover(m) => m,
                Word::Remote(Remote::RemoteDo { id, what, sensor }) => {
                    use hub_ipc::{RemotePhase as P, RemoteWhat as W};
                    let at = sensors.iter().position(|s| Some(handover::text(&s.label.address)) == sensor);
                    let phase = match what {
                        _ if !std::path::Path::new(hub_ipc::REMOTE).exists() => Some(P::No),
                        W::Show => { show(&format!("Etäkäyttö / Remote: {name}")); Some(P::Done) }
                        W::Log => { let to = logged.0.clone(); std::thread::spawn(move || { for line in log() { let _ = to.send(Remote::RemoteLog { id, line }); } let _ = to.send(Remote::RemoteIs { id, phase: P::Done }); }); None }
                        W::Close => { asked_afar.push(PairRequest::Close); Some(P::Done) }
                        _ if updating() => Some(P::Updating),
                        // as a tag that has the sensor's address for its number; it is not to be tied to the label read a moment ago
                        W::Pair => match sensor.filter(|s| s.len() == 12 && s.bytes().all(|b| b.is_ascii_hexdigit())) { Some(uid) => { fresh = None; asked_afar.push(PairRequest::Tag { uid }); afar.begins(id); None } None => Some(P::Unknown) },
                        W::Camera => { asked_afar.push(PairRequest::Open); afar.begins(id); None }
                        W::Release => match at { None => Some(P::NotFound), Some(i) => {
                            let s = sensors.remove(i);
                            eprintln!("{:?}: let go from afar", s.label);
                            ear.leave(s.label.address); s.free.store(true, Relaxed); s.moved.store(true, Relaxed);
                            state.paired = sensors.iter().any(|s| s.held.load(Relaxed));
                            show(&format!("Etäkäyttö / Remote: {} irrotettu / let go", &handover::text(&s.label.address)[8..])); Some(P::Done)
                        } },
                        W::Update => Some(if sensors.is_empty() && update_now() { P::Done } else { P::No }),
                        W::Restart => { show("Etäkäyttö / Remote: uudelleenkäynnistys / restart"); eprintln!("the board starts again, asked from afar"); std::thread::spawn(|| { std::thread::sleep(Duration::from_millis(1_500)); let _ = Command::new("systemctl").arg("reboot").status(); }); Some(P::Done) }
                    };
                    if let Some(phase) = phase { links.iter_mut().for_each(|p| p.send(&Remote::RemoteIs { id, phase })); }
                    continue
                }
                Word::Remote(_) => continue,
            };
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
            if let Some(g) = Gift::offered(&m, me) {
                let why = if updating() { Some(NotTaken::Updating) } else if sensors.iter().any(|s| handover::text(&s.label.address) == g.sensor) { continue }
                    else if sensors.len() >= MOST { Some(NotTaken::Full) } else if camera.is_some() || asked.is_some() || giver.is_some() || gift.as_ref().is_some_and(|g| !g.old()) || state.phase == PairPhase::Connecting { Some(NotTaken::Busy) } else { None };
                if let Some(why) = why { links.iter_mut().for_each(|p| p.send(&g.not_taken(why))); continue; }
                eprintln!("Label {}: given by {}", g.sensor, g.hub);
                fresh = None; // the sensor's own address is not a tag to be tied
                match tags.ask(&g.sensor) { Some(q) => { links.iter_mut().for_each(|p| p.send(&q)); asked = Some((g.sensor.clone(), Instant::now())); } None => shown = Some(g.sensor.clone()) }
                gift = Some(g);
                continue;
            }
            if let Some(g) = &mut giver { g.hear(&m); }
            let (answer, gone) = desk.hear(&m, &held, random());
            if let Some(handover::Move::Lend(a)) = gone && let Some(s) = sensors.iter().find(|s| s.label.address == a) {
                eprintln!("{:?}: asked for by another hub", s.label);
                ear.leave(a); // the hubs may lie side by side
                if let Some(g) = &mut giver { g.lent(a); }
                *s.lent.lock().unwrap() = Some(Instant::now());
            }
            // had it come back to us meanwhile, the word would be an old one
            if let Some(handover::Move::Go(a)) = gone && let Some(i) = sensors.iter().position(|s| s.label.address == a && (s.lent.lock().unwrap().is_some() || !s.up.load(Relaxed) || matches!(m, Handover::SensorRelease { .. }))) {
                let s = sensors.remove(i);
                eprintln!("{:?}: handed over to another hub", s.label);
                ear.leave(s.label.address);
                s.free.store(true, Relaxed);
                s.moved.store(true, Relaxed); // before it is dropped, which stops it
                state.paired = sensors.iter().any(|s| s.held.load(Relaxed));
                if let Some(g) = &mut giver { g.gone(s.label.address); }
                else if !state.open { state.open = true; state.hub = desk.to.clone(); state.phase = PairPhase::Moved; until = Instant::now() + Duration::from_secs(6); }
            }
            if let Some(a) = answer { links.iter_mut().for_each(|p| p.send(&a)); }
        }
        links.retain(|p| p.open);
        if let Some(a) = asked.take_if(|a| a.1.elapsed() > ASK) { eprintln!("tag: no answer from the server"); shown = Some(a.0); }
        if let Some(g) = gift.as_mut().filter(|g| !g.taken && Some(&g.sensor) == shown.as_ref()) {
            if tags.find(&g.sensor).is_some_and(|l| g.is_sound(&l)) { g.taken = true; }
            else { eprintln!("Label {}: its label is not known here", g.sensor); let no = g.not_taken(NotTaken::Unknown); links.iter_mut().for_each(|p| p.send(&no)); (gift, shown) = (None, None); }
        }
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
        for (a, what, dbm) in heard.iter().flat_map(|h| h.try_iter()) {
            let sensor = matches!(what, Heard::Sensor(_));
            air.hear(&handover::text(&a), what, dbm, Instant::now());
            if !sensor {
                // who has the sensors begins; an empty hub asks nothing
                if air.beside(Instant::now()).is_some() && !state.open && sensors.iter().any(|s| s.up.load(Relaxed)) { asked_afar.push(PairRequest::Beside); }
                continue;
            }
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
        if heard.is_some() && looked.elapsed() >= Duration::from_secs(1) {
            looked = Instant::now();
            let mine: Vec<String> = sensors.iter().filter(|s| s.held.load(Relaxed)).map(|s| handover::text(&s.label.address)).collect();
            tell(hub_ipc::AROUND, &air.view(&mine, looked));
            beacon.say(&AboutHub { id: me, sensors: mine.len() as u8, battery: percent(), name: name.clone() });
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
            else { state.phase = PairPhase::Connecting; new = Some(l.clone()); state.hub = gift.as_ref().filter(|g| g.taken).map(|g| g.hub.clone()).unwrap_or_default(); let m = desk.ask(&l, &name, random()); links.iter_mut().for_each(|p| p.send(&m)); sensors.push(Sensor::start(l, radio.clone(), search, me)); until = Instant::now() + Duration::from_secs(30); }
        }
        sensors.retain(|s| s.events.try_iter().all(|e| {
            let shown = new.as_ref().is_some_and(|n| n.address == s.label.address) && state.phase == PairPhase::Connecting;
            let (phase, seconds, stays) = match e { Event::Paired => { state.paired = true; if shown && !by_tag { fresh = Some((s.label.clone(), Instant::now())); } (PairPhase::Paired, 2, true) } Event::Refused => (PairPhase::Refused, 5, false), Event::NotFound => (PairPhase::NotFound, 5, false), Event::GivenUp => return false,
                Event::Runs { back, name } => { if let Some((target, version)) = name.split_once(' ') { let id = handover::text(&s.label.address); programs.runs(&id, target, version, back, false); if !has_program.contains(&id) { has_program.push(id); } } return true }
                Event::Moves(w) => { let id = handover::text(&s.label.address); match w { Went::On(done, all) => programs.progress(&id, done, all), Went::Starts => programs.starts(&id, Instant::now()), Went::No => programs.failed(&id) } return true } };
            if phase == PairPhase::Paired && let Some(m) = desk.taken(&s.label) { links.iter_mut().for_each(|p| p.send(&m)); }
            if let Some(g) = gift.take_if(|g| g.taken && g.sensor == handover::text(&s.label.address)) && phase != PairPhase::Paired { let no = g.not_taken(NotTaken::NotFound); links.iter_mut().for_each(|p| p.send(&no)); }
            // for finding it nearby, here and at the other hubs
            if phase == PairPhase::Paired && heard.is_some() {
                let id = handover::text(&s.label.address);
                if tags.find(&id).as_ref() != Some(&s.label) && let Err(e) = tags.learn(&id, &s.label) { eprintln!("{:?}: {e}", s.label); }
                if let Some(t) = tags.tie(&id) { links.iter_mut().for_each(|p| p.send(&t)); }
            }
            if shown { state.phase = phase; until = Instant::now() + Duration::from_secs(seconds); }
            stays
        }));
        has_program.retain(|id| { let here = sensors.iter().any(|s| handover::text(&s.label.address) == *id); if !here { programs.gone(id); } here });
        for (target, version, file) in files.try_iter() { programs.file(&target, &version, file, Instant::now()); }
        programs.tick(Instant::now());
        for d in std::mem::take(&mut programs.todo) { match d {
            Do::Fetch { target, version } => { let tell = fetched.clone(); std::thread::spawn(move || { let f = fetch(&target, &version).map_err(|e| eprintln!("program {target} {version}: {e}")).ok(); let _ = tell.send((target, version, f)); }); }
            Do::Send { sensor, file } => match sensors.iter().find(|s| handover::text(&s.label.address) == sensor) { Some(s) => { eprintln!("Label {sensor}: a new program goes to it, {} bytes", file.len()); *s.file.lock().unwrap() = Some(file); } None => programs.failed(&sensor) },
        } }
        for (sensor, phase, version) in std::mem::take(&mut programs.news) { eprintln!("Label {sensor}: program {version}, {phase:?}"); }
        for m in std::mem::take(&mut programs.say) { links.iter_mut().for_each(|p| p.send(&m)); }
        if let Some(g) = &mut giver {
            if let Some(m) = g.next(random) { links.iter_mut().for_each(|p| p.send(&m)); }
            (state.open, state.phase, state.hub, state.done, state.all, until) = (true, g.phase(), g.hub.clone(), g.done, g.all, Instant::now() + Duration::from_secs(5));
            if g.over() { giver = None; }
        }
        if state.open && Instant::now() > until { state.open = false; camera = None; }
        if !state.open && camera.is_none() && state.phase != PairPhase::Connecting { state.phase = PairPhase::Closed; }
        if state.phase != PairPhase::Near { offer = None; }
        state.frame = count.load(Relaxed);
        // the lamp never outlasts the camera
        if let Some(t) = &mut torch { if camera.is_none() { t.set(false); } state.torch = Some(t.on); }
        // a few at a time: measurements go first
        for m in logged.1.try_iter().take(8) { links.iter_mut().for_each(|p| p.send(&m)); }
        if let Some(n) = afar.news(state.open, state.phase) { links.iter_mut().for_each(|p| p.send(&n)); }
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
    #[test] fn the_lamp_is_told_each_change_once_and_in_order() {
        let f = std::env::temp_dir().join(format!("torch-{}", std::process::id()));
        let mut t = Torch::new(format!("echo >> {}", f.display()));
        for on in [true, true, false, false, true] { t.set(on); }
        let want = "off\non\noff\non\n";
        for _ in 0..200 { if std::fs::read_to_string(&f).is_ok_and(|s| s.len() >= want.len()) { break; } std::thread::sleep(Duration::from_millis(10)); }
        assert_eq!(std::fs::read_to_string(&f).unwrap(), want);
        std::fs::remove_file(f).unwrap();
    }
    #[test] fn ties_are_for_root_only_and_replace_the_old_ones() {
        let d = std::env::temp_dir().join(format!("tags-{}", std::process::id())); let p = d.join("tags.json");
        for x in ["one", "two"] { keep(p.to_str().unwrap(), x).unwrap(); assert_eq!(std::fs::read_to_string(&p).unwrap(), x); }
        assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
        std::fs::remove_dir_all(d).unwrap();
    }
}
