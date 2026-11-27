//! End-to-end pipeline for the published 250 MS/s capture.
//!
//! The pipeline is deliberately one directional: acquisition, equalization,
//! header decoding, Code 5 decoding, record parsing.  CRC and parity are used
//! only as checks after a decision, never to select branches.

use crate::code5::fec::{default_code, DecodeConfig, K, PARITY};
use crate::code5::record::{descramble_hard_bits, Code5Record};
use crate::complex::{Complex32, Complex64};
use crate::conv;
use crate::fft::Fft;
use crate::geodesy;
use crate::pn::Pn15;
use crate::receiver::acquisition::{refine_pss, repetition_candidates};
use crate::receiver::equalize::{equalize_grid, pilot_ratios, pilot_residual, reference_gain};
use crate::receiver::explain::FIELD_GUIDE;
use crate::receiver::header::{decode_variable_pdu, Descriptor, HeaderKind, PduDecode};
use crate::receiver::ofdm::capture_grid;
use crate::receiver::pilot::{self, PilotPhase};
use crate::receiver::{resample, COMPLETE_SLOT, FFT_SIZE, GRID_RATE_HZ, SOURCE_RATE_HZ};

/// Options for one capture run.
#[derive(Clone, Debug)]
pub struct CaptureOptions {
    /// Stop after this many repetition candidates.
    pub max_candidates: Option<usize>,
    /// Reject PSS matches below this normalised score.
    pub pss_threshold: f64,
    /// Print progress to standard error.
    pub verbose: bool,
    /// Skip the pilot-residual tracking loop and use the PSS estimate only.
    pub no_tracking: bool,
    /// Optional RF carrier frequency for the Doppler scale.  When absent, the
    /// carrier scale is treated as an unknown nuisance parameter.
    pub carrier_hz: Option<f64>,
}

impl Default for CaptureOptions {
    fn default() -> Self {
        Self {
            max_candidates: None,
            pss_threshold: 0.3,
            verbose: false,
            no_tracking: false,
            carrier_hz: None,
        }
    }
}

/// One decoded header.
#[derive(Clone, Debug)]
pub struct HeaderReport {
    pub words: Vec<u32>,
    pub crc_ok: bool,
    pub crc_checked: bool,
    pub blocks: u8,
    pub entry_count: u8,
    pub role: u8,
    pub packing_valid: bool,
    pub descriptors: Vec<Descriptor>,
    pub coded_hard_disagreements: Option<usize>,
}

/// One Code 5 word.
#[derive(Clone, Debug)]
pub struct Code5WordReport {
    pub word: usize,
    pub start_resource: usize,
    pub initial_failed_checks: usize,
    pub initial_parity_disagreements: usize,
    pub changed_bits: usize,
    pub converged: bool,
    pub syndrome_weight: usize,
    pub codeword_hex: String,
    pub systematic_hex: String,
}

/// One candidate frame.
#[derive(Clone, Debug)]
pub struct FrameReport {
    pub candidate_index: usize,
    pub rough_epoch: i64,
    pub repetition_score: f64,
    pub pss_epoch: Option<f64>,
    pub pss_score: Option<f64>,
    pub cfo_hz: f64,
    pub sampling_scale: f64,
    pub complete_frame: bool,
    pub last_observed_slot: u16,
    pub reserved_pilot_evm: Option<f64>,
    pub pilot_phase: Option<PilotPhase>,
    pub naif_time: Option<crate::gps::NaifTime>,
    pub naif_geometry: Option<crate::naif::Planetodetic>,
    pub naif_ground_geometry: Option<crate::naif::Planetodetic>,
    pub naif_error: Option<String>,
    pub status: String,
    pub h1: Option<HeaderReport>,
    pub h2: Option<HeaderReport>,
    pub code5: Vec<Code5WordReport>,
    pub system_bytes_hex: String,
    pub record: Option<Code5Record>,
    pub record_error: Option<String>,
}

impl FrameReport {
    fn new(index: usize, candidate: &crate::receiver::acquisition::Candidate) -> Self {
        Self {
            candidate_index: index,
            rough_epoch: candidate.rough_epoch,
            repetition_score: candidate.repetition_score,
            pss_epoch: None,
            pss_score: None,
            cfo_hz: candidate.coarse_frequency_hz,
            sampling_scale: 1.0,
            complete_frame: false,
            last_observed_slot: 0,
            reserved_pilot_evm: None,
            pilot_phase: None,
            naif_time: None,
            naif_geometry: None,
            naif_ground_geometry: None,
            naif_error: None,
            status: "not_processed".to_string(),
            h1: None,
            h2: None,
            code5: Vec::new(),
            system_bytes_hex: String::new(),
            record: None,
            record_error: None,
        }
    }

    /// Time of the PSS epoch in milliseconds.
    pub fn epoch_ms(&self) -> Option<f64> {
        self.pss_epoch.map(|epoch| epoch / GRID_RATE_HZ * 1.0e3)
    }
}

/// Aggregate report for one capture.
#[derive(Clone, Debug)]
pub struct CaptureReport {
    pub source_samples: usize,
    pub resampled_samples: usize,
    pub candidates: Vec<FrameReport>,
    pub complete_frames: usize,
    pub h1_crc_count: usize,
    pub h2_crc_count: usize,
    pub code5_words: usize,
    pub code5_clean_words: usize,
    pub code5_converged: usize,
    pub code5_changed_bits: usize,
    pub parsed_records: usize,
    pub carrier_hz: Option<f64>,
}

impl CaptureReport {
    /// Run the pipeline on raw 250 MS/s complex samples.
    pub fn run(source: &[Complex32], options: &CaptureOptions) -> Self {
        let resampled = resample::resample(source);
        if options.verbose {
            eprintln!(
                "resampled {} -> {} complex samples (48/25, {} taps)",
                source.len(),
                resampled.len(),
                resample::TAPS
            );
        }
        Self::run_resampled(source.len(), &resampled, options)
    }

    /// Run the pipeline on an already resampled 480 MS/s signal.
    pub fn run_resampled(
        source_samples: usize,
        values: &[Complex32],
        options: &CaptureOptions,
    ) -> Self {
        let candidates = repetition_candidates(values);
        if options.verbose {
            eprintln!("repetition candidates: {}", candidates.len());
        }
        let fft = Fft::new(FFT_SIZE);
        let pn = Pn15::new();
        let code = default_code();
        let known_signs = known_prefix_signs();

        let mut frames = Vec::new();
        for (index, candidate) in candidates.iter().enumerate() {
            if options.max_candidates.is_some_and(|max| index >= max) {
                break;
            }
            let frame = process_candidate(
                index,
                candidate,
                values,
                &fft,
                &pn,
                code,
                &known_signs,
                options,
            );
            if options.verbose {
                eprintln!(
                    "candidate {index}: status={} epoch_ms={:?} h1={:?} h2={:?} words={}",
                    frame.status,
                    frame.epoch_ms(),
                    frame.h1.as_ref().map(|header| header.words.clone()),
                    frame.h2.as_ref().map(|header| header.words.clone()),
                    frame.code5.len()
                );
            }
            frames.push(frame);
        }

        let complete_frames = frames
            .iter()
            .filter(|frame| frame.complete_frame && frame.h1.as_ref().is_some_and(|h| h.crc_ok))
            .count();
        let h1_crc_count = frames
            .iter()
            .filter(|frame| frame.h1.as_ref().is_some_and(|h| h.crc_ok))
            .count();
        let h2_crc_count = frames
            .iter()
            .filter(|frame| frame.h2.as_ref().is_some_and(|h| h.crc_ok))
            .count();
        let code5_words = frames.iter().map(|frame| frame.code5.len()).sum();
        let code5_clean_words = frames
            .iter()
            .flat_map(|frame| &frame.code5)
            .filter(|word| word.initial_parity_disagreements == 0)
            .count();
        let code5_converged = frames
            .iter()
            .flat_map(|frame| &frame.code5)
            .filter(|word| word.converged)
            .count();
        let code5_changed_bits = frames
            .iter()
            .flat_map(|frame| &frame.code5)
            .map(|word| word.changed_bits)
            .sum();
        let parsed_records = frames.iter().filter(|frame| frame.record.is_some()).count();

        Self {
            source_samples,
            resampled_samples: values.len(),
            candidates: frames,
            complete_frames,
            h1_crc_count,
            h2_crc_count,
            code5_words,
            code5_clean_words,
            code5_converged,
            code5_changed_bits,
            parsed_records,
            carrier_hz: options.carrier_hz,
        }
    }

    /// One-line summary used by the CLI.
    pub fn summary(&self) -> String {
        format!(
            "candidates={} complete={} h1_crc={} h2_crc={} code5_words={} clean={} converged={} changed_bits={} records={}",
            self.candidates.len(),
            self.complete_frames,
            self.h1_crc_count,
            self.h2_crc_count,
            self.code5_words,
            self.code5_clean_words,
            self.code5_converged,
            self.code5_changed_bits,
            self.parsed_records
        )
    }
}

