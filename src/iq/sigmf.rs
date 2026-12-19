//! Sample-interleaved 250 MS/s SigMF dataset transport.
//! Payloads remain raw little-endian I/Q; acquisition metadata is out of band.
mod burst;
mod dwell;
#[cfg(not(target_arch = "wasm32"))]
mod tracking_pace;
use burst::{BurstCapture, BurstObservations};
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, Read, Seek, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha512};

use super::{COMPLEX_SAMPLES, SAMPLE_RATE_HZ};
use crate::ephemeris::ocm::Epoch;
use crate::receiver::{
    capture::{CaptureOptions, CaptureReport, FrameReport},
    resample,
};
use crate::simulation::DOWNLINK_BAND_HZ;
use crate::{Error, Result};

fn invalid(message: impl Into<String>) -> Error {
    Error::InvalidArgument {
        message: message.into(),
    }
}

#[derive(Deserialize)]
struct Metadata {
    global: Global,
    captures: Vec<Segment>,
    // Require the standard top-level array. Annotations never supply RF or navigation observations.
    #[serde(rename = "annotations")]
    _annotations: Vec<Value>,
}
#[derive(Deserialize)]
struct Extension {
    name: Option<String>,
    version: Option<String>,
    optional: bool,
}
// The only simulation envelope accepted by the normal waveform receiver.
// A required extension keeps older readers from treating its PDUs as observations.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct PortHistory {
    diagnostic: bool,
    model: String,
    utc: String,
    clock_id: String,
    start_tick: i64,
    latch_tick: i64,
    end_tick_exclusive: i64,
    reference_sha256: String,
    donor_sha512: String,
    carrier_source: String,
    diagnostic_frequency_hz: Option<f64>,
    rf_carrier_hz: (),
}
impl PortHistory {
    fn validate(&self, metadata: &Metadata) -> Result<()> {
        let g = &metadata.global;
        let segment = metadata.captures.as_slice();
        let frequency_ok = match (&*self.carrier_source, self.diagnostic_frequency_hz) {
            ("unavailable", None) => true,
            ("user_supplied", Some(f)) => {
                (DOWNLINK_BAND_HZ[0] as f64..=DOWNLINK_BAND_HZ[1] as f64).contains(&f)
            }
            _ => false,
        };
        if !self.diagnostic
            || self.model != "shared_tape_frozen_epoch"
            || self.clock_id != "virtual-receiver"
            || self.latch_tick < 0
            || self.start_tick >= self.latch_tick
            || self.end_tick_exclusive <= self.latch_tick
            || self
                .end_tick_exclusive
                .checked_sub(self.start_tick)
                .is_none()
            || self.reference_sha256.len() != 64
            || !self.reference_sha256.bytes().all(|b| b.is_ascii_hexdigit())
            || self.donor_sha512.len() != 128
            || !self.donor_sha512.bytes().all(|b| b.is_ascii_hexdigit())
            || !frequency_ok
            || g.channels != Some(1)
            || g.sha512.is_none()
            || g.offset != 0
            || !matches!(segment, [s] if s.start == 0 && s.utc.is_none() && s.hardware_index.is_none() && s.frequency.is_none())
        {
            return Err(invalid(
                "invalid diagnostic antenna history, timing or carrier metadata",
            ));
        }
        Epoch::parse_utc(&self.utc)?;
        Ok(())
    }
}
#[derive(Deserialize)]
struct Global {
    #[serde(rename = "core:version")]
    version: String,
    #[serde(rename = "core:datatype")]
    datatype: String,
    #[serde(rename = "core:sample_rate")]
    sample_rate: f64,
    #[serde(
        rename = "core:num_channels",
        default,
        deserialize_with = "explicit_channels"
    )]
    channels: Option<usize>,
    #[serde(rename = "core:dataset")]
    dataset: Option<String>,
    #[serde(rename = "core:offset", default)]
    offset: u64,
    #[serde(rename = "core:trailing_bytes", default)]
    trailing: u64,
    #[serde(rename = "core:metadata_only", default)]
    metadata_only: bool,
    #[serde(rename = "core:sha512")]
    sha512: Option<String>,
    #[serde(rename = "core:extensions", default)]
    extensions: Vec<Extension>,
    #[serde(rename = "leopnt:port_history")]
    port_history: Option<PortHistory>,
    #[serde(rename = "leopnt:code5_bursts")]
    bursts: Option<BurstCapture>,
    #[serde(rename = "leopnt:gate")]
    gate: Option<serde::de::IgnoredAny>,
    #[serde(rename = "leopnt:antenna_port")]
    short_port: Option<serde::de::IgnoredAny>,
}
fn explicit_channels<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<usize>, D::Error> {
    usize::deserialize(d).map(Some)
}
#[derive(Deserialize)]
struct Segment {
    #[serde(rename = "core:sample_start")]
    start: u64,
    #[serde(rename = "core:global_index")]
    hardware_index: Option<u64>,
    #[serde(rename = "core:datetime")]
    utc: Option<String>,
    #[serde(rename = "core:frequency")]
    frequency: Option<f64>,
    #[serde(rename = "core:header_bytes", default)]
    header: u64,
    #[serde(skip)]
    missing_before: Option<u64>,
}

#[derive(Serialize)]
struct SampleIndexInterval {
    first_sample_start: u64,
    next_sample_start: u64,
    missing_samples: u64,
}

#[derive(Serialize)]
struct ReceivedRecord {
    channel_index: usize,
    allocation_sha256: Option<String>,
    retained_allocation: Option<RetainedAllocation>,
    allocation_phase_reference: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    interference_cancellation: Option<crate::receiver::capture::Cancellation>,
    fleet_number: u16,
    counter: u32,
    decoded_gps_ns: Option<i64>,
    message_utc: Option<String>,
    satellite_position_ecef_m: Option<[f64; 3]>,
    satellite_velocity_ecef_m_s: Option<[f64; 3]>,
    ground_vector_ecef_m: Option<[f64; 3]>,
    h3_reference: Value,
    window_sample_start: u64,
    pss_sample_offset: f64,
    #[serde(skip)]
    pss_score: Option<f64>,
    pss_sample: PssSample,
    pilot_symbol_interval: PilotSymbolInterval,
    pilot_carrier: Option<super::carrier::PilotCarrier>,
    pilot_carrier_reason: Option<&'static str>,
    pss_spectrum: PssSpectrum,
}

#[derive(Serialize)]
struct RetainedAllocation {
    h1_hex: String,
    codewords_hex: Vec<String>,
}

/// A CRC-validated H1 with attempted Code 5 words and failed parity.
/// No body identity, clock or range is available from this candidate.
#[derive(Serialize)]
struct ParityRejection {
    pss_sample_offset: f64,
    words_failed: usize,
    words_checked: usize,
}

#[derive(Default)]
struct LaneScan {
    records: Vec<ReceivedRecord>,
    parity_rejections: Vec<ParityRejection>,
}

#[derive(Serialize)]
struct PssSpectrum {
    density_count2_per_hz: Option<Vec<f32>>,
    provenance: &'static str,
    missing_reason: Option<&'static str>,
}

impl PssSpectrum {
    fn at(samples: &[crate::complex::Complex32], offset: usize) -> Self {
        use crate::iq::spectrum::{HannSpectrum, WINDOW};
        let density = samples
            .get(offset..)
            .and_then(|s| s.get(..WINDOW))
            .and_then(|w| HannSpectrum::default().density(w));
        let (provenance, missing_reason) = if density.is_some() {
            ("measured", None)
        } else {
            (
                "unavailable",
                Some("insufficient_contiguous_samples_after_pss"),
            )
        };
        Self {
            density_count2_per_hz: density,
            provenance,
            missing_reason,
        }
    }
}
/// Pilot fit used to space the FFT windows. Motion, sample clock error and
/// interference can all affect this coefficient in a composite recording.
#[derive(Serialize)]
struct PilotSymbolInterval {
    offset_ppm: Option<f64>,
    provenance: &'static str,
    missing_reason: Option<&'static str>,
}

impl PilotSymbolInterval {
    fn from_tracking(scale: Option<f64>) -> Self {
        let offset_ppm = scale
            .filter(|s| *s > 0.)
            .map(|s| (s - 1.) * 1e6)
            .filter(|d| d.is_finite());
        if offset_ppm.is_some() {
            Self {
                offset_ppm,
                provenance: "fitted_nuisance",
                missing_reason: None,
            }
        } else {
            Self {
                offset_ppm: None,
                provenance: "unavailable",
                missing_reason: Some("no_finite_pilot_timing_fit"),
            }
        }
    }
}

/// Address of the ADC interval containing the PSS estimate. The ranging
/// model separately rounds the estimate to the nearest virtual clock tick.
#[derive(Serialize)]
struct PssSample {
    storage_index: u64,
    original_stream_index: Option<u64>,
    missing_reason: Option<&'static str>,
}

impl PssSample {
    fn from_storage(storage_index: u64, segment: Option<&Segment>) -> Self {
        let anchored = segment.and_then(|s| Some((s.start, s.hardware_index?)));
        let original_stream_index = anchored
            .and_then(|(start, first)| first.checked_add(storage_index.checked_sub(start)?));
        Self {
            storage_index,
            original_stream_index,
            missing_reason: if original_stream_index.is_some() {
                None
            } else if anchored.is_some() {
                Some("sample_outside_representable_segment_index")
            } else {
                Some("segment_has_no_explicit_global_index")
            },
        }
    }
}

/// Blindly decode just the supplied single-ADC gate. No neighbouring samples,
/// expected identity, packet contents or expected arrival enter the search.
pub fn decode_code5_gate(bytes: &[u8]) -> Result<Value> {
    if bytes.is_empty() || bytes.len() % 4 != 0 {
        return Err(invalid("gate must contain whole complex ci16 samples"));
    }
    let records = decode_lane(bytes, 4, 0, 0, 0, bytes.len() / 4, None)?.records;
    Ok(
        json!({"event":"code5_gate","packets":records.iter().map(|r| json!({
        "fleet_number":r.fleet_number, "allocation_sha256":r.allocation_sha256,
        "pss_tick_in_gate":r.pss_sample_offset.round() as u64
    })).collect::<Vec<_>>()}),
    )
}

mod passive;
pub use passive::{active_adc_samples, decode_passive_adc, decode_passive_adc_timing, decode_trial_adc};

/// Each spectrum search and FEC decode consumes one physical ADC lane.
fn decode_lane(
    context: &[u8],
    stride: usize,
    channel_index: usize,
    sample_start: u64,
    left: usize,
    owned: usize,
    segment: Option<&Segment>,
) -> Result<LaneScan> {
    let samples = context
        .chunks_exact(stride)
        .map(|tick| super::ci16_le(&tick[4 * channel_index..]))
        .collect::<Vec<_>>();
    let report = CaptureReport::run(
        &samples,
        &CaptureOptions {
            verbose: false,
            ..CaptureOptions::default()
        },
    );
    collect_lane_records(
        report.candidates,
        &samples,
        channel_index,
        sample_start,
        left,
        owned,
        segment,
    )
}

