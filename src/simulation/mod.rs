//! Structural 250 MS/s signal planning from OCM geometry.
//!
//! The static planner below describes capture geometry. The separate diagnostic
//! modulator accepts verified Code 5 allocations and synthesizes baseband IQ.
//!
//! A frame schedule describes the format. A single printed OCM anchor supports
//! geometry at that epoch alone. Subsequent schedule slots carry no inferred state.

/// Downlink operating band explicitly specified by the project owner, in hertz.
/// These limits are configuration, not a tuning measurement from an IQ file.
pub const DOWNLINK_BAND_HZ: [u64; 2] = [10_700_000_000, 12_700_000_000];
pub mod airframe;
pub mod antenna;
pub(crate) mod atmosphere;
mod attitude;
pub mod browser;
pub mod code5_burst;
pub mod flight;
mod gnss_broadcast;
pub mod gnss_ku;
mod hfss;
mod ku_differential;
mod ku_frontend;
mod ku_positioning;
pub(crate) use gnss_broadcast::{checked_ecef, inspect_rinex_observations, rtk_reference};
mod numerics;
pub mod orbit_display;
pub mod port_mixer;
pub mod propagation;
mod rinex_observations;

use crate::doppler::SPEED_OF_LIGHT_M_S;
use crate::grid;
use crate::iq;
use crate::scenario::{SatelliteTrack, ScenarioReport, TrackEpoch};
use crate::{Error, Result};

/// Compare positioning methods on a recorded 5 Hz software ADC trial.
pub fn compare_gnss_observations(jsonl: &str) -> std::result::Result<serde_json::Value, String> {
    gnss_broadcast::compare_observations(jsonl)
}

/// The published 250 MS/s capture structure.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CaptureStructure {
    /// Sample rate, hertz.
    pub sample_rate_hz: u32,
    /// Complex samples in 50 ms.
    pub complex_samples: usize,
    /// Capture duration, seconds.
    pub duration_s: f64,
    /// Receiver processing grid rate, hertz (240 MHz).
    pub grid_sample_rate_hz: u32,
    /// FFT size on the processing grid.
    pub fft_size: usize,
    /// Cyclic prefix samples on the processing grid.
    pub cyclic_prefix: usize,
    /// Subcarrier spacing, hertz.
    pub subcarrier_spacing_hz: u32,
    /// Frame rate, hertz.
    pub frame_rate_hz: u32,
    /// Occupied slots per frame.
    pub slot_count: usize,
    /// First analysed slot.
    pub analysed_slot_start: u16,
    /// Last analysed slot.
    pub analysed_slot_end: u16,
    /// Loaded carriers per ordinary slot.
    pub loaded_carriers_per_slot: usize,
    /// Edge pilots per ordinary slot.
    pub edge_pilots_per_slot: usize,
    /// Non-pilot resources per ordinary slot.
    pub non_pilot_per_slot: usize,
    /// Non-pilot resources across slots 2..=301.
    pub non_pilot_total: usize,
}

impl CaptureStructure {
    /// Structure built only from the repository's published capture metadata
    /// and frame constants.
    pub fn published() -> Self {
        Self {
            sample_rate_hz: iq::SAMPLE_RATE_HZ,
            complex_samples: iq::COMPLEX_SAMPLES,
            duration_s: iq::DURATION_SECONDS,
            grid_sample_rate_hz: grid::GRID_SAMPLE_RATE_HZ,
            fft_size: grid::FFT_SIZE,
            cyclic_prefix: grid::CYCLIC_PREFIX,
            subcarrier_spacing_hz: grid::SUBCARRIER_SPACING_HZ,
            frame_rate_hz: grid::FRAME_RATE_HZ,
            slot_count: grid::SLOT_COUNT,
            analysed_slot_start: grid::ANALYSED_SLOT_START,
            analysed_slot_end: grid::ANALYSED_SLOT_END,
            loaded_carriers_per_slot: grid::LOADED_CARRIERS_PER_SLOT,
            edge_pilots_per_slot: grid::EDGE_PILOTS_PER_SLOT,
            non_pilot_per_slot: grid::NON_PILOT_PER_SLOT,
            non_pilot_total: grid::NON_PILOT_TOTAL,
        }
    }

    /// Frame period in seconds.
    pub fn frame_period_s(&self) -> f64 {
        1.0 / f64::from(self.frame_rate_hz)
    }

