// SPDX-License-Identifier: Apache-2.0
//! Versions side by side: `releases/NUMBER/`, and `current`, a link to the one in use. The link is changed in one step, so that a power cut at
//! any moment leaves one whole version in use. What is under way is written down first (`state.json`): after a cut it is known whether
//! the version in use is still on trial.
use crate::package::{self, Manifest, bad};
use serde::{Deserialize, Serialize};
use std::{fs::{self, File}, io::{self, Write}, os::unix::fs::symlink, path::{Path, PathBuf}};

/// A version on trial that has been started this many times without having passed is not the one to go on with.
pub const STARTS: u32 = 3;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Book {
    pub trial: Option<Trial>,
    /// Versions that did not pass here: not offered again.
    #[serde(default)] pub failed: Vec<u64>,
    /// How the last one went, until the person has seen it.
    #[serde(default)] pub told: Option<Told>,
}
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Trial { pub new: String, pub old: String, pub number: u64, pub version: String, pub starts: u32 }
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Told { pub ok: bool, pub version: String, #[serde(default)] pub why: String }

pub struct Slots { root: PathBuf }
#[derive(Debug, PartialEq)]
pub enum After { Nothing, /// The version in use has yet to pass.
    GoOn(Trial), /// The version before was taken back into use.
    Back }

fn synced(dir: &Path) -> io::Result<()> { cut()?; File::open(dir)?.sync_all() }
/// In tests the power goes here, at the step the test wants; nothing after it happens either.
#[cfg(not(test))] fn cut() -> io::Result<()> { Ok(()) }
#[cfg(test)] thread_local! { static LEFT: std::cell::Cell<u32> = const { std::cell::Cell::new(u32::MAX) }; }
#[cfg(test)] fn cut() -> io::Result<()> { LEFT.with(|l| { let n = l.get(); if n == 0 { return Err(io::Error::other("power")); } l.set(n - 1); Ok(()) }) }
impl Slots {
    pub fn new(root: impl Into<PathBuf>) -> Slots { Slots { root: root.into() } }
    pub fn releases(&self) -> PathBuf { self.root.join("releases") }
    /// The directory's name of the version in use.
    pub fn current(&self) -> io::Result<String> { Ok(fs::read_link(self.root.join("current"))?.file_name().ok_or_else(|| bad("current"))?.to_string_lossy().into()) }
    pub fn manifest(&self, name: &str) -> io::Result<Manifest> { Ok(serde_json::from_slice(&fs::read(self.releases().join(name).join("manifest.json"))?)?) }
    /// A book that cannot be read is an empty one: what is in use stays in use.
    pub fn book(&self) -> Book { fs::read(self.root.join("state.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default() }
    pub fn write(&self, b: &Book) -> io::Result<()> {
        let part = self.root.join("state.part");
        cut()?;
        let mut f = File::create(&part)?; f.write_all(&serde_json::to_vec(b)?)?; f.sync_all()?;
        cut()?;
        fs::rename(part, self.root.join("state.json"))?; synced(&self.root)
    }
    fn point(&self, name: &str) -> io::Result<()> {
        if !self.releases().join(name).join("manifest.json").exists() { return Err(bad(format!("{name} is not a whole version"))); }
        let part = self.root.join("current.part"); let _ = fs::remove_file(&part);
        cut()?;
        symlink(Path::new("releases").join(name), &part)?;
        cut()?;
        fs::rename(part, self.root.join("current"))?; synced(&self.root)
    }
    /// Puts a whole version beside the one in use; takes nothing into use. `fill` writes the files.
    fn beside(&self, name: &str, m: &Manifest, fill: impl FnOnce(&Path) -> io::Result<()>) -> io::Result<()> {
        let (part, to) = (self.releases().join(format!(".part-{name}")), self.releases().join(name));
        fs::create_dir_all(self.releases())?;
        for d in [&part, &to] { if d.exists() { fs::remove_dir_all(d)?; } }
        cut()?;
        fs::create_dir(&part)?;
        let r = fill(&part).and_then(|_| { let mut f = File::create_new(part.join("manifest.json"))?; f.write_all(&serde_json::to_vec(m)?)?; f.sync_all()?; synced(&part) });
        if let Err(e) = r { if cut().is_ok() { let _ = fs::remove_dir_all(&part); } return Err(e); }
        cut()?;
        fs::rename(&part, &to)?; synced(&self.releases())
    }
    /// Older than what is in use, or one that has failed here: no.
    pub fn wanted(&self, m: &Manifest) -> bool { !self.book().failed.contains(&m.number) && self.current().and_then(|c| self.manifest(&c)).is_ok_and(|c| m.number > c.number) }
    pub fn stage(&self, from: impl io::Read, m: &Manifest, tell: impl FnMut(u64)) -> io::Result<()> {
        if !self.wanted(m) { return Err(bad("not newer than the version in use")); }
        self.beside(&m.number.to_string(), m, |d| package::unpack(from, m, d, tell))
    }
    /// Takes a staged version into use, on trial.
    pub fn switch(&self, m: &Manifest) -> io::Result<Trial> {
        let t = Trial { new: m.number.to_string(), old: self.current()?, number: m.number, version: m.version.clone(), starts: 0 };
        self.write(&Book { trial: Some(t.clone()), told: None, ..self.book() })?;
        self.point(&t.new)?;
        Ok(t)
    }
    /// It works: the trial is over, and what is older than the version before goes.
    pub fn pass(&self) -> io::Result<()> {
        let mut b = self.book();
        let Some(t) = b.trial.take() else { return Ok(()) };
        b.told = Some(Told { ok: true, version: t.version, why: String::new() });
        self.write(&b)?;
        for d in fs::read_dir(self.releases())?.flatten() { cut()?; if d.file_name() != *t.new && d.file_name() != *t.old { let _ = fs::remove_dir_all(d.path()); } }
        Ok(())
    }
    pub fn back(&self, why: &str) -> io::Result<()> {
        let mut b = self.book();
        let Some(t) = b.trial.clone() else { return Err(bad("nothing on trial")) };
        // the link first: after a cut between the two the old version is in use, and the new one is only offered once more
        self.point(&t.old)?;
        b.trial = None; b.failed.push(t.number); b.told = Some(Told { ok: false, version: t.version, why: why.into() });
        self.write(&b)
    }
    /// Called when the updater starts, which is also after a power cut.
    pub fn recover(&self) -> io::Result<After> {
        let mut b = self.book();
        let Some(t) = &mut b.trial else { return Ok(After::Nothing) };
        // cut before the link was changed: nothing has happened yet
        if self.current()? != t.new { b.trial = None; self.write(&b)?; return Ok(After::Nothing); }
        if t.starts >= STARTS { self.back("started again and again")?; return Ok(After::Back); }
        t.starts += 1;
        let t = t.clone(); self.write(&b)?;
        Ok(After::GoOn(t))
    }
    /// Programs from a developer's machine, or those that were on the board before there were versions: into use without a trial. `number`
    /// is that of the commit they were built from, so that a package made before it is not offered over them; never lower than what was in use.
    pub fn local(&self, product: &str, files: &[(String, PathBuf)], version: &str, number: u64) -> io::Result<()> {
        let old = self.current().and_then(|c| self.manifest(&c));
        let m = Manifest { product: product.into(), number: old.as_ref().map_or(0, |m| m.number).max(number), version: version.into(), notes: Default::default(), files: vec![] };
        let name = format!("local-{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis()));
        self.beside(&name, &m, |d| {
            fs::create_dir(d.join("bin"))?;
            // what is not brought stays as it is
            if let Ok(c) = self.current() { for f in fs::read_dir(self.releases().join(c).join("bin"))?.flatten() { fs::copy(f.path(), d.join("bin").join(f.file_name()))?; } }
            for (n, p) in files { let to = d.join("bin").join(n); let _ = fs::remove_file(&to); fs::copy(p, &to)?; }
            for f in fs::read_dir(d.join("bin"))?.flatten() { File::open(f.path())?.sync_all()?; }
            synced(&d.join("bin"))
        })?;
        let before = self.current().ok();
        let b = self.book(); if b.trial.is_some() { self.write(&Book { trial: None, ..b })?; }
        self.point(&name)?;
        for d in fs::read_dir(self.releases())?.flatten() { if d.file_name() != *name && before.as_ref().is_none_or(|b| d.file_name() != **b) { let _ = fs::remove_dir_all(d.path()); } }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Rig { dir: PathBuf, slots: Slots, secret: Vec<u8>, public: Vec<u8> }
    impl Rig {
        fn new(n: &str) -> Rig {
            LEFT.with(|l| l.set(u32::MAX));
            let dir = std::env::temp_dir().join(format!("imxup-{n}-{}", std::process::id())); let _ = fs::remove_dir_all(&dir); fs::create_dir_all(&dir).unwrap();
            let (secret, public) = package::keys().unwrap();
            fs::write(dir.join("hubd"), "old").unwrap();
            let slots = Slots::new(dir.join("root")); fs::create_dir_all(slots.releases()).unwrap();
            slots.local("board", &[("hubd".into(), dir.join("hubd"))], "first", 0).unwrap();
            Rig { slots, secret, public, dir }
        }
        fn package(&self, number: u64) -> Vec<u8> {
            fs::write(self.dir.join("new"), format!("new {number}").repeat(9_000)).unwrap();
            let mut out = vec![];
            package::pack(&mut out, &self.secret, Manifest { product: "board".into(), number, version: format!("0.{number}"), notes: Default::default(), files: vec![] }, &[("bin/hubd".into(), &self.dir.join("new"))]).unwrap();
            out
        }
        fn stage(&self, b: &[u8]) -> io::Result<Manifest> { let mut b = b; let m = package::open(&mut b, &self.public)?; self.slots.stage(b, &m, |_| {})?; Ok(m) }
        /// What would run now; it must always be one whole version.
        fn runs(&self) -> String {
            let c = self.slots.current().unwrap(); let t = fs::read_to_string(self.slots.root.join("current/bin/hubd")).unwrap();
            assert!(if c.starts_with("local") { t == "old" } else { t == format!("new {c}").repeat(9_000) }, "half a version in {c}");
            c
        }
    }
    impl Drop for Rig { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.dir); } }

    #[test] fn passes_and_then_only_newer_ones_are_wanted() {
        let r = Rig::new("pass"); let old = r.runs();
        let m = r.stage(&r.package(2)).unwrap(); assert_eq!(r.runs(), old);
        r.slots.switch(&m).unwrap(); assert_eq!(r.runs(), "2");
        r.slots.pass().unwrap(); assert_eq!(r.slots.recover().unwrap(), After::Nothing); assert!(r.slots.book().told.unwrap().ok);
        assert!(r.stage(&r.package(2)).is_err() && r.stage(&r.package(1)).is_err());
        let m = r.stage(&r.package(3)).unwrap(); r.slots.switch(&m).unwrap(); r.slots.pass().unwrap();
        assert!(!r.slots.releases().join(old).exists() && r.slots.releases().join("2").exists());
    }
    #[test] fn a_package_made_before_what_a_developer_installed_is_not_wanted() {
        let r = Rig::new("local"); let old = r.package(4); let same = r.package(5);
        let bring = |n| { std::thread::sleep(std::time::Duration::from_millis(2)); r.slots.local("board", &[("hubd".into(), r.dir.join("hubd"))], "bench", n).unwrap() };
        bring(5); assert!(r.stage(&old).is_err() && r.stage(&same).is_err());
        // an older one brought by hand goes in, and the number stays
        bring(3); assert!(r.stage(&same).is_err());
        let m = r.stage(&r.package(6)).unwrap(); r.slots.switch(&m).unwrap(); assert_eq!(r.runs(), "6");
    }
    #[test] fn what_does_not_work_is_left_and_not_offered_again() {
        let r = Rig::new("back"); let old = r.runs(); let b = r.package(2);
        let m = r.stage(&b).unwrap(); r.slots.switch(&m).unwrap(); r.slots.back("silent").unwrap();
        assert_eq!(r.runs(), old); assert!(!r.slots.wanted(&m)); assert!(r.stage(&b).is_err()); assert!(!r.slots.book().told.unwrap().ok);
        let m = r.stage(&r.package(3)).unwrap(); r.slots.switch(&m).unwrap(); r.slots.pass().unwrap(); assert_eq!(r.runs(), "3");
    }
    #[test] fn a_version_that_takes_the_board_down_is_left_after_three_starts() {
        let r = Rig::new("starts"); let old = r.runs();
        let m = r.stage(&r.package(2)).unwrap(); r.slots.switch(&m).unwrap();
        for i in 1..=STARTS { assert!(matches!(r.slots.recover().unwrap(), After::GoOn(t) if t.starts == i)); assert_eq!(r.runs(), "2"); }
        assert_eq!(r.slots.recover().unwrap(), After::Back); assert_eq!(r.runs(), old);
    }
    #[test] fn changed_foreign_and_cut_packages_are_refused() {
        let r = Rig::new("bad"); let old = r.runs(); let b = r.package(2);
        for at in (0..b.len()).step_by(7).chain([b.len() - 1]) {
            let mut x = b.clone(); x[at] ^= 0x10;
            // the last bits of the deflate stream may carry nothing: then the files are the right ones all the same
            if r.stage(&x).is_ok() { assert_eq!(fs::read_to_string(r.slots.releases().join("2/bin/hubd")).unwrap(), "new 2".repeat(9_000)); assert!(at + 4 > b.len(), "byte {at}"); }
        }
        for n in (0..b.len() - 4).step_by(5) { assert!(r.stage(&b[..n]).is_err(), "cut at {n}"); }
        let s = Rig::new("bad2"); assert!(r.stage(&s.package(2)).is_err());
        assert_eq!(r.runs(), old);
        let up = |path: &str| { let mut out = vec![]; package::pack(&mut out, &r.secret, Manifest { product: "board".into(), number: 9, version: "9".into(), notes: Default::default(), files: vec![] }, &[(path.into(), &r.dir.join("new"))]).unwrap(); r.stage(&out).is_err() };
        assert!(["../x", "/etc/x", "bin//x", "bin/../../x", ".ssh/x", ""].into_iter().all(up));
    }
    /// The power goes at every single step of installing, passing and going back: a whole version is always in use, and the next try comes through.
    #[test] fn a_power_cut_at_any_step_leaves_a_whole_version() {
        for how in ["pass", "back"] { let mut steps = 0; loop {
            let r = Rig::new(&format!("cut-{how}")); let b = r.package(2);
            LEFT.with(|l| l.set(steps));
            let all = (|| { let m = r.stage(&b)?; r.slots.switch(&m)?; if how == "pass" { r.slots.pass() } else { r.slots.back("x") } })();
            LEFT.with(|l| l.set(u32::MAX));
            r.runs(); // before anything has been put in order
            let after = r.slots.recover().unwrap();
            let now = r.runs();
            if let After::GoOn(t) = &after { assert_eq!(t.new, now); r.slots.pass().unwrap(); }
            if all.is_ok() { assert_eq!((now == "2", how == "pass"), if how == "pass" { (true, true) } else { (false, false) }); assert!(steps > 12, "{steps}"); break; }
            if now != "2" && how == "pass" { let m = r.stage(&b).unwrap(); r.slots.switch(&m).unwrap(); r.slots.pass().unwrap(); assert_eq!(r.runs(), "2"); }
            steps += 1;
        } }
    }
}
