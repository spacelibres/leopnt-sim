//! Traceable RF input calibration for an individual ADC lane and capture span.

use super::PilotCarrier;
use crate::{iq::SAMPLE_RATE_HZ, simulation::DOWNLINK_BAND_HZ};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::BTreeMap, ops::Range};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::iq) struct Input {
    segment_start: String,
    channel_index: u64,
    nominal_center_frequency_hz: f64,
    reference_plane: String,
    source: String,
    sample_start: String,
    sample_end_exclusive: String,
    declared_bound_hz: f64,
    endpoints: [Tone; 2],
    holdout: Vec<Tone>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct Tone {
    adc_hz_nominal: f64,
    known_rf_hz: f64,
}

#[derive(Serialize)]
pub(in crate::iq) struct Fit {
    source: String,
    reference_plane: String,
    nominal_center_frequency_hz: f64,
    adc_interval_hz: [f64; 2],
    rf_at_lower_adc_hz: f64,
    rf_hz_per_adc_hz: f64,
    declared_bound_hz: f64,
    holdout_count: usize,
    max_holdout_residual_hz: f64,
    sample_start: String,
    sample_end_exclusive: String,
    #[serde(skip)]
    window: Range<u64>,
}

#[derive(Deserialize, Serialize)]
pub(in crate::iq) struct Received {
    received_rf_hz: f64,
    formal_sigma_hz: f64,
    declared_calibration_bound_hz: f64,
    source: String,
    reference_plane: String,
    adc_support_start: String,
    adc_support_end_exclusive: String,
}

#[derive(Serialize)]
pub(in crate::iq) struct Pair {
    reference_received_hz: f64,
    second_received_hz: f64,
    second_minus_reference_hz: f64,
    declared_calibration_bound_sum_hz: f64,
    formal_sigma_sum_hz: f64,
    #[serde(skip)]
    pub(in crate::iq) readings: [Reading; 2],
}

#[derive(Clone, Copy)]
pub(in crate::iq) struct Reading {
    pub(in crate::iq) hz: f64,
    pub(in crate::iq) formal_sigma_hz: f64,
    pub(in crate::iq) calibration_bound_hz: f64,
}

fn in_rf_band(hz: f64) -> bool {
    (DOWNLINK_BAND_HZ[0] as f64..=DOWNLINK_BAND_HZ[1] as f64).contains(&hz)
}

impl Tone {
    fn valid(self) -> bool {
        self.adc_hz_nominal.abs() < f64::from(SAMPLE_RATE_HZ) * 0.5 && in_rf_band(self.known_rf_hz)
    }
}

impl Fit {
    fn from_input(mut input: Input) -> Result<Self, &'static str> {
        let lo = input
            .sample_start
            .parse::<u64>()
            .map_err(|_| "rf_frequency_span_invalid")?;
        let hi = input
            .sample_end_exclusive
            .parse::<u64>()
            .map_err(|_| "rf_frequency_span_invalid")?;
        let segment = input
            .segment_start
            .parse::<u64>()
            .map_err(|_| "rf_frequency_span_invalid")?;
        if lo < segment || hi <= lo {
            return Err("rf_frequency_span_invalid");
        }
        if input.source.trim().is_empty()
            || input.reference_plane.trim().is_empty()
            || !in_rf_band(input.nominal_center_frequency_hz)
            || !input.declared_bound_hz.is_finite()
            || input.declared_bound_hz < 0.0
            || !input
                .endpoints
                .iter()
                .chain(&input.holdout)
                .all(|tone| tone.valid())
        {
            return Err("rf_frequency_calibration_invalid");
        }
        input
            .endpoints
            .sort_by(|a, b| a.adc_hz_nominal.total_cmp(&b.adc_hz_nominal));
        let [a, b] = input.endpoints;
        let slope = (b.known_rf_hz - a.known_rf_hz) / (b.adc_hz_nominal - a.adc_hz_nominal);
        if !slope.is_finite() || slope == 0.0 {
            return Err("rf_frequency_calibration_rank_deficient");
        }
        if input.holdout.is_empty() {
            return Err("rf_frequency_holdout_missing");
        }
        let mut max_residual = 0.0_f64;
        for tone in &input.holdout {
            if !(a.adc_hz_nominal < tone.adc_hz_nominal && tone.adc_hz_nominal < b.adc_hz_nominal) {
                return Err("rf_frequency_holdout_outside_endpoints");
            }
            let prediction = (tone.adc_hz_nominal - a.adc_hz_nominal).mul_add(slope, a.known_rf_hz);
            max_residual = max_residual.max((prediction - tone.known_rf_hz).abs());
        }
        if max_residual > input.declared_bound_hz {
            return Err("rf_frequency_holdout_failed");
        }
        Ok(Self {
            source: input.source,
            reference_plane: input.reference_plane,
            nominal_center_frequency_hz: input.nominal_center_frequency_hz,
            adc_interval_hz: [a.adc_hz_nominal, b.adc_hz_nominal],
            rf_at_lower_adc_hz: a.known_rf_hz,
            rf_hz_per_adc_hz: slope,
            declared_bound_hz: input.declared_bound_hz,
            holdout_count: input.holdout.len(),
            max_holdout_residual_hz: max_residual,
            sample_start: input.sample_start,
            sample_end_exclusive: input.sample_end_exclusive,
            window: lo..hi,
        })
    }

    pub(in crate::iq) fn receive(
        &self,
        pilot: PilotCarrier,
        pss: u64,
        center_hz: Option<f64>,
        timing_plane: Option<&str>,
    ) -> Result<Received, &'static str> {
        if center_hz != Some(self.nominal_center_frequency_hz) {
            return Err("rf_frequency_calibration_center_mismatch");
        }
        if timing_plane.is_some_and(|plane| plane != self.reference_plane) {
            return Err("rf_frequency_calibration_plane_mismatch");
        }
        let (adc_hz, sigma, samples) = pilot
            .adc_coordinates(pss)
            .ok_or("rf_frequency_adc_basis_unavailable")?;
        if samples.start < self.window.start || samples.end > self.window.end {
            return Err("rf_frequency_outside_sample_interval");
        }
        let [low, high] = self.adc_interval_hz;
        if !(low..=high).contains(&adc_hz) {
            return Err("rf_frequency_outside_calibration_tones");
        }
        let estimate = (adc_hz - low).mul_add(self.rf_hz_per_adc_hz, self.rf_at_lower_adc_hz);
        let sigma = sigma * self.rf_hz_per_adc_hz.abs();
        if !in_rf_band(estimate) || !sigma.is_finite() {
            return Err("rf_frequency_result_invalid");
        }
        Ok(Received {
            received_rf_hz: estimate,
            formal_sigma_hz: sigma,
            declared_calibration_bound_hz: self.declared_bound_hz,
            source: self.source.clone(),
            reference_plane: self.reference_plane.clone(),
            adc_support_start: samples.start.to_string(),
            adc_support_end_exclusive: samples.end.to_string(),
        })
    }
}

