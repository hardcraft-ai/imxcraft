// SPDX-License-Identifier: Apache-2.0
//! Changing the program of a sensor or a radio board, as a person on the server's page asked. The hub fetches the signed file,
//! looks at it, gives it on while measuring goes on, and believes that it works only when the new version itself says so.
use firmware::Head;
use hub_ipc::{Firmware, FirmwarePhase as Phase};
use sensor_proto::{ImageState, PIECE_BYTES, Session, Write, piece};
use std::{collections::HashMap, time::Duration};
use web_time::Instant;

const FETCH: Duration = Duration::from_secs(30);
/// A sensor that finds no hub with the new program goes back by itself in this time, and is heard again.
const START: Duration = Duration::from_secs(90);
/// A board on a wire cannot go back by itself: the hub writes the earlier program again.
const START_WIRED: Duration = Duration::from_secs(12);
/// A sensor's new program counts when it has gone on this long: a fault may show only after it has said what it is. The sensor waits
/// a little less before it believes so itself.
const STEADY: Duration = Duration::from_secs(9);
const SEND: Duration = Duration::from_secs(600);

/// What the caller is to do.
#[derive(Debug, PartialEq)]
pub enum Do { Fetch { target: String, version: String }, /// The whole file, looked at: to the sensor with [`Upload`], to a wire as it is written there.
    Send { sensor: String, file: Vec<u8> } }
struct Job { /// What was asked for, while `next` is the one before again.
    tried: String, next: String, before: String, phase: Phase, at: Instant, percent: u8, file: Vec<u8>, restoring: bool, /// The new program has been heard since.
    steady: Option<Instant> }
struct Known { target: String, version: String, wired: bool, job: Option<Job> }
#[derive(Default)]
pub struct Programs { public: Option<[u8; 32]>, all: HashMap<String, Known>, /// For the server.
    pub say: Vec<Firmware>, /// For the caller.
    pub todo: Vec<Do>, /// For the screen: sensor, phase, version.
    pub news: Vec<(String, Phase, String)> }
