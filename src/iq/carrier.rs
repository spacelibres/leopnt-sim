//! Pilot-phase frequency estimates on the nominal ADC grid.

use crate::receiver::{capture::FrameReport, resample, COMPLETE_SLOT, SYMBOL_SAMPLES};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::ops::Range;

pub(in crate::iq) mod calibration;

#[derive(Clone, Copy, Deserialize, Serialize)]
pub(super) struct PilotCarrier {
    baseband_offset_hz_nominal: f64,
    formal_sigma_hz: f64,
    phase_residual_rms_rad: f64,
    phase_coherence: f64,
    first_slot: u16,
    last_slot: u16,
    grid: Grid,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    adc_fit: Option<AdcFit>,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
struct AdcFit {
    offset_hz_nominal: f64,
    formal_sigma_hz: f64,
    slot_spacing_ratio: f64,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Grid {
    NominalAdc,
}

#[derive(Serialize)]
pub(super) struct Difference {
    reference_hz_nominal: f64,
    second_hz_nominal: f64,
    second_minus_reference_hz_nominal: f64,
    formal_sigma_sum_hz: f64,
    first_slot: u16,
    last_slot: u16,
}

impl Difference {
    pub(super) fn slots(&self) -> [u16; 2] {
        [self.first_slot, self.last_slot]
    }
}

impl PilotCarrier {
    pub(super) fn from_frame(frame: &FrameReport) -> Option<Self> {
        let phase = frame.pilot_phase.as_ref()?;
        let first_slot = phase.first_slot;
        let last_slot = frame.last_observed_slot?;
        if usize::from(last_slot.checked_sub(first_slot)?) + 1 != phase.slots {
            return None;
        }
        // The fit parameter is the FFT spacing actually used, including
        // unit spacing when the capture used PSS timing without pilot tracking.
        let slot_spacing_ratio = frame.sampling_scale.unwrap_or(1.0);
        Self {
            baseband_offset_hz_nominal: phase.measured_frequency_hz(frame.cfo_hz),
            formal_sigma_hz: phase.frequency_uncertainty_hz,
            phase_residual_rms_rad: phase.phase_residual_rms_rad,
            phase_coherence: phase.coherence,
            first_slot,
            last_slot,
            grid: Grid::NominalAdc,
            adc_fit: Some(AdcFit {
                offset_hz_nominal: frame.cfo_hz + phase.frequency_hz / slot_spacing_ratio,
                formal_sigma_hz: phase.frequency_uncertainty_hz / slot_spacing_ratio,
                slot_spacing_ratio,
            }),
        }
        .valid()
    }

    fn valid(self) -> Option<Self> {
        (self.baseband_offset_hz_nominal.abs() <= f64::from(super::SAMPLE_RATE_HZ) / 2.0
            && self.formal_sigma_hz.is_finite()
            && self.formal_sigma_hz >= 0.0
            && self.phase_residual_rms_rad.is_finite()
            && self.phase_residual_rms_rad >= 0.0
            && (0.0..=1.0).contains(&self.phase_coherence)
            && self.first_slot >= 2
            && self.last_slot <= COMPLETE_SLOT
            && self.last_slot.checked_sub(self.first_slot)? >= 7)
            .then_some(self)
    }

    pub(super) fn from_record(record: &Value) -> Option<Self> {
        serde_json::from_value::<Self>(record["pilot_carrier"].clone())
            .ok()?
            .valid()
    }

    fn adc_coordinates(self, pss: u64) -> Option<(f64, f64, Range<u64>)> {
        let fit = self.adc_fit?;
        if !fit.offset_hz_nominal.is_finite()
            || !fit.formal_sigma_hz.is_finite()
            || fit.formal_sigma_hz < 0.0
            || !fit.slot_spacing_ratio.is_finite()
            || fit.slot_spacing_ratio <= 0.0
        {
            return None;
        }
        // Cover the whole received frame prefix used by the estimate, with
        // both the FFT interpolation stencil and the rational receive filter.
        let pad = (resample::TAPS / 2).div_ceil(resample::UP)
            + (9 * resample::DOWN).div_ceil(resample::UP);
        let span = (f64::from(self.last_slot) + 1.0)
            * SYMBOL_SAMPLES as f64
            * fit.slot_spacing_ratio
            * resample::DOWN as f64
            / resample::UP as f64;
        if span >= u64::MAX as f64 {
            return None;
        }
        let lo = pss.checked_sub(pad as u64)?;
        // The PSS address is the containing ADC sample. Round outward.
        let hi = pss
            .checked_add(span.ceil() as u64)?
            .checked_add(pad as u64 + 1)?;
        Some((fit.offset_hz_nominal, fit.formal_sigma_hz, lo..hi))
    }

    pub(super) fn compare(first: &Value, second: &Value) -> Result<Difference, &'static str> {
        let a = Self::from_record(first).ok_or("reference_pilot_carrier_unavailable")?;
        let b = Self::from_record(second).ok_or("second_pilot_carrier_unavailable")?;
        if (a.first_slot, a.last_slot) != (b.first_slot, b.last_slot) {
            return Err("pilot_symbol_intervals_unmatched");
        }
        let formal_sigma_sum_hz = a.formal_sigma_hz + b.formal_sigma_hz;
        if !formal_sigma_sum_hz.is_finite() {
            return Err("pilot_uncertainty_unavailable");
        }
        Ok(Difference {
            reference_hz_nominal: a.baseband_offset_hz_nominal,
            second_hz_nominal: b.baseband_offset_hz_nominal,
            second_minus_reference_hz_nominal: b.baseband_offset_hz_nominal
                - a.baseband_offset_hz_nominal,
            formal_sigma_sum_hz,
            first_slot: a.first_slot,
            last_slot: a.last_slot,
        })
    }
}