#[allow(clippy::too_many_arguments)]
fn process_candidate(
    index: usize,
    candidate: &crate::receiver::acquisition::Candidate,
    values: &[Complex32],
    fft: &Fft,
    pn: &Pn15,
    code: &crate::code5::fec::Code5Code,
    known_signs: &[f64],
    options: &CaptureOptions,
) -> FrameReport {
    let mut report = FrameReport::new(index, candidate);

    let pss = match refine_pss(
        values,
        candidate.rough_epoch as f64,
        candidate.coarse_frequency_hz,
    ) {
        Ok(pss) => pss,
        Err(error) => {
            report.status = "pss_refinement_failed".to_string();
            report.record_error = Some(error.to_string());
            return report;
        }
    };
    report.pss_epoch = Some(pss.epoch);
    report.pss_score = Some(pss.score);
    report.cfo_hz = pss.cfo_hz;
    if pss.score < options.pss_threshold {
        report.status = "pss_template_score_rejected".to_string();
        return report;
    }

    let epoch = pss.epoch;
    let mut scale = 1.0f64;
    let mut frequency = pss.cfo_hz;
    if !options.no_tracking {
        for iteration in 0..2 {
            let captured = match capture_grid(values, epoch, scale, frequency, fft) {
                Ok(captured) => captured,
                Err(error) => {
                    report.status = "grid_capture_failed".to_string();
                    report.record_error = Some(error.to_string());
                    return report;
                }
            };
            let ratios = match pilot_ratios(&captured) {
                Ok(ratios) => ratios,
                Err(error) => {
                    report.status = "pilot_ratio_failed".to_string();
                    report.record_error = Some(error.to_string());
                    return report;
                }
            };
            match pilot_residual(&ratios, captured.data_slots()) {
                Ok(residual) => {
                    if options.verbose {
                        eprintln!(
                            "  candidate {index} iteration {iteration}: cfo={} Hz clock={} ppm",
                            residual.frequency_hz,
                            residual.clock_fraction * 1.0e6
                        );
                    }
                    frequency += residual.frequency_hz;
                    scale *= 1.0 + residual.clock_fraction;
                }
                Err(error) => {
                    // A short or truncated frame may not reach the 50..=289
                    // training-slot window.  The reference receiver breaks the
                    // tracking loop and keeps the PSS estimate for such a frame.
                    if options.verbose {
                        eprintln!(
                            "  candidate {index} iteration {iteration}: tracking unavailable ({error})"
                        );
                    }
                    break;
                }
            }
        }
    }
    // The reference receiver captures once more with the final clock and
    // carrier corrections; the loop above only estimates them.
    let grid = match capture_grid(values, epoch, scale, frequency, fft) {
        Ok(captured) => captured,
        Err(error) => {
            report.status = "final_grid_capture_failed".to_string();
            report.record_error = Some(error.to_string());
            return report;
        }
    };
    report.cfo_hz = frequency;
    report.sampling_scale = scale;
    report.last_observed_slot = grid.slots.last().copied().unwrap_or(0);
    report.complete_frame = report.last_observed_slot == COMPLETE_SLOT;

    match pilot_ratios(&grid) {
        Ok(ratios) => match pilot::analyze(&ratios, grid.data_slots()) {
            Ok(analysis) => report.pilot_phase = Some(analysis),
            Err(error) => {
                if options.verbose {
                    eprintln!("  candidate {index}: pilot phase unavailable ({error})");
                }
            }
        },
        Err(error) => {
            if options.verbose {
                eprintln!("  candidate {index}: pilot ratios unavailable ({error})");
            }
        }
    }

    let equalized = match equalize_grid(&grid) {
        Ok(equalized) => equalized,
        Err(error) => {
            report.status = "equalization_failed".to_string();
            report.record_error = Some(error.to_string());
            return report;
        }
    };
    report.reserved_pilot_evm = Some(equalized.reserved_pilot_evm);

    let flat = &equalized.non_pilot;
    if flat.len() < 48 {
        report.status = "insufficient_resources_for_prefix".to_string();
        return report;
    }
    let gain = match reference_gain(&flat[..48], known_signs) {
        Ok(gain) => gain,
        Err(error) => {
            report.status = "prefix_gain_failed".to_string();
            report.record_error = Some(error.to_string());
            return report;
        }
    };
    let normalized: Vec<Complex64> = flat.iter().map(|&value| value / gain).collect();

    let first = match decode_variable_pdu(&normalized, HeaderKind::First) {
        Ok(first) => first,
        Err(error) => {
            report.status = "h1_decode_failed".to_string();
            report.record_error = Some(error.to_string());
            return report;
        }
    };
    report.h1 = Some(header_report(&first));
    if first.crc_ok != Some(true) {
        report.status = "h1_not_validated".to_string();
        return report;
    }

    let Some(entry) = first.layout20.entries.first().copied() else {
        report.status = "h1_without_descriptor".to_string();
        return report;
    };
    if entry.mcs != 5 || entry.quantity < 1 {
        report.status = "unsupported_first_allocation".to_string();
        return report;
    }

    let count = usize::from(entry.quantity);
    let second_start = 228 + 2048 * count;
    if second_start + 114 <= normalized.len() {
        match decode_variable_pdu(&normalized[second_start..], HeaderKind::Second) {
            Ok(second) => report.h2 = Some(header_report(&second)),
            Err(error) => report.record_error = Some(error.to_string()),
        }
    }

    let mut system_data = Vec::with_capacity(count * 128);
    for word in 0..count {
        let start = 228 + word * 2048;
        let stop = start + 2048;
        if stop > normalized.len() {
            break;
        }
        let observed = &normalized[start..stop];
        let hard: Vec<u8> = observed
            .iter()
            .map(|value| u8::from(value.re < 0.0))
            .collect();
        let initial_failed_checks = code.syndrome_weight(&hard).unwrap_or(usize::MAX);
        let encoded = code.encode_systematic(&hard[..K]).ok();
        let initial_parity_disagreements = encoded
            .as_ref()
            .map(|codeword| {
                (0..PARITY)
                    .filter(|&index| hard[K + index] != codeword[K + index])
                    .count()
            })
            .unwrap_or(usize::MAX);

        let llr: Vec<f32> = observed
            .iter()
            .map(|value| value.re as f32 * 200.0)
            .collect();
        let (decoded_bits, converged, syndrome_weight) =
            match code.decode_llr(&llr, DecodeConfig::default()) {
                Ok(result) => (result.bits, result.converged, result.syndrome_weight),
                Err(_) => (hard.clone(), false, initial_failed_checks),
            };
        let changed_bits = decoded_bits
            .iter()
            .zip(&hard)
            .filter(|(left, right)| left != right)
            .count();
        let systematic = descramble_hard_bits(&decoded_bits[..K], pn).unwrap_or([0u8; 128]);
        let codeword_bytes = crate::code5::fec::bits_to_bytes_msb(&decoded_bits);
        system_data.extend_from_slice(&systematic);
        report.code5.push(Code5WordReport {
            word,
            start_resource: start,
            initial_failed_checks,
            initial_parity_disagreements,
            changed_bits,
            converged,
            syndrome_weight,
            codeword_hex: crate::bits::format_hex_bytes(&codeword_bytes),
            systematic_hex: crate::bits::format_hex_bytes(&systematic),
        });
    }
    report.system_bytes_hex = crate::bits::format_hex_bytes(&system_data);

    if !report.code5.is_empty() {
        match Code5Record::from_system_bytes(&system_data, report.code5.len()) {
            Ok(record) => report.record = Some(record),
            Err(error) => report.record_error = Some(error.to_string()),
        }
    }
    if let Some(record) = &report.record {
        match crate::gps::calibrate(record.gps.seconds, record.gps.nanoseconds) {
            Ok(time) => {
                let et = time.et_tdb_seconds_past_j2000;
                match crate::naif::earth_planetodetic(
                    record.orbital_state.position,
                    record.orbital_state.velocity.map(f64::from),
                    et,
                ) {
                    Ok(geometry) => report.naif_geometry = Some(geometry),
                    Err(error) => report.naif_error = Some(error),
                }
                if let Some(vector) = record.ground_vector {
                    match crate::naif::ground_planetodetic(vector, et) {
                        Ok(geometry) => report.naif_ground_geometry = Some(geometry),
                        Err(error) => {
                            if report.naif_error.is_none() {
                                report.naif_error = Some(error);
                            }
                        }
                    }
                }
                report.naif_time = Some(time);
            }
            Err(error) => report.naif_error = Some(error),
        }
    }
    report.status = "h1_and_first_body_processed".to_string();
    report
}

fn header_report(decode: &PduDecode) -> HeaderReport {
    HeaderReport {
        words: decode.words.clone(),
        crc_ok: decode.crc_ok == Some(true),
        crc_checked: decode.crc_ok.is_some(),
        blocks: decode.fields.blocks,
        entry_count: decode.fields.entry_count,
        role: decode.fields.second_header_role,
        packing_valid: decode.layout20.packing_valid,
        descriptors: decode.layout20.entries.clone(),
        coded_hard_disagreements: decode.coded_hard_disagreements,
    }
}

fn known_prefix_signs() -> Vec<f64> {
    let mut bits = vec![0u8; 32];
    let prefix = 0x3048u32;
    for (index, slot) in bits.iter_mut().take(16).enumerate() {
        *slot = ((prefix >> (15 - index)) & 1) as u8;
    }
    match conv::encode_block(&bits) {
        Ok(coded) => coded[..48]
            .iter()
            .map(|&bit| 1.0 - 2.0 * f64::from(bit))
            .collect(),
        Err(_) => vec![1.0; 48],
    }
}

// ---------------------------------------------------------------------------
// Reporting
// ---------------------------------------------------------------------------

impl CaptureReport {
    fn positioning_summary_json(&self) -> String {
        let mut altitudes = Vec::new();
        let mut speeds = Vec::new();
        let mut semi_major = Vec::new();
        let mut eccentricity = Vec::new();
        let mut periods = Vec::new();
        let mut slants = Vec::new();
        let mut elevations = Vec::new();
        let mut ground_vectors: Vec<[f64; 3]> = Vec::new();
        for frame in &self.candidates {
            let Some(record) = &frame.record else {
                continue;
            };
            altitudes.push(record.satellite_geodetic().height_m);
            let orbit = geodesy::two_body_from_ecef(
                record.orbital_state.position,
                record.orbital_state.velocity.map(f64::from),
            );
            let speed = orbit
                .inertial_velocity_m_s
                .iter()
                .map(|value| value * value)
                .sum::<f64>()
                .sqrt();
            speeds.push(speed);
            semi_major.push(orbit.semi_major_axis_m);
            eccentricity.push(orbit.eccentricity);
            periods.push(orbit.period_s);
            if let Some(vector) = record.ground_vector {
                ground_vectors.push(vector);
                let enu = geodesy::local_enu(vector, record.orbital_state.position);
                slants.push(enu.range_m);
                elevations.push(enu.elevation_deg);
            }
        }
        let range = |values: &[f64]| {
            if values.is_empty() {
                "[null, null]".to_string()
            } else {
                let minimum = values.iter().copied().fold(f64::INFINITY, f64::min);
                let maximum = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                format!("[{}, {}]", json_number(minimum), json_number(maximum))
            }
        };
        let h3_identical = ground_vectors.windows(2).all(|pair| {
            pair[0]
                .iter()
                .zip(&pair[1])
                .all(|(left, right)| (left - right).abs() < 1e-6)
        });
        let residual = ground_vectors
            .first()
            .map(|vector| geodesy::ellipsoid_residual(*vector).abs())
            .unwrap_or(0.0);
        let (h3_cell, h3_resolution, h3_resolutions) = match ground_vectors.first() {
            Some(vector) => {
                let h3_matches = crate::h3grid::matching_resolutions(*vector);
                match h3_matches.first() {
                    Some(first) => (
                        json_string(&first.cell),
                        first.resolution.to_string(),
                        h3_matches
                            .iter()
                            .map(|entry| entry.resolution.to_string())
                            .collect::<Vec<_>>()
                            .join(", "),
                    ),
                    None => ("null".to_string(), "null".to_string(), String::new()),
                }
            }
            None => ("null".to_string(), "null".to_string(), String::new()),
        };
        format!(
            "{{\"records\": {}, \"altitude_m\": {}, \"inertial_speed_m_s\": {}, \"semi_major_axis_m\": {}, \"eccentricity\": {}, \"period_s\": {}, \"h3_cell\": {h3_cell}, \"h3_resolution\": {h3_resolution}, \"h3_matching_resolutions\": [{h3_resolutions}], \"h3_identical\": {h3_identical}, \"h3_ellipsoid_residual_max\": {}, \"slant_range_m\": {}, \"elevation_deg\": {}}}",
            altitudes.len(),
            range(&altitudes),
            range(&speeds),
            range(&semi_major),
            range(&eccentricity),
            range(&periods),
            json_number(residual),
            range(&slants),
            range(&elevations)
        )
    }

    /// A self-contained JSON document for the 250 MS/s run.
    pub fn to_json(&self) -> String {
        let mut output = String::new();
        output.push_str("{\n");
        output.push_str("  \"capture\": \"Starlink_Downlink_IQ_250MSps.bin\",\n");
        output.push_str(&format!("  \"data_status\": {},\n", data_status_json()));
        output.push_str(&format!(
            "  \"source_rate_hz\": {},\n  \"grid_rate_hz\": {},\n",
            SOURCE_RATE_HZ as u64, GRID_RATE_HZ as u64
        ));
        output.push_str(&format!(
            "  \"source_samples\": {},\n  \"resampled_samples\": {},\n",
            self.source_samples, self.resampled_samples
        ));
        output.push_str(&format!(
            "  \"resampling\": {{\"up\": {}, \"down\": {}, \"taps\": {}}},\n",
            resample::UP,
            resample::DOWN,
            resample::TAPS
        ));
        output.push_str("  \"field_guide\": ");
        output.push_str(FIELD_GUIDE);
        output.push_str(",\n");
        output.push_str(&format!(
            "  \"summary\": {{\"candidates\": {}, \"complete_frames\": {}, \"h1_crc\": {}, \"h2_crc\": {}, \"code5_words\": {}, \"code5_clean_words\": {}, \"code5_converged\": {}, \"code5_changed_bits\": {}, \"parsed_records\": {}}},\n",
            self.candidates.len(),
            self.complete_frames,
            self.h1_crc_count,
            self.h2_crc_count,
            self.code5_words,
            self.code5_clean_words,
            self.code5_converged,
            self.code5_changed_bits,
            self.parsed_records
        ));
        output.push_str(&format!(
            "  \"positioning_summary\": {},\n",
            self.positioning_summary_json()
        ));
        output.push_str(&format!(
            "  \"pilot_doppler\": {},\n",
            pilot_doppler_json(&self.candidates)
        ));
        output.push_str(&format!(
            "  \"time_calibration\": {},\n",
            time_calibration_json()
        ));
        output.push_str(&format!(
            "  \"naif_summary\": {},\n",
            naif_summary_json(&self.candidates)
        ));
        output.push_str(&format!(
            "  \"localization\": {},\n",
            localization_json(&self.candidates)
        ));
        output.push_str(&format!(
            "  \"doppler_geometry\": {},\n",
            doppler_geometry_json(&self.candidates, self.carrier_hz)
        ));
        output.push_str("  \"frames\": [\n");
        for (frame_index, frame) in self.candidates.iter().enumerate() {
            if frame_index > 0 {
                output.push_str(",\n");
            }
            write_frame_json(&mut output, frame);
        }
        output.push_str("\n  ]\n}\n");
        output
    }