fn collect_lane_records(
    frames: Vec<FrameReport>,
    samples: &[crate::complex::Complex32],
    channel_index: usize,
    sample_start: u64,
    left: usize,
    owned: usize,
    segment: Option<&Segment>,
) -> Result<LaneScan> {
    let mut scan = LaneScan::default();
    for f in frames {
        let Some(epoch) = f.pss_epoch else {
            continue;
        };
        let relative = epoch * resample::DOWN as f64 / resample::UP as f64 - left as f64;
        if !(0.0..owned as f64).contains(&relative) {
            continue;
        }
        let Some(record) = &f.record else {
            if f.status == "code5_record_unavailable" && f.h1.as_ref().is_some_and(|h| h.crc_ok) {
                let failed = f
                    .code5
                    .iter()
                    .filter(|w| !w.converged || w.syndrome_weight != 0)
                    .count();
                if failed > 0 {
                    scan.parity_rejections.push(ParityRejection {
                        pss_sample_offset: relative,
                        words_failed: failed,
                        words_checked: f.code5.len(),
                    });
                }
            }
            continue;
        };
        let allocation_sha256 = f.allocation_sha256();
        let retained_allocation =
            allocation_sha256
                .as_ref()
                .and(f.h1.as_ref())
                .map(|h| RetainedAllocation {
                    h1_hex: h.words.iter().map(|w| format!("{w:08x}")).collect(),
                    codewords_hex: f.code5.iter().map(|w| w.codeword_hex.clone()).collect(),
                });
        let pilot_carrier = super::carrier::PilotCarrier::from_frame(&f);
        scan.records.push(ReceivedRecord {
            channel_index,
            allocation_sha256,
            retained_allocation,
            interference_cancellation: f.cancellation,
            allocation_phase_reference: if f.bpsk_phase_retry {
                "nonpilot_bpsk_axis"
            } else {
                "training_pilots"
            },
            fleet_number: record.fleet_number,
            counter: record.counter,
            decoded_gps_ns: record.gps.total_nanoseconds(),
            message_utc: f.naif_time.map(|t| t.utc_string),
            satellite_position_ecef_m: Some(record.orbital_state.position)
                .filter(|xyz| xyz.iter().all(|v| v.is_finite())),
            satellite_velocity_ecef_m_s: Some(record.orbital_state.velocity.map(f64::from))
                .filter(|v| v.iter().all(|component| component.is_finite())),
            ground_vector_ecef_m: record.ground_vector,
            h3_reference: crate::h3grid::search_reference(record.ground_vector),
            window_sample_start: sample_start,
            pss_sample_offset: relative,
            pss_score: f.pss_score,
            pilot_symbol_interval: PilotSymbolInterval::from_tracking(f.sampling_scale),
            pilot_carrier,
            pilot_carrier_reason: pilot_carrier.is_none().then_some("no_valid_current_frame_pilot_phase"),
            pss_spectrum: PssSpectrum::at(samples, left + relative.floor() as usize),
            pss_sample: PssSample::from_storage(
                sample_start
                    .checked_add(relative.floor() as u64)
                    .ok_or_else(|| invalid("PSS storage index overflow"))?,
                segment,
            ),
        });
    }
    Ok(scan)
}

const FIXED_DWELL_SAMPLES: usize = (crate::receiver::COMPLETE_SLOT as usize + 3)
    * crate::receiver::SYMBOL_SAMPLES
    * resample::DOWN
    / resample::UP;

#[derive(Clone, Copy)]
enum Windows {
    Continuous(usize),
    FixedDwell,
}

#[derive(Clone, Copy)]
enum PilotMode {
    Refit,
    Reuse,
    TrackFleets,
}

impl Windows {
    fn samples(self) -> usize {
        match self {
            Self::Continuous(n) => n,
            Self::FixedDwell => FIXED_DWELL_SAMPLES,
        }
    }
}

// Use the first verified packet. A tie at the ADC's tick resolution has no
// single winner. The receiver never reads a sample beyond the dwell to decide.
fn select_dwell(records: &mut Vec<ReceivedRecord>, samples: usize) -> &'static str {
    records.retain(|r| {
        r.allocation_sha256.is_some()
            && r.pss_sample_offset >= 0.0
            && r.pss_sample_offset.round() < samples as f64
    });
    records.sort_by(|a, b| a.pss_sample_offset.total_cmp(&b.pss_sample_offset));
    match records.as_slice() {
        [] => "no_verified_packet",
        [a, b, ..] if a.pss_sample_offset.round() == b.pss_sample_offset.round() => {
            records.clear();
            "tied_first_arrivals"
        }
        _ => {
            records.truncate(1);
            "verified"
        }
    }
}

struct Window<'a> {
    start: u64,
    count: usize,
    sha256: Option<String>,
    segment: Option<&'a Segment>,
    records: Vec<ReceivedRecord>,
    parity_rejections: Option<Vec<ParityRejection>>,
    dwell_status: Option<&'static str>,
}

impl Window<'_> {
    fn event(&self) -> Value {
        let mut event = json!({
            "event": "window",
            "dataset_verification": "pending_until_dataset_end",
            "sample_start": self.start,
            "sample_count": self.count,
            "window_sha256": self.sha256,
            "capture_segment_sample_start": self.segment.map(|s| s.start),
            "metadata_at_segment_start_utc": self.segment.and_then(|s| s.utc.as_deref()),
            "metadata_at_segment_start_global_index": self.segment.and_then(|s| s.hardware_index),
            "metadata_center_frequency_hz": self.segment.and_then(|s| s.frequency),
            "rf_carrier_hz": null,
            "missing_samples_before_segment": self.segment.and_then(|s| s.missing_before),
            "verified_code5_records": self.records
        });
        if let Some(status) = self.dwell_status {
            event["dwell_status"] = json!(status);
        }
        if let Some(rejections) = &self.parity_rejections {
            event["h1_code5_parity_rejections"] = json!(rejections);
        }
        event
    }
}

pub struct Recording {
    bytes_per_tick: usize,
    dataset: PathBuf,
    meta_path: PathBuf,
    metadata_sha256: Option<String>,
    metadata: Metadata,
    index_intervals: Vec<SampleIndexInterval>,
}

/// Verified bytes and the nominal time axis described by their SigMF metadata.
pub(crate) struct VerifiedSampleTimeline {
    pub(crate) dataset_sha512: String,
    pub(crate) metadata_sha256: String,
    pub(crate) diagnostic: bool,
    pub(crate) channel_count: u64,
    pub(crate) sample_start: u64,
    pub(crate) sample_end: u64,
    // Each storage boundary identifies the number of ADC ticks since recording start,
    // where the original stream indices make that offset known.
    segments: Vec<(u64, Option<u64>)>,
}

impl VerifiedSampleTimeline {
    pub(crate) fn sample_rate_hz(&self) -> u32 {
        SAMPLE_RATE_HZ
    }

    pub(crate) fn nominal_sample_ms(&self, storage_index: u64) -> Option<f64> {
        if !(self.sample_start..self.sample_end).contains(&storage_index) {
            return None;
        }
        let segment = self.segments.partition_point(|&(start, _)| start <= storage_index) - 1;
        let (start, ticks) = self.segments[segment];
        let ticks = ticks?.checked_add(storage_index - start)?;
        Some(ticks as f64 * 1000.0 / f64::from(SAMPLE_RATE_HZ))
    }

    pub(crate) fn nominal_extent_ms(&self) -> f64 {
        let ends = self
            .segments
            .iter()
            .skip(1)
            .map(|&(start, _)| start)
            .chain(std::iter::once(self.sample_end));
        let ticks = self
            .segments
            .iter()
            .zip(ends)
            .filter_map(|(&(start, offset), end)| offset?.checked_add(end - start))
            .max()
            .expect("the first verified segment starts at zero");
        ticks as f64 * 1000.0 / f64::from(SAMPLE_RATE_HZ)
    }
}

impl Recording {
    pub fn open(path: &Path) -> Result<Self> {
        Self::from_metadata(path, &fs::read(path)?)
    }

    /// Parse the same metadata for a native path or a browser-selected File.
    /// This constructor performs no dataset I/O.
    pub fn from_metadata(path: &Path, raw: &[u8]) -> Result<Self> {
        if path.extension().and_then(|s| s.to_str()) != Some("sigmf-meta") {
            return Err(invalid("expected a .sigmf-meta file"));
        }
        let mut metadata: Metadata =
            serde_json::from_slice(raw).map_err(|e| invalid(format!("{}: {e}", path.display())))?;
        let g = &metadata.global;
        let version: Vec<_> = g.version.split('.').collect();
        if version.len() != 3
            || version[0] != "1"
            || !version.iter().all(|v| v.parse::<u32>().is_ok())
            || g.datatype != "ci16_le"
            || g.sample_rate != f64::from(SAMPLE_RATE_HZ)
            || g.trailing != 0
            || g.metadata_only
        {
            return Err(invalid("requires SigMF 1.x sample-interleaved ci16_le at 250 MS/s with no embedded headers or trailing data"));
        }
        if g.gate.is_some() || g.short_port.is_some() {
            return Err(invalid(
                "short diagnostic gates require the gate replay reader",
            ));
        }
        let history_extension = matches!(g.extensions.as_slice(), [e] if !e.optional
            && e.name.as_deref() == Some("leopnt") && e.version.as_deref() == Some("5.0.0"));
        let burst_extension = matches!(g.extensions.as_slice(), [e] if !e.optional && e.name.as_deref() == Some("leopnt") && matches!(e.version.as_deref(), Some("6.0.0" | "7.0.0" | "8.0.0" | "9.0.0" | "10.0.0" | "11.0.0" | "12.0.0")));
        if g.port_history.is_some() != history_extension
            || g.bursts.is_some() != burst_extension
            || (!history_extension
                && !burst_extension
                && g.extensions
                    .iter()
                    .any(|e| !e.optional || e.name.as_deref() == Some("leopnt")))
        {
            return Err(invalid(
                "unsupported extension or missing required diagnostic antenna history declaration",
            ));
        }
        if let Some(burst) = &g.bursts {
            burst.validate(&metadata)?;
        }
        if let Some(history) = &g.port_history {
            history.validate(&metadata)?;
        }
        let bytes_per_tick = g
            .channels
            .unwrap_or(1)
            .checked_mul(4)
            .filter(|&n| n > 0 && n <= isize::MAX as usize)
            .ok_or_else(|| invalid("invalid interleaved channel count"))?;
        if g.sha512
            .as_ref()
            .is_some_and(|s| s.len() != 128 || !s.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return Err(invalid("core:sha512 must be 128 hexadecimal digits"));
        }
        let dataset = match g.dataset.as_deref() {
            Some(name) => {
                if !matches!(
                    Path::new(name).components().collect::<Vec<_>>().as_slice(),
                    [Component::Normal(_)]
                ) || name.contains(['/', '\\'])
                {
                    return Err(invalid(
                        "core:dataset must be a filename in the metadata directory",
                    ));
                }
                path.with_file_name(name)
            }
            None => path.with_extension("sigmf-data"),
        };
        if dataset == path {
            return Err(invalid("metadata and dataset must be different files"));
        }
        let mut previous_start = None;
        let mut indexed_start = None;
        let mut index_intervals = Vec::new();
        for s in &mut metadata.captures {
            if s.header != 0 || s.start < g.offset || previous_start.is_some_and(|p| s.start <= p) {
                return Err(invalid(
                    "segments must have increasing sample indices and no embedded headers",
                ));
            }
            if s.frequency.is_some_and(|f| {
                !(DOWNLINK_BAND_HZ[0] as f64..=DOWNLINK_BAND_HZ[1] as f64).contains(&f)
            }) {
                return Err(invalid(
                    "declared centre frequency outside the configured downlink band",
                ));
            }
            if let Some(t) = &s.utc {
                Epoch::parse_utc(t)?;
            }
            if let Some(index) = s.hardware_index {
                if let Some((start, original)) = indexed_start {
                    let stored = s.start - start;
                    let missing = index.checked_sub(original).and_then(|n| n.checked_sub(stored))
                        .ok_or_else(|| invalid("original stream indices cannot contain the intervening stored samples"))?;
                    index_intervals.push(SampleIndexInterval {
                        first_sample_start: start,
                        next_sample_start: s.start,
                        missing_samples: missing,
                    });
                    if previous_start == Some(start) {
                        s.missing_before = Some(missing);
                    }
                } else if index < s.start - g.offset {
                    return Err(invalid(
                        "original stream index cannot contain the preceding stored samples",
                    ));
                }
                indexed_start = Some((s.start, index));
            }
            previous_start = Some(s.start);
        }
        Ok(Self {
            bytes_per_tick,
            metadata_sha256: crate::bits::sha256_hex(raw),
            meta_path: path.into(),
            dataset,
            metadata,
            index_intervals,
        })
    }

