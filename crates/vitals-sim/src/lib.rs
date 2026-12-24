// SPDX-License-Identifier: Apache-2.0
//! Simulated patient. The same seed and scenario always give the same data (HAL-08).
#![forbid(unsafe_code)]
use vitals_core::{Adapter, Input, Metric, Ms, Param, Source, Validity, WaveChunk, WaveKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scenario { Stable, Desaturation, Tachycardia, SensorOff, RadioLoss, Noisy }
impl Scenario {
    pub const ALL: [Scenario; 6] = [Scenario::Stable, Scenario::Desaturation, Scenario::Tachycardia, Scenario::SensorOff, Scenario::RadioLoss, Scenario::Noisy];
    pub fn id(self) -> &'static str {
        match self { Scenario::Stable => "stable", Scenario::Desaturation => "desaturation", Scenario::Tachycardia => "tachycardia", Scenario::SensorOff => "sensor-off", Scenario::RadioLoss => "radio-loss", Scenario::Noisy => "noisy" }
    }
    pub fn from_id(id: &str) -> Option<Self> { Self::ALL.into_iter().find(|s| s.id() == id) }
}

pub const SAMPLE_US: u32 = 4_000; // 250 samples/s
const CHUNK: u64 = 10; // samples in one radio packet: 40 ms

pub struct Sim { scenario: Scenario, started: Ms, seed: u64, sample: u64, second: u64, seq: u32, beat: f64, breath: f64, link: bool }

impl Sim {
    pub fn new(seed: u64) -> Self { Sim { scenario: Scenario::Stable, started: 0, seed, sample: 0, second: 0, seq: 0, beat: 0.0, breath: 0.0, link: true } }
    pub fn start(&mut self, s: Scenario, now: Ms) { self.scenario = s; self.started = now; }
    pub fn scenario(&self) -> Scenario { self.scenario }

    /// Repeatable noise in -1..1 for step `n` of `channel`.
    fn noise(&self, channel: u64, n: u64) -> f64 {
        let mut z = self.seed ^ channel.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ n.wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 52) as f64 - 1.0
    }
    /// 0 at the start of the scenario, 1 after `secs`.
    fn ramp(&self, now: Ms, secs: f64) -> f64 { (now.saturating_sub(self.started) as f64 / 1e3 / secs).min(1.0) }
    fn heart_rate(&self, now: Ms) -> f64 {
        match self.scenario { Scenario::Tachycardia => 74.0 + 92.0 * self.ramp(now, 15.0), Scenario::Desaturation => 74.0 + 24.0 * self.ramp(now, 30.0), _ => 74.0 }
    }
    fn spo2(&self, now: Ms) -> f64 { if self.scenario == Scenario::Desaturation { 97.0 - 16.0 * self.ramp(now, 25.0) } else { 97.0 } }
    fn resp_rate(&self, now: Ms) -> f64 { if self.scenario == Scenario::Desaturation { 16.0 + 8.0 * self.ramp(now, 30.0) } else { 16.0 } }
    fn off(&self) -> bool { self.scenario == Scenario::SensorOff }
}

fn bump(p: f64, c: f64, w: f64) -> f64 { let d = (p - c) / w; (-d * d).exp() }
/// P, Q, R, S and T as a sum of Gaussians over one beat.
fn ecg(p: f64) -> f64 { 0.3 + 0.07 * bump(p, 0.18, 0.03) - 0.07 * bump(p, 0.265, 0.009) + 0.62 * bump(p, 0.29, 0.011) - 0.14 * bump(p, 0.316, 0.011) + 0.13 * bump(p, 0.52, 0.05) }
/// The pulse arrives at the finger after the R peak.
fn ppg(p: f64) -> f64 { let p = (p + 0.55) % 1.0; 0.12 + 0.74 * bump(p, 0.3, 0.11) + 0.3 * bump(p, 0.56, 0.12) }

