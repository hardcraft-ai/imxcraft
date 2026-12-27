// SPDX-License-Identifier: Apache-2.0
//! Simulated measurements of a profile. The same seed and scenario always give the same data (HAL-08).
#![forbid(unsafe_code)]
use hub_core::{Adapter, Ageing, Engine, Event, Input, Metric, Ms, Source, Validity, WaveChunk, WaveKind};
use profile::{Pace, Profile, Scenario};
use std::{f64::consts::TAU, sync::Arc};

pub const SAMPLE_US: u32 = 4_000; // 250 samples/s
const CHUNK: u64 = 10; // samples in one radio packet: 40 ms
/// A gap up to this is filled in.
const CATCH_UP_MS: Ms = 5_000;

pub struct Sim { profile: Arc<Profile>, scenario: usize, started: Ms, seed: u64, sample: u64, second: u64, seq: u32, phases: Vec<f64>, link: bool }

impl Sim {
    pub fn new(profile: Arc<Profile>, seed: u64) -> Self { Sim { phases: vec![0.0; profile.simulator.waves.len()], profile, scenario: 0, started: 0, seed, sample: 0, second: 0, seq: 0, link: true } }
    /// False: there is no such scenario.
    pub fn start(&mut self, id: &str, now: Ms) -> bool {
        let Some(n) = self.profile.simulator.scenarios.iter().position(|s| s.id == id) else { return false };
        self.scenario = n; self.started = now; true
    }
    pub fn next(&mut self, now: Ms) { self.scenario = (self.scenario + 1) % self.profile.simulator.scenarios.len(); self.started = now; }
    pub fn scenario(&self) -> &Scenario { &self.profile.simulator.scenarios[self.scenario] }

    /// Repeatable noise in -1..1 for step `n` of `channel`.
    fn noise(&self, channel: u64, n: u64) -> f64 {
        let mut z = self.seed ^ channel.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ n.wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 52) as f64 - 1.0
    }
    /// The value without noise.
    fn level(&self, name: &str, now: Ms) -> f64 {
        let change = self.scenario().change.get(name).map_or(0.0, |(by, secs)| by * (now.saturating_sub(self.started) as f64 / 1e3 / secs.max(0.001)).min(1.0));
        self.profile.simulator.values.get(name).map_or(0.0, |v| v.at) + change
    }
}
fn bell(p: f64, [centre, width, height]: [f64; 3]) -> f64 { let d = (p - centre) / width; height * (-d * d).exp() }

impl Adapter for Sim {
    fn source(&self) -> Source { Source::Sim }
    fn version(&self) -> String { concat!("simulator ", env!("CARGO_PKG_VERSION")).into() }
    fn poll(&mut self, now: Ms) -> Vec<Input> {
        let mut out = vec![];
        let (profile, scenario) = (self.profile.clone(), self.scenario().clone());
        let lost = scenario.link_lost;
        if self.link == lost { self.link = !lost; out.push(Input::Link(self.link)); }
        // Nobody asked for a while, or it was made long after the hub started: go on from now. Making up hours of past samples would
        // stop the hub, and the screen with it, for as long as that takes.
        if now.saturating_sub(self.sample * SAMPLE_US as u64 / 1_000) > CATCH_UP_MS {
            if self.sample == 0 && self.started == 0 { self.started = now; }
            self.sample = now * 1_000 / SAMPLE_US as u64 / CHUNK * CHUNK;
            self.second = now / 1_000;
        }
        let waves = &profile.simulator.waves;
        while (self.sample + CHUNK) * SAMPLE_US as u64 / 1_000 <= now {
            let start = self.sample * SAMPLE_US as u64 / 1_000;
            self.seq += 1; // also counts lost packets, so that the receiver sees the gap
            for (i, w) in waves.iter().enumerate() {
                let pace = match &w.per_minute { Pace::Fixed(n) => *n, Pace::Of(name) => self.level(name, start) };
                let noise = if scenario.disturbed.contains(&w.with) { 0.2 } else { w.noise };
                let samples = (0..CHUNK).map(|n| {
                    self.phases[i] = (self.phases[i] + SAMPLE_US as f64 / 1e6 * pace / 60.0) % 1.0;
                    let p = self.phases[i];
                    (w.base + w.sine * (p * TAU).sin() + w.bells.iter().map(|b| bell(p, *b)).sum::<f64>() + noise * self.noise(100 + i as u64, self.sample + n)).clamp(0.0, 1.0) as f32
                }).collect();
                if lost || scenario.off.contains(&w.with) { continue; }
                let kind: WaveKind = profile.trace(&w.kind).expect("checked");
                out.push(Input::Wave(WaveChunk { kind, start, period_us: SAMPLE_US, seq: self.seq, samples }));
            }
            self.sample += CHUNK;
        }
        while (self.second + 1) * 1_000 <= now {
            self.second += 1;
            if lost { continue; }
            let at = self.second * 1_000;
            for param in profile.all() {
                let q = profile.quantity(param);
                let Some(v) = profile.simulator.values.get(&q.name) else { continue };
                let round = 10f64.powi(q.decimals as i32);
                let value = (((self.level(&q.name, at) + v.noise * self.noise(param.0 as u64, self.second / v.every_s)) * round).round() / round) as f32;
                let validity = if scenario.off.contains(&q.name) { Validity::SensorOff } else if scenario.disturbed.contains(&q.name) { Validity::Questionable } else { Validity::Valid };
                out.push(Input::Metric(Metric { param, value, validity, at, source: Source::Sim }));
            }
        }
        out
    }
}