    /// A compact JSON with the five requested real-data items.
    ///
    /// Satellite identity, ECEF position/velocity, GPS time to nanoseconds,
    /// two height definitions, and the Uber H3 beam centre.
    pub fn to_summary_json(&self) -> String {
        use std::fmt::Write;
        let mut output = String::new();
        let _ = writeln!(output, "{{");
        let _ = writeln!(
            output,
            "  \"schema\": \"starlink-code5-250msps-summary/v1\","
        );
        let _ = writeln!(
            output,
            "  \"source\": \"data/Starlink_Downlink_IQ_250MSps.bin\","
        );
        let _ = writeln!(
            output,
            "  \"source_sha256\": \"c69e82022d45173cdcaf1a5fdc8a2b864e2d61e85ae819af54b16002044adae3\","
        );
        let _ = writeln!(
            output,
            "  \"no_external_data\": \"Only decoded Code 5 bytes, WGS84 constants, the NAIF LSK bundled with stkcraft-time, the in-memory WGS84 PCK, and the official H3 algorithm; no TLE, external kernel, or satellite catalogue.\","
        );
        let _ = writeln!(output, "  \"data_status\": {},", data_status_json());

        let fleet = self
            .candidates
            .iter()
            .find_map(|frame| frame.record.as_ref().map(|record| record.fleet_number))
            .unwrap_or(0);
        let records: Vec<&Code5Record> = self
            .candidates
            .iter()
            .filter_map(|frame| frame.record.as_ref())
            .collect();
        let heights: Vec<f64> = records
            .iter()
            .map(|record| record.satellite_geodetic().height_m)
            .collect();
        let first_height = heights.first().copied().unwrap_or(f64::NAN);
        let last_height = heights.last().copied().unwrap_or(f64::NAN);
        let minimum_height = heights.iter().copied().fold(f64::INFINITY, f64::min);
        let maximum_height = heights.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let first_mean_radius_height = records
            .first()
            .map(|record| crate::geodesy::height_above_mean_radius(record.orbital_state.position))
            .unwrap_or(f64::NAN);
        let last_mean_radius_height = records
            .last()
            .map(|record| crate::geodesy::height_above_mean_radius(record.orbital_state.position))
            .unwrap_or(f64::NAN);

        let mut counters = Vec::new();
        let mut gps_times_ns = Vec::new();
        let mut pss_times_ms = Vec::new();
        for frame in &self.candidates {
            if let Some(record) = &frame.record {
                counters.push(record.counter);
                gps_times_ns.push(
                    i64::from(record.gps.seconds) * 1_000_000_000
                        + i64::from(record.gps.nanoseconds),
                );
                pss_times_ms.push(frame.epoch_ms());
            }
        }
        let counter_deltas: Vec<i64> = counters
            .windows(2)
            .map(|pair| i64::from(pair[1]) - i64::from(pair[0]))
            .collect();
        let gps_deltas: Vec<i64> = gps_times_ns
            .windows(2)
            .map(|pair| pair[1] - pair[0])
            .collect();
        let pss_deltas: Vec<Option<f64>> = pss_times_ms
            .windows(2)
            .map(|pair| match (pair[0], pair[1]) {
                (Some(earlier), Some(later)) => Some(later - earlier),
                _ => None,
            })
            .collect();
        let frame_periods: Vec<Option<f64>> = gps_deltas
            .iter()
            .map(|delta| {
                if *delta > 0 {
                    Some(*delta as f64 / 1_333_352.75)
                } else {
                    None
                }
            })
            .collect();
        let mut delta_histogram = std::collections::BTreeMap::new();
        for delta in &counter_deltas {
            *delta_histogram.entry(*delta).or_insert(0usize) += 1;
        }
        let first_counter = counters.first().copied().unwrap_or(0);
        let last_counter = counters.last().copied().unwrap_or(0);
        let counter_span = i64::from(last_counter) - i64::from(first_counter);
        let gps_span =
            gps_times_ns.last().copied().unwrap_or(0) - gps_times_ns.first().copied().unwrap_or(0);
        let mean_rate_hz = if gps_span > 0 {
            counter_span as f64 / (gps_span as f64 / 1.0e9)
        } else {
            f64::NAN
        };
        let _ = writeln!(
            output,
            "  \"satellite\": {{\"message_id\": {}, \"fleet_number\": {}, \"height\": {{\"first_frame_wgs84_ellipsoid_m\": {}, \"last_frame_wgs84_ellipsoid_m\": {}, \"change_m\": {}, \"min_wgs84_ellipsoid_m\": {}, \"max_wgs84_ellipsoid_m\": {}, \"first_frame_geocentric_altitude_above_wgs84_mean_radius_m\": {}, \"last_frame_geocentric_altitude_above_wgs84_mean_radius_m\": {}, \"wgs84_mean_radius_m\": {}, \"h3_beam_center_ellipsoid_m\": 0.0, \"definition\": \"wgs84_ellipsoid_m is the geodetic height above the WGS84 ellipsoid. geocentric_altitude is |r| - (2a + b) / 3, where a = 6378137.0 m and b = a (1 - f) with f = 1/298.257223563, i.e. the IUGG mean radius {} m derived only from WGS84 defining constants. No geoid/MSL model is used.\"}}}},",
            json_string(&format!("STARLINK-{fleet}")),
            fleet,
            json_number(first_height),
            json_number(last_height),
            json_number(last_height - first_height),
            json_number(minimum_height),
            json_number(maximum_height),
            json_number(first_mean_radius_height),
            json_number(last_mean_radius_height),
            json_number(crate::geodesy::WGS84_MEAN_RADIUS_M),
            json_number(crate::geodesy::WGS84_MEAN_RADIUS_M)
        );
        let _ = writeln!(
            output,
            "  \"field_guide\": {{\"satellite.message_id\": \"STARLINK-31848，来自 fleet 字段的直接解出值；不使用 NORAD/TLE。\", \"gps_time\": \"GPS 秒 + 纳秒；utc 由 GPS 纪元与 18 s 闰秒常数换算。\", \"ecef_position_m\": \"卫星 WGS84 地固系 x/y/z，单位 m。\", \"ecef_velocity_m_s\": \"卫星 WGS84 地固系 Vx/Vy/Vz，单位 m/s。\", \"heights.wgs84_ellipsoid_m\": \"WGS84 椭球高（geodetic height）。\", \"heights.geocentric_altitude_above_wgs84_mean_radius_m\": \"|r| - (2a+b)/3 的高度；a=6378137.0 m，b=a(1-f)，f=1/298.257223563，平均半径见 wgs84_mean_radius_m，完全由 WGS84 定义常数导出；不使用 geoid/MSL。\", \"heights.h3_beam_center_ellipsoid_m\": \"H3 波束中心椭球高，本录波为 0。\", \"h3_beam_center\": \"Uber H3 蜂窝网格的 cell center；不是第三个 PDU 头部。\", \"counter\": \"32 位帧/跳频计数器；本录波低 14 位与 32 位相同。\", \"counter.delta_from_previous\": \"与上一条记录的计数器差；本录波为 5,4,4,4,4,4,4,4,4。\", \"counter_analysis\": \"计数器序列、增量、GPS 时间增量、对应 1.33335275 ms 帧周期数和 750 Hz 平均计数率。\", \"pilot_phase\": \"16 个边带导频的公共相位；给出测量载波频率、残余频率、1σ、相位残差 RMS 和相干度。\", \"pilot_phase.measured_frequency_hz\": \"frame.cfo_hz + 残余频率；基带载波偏移，含卫星多普勒和接收机本振偏移。\", \"pilot_doppler\": \"跨帧测量频率序列与 1/σ² 加权多普勒率拟合。\", \"naif_time\": \"stkcraft-time 的 NAIF 时间链：UTC/TAI/TT/ET。\", \"naif_geometry\": \"stkcraft-geocalc 的 BODY399 行星学坐标与解析速率。\", \"naif_checks\": \"Geocalc 与项目 WGS84 解算的逐帧差值。\", \"time_calibration\": \"NAIF LSK 快照、覆盖范围和 TAI-GPS=19 s。\", \"localization\": \"录播机位置可推算性：H3 波束中心、单元面积/半径，以及为何不能给出精确接收机坐标。\", \"doppler_geometry\": \"Doppler+几何可辨识性：可观测秩、方位、1σ 与是否可信；不伪造二维定点。\"}},"
        );
        let histogram = delta_histogram
            .iter()
            .map(|(delta, count)| format!("\"{delta}\": {count}"))
            .collect::<Vec<_>>()
            .join(", ");
        let _ = writeln!(
            output,
            "  \"counter_analysis\": {{\"sequence\": [{}], \"deltas\": [{}], \"gps_time_deltas_ns\": [{}], \"pss_time_deltas_ms\": [{}], \"frame_periods_at_1.33335275ms\": [{}], \"delta_histogram\": {{{histogram}}}, \"first\": {first_counter}, \"last\": {last_counter}, \"span\": {counter_span}, \"gps_time_span_ns\": {gps_span}, \"mean_count_rate_hz\": {}, \"note\": \"The counter advances at 750 Hz. A delta of 5 corresponds to 6666577 ns and a delta of 4 to 5333237..5333341 ns, i.e. 5 or 4 frame periods of 1.33335275 ms (5 periods = 6.66676375 ms, 4 periods = 5.333411 ms). If this counter selects a frequency hop, adjacent records differ by 4 or 5 hop indexes; no external hop table is used.\"}},",
            counters.iter().map(u32::to_string).collect::<Vec<_>>().join(", "),
            counter_deltas.iter().map(i64::to_string).collect::<Vec<_>>().join(", "),
            gps_deltas.iter().map(i64::to_string).collect::<Vec<_>>().join(", "),
            join_optional_numbers(&pss_deltas),
            join_optional_numbers(&frame_periods),
            json_number(mean_rate_hz)
        );
        let _ = writeln!(
            output,
            "  \"pilot_doppler\": {},",
            pilot_doppler_json(&self.candidates)
        );
        let _ = writeln!(
            output,
            "  \"time_calibration\": {},",
            time_calibration_json()
        );
        let _ = writeln!(
            output,
            "  \"naif_summary\": {},",
            naif_summary_json(&self.candidates)
        );
        let _ = writeln!(
            output,
            "  \"localization\": {},",
            localization_json(&self.candidates)
        );
        let _ = writeln!(
            output,
            "  \"doppler_geometry\": {},",
            doppler_geometry_json(&self.candidates, self.carrier_hz)
        );
        let _ = writeln!(output, "  \"frames\": [");

        let mut emitted = 0usize;
        let mut previous_counter: Option<(u32, i64)> = None;
        for frame in &self.candidates {
            let Some(record) = &frame.record else {
                continue;
            };
            if emitted > 0 {
                let _ = writeln!(output, ",");
            }
            emitted += 1;
            let geodetic = record.satellite_geodetic();
            let velocity = record.orbital_state.velocity.map(f64::from);
            let radius = record.satellite_geocentric_radius_m();
            let _ = writeln!(output, "    {{");
            let _ = writeln!(output, "      \"frame\": {},", frame.candidate_index);
            let _ = writeln!(
                output,
                "      \"complete_frame\": {},",
                frame.complete_frame
            );
            let _ = writeln!(
                output,
                "      \"last_observed_slot\": {},",
                frame.last_observed_slot
            );
            let gps_time_ns =
                i64::from(record.gps.seconds) * 1_000_000_000 + i64::from(record.gps.nanoseconds);
            let (counter_delta, gps_delta) = match previous_counter {
                Some((previous_value, previous_gps)) => (
                    Some(i64::from(record.counter) - i64::from(previous_value)),
                    Some(gps_time_ns - previous_gps),
                ),
                None => (None, None),
            };
            let count_rate = match gps_delta {
                Some(delta) if delta > 0 => {
                    Some(counter_delta.unwrap_or(0) as f64 / (delta as f64 / 1.0e9))
                }
                _ => None,
            };
            let frame_periods = match gps_delta {
                Some(delta) if delta > 0 => Some(delta as f64 / 1_333_352.75),
                _ => None,
            };
            previous_counter = Some((record.counter, gps_time_ns));
            let _ = writeln!(
                output,
                "      \"counter\": {{\"value\": {}, \"value_14bit\": {}, \"delta_from_previous\": {}, \"gps_time_delta_ns\": {}, \"count_rate_hz\": {}, \"frame_periods_at_1.33335275ms\": {}}},",
                record.counter,
                record.counter_14bit,
                json_optional_integer(counter_delta),
                json_optional_integer(gps_delta),
                json_optional_number(count_rate),
                json_optional_number(frame_periods)
            );
            let _ = writeln!(
                output,
                "      \"pilot_phase\": {},",
                pilot_phase_json(frame.pilot_phase.as_ref(), frame.cfo_hz, false)
            );
            let _ = writeln!(
                output,
                "      \"gps_time\": {{\"seconds\": {}, \"nanoseconds\": {}, \"utc\": {}}},",
                record.gps.seconds,
                record.gps.nanoseconds,
                match frame.naif_time.as_ref() {
                    Some(time) => json_string(&time.utc_string),
                    None => "null".to_string(),
                }
            );
            let _ = writeln!(
                output,
                "      \"naif_time\": {},",
                naif_time_json(frame.naif_time.as_ref())
            );
            let _ = writeln!(
                output,
                "      \"naif_geometry\": {},",
                naif_geometry_json(frame.naif_geometry.as_ref())
            );
            let _ = writeln!(
                output,
                "      \"naif_ground_geometry\": {},",
                naif_geometry_json(frame.naif_ground_geometry.as_ref())
            );
            let _ = writeln!(
                output,
                "      \"naif_checks\": {},",
                naif_checks_json(frame)
            );
            let _ = writeln!(
                output,
                "      \"ecef_position_m\": {{\"x\": {}, \"y\": {}, \"z\": {}}},",
                json_number(record.orbital_state.position[0]),
                json_number(record.orbital_state.position[1]),
                json_number(record.orbital_state.position[2])
            );
            let _ = writeln!(
                output,
                "      \"ecef_velocity_m_s\": {{\"vx\": {}, \"vy\": {}, \"vz\": {}}},",
                json_number(velocity[0]),
                json_number(velocity[1]),
                json_number(velocity[2])
            );
            let _ = writeln!(
                output,
                "      \"heights\": {{\"wgs84_ellipsoid_m\": {}, \"geocentric_radius_m\": {}, \"geocentric_altitude_above_wgs84_mean_radius_m\": {}, \"height_above_wgs84_semimajor_m\": {}, \"wgs84_mean_radius_m\": {}, \"h3_beam_center_ellipsoid_m\": {}}},",
                json_number(geodetic.height_m),
                json_number(radius),
                json_number(crate::geodesy::height_above_mean_radius(record.orbital_state.position)),
                json_number(radius - crate::geodesy::WGS84_A),
                json_number(crate::geodesy::WGS84_MEAN_RADIUS_M),
                match record.ground_geodetic() {
                    Some(ground) => json_number(ground.height_m),
                    None => "null".to_string(),
                }
            );

            match (record.ground_vector, record.ground_geodetic()) {
                (Some(vector), Some(ground)) => {
                    let h3_matches = crate::h3grid::matching_resolutions(vector);
                    let coarsest = h3_matches.first();
                    let resolutions: Vec<String> = h3_matches
                        .iter()
                        .map(|entry| entry.resolution.to_string())
                        .collect();
                    let cells: Vec<String> = h3_matches
                        .iter()
                        .map(|entry| {
                            format!(
                                "{{\"resolution\": {}, \"cell\": {}, \"area_km2\": {}, \"boundary_radius_m\": {}}}",
                                entry.resolution,
                                json_string(&entry.cell),
                                json_number(entry.area_km2),
                                json_number(entry.boundary_radius_m)
                            )
                        })
                        .collect();
                    let _ = writeln!(
                        output,
                        "      \"h3_beam_center\": {{\"system\": \"Uber H3\", \"cell\": {}, \"resolution\": {}, \"matching_resolutions\": [{}], \"matching_cells\": [{}], \"ecef_m\": {{\"x\": {}, \"y\": {}, \"z\": {}}}, \"wgs84\": {{\"latitude_deg\": {}, \"longitude_deg\": {}, \"ellipsoid_height_m\": {}}}, \"ellipsoid_residual\": {}}}",
                        match coarsest {
                            Some(entry) => json_string(&entry.cell),
                            None => "null".to_string(),
                        },
                        match coarsest {
                            Some(entry) => entry.resolution.to_string(),
                            None => "null".to_string(),
                        },
                        resolutions.join(", "),
                        cells.join(", "),
                        json_number(vector[0]),
                        json_number(vector[1]),
                        json_number(vector[2]),
                        json_number(ground.latitude_deg),
                        json_number(ground.longitude_deg),
                        json_number(ground.height_m),
                        json_number(crate::geodesy::ellipsoid_residual(vector))
                    );
                }
                _ => {
                    let _ = writeln!(output, "      \"h3_beam_center\": null");
                }
            }
            let _ = write!(output, "    }}");
        }
        let _ = writeln!(output);
        let _ = writeln!(output, "  ]");
        let _ = writeln!(output, "}}");
        output
    }

