// SPDX-License-Identifier: Apache-2.0
//! The alarm sounds (AUD-02..06), as samples to play.
use hub_core::Priority;

pub const RATE: f32 = 48_000.0;
/// (pulse ms, gap ms, pulses, repeat ms)
fn pattern(p: Priority) -> (f32, f32, u32, u64) {
    match p { Priority::High => (120.0, 80.0, 10, 10_000), Priority::Medium => (180.0, 180.0, 3, 25_000), Priority::Low => (180.0, 180.0, 1, 30_000) }
}
/// How often the sound comes while the alarm lasts.
pub fn repeat_ms(p: Priority) -> u64 { pattern(p).3 }
/// One sound, -1..1.
pub fn samples(p: Priority, volume: f32) -> Vec<f32> {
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
            o.push(s * edge * volume);
        }
        o.extend(std::iter::repeat_n(0.0, (gap / 1e3 * RATE) as usize));
    }
    o
}
/// The same as 32-bit integers, least significant byte first.
pub fn burst(p: Priority, volume: f32) -> Vec<u8> { samples(p, volume).into_iter().flat_map(|s| ((s * i32::MAX as f32) as i32).to_le_bytes()).collect() }

/// When to sound: over and over while the alarm lasts, and at once when it changes.
#[derive(Default)]
pub struct Rhythm { playing: Option<(Priority, u64)> }
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Play { Stop, Sound(Priority) }
impl Rhythm {
    pub fn set(&mut self, want: Option<Priority>, now: u64) -> Option<Play> {
        match (want, self.playing) {
            (None, Some(_)) => { self.playing = None; Some(Play::Stop) }
            (Some(p), Some((q, t))) if p == q && now - t < repeat_ms(p) => None,
            (Some(p), _) => { self.playing = Some((p, now)); Some(Play::Sound(p)) }
            (None, None) => None,
        }
    }
    /// The reminder that sounds are paused; never over an alarm.
    pub fn remind(&self) -> Option<Play> { self.playing.is_none().then_some(Play::Sound(Priority::Low)) }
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
    #[test] fn sounds_at_once_and_again_and_stops() {
        let mut r = Rhythm::default();
        let seen: Vec<_> = [(None, 0), (Some(Priority::Low), 10), (Some(Priority::Low), 20), (Some(Priority::High), 30), (Some(Priority::High), 30 + repeat_ms(Priority::High)), (None, 20_000), (None, 20_020)].map(|(w, t)| r.set(w, t)).into();
        assert_eq!(seen, [None, Some(Play::Sound(Priority::Low)), None, Some(Play::Sound(Priority::High)), Some(Play::Sound(Priority::High)), Some(Play::Stop), None]);
        assert_eq!(r.remind(), Some(Play::Sound(Priority::Low)));
    }
}
