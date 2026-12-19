//! Independently supplied neutral phase-delay rates on two matched pilot arcs.
use super::{
    doppler,
    emission::{Frame, FrameIdentity},
    Broadcast, CaptureBinding, Station, Time, Value, C,
};
use crate::iq::carrier::calibration::Reading;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    source: String,
    reference: CaptureBinding,
    rover: CaptureBinding,
    frames: Vec<FrameInput>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FrameInput {
    broadcast: Frame,
    reference_arrival: Value,
    rover_arrival: Value,
    pilot_slots: [u16; 2],
    available_to_solver_by_gps: Value,
    reference_neutral_delay_rate_m_s: f64,
    rover_neutral_delay_rate_m_s: f64,
    reference_absolute_rate_error_bound_m_s: f64,
    rover_absolute_rate_error_bound_m_s: f64,
}

pub(super) struct Evidence {
    pub(super) source: String,
    frames: BTreeMap<FrameIdentity, FrameInput>,
}

pub(super) struct Confirmed<'a> {
    source: &'a str,
    frame: &'a FrameInput,
    available: Time,
    ready_after_rover_ms: f64,
}

#[derive(Serialize)]
pub(super) struct Correction {
    pub(super) source: String,
    pilot_slots: [u16; 2],
    available_to_solver_by_gps: Value,
    pub(super) ready_after_rover_ms: f64,
    reference_neutral_delay_rate_m_s: f64,
    rover_neutral_delay_rate_m_s: f64,
    reference_absolute_rate_error_bound_m_s: f64,
    rover_absolute_rate_error_bound_m_s: f64,
    reference_total_path_rate_m_s: f64,
    pub(super) rover_geometry_rate_m_s: f64,
    pub(super) rover_geometry_rate_interval_m_s: [f64; 2],
    pub(super) formal_sigma_sum_m_s: f64,
}

impl Evidence {
    pub(super) fn read(
        input: Option<Value>,
        reference: &Station<'_>,
        rover_capture: (&str, &str),
    ) -> Result<Self, &'static str> {
        let input = input.ok_or("differential_neutral_delay_rate_unavailable")?;
        let input: Input =
            serde_json::from_value(input).map_err(|_| "invalid_neutral_delay_rate_evidence")?;
        if input.source.trim().is_empty() || input.frames.is_empty() {
            return Err("neutral_delay_rate_requires_source_and_frames");
        }
        if !input
            .reference
            .matches(reference.digest, reference.metadata_digest)
            || !input.rover.matches(rover_capture.0, rover_capture.1)
        {
            return Err("neutral_delay_rate_recording_binding_mismatch");
        }
        let mut frames = BTreeMap::new();
        for frame in input.frames {
            let identity = frame
                .broadcast
                .identity()
                .ok_or("invalid_neutral_delay_rate_broadcast")?;
            if frames.insert(identity, frame).is_some() {
                return Err("duplicate_neutral_delay_rate_broadcast");
            }
        }
        Ok(Self {
            source: input.source,
            frames,
        })
    }

    pub(super) fn match_frame(
        &self,
        broadcast: Broadcast<'_>,
        arrivals: [&Time; 2],
        pilot_slots: [u16; 2],
    ) -> Result<Confirmed<'_>, &'static str> {
        let frame = FrameIdentity::from_broadcast(broadcast)
            .and_then(|identity| self.frames.get(&identity))
            .ok_or("neutral_delay_rate_broadcast_missing")?;
        if frame.pilot_slots != pilot_slots {
            return Err("neutral_delay_rate_pilot_interval_mismatch");
        }
        let read_time = |value: &Value| {
            value["gps_ns"].as_str()?;
            Time::from_json(value)
        };
        if ![&frame.reference_arrival, &frame.rover_arrival]
            .into_iter()
            .zip(arrivals)
            .all(|(provided, actual)| {
                read_time(provided).is_some_and(|time| time.difference_ns(actual) == 0.0)
            })
        {
            return Err("neutral_delay_rate_reception_epoch_mismatch");
        }
        let available = read_time(&frame.available_to_solver_by_gps)
            .ok_or("neutral_delay_rate_availability_unavailable")?;
        if ![
            frame.reference_neutral_delay_rate_m_s,
            frame.rover_neutral_delay_rate_m_s,
        ]
        .iter()
        .all(|rate| rate.is_finite())
            || ![
                frame.reference_absolute_rate_error_bound_m_s,
                frame.rover_absolute_rate_error_bound_m_s,
            ]
            .iter()
            .all(|bound| bound.is_finite() && *bound >= 0.0)
        {
            return Err("invalid_neutral_delay_rate_or_error_bound");
        }
        let ready_after_rover_ms = available.difference_ns(arrivals[1]).max(0.0) * 1e-6;
        Ok(Confirmed {
            source: &self.source,
            frame,
            available,
            ready_after_rover_ms,
        })
    }
}

impl Confirmed<'_> {
    pub(super) fn correct(
        self,
        reference_geometry_m_s: f64,
        frequencies: [Reading; 2],
    ) -> Result<Correction, &'static str> {
        let frame = self.frame;
        let reference_neutral = frame.reference_neutral_delay_rate_m_s;
        let rover_neutral = frame.rover_neutral_delay_rate_m_s;
        let reference_bound = frame.reference_absolute_rate_error_bound_m_s;
        let rover_bound = frame.rover_absolute_rate_error_bound_m_s;
        let reference_total = reference_geometry_m_s + reference_neutral;
        let anchors = [
            reference_total - reference_bound,
            reference_total,
            reference_total + reference_bound,
        ];
        let rover_neutral_limits = [rover_neutral - rover_bound, rover_neutral + rover_bound];
        if !anchors
            .iter()
            .chain(&rover_neutral_limits)
            .all(|value| value.abs() < C)
        {
            return Err("neutral_delay_rate_outside_model_support");
        }
        let [lower, nominal, upper] =
            anchors.map(|rate| doppler::from_frequencies(frequencies, rate));
        let (lower, nominal, upper) = (lower?, nominal?, upper?);
        // The inferred rover total path rate grows with the reference total
        // path rate because the received-frequency ratio is strictly positive.
        let geometry = reference_total + nominal.differential_m_s - rover_neutral;
        let lower_limit = anchors[0] + lower.calibration_interval_m_s[0] - rover_neutral_limits[1];
        let upper_limit = anchors[2] + upper.calibration_interval_m_s[1] - rover_neutral_limits[0];
        if ![geometry, lower_limit, upper_limit]
            .iter()
            .all(|value| value.abs() < C)
        {
            return Err("neutral_delay_rate_outside_model_support");
        }
        Ok(Correction {
            source: self.source.to_owned(),
            pilot_slots: frame.pilot_slots,
            available_to_solver_by_gps: self.available.as_json(),
            ready_after_rover_ms: self.ready_after_rover_ms,
            reference_neutral_delay_rate_m_s: reference_neutral,
            rover_neutral_delay_rate_m_s: rover_neutral,
            reference_absolute_rate_error_bound_m_s: reference_bound,
            rover_absolute_rate_error_bound_m_s: rover_bound,
            reference_total_path_rate_m_s: reference_total,
            rover_geometry_rate_m_s: geometry,
            rover_geometry_rate_interval_m_s: [
                lower_limit.min(geometry),
                upper_limit.max(geometry),
            ],
            formal_sigma_sum_m_s: lower
                .formal_sigma_sum_m_s
                .max(nominal.formal_sigma_sum_m_s)
                .max(upper.formal_sigma_sum_m_s),
        })
    }
}