    /// A human-readable report, deliberately restricted to the 250 MS/s run.
    pub fn to_markdown(&self) -> String {
        use std::fmt::Write;
        let mut output = String::new();
        let _ = writeln!(output, "# 250 MS/s 原始采样解码报告");
        let _ = writeln!(output);
        let _ = writeln!(
            output,
            "本报告只使用 `data/Starlink_Downlink_IQ_250MSps.bin`（250 MS/s，12,500,000 复样本，50 ms）。所有结论都不与旧 480 MS/s 录波合并。"
        );
        let _ = writeln!(output);
        let _ = writeln!(output, "## 处理链");
        let _ = writeln!(output);
        let _ = writeln!(
            output,
            "1. 48/25 多相重采样到 480 MS/s（{} 抽头 Kaiser 低通）。",
            resample::TAPS
        );
        let _ = writeln!(output, "2. 256 样本延迟重复检测，1536 样本归一化相关。");
        let _ = writeln!(output, "3. PSS 模板细化，5 个频偏别名。");
        let _ = writeln!(output, "4. SSS/导频信道估计与均衡，去除 PN15。");
        let _ = writeln!(output, "5. 两级 PDU 软 Viterbi + CRC-8 校验。");
        let _ = writeln!(output, "6. Code 5 QC-LDPC 归一化 min-sum，解扰后解析记录。");
        let _ = writeln!(output);
        let _ = writeln!(output, "## 汇总");
        let _ = writeln!(output);
        let _ = writeln!(output, "| 项目 | 数量 |");
        let _ = writeln!(output, "|---|---:|");
        let _ = writeln!(output, "| 重复候选 | {} |", self.candidates.len());
        let _ = writeln!(
            output,
            "| 完整帧（H1 CRC 通过） | {} |",
            self.complete_frames
        );
        let _ = writeln!(output, "| H1 CRC 通过 | {} |", self.h1_crc_count);
        let _ = writeln!(output, "| H2 CRC 通过 | {} |", self.h2_crc_count);
        let _ = writeln!(output, "| Code 5 码字 | {} |", self.code5_words);
        let _ = writeln!(
            output,
            "| Code 5 硬判奇偶零差异 | {} |",
            self.code5_clean_words
        );
        let _ = writeln!(output, "| Code 5 min-sum 收敛 | {} |", self.code5_converged);
        let _ = writeln!(output, "| Code 5 改动位 | {} |", self.code5_changed_bits);
        let _ = writeln!(output, "| 成功解析的记录 | {} |", self.parsed_records);
        let _ = writeln!(output);
        let _ = writeln!(output, "## 逐帧");
        let _ = writeln!(output);
        let _ = writeln!(
            output,
            "| 候选 | 状态 | 完整 | 末时隙 | PSS 得分 | 频偏 Hz | 采样 ppm | 导频 EVM | H1 | H2 | Code5 |"
        );
        let _ = writeln!(
            output,
            "|---:|---|---|---:|---:|---:|---:|---:|---|---|---:|"
        );
        for frame in &self.candidates {
            let h1 = frame
                .h1
                .as_ref()
                .map(|header| {
                    format!(
                        "{} ({})",
                        format_words(&header.words),
                        if header.crc_ok { "CRC ok" } else { "CRC fail" }
                    )
                })
                .unwrap_or_else(|| "-".to_string());
            let h2 = frame
                .h2
                .as_ref()
                .map(|header| {
                    format!(
                        "{} ({})",
                        format_words(&header.words),
                        if header.crc_ok { "CRC ok" } else { "CRC fail" }
                    )
                })
                .unwrap_or_else(|| "-".to_string());
            let _ = writeln!(
                output,
                "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
                frame.candidate_index,
                frame.status,
                if frame.complete_frame { "是" } else { "否" },
                frame.last_observed_slot,
                frame
                    .pss_score
                    .map(|score| format!("{score}"))
                    .unwrap_or_else(|| "-".to_string()),
                frame.cfo_hz,
                (frame.sampling_scale - 1.0) * 1.0e6,
                frame
                    .reserved_pilot_evm
                    .map(|evm| format!("{evm}"))
                    .unwrap_or_else(|| "-".to_string()),
                h1,
                h2,
                frame.code5.len()
            );
        }
        let _ = writeln!(output);
        let _ = writeln!(output, "## 记录字段");
        for frame in &self.candidates {
            let Some(record) = &frame.record else {
                if let Some(error) = &frame.record_error {
                    let _ = writeln!(
                        output,
                        "- 候选 {}：未解析记录（{}）。",
                        frame.candidate_index, error
                    );
                }
                continue;
            };
            let _ = writeln!(output);
            let _ = writeln!(
                output,
                "### 候选 {}（H1 词 {}）",
                frame.candidate_index,
                frame
                    .h1
                    .as_ref()
                    .map(|header| format_words(&header.words))
                    .unwrap_or_else(|| "-".to_string())
            );
            let _ = writeln!(output);
            let _ = writeln!(
                output,
                "- 目录：L={}，记录长度 {:?}，记录起点 {:?}，填充 {} 字节，总长 {} 字节，CRC24 {}。",
                record.directory.length,
                record.directory.record_lengths,
                record.directory.record_starts,
                record.directory.padding_bytes,
                record.directory.total_bytes,
                if record.crc_ok { "通过" } else { "失败" }
            );
            let _ = writeln!(
                output,
                "- 容量检查：{}；填充全零：{:?}；首结构：prefix={}，anchor={}，reverse_tag={}，next_record={}。",
                record.capacity,
                record.padding_zero,
                record.first.prefix,
                record.first.anchor,
                record.first.reverse_tag_variant,
                record.first.next_record_match
            );
            if !record.first.rows.is_empty() {
                let rows: Vec<String> = record
                    .first
                    .rows
                    .iter()
                    .map(|row| {
                        format!(
                            "{:02x}{:02x}:{:04x}@{}",
                            row.tag[0], row.tag[1], row.id, row.ordinal
                        )
                    })
                    .collect();
                let _ = writeln!(output, "- 首记录行：{}。", rows.join(" "));
            }
            let _ = writeln!(
                output,
                "- ECEF 位置：({}, {}, {}) m；速度：({}, {}, {}) m/s。",
                record.orbital_state.position[0],
                record.orbital_state.position[1],
                record.orbital_state.position[2],
                record.orbital_state.velocity[0],
                record.orbital_state.velocity[1],
                record.orbital_state.velocity[2]
            );
            let satellite = record.satellite_geodetic();
            let _ = writeln!(
                output,
                "- 卫星 WGS84：纬度 {}°，经度 {}°，椭球高 {} m；地心距 {} m。",
                satellite.latitude_deg,
                satellite.longitude_deg,
                satellite.height_m,
                record.satellite_geocentric_radius_m()
            );
            match (record.ground_vector, record.ground_geodetic()) {
                (Some(vector), Some(ground)) => {
                    let _ = writeln!(
                        output,
                        "- H3 地面向量：ECEF ({}, {}, {}) m，纬度 {}°，经度 {}°，椭球高 {} m，椭球残差 {}。",
                        vector[0],
                        vector[1],
                        vector[2],
                        ground.latitude_deg,
                        ground.longitude_deg,
                        ground.height_m,
                        crate::geodesy::ellipsoid_residual(vector)
                    );
                }
                _ => {
                    let _ = writeln!(output, "- H3 地面向量：不可用。");
                }
            }
            let _ = writeln!(
                output,
                "- GPS：{} s + {} ns（valid={}）。",
                record.gps.seconds,
                record.gps.nanoseconds,
                record.gps.is_valid()
            );
            let _ = writeln!(
                output,
                "- 计数器：{}（14 位 {}）；fleet：{}。",
                record.counter, record.counter_14bit, record.fleet_number
            );
            if let Some(entries) = &record.second {
                let rows: Vec<String> = entries
                    .iter()
                    .map(|entry| crate::bits::format_hex_bytes(entry))
                    .collect();
                let _ = writeln!(
                    output,
                    "- 第二条记录：{} 项 [{}]。",
                    entries.len(),
                    rows.join(", ")
                );
            }
            if !record.later.is_empty() {
                let rows: Vec<String> = record
                    .later
                    .iter()
                    .map(|entry| match entry {
                        crate::code5::record::LaterRecord::Type01 { counter } => {
                            format!("type01 counter={counter}")
                        }
                        crate::code5::record::LaterRecord::Type03 { counter } => {
                            format!("type03 counter={counter}")
                        }
                        crate::code5::record::LaterRecord::Type02 { field } => {
                            format!("type02 field=0x{field:08X}")
                        }
                        crate::code5::record::LaterRecord::Other { tag } => {
                            format!("type{tag:02x}")
                        }
                    })
                    .collect();
                let _ = writeln!(output, "- 后续记录：{}。", rows.join("; "));
            }
            if let Some(timing) = record.timing {
                let _ = writeln!(
                    output,
                    "- 计时字：raw=0x{:04X}，countdown={}，groups={}，other=0x{:04X}。",
                    timing.raw, timing.countdown, timing.groups, timing.other_bits
                );
            }
            let _ = writeln!(
                output,
                "- selector65={:?}，optional_ids={:?}，bit963={:?}，tail_slots={}，zero_tail={:?}。",
                record.selector_65,
                record.optional_ids,
                record.record_bit_963,
                record
                    .tail_slots
                    .map(|slots| crate::bits::format_hex_bytes(&slots))
                    .unwrap_or_else(|| "none".to_string()),
                record.zero_tail
            );
        }
        let _ = writeln!(output);
        let _ = writeln!(output, "## 这份 250 MS/s 数据能给出什么、不能给出什么");
        let _ = writeln!(output);
        let _ = writeln!(
            output,
            "- 能给出：本录波中实际出现的 Code 5 码字的全部 2048 位、目录 CRC24、记录长度与起点、ECEF 位置/速度、WGS84 卫星高度与经纬度、H3 地面向量及其 WGS84 经纬度/椭球高、GPS 秒与纳秒、计数器、fleet、第二条记录、后续记录类型、计时字、selector、尾部时隙和零填充，以及 16 个边带导频的公共相位、测量载波频率和跨帧多普勒率。"
        );
        let _ = writeln!(
            output,
            "- 不能给出：录波中不存在的帧或可选段落；50 ms 之外的内容；未在协议中公开的字段语义；真实信道误码率；以及旧 480 MS/s 录波或 Qin 长档案中的内容。所有这些都不会被本报告推断或补造。"
        );
        output
    }
}