    /// Complete frames that fit in the capture duration.
    pub fn complete_frames(&self) -> usize {
        (self.duration_s / self.frame_period_s()).floor() as usize
    }

    /// Whether the capture ends inside a frame.
    pub fn has_partial_frame(&self) -> bool {
        let ratio = self.duration_s / self.frame_period_s();
        (ratio - ratio.floor()).abs() > 1.0e-12
    }

    /// Check the arithmetic relations used by the receiver.
    pub fn validate(&self) -> Result<()> {
        let expected_samples = (f64::from(self.sample_rate_hz) * self.duration_s).round() as usize;
        if self.complex_samples != expected_samples {
            return Err(Error::Scenario {
                reason: format!(
                    "capture has {} samples but {} Hz * {} s = {expected_samples}",
                    self.complex_samples, self.sample_rate_hz, self.duration_s
                ),
            });
        }
        if self.fft_size == 0 || self.cyclic_prefix == 0 {
            return Err(Error::Scenario {
                reason: "FFT size and cyclic prefix must be positive".to_string(),
            });
        }
        if self.grid_sample_rate_hz as usize / self.fft_size != self.subcarrier_spacing_hz as usize
        {
            return Err(Error::Scenario {
                reason: format!(
                    "grid rate {} / FFT {} does not equal subcarrier spacing {}",
                    self.grid_sample_rate_hz, self.fft_size, self.subcarrier_spacing_hz
                ),
            });
        }
        if self.non_pilot_total
            != (self.analysed_slot_end - self.analysed_slot_start + 1) as usize
                * self.non_pilot_per_slot
        {
            return Err(Error::Scenario {
                reason: format!(
                    "non-pilot total {} does not equal the analysed slot count * {} resources",
                    self.non_pilot_total, self.non_pilot_per_slot
                ),
            });
        }
        if self.loaded_carriers_per_slot != self.non_pilot_per_slot + self.edge_pilots_per_slot {
            return Err(Error::Scenario {
                reason: "loaded carriers do not equal non-pilot resources plus edge pilots"
                    .to_string(),
            });
        }
        Ok(())
    }
}

/// One simulated frame's OCM-derived geometry.
#[derive(Clone, Debug, PartialEq)]
pub struct SimulatedFrame {
    /// Zero-based frame index within the capture.
    pub frame_index: u64,
    /// Time offset from the OCM anchor epoch, seconds.
    pub time_offset_s: f64,
    /// Satellite label.
    pub satellite_id: String,
    /// OCM anchor epoch exactly as printed.
    pub anchor_epoch_raw: String,
    /// Derived geometric range at the printed anchor, metres.
    pub range_m: Option<f64>,
    /// OCM geometric range rate at the anchor, metres per second.
    pub range_rate_m_s: Option<f64>,
    /// Geometric delay `range / c`, seconds.
    pub geometric_delay_s: Option<f64>,
    /// Diagnostic Doppler only when a carrier frequency was supplied.
    pub doppler_hz: Option<f64>,
    /// Elevation at the anchor epoch, degrees.
    pub elevation_deg: Option<f64>,
    /// Provenance of the range model.
    pub provenance: &'static str,
}

/// Receiver feasibility for the planned structure.
#[derive(Clone, Debug, PartialEq)]
pub struct ReceiverFeasibility {
    /// `unavailable` until a raw IQ source exists.
    pub status: &'static str,
    /// Whether the structure constants match the receiver's published capture.
    pub structure_compatible: bool,
    /// Whether raw IQ is present.
    pub raw_iq_available: bool,
    /// Missing components for a demodulation test.
    pub missing_inputs: Vec<&'static str>,
    /// Plain-language reason.
    pub reason: &'static str,
    /// Provenance.
    pub provenance: &'static str,
}

/// Structural simulation plan for one OCM track.
#[derive(Clone, Debug, PartialEq)]
pub struct SignalPlan {
    /// Capture structure.
    pub structure: CaptureStructure,
    /// Satellite label.
    pub satellite_id: String,
    /// Anchor OCM epoch.
    pub anchor_epoch_raw: String,
    /// Supplied diagnostic carrier, if any.
    pub carrier_hz: Option<f64>,
    /// Whether the anchor satellite state is above the elevation mask.
    pub visible_at_anchor: bool,
    /// Per-frame plan.
    pub frames: Vec<SimulatedFrame>,
    /// Receiver feasibility.
    pub receiver_feasibility: ReceiverFeasibility,
    /// Missing inputs for a raw IQ/loopback test.
    pub missing_inputs: Vec<&'static str>,
    /// Model description.
    pub model: &'static str,
    /// Provenance.
    pub provenance: &'static str,
}

