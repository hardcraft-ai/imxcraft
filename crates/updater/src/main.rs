// SPDX-License-Identifier: Apache-2.0
//! imxcraft-update daemon – offers what is in the inbox, installs it when the person says so, watches the new version, goes back if it does not work
//! imxcraft-update offer FILE | status | go – on the board: gives a package to the daemon; what it does; the same as the person's yes
//! imxcraft-update local [--number N] VERSION FILE… – programs from a developer's machine, into use at once
//! imxcraft-update firmware OUT PROGRAM --key FILE --target KIND --version V – a sensor's or a radio board's program, signed
//! imxcraft-update keys DIR | pack OUT --key FILE --product P --number N --version V [--notes-fi T --notes-en T] FILE… | check FILE --public FILE
//!
//! This program is not in the packages it installs: the one that is known to work judges the new ones.
mod fetch;
mod package;
mod slots;
use hub_ipc::{DIR, FromHub, Peer, State, Text, UPDATE, UPDATE_DO, Update, UpdateDo, UpdatePhase};
use package::{Manifest, bad, hex, unhex};
use slots::{After, Slots, Trial};
use std::{fs::{self, File}, io::{self, BufReader}, path::{Path, PathBuf}, process::Command, time::{Duration, Instant}};

const ROOT: &str = "/opt/imxcraft";
const INBOX: &str = "/var/lib/imxcraft/inbox";
const PUBLIC: &str = "/etc/imxcraft/update.pub";
const PRODUCT: &str = "/etc/imxcraft/product";
/// The programs are started again in this order.
const UNITS: [&str; 4] = ["hubd", "monitor-ui", "sensor-link", "hub-link"];
/// The new version has passed when everything has run this long without starting again…
const STEADY: Duration = Duration::from_secs(10);
/// …and has failed if that has not come true by now; a board that has just been started gets longer.
const LIMIT: Duration = Duration::from_secs(25);
const LIMIT_AT_START: Duration = Duration::from_secs(60);
/// A program that systemd has had to start again this often is not waited for.
const CRASHES: u32 = 3;

fn unit(name: &str, what: &str) -> String {
    Command::new("systemctl").args(["show", "--value", "-p", what, name]).output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default()
}
/// Running, and from which file.
fn runs(name: &str) -> Option<(u32, PathBuf)> { let pid = unit(name, "MainPID").parse().ok().filter(|p| *p != 0)?; Some((pid, fs::read_link(format!("/proc/{pid}/exe")).ok()?)) }

/// What the hub says of itself.
struct Hub { peer: Option<Peer>, last: Option<(State, Instant)> }
impl Hub {
    fn look(&mut self) {
        if self.peer.as_ref().is_none_or(|p| !p.open) { self.peer = Peer::connect("view.sock").ok(); }
        if let Some(p) = &mut self.peer { for m in p.receive::<FromHub>() { if let FromHub::State(s) = m { self.last = Some((s, Instant::now())); } } }
    }
    fn now(&self) -> Option<&State> { self.last.as_ref().filter(|(_, t)| t.elapsed() < Duration::from_secs(2)).map(|(s, _)| s) }
    /// Known to have no sensor. Just started, the hub does not know yet; a hub that is silent is not asked twice either.
    fn free(&self) -> bool { self.now().is_some_and(|s| s.now_ms > 10_000 && s.source != "live" && s.sensors.is_empty()) }
}