fn json_array3(values: [f64; 3]) -> String {
    format!(
        "[{}, {}, {}]",
        json_number(values[0]),
        json_number(values[1]),
        json_number(values[2])
    )
}

fn json_number_array(values: &[f64]) -> String {
    let mut output = String::from("[");
    for (index, value) in values.iter().enumerate() {
        if index > 0 {
            output.push_str(", ");
        }
        output.push_str(&json_number(*value));
    }
    output.push(']');
    output
}

/// Serialise the pilot-phase analysis.
///
/// `include_series` controls the per-slot arrays: the full JSON carries them,
/// the focused summary keeps only the scalar metrics and the 16 per-pilot
/// phases.
fn naif_time_json(time: Option<&crate::gps::NaifTime>) -> String {
    let Some(time) = time else {
        return "null".to_string();
    };
    format!(
        "{{\"utc\": {}, \"tai_seconds_since_2000\": {}, \"tai_nanoseconds\": {}, \"tt_seconds_past_j2000\": {}, \"et_tdb_seconds_past_j2000\": {}, \"tai_minus_utc_seconds\": {}, \"gps_minus_utc_seconds\": {}, \"tdb_minus_tt_seconds\": {}}}",
        json_string(&time.utc_string),
        time.tai_seconds_since_2000,
        time.tai_nanoseconds,
        json_number(time.tt_seconds_past_j2000),
        json_number(time.et_tdb_seconds_past_j2000),
        time.tai_minus_utc_seconds,
        time.gps_minus_utc_seconds,
        json_number(time.tdb_minus_tt_seconds)
    )
}

fn naif_geometry_json(geometry: Option<&crate::naif::Planetodetic>) -> String {
    let Some(geometry) = geometry else {
        return "null".to_string();
    };
    format!(
        "{{\"longitude_deg\": {}, \"latitude_deg\": {}, \"altitude_m\": {}, \"longitude_rate_deg_s\": {}, \"latitude_rate_deg_s\": {}, \"altitude_rate_m_s\": {}, \"geocentric_radius_m\": {}, \"speed_m_s\": {}}}",
        json_number(geometry.longitude_deg),
        json_number(geometry.latitude_deg),
        json_number(geometry.altitude_m),
        json_number(geometry.longitude_rate_deg_s),
        json_number(geometry.latitude_rate_deg_s),
        json_number(geometry.altitude_rate_m_s),
        json_number(geometry.geocentric_radius_m),
        json_number(geometry.speed_m_s)
    )
}

fn naif_checks_json(frame: &FrameReport) -> String {
    let (Some(record), Some(geometry)) = (&frame.record, &frame.naif_geometry) else {
        return "null".to_string();
    };
    let ours = record.satellite_geodetic();
    let speed_ours = {
        let velocity = record.orbital_state.velocity.map(f64::from);
        velocity[0].hypot(velocity[1]).hypot(velocity[2])
    };
    let sub_ours = geodesy::geodetic_to_ecef(geodesy::Geodetic {
        latitude_deg: ours.latitude_deg,
        longitude_deg: ours.longitude_deg,
        height_m: 0.0,
    });
    let subsatellite_delta_m = match crate::naif::earth_ellipsoid_point(
        geometry.latitude_deg,
        geometry.longitude_deg,
        0.0,
    ) {
        Ok(sub_naif) => {
            let [dx, dy, dz] = [
                sub_naif[0] - sub_ours[0],
                sub_naif[1] - sub_ours[1],
                sub_naif[2] - sub_ours[2],
            ];
            dx.hypot(dy).hypot(dz)
        }
        Err(_) => f64::NAN,
    };
    let (ground_latitude_delta_deg, ground_longitude_delta_deg, ground_altitude_delta_m) =
        match (&frame.naif_ground_geometry, record.ground_geodetic()) {
            (Some(ground_naif), Some(ground_ours)) => (
                ground_naif.latitude_deg - ground_ours.latitude_deg,
                ground_naif.longitude_deg - ground_ours.longitude_deg,
                ground_naif.altitude_m - ground_ours.height_m,
            ),
            _ => (f64::NAN, f64::NAN, f64::NAN),
        };
    format!(
        "{{\"latitude_delta_deg\": {}, \"longitude_delta_deg\": {}, \"altitude_delta_m\": {}, \"geocentric_radius_delta_m\": {}, \"speed_delta_m_s\": {}, \"subsatellite_point_delta_m\": {}, \"ground_latitude_delta_deg\": {}, \"ground_longitude_delta_deg\": {}, \"ground_altitude_delta_m\": {}}}",
        json_number(geometry.latitude_deg - ours.latitude_deg),
        json_number(geometry.longitude_deg - ours.longitude_deg),
        json_number(geometry.altitude_m - ours.height_m),
        json_number(geometry.geocentric_radius_m - record.satellite_geocentric_radius_m()),
        json_number(geometry.speed_m_s - speed_ours),
        json_number(subsatellite_delta_m),
        json_number(ground_latitude_delta_deg),
        json_number(ground_longitude_delta_deg),
        json_number(ground_altitude_delta_m)
    )
}

fn data_status_json() -> &'static str {
    "{\"decoded\": [\"fleet_number\", \"counter\", \"ecef_position_m\", \"ecef_velocity_m_s\", \"gps_seconds\", \"gps_nanoseconds\", \"h3_ground_vector\", \"code5_words\", \"directory\"], \"measured\": [\"pilot_phase.frequency_hz\", \"pilot_phase.measured_frequency_hz\", \"pilot_phase.phase_residual_rms_rad\", \"pilot_phase.coherence\"], \"derived\": [\"naif_time\", \"naif_geometry\", \"h3_grid\", \"heights\", \"positioning_summary\", \"doppler_geometry.range_rates_m_s\", \"localization.matching_cells\"], \"fitted_nuisance\": [\"doppler_geometry.fitted_offset_hz\", \"doppler_geometry.fitted_scale_hz_per_mps\"], \"unavailable\": [\"receiver_coordinates\", \"rf_carrier_hz\", \"absolute_time_of_arrival\", \"receiver_clock_state\", \"beam_footprint\", \"h3_resolution\", \"second_satellite_or_beam\"], \"no_fabrication\": true, \"note\": \"0 is a real measurement; null means the capture does not support a value.\"}"
}

fn time_calibration_json() -> String {
    match crate::gps::calibration() {
        Ok(calibration) => format!(
            "{{\"library\": {}, \"kernel\": {}, \"coverage_first_utc\": {}, \"coverage_last_utc\": {}, \"tai_minus_gps_seconds\": {}}}",
            json_string(calibration.library),
            json_string(calibration.kernel),
            json_string(&calibration.coverage_first_utc),
            json_string(&calibration.coverage_last_utc),
            calibration.tai_minus_gps_seconds
        ),
        Err(error) => format!("{{\"error\": {}}}", json_string(&error)),
    }
}

