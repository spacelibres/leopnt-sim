//! Timing contract for the explicit single-ADC diagnostic transmitter.
//! PSS at sample zero on all transmitter clocks; reception offsets are
//! measured from IQ. V11 models arrival at a moving receiver. Its diagnostic
//! declaration determines whether the same integer ticks represent a snapshot.
use super::{invalid, Global, Metadata, ReceivedRecord};
use crate::ephemeris::ocm::Epoch;
use crate::{simulation::DOWNLINK_BAND_HZ, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct BurstCapture {
    diagnostic: bool,
    model: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    envelope_model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rf_reference: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    port_model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) propagation_model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) snapshot_ticks_equivalent: Option<bool>,
    pub(super) utc: String,
    clock_id: String,
    pub(super) end_tick_exclusive: u64,
    delay_sigma_m: Option<f64>,
    diagnostic_frequency_hz: f64,
    carrier_source: String,
    rf_carrier_hz: (),
}

impl BurstCapture {
    pub(super) fn rf_window(&self) -> Option<[f64; 2]> {
        if self.rf_reference.as_deref() != Some("complex_baseband_center") {
            return None;
        }
        let half = f64::from(crate::iq::SAMPLE_RATE_HZ) / 2.;
        Some([
            self.diagnostic_frequency_hz - half,
            self.diagnostic_frequency_hz + half,
        ])
    }

