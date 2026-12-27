// SPDX-License-Identifier: Apache-2.0
//! NFC tags that stand for a sensor's label: a tag shown soon after a label was read is tied to that sensor, and
//! from then on the tag alone pairs it. Any tag or card with a number of its own will do; nothing but the number is used.
//!
//! The file keeps the labels, keys included, because a tag cannot carry them: it is for root only. The numbers are kept as
//! salted digests, so that the file does not list anybody's cards; a four-byte number can still be found by trying them all.
//!
//! Hubs that have the same `/etc/imxcraft/tags.key` share their ties through the server: a tag tied at one pairs the sensor at
//! each of them. The server keeps for a tag a keyed digest of its number, and the label sealed with the same key, so it can tell
//! neither the card nor the sensor's key. The newest tie is the one that counts. Without the server a hub goes by its own file.
//! A tag's number can be copied. It proves no more than that somebody was at the reader.
use crate::handover::{bytes, text};
use chacha20poly1305::{KeyInit as _, XChaCha20Poly1305, aead::{Aead, Payload}};
use hmac::Mac as _;
use hub_ipc::Handover;
use sensor_proto::Label;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, io::Write, os::unix::fs::OpenOptionsExt, path::PathBuf, time::{SystemTime, UNIX_EPOCH}};

const MOST: usize = 32;

#[derive(Serialize, Deserialize, Default, Clone)]
struct Kept { salt: String, tags: Vec<(String, String)>, /// When each was tied, by the tag's digest, ms; not known of the oldest.
    #[serde(default)] at: HashMap<String, u64> }
pub struct Tags { path: PathBuf, kept: Kept, key: Option<[u8; 32]> }

fn mac(key: &[u8; 32], what: &[u8], of: &[u8]) -> [u8; 32] { <hmac::Hmac<Sha256> as hmac::Mac>::new_from_slice(key).expect("any length").chain_update(what).chain_update(of).finalize().into_bytes().into() }
fn now() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64 }
/// The time, address and key, sealed for this tag: moved to another tag's place it does not open.
fn seal(key: &[u8; 32], tag: &str, at: u64, l: &Label, nonce: [u8; 24]) -> String {
    let plain = [&at.to_be_bytes()[..], &l.address, &l.key].concat();
    let c = XChaCha20Poly1305::new(&mac(key, b"seal", b"").into()).encrypt(&nonce.into(), Payload { msg: &plain, aad: tag.as_bytes() }).expect("a short text");
    text(&nonce) + &text(&c)
}
fn open(key: &[u8; 32], tag: &str, sealed: &str) -> Option<(u64, Label)> {
    let b: [u8; 24 + 30 + 16] = bytes(sealed)?;
    let nonce: [u8; 24] = b[..24].try_into().ok()?;
    let p = XChaCha20Poly1305::new(&mac(key, b"seal", b"").into()).decrypt(&nonce.into(), Payload { msg: &b[24..], aad: tag.as_bytes() }).ok()?;
    Some((u64::from_be_bytes(p[..8].try_into().ok()?), Label { address: p[8..14].try_into().ok()?, key: p[14..].try_into().ok()? }))
}

/// ISO 14443 gives phones and some cards a new four-byte number beginning with 08 every time: nothing can be tied to it.
pub fn changes(uid: &str) -> bool { uid.len() == 8 && uid.starts_with("08") }
fn sound(uid: &str) -> bool { (8..=20).contains(&uid.len()) && uid.len() % 2 == 0 && uid.bytes().all(|b| b.is_ascii_hexdigit()) }