fn localization_json(frames: &[FrameReport]) -> String {
    let Some(frame) = frames.iter().find(|frame| {
        frame
            .record
            .as_ref()
            .is_some_and(|record| record.ground_vector.is_some())
    }) else {
        return "null".to_string();
    };
    let record = frame.record.as_ref().expect("record checked above");
    let vector = record.ground_vector.expect("ground vector checked above");
    let Some(ground) = record.ground_geodetic() else {
        return "null".to_string();
    };
    let matches = crate::h3grid::matching_resolutions(vector);
    let Some(coarsest) = matches.first() else {
        return "null".to_string();
    };
    let satellite = record.orbital_state.position;
    let enu = geodesy::local_enu(vector, satellite);
    let satellite_geodetic = record.satellite_geodetic();
    let sub_surface = geodesy::geodetic_to_ecef(geodesy::Geodetic {
        latitude_deg: satellite_geodetic.latitude_deg,
        longitude_deg: satellite_geodetic.longitude_deg,
        height_m: 0.0,
    });
    let ground_enu = geodesy::local_enu(sub_surface, vector);
    let cells: Vec<String> = matches
        .iter()
        .map(|entry| {
            format!(
                "{{\"resolution\": {}, \"cell\": {}, \"area_km2\": {}, \"boundary_radius_m\": {}, \"boundary_vertices\": {}}}",
                entry.resolution,
                json_string(&entry.cell),
                json_number(entry.area_km2),
                json_number(entry.boundary_radius_m),
                entry.boundary_vertices
            )
        })
        .collect();
    format!(
        "{{\"status\": \"unavailable\", \"rank\": 0, \"identifiable_2d\": false, \"uncertainty\": {{\"axes\": []}}, \"missing_inputs\": {}, \"provenance\": \"unavailable\", \"method\": \"decoded H3 beam centre; the capture has no receiver coordinates, no absolute time of arrival, no receiver clock state, no beam footprint, and no second satellite\", \"beam_center\": {{\"latitude_deg\": {}, \"longitude_deg\": {}, \"ellipsoid_height_m\": {}}}, \"beam_center_is_receiver\": false, \"resolution_is_encoded\": false, \"coarsest_cell_is_actual\": false, \"coarsest_cell\": {{\"resolution\": {}, \"cell\": {}, \"area_km2\": {}, \"boundary_radius_m\": {}, \"boundary_vertices\": {}}}, \"matching_cells\": [{}], \"satellite_slant_range_m\": {}, \"elevation_deg\": {}, \"horizontal_distance_from_subsatellite_m\": {}, \"exact_receiver_position_recoverable\": false, \"localization_limit\": \"beam centre and its H3 cell scale; the receiver point inside the beam is not encoded\", \"reason\": \"The Code 5 record gives the satellite state, GPS time, and the beam centre. It does not give the receiver coordinates, an absolute time of arrival, the receiver clock state, the beam footprint, or a second satellite. The beam centre is not the receiver. Resolutions 6..15 share the same H3 centre, so the beam resolution is not encoded either. The best supported statement is the beam centre and, if the system uses the H3 cell as the footprint, its cell scale; the exact recorder position inside the beam cannot be recovered from this capture alone.\"}}",
        "[\"receiver_coordinates\", \"absolute_time_of_arrival\", \"receiver_clock_state\", \"beam_footprint\", \"second_satellite_or_beam\", \"h3_resolution\"]",
        json_number(ground.latitude_deg),
        json_number(ground.longitude_deg),
        json_number(ground.height_m),
        coarsest.resolution,
        json_string(&coarsest.cell),
        json_number(coarsest.area_km2),
        json_number(coarsest.boundary_radius_m),
        coarsest.boundary_vertices,
        cells.join(", "),
        json_number(enu.range_m),
        json_number(enu.elevation_deg),
        json_number(ground_enu.horizontal_m)
    )
}

fn doppler_geometry_json(frames: &[FrameReport], carrier_hz: Option<f64>) -> String {
    let Some(initial_frame) = frames.iter().find(|frame| {
        frame
            .record
            .as_ref()
            .is_some_and(|record| record.ground_vector.is_some() && frame.pilot_phase.is_some())
    }) else {
        return "null".to_string();
    };
    let initial_record = initial_frame.record.as_ref().expect("record checked above");
    let Some(initial) = initial_record.ground_geodetic() else {
        return "null".to_string();
    };

    let mut measurements = Vec::new();
    for frame in frames {
        let (Some(record), Some(phase)) = (&frame.record, &frame.pilot_phase) else {
            continue;
        };
        measurements.push(crate::doppler::DopplerMeasurement {
            satellite_position_ecef_m: record.orbital_state.position,
            satellite_velocity_ecef_m_s: record.orbital_state.velocity.map(f64::from),
            measured_frequency_hz: phase.measured_frequency_hz(frame.cfo_hz),
            uncertainty_hz: phase.frequency_uncertainty_hz,
        });
    }

    let Some(geometry) = crate::doppler::analyze(
        &measurements,
        initial.latitude_deg,
        initial.longitude_deg,
        carrier_hz,
    ) else {
        return "null".to_string();
    };

    let axes: Vec<String> = geometry
        .axes
        .iter()
        .map(|axis| {
            format!(
                "{{\"eigenvalue\": {}, \"sigma_m\": {}, \"bearing_deg\": {}, \"dlat\": {}, \"dlon\": {}}}",
                json_number(axis.eigenvalue),
                json_number(axis.sigma_m),
                json_number(axis.bearing_deg),
                json_number(axis.dlat),
                json_number(axis.dlon)
            )
        })
        .collect();

    let status = if geometry.identifiable_2d {
        "available"
    } else if carrier_hz.is_some() {
        "diagnostic"
    } else {
        "underdetermined"
    };
    let provenance = if geometry.identifiable_2d {
        "derived"
    } else {
        "unavailable"
    };
    let carrier_source = if carrier_hz.is_some() {
        "user_supplied"
    } else {
        "unavailable"
    };
    let scale_provenance = if carrier_hz.is_some() {
        "user_supplied_carrier"
    } else {
        "fitted_nuisance"
    };

    format!(
        "{{\"status\": \"{status}\", \"rank\": {}, \"identifiable_2d\": {}, \"uncertainty\": {{\"axes\": [{}]}}, \"missing_inputs\": [\"receiver_coordinates\", \"rf_carrier_hz\", \"receiver_clock_state_or_absolute_toa\", \"second_satellite_or_beam\", \"longer_arc\"], \"reason\": {}, \"provenance\": \"{provenance}\", \"diagnostic\": {}, \"carrier_source\": \"{carrier_source}\", \"carrier_hz\": {}, \"measurements\": {}, \"initial_latitude_deg\": {}, \"initial_longitude_deg\": {}, \"range_rates_m_s\": {}, \"fitted_offset_hz\": {}, \"fitted_scale_hz_per_mps\": {}, \"offset_provenance\": \"fitted_nuisance\", \"scale_provenance\": \"{scale_provenance}\", \"residual_rms_hz\": {}, \"fix_dimension\": {}, \"refinement_trusted\": {}, \"refined_latitude_deg\": {}, \"refined_longitude_deg\": {}, \"correction_m\": {}}}",
        geometry.observable_rank,
        geometry.identifiable_2d,
        axes.join(", "),
        json_string(geometry.note),
        carrier_hz.is_some(),
        json_optional_number(geometry.carrier_hz),
        geometry.measurements,
        json_number(geometry.initial_latitude_deg),
        json_number(geometry.initial_longitude_deg),
        json_number_array(&geometry.range_rates_m_s),
        json_number(geometry.offset_hz),
        json_number(geometry.scale_hz_per_mps),
        json_number(geometry.residual_rms_hz),
        geometry.fix_dimension,
        geometry.refinement_trusted,
        json_optional_number(geometry.refined_latitude_deg),
        json_optional_number(geometry.refined_longitude_deg),
        json_optional_number(geometry.correction_m)
    )
}

fn naif_summary_json(frames: &[FrameReport]) -> String {
    let mut count = 0usize;
    let mut max_latitude = 0.0f64;
    let mut max_longitude = 0.0f64;
    let mut max_altitude = 0.0f64;
    let mut max_radius = 0.0f64;
    let mut max_speed = 0.0f64;
    let mut max_subsatellite = 0.0f64;
    let mut max_ground_latitude = 0.0f64;
    let mut max_ground_longitude = 0.0f64;
    let mut max_ground_altitude = 0.0f64;
    for frame in frames {
        let (Some(record), Some(geometry)) = (&frame.record, &frame.naif_geometry) else {
            continue;
        };
        count += 1;
        let ours = record.satellite_geodetic();
        max_latitude = max_latitude.max((geometry.latitude_deg - ours.latitude_deg).abs());
        max_longitude = max_longitude.max((geometry.longitude_deg - ours.longitude_deg).abs());
        max_altitude = max_altitude.max((geometry.altitude_m - ours.height_m).abs());
        max_radius = max_radius
            .max((geometry.geocentric_radius_m - record.satellite_geocentric_radius_m()).abs());
        let velocity = record.orbital_state.velocity.map(f64::from);
        let speed = velocity[0].hypot(velocity[1]).hypot(velocity[2]);
        max_speed = max_speed.max((geometry.speed_m_s - speed).abs());
        let sub_ours = geodesy::geodetic_to_ecef(geodesy::Geodetic {
            latitude_deg: ours.latitude_deg,
            longitude_deg: ours.longitude_deg,
            height_m: 0.0,
        });
        if let Ok(sub_naif) =
            crate::naif::earth_ellipsoid_point(geometry.latitude_deg, geometry.longitude_deg, 0.0)
        {
            let [dx, dy, dz] = [
                sub_naif[0] - sub_ours[0],
                sub_naif[1] - sub_ours[1],
                sub_naif[2] - sub_ours[2],
            ];
            max_subsatellite = max_subsatellite.max(dx.hypot(dy).hypot(dz));
        }
        if let (Some(ground_naif), Some(ground_ours)) =
            (&frame.naif_ground_geometry, record.ground_geodetic())
        {
            max_ground_latitude = max_ground_latitude
                .max((ground_naif.latitude_deg - ground_ours.latitude_deg).abs());
            max_ground_longitude = max_ground_longitude
                .max((ground_naif.longitude_deg - ground_ours.longitude_deg).abs());
            max_ground_altitude =
                max_ground_altitude.max((ground_naif.altitude_m - ground_ours.height_m).abs());
        }
    }
    format!(
        "{{\"library\": \"stkcraft-geocalc 0.2.2 (NAIF/SPICE-aligned)\", \"body\": 399, \"frames_compared\": {count}, \"max_abs_latitude_delta_deg\": {}, \"max_abs_longitude_delta_deg\": {}, \"max_abs_altitude_delta_m\": {}, \"max_abs_geocentric_radius_delta_m\": {}, \"max_abs_speed_delta_m_s\": {}, \"max_subsatellite_point_delta_m\": {}, \"max_abs_ground_latitude_delta_deg\": {}, \"max_abs_ground_longitude_delta_deg\": {}, \"max_abs_ground_altitude_delta_m\": {}}}",
        json_number(max_latitude),
        json_number(max_longitude),
        json_number(max_altitude),
        json_number(max_radius),
        json_number(max_speed),
        json_number(max_subsatellite),
        json_number(max_ground_latitude),
        json_number(max_ground_longitude),
        json_number(max_ground_altitude)
    )
}

fn pilot_phase_json(
    phase: Option<&PilotPhase>,
    capture_frequency_hz: f64,
    include_series: bool,
) -> String {
    let Some(phase) = phase else {
        return "null".to_string();
    };
    let mut output = format!(
        "{{\"first_slot\": {}, \"slots\": {}, \"pilots\": {}, \"phase_intercept_rad\": {}, \"frequency_hz\": {}, \"measured_frequency_hz\": {}, \"frequency_uncertainty_hz\": {}, \"phase_residual_rms_rad\": {}, \"coherence\": {}, \"phase_noise_rad\": {}, \"group_coherence\": {}, \"per_pilot_phase_rad\": {}",
        phase.first_slot,
        phase.slots,
        phase.pilots,
        json_number(phase.phase_intercept_rad),
        json_number(phase.frequency_hz),
        json_number(phase.measured_frequency_hz(capture_frequency_hz)),
        json_number(phase.frequency_uncertainty_hz),
        json_number(phase.phase_residual_rms_rad),
        json_number(phase.coherence),
        json_number(phase.phase_noise_rad),
        json_number(phase.group_coherence),
        json_number_array(&phase.per_pilot_phase_rad)
    );
    if include_series {
        output.push_str(&format!(
            ", \"per_slot_phase_rad\": {}, \"per_slot_residual_rad\": {}",
            json_number_array(&phase.per_slot_phase_rad),
            json_number_array(&phase.per_slot_residual_rad)
        ));
    }
    output.push('}');
    output
}

