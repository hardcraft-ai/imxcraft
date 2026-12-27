// SPDX-License-Identifier: Apache-2.0
//! Alarm sounds (AUD-02..06), played by this process so that a crashed screen cannot silence them (AUD-01).
use std::{io::Write, process::{Child, Command, Stdio}};
use hub::tone::{Play, Rhythm, burst};
use hub_core::Priority;

pub struct Speaker { volume: f32, rhythm: Rhythm, child: Option<Child>, pub fault: bool }
impl Speaker {
    pub fn new(volume: f32) -> Self { Speaker { volume, rhythm: Rhythm::default(), child: None, fault: false } }
    fn stop(&mut self) { if let Some(mut c) = self.child.take() { let _ = c.kill(); let _ = c.wait(); } }
    fn play(&mut self, p: Priority) {
        self.stop();
        if self.volume <= 0.0 { return; }
        let c = Command::new("aplay").args(["-q", "-t", "raw", "-f", "S32_LE", "-r", "48000", "-c", "1"]).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
        self.fault = c.is_err();
        if let Ok(mut c) = c {
            let (mut i, b) = (c.stdin.take().unwrap(), burst(p, self.volume));
            std::thread::spawn(move || { let _ = i.write_all(&b); });
            self.child = Some(c);
        }
    }
    fn act(&mut self, a: Option<Play>) { match a { Some(Play::Stop) => self.stop(), Some(Play::Sound(p)) => self.play(p), None => {} } }
    pub fn set(&mut self, want: Option<Priority>, now: u64) { let a = self.rhythm.set(want, now); self.act(a); }
    pub fn remind(&mut self) { let a = self.rhythm.remind(); self.act(a); }
}