impl Adapter for Sim {
    fn source(&self) -> Source { Source::Sim }
    fn version(&self) -> String { concat!("simulator ", env!("CARGO_PKG_VERSION")).into() }
    fn poll(&mut self, now: Ms) -> Vec<Input> {
        let mut out = vec![];
        let lost = self.scenario == Scenario::RadioLoss;
        if self.link == lost { self.link = !lost; out.push(Input::Link(self.link)); }
        while (self.sample + CHUNK) * SAMPLE_US as u64 / 1_000 <= now {
            let start = self.sample * SAMPLE_US as u64 / 1_000;
            let mut w = [vec![], vec![], vec![]];
            for _ in 0..CHUNK {
                let dt = SAMPLE_US as f64 / 1e6;
                let rate = self.heart_rate(start) * (1.0 + 0.03 * (self.breath * std::f64::consts::TAU).sin());
                self.beat = (self.beat + dt * rate / 60.0) % 1.0;
                self.breath = (self.breath + dt * self.resp_rate(start) / 60.0) % 1.0;
                let n = self.noise(1, self.sample) * if self.scenario == Scenario::Noisy { 0.2 } else { 0.006 };
                w[0].push(if self.off() { 0.3 } else { (ecg(self.beat) + n).clamp(0.0, 1.0) } as f32);
                w[1].push(ppg(self.beat) as f32);
                w[2].push((0.5 + 0.38 * (self.breath * std::f64::consts::TAU).sin()) as f32);
                self.sample += 1;
            }
            self.seq += 1; // also counts lost packets, so that the receiver sees the gap
            if lost { continue; }
            for (kind, samples) in [WaveKind::Ecg, WaveKind::Ppg, WaveKind::Resp].into_iter().zip(w) {
                if self.off() && kind != WaveKind::Ppg { continue; }
                out.push(Input::Wave(WaveChunk { kind, start, period_us: SAMPLE_US, seq: self.seq, samples }));
            }
        }
        while (self.second + 1) * 1_000 <= now {
            self.second += 1;
            if lost { continue; }
            let at = self.second * 1_000;
            let chest = if self.off() { Validity::SensorOff } else if self.scenario == Scenario::Noisy { Validity::Questionable } else { Validity::Valid };
            for (i, (param, v, validity)) in [
                (Param::HeartRate, self.heart_rate(at) + 1.4 * self.noise(2, self.second), chest),
                (Param::SpO2, self.spo2(at) + 0.6 * self.noise(3, self.second), Validity::Valid),
                (Param::RespRate, self.resp_rate(at) + 0.7 * self.noise(4, self.second), chest),
                (Param::Temperature, 36.8 + 0.04 * self.noise(5, self.second / 30), Validity::Valid),
            ].into_iter().enumerate() {
                let value = if i == 3 { (v * 10.0).round() / 10.0 } else { v.round() } as f32;
                out.push(Input::Metric(Metric { param, value, validity, at, source: Source::Sim }));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vitals_core::{Ageing, Engine, Event, Priority, demo_rules};

    /// Runs a scenario against the demo rules; returns (seconds after its start, event).
    fn play(s: Scenario, secs: u64) -> Vec<(f64, Event)> {
        let (mut sim, mut e) = (Sim::new(7), Engine::new(demo_rules(), Ageing::default()));
        for now in (0..(10 + secs) * 1_000).step_by(50) {
            if now == 10_000 { sim.start(s, now); }
            for i in sim.poll(now) { e.input(&i); }
            e.tick(now);
        }
        e.take_log().into_iter().map(|(t, e)| (t as f64 / 1e3 - 10.0, e)).collect()
    }
    fn raised(s: Scenario, secs: u64) -> Vec<(u16, Priority, f64)> {
        play(s, secs).into_iter().filter_map(|(t, e)| if let Event::Raised { rule, priority, .. } = e { Some((rule, priority, t)) } else { None }).collect()
    }
    #[test] fn same_seed_same_data() {
        let run = || { let mut s = Sim::new(3); s.start(Scenario::Desaturation, 0); (0..200).flat_map(|i| s.poll(i * 77)).collect::<Vec<_>>() };
        assert_eq!(run(), run());
    }
    #[test] fn polling_rhythm_does_not_change_the_waves() {
        let run = |step: usize| { let mut s = Sim::new(3); (0..=6_000u64).step_by(step).flat_map(|t| s.poll(t)).filter(|i| matches!(i, Input::Wave(_))).collect::<Vec<_>>() };
        assert_eq!(run(20), run(500));
    }
    #[test] fn stable_and_noisy_never_alarm() { assert!(raised(Scenario::Stable, 300).is_empty()); assert!(raised(Scenario::Noisy, 300).is_empty()); }
    #[test] fn tachycardia_raises_one_high_alarm() { let r = raised(Scenario::Tachycardia, 60); assert_eq!(r.len(), 1); assert_eq!((r[0].0, r[0].1), (2, Priority::High)); }
    #[test] fn desaturation_alarms_after_its_delay() { let r = raised(Scenario::Desaturation, 90); assert_eq!(r.len(), 1, "{r:?}"); assert_eq!(r[0].0, 3); assert!((45.0..65.0).contains(&r[0].2), "{r:?}"); }
    #[test] fn sensor_off_is_technical_and_quick() { let r = raised(Scenario::SensorOff, 30); assert_eq!(r.iter().map(|r| r.0).collect::<Vec<_>>(), [10, 12]); assert!(r[0].2 <= 1.1); }
    #[test] fn radio_loss_first_link_then_values() { let r = raised(Scenario::RadioLoss, 30); assert_eq!(r[0].0, 20); assert_eq!(r.len(), 5); }
}
