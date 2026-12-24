// SPDX-License-Identifier: Apache-2.0
//! Alarm sounds (AUD-02..06), played by this process so that a crashed screen cannot silence them (AUD-01).
use std::{io::Write, process::{Child, Command, Stdio}};
use vitals_core::Priority;

const RATE: f32 = 48_000.0;
/// (pulse ms, gap ms, pulses, repeat ms)
fn pattern(p: Priority) -> (f32, f32, u32, u64) {
    match p { Priority::High => (120.0, 80.0, 10, 10_000), Priority::Medium => (180.0, 180.0, 3, 25_000), Priority::Low => (180.0, 180.0, 1, 30_000) }
}
pub fn burst(p: Priority, volume: f32) -> Vec<u8> {
    let (on, off, n, _) = pattern(p);
    let f0 = match p { Priority::High => 660.0, Priority::Medium => 523.0, Priority::Low => 392.0 };
    let mut o = vec![];
    for k in 0..n {
        // the ten pulses of a high alarm come as 3 + 2, twice
        let gap = if p == Priority::High && k % 5 == 2 { off + 170.0 } else if p == Priority::High && k == 4 { off + 520.0 } else { off };
        let len = (on / 1e3 * RATE) as u32;
        for i in 0..len {
            let t = i as f32 / RATE;
            let edge = (i.min(len - i) as f32 / RATE / 0.012).min(1.0);
            let s: f32 = [1.0, 0.7, 0.55, 0.4, 0.25].iter().enumerate().map(|(h, a)| a * (std::f32::consts::TAU * f0 * (h + 1) as f32 * t).sin()).sum::<f32>() / 2.9;
            o.extend(((s * edge * volume * i32::MAX as f32) as i32).to_le_bytes());
        }
        o.extend(std::iter::repeat_n(0u8, (gap / 1e3 * RATE) as usize * 4));
    }
    o
}
pub struct Speaker { volume: f32, playing: Option<(Priority, u64)>, child: Option<Child>, pub fault: bool }
impl Speaker {
    pub fn new(volume: f32) -> Self { Speaker { volume, playing: None, child: None, fault: false } }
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
    pub fn set(&mut self, want: Option<Priority>, now: u64) {
        match (want, self.playing) {
            (None, Some(_)) => { self.stop(); self.playing = None; }
            (Some(p), Some((q, t))) if p == q && now - t < pattern(p).3 => {}
            (Some(p), _) => { self.play(p); self.playing = Some((p, now)); }
            (None, None) => {}
        }
    }
    pub fn remind(&mut self) { if self.playing.is_none() { self.play(Priority::Low); } }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn pulse_timing_is_inside_the_published_ranges() {
        let (on, off, n, _) = pattern(Priority::High); assert!((75.0..=200.0).contains(&on) && (50.0..=125.0).contains(&off) && n == 10);
        let (on, off, n, _) = pattern(Priority::Medium); assert!((125.0..=250.0).contains(&on) && (125.0..=250.0).contains(&off) && n == 3);
        assert!(pattern(Priority::High).3 <= pattern(Priority::Medium).3 && pattern(Priority::Medium).3 <= pattern(Priority::Low).3);
        assert!(burst(Priority::High, 1.0).chunks(4).all(|c| i32::from_le_bytes(c.try_into().unwrap()).unsigned_abs() < i32::MAX as u32));
    }
}