impl Tags {
    /// `key`: 64 hexadecimal digits, the same at every hub. Without it the ties stay here.
    pub fn load(path: PathBuf, key: Option<&str>) -> Tags {
        let key = key.and_then(|k| bytes(k.trim()).or_else(|| { eprintln!("tags.key: not 64 hexadecimal digits, ties are not shared"); None }));
        let mut kept: Kept = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).map_err(|e| eprintln!("{}: {e}", path.display())).ok()).unwrap_or_default();
        if kept.salt.is_empty() { kept.salt = crate::random().map(|b| format!("{b:02x}")).concat(); }
        Tags { path, kept, key }
    }
    fn shared(&self, uid: &str) -> Option<String> { sound(uid).then_some(())?; Some(text(&mac(self.key.as_ref()?, b"tag", uid.to_ascii_lowercase().as_bytes())[..16])) }
    /// The question to the server, when ties are shared.
    pub fn ask(&self, uid: &str) -> Option<Handover> { Some(Handover::TagFind { tag: self.shared(uid)? }) }
    /// What to tell the server of the tie that is kept here.
    pub fn tie(&self, uid: &str) -> Option<Handover> {
        let (tag, l) = (self.shared(uid)?, self.find(uid)?);
        let at_ms = self.kept.at.get(&self.digest(uid)).copied().unwrap_or_default();
        let nonce = [crate::random(), crate::random()].concat()[..24].try_into().expect("24 bytes");
        Some(Handover::TagTie { sealed: seal(self.key.as_ref()?, &tag, at_ms, &l, nonce), tag, sensor: text(&l.address), at_ms })
    }
    /// The answer: `None` when it is to another question. A newer tie than ours is kept here too; of an older one, or none, the
    /// server is told ours.
    pub fn heard(&mut self, uid: &str, tag: &str, sealed: Option<&str>) -> Option<Option<Handover>> {
        if self.shared(uid)? != tag { return None; }
        let ours = self.find(uid).map(|l| (self.kept.at.get(&self.digest(uid)).copied().unwrap_or_default(), l));
        let theirs = sealed.and_then(|s| open(self.key.as_ref()?, tag, s).or_else(|| { eprintln!("tag: the server's tie does not open with our key"); None }));
        Some(match (ours, theirs) {
            (Some((a, x)), Some((b, y))) if a > b || a == b && x == y => (a > b).then(|| self.tie(uid)).flatten(),
            (_, Some((at, l))) => { if let Err(e) = self.keep(uid, &l, at) { eprintln!("tag: {e}"); } None }
            (Some(_), None) => self.tie(uid),
            (None, None) => None,
        })
    }
    fn digest(&self, uid: &str) -> String {
        Sha256::new().chain_update(&self.kept.salt).chain_update(uid.to_ascii_lowercase()).finalize().iter().map(|b| format!("{b:02x}")).collect()
    }
    pub fn find(&self, uid: &str) -> Option<Label> {
        let d = self.digest(uid);
        self.kept.tags.iter().find(|t| t.0 == d).and_then(|t| Label::parse(&t.1))
    }
    /// The tag stands for this sensor from now on, also when it stood for another one.
    pub fn learn(&mut self, uid: &str, label: &Label) -> std::io::Result<()> { self.keep(uid, label, now()) }
    fn keep(&mut self, uid: &str, label: &Label, at: u64) -> std::io::Result<()> {
        if !sound(uid) || changes(uid) { return Err(std::io::Error::other("a number that cannot be used")); }
        let (d, mut new) = (self.digest(uid), self.kept.clone());
        new.tags.retain(|t| t.0 != d);
        if new.tags.len() == MOST { new.tags.remove(0); }
        new.tags.push((d.clone(), label.text().as_str().into()));
        new.at.insert(d, at);
        new.at.retain(|d, _| new.tags.iter().any(|t| t.0 == *d));
        if let Some(d) = self.path.parent() { std::fs::create_dir_all(d)?; }
        let part = self.path.with_extension("part");
        let _ = std::fs::remove_file(&part);
        let mut f = std::fs::File::options().write(true).create_new(true).mode(0o600).open(&part)?;
        f.write_all(&serde_json::to_vec(&new)?)?;
        f.sync_all()?;
        std::fs::rename(&part, &self.path)?;
        self.kept = new;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn a_tag_stands_for_the_sensor_it_was_last_tied_to_also_after_a_restart() {
        let p = std::env::temp_dir().join(format!("tags-{}", std::process::id())).join("tags.json");
        let (a, b) = (Label { address: [1; 6], key: [2; 16] }, Label { address: [3; 6], key: [4; 16] });
        let mut t = Tags::load(p.clone(), None);
        assert!(t.find("04a1b2c3").is_none());
        t.learn("04a1b2c3", &a).unwrap(); t.learn("04a1b2c3d4e5f6", &a).unwrap(); t.learn("04A1B2C3", &b).unwrap();
        let t = Tags::load(p.clone(), None);
        assert!(t.find("04a1b2c3") == Some(b) && t.find("04a1b2c3d4e5f6") == Some(a) && t.find("04a1b2c4").is_none());
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
        assert!(!String::from_utf8(std::fs::read(&p).unwrap()).unwrap().contains("04a1b2c3"));
        std::fs::remove_dir_all(p.parent().unwrap()).unwrap();
    }
    #[test] fn a_tie_made_at_one_hub_holds_at_another() {
        let d = std::env::temp_dir().join(format!("shared-{}", std::process::id()));
        let hub = |n: &str, k: &str| Tags::load(d.join(n), Some(&k.repeat(32)));
        let (a, b, uid) = (Label { address: [1; 6], key: [2; 16] }, Label { address: [3; 6], key: [4; 16] }, "04a1b2c3");
        let (mut one, mut two, mut stranger) = (hub("1", "5a"), hub("2", "5a"), hub("3", "5b"));
        one.learn(uid, &a).unwrap();
        let Some(Handover::TagTie { tag, sealed, .. }) = one.tie(uid) else { panic!() };
        // the server learns neither the number nor the key
        let told = serde_json::to_string(&one.tie(uid)).unwrap().to_ascii_lowercase();
        assert!(!told.contains(uid) && !told.contains(&"02".repeat(16)) && told.len() <= 512);
        assert_eq!(two.ask("04A1B2C3"), Some(Handover::TagFind { tag: tag.clone() }));
        assert_eq!(two.heard(uid, &tag, Some(&sealed)), Some(None)); assert!(two.find(uid) == Some(a.clone()));
        assert_eq!(two.heard("04a1b2c4", &tag, Some(&sealed)), None, "another tag's");
        // tied again at the second: the newer one counts at both, whichever asks
        two.keep(uid, &b, now() + 5).unwrap();
        let Some(Some(Handover::TagTie { sealed: newer, .. })) = two.heard(uid, &tag, Some(&sealed)) else { panic!("the server has the older one") };
        assert_eq!(one.heard(uid, &tag, Some(&newer)), Some(None)); assert!(one.find(uid) == Some(b));
        // the server has lost it: it is told again
        assert!(matches!(one.heard(uid, &tag, None), Some(Some(Handover::TagTie { .. }))));
        // sealed with another key, put to another tag's place, or nonsense
        let other = stranger.shared(uid).unwrap(); assert_ne!(other, tag);
        assert_eq!(stranger.heard(uid, &other, Some(&newer)), Some(None)); assert!(stranger.find(uid).is_none());
        let moved = two.shared("04a1b2c4").unwrap();
        for bad in [&newer[..], "", "zz"] { assert_eq!(two.heard("04a1b2c4", &moved, Some(bad)), Some(None)); assert!(two.find("04a1b2c4").is_none()); }
        // a hub without the key asks nothing
        assert!(Tags::load(d.join("4"), None).ask(uid).is_none());
        std::fs::remove_dir_all(&d).unwrap();
    }
    #[test] fn a_number_that_changes_every_time_is_not_tied() {
        let mut t = Tags::load("/nonexistent/tags.json".into(), None);
        for bad in ["08a1b2c3", "", "04a1", "04a1b2zz"] { assert!(t.learn(bad, &Label { address: [1; 6], key: [2; 16] }).is_err()); }
        assert!(changes("08a1b2c3") && !changes("08a1b2c3d4e5f6") && !changes("04a1b2c3"));
    }
}
