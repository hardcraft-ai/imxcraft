// SPDX-License-Identifier: Apache-2.0
//! What is measured, and whether it can be trusted.
use alloc::{string::String, vec::Vec};

/// Milliseconds on a monotonic clock, never wall-clock time (DAT-05).
pub type Ms = u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Param { HeartRate, SpO2, /// The same from another sensor, at another place on the body.
    SpO2Second, RespRate, Temperature, /// Not a vital sign: what a light sensor sees.
    Light }

impl Param {
    pub const ALL: [Param; 6] = [Param::HeartRate, Param::SpO2, Param::SpO2Second, Param::RespRate, Param::Temperature, Param::Light];
    pub fn name(self) -> &'static str {
        match self { Param::HeartRate => "HR", Param::SpO2 => "SpO2", Param::SpO2Second => "SpO2 2", Param::RespRate => "RESP", Param::Temperature => "TEMP", Param::Light => "LUX" }
    }
    pub fn from_name(n: &str) -> Option<Param> { Self::ALL.into_iter().find(|p| p.name() == n) }
    /// UCUM code (MOD-06).
    pub fn unit(self) -> &'static str {
        match self { Param::HeartRate | Param::RespRate => "/min", Param::SpO2 | Param::SpO2Second => "%", Param::Temperature => "Cel", Param::Light => "lx" }
    }
    /// IEEE 11073-10101 code where it has been confirmed (MOD-05).
    pub fn mdc(self) -> Option<u32> {
        match self { Param::HeartRate => Some(147842), Param::SpO2 | Param::SpO2Second => Some(150456), Param::RespRate => Some(151578), Param::Temperature | Param::Light => None }
    }
}

/// Where data comes from; set by the source adapter, never by the user interface (MOD-04).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source { Sim, Replay, Live }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Validity { Valid, Questionable, Invalid, SensorOff }

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metric { pub param: Param, pub value: f32, pub validity: Validity, pub at: Ms, pub source: Source }

/// When a value stops being current (DAT-04).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ageing { pub stale_ms: Ms, pub remove_ms: Ms }
impl Default for Ageing { fn default() -> Self { Ageing { stale_ms: 3_000, remove_ms: 10_000 } } }

/// The only form in which a value may reach a screen: validity cannot be ignored (UI-04, DAT-01..03).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shown {
    NotMeasured,
    Value(f32),
    Questionable(f32),
    Stale { value: f32, age_ms: Ms },
    /// Show `-?-`.
    Missing(Reason),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason { SensorOff, Invalid, TooOld }

impl Metric {
    pub fn shown(&self, now: Ms, ageing: Ageing) -> Shown {
        let age_ms = now.saturating_sub(self.at);
        match self.validity {
            Validity::SensorOff => Shown::Missing(Reason::SensorOff),
            Validity::Invalid => Shown::Missing(Reason::Invalid),
            _ if !self.value.is_finite() => Shown::Missing(Reason::Invalid),
            _ if age_ms > ageing.remove_ms => Shown::Missing(Reason::TooOld),
            _ if age_ms > ageing.stale_ms => Shown::Stale { value: self.value, age_ms },
            Validity::Questionable => Shown::Questionable(self.value),
            Validity::Valid => Shown::Value(self.value),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WaveKind { Ecg, Ppg, Resp, Light }

/// Consecutive samples, scaled 0..1 for display. A jump in `seq` is a gap and must be drawn as one (DAT-07).
#[derive(Clone, Debug, PartialEq)]
pub struct WaveChunk { pub kind: WaveKind, pub start: Ms, pub period_us: u32, pub seq: u32, pub samples: Vec<f32> }

#[derive(Clone, Debug, PartialEq)]
pub enum Input { Metric(Metric), Wave(WaveChunk), /// Radio link between sensors and hub (ALM-27).
    Link(bool) }

/// A source of data: simulator, recording or radio module (HAL-01). Swapping one is configuration, not code.
pub trait Adapter {
    fn source(&self) -> Source;
    fn version(&self) -> String;
    /// Everything that arrived up to `now`.
    fn poll(&mut self, now: Ms) -> Vec<Input>;
}