pub(in crate::iq) type PathFits = BTreeMap<(u64, u64), Result<Fit, &'static str>>;

pub(in crate::iq) fn read(inputs: Vec<Input>) -> Result<PathFits, &'static str> {
    let mut paths = BTreeMap::new();
    for input in inputs {
        let key = (
            input
                .segment_start
                .parse()
                .map_err(|_| "rf_frequency_span_invalid")?,
            input.channel_index,
        );
        paths
            .entry(key)
            .and_modify(|prior| *prior = Err("rf_frequency_path_ambiguous"))
            .or_insert_with(|| Fit::from_input(input));
    }
    Ok(paths)
}

pub(in crate::iq) fn audit(paths: &PathFits) -> Vec<Value> {
    paths
        .iter()
        .map(|(&(segment, channel), result)| {
            json!({
                "segment_start":segment.to_string(), "channel_index":channel,
                "fit":result.as_ref().ok(), "reason":result.as_ref().err(),
            })
        })
        .collect()
}

impl Received {
    pub(in crate::iq) fn read(record: &Value) -> Option<Self> {
        let row: Self = serde_json::from_value(record["calibrated_rf_carrier"].clone()).ok()?;
        (in_rf_band(row.received_rf_hz)
            && row.formal_sigma_hz.is_finite()
            && row.formal_sigma_hz >= 0.0
            && row.declared_calibration_bound_hz.is_finite()
            && row.declared_calibration_bound_hz >= 0.0
            && !row.reference_plane.trim().is_empty()
            && !row.source.trim().is_empty())
        .then_some(row)
    }

    pub(in crate::iq) fn reading(&self) -> Reading {
        Reading {
            hz: self.received_rf_hz,
            formal_sigma_hz: self.formal_sigma_hz,
            calibration_bound_hz: self.declared_calibration_bound_hz,
        }
    }

    pub(in crate::iq) fn support_end_sample(&self) -> Option<u64> {
        self.adc_support_end_exclusive.parse().ok()
    }