    /// Check the separately selected data object before consuming any samples.
    pub fn validate_dataset(&self, filename: &str, bytes: u64) -> Result<()> {
        if self.dataset.file_name().and_then(|s| s.to_str()) != Some(filename) {
            return Err(invalid("selected filename differs from the SigMF dataset"));
        }
        self.valid_length(bytes)
    }

    fn valid_length(&self, bytes: u64) -> Result<()> {
        if self.metadata.global.port_history.as_ref().is_some_and(|h| {
            u64::try_from(h.end_tick_exclusive - h.start_tick)
                .ok()
                .and_then(|n| n.checked_mul(4))
                != Some(bytes)
        }) {
            return Err(invalid(
                "antenna history length differs from its declared virtual tick interval",
            ));
        }
        if self
            .metadata
            .global
            .bursts
            .as_ref()
            .is_some_and(|b| b.end_tick_exclusive.checked_mul(4) != Some(bytes))
        {
            return Err(invalid(
                "Code 5 burst capture length differs from its virtual clock",
            ));
        }
        if bytes % self.bytes_per_tick as u64 != 0 || bytes == 0 {
            return Err(invalid(
                "dataset needs at least one complete I/Q sample from every interleaved channel",
            ));
        }
        let end = self
            .metadata
            .global
            .offset
            .checked_add(bytes / self.bytes_per_tick as u64)
            .ok_or_else(|| invalid("sample index overflow"))?;
        if self
            .metadata
            .captures
            .last()
            .is_some_and(|s| s.start >= end)
        {
            return Err(invalid("a declared capture segment has no samples"));
        }
        Ok(())
    }

    fn verify_digest(&self, actual: &str) -> Result<()> {
        if self
            .metadata
            .global
            .sha512
            .as_ref()
            .is_some_and(|s| !s.eq_ignore_ascii_case(actual))
        {
            return Err(invalid("dataset SHA-512 differs from core:sha512"));
        }
        Ok(())
    }

    fn open_dataset(&self) -> Result<(File, u64)> {
        let file = File::open(&self.dataset)?;
        let info = file.metadata()?;
        if !info.is_file() {
            return Err(invalid("expected a regular SigMF dataset file"));
        }
        self.valid_length(info.len())?;
        Ok((file, info.len()))
    }

    fn checked_file(&self) -> Result<(File, u64)> {
        let (mut file, len) = self.open_dataset()?;
        if self.metadata.global.sha512.is_some() {
            let mut check = HashReader::new(&mut file);
            io::copy(&mut check, &mut io::sink())?;
            self.verify_digest(&check.digest())?;
            file.rewind()?;
        }
        Ok((file, len))
    }

    pub(crate) fn verified_sample_timeline(&self) -> Result<VerifiedSampleTimeline> {
        let (file, bytes) = self.open_dataset()?;
        let mut input = HashReader::new(file);
        if io::copy(&mut input, &mut io::sink())? != bytes {
            return Err(invalid("dataset length changed during sample timeline verification"));
        }
        let dataset_sha512 = input.digest();
        self.verify_digest(&dataset_sha512)?;

        let sample_start = self.metadata.global.offset;
        let sample_end = sample_start + bytes / self.bytes_per_tick as u64;
        let hardware_origin = self
            .metadata
            .captures
            .first()
            .filter(|segment| segment.start == sample_start)
            .and_then(|segment| segment.hardware_index);
        let segments = std::iter::once((sample_start, Some(0)))
            .chain(self.metadata.captures.iter().filter_map(|segment| {
                (segment.start > sample_start).then_some((
                    segment.start,
                    segment
                        .hardware_index
                        .zip(hardware_origin)
                        .and_then(|(index, origin)| index.checked_sub(origin)),
                ))
            }))
            .collect();
        Ok(VerifiedSampleTimeline {
            dataset_sha512,
            metadata_sha256: self
                .metadata_sha256
                .clone()
                .ok_or_else(|| invalid("missing SigMF metadata digest"))?,
            diagnostic: self.metadata.global.port_history.is_some()
                || self.metadata.global.bursts.is_some(),
            channel_count: (self.bytes_per_tick / 4) as u64,
            sample_start,
            sample_end,
            segments,
        })
    }

    /// Verify a declared hash before replay, then hash the bytes actually sent.
    pub fn replay(&self, output: impl Write, pace: bool) -> Result<()> {
        let (input, expected) = self.checked_file()?;
        let start = Instant::now();
        let wait_until = |deadline: Duration| {
            if let Some(delay) = deadline.checked_sub(start.elapsed()) {
                std::thread::sleep(delay);
            }
        };
        self.replay_file(input, expected, output, pace.then_some(wait_until))
    }

    fn replay_file(
        &self,
        input: File,
        expected: u64,
        mut output: impl Write,
        mut wait_until: Option<impl FnMut(Duration)>,
    ) -> Result<()> {
        let mut buf = vec![0; SAMPLE_RATE_HZ as usize / 1000 * 4];
        let mut input = HashReader::new(input);
        let paced = wait_until.is_some();
        // checked_file verified that every segment begins within this file.
        let mut gaps = self
            .metadata
            .captures
            .iter()
            .filter_map(|s| {
                let missing = s.missing_before.filter(|&n| paced && n > 0)?;
                Some((
                    (s.start - self.metadata.global.offset) * self.bytes_per_tick as u64,
                    missing,
                ))
            })
            .peekable();
        let mut gap_time = Duration::ZERO;
        let mut bytes = 0u64;
        loop {
            if let Some((_, missing)) = gaps.next_if(|(boundary, _)| *boundary == bytes) {
                output.flush()?;
                let rate = u64::from(SAMPLE_RATE_HZ);
                gap_time += Duration::new(missing / rate, (missing % rate) as u32 * 4);
            }
            let chunk = gaps.peek().map_or(buf.len(), |(boundary, _)| {
                (boundary - bytes).min(buf.len() as u64) as usize
            });
            let n = read_retry(&mut input, &mut buf[..chunk])?;
            if n == 0 {
                break;
            }
            bytes = bytes
                .checked_add(n as u64)
                .ok_or_else(|| invalid("wire byte count overflow"))?;
            // At 250 MS/s each lane contributes one byte per nanosecond.
            if let Some(wait) = &mut wait_until {
                wait(Duration::from_nanos(bytes / (self.bytes_per_tick / 4) as u64) + gap_time);
            }
            output.write_all(&buf[..n])?;
        }
        output.flush()?;
        if bytes != expected {
            return Err(invalid("dataset length changed during replay"));
        }
        self.verify_digest(&input.digest())
    }

    /// Emit JSON Lines. A complete recording requires the final dataset_end event.
    pub fn receive(&self, input: impl Read, mut output: impl Write) -> Result<()> {
        self.receive_windows(input, &mut output, Windows::Continuous(COMPLEX_SAMPLES))
    }
    pub fn receive_file(&self, output: impl Write) -> Result<()> {
        let (file, _) = self.checked_file()?;
        self.receive(file, output)
    }

    /// Bounded-memory receiver for a streaming source. Keep the input phase
    /// aligned between neighboring windows and restart at capture boundaries.
    pub fn receive_stream(&self, input: impl Read, mut output: impl Write) -> Result<()> {
        self.receive_windows(input, &mut output, Windows::Continuous(1_562_500))
    }

    /// Decode a single forward pass in nonoverlapping single-ADC dwells.
    pub fn receive_fixed_dwells(&self, input: impl Read, mut output: impl Write) -> Result<()> {
        if self.bytes_per_tick != 4 {
            return Err(invalid("fixed dwells require one ci16 ADC lane"));
        }
        self.receive_windows(input, &mut output, Windows::FixedDwell)
    }

    pub fn receive_fixed_file(&self, output: impl Write) -> Result<()> {
        // Windows are provisional until visit_windows validates the final digest.
        let (file, _) = self.open_dataset()?;
        self.receive_fixed_dwells(file, output)
    }

    /// Independent single-lane tracking experiment on the same SigMF data.
    /// The tracker never projects its lock across a declared capture boundary.
    pub fn track_code5(&self, input: impl Read) -> Result<Value> {
        self.track_code5_impl(input, PilotMode::Refit)
    }

    pub fn track_code5_reusing(&self, input: impl Read) -> Result<Value> {
        self.track_code5_impl(input, PilotMode::Reuse)
    }

    pub fn track_code5_fleets(&self, input: impl Read) -> Result<Value> {
        self.track_code5_impl(input, PilotMode::TrackFleets)
    }