/// Runs a scenario against the profile's rules, after ten calm seconds; every alarm that starts: seconds after the scenario's start, and the rule.
pub fn alarms(profile: &Arc<Profile>, id: &str, secs: u64) -> Vec<(f64, u16)> {
    let (mut sim, mut e) = (Sim::new(profile.clone(), 7), Engine::new(profile.rules(), Ageing::default()));
    for now in (0..(10 + secs) * 1_000).step_by(50) {
        if now == 10_000 { assert!(sim.start(id, now), "no scenario {id}"); }
        for i in sim.poll(now) { e.input(&i); }
        e.tick(now);
    }
    e.take_log().into_iter().filter_map(|(t, e)| if let Event::Raised { rule, .. } = e { Some((t as f64 / 1e3 - 10.0, rule)) } else { None }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn greenhouse() -> Arc<Profile> { Arc::new(Profile::read(profile::GREENHOUSE).unwrap()) }
    fn raised(id: &str, secs: u64) -> Vec<(f64, u16)> { alarms(&greenhouse(), id, secs) }
    #[test] fn same_seed_same_data() {
        let run = || { let mut s = Sim::new(greenhouse(), 3); assert!(s.start("drought", 0)); (0..200).flat_map(|i| s.poll(i * 77)).collect::<Vec<_>>() };
        assert_eq!(run(), run());
    }
    #[test] fn made_late_it_goes_on_from_now() {
        // back from a sensor to the simulator after ten hours
        let (ten_hours, mut s) = (36_000_000, Sim::new(greenhouse(), 3));
        let mut all = s.poll(ten_hours);
        assert!(all.len() < 100, "{} at once", all.len());
        for i in 1..=20 { all.extend(s.poll(ten_hours + i * 100)); }
        let at: Vec<Ms> = all.iter().filter_map(|i| match i { Input::Wave(w) => Some(w.start), Input::Metric(m) => Some(m.at), _ => None }).collect();
        assert!(at.iter().all(|t| *t + 1_000 >= ten_hours && *t <= ten_hours + 2_000));
        assert!(all.iter().any(|i| matches!(i, Input::Metric(_))) && all.iter().any(|i| matches!(i, Input::Wave(_))));
        // and so after a pause
        assert!(s.poll(2 * ten_hours).len() < 100);
    }
    #[test] fn polling_rhythm_does_not_change_the_waves() {
        let run = |step: usize| { let mut s = Sim::new(greenhouse(), 3); (0..=6_000u64).step_by(step).flat_map(|t| s.poll(t)).filter(|i| matches!(i, Input::Wave(_))).collect::<Vec<_>>() };
        assert_eq!(run(20), run(500));
    }
    #[test] fn stable_and_noisy_never_alarm() { assert!(raised("stable", 300).is_empty()); assert!(raised("noisy", 300).is_empty()); }
    #[test] fn heat_raises_one_alarm() { let r = raised("heat", 60); assert_eq!(r.iter().map(|r| r.1).collect::<Vec<_>>(), [2]); assert!((15.0..25.0).contains(&r[0].0), "{r:?}"); }
    #[test] fn drought_alarms_after_its_delay() { let r = raised("drought", 90); assert_eq!(r.iter().map(|r| r.1).collect::<Vec<_>>(), [3]); assert!((45.0..65.0).contains(&r[0].0), "{r:?}"); }
    #[test] fn sensor_off_is_technical_and_quick() { let r = raised("sensor-off", 30); assert_eq!(r.iter().map(|r| r.1).collect::<Vec<_>>(), [10, 12]); assert!(r[0].0 <= 1.1); }
    #[test] fn radio_loss_first_link_then_values() { let r = raised("radio-loss", 30); assert_eq!((r[0].1, r.len()), (20, 5)); }
}