/// Build a structural plan from one evaluated OCM epoch.
pub fn plan_from_epoch(
    track: &SatelliteTrack,
    epoch: &TrackEpoch,
    carrier_hz: Option<f64>,
    max_frames: Option<usize>,
) -> Result<SignalPlan> {
    if let Some(carrier_hz) = carrier_hz {
        if !(DOWNLINK_BAND_HZ[0] as f64..=DOWNLINK_BAND_HZ[1] as f64).contains(&carrier_hz) {
            return Err(Error::Scenario {
                reason: format!("carrier {carrier_hz} Hz is outside the configured downlink band"),
            });
        }
    }
    let object_name = track
        .object_name
        .as_ref()
        .filter(|name| !name.trim().is_empty())
        .ok_or_else(|| Error::Scenario {
            reason: "missing OCM OBJECT_NAME".into(),
        })?;
    let structure = CaptureStructure::published();
    structure.validate()?;
    let frame_period_s = structure.frame_period_s();
    let complete = structure.complete_frames();
    let count = max_frames.map_or(complete, |limit| limit.min(complete));
    let mut frames = Vec::with_capacity(count);
    for index in 0..count {
        let time_offset_s = index as f64 * frame_period_s;
        let anchor = index == 0;
        let range_m = anchor.then_some(epoch.range_m);
        let range_rate_m_s = anchor.then_some(epoch.range_rate_m_s);
        let doppler_hz = carrier_hz
            .zip(range_rate_m_s)
            .map(|(hz, rate)| -hz * rate / SPEED_OF_LIGHT_M_S);
        frames.push(SimulatedFrame {
            frame_index: index as u64,
            time_offset_s,
            satellite_id: object_name.clone(),
            anchor_epoch_raw: epoch.epoch_raw.clone(),
            range_m,
            range_rate_m_s,
            geometric_delay_s: range_m.map(|r| r / SPEED_OF_LIGHT_M_S),
            doppler_hz,
            elevation_deg: anchor.then_some(epoch.elevation_deg),
            provenance: if anchor { "derived" } else { "unavailable" },
        });
    }

    let raw_iq_available = false;
    let missing_inputs = vec![
        "ofdm_modulator",
        "frame_payload_encoder",
        "pss_sss_time_domain_generator",
        "channel_model",
        "receiver_frontend",
        "carrier_frequency",
        "snr_and_noise_model",
    ];
    Ok(SignalPlan {
        structure,
        satellite_id: object_name.clone(),
        anchor_epoch_raw: epoch.epoch_raw.clone(),
        carrier_hz,
        visible_at_anchor: epoch.visible,
        frames,
        receiver_feasibility: ReceiverFeasibility {
            status: "unavailable",
            structure_compatible: true,
            raw_iq_available,
            missing_inputs: missing_inputs.clone(),
            reason: if epoch.visible {
                "The capture structure matches the receiver's published constants, but no raw IQ is generated and no channel/front-end model is supplied; a demodulation test would be a fabricated result."
            } else {
                "The anchor satellite state is below the elevation mask; this plan is not a receivable pass even before any RF or IQ question."
            },
            provenance: "unavailable",
        },
        missing_inputs,
        model: "Nominal frame schedule. Geometry is derived only at the selected printed OCM anchor; later slots lack a matched state.",
        provenance: "derived",
    })
}

/// Build a plan from a scenario report and a satellite/epoch index.
pub fn plan_from_scenario(
    report: &ScenarioReport,
    satellite_index: usize,
    epoch_index: usize,
    carrier_hz: Option<f64>,
    max_frames: Option<usize>,
) -> Result<SignalPlan> {
    let track = report
        .tracks
        .get(satellite_index)
        .ok_or_else(|| Error::Scenario {
            reason: format!(
                "satellite index {satellite_index} is outside 0..{}",
                report.tracks.len()
            ),
        })?;
    let epoch = track
        .epochs
        .get(epoch_index)
        .ok_or_else(|| Error::Scenario {
            reason: format!(
                "epoch index {epoch_index} is outside 0..{}",
                track.epochs.len()
            ),
        })?;
    plan_from_epoch(track, epoch, carrier_hz, max_frames)
}