    fn track_code5_impl(&self, input: impl Read, mode: PilotMode) -> Result<Value> {
        use crate::receiver::tracking::{track, track_fleets, track_reusing};
        if self.bytes_per_tick != 4 {
            return Err(invalid("frame tracking requires one ci16 ADC lane"));
        }
        let mut input = HashReader::new(input);
        let mut start = self.metadata.global.offset;
        let mut segments = self.metadata.captures.iter().peekable();
        let mut reports = Vec::new();
        loop {
            segments.next_if(|s| s.start == start);
            let declared_count = segments.peek().map(|s| s.start - start);
            let bytes = declared_count
                .map(|count| {
                    count.checked_mul(4).ok_or_else(|| invalid("segment size overflow"))
                })
                .transpose()?;
            let segment = (&mut input).take(bytes.unwrap_or(u64::MAX));
            let report = match mode {
                PilotMode::Refit => track(segment),
                PilotMode::Reuse => track_reusing(segment),
                PilotMode::TrackFleets => track_fleets(segment),
            }?;
            if report.source_samples == 0
                || declared_count.is_some_and(|count| count != report.source_samples)
            {
                return Err(invalid("empty or truncated capture segment"));
            }
            reports.push(json!({"sample_start": start, "tracking": report}));
            start = start.checked_add(report.source_samples)
                .ok_or_else(|| invalid("sample index overflow"))?;
            if segments.peek().is_none() {
                break;
            }
        }
        let digest = input.digest();
        self.verify_digest(&digest)?;
        Ok(json!({
            "event": "code5_tracking",
            "schema": "leopnt-ku-tracking/v1",
            "pilot_mode": match mode {
                PilotMode::Refit => "refit_each_frame",
                PilotMode::Reuse => "reuse_or_refit",
                PilotMode::TrackFleets => "independent_fleet_locks",
            },
            "dataset_sha512": digest,
            "metadata_sha256": self.metadata_sha256,
            "sample_count": start - self.metadata.global.offset,
            "sample_rate_hz": SAMPLE_RATE_HZ,
            "segments": reports,
            "provenance": {
                "decoded": ["fleet_number", "counter", "counter_14bit", "gps_ns", "reused_pilot_counter"],
                "measured": ["pss_sample_offset"],
                "derived": ["allocation_sha256", "sample_count", "sample_start",
                    "source_samples", "acquisition_searches", "predicted_searches",
                    "predicted_searches_without_verified_match", "drops_to_acquisition",
                    "input_available_through_sample_exclusive", "reused_pilot_packets",
                    "full_pilot_retries"]
            }
        }))
    }

    fn receive_windows(
        &self,
        input: impl Read,
        output: &mut impl Write,
        window: Windows,
    ) -> Result<()> {
        let end = self.visit_windows(input, window, |w| {
            let mut event = w.event();
            if self.metadata.global.port_history.is_some() || self.metadata.global.bursts.is_some()
            {
                event["diagnostic"] = json!(true);
            }
            line(output, &event)
        })?;
        line(output, &end)
    }

    fn visit_windows(
        &self,
        input: impl Read,
        window: Windows,
        mut emit: impl FnMut(Window<'_>) -> Result<()>,
    ) -> Result<Value> {
        let mut input = HashReader::new(input);
        let mut start = self.metadata.global.offset;
        let mut segments = self.metadata.captures.iter().peekable();
        let mut verified_fleets = BTreeSet::new();
        let mut first_four = dwell::FirstFour::default();
        let mut arrivals = BurstObservations::default();
        let mut fitted_bpsk_phase = false;
        let mut fitted_cancellation = false;
        let mut fitted_symbol_interval = false;
        let mut windows = 0u64;
        let stride = self.bytes_per_tick;
        let channels = stride / 4;
        loop {
            let current = segments.next_if(|s| s.start == start);
            let available = segments.peek().map(|s| s.start - start);
            let byte_limit = available
                .map(|n| {
                    n.checked_mul(stride as u64)
                        .ok_or_else(|| invalid("segment size overflow"))
                })
                .transpose()?;
            let mut segment = (&mut input).take(byte_limit.unwrap_or(u64::MAX));
            let count = consume_windows(
                &mut segment,
                window,
                stride,
                |context, left, owned, offset| {
                    let sample_start = start
                        .checked_add(offset)
                        .ok_or_else(|| invalid("sample index overflow"))?;
                    let mut records = Vec::new();
                    let mut parity_rejections = (self.metadata.global.bursts.is_some()
                        && channels == 1
                        && matches!(window, Windows::Continuous(_)))
                    .then(Vec::new);
                    for channel in 0..channels {
                        let scan = decode_lane(
                            context,
                            stride,
                            channel,
                            sample_start,
                            left,
                            owned,
                            current,
                        )?;
                        records.extend(scan.records);
                        if let Some(rejections) = &mut parity_rejections {
                            rejections.extend(scan.parity_rejections);
                        }
                    }
                    let dwell_status = matches!(window, Windows::FixedDwell)
                        .then(|| select_dwell(&mut records, owned));
                    if let (Some("verified"), [r]) = (dwell_status, records.as_slice()) {
                        first_four.observe(r, current)?;
                    }
                    if let Some(b) = &self.metadata.global.bursts {
                        for r in &records {
                            arrivals.observe(b, r)?;
                        }
                    }
                    fitted_bpsk_phase |= records
                        .iter()
                        .any(|r| r.allocation_phase_reference == "nonpilot_bpsk_axis");
                    fitted_cancellation |= records
                        .iter()
                        .any(|r| r.interference_cancellation.is_some());
                    fitted_symbol_interval |= records
                        .iter()
                        .any(|r| r.pilot_symbol_interval.offset_ppm.is_some());
                    verified_fleets.extend(records.iter().map(|r| r.fleet_number));
                    records.sort_by(|a, b| {
                        a.pss_sample_offset
                            .total_cmp(&b.pss_sample_offset)
                            .then(a.channel_index.cmp(&b.channel_index))
                    });
                    let block = &context[left * stride..(left + owned) * stride];
                    emit(Window {
                        dwell_status,
                        start: sample_start,
                        count: owned,
                        sha256: crate::bits::sha256_hex(block),
                        segment: current,
                        records,
                        parity_rejections,
                    })?;
                    windows += 1;
                    Ok(())
                },
            )?;
            if available.is_some_and(|n| count != n) {
                return Err(invalid("dataset ended before a declared capture segment"));
            }
            if count == 0 {
                return Err(invalid(
                    "empty recording or declared segment without samples",
                ));
            }
            start = start
                .checked_add(count)
                .ok_or_else(|| invalid("sample index overflow"))?;
            if segments.peek().is_none() {
                break;
            }
        }
        let digest = input.digest();
        self.verify_digest(&digest)?;
        let mut end = json!({
            "event": "dataset_end",
            "schema": "leopnt-stream250/v1",
            "metadata_path": self.meta_path,
            "metadata_sha256": self.metadata_sha256,
            "dataset_sha512": digest,
            "reference_hash_status": if self.metadata.global.sha512.is_some() { "verified" } else { "no_reference_digest" },
            "window_count": windows,
            "channel_count": channels,
            "channel_count_source": if self.metadata.global.channels.is_some() { "metadata" } else { "sigmf_default" },
            "sample_index_intervals": self.index_intervals,
            "sample_count": start - self.metadata.global.offset,
            "sample_rate_hz": self.metadata.global.sample_rate,
            "pss_spectrum_analysis": {"window":"periodic_hann", "window_samples":super::spectrum::WINDOW, "fft_bins":super::spectrum::FFT, "frequency_order":"ascending_from_negative_nyquist", "unit":"ADC_count^2/Hz", "parameter_provenance":"derived"},
            "decoded_fleet_numbers": verified_fleets,
            "distinct_decoded_fleet_count": verified_fleets.len(),
            "actual_simultaneously_received_count": null,
            "receiver_clock_uncertainty_ns": null,
            "ranging": {
                "epoch_utc": null,
                "observations": [],
                "missing_inputs": ["common_receive_latch", "independent_corrected_pseudoranges_and_uncertainties"],
                "reason": "Code 5 message times and sample offsets alone do not provide synchronized corrected pseudoranges."
            },
            "reason": "Segment metadata is copied when declared. Loss intervals require two explicit original stream indices. Loss at an individual boundary requires indices on both adjacent segments. Independent RF calibration, receiver clock uncertainty and synchronized channel locks are unavailable.",
            "code5_spatial_scope": "Satellite ECEF position (metres, binary64) and velocity (metres/second, binary32 widened exactly to binary64) are decoded from the same allocation. A null satellite vector has a nonfinite component. A null ground vector has no validated ellipsoid point in its record. Message UTC requires a valid decoded GPS field and successful LSK conversion. The message supplies neither a receiver position nor a receiver timestamp.",
            "allocation_sha256_scope": "SHA-256 of retained H1 in network byte order followed by all post-FEC Code 5 codewords. A null digest means those validated bytes are unavailable. Equal digests verify message content only.",
            "provenance": {
                "decoded": ["verified_code5_records.fleet_number", "verified_code5_records.counter", "decoded_fleet_numbers",
                    "verified_code5_records.satellite_position_ecef_m", "verified_code5_records.satellite_velocity_ecef_m_s",
                    "verified_code5_records.retained_allocation", "verified_code5_records.ground_vector_ecef_m",
                    "capture_segment_sample_start", "metadata_at_segment_start_utc", "metadata_at_segment_start_global_index", "metadata_center_frequency_hz", "sample_rate_hz",
                    "sample_index_intervals.first_sample_start", "sample_index_intervals.next_sample_start"],
                "measured": ["verified_code5_records.pss_sample_offset", "verified_code5_records.pss_spectrum.density_count2_per_hz",
                    "verified_code5_records.pilot_carrier.baseband_offset_hz_nominal",
                    "verified_code5_records.pilot_carrier.formal_sigma_hz",
                    "verified_code5_records.pilot_carrier.phase_residual_rms_rad",
                    "verified_code5_records.pilot_carrier.phase_coherence"],
                "derived": ["verified_code5_records.allocation_sha256", "verified_code5_records.h3_reference.matching_cells", "channel_count", "verified_code5_records.channel_index", "verified_code5_records.decoded_gps_ns", "verified_code5_records.message_utc", "verified_code5_records.window_sample_start", "verified_code5_records.pss_sample.storage_index", "verified_code5_records.pss_sample.original_stream_index", "sample_start", "sample_count", "missing_samples_before_segment", "sample_index_intervals.missing_samples", "window_count", "distinct_decoded_fleet_count", "digests"],
                "fitted_nuisance": [],
                "unavailable": ["rf_carrier_hz", "actual_simultaneously_received_count", "receiver_clock_uncertainty_ns"]
            }
        });
        end["provenance"]["derived"].as_array_mut().unwrap().extend([
            json!("verified_code5_records.pilot_carrier.first_slot"),
            json!("verified_code5_records.pilot_carrier.last_slot"),
        ]);
        if matches!(window, Windows::FixedDwell) {
            end["receiver_policy"] = json!("fixed_single_adc_dwells");
            end["dwell_samples"] = json!(FIXED_DWELL_SAMPLES);
            end["first_four_fleet_scan"] = json!(first_four.finish());
            end["provenance"]["decoded"]
                .as_array_mut()
                .unwrap()
                .extend([
                    json!("first_four_fleet_scan.arrivals[].fleet_number"),
                    json!("first_four_fleet_scan.arrivals[].capture_segment_sample_start"),
                ]);
            end["provenance"]["derived"]
                .as_array_mut()
                .unwrap()
                .extend([
                    json!("dwell_samples"),
                    json!("first_four_fleet_scan.arrivals[].allocation_sha256"),
                    json!("first_four_fleet_scan.arrivals[].pss_nearest_sample.storage_index"),
                    json!(
                        "first_four_fleet_scan.arrivals[].pss_nearest_sample.original_stream_index"
                    ),
                    json!("first_four_fleet_scan.span_samples"),
                    json!("first_four_fleet_scan.missing_samples"),
                ]);
        }
        if fitted_bpsk_phase {
            end["provenance"]["fitted_nuisance"] = json!(["Per-slot common BPSK phase used for decision rotation on nonpilot_bpsk_axis records (radians); angles are not retained."]);
        }
        if fitted_symbol_interval {
            end["provenance"]["fitted_nuisance"]
                .as_array_mut()
                .unwrap()
                .push(json!(
                    "verified_code5_records.pilot_symbol_interval.offset_ppm"
                ));
        }
        if fitted_cancellation {
            end["provenance"]["derived"]
                .as_array_mut()
                .unwrap()
                .extend([
                    json!("interference_cancellation.source_allocation_sha256"),
                    json!("interference_cancellation.initial_failed_words"),
                    json!("interference_cancellation.checked_words"),
                ]);
            end["provenance"]["fitted_nuisance"].as_array_mut().unwrap().push(
                json!("Per-symbol complex projection coefficient of verified interfering symbols (ADC counts per normalized template unit, not retained).")
            );
        }
        if let Some(b) = &self.metadata.global.bursts {
            self.valid_length(
                start
                    .checked_mul(4)
                    .ok_or_else(|| invalid("burst length overflow"))?,
            )?;
            end["diagnostic"] = json!(true);
            end["code5_bursts"] = json!(b);
            end["diagnostic_rf_window_hz"] = json!(b.rf_window());
            let class = if b.rf_window().is_some() {
                "derived"
            } else {
                "unavailable"
            };
            end["provenance"][class]
                .as_array_mut()
                .unwrap()
                .push(json!("diagnostic_rf_window_hz"));
            end["rf_window_reason"] = json!(if b.rf_window().is_some() {
                "Nominal complex ADC interval [lower, upper), derived from diagnostic centre and sample rate; physical tuning and occupied bandwidth are unmeasured."
            } else {
                "Earlier burst metadata does not declare the complex ADC centre convention."
            });
            end["ranging"] = arrivals.finish(b);
            end["reason"] = if b.snapshot_ticks_equivalent.is_some() {
                json!("One diagnostic antenna. The PSS envelope delay and carrier phase at arrival use the moving phase centre and Earth rotation. Read ranging for snapshot eligibility. Actual hardware timing and accuracy are unavailable.")
            } else if b.propagation_model.is_some() {
                json!("One virtual antenna and common transmit PSS epoch. Ranging uses a fixed receiver phase centre and the satellite emission position rotated to reception axes. Fleet and satellite state are decoded from IQ. Physical airborne count and accuracy are unavailable.")
            } else {
                json!("One virtual antenna and common transmit PSS epoch. The range model uses geometry frozen at that epoch. Fleet and satellite state are decoded from IQ. Actual airborne channel count and accuracy are unavailable.")
            };
            end["provenance"]["burst_fields"] = json!({
                "decoded":["ranging.observations[].fleet_number","ranging.observations[].satellite_ecef_m","ranging.observations[].h3_search_center_ecef_m"],
                "measured":["verified_code5_records.pss_sample_offset"],
                "derived":["ranging.receive_span_ticks","ranging.observations[].pss_receive_tick","ranging.observations[].pseudorange_m","ranging.observations[].sigma_m","ranging.observations[].latch_tick","ranging.observations[].state_gps_ns"],
                "diagnostic_inputs":["code5_bursts.utc","code5_bursts.delay_sigma_m","code5_bursts.diagnostic_frequency_hz","code5_bursts.end_tick_exclusive"],"fitted_nuisance":[]});
            if matches!(window, Windows::Continuous(_)) && channels == 1 {
                end["provenance"]["h1_code5_parity_rejections"] = json!({
                    "measured":["pss_sample_offset"], "derived":["words_failed","words_checked"],
                    "units":{"pss_sample_offset":"complex ADC samples from window start",
                             "words_failed":"codewords","words_checked":"codewords"}
                });
            }
        }
        if let Some(h) = &self.metadata.global.port_history {
            self.valid_length(
                (start - self.metadata.global.offset)
                    .checked_mul(stride as u64)
                    .ok_or_else(|| invalid("sample byte count overflow"))?,
            )?;
            end["diagnostic"] = json!(true);
            end["simulation_port"] = json!(h);
            end["ranging"]["epoch_utc"] = json!(h.utc);
            end["ranging"]["missing_inputs"] = json!([
                "per_emitter_identity_and_transmit_time",
                "independent_corrected_pseudoranges_and_uncertainties"
            ]);
            end["ranging"]["reason"] = json!("The virtual ADC clock is declared, but a donor PDU does not identify the transmitting path or calibrate a range.");
            end["provenance"]["derived"]
                .as_array_mut()
                .expect("declared derived fields")
                .extend(
                    [
                        "simulation_port.start_tick",
                        "simulation_port.latch_tick",
                        "simulation_port.end_tick_exclusive",
                        "simulation_port.utc",
                    ]
                    .map(|field| json!(field)),
                );
            end["provenance"]["diagnostic_inputs"] =
                json!({"simulation_port.diagnostic_frequency_hz": h.carrier_source});
            end["reason"] = json!("The port sums virtual paths that replay one shared recording. Decoded states and message epochs belong to its donor. A simulated transmitter identity and simultaneous lock count cannot be inferred.");
        }
        Ok(end)
    }

    /// Evaluate the recording through the same decoder as stream250. Only a
    /// declared reception timestamp can link a segment to a flight sample.
    pub fn flight_evidence(&self, flight: &crate::simulation::flight::Flight) -> Result<Value> {
        self.acquisition_evidence(Some(flight))
    }

    /// Decode the supplied IQ even if no corresponding aircraft pose log exists.
    pub fn acquisition_evidence(
        &self,
        flight: Option<&crate::simulation::flight::Flight>,
    ) -> Result<Value> {
        use crate::simulation::flight::time_key;
        use std::collections::BTreeMap;
        #[derive(Serialize)]
        struct AcquisitionSegment<'a> {
            sample_start: u64,
            sample_count: u64,
            metadata_at_segment_start_global_index: Option<u64>,
            metadata_center_frequency_hz: Option<f64>,
            rf_carrier_hz: Option<f64>,
            missing_samples_before_segment: Option<u64>,
            metadata_at_segment_start_utc: Option<String>,
            matching_flight_sample_utc: Option<&'a str>,
            time_join_status: &'static str,
            decoded_fleet_numbers: BTreeSet<u16>,
            verified_code5_records: Vec<ReceivedRecord>,
        }
        let mut poses = BTreeMap::new();
        for p in flight.into_iter().flat_map(|f| &f.samples) {
            if poses.insert(time_key(&p.utc)?, p.utc.as_str()).is_some() {
                return Err(invalid("ambiguous flight timestamps in reception join"));
            }
        }
        let mut segments = BTreeMap::new();
        let (file, _) = self.checked_file()?;
        let end = self.visit_windows(file, Windows::Continuous(COMPLEX_SAMPLES), |w| {
            let start = w.segment.map_or(self.metadata.global.offset, |s| s.start);
            let utc = w.segment.and_then(|s| s.utc.as_deref());
            let entry = match segments.entry(start) {
                std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::btree_map::Entry::Vacant(entry) => {
                    let matched = utc
                        .map(time_key)
                        .transpose()?
                        .and_then(|key| poses.get(&key).copied());
                    entry.insert(AcquisitionSegment {
                        sample_start: start,
                        sample_count: 0,
                        metadata_at_segment_start_global_index: w
                            .segment
                            .and_then(|s| s.hardware_index),
                        metadata_center_frequency_hz: w.segment.and_then(|s| s.frequency),
                        rf_carrier_hz: None,
                        missing_samples_before_segment: w.segment.and_then(|s| s.missing_before),
                        metadata_at_segment_start_utc: utc.map(str::to_owned),
                        matching_flight_sample_utc: matched,
                        time_join_status: if utc.is_none() {
                            "no_receiver_timestamp"
                        } else if flight.is_none() {
                            "no_flight_telemetry"
                        } else if matched.is_some() {
                            "declared_utc_match"
                        } else {
                            "no_exact_flight_epoch"
                        },
                        decoded_fleet_numbers: BTreeSet::new(),
                        verified_code5_records: Vec::new(),
                    })
                }
            };
            entry.sample_count += w.count as u64;
            entry
                .decoded_fleet_numbers
                .extend(w.records.iter().map(|r| r.fleet_number));
            entry.verified_code5_records.extend(w.records);
            Ok(())
        })?;
        Ok(json!({
            "dataset":end, "segments":segments.into_values().collect::<Vec<_>>(),
            "pose_time_source":flight.map(|f| &f.source), "pose_time_source_kind":flight.map(|f| &f.source_kind),
            "scope":"Decoded fleet identifiers cover each acquisition segment. A matching flight sample references the declared segment start only. Clock alignment uncertainty is unavailable."
        }))
    }
}