    pub(in crate::iq) fn at_reference_plane(&self, plane: Option<&str>) -> bool {
        plane == Some(self.reference_plane.as_str())
    }

    pub(in crate::iq) fn compare(first: &Value, second: &Value) -> Result<Pair, &'static str> {
        let a = Self::read(first).ok_or("reference_rf_frequency_unavailable")?;
        let b = Self::read(second).ok_or("second_rf_frequency_unavailable")?;
        let calibration = a.declared_calibration_bound_hz + b.declared_calibration_bound_hz;
        let sigma = a.formal_sigma_hz + b.formal_sigma_hz;
        if !calibration.is_finite() || !sigma.is_finite() {
            return Err("rf_frequency_result_invalid");
        }
        Ok(Pair {
            reference_received_hz: a.received_rf_hz,
            second_received_hz: b.received_rf_hz,
            second_minus_reference_hz: b.received_rf_hz - a.received_rf_hz,
            declared_calibration_bound_sum_hz: calibration,
            formal_sigma_sum_hz: sigma,
            readings: [a.reading(), b.reading()],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CENTER: f64 = 11_800_000_000.0;

    fn calibration() -> Value {
        json!({
            "segment_start":"0","channel_index":0,"nominal_center_frequency_hz":CENTER,
            "reference_plane":"test input","source":"diagnostic tone fixture",
            "sample_start":"1000","sample_end_exclusive":"500000","declared_bound_hz":0.25,
            "endpoints":[
                {"adc_hz_nominal":-1000.0,"known_rf_hz":CENTER+1000.0},
                {"adc_hz_nominal":1000.0,"known_rf_hz":CENTER-1000.0},
            ],
            "holdout":[{"adc_hz_nominal":0.0,"known_rf_hz":CENTER+0.125}],
        })
    }

    fn fit(value: Value) -> Result<Fit, &'static str> {
        Fit::from_input(serde_json::from_value(value).unwrap())
    }

    fn pilot(adc_hz: f64) -> PilotCarrier {
        PilotCarrier::from_record(&json!({
            "pilot_carrier":{
                "baseband_offset_hz_nominal":adc_hz,
                "formal_sigma_hz":1.0,"phase_residual_rms_rad":0.03,"phase_coherence":0.99,
                "first_slot":2,"last_slot":301,"grid":"nominal_adc",
                "adc_fit":{"offset_hz_nominal":adc_hz,"formal_sigma_hz":1.0,"slot_spacing_ratio":1.0}
            }
        })).unwrap()
    }

    #[test]
    fn computes_inverted_frequency_and_enforces_full_sample_and_tone_coverage() {
        let model = fit(calibration()).unwrap();
        let carrier = model
            .receive(pilot(300.0), 5000, Some(CENTER), Some("test input"))
            .unwrap();
        assert_eq!(carrier.received_rf_hz, CENTER - 300.0);
        assert_eq!(carrier.formal_sigma_hz, 1.0);
        assert_eq!(model.max_holdout_residual_hz, 0.125);
        assert_eq!(model.rf_hz_per_adc_hz, -1.0);
        assert_eq!(
            model
                .receive(pilot(300.0), 499_000, Some(CENTER), None)
                .err(),
            Some("rf_frequency_outside_sample_interval")
        );
        assert_eq!(
            model.receive(pilot(2000.0), 5000, Some(CENTER), None).err(),
            Some("rf_frequency_outside_calibration_tones")
        );
        assert_eq!(
            model
                .receive(pilot(300.0), 5000, Some(CENTER + 1.0), None)
                .err(),
            Some("rf_frequency_calibration_center_mismatch")
        );
        assert_eq!(
            model
                .receive(pilot(300.0), 5000, Some(CENTER), Some("other port"))
                .err(),
            Some("rf_frequency_calibration_plane_mismatch")
        );
    }

    #[test]
    fn rejects_bad_holdouts_and_duplicate_path_claims() {
        let mut rejected = calibration();
        rejected["holdout"][0]["known_rf_hz"] = json!(CENTER + 0.5);
        assert_eq!(fit(rejected).err(), Some("rf_frequency_holdout_failed"));
        let mut rejected = calibration();
        rejected["holdout"] = json!([]);
        assert_eq!(fit(rejected).err(), Some("rf_frequency_holdout_missing"));
        let a = || serde_json::from_value(calibration()).unwrap();
        let paths = read(vec![a(), a()]).unwrap();
        assert_eq!(audit(&paths)[0]["reason"], "rf_frequency_path_ambiguous");
    }
}
