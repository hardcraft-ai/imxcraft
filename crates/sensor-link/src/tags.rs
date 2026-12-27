// SPDX-License-Identifier: Apache-2.0
//! NFC tags that stand for a sensor's label: a tag shown soon after a label was read is tied to that sensor, and
//! from then on the tag alone pairs it. Any tag or card with a number of its own will do; nothing but the number is used.
//!
//! The file keeps the labels, keys included, because a tag cannot carry them: it is for root only. The numbers are kept as
//! salted digests, so that the file does not list anybody's cards; a four-byte number can still be found by trying them all.
//! A tag's number can be copied. It proves no more than that somebody was at the reader.
use sensor_proto::Label;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{io::Write, os::unix::fs::OpenOptionsExt, path::PathBuf};

const MOST: usize = 32;

#[derive(Serialize, Deserialize, Default, Clone)]
struct Kept { salt: String, tags: Vec<(String, String)> }
pub struct Tags { path: PathBuf, kept: Kept }

/// ISO 14443 gives phones and some cards a new four-byte number beginning with 08 every time: nothing can be tied to it.
pub fn changes(uid: &str) -> bool { uid.len() == 8 && uid.starts_with("08") }
fn sound(uid: &str) -> bool { (8..=20).contains(&uid.len()) && uid.len() % 2 == 0 && uid.bytes().all(|b| b.is_ascii_hexdigit()) }

impl Tags {
    pub fn load(path: PathBuf) -> Tags {
        let mut kept: Kept = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).map_err(|e| eprintln!("{}: {e}", path.display())).ok()).unwrap_or_default();
        if kept.salt.is_empty() { kept.salt = crate::random().map(|b| format!("{b:02x}")).concat(); }
        Tags { path, kept }
    }
    fn digest(&self, uid: &str) -> String {
        Sha256::new().chain_update(&self.kept.salt).chain_update(uid.to_ascii_lowercase()).finalize().iter().map(|b| format!("{b:02x}")).collect()
    }
    pub fn find(&self, uid: &str) -> Option<Label> {
        let d = self.digest(uid);
        self.kept.tags.iter().find(|t| t.0 == d).and_then(|t| Label::parse(&t.1))
    }
    /// The tag stands for this sensor from now on, also when it stood for another one.
    pub fn learn(&mut self, uid: &str, label: &Label) -> std::io::Result<()> {
        if !sound(uid) || changes(uid) { return Err(std::io::Error::other("a number that cannot be used")); }
        let (d, mut new) = (self.digest(uid), self.kept.clone());
        new.tags.retain(|t| t.0 != d);
        if new.tags.len() == MOST { new.tags.remove(0); }
        new.tags.push((d, label.text().as_str().into()));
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
        let mut t = Tags::load(p.clone());
        assert!(t.find("04a1b2c3").is_none());
        t.learn("04a1b2c3", &a).unwrap(); t.learn("04a1b2c3d4e5f6", &a).unwrap(); t.learn("04A1B2C3", &b).unwrap();
        let t = Tags::load(p.clone());
        assert!(t.find("04a1b2c3") == Some(b) && t.find("04a1b2c3d4e5f6") == Some(a) && t.find("04a1b2c4").is_none());
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
        assert!(!String::from_utf8(std::fs::read(&p).unwrap()).unwrap().contains("04a1b2c3"));
        std::fs::remove_dir_all(p.parent().unwrap()).unwrap();
    }
    #[test] fn a_number_that_changes_every_time_is_not_tied() {
        let mut t = Tags::load("/nonexistent/tags.json".into());
        for bad in ["08a1b2c3", "", "04a1", "04a1b2zz"] { assert!(t.learn(bad, &Label { address: [1; 6], key: [2; 16] }).is_err()); }
        assert!(changes("08a1b2c3") && !changes("08a1b2c3d4e5f6") && !changes("04a1b2c3"));
    }
}
