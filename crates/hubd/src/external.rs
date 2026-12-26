// SPDX-License-Identifier: Apache-2.0
//! Measurements from a separate adapter program over `source.sock` (HAL-01).
use hub_ipc::{FromHub, FromSource, Peer, SOURCE_PROTOCOL};
use std::os::unix::net::UnixListener;
use vitals_core::*;

pub struct External { listener: UnixListener, peer: Option<Peer>, greeted: bool, version: String, link: bool, last: [Option<(u32, Ms)>; 4], sensor: Option<(Ms, hub_ipc::Sensor)> }
impl External {
    pub fn new(listener: UnixListener) -> Self { External { listener, peer: None, greeted: false, version: "no adapter".into(), link: true, last: [None; 4], sensor: None } }
    /// An adapter has said hello and is still there.
    pub fn ready(&self) -> bool { self.greeted }
    /// None when nothing has been told for ten seconds.
    pub fn sensor(&self, now: Ms) -> Option<hub_ipc::Sensor> { self.sensor.as_ref().filter(|(at, _)| self.link && now - at < 10_000).map(|(_, s)| s.clone()) }
    pub fn close(&mut self) { self.peer = None; self.greeted = false; self.link = true; }
}
impl Adapter for External {
    fn source(&self) -> Source { Source::Live }
    fn version(&self) -> String { self.version.clone() }
    fn poll(&mut self, now: Ms) -> Vec<Input> {
        let mut out = vec![];
        // a new adapter replaces the old one
        while let Ok((s, _)) = self.listener.accept() { self.peer = Peer::new(s).ok(); self.greeted = false; self.last = [None; 4]; }
        let mut link = self.link;
        if let Some(p) = &mut self.peer {
            for m in p.receive::<FromSource>() {
                match m {
                    FromSource::Hello { protocol: SOURCE_PROTOCOL, name, version } => { self.greeted = true; link = true; self.version = format!("{name} {version}"); }
                    FromSource::Hello { protocol, .. } => { p.send(&FromHub::Refused { why: format!("protocol {protocol}, this hub speaks {SOURCE_PROTOCOL}") }); p.open = false; }
                    _ if !self.greeted => { p.send(&FromHub::Refused { why: "say hello first".into() }); p.open = false; }
                    FromSource::Link { up } => link = up,
                    FromSource::Sensor(s) => self.sensor = Some((now, s)),
                    FromSource::Metric { name, value, validity, age_ms } => {
                        let Some(param) = Param::from_name(&name) else { p.send(&FromHub::Refused { why: format!("unknown measurement {name}") }); continue };
                        let validity = match (validity.as_str(), value) { ("sensor_off", _) => Validity::SensorOff, ("valid", Some(_)) => Validity::Valid, ("questionable", Some(_)) => Validity::Questionable, _ => Validity::Invalid };
                        out.push(Input::Metric(Metric { param, value: value.unwrap_or(f32::NAN), validity, at: now.saturating_sub(age_ms), source: Source::Live }));
                    }
                    FromSource::Wave { kind, age_ms, period_us, seq, samples } => {
                        let Some(k) = ["ecg", "ppg", "resp", "light"].iter().position(|n| *n == kind) else { continue };
                        // consecutive packets are joined by sample count, which removes the jitter of their arrival
                        let arrived = now.saturating_sub(age_ms);
                        let start = match self.last[k] { Some((s, end)) if seq == s.wrapping_add(1) && end.abs_diff(arrived) < 200 => end, _ => arrived };
                        self.last[k] = Some((seq, start + samples.len() as u64 * period_us as u64 / 1_000));
                        out.push(Input::Wave(WaveChunk { kind: [WaveKind::Ecg, WaveKind::Ppg, WaveKind::Resp, WaveKind::Light][k], start, period_us, seq, samples: samples.iter().map(|v| *v as f32 / 1_000.0).collect() }));
                    }
                }
            }
            if !p.open { self.peer = None; self.greeted = false; }
        }
        if self.peer.is_none() { link = false; }
        if link != self.link { self.link = link; out.push(Input::Link(link)); }
        out
    }
}