    pub(super) fn validate(&self, meta: &Metadata) -> Result<()> {
        let Global {
            offset,
            channels,
            sha512,
            ..
        } = &meta.global;
        let version = meta
            .global
            .extensions
            .first()
            .and_then(|e| e.version.as_deref());
        if !self.diagnostic
            || !matches!(
                (version, self.model.as_str(), self.snapshot_ticks_equivalent),
                (
                    Some("11.0.0" | "12.0.0"),
                    "common_pss_epoch_moving_phase_center",
                    Some(_)
                ) | (
                    Some("6.0.0" | "7.0.0" | "8.0.0" | "9.0.0" | "10.0.0"),
                    "common_pss_epoch_frozen_geometry",
                    None
                )
            )
            || !matches!(
                (
                    version,
                    self.envelope_model.as_deref(),
                    self.rf_reference.as_deref(),
                    self.port_model.as_deref()
                ),
                (Some("6.0.0"), None, None, None)
                    | (
                        Some("7.0.0"),
                        Some("one_way_constant_range_rate"),
                        None,
                        None
                    )
                    | (
                        Some("8.0.0"),
                        Some("one_way_constant_range_rate"),
                        Some("complex_baseband_center"),
                        None
                    )
                    | (
                        Some("9.0.0" | "10.0.0" | "11.0.0"),
                        Some("one_way_constant_range_rate"),
                        Some("complex_baseband_center"),
                        Some("te10_per_received_harmonic")
                    )
                    | (
                        Some("12.0.0"),
                        Some("constant_receive_time_range_rate"),
                        Some("complex_baseband_center"),
                        Some("te10_at_pss_arrival")
                    )
            )
            || !matches!(
                (version, self.propagation_model.as_deref()),
                (
                    Some("10.0.0" | "11.0.0" | "12.0.0"),
                    Some("wgs84_rotating_earth")
                ) | (Some("6.0.0" | "7.0.0" | "8.0.0" | "9.0.0"), None)
            )
            || self.clock_id != "virtual-receiver"
            || self.end_tick_exclusive == 0
            || self
                .delay_sigma_m
                .is_some_and(|s| !s.is_finite() || s <= 0.)
            || self.carrier_source != "user_supplied"
            || !(DOWNLINK_BAND_HZ[0] as f64..=DOWNLINK_BAND_HZ[1] as f64)
                .contains(&self.diagnostic_frequency_hz)
            || *channels != Some(1)
            || *offset != 0
            || sha512.is_none()
            || !matches!(meta.captures.as_slice(), [s] if s.start == 0 && s.hardware_index.is_none() && s.frequency.is_none() && s.utc.is_none())
        {
            return Err(invalid(
                "invalid diagnostic Code 5 burst clock, capture layout or model inputs",
            ));
        }
        if self.rf_window().is_some_and(|[low, high]| {
            low < DOWNLINK_BAND_HZ[0] as f64 || high > DOWNLINK_BAND_HZ[1] as f64
        }) {
            return Err(invalid(
                "the nominal 250 MHz diagnostic RF window extends beyond 10.7-12.7 GHz",
            ));
        }
        Epoch::parse_utc(&self.utc)?;
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct BurstObservations {
    fleets: BTreeMap<u16, Vec<Value>>,
    excluded: Vec<Value>,
}
impl BurstObservations {
    pub(super) fn observe(
        &mut self,
        capture: &BurstCapture,
        record: &ReceivedRecord,
    ) -> Result<()> {
        let (Some(sigma), Some(xyz), Some(digest), Some(utc)) = (
            capture.delay_sigma_m,
            record.satellite_position_ecef_m,
            &record.allocation_sha256,
            &record.message_utc,
        ) else {
            self.excluded.push(json!({"fleet_number":record.fleet_number,"reason":"missing timing uncertainty or verified state"}));
            return Ok(());
        };
        let tick = record
            .window_sample_start
            .checked_add(record.pss_sample_offset.round() as u64)
            .ok_or_else(|| invalid("burst PSS index overflow"))?;
        if Epoch::parse_utc(utc)?.canonical_utc != Epoch::parse_utc(&capture.utc)?.canonical_utc
            || tick == 0
            || tick >= capture.end_tick_exclusive
        {
            self.excluded.push(json!({"fleet_number":record.fleet_number,"reason":"PSS or Code 5 epoch outside the declared timing contract"}));
            return Ok(());
        }
        let metres_per_sample =
            crate::doppler::SPEED_OF_LIGHT_M_S / f64::from(crate::iq::SAMPLE_RATE_HZ);
        let mut row = json!({
            "fleet_number":record.fleet_number, "name":format!("fleet {}", record.fleet_number),
            "utc":capture.utc, "clock_id":capture.clock_id, "latch_tick":capture.end_tick_exclusive-1,
            "geometry_source":"decoded_code5", "code5_allocation_sha256":digest, "satellite_ecef_m":xyz,
            "h3_search_center_ecef_m":record.ground_vector_ecef_m.filter(|_| record.h3_reference["status"]=="available"),
            "state_gps_ns":record.decoded_gps_ns.map(|n| n.to_string()), "pss_receive_tick":tick,
            "pseudorange_m":tick as f64 * metres_per_sample, "sigma_m":sigma.hypot(metres_per_sample / 12.0_f64.sqrt())
        });
        if let Some(model) = &capture.propagation_model {
            row["propagation_model"] = json!(model);
        }
        if let Some(equivalent) = capture.snapshot_ticks_equivalent {
            row["snapshot_ticks_equivalent"] = json!(equivalent);
        }
        self.fleets
            .entry(record.fleet_number)
            .or_default()
            .push(row);
        Ok(())
    }

    pub(super) fn finish(mut self, capture: &BurstCapture) -> Value {
        let mut rows = Vec::new();
        for (fleet, mut matches) in self.fleets {
            if matches.len() == 1 {
                rows.append(&mut matches);
            } else {
                self.excluded.push(json!({"fleet_number":fleet,"reason":"multiple arrivals with the same fleet at this transmit epoch"}));
            }
        }
        let ticks = rows.iter().filter_map(|r| r["pss_receive_tick"].as_u64());
        let span = (rows.len() >= 2).then(|| ticks.clone().max().unwrap() - ticks.min().unwrap());
        let mut missing = Vec::new();
        if capture.delay_sigma_m.is_none() {
            missing.push("diagnostic_delay_uncertainty");
        }
        if rows.len() < 4 {
            missing.push("four_independent_verified_burst_arrivals");
        }
        let reason = if capture.snapshot_ticks_equivalent == Some(false) {
            missing.push("independent_receiver_motion_between_arrivals");
            "Moving phase-centre PSS arrivals. The source reports a changed ADC tick. The observations refer to different receiver positions."
        } else if capture.snapshot_ticks_equivalent == Some(true) {
            "Moving phase-centre PSS arrivals. The diagnostic source reports the same quantized PSS schedule for a fixed reference at emission. The receiver independently detects its own peaks."
        } else if capture.propagation_model.is_some() {
            "Simultaneous virtual emissions with individual PSS arrivals. Geometry uses fixed endpoints with Earth rotation during flight time. The last ADC tick closes the receive batch."
        } else {
            "Simultaneous virtual transmission at the decoded message epoch. Each PSS arrival has its own measured time. The last ADC tick closes the common frozen-geometry batch."
        };
        json!({"epoch_utc":capture.utc,"receive_span_ticks":span,
            "span_reason":span.is_none().then_some("requires_two_distinct_ranged_fleets"),"observations":rows,"excluded":self.excluded,"missing_inputs":missing,
            "reason":reason})
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // Diagnostic only. Use a previously verified allocation from the shipped
    // transmitter, then exercise clock, identity and missing-state exclusions.
    #[test]
    fn duplicate_burst_never_adds_an_independent_range() {
        let input: Value = serde_json::from_str(include_str!(
            "../../../viewer/web/reports/four-code5-diagnostic.json"
        ))
        .unwrap();
        let a = &input["snapshots"][0]["channels"][0]["allocation"];
        let words: Vec<String> = serde_json::from_value(a["codewords_hex"].clone()).unwrap();
        let v =
            crate::code5::VerifiedAllocation::parse(a["h1_hex"].as_str().unwrap(), &words).unwrap();
        let utc = input["snapshots"][0]["utc"].as_str().unwrap();
        let b: BurstCapture = serde_json::from_value(json!({"diagnostic":true,"model":"common_pss_epoch_frozen_geometry",
            "utc":utc,"clock_id":"virtual-receiver","end_tick_exclusive":120,"delay_sigma_m":1.5,
            "diagnostic_frequency_hz":12.7e9,"carrier_source":"user_supplied","rf_carrier_hz":null})).unwrap();
        let mut rec = ReceivedRecord {
            retained_allocation: None,
            satellite_velocity_ecef_m_s: None,
            channel_index: 0,
            allocation_sha256: Some(v.digest),
            allocation_phase_reference: "training_pilots",
            interference_cancellation: None,
            fleet_number: v.record.fleet_number,
            counter: v.record.counter,
            decoded_gps_ns: v.record.gps.total_nanoseconds(),
            message_utc: Some(utc.into()),
            satellite_position_ecef_m: Some(v.record.orbital_state.position),
            ground_vector_ecef_m: v.record.ground_vector,
            h3_reference: crate::h3grid::search_reference(v.record.ground_vector),
            window_sample_start: 100,
            pss_sample_offset: 0.25,
            pss_score: None,
            pss_sample: super::super::PssSample::from_storage(100, None),
            pilot_symbol_interval: super::super::PilotSymbolInterval::from_tracking(None),
            pilot_carrier: None,
            pilot_carrier_reason: None,
            pss_spectrum: super::super::PssSpectrum::at(&[], 0),
        };
        let mut obs = BurstObservations::default();
        obs.observe(&b, &rec).unwrap();
        rec.pss_sample_offset = 2.0;
        obs.observe(&b, &rec).unwrap();
        let out = obs.finish(&b);
        assert_eq!(out["observations"], json!([]));
        assert!(out["receive_span_ticks"].is_null());
        assert!(out["span_reason"].is_string());
        assert_eq!(out["excluded"].as_array().unwrap().len(), 1);
        rec.message_utc = Some("2026-11-29T13:42:42.000000001Z".into());
        let mut mismatch = BurstObservations::default();
        mismatch.observe(&b, &rec).unwrap();
        rec.message_utc = None;
        mismatch.observe(&b, &rec).unwrap();
        let out = mismatch.finish(&b);
        assert_eq!(out["observations"], json!([]));
        assert_eq!(out["excluded"].as_array().unwrap().len(), 2);
    }
}