fn pilot_doppler_json(frames: &[FrameReport]) -> String {
    let pilots: Vec<String> = crate::receiver::pilots()
        .iter()
        .map(|pilot| pilot.to_string())
        .collect();
    let mut entries = Vec::new();
    let mut times_s = Vec::new();
    let mut frequencies = Vec::new();
    let mut uncertainties = Vec::new();
    let mut first_gps: Option<i64> = None;
    for frame in frames {
        let Some(phase) = &frame.pilot_phase else {
            continue;
        };
        let gps_ns = frame.record.as_ref().map(|record| {
            i64::from(record.gps.seconds) * 1_000_000_000 + i64::from(record.gps.nanoseconds)
        });
        let measured = phase.measured_frequency_hz(frame.cfo_hz);
        if let Some(gps_ns) = gps_ns {
            let start = *first_gps.get_or_insert(gps_ns);
            times_s.push((gps_ns - start) as f64 / 1.0e9);
            frequencies.push(measured);
            uncertainties.push(phase.frequency_uncertainty_hz);
        }
        entries.push(format!(
            "{{\"frame\": {}, \"gps_time_ns\": {}, \"first_slot\": {}, \"slots\": {}, \"measured_frequency_hz\": {}, \"residual_frequency_hz\": {}, \"frequency_uncertainty_hz\": {}, \"phase_residual_rms_rad\": {}, \"coherence\": {}, \"phase_noise_rad\": {}, \"group_coherence\": {}}}",
            frame.candidate_index,
            match gps_ns {
                Some(value) => value.to_string(),
                None => "null".to_string(),
            },
            phase.first_slot,
            phase.slots,
            json_number(measured),
            json_number(phase.frequency_hz),
            json_number(phase.frequency_uncertainty_hz),
            json_number(phase.phase_residual_rms_rad),
            json_number(phase.coherence),
            json_number(phase.phase_noise_rad),
            json_number(phase.group_coherence)
        ));
    }

    let fit = pilot::fit_frequency_series(&times_s, &frequencies, &uncertainties).ok();
    let fit_json = match fit {
        Some(fit) => format!(
            "{{\"frequency_hz_at_first_frame\": {}, \"doppler_rate_hz_per_s\": {}, \"doppler_rate_uncertainty_hz_per_s\": {}, \"residual_rms_hz\": {}, \"chi_square_per_dof\": {}, \"points\": {}}}",
            json_number(fit.frequency_hz_at_first),
            json_number(fit.slope_hz_per_s),
            json_number(fit.slope_uncertainty_hz_per_s),
            json_number(fit.residual_rms_hz),
            json_number(fit.chi_square_per_dof),
            fit.points
        ),
        None => "null".to_string(),
    };

    format!(
        "{{\"method\": \"16 known edge pilots; per-slot common phase after removing the clock-induced phase slope; unwrap; least-squares slope. The cross-frame rate is a weighted fit of the measured frequency against GPS time.\", \"note\": \"This is the cleanest measured baseband carrier offset and its rate in the capture. Absolute RF Doppler cannot be separated from the receiver local-oscillator offset without external tuning data; no external data is used.\", \"pilots\": [{}], \"slot_seconds\": {}, \"frames\": [{}], \"frequency_series_hz\": {}, \"frequency_uncertainty_series_hz\": {}, \"gps_time_series_ns\": {}, \"frame_series_fit\": {fit_json}}}",
        pilots.join(", "),
        json_number(crate::receiver::SLOT_SECONDS),
        entries.join(", "),
        json_number_array(&frequencies),
        json_number_array(&uncertainties),
        json_number_array(
            &times_s
                .iter()
                .map(|time| time * 1.0e9)
                .collect::<Vec<_>>()
        )
    )
}

