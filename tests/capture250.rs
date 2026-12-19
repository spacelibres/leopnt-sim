//! End-to-end verification on the published 250 MS/s capture.
//!
//! The test is ignored by default because it reads the 50 MB raw file and
//! resamples it.  Run it explicitly:
//!
//! ```text
//! cargo test --release --test capture250 -- --ignored --nocapture
//! ```

use std::path::Path;

use starlink_downlink::iq;
use starlink_downlink::receiver::capture::{CaptureOptions, CaptureReport};

#[test]
#[ignore = "reads the 50 MB capture and resamples it; run explicitly"]
fn decodes_the_complete_250ms_capture() {
    let path = Path::new("data/Starlink_Downlink_IQ_250MSps.bin");
    let report = CaptureReport::run_file(path.to_str().unwrap(), &CaptureOptions::default())
        .expect("the explicitly requested capture test requires the published IQ file");
    assert_eq!(report.source_samples, iq::COMPLEX_SAMPLES);
    assert_eq!(
        report.source_sha256.as_deref(),
        Some(
            include_str!("../data/SHA256SUMS")
                .split_whitespace()
                .next()
                .unwrap()
        )
    );
    assert_eq!(report.candidates.len(), 10);
    assert_eq!(report.complete_frames, 9);
    assert_eq!(report.h1_crc_count, 10);
    assert_eq!(report.h2_crc_count, 10);
    assert_eq!(report.code5_words, 38);
    assert_eq!(report.code5_clean_words, 38);
    assert_eq!(report.code5_converged, 38);
    assert_eq!(report.code5_changed_bits, 0);
    assert_eq!(report.parsed_records, 10);
    assert!(report.candidates.iter().all(|f| f.cancellation.is_none()));

    let raw = std::fs::read(path).unwrap();
    let start = std::time::Instant::now();
    let tracking = starlink_downlink::receiver::tracking::track(raw.as_slice()).unwrap();
    let elapsed = start.elapsed();
    assert_eq!(tracking.source_samples, iq::COMPLEX_SAMPLES as u64);
    assert_eq!(tracking.acquisition_searches, 1);
    assert_eq!(tracking.predicted_searches, 37);
    assert_eq!(tracking.predicted_searches_without_verified_match, 28);
    assert_eq!(tracking.drops_to_acquisition, 0);
    assert_eq!(tracking.packets.len(), report.parsed_records);
    let mut max_delta_ns = 0.0f64;
    for (tracked, original) in tracking.packets.iter().zip(&report.candidates) {
        let record = original.record.as_ref().unwrap();
        assert_eq!(tracked.fleet_number, record.fleet_number);
        assert_eq!(tracked.counter, record.counter);
        assert_eq!(Some(tracked.gps_ns), record.gps.total_nanoseconds());
        let mut allocation: Vec<u8> = original
            .h1
            .as_ref()
            .unwrap()
            .words
            .iter()
            .flat_map(|w| w.to_be_bytes())
            .collect();
        for word in &original.code5 {
            allocation
                .extend(starlink_downlink::bits::parse_hex_bytes(&word.codeword_hex).unwrap());
        }
        assert_eq!(
            Some(&tracked.allocation_sha256),
            starlink_downlink::bits::sha256_hex(&allocation).as_ref()
        );
        let original_raw = original.pss_epoch.unwrap() * 25.0 / 48.0;
        let delta_ns = (tracked.pss_sample_offset - original_raw).abs() * 4.0;
        max_delta_ns = max_delta_ns.max(delta_ns);
        assert!(delta_ns < 0.01, "timing changed by {delta_ns} ns");
        assert!(
            (tracked.input_available_through_sample_exclusive as f64) > tracked.pss_sample_offset
        );
    }
    eprintln!(
        "Tracking elapsed {:.3} ms, maximum PSS difference {:.9} ns",
        elapsed.as_secs_f64() * 1_000.0,
        max_delta_ns
    );

    let start = std::time::Instant::now();
    let reuse = starlink_downlink::receiver::tracking::track_reusing(raw.as_slice()).unwrap();
    eprintln!(
        "Reuse elapsed {:.3} ms, reused {}, full retries {}",
        start.elapsed().as_secs_f64() * 1000.,
        reuse.reused_pilot_packets,
        reuse.full_pilot_retries
    );
    assert_eq!(reuse.source_samples, tracking.source_samples);
    assert_eq!(reuse.predicted_searches, tracking.predicted_searches);
    assert_eq!(reuse.packets.len(), tracking.packets.len());
    assert!(reuse.reused_pilot_packets > 0);
    for (observed, original) in reuse.packets.iter().zip(&tracking.packets) {
        assert_eq!(observed.allocation_sha256, original.allocation_sha256);
        assert_eq!(observed.gps_ns, original.gps_ns);
        assert!(4.0 * (observed.pss_sample_offset - original.pss_sample_offset).abs() < 0.01);
        assert!(
            observed.input_available_through_sample_exclusive
                <= original.input_available_through_sample_exclusive
        );
        if let Some(counter) = observed.reused_pilot_counter {
            let earlier = reuse.packets.iter().find(|p| p.counter == counter).unwrap();
            assert!(earlier.reused_pilot_counter.is_none());
            let age_samples = observed.pss_sample_offset - earlier.pss_sample_offset;
            assert!(age_samples > 0.0 && age_samples <= 16e-3 * 250e6 + 256.0);
        }
    }

    let independent = starlink_downlink::receiver::tracking::track_fleets(raw.as_slice()).unwrap();
    assert_eq!(independent.packets.len(), tracking.packets.len());
    assert_eq!(independent.source_samples, tracking.source_samples);
    assert_eq!(independent.drops_to_acquisition, 0);
    for (observed, original) in independent.packets.iter().zip(&tracking.packets) {
        assert_eq!(observed.allocation_sha256, original.allocation_sha256);
        assert_eq!(observed.gps_ns, original.gps_ns);
        assert!(4.0 * (observed.pss_sample_offset - original.pss_sample_offset).abs() < 0.01);
    }

    // Digital test of a frequency step (e.g. a receiver retune) across the
    // second known burst. The cold path must recover the valid allocation.
    let mut shifted = raw.clone();
    for (n, sample) in shifted[1_785_000 * 4..2_100_000 * 4]
        .chunks_exact_mut(4)
        .enumerate()
    {
        let (sin, cos) = (std::f64::consts::TAU * 225_000.0 / 250e6 * n as f64).sin_cos();
        let re = f64::from(i16::from_le_bytes([sample[0], sample[1]]));
        let im = f64::from(i16::from_le_bytes([sample[2], sample[3]]));
        sample[..2].copy_from_slice(&((re * cos - im * sin).round() as i16).to_le_bytes());
        sample[2..].copy_from_slice(&((re * sin + im * cos).round() as i16).to_le_bytes());
    }
    let refitted =
        starlink_downlink::receiver::tracking::track_reusing(shifted.as_slice()).unwrap();
    assert!(refitted.full_pilot_retries > 0);
    let changed = refitted
        .packets
        .iter()
        .find(|p| p.counter == tracking.packets[1].counter)
        .unwrap();
    assert!(changed.reused_pilot_counter.is_none());
    assert_eq!(
        changed.allocation_sha256,
        tracking.packets[1].allocation_sha256
    );

    // Digital dropout made from the same recording. Leave the first two
    // receptions intact, then erase a span longer than the hold time.
    let mut dropout = raw;
    dropout[2_200_000 * 4..8_000_000 * 4].fill(0);
    let after_dropout = starlink_downlink::receiver::tracking::track(dropout.as_slice()).unwrap();
    assert_eq!(after_dropout.drops_to_acquisition, 1);
    assert_eq!(
        after_dropout
            .packets
            .iter()
            .map(|p| (p.counter, p.source))
            .collect::<Vec<_>>(),
        vec![
            (6942, "acquisition"),
            (6947, "tracked"),
            (6967, "acquisition"),
            (6971, "tracked"),
            (6975, "tracked"),
            (6979, "tracked")
        ]
    );

    let first = &report.candidates[0];
    assert!(first.complete_frame);
    assert_eq!(
        first.h1.as_ref().expect("first header").words,
        vec![0x3048_A020, 0x0000_00AD]
    );
    assert_eq!(
        first.h2.as_ref().expect("second header").words,
        vec![0x342A_9C80, 0x042E_4062, 0x900E_2800, 0xAAD8_000D]
    );
    assert_eq!(first.code5.len(), 4);
    assert!(first
        .code5
        .iter()
        .all(|word| word.initial_parity_disagreements == 0 && word.changed_bits == 0));
    assert_eq!(
        &first.code5[0].systematic_hex[..42],
        "180001f00f360a1000ff60150001f00f260f803ef0"
    );
    assert_eq!(first.code5[0].codeword_hex.len(), 512);
    assert_eq!(first.system_bytes_hex.len(), 1024);

    let record = first.record.as_ref().expect("parsed record");
    assert!(record.crc_ok);
    assert_eq!(record.directory.length, 24);
    assert_eq!(record.directory.record_lengths, vec![163, 21, 242]);
    assert_eq!(record.fleet_number, 31848);
    assert_eq!(record.counter, 6942);
    assert_eq!(record.gps.seconds, 1_421_546_979);
    assert_eq!(record.gps.nanoseconds, 258_466_222);
    assert!(record.gps.is_valid());

    let satellite = record.satellite_geodetic();
    assert!((satellite.latitude_deg - 31.796_160_154_832).abs() < 1e-9);
    assert!((satellite.longitude_deg + 94.787_924_897_207).abs() < 1e-9);
    assert!((satellite.height_m - 445_702.235_828_212).abs() < 1e-3);
    assert!((record.satellite_geocentric_radius_m() - 6_817_936.428).abs() < 1e-3);

    let vector = record.ground_vector.expect("H3 ground vector");
    assert!((vector[0] + 731_363.086_574_207_6).abs() < 1e-6);
    assert!((vector[1] + 5_463_857.085_782_833).abs() < 1e-6);
    assert!((vector[2] - 3_197_359.344_471_972).abs() < 1e-6);
    let ground = record.ground_geodetic().expect("ground geodetic");
    assert!((ground.latitude_deg - 30.281_491_407_582).abs() < 1e-9);
    assert!((ground.longitude_deg + 97.623_993_083_531).abs() < 1e-9);
    assert!(ground.height_m.abs() < 1e-6);
    assert!(starlink_downlink::geodesy::ellipsoid_residual(vector).abs() < 1e-12);

    let h3_matches = starlink_downlink::h3grid::matching_resolutions(vector);
    assert_eq!(h3_matches.len(), 10);
    assert_eq!(h3_matches[0].resolution, 6);
    assert_eq!(h3_matches[0].cell, "86489e227ffffff");
    assert!(h3_matches.iter().all(|entry| entry.distance_m < 1e-3));

    let summary = report.to_summary_json();
    let parsed: serde_json::Value = serde_json::from_str(&summary).unwrap();
    assert_eq!(parsed["reception"]["distinct_decoded_fleet_count"], 1);
    assert_eq!(
        parsed["counter_analysis"]["nominal_frame_periods"][0],
        4.99993275
    );
    assert!(parsed["frames"][0]["counter"]["nominal_frame_periods"].is_null());
    assert_eq!(
        parsed["reception"]["decoded_fleet_numbers"],
        serde_json::json!([31848])
    );
    assert!(parsed["reception"]["actual_simultaneously_received_count"].is_null());
    assert!(summary.contains("\"message_id\": \"STARLINK-31848\""));
    assert!(summary.contains("\"utc\": \"2025-01-22T02:09:21.258466222Z\""));
    assert!(summary.contains("\"cell\": \"86489e227ffffff\""));
    assert!(summary.contains("\"geocentric_altitude_above_wgs84_mean_radius_m\""));
    assert!(summary.contains("\"wgs84_mean_radius_m\": 6371008.771415059"));
    assert!(summary.contains(
        "\"first_frame_geocentric_altitude_above_wgs84_mean_radius_m\": 446927.65611192025"
    ));
    let height_change = parsed["satellite"]["height"]["change_m"].as_f64().unwrap();
    assert!((height_change - 0.314_220_914_617_180_8).abs() < 1e-6);
    assert!(summary.contains("\"x\": -484515.443773689"));
    assert!(!summary.contains("6371000 "));
    assert!(summary.contains("\"deltas\": [5, 4, 4, 4, 4, 4, 4, 4, 4]"));
    assert!(summary.contains("\"delta_histogram\": {\"4\": 8, \"5\": 1}"));
    assert!(summary.contains("\"mean_count_rate_hz\": 750.0"));
    assert!(summary.contains("\"value\": 6942"));
    assert!(summary.contains("\"pilot_doppler\""));
    assert!(summary.contains("\"method\": \"16 known edge pilots"));
    assert!(summary.contains("\"coherence\": 0.9988"));
    assert!(summary.contains("\"frequency_uncertainty_hz\": 1.17"));
    assert!(summary.contains("\"doppler_rate_hz_per_s\": -2568.64"));
    assert!(summary.contains("\"chi_square_per_dof\": 16.55"));
    assert!(summary.contains("\"time_calibration\""));
    assert!(summary.contains("stkcraft-time 0.2.1"));
    assert!(summary.contains("stkcraft-geocalc 0.2.2"));
    assert!(summary.contains("\"tai_minus_utc_seconds\": 37"));
    assert!(summary.contains("\"gps_minus_utc_seconds\": 18"));
    assert!(summary.contains("\"et_tdb_seconds_past_j2000\": 790783830.4429954"));
    assert!(summary.contains("\"naif_checks\""));
    assert!(summary.contains("\"max_abs_ground_altitude_delta_m\": 0"));
    assert!(summary.contains("\"localization\""));
    assert!(summary.contains("\"exact_receiver_position_recoverable\": false"));
    assert!(summary.contains("\"beam_center_is_receiver\": false"));
    let coarsest_area = parsed["localization"]["coarsest_cell"]["area_km2"].as_f64().unwrap();
    assert!((coarsest_area - 41.214_341_510_049_42).abs() < 1e-9);
    assert!(summary.contains("\"doppler_geometry\""));
    assert!(summary.contains("\"status\": \"underdetermined\""));
    assert!(summary.contains("\"rank\": 0"));
    assert!(summary.contains("\"identifiable_2d\": false"));
    assert!(summary.contains("\"fix_dimension\": 0"));
    assert!(summary.contains("\"scale_provenance\": \"fitted_nuisance\""));
    assert!(summary.contains("\"data_status\""));
    assert!(summary.contains("\"no_fabrication\": true"));

    let full = report.to_json();
    let compact: serde_json::Value = serde_json::from_str(&summary).unwrap();
    let detailed: serde_json::Value = serde_json::from_str(&full).unwrap();
    let geometry = &compact["doppler_geometry"];
    assert_eq!(geometry, &detailed["doppler_geometry"]);
    assert_eq!(geometry["rank"], 0);
    assert_eq!(geometry["diagnostic"], false);
    assert_eq!(geometry["carrier_source"], "unavailable");
    for key in [
        "carrier_hz",
        "condition_number",
        "refined_latitude_deg",
        "refined_longitude_deg",
        "correction_m",
    ] {
        assert!(geometry.get(key).unwrap().is_null(), "{key}");
    }
    let beam = &compact["frames"][0]["h3_beam_center"];
    assert!(beam["matching_cells"].as_array().unwrap().len() > 1);
    assert!(beam.get("cell").unwrap().is_null() && beam.get("resolution").unwrap().is_null());
    assert!(detailed["positioning_summary"]
        .get("h3_resolution")
        .unwrap()
        .is_null());
    assert_eq!(
        compact["pilot_doppler"]["gps_time_series_ns"][0],
        compact["pilot_doppler"]["frames"][0]["gps_time_ns"]
    );
    assert_eq!(compact["source_sha256"], detailed["source_sha256"]);
    assert!(full.contains("\"per_slot_phase_rad\""));
    assert!(full.contains("\"per_slot_residual_rad\""));
    assert!(full.contains("\"per_pilot_phase_rad\""));
    assert!(full.contains("\"pilot_doppler\""));
    assert!(full.contains("\"naif_time\""));
    assert!(full.contains("\"naif_geometry\""));
    assert!(full.contains("\"naif_ground_geometry\""));
    assert!(full.contains("\"time_calibration\""));
    assert!(full.contains("\"naif_summary\""));
    assert!(full.contains("\"localization\""));
    assert!(full.contains("\"boundary_radius_m\""));
    assert!(full.contains("\"doppler_geometry\""));

    let measurements: Vec<starlink_downlink::doppler::DopplerMeasurement> = report
        .candidates
        .iter()
        .filter_map(|frame| {
            let record = frame.record.as_ref()?;
            let phase = frame.pilot_phase.as_ref()?;
            Some(starlink_downlink::doppler::DopplerMeasurement {
                satellite_position_ecef_m: record.orbital_state.position,
                satellite_velocity_ecef_m_s: record.orbital_state.velocity.map(f64::from),
                measured_frequency_hz: phase.measured_frequency_hz(frame.cfo_hz),
                uncertainty_hz: phase.frequency_uncertainty_hz,
            })
        })
        .collect();
    let initial = report.candidates[0]
        .record
        .as_ref()
        .unwrap()
        .ground_geodetic()
        .unwrap();
    let geometry = starlink_downlink::doppler::analyze(
        &measurements,
        initial.latitude_deg,
        initial.longitude_deg,
        Some(11.325e9),
    )
    .unwrap();
    assert_eq!(geometry.observable_rank, 1);
    assert!(!geometry.identifiable_2d);
    assert!(!geometry.refinement_trusted);
    // Deliberately break the association in a copy of the reference records.
    // No numerical solve may pool different fleet IDs under a common channel.
    let mut mixed = report;
    mixed.candidates[0].record.as_mut().unwrap().fleet_number ^= 1;
    let result: serde_json::Value = serde_json::from_str(&mixed.to_summary_json()).unwrap();
    assert_eq!(result["reception"]["distinct_decoded_fleet_count"], 2);
    assert!(result["pilot_doppler"]["frame_series_fit"].is_null());
    assert_eq!(result["doppler_geometry"]["status"], "unavailable");
    assert!(result["doppler_geometry"]["fitted_offset_hz"].is_null());
}
