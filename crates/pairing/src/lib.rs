// SPDX-License-Identifier: Apache-2.0
//! What hubs do about sensors besides measuring with them. Nothing here knows a radio, a camera, a disk or an operating system:
//! random numbers and the place where ties are kept come from the caller, so that a phone runs the same code.
pub mod air;
pub mod give;
pub mod handover;
pub mod near;
pub mod program;
pub mod remote;
pub mod tags;
use hub_ipc::FromSource;
use sensor_proto::{Message, Validity};

/// What came from the sensor, as a hub wants it.
pub fn for_hub(seq: u32, age_ms: u16, m: &Message) -> Option<FromSource> {
    let age_ms = age_ms as u64;
    Some(match m {
        Message::Value { what, validity, milli } => FromSource::Metric {
            name: format!("#{what}"),
            value: matches!(validity, Validity::Valid | Validity::Questionable).then_some(*milli as f32 / 1_000.0),
            validity: match validity { Validity::Valid => "valid", Validity::Questionable => "questionable", Validity::Invalid => "invalid", Validity::SensorOff => "sensor_off" }.into(), age_ms },
        Message::Wave { what, period_us, samples } => FromSource::Wave { kind: format!("#{what}"), age_ms, period_us: *period_us, seq, samples: samples.to_vec() },
        // of the sensor's program, no measurement
        Message::Runs { .. } | Message::Image { .. } => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn a_value_without_validity_is_no_value() {
        let m = for_hub(1, 5, &Message::Value { what: sensor_proto::LIGHT, validity: Validity::SensorOff, milli: 0 });
        assert_eq!(m, Some(FromSource::Metric { name: "#5".into(), value: None, validity: "sensor_off".into(), age_ms: 5 }));
    }
}