struct Daemon { slots: Slots, hub: Hub, public: Vec<u8>, product: String, units: Vec<&'static str>, wrote: Option<(Update, Instant)> }
impl Daemon {
    /// The file is renewed also when there is nothing new: an old one tells that nobody is at work.
    fn tell(&mut self, u: Option<Update>) {
        let Some(u) = u else { if self.wrote.take().is_some() || Path::new(UPDATE).exists() { let _ = fs::remove_file(UPDATE); } return };
        if self.wrote.as_ref().is_some_and(|(o, t)| *o == u && t.elapsed() < Duration::from_secs(5)) { return; }
        let part = format!("{UPDATE}.part");
        if fs::write(&part, serde_json::to_vec(&u).expect("plain data")).and_then(|_| fs::rename(&part, UPDATE)).is_ok() { self.wrote = Some((u, Instant::now())); }
    }
    /// The newest package in the inbox that is ours, for this board, and wanted.
    fn best(&self) -> Option<(PathBuf, Manifest)> {
        fs::read_dir(INBOX).ok()?.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "imxup"))
            .filter_map(|p| match File::open(&p).and_then(|f| package::open(&mut BufReader::new(f), &self.public)) { Ok(m) => Some((p, m)), Err(e) => { eprintln!("{}: {e}, removed", p.display()); let _ = fs::remove_file(&p); None } })
            .filter(|(p, m)| { let yes = m.product == self.product && self.slots.wanted(m); if !yes { eprintln!("{}: {} for {} is not wanted here, removed", p.display(), m.version, m.product); let _ = fs::remove_file(p); } yes })
            .max_by_key(|(_, m)| m.number)
    }
    fn start_units(&self) { let _ = Command::new("systemctl").arg("restart").args(&self.units).status(); }
    /// Watches a version on trial until it passes or fails.
    fn judge(&mut self, t: &Trial, restart: bool) -> io::Result<()> {
        self.tell(Some(Update { phase: UpdatePhase::Trial, number: t.number, version: t.version.clone(), ..Default::default() }));
        if restart { self.start_units(); }
        let home = fs::canonicalize(self.slots.releases().join(&t.new))?;
        let (began, mut since, mut last, mut why) = (Instant::now(), Instant::now(), vec![], String::new());
        loop {
            std::thread::sleep(Duration::from_millis(250));
            self.hub.look();
            self.tell(Some(Update { phase: UpdatePhase::Trial, number: t.number, version: t.version.clone(), ..Default::default() }));
            let now: Vec<_> = self.units.iter().map(|u| (*u, runs(u))).collect();
            let trouble = now.iter().find_map(|(u, r)| match r { None => Some(format!("{u} does not run")), Some((_, p)) if !p.starts_with(&home) => Some(format!("{u} runs from {}", p.display())), _ => None })
                .or_else(|| match self.hub.now() { None => Some("the hub is silent".into()), Some(s) if !s.screen => Some("the screen is silent".into()), _ => None });
            if trouble.is_some() || now != last { since = Instant::now(); }
            if let Some(w) = trouble { why = w; }
            last = now;
            if since.elapsed() >= STEADY { eprintln!("{}: passed after {:.0} s", t.version, began.elapsed().as_secs_f32()); return self.slots.pass(); }
            // sensor-link gives up a few times while the board starts, before Bluetooth is there
            let crashed = self.units.iter().find(|u| restart && unit(u, "NRestarts").parse().unwrap_or(0) >= CRASHES);
            if let Some(u) = crashed { why = format!("{u} starts again and again"); }
            if crashed.is_some() || began.elapsed() >= if restart { LIMIT } else { LIMIT_AT_START } {
                if why.is_empty() { why = "a program starts again and again".into(); }
                eprintln!("{}: {why}; back to the version before", t.version);
                self.slots.back(&why)?; self.start_units();
                return Ok(());
            }
        }
    }
    fn install(&mut self, path: &Path, m: &Manifest) -> io::Result<()> {
        let mut from = BufReader::new(File::open(path)?);
        // opened again: the file is checked in the same reading in which it is unpacked
        if package::open(&mut from, &self.public)? != *m { return Err(bad("the package has changed")); }
        let show = |percent| Update { phase: UpdatePhase::Installing, number: m.number, version: m.version.clone(), notes: m.notes.clone(), percent, ..Default::default() };
        self.tell(Some(show(0)));
        // The file is renewed from here, for `slots` is in use by the unpacking
        let (all, slots, mut told) = (m.size().max(1), Slots::new(ROOT), 0);
        slots.stage(from, m, |done| { let p = (done * 100 / all) as u8; if p != told { told = p; self.tell(Some(show(p))); } })?;
        // a sensor that was being paired when the person said yes
        let end = Instant::now() + Duration::from_secs(1);
        while Instant::now() < end { self.hub.look(); std::thread::sleep(Duration::from_millis(100)); }
        if !self.hub.free() { return Err(bad("a sensor came in between")); }
        let t = self.slots.switch(m)?;
        self.judge(&t, true)
    }
    fn run(&mut self) -> io::Result<()> {
        let _ = fs::remove_file(UPDATE_DO);
        let mut done = None::<Instant>;
        match self.slots.recover()? { After::GoOn(t) => { eprintln!("{} is still on trial, start {}", t.version, t.starts); self.judge(&t, false)?; } After::Back => { eprintln!("too many starts on trial: the version before is back"); self.start_units(); } After::Nothing => {} }
        let (mut best, mut looked, mut seen) = (None, None::<Instant>, None);
        let mut net = fetch::Net::new(&self.product);
        loop {
            self.hub.look();
            let stamp = fs::metadata(INBOX).and_then(|m| m.modified()).ok();
            if looked.is_none_or(|t| t.elapsed() > Duration::from_secs(60)) || stamp != seen { best = self.best(); looked = Some(Instant::now()); seen = fs::metadata(INBOX).and_then(|m| m.modified()).ok(); }
            let mut book = self.slots.book();
            if let Some(t) = &book.told && t.ok && done.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(10) { book.told = None; done = None; self.slots.write(&book)?; }
            let free = self.hub.free();
            if let Some(n) = &mut net { let here = best.as_ref().map(|(_, m): &(PathBuf, Manifest)| m.number); n.step(free, |m| m.product == self.product && Some(m.number) != here && self.slots.wanted(m), &self.public, INBOX); }
            // what waits on the server is told of only while sensors keep it from being fetched
            let far = net.as_ref().and_then(|n| n.waits()).filter(|m| !free && best.as_ref().is_none_or(|(_, b): &(PathBuf, Manifest)| b.number < m.number) && self.slots.wanted(m)).map(|m| (PathBuf::new(), m.clone()));
            let offer = far.as_ref().or(best.as_ref()).map(|(_, m)| Update { number: m.number, version: m.version.clone(), notes: m.notes.clone(), ..Default::default() });
            self.tell(match &book.told { Some(t) => Some(Update { phase: if t.ok { UpdatePhase::Done } else { UpdatePhase::RolledBack }, version: t.version.clone(), ..Default::default() }), None => offer });
            if let Ok(b) = fs::read(UPDATE_DO) {
                let _ = fs::remove_file(UPDATE_DO);
                match serde_json::from_slice(&b) {
                    Ok(UpdateDo::Seen) => { book.told = None; done = None; self.slots.write(&book)?; }
                    Ok(UpdateDo::Go { number }) => if let Some((p, m)) = best.take_if(|(_, m)| m.number == number) {
                        looked = None;
                        if !self.hub.free() { eprintln!("{}: not while a sensor is paired", m.version); continue; }
                        eprintln!("{}: installing", m.version);
                        if let Err(e) = self.install(&p, &m) {
                            eprintln!("{}: {e}", m.version);
                            // nothing was taken into use; what cannot be unpacked is not offered again
                            if self.slots.book().trial.is_none() && !e.to_string().contains("sensor") { let _ = fs::remove_file(&p); self.slots.write(&slots::Book { told: Some(slots::Told { ok: false, version: m.version.clone(), why: e.to_string() }), ..self.slots.book() })?; }
                        }
                    },
                    Err(e) => eprintln!("{UPDATE_DO}: {e}"),
                }
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }
}

/// `--name value` pairs out of the arguments; the rest stays.
fn take(args: &mut Vec<String>, name: &str) -> Option<String> { let i = args.iter().position(|a| a == name)?; args.remove(i); (i < args.len()).then(|| args.remove(i)) }
fn named(files: &[String]) -> Vec<(String, PathBuf)> { files.iter().map(|f| { let p = PathBuf::from(f); (p.file_name().expect("file name").to_string_lossy().into(), p) }).collect() }
fn product() -> String { fs::read_to_string(PRODUCT).map_or("imxcraft".into(), |t| t.trim().into()) }

fn work() -> io::Result<()> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let what = if args.is_empty() { String::new() } else { args.remove(0) };
    let public = |f: &str| fs::read_to_string(f).map_err(|e| bad(format!("{f}: {e}"))).and_then(|t| unhex(&t));
    match what.as_str() {
        "daemon" => {
            fs::create_dir_all(DIR)?; fs::create_dir_all(INBOX)?;
            // what does not run on this board before does not need to run after
            let units = UNITS.into_iter().filter(|u| unit(u, "UnitFileState") == "enabled" && unit(u, "ConditionResult") != "no").collect();
            Daemon { slots: Slots::new(ROOT), hub: Hub { peer: None, last: None }, public: public(PUBLIC)?, product: product(), units, wrote: None }.run()
        }
        "offer" => {
            let from = args.first().ok_or_else(|| bad("which file?"))?;
            let m = package::open(&mut BufReader::new(File::open(from)?), &public(PUBLIC)?)?;
            let (part, to) = (format!("{INBOX}/.part"), format!("{INBOX}/{}.imxup", m.number));
            fs::create_dir_all(INBOX)?; fs::copy(from, &part)?; File::open(&part)?.sync_all()?; fs::rename(part, to)?;
            println!("{} ({}) offered", m.version, m.number); Ok(())
        }
        "go" => { let u = hub_ipc::update(UPDATE).filter(|u| u.phase == UpdatePhase::Available).ok_or_else(|| bad("no update is offered"))?; fs::write(UPDATE_DO, serde_json::to_vec(&UpdateDo::Go { number: u.number })?)?; println!("{} asked for", u.version); Ok(()) }
        "status" => {
            let s = Slots::new(ROOT); let c = s.current()?; let m = s.manifest(&c)?;
            println!("in use: {} ({}), {c}\nbook: {}", m.version, m.number, serde_json::to_string(&s.book())?);
            println!("told: {}", hub_ipc::update(UPDATE).map_or("nothing".into(), |u| serde_json::to_string(&u).unwrap())); Ok(())
        }
        "local" => { let number = take(&mut args, "--number").map_or(Ok(0), |n| n.parse().map_err(|_| bad("--number")))?; if args.len() < 2 { return Err(bad("local VERSION FILE…")); } let v = args.remove(0); Slots::new(ROOT).local(&product(), &named(&args), &v, number) }
        "keys" => {
            use std::os::unix::fs::OpenOptionsExt; use io::Write;
            let d = PathBuf::from(args.first().ok_or_else(|| bad("which directory?"))?); let (s, p) = package::keys()?;
            fs::File::options().write(true).create_new(true).mode(0o600).open(d.join("update.key"))?.write_all(hex(&s).as_bytes())?;
            fs::write(d.join("update.pub"), hex(&p)) }
        "pack" => {
            let mut need = |n: &str| take(&mut args, n).ok_or_else(|| bad(format!("{n} is missing")));
            let (key, product, number, version) = (need("--key")?, need("--product")?, need("--number")?, need("--version")?);
            let notes = Text { fi: take(&mut args, "--notes-fi").unwrap_or_default(), en: take(&mut args, "--notes-en").unwrap_or_default() };
            if args.len() < 2 { return Err(bad("OUT and files")); }
            let out = args.remove(0); let files = named(&args);
            let files: Vec<_> = files.iter().map(|(n, p)| (format!("bin/{n}"), p.as_path())).collect();
            let m = package::pack(File::create(&out)?, &unhex(&fs::read_to_string(key)?)?, Manifest { product, number: number.parse().map_err(|_| bad("--number"))?, version, notes, files: vec![] }, &files)?;
            println!("{out}: {} ({}), {} files, {} kB, packed {} kB", m.version, m.number, m.files.len(), m.size() / 1024, fs::metadata(&out)?.len() / 1024); Ok(())
        }
        "firmware" => {
            let mut need = |n: &str| take(&mut args, n).ok_or_else(|| bad(format!("{n} is missing")));
            let (key, target, version) = (need("--key")?, need("--target")?, need("--version")?);
            let [out, program] = &args[..] else { return Err(bad("OUT and the program")) };
            package::firmware(out, &unhex(&fs::read_to_string(key)?)?, &target, &version, &fs::read(program)?)
        }
        "check" => {
            let k = take(&mut args, "--public").unwrap_or(PUBLIC.into());
            let m = package::open(&mut BufReader::new(File::open(args.first().ok_or_else(|| bad("which file?"))?)?), &public(&k)?)?;
            println!("{}", serde_json::to_string_pretty(&m)?); Ok(())
        }
        _ => Err(bad("daemon | offer FILE | status | go | local VERSION FILE… | keys DIR | pack OUT … | firmware OUT PROGRAM … | check FILE")),
    }
}
fn main() { if let Err(e) = work() { eprintln!("imxcraft-update: {e}"); std::process::exit(1); } }
