//! First-order Ku group-delay bounds for individually identified broadcast pairs.
use super::{
    emission::{Frame, FrameIdentity},
    Broadcast, CaptureBinding, Station, Value,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const GROUP_DELAY_FACTOR_M_HZ2_PER_TECU: f64 = 40.3e16;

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
    reference_slant_tec_tecu: [f64; 2],
    rover_slant_tec_tecu: [f64; 2],
    received_band_hz: [f64; 2],
}

#[derive(Clone, Copy, Serialize)]
pub(super) struct Bound {
    received_band_hz: [f64; 2],
    reference_slant_tec_tecu: [f64; 2],
    rover_slant_tec_tecu: [f64; 2],
    reference_group_delay_m: [f64; 2],
    rover_group_delay_m: [f64; 2],
    rover_minus_reference_group_delay_m: [f64; 2],
}

impl FrameInput {
    fn bound(&self) -> Option<Bound> {
        let [low_hz, high_hz] = self.received_band_hz;
        if !(low_hz > 0.0 && low_hz <= high_hz && high_hz.is_finite()) {
            return None;
        }
        let factor = |hz| (GROUP_DELAY_FACTOR_M_HZ2_PER_TECU / hz) / hz;
        let low_factor = factor(high_hz);
        let high_factor = factor(low_hz);
        if !(low_factor > 0.0 && high_factor.is_finite()) {
            return None;
        }
        let path_delay = |[low_tec, high_tec]: [f64; 2]| {
            let maximum = high_factor * high_tec;
            (low_tec >= 0.0 && low_tec <= high_tec && maximum.is_finite())
                .then_some([low_factor * low_tec, maximum])
        };
        let reference = path_delay(self.reference_slant_tec_tecu)?;
        let rover = path_delay(self.rover_slant_tec_tecu)?;
        Some(Bound {
            received_band_hz: self.received_band_hz,
            reference_slant_tec_tecu: self.reference_slant_tec_tecu,
            rover_slant_tec_tecu: self.rover_slant_tec_tecu,
            reference_group_delay_m: reference,
            rover_group_delay_m: rover,
            rover_minus_reference_group_delay_m: [rover[0] - reference[1], rover[1] - reference[0]],
        })
    }
}

pub(super) struct Budget {
    pub(super) source: String,
    frames: BTreeMap<FrameIdentity, Bound>,
}

impl Budget {
    pub(super) fn prepare(
        input: Option<Value>,
        reference: &Station<'_>,
        rover_capture: (&str, &str),
    ) -> Result<Self, &'static str> {
        let input = input.ok_or("no_ku_ionosphere_budget")?;
        let input: Input =
            serde_json::from_value(input).map_err(|_| "invalid_ku_ionosphere_budget")?;
        if !input
            .reference
            .matches(reference.digest, reference.metadata_digest)
            || !input.rover.matches(rover_capture.0, rover_capture.1)
        {
            return Err("ku_ionosphere_budget_recording_binding_mismatch");
        }
        if input.source.trim().is_empty() || input.frames.is_empty() {
            return Err("ku_ionosphere_budget_requires_source_and_frames");
        }
        let mut frames = BTreeMap::new();
        for frame in input.frames {
            let key = frame
                .broadcast
                .identity()
                .ok_or("invalid_ku_ionosphere_budget_frame")?;
            let bound = frame.bound().ok_or("invalid_ku_ionosphere_budget_bounds")?;
            if frames.insert(key, bound).is_some() {
                return Err("duplicate_ku_ionosphere_budget_frame");
            }
        }
        Ok(Self {
            source: input.source,
            frames,
        })
    }

    pub(super) fn for_pair(
        &self,
        key: Broadcast<'_>,
        nominal_center_hz: Option<f64>,
    ) -> Result<Bound, &'static str> {
        let bound = FrameIdentity::from_broadcast(key)
            .and_then(|key| self.frames.get(&key).copied())
            .ok_or("no_ku_ionosphere_budget_for_broadcast")?;
        let [low, high] = bound.received_band_hz;
        if !nominal_center_hz.is_some_and(|hz| (low..=high).contains(&hz)) {
            return Err("ku_ionosphere_budget_rf_band_mismatch");
        }
        Ok(bound)
    }
}

#[derive(Serialize)]
pub(super) struct Coverage {
    pub(super) status: &'static str,
    pub(super) reason: Option<&'static str>,
    qualified_pairs: usize,
    bounded_pairs: usize,
    max_absolute_differential_group_delay_m: Option<f64>,
}

pub(super) fn coverage(bounds: impl IntoIterator<Item = Option<Bound>>) -> Coverage {
    let mut qualified_pairs = 0;
    let mut bounded_pairs = 0;
    let mut maximum = 0.0_f64;
    for bound in bounds {
        qualified_pairs += 1;
        if let Some(bound) = bound {
            bounded_pairs += 1;
            let [low, high] = bound.rover_minus_reference_group_delay_m;
            maximum = maximum.max(low.abs()).max(high.abs());
        }
    }
    let (status, reason) = if qualified_pairs == 0 {
        ("unavailable", Some("no_qualified_broadcast_pairs"))
    } else if bounded_pairs == 0 {
        (
            "unavailable",
            Some("no_qualified_pair_with_supported_ionosphere_bounds"),
        )
    } else if bounded_pairs < qualified_pairs {
        (
            "partial",
            Some("some_qualified_pairs_lack_supported_ionosphere_bounds"),
        )
    } else {
        ("available", None)
    };
    Coverage {
        status,
        reason,
        qualified_pairs,
        bounded_pairs,
        max_absolute_differential_group_delay_m: (status == "available").then_some(maximum),
    }
}