impl Programs {
    /// `public`: the key of those whose programs are taken. Without it none is.
    pub fn new(public: Option<[u8; 32]>) -> Programs { Programs { public, ..Default::default() } }
    fn tell(&mut self, sensor: &str, phase: Phase) {
        let Some(k) = self.all.get(sensor) else { return };
        let j = k.job.as_ref();
        self.say.push(Firmware::FirmwareIs { sensor: sensor.into(), target: k.target.clone(), version: k.version.clone(), phase, next: j.map(|j| j.next.clone()), percent: j.map_or(0, |j| j.percent) });
        if !matches!(phase, Phase::Sending) || j.is_some_and(|j| j.percent == 0) { self.news.push((sensor.into(), phase, j.map_or(k.version.clone(), |j| j.next.clone()))); }
    }
    /// The server has just been reached: it is told all that is known.
    pub fn again(&mut self) {
        let all: Vec<_> = self.all.iter().map(|(s, k)| (s.clone(), k.job.as_ref().map_or(Phase::Runs, |j| j.phase))).collect();
        for (s, p) in all { self.tell(&s, p); }
        self.news.clear();
    }
    fn end(&mut self, sensor: &str, phase: Phase) {
        if self.all.get(sensor).is_none_or(|k| k.job.is_none()) { return; }
        self.tell(sensor, phase);
        self.all.get_mut(sensor).expect("just seen").job = None;
    }
    pub fn failed(&mut self, sensor: &str) { self.end(sensor, Phase::Failed); }
    fn phase(&mut self, sensor: &str, phase: Phase, now: Instant) {
        if let Some(j) = self.all.get_mut(sensor).and_then(|k| k.job.as_mut()) { (j.phase, j.at) = (phase, now); self.tell(sensor, phase); }
    }
    /// The sensor is here and says what it runs. `back`: a newer one did not work there. True: another one than before.
    pub fn runs(&mut self, sensor: &str, target: &str, version: &str, back: bool, wired: bool) -> bool {
        let known = self.all.contains_key(sensor);
        let k = self.all.entry(sensor.into()).or_insert_with(|| Known { target: String::new(), version: String::new(), wired, job: None });
        let new = (k.target.as_str(), k.version.as_str()) != (target, version);
        if let Some(j) = k.job.as_mut().filter(|j| !wired && !back && j.phase == Phase::Starting && j.next == version) { j.steady = Some(Instant::now()); return known && new; }
        (k.target, k.version, k.wired) = (target.into(), version.into(), wired);
        match &k.job {
            None => if new { self.tell(sensor, if back { Phase::Back } else { Phase::Runs }); },
            Some(j) => match j.phase {
                Phase::Starting if j.restoring && version == j.next => { let j = self.all.get_mut(sensor).and_then(|k| k.job.as_mut()).expect("here"); j.next = j.tried.clone(); self.end(sensor, Phase::Back) }
                Phase::Starting if version == j.next && !back => { self.all.get_mut(sensor).expect("here").job = None; self.tell(sensor, Phase::Runs); }
                Phase::Starting => self.end(sensor, if back { Phase::Back } else { Phase::Failed }),
                // the link went in the middle: on from where the sensor is
                Phase::Sending if !wired => { let file = j.file.clone(); self.todo.push(Do::Send { sensor: sensor.into(), file }); }
                _ => {}
            },
        }
        known && new
    }
    pub fn gone(&mut self, sensor: &str) { if self.all.contains_key(sensor) { self.tell(sensor, Phase::Gone); self.all.remove(sensor); } }
    /// A line from the server. False: not for us.
    pub fn hear(&mut self, m: &Firmware, now: Instant) -> bool {
        let Firmware::FirmwareSet { sensor, target, version } = m else { return false };
        let Some(k) = self.all.get_mut(sensor).filter(|k| k.job.is_none() && k.target == *target && firmware::plain(version)) else { return false };
        k.job = Some(Job { tried: version.clone(), next: version.clone(), before: k.version.clone(), phase: Phase::Fetching, at: now, percent: 0, file: vec![], restoring: false, steady: None });
        self.todo.push(Do::Fetch { target: target.clone(), version: version.clone() });
        self.tell(sensor, Phase::Fetching);
        true
    }
    /// The file has come, or could not be had. A false one goes no further.
    pub fn file(&mut self, target: &str, version: &str, file: Option<Vec<u8>>, now: Instant) {
        let waits: Vec<_> = self.all.iter().filter(|(_, k)| k.target == target && k.job.as_ref().is_some_and(|j| j.phase == Phase::Fetching && j.next == version)).map(|(s, _)| s.clone()).collect();
        for s in waits {
            let good = file.as_ref().zip(self.public.as_ref()).filter(|(f, p)| firmware::file(f, p).is_some_and(|(h, _)| h.target() == target && h.version() == version));
            let Some(f) = good.map(|(f, _)| f.clone()) else { self.failed(&s); continue };
            self.all.get_mut(&s).and_then(|k| k.job.as_mut()).expect("waits").file = f.clone();
            self.phase(&s, Phase::Sending, now);
            self.todo.push(Do::Send { sensor: s, file: f });
        }
    }
    pub fn progress(&mut self, sensor: &str, done: usize, all: usize) {
        let p = (done * 100 / all.max(1)).min(100) as u8;
        if let Some(j) = self.all.get_mut(sensor).and_then(|k| k.job.as_mut()) && j.phase == Phase::Sending && p > j.percent { j.percent = p; self.tell(sensor, Phase::Sending); }
    }
    /// All of it is there, and the new program starts.
    pub fn starts(&mut self, sensor: &str, now: Instant) { self.phase(sensor, Phase::Starting, now); }
    /// It is being changed just now, so that a short silence is no wonder. On a wire also while it is written.
    pub fn quiet(&self, sensor: &str, now: Instant) -> bool {
        self.all.get(sensor).and_then(|k| Some((k.wired, k.job.as_ref()?))).is_some_and(|(wired, j)| (j.phase == Phase::Starting || wired && j.phase == Phase::Sending) && now.saturating_duration_since(j.at) < Duration::from_secs(10))
    }
    pub fn tick(&mut self, now: Instant) {
        let works: Vec<_> = self.all.iter_mut().filter_map(|(s, k)| { k.job.take_if(|j| j.steady.is_some_and(|t| now.saturating_duration_since(t) >= STEADY)).map(|j| { k.version = j.next; s.clone() }) }).collect();
        for s in works { self.tell(&s, Phase::Runs); }
        let late: Vec<_> = self.all.iter().filter_map(|(s, k)| { let j = k.job.as_ref()?;
            (now.saturating_duration_since(j.at) > match j.phase { Phase::Fetching => FETCH, Phase::Starting if k.wired => START_WIRED, Phase::Starting => START, _ => SEND }).then(|| (s.clone(), k.wired && j.phase == Phase::Starting && !j.restoring)) }).collect();
        for (s, restore) in late { if restore { self.restore(&s, now); } else { self.failed(&s); } }
    }
    /// A board on a wire that does not work, or was left half written: the program before is written again.
    pub fn restore(&mut self, sensor: &str, now: Instant) {
        let Some(k) = self.all.get_mut(sensor) else { return };
        let Some(j) = k.job.as_mut().filter(|j| !j.restoring) else { return self.failed(sensor) };
        (j.next, j.phase, j.at, j.restoring) = (j.before.clone(), Phase::Fetching, now, true);
        self.todo.push(Do::Fetch { target: k.target.clone(), version: j.before.clone() });
    }
}