fn read_retry(reader: &mut impl Read, buf: &mut [u8]) -> io::Result<usize> {
    loop {
        match reader.read(buf) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            other => return other,
        }
    }
}

struct HashReader<R> {
    inner: R,
    hash: Sha512,
}
impl<R> HashReader<R> {
    fn new(inner: R) -> Self {
        Self {
            inner,
            hash: Sha512::new(),
        }
    }
    fn digest(self) -> String {
        crate::bits::format_hex_bytes(&self.hash.finalize())
    }
}
impl<R: Read> Read for HashReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.hash.update(&buf[..n]);
        Ok(n)
    }
}

fn line(out: &mut impl Write, value: &Value) -> Result<()> {
    serde_json::to_writer(&mut *out, value).map_err(|e| invalid(e.to_string()))?;
    out.write_all(b"\n")?;
    out.flush()?;
    Ok(())
}

/// Continuous decoding reads aligned guard samples across internal boundaries.
/// Fixed dwells finish using only their own samples, including a short final dwell.
fn consume_windows(
    reader: &mut impl Read,
    window: Windows,
    stride: usize,
    mut emit: impl FnMut(&[u8], usize, usize, u64) -> Result<()>,
) -> Result<u64> {
    let guard = match window {
        Windows::FixedDwell => 0,
        Windows::Continuous(_) => {
            (2 * SAMPLE_RATE_HZ as usize)
                .div_ceil(crate::grid::FRAME_RATE_HZ as usize)
                .div_ceil(resample::DOWN)
                * resample::DOWN
        }
    };
    let window = window.samples();
    let mut data = Vec::new();
    let mut left = 0usize;
    let mut offset = 0u64;
    loop {
        let target = (left + window + guard)
            .checked_mul(stride)
            .filter(|&n| n <= isize::MAX as usize)
            .ok_or_else(|| invalid("interleaved receiver window exceeds addressable memory"))?;
        let needed = target - data.len();
        let read = reader.take(needed as u64).read_to_end(&mut data)?;
        if data.len() % stride != 0 {
            return Err(invalid("truncated interleaved I/Q sample group"));
        }
        let owned = (data.len() / stride - left).min(window);
        if owned == 0 {
            break;
        }
        emit(&data, left, owned, offset)?;
        offset = offset
            .checked_add(owned as u64)
            .ok_or_else(|| invalid("sample count overflow"))?;
        let end = left + owned;
        if read < needed && end == data.len() / stride {
            break;
        }
        left = guard.min(end);
        data.drain(..(end - left) * stride);
    }
    Ok(offset)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    // Digital framing fixtures exercise format arithmetic only. They carry no aircraft or RF observations.
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "leopnt-stream-test-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
        fn save(&self, meta: &Value, data: &[u8]) -> Result<Recording> {
            fs::write(self.0.join("test.sigmf-data"), data)?;
            let path = self.0.join("test.sigmf-meta");
            fs::write(&path, serde_json::to_vec(meta).unwrap())?;
            Recording::open(&path)
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn meta() -> Value {
        json!({"global":{"core:version":"1.2.6","core:datatype":"ci16_le","core:sample_rate":SAMPLE_RATE_HZ},"captures":[],"annotations":[]})
    }

    #[test]
    fn frame_tracking_preserves_capture_segments_and_checks_the_input_digest() {
        use sha2::Digest;
        let mut data = vec![0u8; 100_000];
        let mut metadata = meta();
        metadata["captures"] = json!([{"core:sample_start": 0}, {"core:sample_start": 10_000}]);
        metadata["global"]["core:sha512"] = json!(format!("{:x}", sha2::Sha512::digest(&data)));
        let recording = Recording::from_metadata(
            Path::new("test.sigmf-meta"), &serde_json::to_vec(&metadata).unwrap(),
        ).unwrap();
        let tracked = recording.track_code5(data.as_slice()).unwrap();
        assert_eq!(tracked["sample_count"], 25_000);
        let segments = tracked["segments"].as_array().unwrap();
        assert_eq!(segments.len(), 2);
        assert_eq!(segments[0]["tracking"]["source_samples"], 10_000);
        assert_eq!(segments[1]["sample_start"], 10_000);
        assert_eq!(segments[1]["tracking"]["acquisition_searches"], 1);
        assert_eq!(segments[1]["tracking"]["packets"], json!([]));
        data[41_000] = 1;
        assert!(recording.track_code5(data.as_slice()).is_err());
    }

    fn events(bytes: &[u8]) -> Vec<Value> {
        std::str::from_utf8(bytes)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }
    #[test]
    fn fixed_dwells_emit_before_reading_any_bytes_from_the_next_gate() {
        use std::cell::Cell;
        struct ShortReader<'a> {
            unread: &'a [u8],
            consumed: &'a Cell<usize>,
        }
        impl Read for ShortReader<'_> {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                let n = self.unread.len().min(buf.len()).min(1009);
                buf[..n].copy_from_slice(&self.unread[..n]);
                self.unread = &self.unread[n..];
                self.consumed.set(self.consumed.get() + n);
                Ok(n)
            }
        }
        let samples = 2 * FIXED_DWELL_SAMPLES + 11;
        let bytes = vec![0u8; 4 * samples];
        let consumed = Cell::new(0);
        let mut reader = ShortReader {
            unread: &bytes,
            consumed: &consumed,
        };
        let mut lengths = Vec::new();
        let total = consume_windows(
            &mut reader,
            Windows::FixedDwell,
            4,
            |data, left, owned, offset| {
                assert_eq!(left, 0);
                assert_eq!(data.len(), owned * 4);
                assert_eq!(consumed.get(), (offset as usize + owned) * 4);
                lengths.push(owned);
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(lengths, vec![FIXED_DWELL_SAMPLES, FIXED_DWELL_SAMPLES, 11]);
        assert_eq!(total, samples as u64);
        assert!(consume_windows(
            &mut &bytes[..7],
            Windows::FixedDwell,
            4,
            |_, _, _, _| Ok(())
        )
        .is_err());
    }

    #[test]
    fn fixed_acquisition_rejects_multiple_lanes_and_publishes_no_end_on_hash_failure() {
        let fixture = Fixture::new();
        let mut m = meta();
        let bytes = [0u8; 16];
        m["global"]["core:num_channels"] = 2.into();
        let mut output = Vec::new();
        assert!(fixture
            .save(&m, &bytes)
            .unwrap()
            .receive_fixed_file(&mut output)
            .is_err());
        assert!(output.is_empty());
        m["global"]["core:num_channels"] = 1.into();
        m["global"]["core:sha512"] = json!("f".repeat(128));
        let error = fixture
            .save(&m, &bytes)
            .unwrap()
            .receive_fixed_file(&mut output)
            .unwrap_err();
        assert!(error.to_string().contains("SHA-512"));
        let rows = events(&output);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["event"], "window");
        assert_eq!(rows[0]["dataset_verification"], "pending_until_dataset_end");
    }

    #[test]
    fn dwell_selection_requires_one_earliest_in_range_verified_arrival() {
        let packet = |offset: f64, verified: bool| ReceivedRecord {
            channel_index: 0,
            retained_allocation: None,
            satellite_velocity_ecef_m_s: None,
            allocation_sha256: verified.then(|| "test-verified-allocation".to_string()),
            allocation_phase_reference: "test",
            interference_cancellation: None,
            fleet_number: 0,
            counter: 0,
            decoded_gps_ns: None,
            message_utc: None,
            satellite_position_ecef_m: None,
            ground_vector_ecef_m: None,
            h3_reference: Value::Null,
            window_sample_start: 0,
            pss_sample_offset: offset,
            pss_score: None,
            pss_sample: PssSample::from_storage(0, None),
            pilot_symbol_interval: PilotSymbolInterval::from_tracking(None),
            pilot_carrier: None,
            pilot_carrier_reason: None,
            pss_spectrum: PssSpectrum::at(&[], 0),
        };
        let mut rows = vec![packet(5.0, true), packet(2.3, true), packet(2.1, true)];
        assert_eq!(select_dwell(&mut rows, 8), "tied_first_arrivals");
        assert!(rows.is_empty());
        let mut rows = vec![packet(1.0, false), packet(7.9, true), packet(-0.1, true)];
        assert_eq!(select_dwell(&mut rows, 8), "no_verified_packet");
        assert!(rows.is_empty());
        let mut rows = vec![packet(5.0, true), packet(3.2, true)];
        assert_eq!(select_dwell(&mut rows, 8), "verified");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].pss_sample_offset, 3.2);
    }

    #[test]
    fn sample_address_requires_the_current_segments_original_stream_anchor() {
        let segment = |start, index| Segment {
            start,
            hardware_index: index,
            utc: None,
            frequency: None,
            header: 0,
            missing_before: None,
        };
        let base = (1_u64 << 53) + 7;
        let s = segment(base, Some(base + 900));
        let a = PssSample::from_storage(base + 17, Some(&s));
        assert_eq!(
            (a.storage_index, a.original_stream_index),
            (base + 17, Some(base + 917))
        );
        assert!(a.missing_reason.is_none());
        let zero = segment(27, Some(0));
        assert_eq!(
            PssSample::from_storage(27, Some(&zero)).original_stream_index,
            Some(0)
        );
        for segment in [None, Some(segment(base + 18, None))].iter() {
            let a = PssSample::from_storage(base + 20, segment.as_ref());
            assert!(a.original_stream_index.is_none());
            assert_eq!(
                a.missing_reason,
                Some("segment_has_no_explicit_global_index")
            );
        }
        let last = segment(0, Some(u64::MAX));
        assert_eq!(
            PssSample::from_storage(1, Some(&last)).missing_reason,
            Some("sample_outside_representable_segment_index")
        );
    }

    #[test]
    fn coded_burst_envelope_requires_diagnostic_clock_and_never_counts_hardware_locks() {
        let f = Fixture::new();
        let bytes = [0_u8; 16];
        let mut m = meta();
        m["captures"] = json!([{"core:sample_start":0}]);
        let g = &mut m["global"];
        g["core:num_channels"] = 1.into();
        g["core:sha512"] = json!(format!("{:x}", Sha512::digest(bytes)));
        g["core:extensions"] = json!([{"name":"leopnt","version":"6.0.0","optional":false}]);
        g["leopnt:code5_bursts"] = json!({"diagnostic":true, "model":"common_pss_epoch_frozen_geometry",
            "utc":"2026-11-29T13:42:42Z","clock_id":"virtual-receiver","end_tick_exclusive":4,
            "carrier_source":"user_supplied","diagnostic_frequency_hz":12.7e9,"rf_carrier_hz":null,"delay_sigma_m":null});
        let mut output = Vec::new();
        f.save(&m, &bytes)
            .unwrap()
            .receive_file(&mut output)
            .unwrap();
        let rows = events(&output);
        assert!(rows.iter().all(|r| r["diagnostic"] == true));
        assert_eq!(rows[0]["h1_code5_parity_rejections"], json!([]));
        let end = rows.last().unwrap();
        assert_eq!(end["ranging"]["observations"], json!([]));
        assert!(end["ranging"]["missing_inputs"]
            .as_array()
            .unwrap()
            .contains(&json!("diagnostic_delay_uncertainty")));
        assert!(end["actual_simultaneously_received_count"].is_null());
        let mut wide = m.clone();
        wide["global"]["core:extensions"][0]["version"] = json!("7.0.0");
        assert!(f.save(&wide, &bytes).is_err());
        wide["global"]["leopnt:code5_bursts"]["envelope_model"] =
            json!("one_way_constant_range_rate");
        assert!(f.save(&wide, &bytes).is_ok());
        let mut centered = wide.clone();
        centered["global"]["core:extensions"][0]["version"] = json!("8.0.0");
        assert!(f.save(&centered, &bytes).is_err());
        centered["global"]["leopnt:code5_bursts"]["rf_reference"] =
            json!("complex_baseband_center");
        for outside in [10.7e9, 10.825e9 - 1., 12.575e9 + 1., 12.7e9] {
            centered["global"]["leopnt:code5_bursts"]["diagnostic_frequency_hz"] = json!(outside);
            assert!(f.save(&centered, &bytes).is_err());
        }
        for centre in [10.825e9, 11.7e9, 12.575e9] {
            centered["global"]["leopnt:code5_bursts"]["diagnostic_frequency_hz"] = json!(centre);
            let mut out = Vec::new();
            f.save(&centered, &bytes)
                .unwrap()
                .receive_file(&mut out)
                .unwrap();
            assert_eq!(
                events(&out).last().unwrap()["diagnostic_rf_window_hz"],
                json!([centre - 125e6, centre + 125e6])
            );
        }
        assert!(end["diagnostic_rf_window_hz"].is_null());
        let mut spectral = centered.clone();
        spectral["global"]["core:extensions"][0]["version"] = json!("9.0.0");
        assert!(f.save(&spectral, &bytes).is_err());
        spectral["global"]["leopnt:code5_bursts"]["port_model"] =
            json!("te10_per_received_harmonic");
        assert!(f.save(&spectral, &bytes).is_ok());
        let mut rotating = spectral.clone();
        rotating["global"]["core:extensions"][0]["version"] = json!("10.0.0");
        assert!(f.save(&rotating, &bytes).is_err());
        rotating["global"]["leopnt:code5_bursts"]["propagation_model"] =
            json!("wgs84_rotating_earth");
        assert!(f.save(&rotating, &bytes).is_ok());
        let mut moving = rotating.clone();
        moving["global"]["core:extensions"][0]["version"] = json!("11.0.0");
        assert!(f.save(&moving, &bytes).is_err());
        moving["global"]["leopnt:code5_bursts"]["model"] =
            json!("common_pss_epoch_moving_phase_center");
        assert!(f.save(&moving, &bytes).is_err());
        for same_ticks in [true, false] {
            moving["global"]["leopnt:code5_bursts"]["snapshot_ticks_equivalent"] =
                json!(same_ticks);
            assert!(f.save(&moving, &bytes).is_ok());
        }
        let mut arrival = moving.clone();
        arrival["global"]["core:extensions"][0]["version"] = json!("12.0.0");
        assert!(f.save(&arrival, &bytes).is_err());
        arrival["global"]["leopnt:code5_bursts"]["port_model"] = json!("te10_at_pss_arrival");
        assert!(f.save(&arrival, &bytes).is_err());
        arrival["global"]["leopnt:code5_bursts"]["envelope_model"] =
            json!("constant_receive_time_range_rate");
        assert!(f.save(&arrival, &bytes).is_ok());
        arrival["global"]["core:extensions"][0]["version"] = json!("11.0.0");
        assert!(f.save(&arrival, &bytes).is_err());
        moving["global"]["core:extensions"][0]["version"] = json!("10.0.0");
        assert!(f.save(&moving, &bytes).is_err());
        rotating["global"]["core:extensions"][0]["version"] = json!("9.0.0");
        assert!(f.save(&rotating, &bytes).is_err());
        spectral["global"]["core:extensions"][0]["version"] = json!("8.0.0");
        assert!(f.save(&spectral, &bytes).is_err());
        centered["global"]["core:extensions"][0]["version"] = json!("7.0.0");
        assert!(f.save(&centered, &bytes).is_err());
        wide["global"]["core:extensions"][0]["version"] = json!("6.0.0");
        assert!(f.save(&wide, &bytes).is_err());
        for scale in [None, Some(f64::NAN), Some(-1.)] {
            let fit = PilotSymbolInterval::from_tracking(scale);
            assert!(fit.offset_ppm.is_none());
            assert_eq!(fit.provenance, "unavailable");
            assert!(fit.missing_reason.is_some());
        }
        assert_eq!(
            PilotSymbolInterval::from_tracking(Some(1.)).offset_ppm,
            Some(0.)
        );
        for (pointer, value) in [
            ("/global/leopnt:code5_bursts/diagnostic", json!(false)),
            ("/global/core:extensions/0/version", json!("5.0.0")),
            ("/global/core:extensions/0/optional", json!(true)),
            ("/global/core:num_channels", json!(2)),
            (
                "/global/leopnt:code5_bursts/diagnostic_frequency_hz",
                json!(2.4e9),
            ),
            ("/global/leopnt:code5_bursts/clock_id", json!("hardware")),
            ("/global/leopnt:code5_bursts/delay_sigma_m", json!(-1.)),
        ] {
            let mut bad = m.clone();
            *bad.pointer_mut(pointer).unwrap() = value;
            assert!(f.save(&bad, &bytes).is_err(), "{pointer}");
        }
        m["global"]["leopnt:code5_bursts"]["end_tick_exclusive"] = 5.into();
        assert!(f
            .save(&m, &bytes)
            .unwrap()
            .receive_file(Vec::new())
            .is_err());
    }

    #[test]
    fn pss_spectrum_requires_a_complete_window_in_one_segment() {
        use crate::complex::Complex32;
        use crate::iq::spectrum::{FFT, WINDOW};
        let quiet = vec![Complex32::new(0., 0.); WINDOW];
        let available = PssSpectrum::at(&quiet, 0);
        assert_eq!(available.density_count2_per_hz, Some(vec![0.; FFT]));
        assert_eq!(available.provenance, "measured");
        for start in [1, WINDOW, usize::MAX] {
            let absent = PssSpectrum::at(&quiet, start);
            assert!(absent.density_count2_per_hz.is_none());
            assert_eq!(absent.provenance, "unavailable");
            assert!(absent.missing_reason.is_some());
        }
    }

    #[test]
    fn diagnostic_port_requires_its_provenance_interval_and_waveform_digest() {
        let fixture = Fixture::new();
        let data = [0u8; 16];
        let mut m = meta();
        m["captures"] = json!([{"core:sample_start": 0}]);
        let g = &mut m["global"];
        g["core:num_channels"] = json!(1);
        g["core:sha512"] = json!(crate::bits::format_hex_bytes(&Sha512::digest(data)));
        g["core:extensions"] = json!([{"name":"leopnt","version":"5.0.0","optional":false}]);
        g["leopnt:port_history"] = json!({
            "diagnostic":true,"model":"shared_tape_frozen_epoch","clock_id":"virtual-receiver",
            "utc":"2026-11-29T13:41:42Z","start_tick":-3,"latch_tick":0,"end_tick_exclusive":1,
            "reference_sha256":"a".repeat(64),"donor_sha512":"b".repeat(128),
            "carrier_source":"unavailable","diagnostic_frequency_hz":null,"rf_carrier_hz":null
        });
        let rec = fixture.save(&m, &data).unwrap();
        let mut out = Vec::new();
        rec.receive_file(&mut out).unwrap();
        let rows = events(&out);
        assert!(rows.iter().all(|r| r["diagnostic"] == true));
        assert_eq!(
            rows[1]["simulation_port"],
            m["global"]["leopnt:port_history"]
        );
        assert_eq!(rows[1]["decoded_fleet_numbers"], json!([]));
        assert_eq!(
            rows[1]["ranging"]["epoch_utc"],
            rows[1]["simulation_port"]["utc"]
        );
        assert!(rows[1]["actual_simultaneously_received_count"].is_null());
        for path in [
            "/global/leopnt:port_history/diagnostic",
            "/global/leopnt:port_history/latch_tick",
            "/global/leopnt:port_history/reference_sha256",
            "/global/leopnt:port_history/donor_sha512",
            "/global/leopnt:port_history",
            "/global/core:sha512",
        ] {
            let mut bad = m.clone();
            *bad.pointer_mut(path).unwrap() = Value::Null;
            assert!(fixture.save(&bad, &data).is_err(), "{path}");
        }
        for (path, value) in [
            ("/global/core:extensions", json!([])),
            ("/global/core:extensions/0/optional", json!(true)),
            ("/global/core:num_channels", json!(2)),
            (
                "/global/leopnt:port_history/diagnostic_frequency_hz",
                json!(12e9),
            ),
        ] {
            let mut bad = m.clone();
            *bad.pointer_mut(path).unwrap() = value;
            assert!(fixture.save(&bad, &data).is_err(), "{path}");
        }
        let mut wrong = m.clone();
        wrong["global"]["leopnt:port_history"]["end_tick_exclusive"] = json!(2);
        assert!(fixture
            .save(&wrong, &data)
            .unwrap()
            .receive_file(Vec::new())
            .is_err());
        assert!(fixture
            .save(&m, &[1; 16])
            .unwrap()
            .receive_file(Vec::new())
            .is_err());
    }
    #[test]
    fn counts_only_encoded_gaps_and_keeps_retunes_separate() {
        let mut m = meta();
        m["global"]["core:offset"] = 100.into();
        m["captures"] = json!([{"core:sample_start":100,"core:global_index":110,"core:frequency":DOWNLINK_BAND_HZ[0]},
            {"core:sample_start":103,"core:global_index":115},{"core:sample_start":106}]);
        let fixture = Fixture::new();
        let data: Vec<u8> = (0..32).collect();
        let r = fixture.save(&m, &data).unwrap();
        let mut out = Vec::new();
        r.receive(&data[..], &mut out).unwrap();
        let rows = events(&out);
        assert_eq!(rows.len(), 4);
        assert_eq!(
            rows[0]["metadata_center_frequency_hz"],
            DOWNLINK_BAND_HZ[0] as f64
        );
        assert_eq!(rows[1]["sample_start"], 103);
        assert_eq!(rows[1]["missing_samples_before_segment"], 2);
        assert!(rows[1]["metadata_center_frequency_hz"].is_null());
        assert!(rows[2]["missing_samples_before_segment"].is_null());
        assert!(rows[0]["metadata_at_segment_start_utc"].is_null());
        assert!(rows[0]["rf_carrier_hz"].is_null());
        assert_eq!(rows[3]["sample_count"], 8);
        assert_eq!(rows[3]["distinct_decoded_fleet_count"], 0);
        assert!(rows[3]["actual_simultaneously_received_count"].is_null());
        assert!(rows[3]["receiver_clock_uncertainty_ns"].is_null());
        assert_eq!(rows[3]["reference_hash_status"], "no_reference_digest");
        let flight = r.acquisition_evidence(None).unwrap();
        for (segment, row) in flight["segments"].as_array().unwrap().iter().zip(&rows) {
            for key in [
                "metadata_at_segment_start_global_index",
                "metadata_center_frequency_hz",
                "rf_carrier_hz",
                "missing_samples_before_segment",
            ] {
                assert_eq!(segment.get(key).unwrap(), row.get(key).unwrap());
            }
        }
        assert_eq!(
            flight["dataset"]["sample_index_intervals"],
            json!([
                {"first_sample_start":100,"next_sample_start":103,"missing_samples":2}
            ])
        );
        let mut wire = Vec::new();
        r.replay(&mut wire, false).unwrap();
        assert_eq!(wire, data);
    }

    #[test]
    fn sparse_original_indices_bound_loss_without_assigning_it_to_a_retune() {
        let f = Fixture::new();
        let mut m = meta();
        m["global"]["core:offset"] = 100.into();
        m["captures"] = json!([{"core:sample_start":100}, {"core:sample_start":101,"core:global_index":1},
            {"core:sample_start":103}, {"core:sample_start":105,"core:global_index":8},
            {"core:sample_start":107,"core:global_index":10}]);
        let bytes = [0; 36];
        let r = f.save(&m, &bytes).unwrap();
        let flight = r.acquisition_evidence(None).unwrap();
        let intervals = &flight["dataset"]["sample_index_intervals"];
        assert_eq!(
            intervals,
            &json!([
                {"first_sample_start":101,"next_sample_start":105,"missing_samples":3},
                {"first_sample_start":105,"next_sample_start":107,"missing_samples":0}
            ])
        );
        let segments = flight["segments"].as_array().unwrap();
        assert!(segments[..4]
            .iter()
            .all(|s| s["missing_samples_before_segment"].is_null()));
        assert!(segments[2]["metadata_at_segment_start_global_index"].is_null());
        assert_eq!(segments[4]["missing_samples_before_segment"], 0);
        // Removing the middle index joins the evidence intervals; the last boundary loses its evidence.
        m["captures"][3]
            .as_object_mut()
            .unwrap()
            .remove("core:global_index");
        let flight = f
            .save(&m, &bytes)
            .unwrap()
            .acquisition_evidence(None)
            .unwrap();
        assert_eq!(
            flight["dataset"]["sample_index_intervals"],
            json!([
                {"first_sample_start":101,"next_sample_start":107,"missing_samples":3}
            ])
        );
        assert!(flight["segments"][4]["missing_samples_before_segment"].is_null());
        m["captures"][1]
            .as_object_mut()
            .unwrap()
            .remove("core:global_index");
        let flight = f
            .save(&m, &bytes)
            .unwrap()
            .acquisition_evidence(None)
            .unwrap();
        assert_eq!(flight["dataset"]["sample_index_intervals"], json!([]));
    }

    #[test]
    fn paced_replay_preserves_known_gaps_at_their_boundaries_without_padding() {
        let fixture = Fixture::new();
        let mut m = meta();
        let rate = u64::from(SAMPLE_RATE_HZ);
        m["global"]["core:offset"] = 4.into();
        m["captures"] = json!([{"core:sample_start":4,"core:global_index":0},
            {"core:sample_start":7,"core:global_index":rate+5},
            {"core:sample_start":9,"core:global_index":rate+8},
            {"core:sample_start":10},
            {"core:sample_start":11,"core:global_index":rate+12}]);
        let data: Vec<u8> = (0..36).collect();
        let r = fixture.save(&m, &data).unwrap();
        let (input, expected) = r.checked_file().unwrap();
        let mut deadlines = Vec::new();
        let mut wire = Vec::new();
        r.replay_file(input, expected, &mut wire, Some(|at| deadlines.push(at)))
            .unwrap();
        assert_eq!(wire, data);
        // The last loss spans two possible boundaries. Its placement is unknown.
        assert_eq!(
            deadlines,
            [
                Duration::from_nanos(12),
                Duration::new(1, 28),
                Duration::new(1, 48)
            ]
        );
    }

    #[test]
    fn four_lane_transport_uses_sample_groups_for_segments_hashes_and_playback_time() {
        let fixture = Fixture::new();
        let mut metadata = meta();
        metadata["global"]["core:num_channels"] = 4.into();
        metadata["global"]["core:offset"] = 100.into();
        metadata["captures"] = json!([
            {"core:sample_start":100,"core:global_index":7},
            {"core:sample_start":103,"core:global_index":12}]);
        let data: Vec<u8> = (0..80).collect();
        let r = fixture.save(&metadata, &data).unwrap();
        let mut out = Vec::new();
        r.receive(&data[..], &mut out).unwrap();
        let rows = events(&out);
        assert_eq!(rows[0]["sample_count"], 3);
        assert_eq!(rows[1]["sample_start"], 103);
        assert_eq!(rows[1]["sample_count"], 2);
        assert_eq!(rows[1]["missing_samples_before_segment"], 2);
        assert_eq!(
            rows[0]["window_sha256"],
            crate::bits::sha256_hex(&data[..48]).unwrap()
        );
        assert_eq!(
            rows[1]["window_sha256"],
            crate::bits::sha256_hex(&data[48..]).unwrap()
        );
        assert_eq!(rows[2]["sample_count"], 5);
        assert_eq!(rows[2]["channel_count"], 4);
        assert_eq!(rows[2]["channel_count_source"], "metadata");
        assert!(rows[2]["actual_simultaneously_received_count"].is_null());

        let (input, expected) = r.checked_file().unwrap();
        let mut deadlines = Vec::new();
        let mut wire = Vec::new();
        r.replay_file(input, expected, &mut wire, Some(|at| deadlines.push(at)))
            .unwrap();
        assert_eq!(
            deadlines,
            [Duration::from_nanos(12), Duration::from_nanos(28)]
        );
        assert_eq!(wire, data);
        // Three intact I/Q pairs in the final four-lane tick are still incomplete.
        assert!(r.validate_dataset("test.sigmf-data", 76).is_err());
        out.clear();
        assert!(r.receive(&data[..76], &mut out).is_err());
        assert!(events(&out).iter().all(|e| e["event"] != "dataset_end"));
    }

    #[test]
    fn refuses_wrong_layout_unbound_segments_and_corrupt_payload() {
        let f = Fixture::new();
        let bytes = [0u8; 12];
        for (k, value) in [
            ("core:sample_rate", json!(1)),
            ("core:num_channels", json!(0)),
            ("core:num_channels", Value::Null),
            ("core:datatype", json!("cf32_le")),
            ("core:dataset", json!("../wrong")),
            ("core:trailing_bytes", json!(4)),
            (
                "core:extensions",
                json!([{"name":"unknown","optional":false}]),
            ),
        ] {
            let mut m = meta();
            m["global"][k] = value;
            assert!(f.save(&m, &bytes).is_err());
        }
        let mut m = meta();
        m["global"]
            .as_object_mut()
            .unwrap()
            .remove("core:sample_rate");
        assert!(f.save(&m, &bytes).is_err());
        for captures in [
            json!([{"core:sample_start":0,"core:header_bytes":1}]),
            json!([{"core:sample_start":0},{"core:sample_start":0}]),
            json!([{"core:sample_start":1,"core:global_index":5},{"core:sample_start":2,"core:global_index":4}]),
            json!([{"core:sample_start":0,"core:global_index":8},{"core:sample_start":1},{"core:sample_start":2,"core:global_index":9}]),
            json!([{"core:sample_start":1,"core:global_index":0}]),
            json!([{"core:sample_start":0,"core:frequency":1}]),
        ] {
            let mut m = meta();
            m["captures"] = captures;
            assert!(f.save(&m, &bytes).is_err());
        }
        let mut m = meta();
        m["global"]["core:sha512"] = crate::bits::format_hex_bytes(&Sha512::digest(&bytes)).into();
        let r = f.save(&m, &bytes).unwrap();
        let mut out = Vec::new();
        r.receive(&bytes[..], &mut out).unwrap();
        assert_eq!(
            events(&out).last().unwrap()["reference_hash_status"],
            "verified"
        );
        out.clear();
        assert!(r.receive(&bytes[..8], &mut out).is_err());
        assert!(events(&out).iter().all(|r| r["event"] != "dataset_end"));
        out.clear();
        fs::write(f.0.join("test.sigmf-data"), &bytes[..8]).unwrap();
        assert!(r.replay(&mut out, false).is_err());
        assert!(out.is_empty());
        let mut m = meta();
        m["captures"] = json!([{"core:sample_start":4}]);
        let r = f.save(&m, &bytes).unwrap();
        assert!(r.receive(&bytes[..], Vec::new()).is_err());
        assert!(r.receive(&bytes[..9], Vec::new()).is_err());
    }

    #[test]
    fn flight_join_uses_only_the_explicit_receiver_epoch() {
        let fixture = Fixture::new();
        let mut metadata = meta();
        // Explicit UTC strings are join-key fixtures. Neither record supplies a navigation observation.
        metadata["captures"] = json!([{"core:sample_start":0,"core:datetime":"2025-01-22T02:09:21.000Z"},
            {"core:sample_start":2},{"core:sample_start":4,"core:datetime":"2025-01-22T02:09:21.000000001Z"}]);
        let recording = fixture.save(&metadata, &[0; 24]).unwrap();
        let flight = serde_json::from_value(
            json!({"schema":"leopnt-flight/v1","source":"join test","source_kind":"telemetry",
            "frame":"ITRF2000","samples":[{"utc":"2025-01-22T02:09:21Z"}]}),
        )
        .unwrap();
        let evidence = recording.flight_evidence(&flight).unwrap();
        let segments = evidence["segments"].as_array().unwrap();
        assert_eq!(segments.len(), 3);
        assert!(segments
            .iter()
            .all(|s| s["verified_code5_records"] == json!([])));
        assert_eq!(segments[0]["time_join_status"], "declared_utc_match");
        assert_eq!(
            segments[0]["matching_flight_sample_utc"],
            "2025-01-22T02:09:21Z"
        );
        assert_eq!(segments[1]["time_join_status"], "no_receiver_timestamp");
        assert_eq!(segments[2]["time_join_status"], "no_exact_flight_epoch");
        assert!(segments[1..]
            .iter()
            .all(|s| s["matching_flight_sample_utc"].is_null()));
        assert_eq!(evidence["dataset"]["sample_count"], 6);
        assert!(evidence["dataset"]["actual_simultaneously_received_count"].is_null());
        let absent = recording.acquisition_evidence(None).unwrap();
        assert_eq!(absent["dataset"], evidence["dataset"]);
        assert_eq!(
            absent["segments"][0]["time_join_status"],
            "no_flight_telemetry"
        );
        assert_eq!(
            absent["segments"][1]["time_join_status"],
            "no_receiver_timestamp"
        );
        assert!(absent["segments"]
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s.get("matching_flight_sample_utc").unwrap().is_null()));
    }

    #[test]
    fn windows_hash_only_owned_bytes_despite_short_reads_and_overlap() {
        struct Fragments(io::Cursor<Vec<u8>>);
        impl Read for Fragments {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                let n = buf.len().min(3);
                self.0.read(&mut buf[..n])
            }
        }
        let data: Vec<u8> = (0..240).collect();
        let mut wire = Fragments(io::Cursor::new(data.clone()));
        let mut owned_bytes = Vec::new();
        consume_windows(
            &mut wire,
            Windows::Continuous(25),
            4,
            |ctx, left, len, start| {
                assert_eq!(start as usize, owned_bytes.len() / 4);
                owned_bytes.extend_from_slice(&ctx[left * 4..(left + len) * 4]);
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(owned_bytes, data);
    }

    #[test]
    #[ignore = "decodes the reference IQ across a real frame split"]
    fn published_records_survive_a_window_boundary_inside_a_frame() {
        let r = Recording::open(Path::new("data/Starlink_Downlink_IQ_250MSps.sigmf-meta")).unwrap();
        let reference: Value =
            serde_json::from_str(include_str!("../../docs/250msps_code5_summary.json")).unwrap();
        let full: Value =
            serde_json::from_str(include_str!("../../docs/250msps_code5_full.json")).unwrap();
        // Select an internal processing boundary a few OFDM symbols into a real frame.
        let epoch = full["frames"][5]["pss_epoch_ms"].as_f64().unwrap();
        let window = ((epoch * 250_000.) as usize + 8192) / resample::DOWN * resample::DOWN;
        let mut wire = Vec::new();
        r.receive_windows(
            File::open(&r.dataset).unwrap(),
            &mut wire,
            Windows::Continuous(window),
        )
        .unwrap();
        let rows = events(&wire);
        assert!(rows.len() >= 3);
        assert!(rows
            .iter()
            .all(|r| r.get("h1_code5_parity_rejections").is_none()));
        let counters: Vec<_> = rows
            .iter()
            .filter_map(|r| r["verified_code5_records"].as_array())
            .flatten()
            .map(|r| r["counter"].as_u64().unwrap())
            .collect();
        assert_eq!(json!(counters), reference["counter_analysis"]["sequence"]);
        let frames = full["frames"].as_array().unwrap();
        let mut frames = frames.iter().filter(|f| !f["record"].is_null());
        for window in &rows[..rows.len() - 1] {
            for record in window["verified_code5_records"].as_array().unwrap() {
                let frame = frames.next().unwrap();
                assert_eq!(record["window_sample_start"], window["sample_start"]);
                assert_eq!(
                    record["satellite_position_ecef_m"],
                    frame["record"]["position"]
                );
                assert_eq!(
                    record["ground_vector_ecef_m"],
                    frame["record"]["ground_vector"]
                );
                assert_eq!(record["message_utc"], frame["naif_time"]["utc"]);
            }
        }
        assert!(frames.next().is_none());
        assert_eq!(rows.last().unwrap()["reference_hash_status"], "verified");
    }
}