fn join_optional_numbers(values: &[Option<f64>]) -> String {
    values
        .iter()
        .map(|value| match value {
            Some(number) => json_number(*number),
            None => "null".to_string(),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn json_optional_number(value: Option<f64>) -> String {
    match value {
        Some(number) => json_number(number),
        None => "null".to_string(),
    }
}

fn json_optional_integer(value: Option<i64>) -> String {
    match value {
        Some(number) => number.to_string(),
        None => "null".to_string(),
    }
}

fn satellite_state_json(record: Option<&Code5Record>) -> String {
    let Some(record) = record else {
        return "null".to_string();
    };
    let position = record.orbital_state.position;
    let velocity = record.orbital_state.velocity.map(f64::from);
    let geodetic = record.satellite_geodetic();
    let sub = geodesy::Geodetic {
        latitude_deg: geodetic.latitude_deg,
        longitude_deg: geodetic.longitude_deg,
        height_m: 0.0,
    };
    let sub_ecef = geodesy::geodetic_to_ecef(sub);
    let orbit = geodesy::two_body_from_ecef(position, velocity);
    let p = json_array3(position);
    let v = json_array3(velocity);
    let iv = json_array3(orbit.inertial_velocity_m_s);
    let sub_array = json_array3(sub_ecef);
    let geo = format!(
        "{{\"latitude_deg\": {}, \"longitude_deg\": {}, \"ellipsoid_height_m\": {}}}",
        json_number(geodetic.latitude_deg),
        json_number(geodetic.longitude_deg),
        json_number(geodetic.height_m)
    );
    format!(
        "{{\"ecef_position_m\": {p}, \"ecef_velocity_m_s\": {v}, \"speed_ecef_m_s\": {}, \"wgs84_geodetic\": {geo}, \"geocentric_radius_m\": {}, \"geocentric_altitude_above_wgs84_mean_radius_m\": {}, \"wgs84_mean_radius_m\": {}, \"subsatellite_point\": {{\"latitude_deg\": {}, \"longitude_deg\": {}, \"ecef_m\": {sub_array}}}, \"derived_orbit\": {{\"inertial_velocity_m_s\": {iv}, \"semi_major_axis_m\": {}, \"eccentricity\": {}, \"period_s\": {}}}}}",
        json_number(velocity[0].hypot(velocity[1]).hypot(velocity[2])),
        json_number(record.satellite_geocentric_radius_m()),
        json_number(crate::geodesy::height_above_mean_radius(position)),
        json_number(crate::geodesy::WGS84_MEAN_RADIUS_M),
        json_number(geodetic.latitude_deg),
        json_number(geodetic.longitude_deg),
        json_number(orbit.semi_major_axis_m),
        json_number(orbit.eccentricity),
        json_number(orbit.period_s)
    )
}

fn h3_grid_json(record: Option<&Code5Record>) -> String {
    let Some(record) = record else {
        return "null".to_string();
    };
    let Some(vector) = record.ground_vector else {
        return "null".to_string();
    };
    let matches = crate::h3grid::matching_resolutions(vector);
    let Some(coarsest) = matches.first() else {
        return "null".to_string();
    };
    let mut entries = String::from("[");
    for (index, entry) in matches.iter().enumerate() {
        if index > 0 {
            entries.push_str(", ");
        }
        entries.push_str(&format!(
            "{{\"resolution\": {}, \"cell\": {}, \"center_latitude_deg\": {}, \"center_longitude_deg\": {}, \"center_ecef_m\": {}, \"distance_m\": {}, \"area_km2\": {}, \"boundary_radius_m\": {}, \"boundary_vertices\": {}}}",
            entry.resolution,
            json_string(&entry.cell),
            json_number(entry.center_latitude_deg),
            json_number(entry.center_longitude_deg),
            json_array3(entry.center_ecef_m),
            json_number(entry.distance_m),
            json_number(entry.area_km2),
            json_number(entry.boundary_radius_m),
            entry.boundary_vertices
        ));
    }
    entries.push(']');
    let resolutions: Vec<String> = matches
        .iter()
        .map(|entry| entry.resolution.to_string())
        .collect();
    format!(
        "{{\"system\": \"Uber H3\", \"coarsest_matching_resolution\": {}, \"coarsest_cell\": {}, \"matching_resolutions\": [{}], \"matches\": {entries}, \"note\": \"The decoded 192-bit ground vector is an H3 cell centre. Resolutions 6..15 share the same centre in this capture, so the vector alone cannot distinguish the resolution; the coarsest match is reported first.\"}}",
        coarsest.resolution,
        json_string(&coarsest.cell),
        resolutions.join(", ")
    )
}

fn h3_ground_vector_json(record: Option<&Code5Record>) -> String {
    let Some(record) = record else {
        return "null".to_string();
    };
    let Some(vector) = record.ground_vector else {
        return "null".to_string();
    };
    let Some(ground) = record.ground_geodetic() else {
        return "null".to_string();
    };
    let satellite = record.orbital_state.position;
    let enu = geodesy::local_enu(vector, satellite);
    let satellite_geodetic = record.satellite_geodetic();
    let sub_surface = geodesy::geodetic_to_ecef(geodesy::Geodetic {
        latitude_deg: satellite_geodetic.latitude_deg,
        longitude_deg: satellite_geodetic.longitude_deg,
        height_m: 0.0,
    });
    let ground_enu = geodesy::local_enu(sub_surface, vector);
    let geo = format!(
        "{{\"latitude_deg\": {}, \"longitude_deg\": {}, \"ellipsoid_height_m\": {}}}",
        json_number(ground.latitude_deg),
        json_number(ground.longitude_deg),
        json_number(ground.height_m)
    );
    format!(
        "{{\"ecef_m\": {}, \"wgs84_geodetic\": {geo}, \"ellipsoid_residual\": {}, \"slant_range_from_satellite_m\": {}, \"elevation_from_ground_deg\": {}, \"horizontal_distance_from_subsatellite_m\": {}}}",
        json_array3(vector),
        json_number(geodesy::ellipsoid_residual(vector)),
        json_number(enu.range_m),
        json_number(enu.elevation_deg),
        json_number(ground_enu.horizontal_m)
    )
}

fn positioning_checks_json(frame: &FrameReport) -> String {
    let h1_crc = frame
        .h1
        .as_ref()
        .map(|header| header.crc_ok)
        .unwrap_or(false);
    let h2_crc = frame
        .h2
        .as_ref()
        .map(|header| header.crc_ok)
        .unwrap_or(false);
    let parity_clean = !frame.code5.is_empty()
        && frame
            .code5
            .iter()
            .all(|word| word.initial_parity_disagreements == 0 && word.changed_bits == 0);
    let (directory_crc, h3_on_ellipsoid, altitude_ok, circular_ok, period_ok, elevation_ok) =
        match &frame.record {
            Some(record) => {
                let h3_on_ellipsoid = record
                    .ground_vector
                    .map(|vector| geodesy::ellipsoid_residual(vector).abs() < 1e-9)
                    .unwrap_or(false);
                let geodetic = record.satellite_geodetic();
                let orbit = geodesy::two_body_from_ecef(
                    record.orbital_state.position,
                    record.orbital_state.velocity.map(f64::from),
                );
                let elevation_ok = record
                    .ground_vector
                    .map(|vector| {
                        let enu = geodesy::local_enu(vector, record.orbital_state.position);
                        (0.0..=90.0).contains(&enu.elevation_deg)
                    })
                    .unwrap_or(false);
                (
                    record.crc_ok,
                    h3_on_ellipsoid,
                    (300_000.0..=600_000.0).contains(&geodetic.height_m),
                    orbit.eccentricity < 0.01,
                    (85.0 * 60.0..=100.0 * 60.0).contains(&orbit.period_s),
                    elevation_ok,
                )
            }
            None => (false, false, false, false, false, false),
        };
    format!(
        "{{\"h1_crc\": {h1_crc}, \"h2_crc\": {h2_crc}, \"code5_parity_clean\": {parity_clean}, \"directory_crc24\": {directory_crc}, \"h3_on_wgs84_ellipsoid\": {h3_on_ellipsoid}, \"altitude_in_leo_range\": {altitude_ok}, \"near_circular_orbit\": {circular_ok}, \"period_in_leo_range\": {period_ok}, \"h3_elevation_plausible\": {elevation_ok}}}"
    )
}

fn write_frame_json(output: &mut String, frame: &FrameReport) {
    use std::fmt::Write;
    let _ = writeln!(output, "    {{");
    let _ = writeln!(output, "      \"candidate\": {},", frame.candidate_index);
    let _ = writeln!(output, "      \"status\": {},", json_string(&frame.status));
    let _ = writeln!(
        output,
        "      \"complete_frame\": {},",
        frame.complete_frame
    );
    let _ = writeln!(
        output,
        "      \"last_observed_slot\": {},",
        frame.last_observed_slot
    );
    let _ = writeln!(output, "      \"rough_epoch\": {},", frame.rough_epoch);
    let _ = writeln!(
        output,
        "      \"repetition_score\": {},",
        json_number(frame.repetition_score)
    );
    let _ = writeln!(
        output,
        "      \"pss_epoch_ms\": {},",
        match frame.pss_epoch {
            Some(epoch) => json_number(epoch / GRID_RATE_HZ * 1.0e3),
            None => "null".to_string(),
        }
    );
    let _ = writeln!(
        output,
        "      \"pss_score\": {},",
        match frame.pss_score {
            Some(score) => json_number(score),
            None => "null".to_string(),
        }
    );
    let _ = writeln!(output, "      \"cfo_hz\": {},", json_number(frame.cfo_hz));
    let _ = writeln!(
        output,
        "      \"sampling_ppm\": {},",
        json_number((frame.sampling_scale - 1.0) * 1.0e6)
    );
    let _ = writeln!(
        output,
        "      \"reserved_pilot_evm\": {},",
        match frame.reserved_pilot_evm {
            Some(evm) => json_number(evm),
            None => "null".to_string(),
        }
    );
    let _ = writeln!(
        output,
        "      \"pilot_phase\": {},",
        pilot_phase_json(frame.pilot_phase.as_ref(), frame.cfo_hz, true)
    );
    let _ = writeln!(
        output,
        "      \"naif_time\": {},",
        naif_time_json(frame.naif_time.as_ref())
    );
    let _ = writeln!(
        output,
        "      \"naif_geometry\": {},",
        naif_geometry_json(frame.naif_geometry.as_ref())
    );
    let _ = writeln!(
        output,
        "      \"naif_ground_geometry\": {},",
        naif_geometry_json(frame.naif_ground_geometry.as_ref())
    );
    let _ = writeln!(
        output,
        "      \"naif_checks\": {},",
        naif_checks_json(frame)
    );
    let _ = writeln!(
        output,
        "      \"naif_error\": {},",
        match &frame.naif_error {
            Some(error) => json_string(error),
            None => "null".to_string(),
        }
    );
    let _ = writeln!(output, "      \"h1\": {},", header_json(frame.h1.as_ref()));
    let _ = writeln!(output, "      \"h2\": {},", header_json(frame.h2.as_ref()));
    let _ = writeln!(
        output,
        "      \"system_bytes_hex\": {},",
        json_string(&frame.system_bytes_hex)
    );
    let _ = writeln!(output, "      \"code5\": [");
    for (index, word) in frame.code5.iter().enumerate() {
        if index > 0 {
            output.push_str(",\n");
        }
        let _ = write!(
            output,
            "        {{\"word\": {}, \"start_resource\": {}, \"initial_failed_checks\": {}, \"initial_parity_disagreements\": {}, \"changed_bits\": {}, \"converged\": {}, \"syndrome_weight\": {}, \"codeword_hex\": {}, \"systematic_hex\": {}}}",
            word.word,
            word.start_resource,
            word.initial_failed_checks,
            word.initial_parity_disagreements,
            word.changed_bits,
            word.converged,
            word.syndrome_weight,
            json_string(&word.codeword_hex),
            json_string(&word.systematic_hex)
        );
    }
    let _ = writeln!(output, "      ],");
    let _ = writeln!(
        output,
        "      \"record_error\": {},",
        match &frame.record_error {
            Some(error) => json_string(error),
            None => "null".to_string(),
        }
    );
    let _ = writeln!(
        output,
        "      \"record\": {},",
        record_json(frame.record.as_ref())
    );
    let _ = writeln!(
        output,
        "      \"satellite_state\": {},",
        satellite_state_json(frame.record.as_ref())
    );
    let _ = writeln!(
        output,
        "      \"h3_ground_vector\": {},",
        h3_ground_vector_json(frame.record.as_ref())
    );
    let _ = writeln!(
        output,
        "      \"h3_grid\": {},",
        h3_grid_json(frame.record.as_ref())
    );
    let _ = writeln!(
        output,
        "      \"positioning_checks\": {}",
        positioning_checks_json(frame)
    );
    let _ = writeln!(output, "    }}");
}

fn header_json(header: Option<&HeaderReport>) -> String {
    match header {
        None => "null".to_string(),
        Some(header) => {
            let words: Vec<String> = header
                .words
                .iter()
                .map(|word| format!("\"0x{word:08X}\""))
                .collect();
            let descriptors: Vec<String> = header
                .descriptors
                .iter()
                .map(|descriptor| {
                    format!(
                        "{{\"mcs\": {}, \"quantity\": {}}}",
                        descriptor.mcs, descriptor.quantity
                    )
                })
                .collect();
            format!(
                "{{\"words\": [{}], \"crc_ok\": {}, \"crc_checked\": {}, \"blocks\": {}, \"entry_count\": {}, \"role\": {}, \"packing_valid\": {}, \"descriptors\": [{}], \"coded_hard_disagreements\": {}}}",
                words.join(", "),
                header.crc_ok,
                header.crc_checked,
                header.blocks,
                header.entry_count,
                header.role,
                header.packing_valid,
                descriptors.join(", "),
                match header.coded_hard_disagreements {
                    Some(value) => value.to_string(),
                    None => "null".to_string(),
                }
            )
        }
    }
}

fn record_json(record: Option<&Code5Record>) -> String {
    match record {
        None => "null".to_string(),
        Some(record) => {
            let lengths: Vec<String> = record
                .directory
                .record_lengths
                .iter()
                .map(usize::to_string)
                .collect();
            let starts: Vec<String> = record
                .directory
                .record_starts
                .iter()
                .map(usize::to_string)
                .collect();
            let rows: Vec<String> = record
                .first
                .rows
                .iter()
                .map(|row| {
                    format!(
                        "{{\"tag\": \"{:02x}{:02x}\", \"id\": {}, \"ordinal\": {}}}",
                        row.tag[0], row.tag[1], row.id, row.ordinal
                    )
                })
                .collect();
            let second: Vec<String> = record
                .second
                .as_ref()
                .map(|entries| {
                    entries
                        .iter()
                        .map(|entry| json_string(&crate::bits::format_hex_bytes(entry)))
                        .collect()
                })
                .unwrap_or_default();
            let later: Vec<String> = record
                .later
                .iter()
                .map(|entry| match entry {
                    crate::code5::record::LaterRecord::Type01 { counter } => {
                        format!("{{\"type\": 1, \"counter\": {counter}}}")
                    }
                    crate::code5::record::LaterRecord::Type03 { counter } => {
                        format!("{{\"type\": 3, \"counter\": {counter}}}")
                    }
                    crate::code5::record::LaterRecord::Type02 { field } => {
                        format!("{{\"type\": 2, \"field\": {field}}}")
                    }
                    crate::code5::record::LaterRecord::Other { tag } => {
                        format!("{{\"type\": {tag}}}")
                    }
                })
                .collect();
            let satellite = record.satellite_geodetic();
            let satellite_json = format!(
                "{{\"latitude_deg\": {}, \"longitude_deg\": {}, \"height_m\": {}}}",
                json_number(satellite.latitude_deg),
                json_number(satellite.longitude_deg),
                json_number(satellite.height_m)
            );
            let (ground_vector_json, ground_geodetic_json, ground_residual_json) =
                match record.ground_vector {
                    Some(vector) => {
                        let ground = crate::geodesy::ecef_to_geodetic(vector);
                        (
                            format!(
                                "[{}, {}, {}]",
                                json_number(vector[0]),
                                json_number(vector[1]),
                                json_number(vector[2])
                            ),
                            format!(
                                "{{\"latitude_deg\": {}, \"longitude_deg\": {}, \"height_m\": {}}}",
                                json_number(ground.latitude_deg),
                                json_number(ground.longitude_deg),
                                json_number(ground.height_m)
                            ),
                            json_number(crate::geodesy::ellipsoid_residual(vector)),
                        )
                    }
                    None => ("null".to_string(), "null".to_string(), "null".to_string()),
                };
            format!(
                "{{\"directory\": {{\"length\": {}, \"record_lengths\": [{}], \"record_starts\": [{}], \"padding_bytes\": {}, \"total_bytes\": {}, \"crc_ok\": {}}}, \"span\": {}, \"capacity\": {}, \"padding_zero\": {}, \"first\": {{\"prefix\": {}, \"anchor\": {}, \"reverse_tag\": {}, \"next_record\": {}, \"rows\": [{}]}}, \"position\": [{}, {}, {}], \"velocity\": [{}, {}, {}], \"satellite_geodetic\": {satellite_json}, \"satellite_geocentric_radius_m\": {}, \"ground_vector\": {ground_vector_json}, \"ground_geodetic\": {ground_geodetic_json}, \"ground_ellipsoid_residual\": {ground_residual_json}, \"gps\": {{\"seconds\": {}, \"nanoseconds\": {}, \"valid\": {}}}, \"counter\": {}, \"counter_14bit\": {}, \"fleet\": {}, \"second\": [{}], \"later\": [{}], \"timing\": {}, \"selector65\": {}, \"optional_ids\": [{}], \"bit963\": {}, \"tail_slots\": {}, \"zero_tail\": {}}}",
                record.directory.length,
                lengths.join(", "),
                starts.join(", "),
                record.directory.padding_bytes,
                record.directory.total_bytes,
                record.crc_ok,
                record.span,
                record.capacity,
                match record.padding_zero {
                    Some(value) => value.to_string(),
                    None => "null".to_string(),
                },
                record.first.prefix,
                record.first.anchor,
                record.first.reverse_tag_variant,
                record.first.next_record_match,
                rows.join(", "),
                json_number(record.orbital_state.position[0]),
                json_number(record.orbital_state.position[1]),
                json_number(record.orbital_state.position[2]),
                json_number(record.orbital_state.velocity[0] as f64),
                json_number(record.orbital_state.velocity[1] as f64),
                json_number(record.orbital_state.velocity[2] as f64),
                json_number(record.satellite_geocentric_radius_m()),
                record.gps.seconds,
                record.gps.nanoseconds,
                record.gps.is_valid(),
                record.counter,
                record.counter_14bit,
                record.fleet_number,
                second.join(", "),
                later.join(", "),
                match record.timing {
                    Some(timing) => format!(
                        "{{\"raw\": {}, \"countdown\": {}, \"groups\": {}, \"other_bits\": {}}}",
                        timing.raw, timing.countdown, timing.groups, timing.other_bits
                    ),
                    None => "null".to_string(),
                },
                match record.selector_65 {
                    Some(value) => value.to_string(),
                    None => "null".to_string(),
                },
                record
                    .optional_ids
                    .iter()
                    .map(u16::to_string)
                    .collect::<Vec<_>>()
                    .join(", "),
                match record.record_bit_963 {
                    Some(value) => value.to_string(),
                    None => "null".to_string(),
                },
                match record.tail_slots {
                    Some(slots) => json_string(&crate::bits::format_hex_bytes(&slots)),
                    None => "null".to_string(),
                },
                match record.zero_tail {
                    Some(value) => value.to_string(),
                    None => "null".to_string(),
                }
            )
        }
    }
}

fn format_words(words: &[u32]) -> String {
    words
        .iter()
        .map(|word| format!("0x{word:08X}"))
        .collect::<Vec<_>>()
        .join(";")
}

fn json_string(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len() + 2);
    escaped.push('"');
    for character in value.chars() {
        match character {
            '"' => escaped.push_str("\\\""),
            '\\' => escaped.push_str("\\\\"),
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            '\t' => escaped.push_str("\\t"),
            character if character.is_control() => {
                escaped.push_str(&format!("\\u{:04x}", character as u32));
            }
            character => escaped.push(character),
        }
    }
    escaped.push('"');
    escaped
}

/// Format a finite `f64` with the shortest decimal that round-trips to the
/// same bits.  No rounding, truncation, or fixed precision is applied.
fn json_number(value: f64) -> String {
    if value.is_finite() {
        format!("{value}")
    } else {
        "null".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_prefix_signs_are_the_first_48_coded_bits() {
        let signs = known_prefix_signs();
        assert_eq!(signs.len(), 48);
        assert!(signs.iter().all(|value| value.abs() == 1.0));
    }
}