/// One file on its way to a sensor over the air, a write at a time: the next goes when the sensor has answered the one before.
/// Slowly, for the measurements use the same radio.
pub struct Upload { file: Vec<u8>, at: Option<usize>, begun: bool, waits: bool, last: Option<Instant> }
#[derive(Debug, PartialEq)]
pub enum Went { On(usize, usize), Starts, No }
impl Upload {
    pub const PACE: Duration = Duration::from_millis(45);
    pub fn new(file: Vec<u8>) -> Upload { Upload { file, at: None, begun: false, waits: false, last: None } }
    fn size(&self) -> usize { self.file.len() - firmware::HEAD }
    /// What to write now, if anything.
    pub fn next(&mut self, s: &Session, now: Instant) -> Option<Write> {
        if self.waits || self.last.is_some_and(|l| now.saturating_duration_since(l) < Self::PACE) { return None; }
        let w = if !self.begun { self.begun = true; s.begin(&self.file[..firmware::HEAD]) } else {
            let at = self.at.filter(|a| *a < self.size())?;
            let end = (at + PIECE_BYTES).min(self.size());
            self.at = Some(end);
            piece(at as u32, &self.file[firmware::HEAD + at..firmware::HEAD + end])
        };
        (self.waits, self.last) = (true, Some(now));
        Some(w)
    }
    /// The sensor has answered the write.
    pub fn written(&mut self) { self.waits = false; }
    pub fn heard(&mut self, state: ImageState, done: u32) -> Went {
        match state {
            // the first tells where to begin; the later ones only how it goes, a little behind
            ImageState::Taking => { let d = done as usize; if d > self.size() { return Went::No; } if self.at.is_none() { self.at = Some(d); } Went::On(d, self.size()) }
            ImageState::Starts => Went::Starts,
            ImageState::Refused | ImageState::Broken => Went::No,
        }
    }
    pub fn head(&self) -> Option<Head> { Head::read(&self.file) }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};
    fn key() -> SigningKey { SigningKey::from_bytes(&[3; 32]) }
    fn made(version: &str, program: &[u8]) -> Vec<u8> { let h = Head::new("board", version, program).unwrap(); [&h.bytes()[..], &key().sign(&h.to_sign()).to_bytes(), program].concat() }
    fn phases(p: &mut Programs) -> Vec<(Phase, String)> { p.say.drain(..).map(|m| match m { Firmware::FirmwareIs { phase, version, .. } => (phase, version), m => panic!("{m:?}") }).collect() }
    fn set(v: &str) -> Firmware { Firmware::FirmwareSet { sensor: "S".into(), target: "board".into(), version: v.into() } }
    fn sent(wired: bool) -> (Programs, Instant) {
        let now = Instant::now(); let mut p = Programs::new(Some(key().verifying_key().to_bytes()));
        p.runs("S", "board", "1.0", false, wired);
        assert!(p.hear(&set("1.1"), now) && !p.hear(&set("1.2"), now), "one at a time");
        assert_eq!(p.todo.drain(..).collect::<Vec<_>>(), [Do::Fetch { target: "board".into(), version: "1.1".into() }]);
        p.file("board", "1.1", Some(made("1.1", b"new")), now);
        assert_eq!(p.todo.drain(..).collect::<Vec<_>>(), [Do::Send { sensor: "S".into(), file: made("1.1", b"new") }]);
        p.progress("S", 1, 2); p.starts("S", now);
        assert_eq!(phases(&mut p).iter().map(|x| x.0).collect::<Vec<_>>(), [Phase::Runs, Phase::Fetching, Phase::Sending, Phase::Sending, Phase::Starting]);
        (p, now)
    }
    #[test] fn a_new_program_counts_when_it_says_so_itself() {
        let (mut p, now) = sent(false);
        assert!(p.runs("S", "board", "1.1", false, false)); p.tick(now);
        assert!(phases(&mut p).is_empty() && !p.hear(&set("1.0"), now), "not before it has gone on for a while");
        p.tick(now + STEADY + Duration::from_secs(1));
        assert_eq!(phases(&mut p), [(Phase::Runs, "1.1".into())]);
        assert!(p.hear(&set("1.0"), now), "and back again when asked");
    }
    #[test] fn one_that_does_not_work_gives_way_to_the_one_before() {
        let (mut p, _) = sent(false);
        p.runs("S", "board", "1.0", true, false);
        assert_eq!(phases(&mut p), [(Phase::Back, "1.0".into())]);
        // also when it was heard first, over and over
        let (mut p, now) = sent(false);
        for _ in 0..2 { p.runs("S", "board", "1.1", false, false); p.tick(now); }
        p.runs("S", "board", "1.0", true, false); p.tick(now + STEADY + Duration::from_secs(1));
        assert_eq!(phases(&mut p), [(Phase::Back, "1.0".into())]);
        // a board on a wire cannot do it by itself
        let (mut p, now) = sent(true);
        let now = now + START_WIRED + Duration::from_secs(1); p.tick(now);
        assert_eq!(p.todo.drain(..).collect::<Vec<_>>(), [Do::Fetch { target: "board".into(), version: "1.0".into() }]);
        p.file("board", "1.0", Some(made("1.0", b"old")), now); p.starts("S", now); p.runs("S", "board", "1.0", false, true);
        assert_eq!(phases(&mut p).last().unwrap(), &(Phase::Back, "1.0".into()));
    }
    #[test] fn a_false_or_missing_file_changes_nothing() {
        for f in [None, Some(made("1.2", b"another version")), Some({ let mut f = made("1.1", b"new"); *f.last_mut().unwrap() ^= 1; f })] {
            let now = Instant::now(); let mut p = Programs::new(Some(key().verifying_key().to_bytes()));
            p.runs("S", "board", "1.0", false, false); p.hear(&set("1.1"), now); p.todo.clear(); p.say.clear();
            p.file("board", "1.1", f, now);
            assert!(p.todo.is_empty()); assert_eq!(phases(&mut p), [(Phase::Failed, "1.0".into())]);
        }
    }
    #[test] fn pieces_go_one_at_a_time_and_on_from_where_the_sensor_is() {
        let s = Session::new(&[7; 16], &[1; 16], &[2; 16]);
        let program: Vec<u8> = (0..1_000u32).map(|i| i as u8).collect();
        let (mut u, mut now) = (Upload::new(made("1.1", &program)), Instant::now());
        assert!(s.is_begin(&u.next(&s, now).unwrap()).is_some());
        now += Upload::PACE; assert!(u.next(&s, now).is_none(), "not before the answer");
        u.written(); assert!(u.next(&s, now).is_none(), "nor before the sensor says where");
        assert_eq!(u.heard(ImageState::Taking, 480), Went::On(480, 1_000));
        let mut got = vec![];
        while let Some(w) = u.next(&s, now) { let (at, b) = sensor_proto::is_piece(&w).unwrap(); assert_eq!(at as usize, 480 + got.len()); got.extend_from_slice(b); u.written(); u.heard(ImageState::Taking, at); now += Upload::PACE; }
        assert_eq!(got, program[480..]);
        assert_eq!(u.heard(ImageState::Broken, 0), Went::No);
    }
}
