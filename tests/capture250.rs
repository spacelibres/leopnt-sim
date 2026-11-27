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
    if !path.is_file() {
        eprintln!("skipping: {} is not present", path.display());
        return;
    }
    let samples = iq::read_file(path).expect("raw capture");
    assert_eq!(samples.len(), iq::COMPLEX_SAMPLES);

    let report = CaptureReport::run(&samples, &CaptureOptions::default());
    assert_eq!(report.candidates.len(), 10);
    assert_eq!(report.complete_frames, 9);
    assert_eq!(report.h1_crc_count, 10);
    assert_eq!(report.h2_crc_count, 10);
    assert_eq!(report.code5_words, 38);
    assert_eq!(report.code5_clean_words, 38);
    assert_eq!(report.code5_converged, 38);
    assert_eq!(report.code5_changed_bits, 0);
    assert_eq!(report.parsed_records, 10);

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
    assert!(summary.contains("\"message_id\": \"STARLINK-31848\""));
    assert!(summary.contains("\"utc\": \"2025-01-22T02:09:21.258466222Z\""));
    assert!(summary.contains("\"cell\": \"86489e227ffffff\""));
    assert!(summary.contains("\"geocentric_altitude_above_wgs84_mean_radius_m\""));
    assert!(summary.contains("\"wgs84_mean_radius_m\": 6371008.771415059"));
    assert!(summary.contains(
        "\"first_frame_geocentric_altitude_above_wgs84_mean_radius_m\": 446927.65611192025"
    ));
    assert!(summary.contains("\"change_m\": 0.3142209146171808"));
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
    assert!(summary.contains("\"area_km2\": 41.21434151004942"));
    assert!(summary.contains("\"doppler_geometry\""));
    assert!(summary.contains("\"status\": \"underdetermined\""));
    assert!(summary.contains("\"rank\": 0"));
    assert!(summary.contains("\"identifiable_2d\": false"));
    assert!(summary.contains("\"fix_dimension\": 0"));
    assert!(summary.contains("\"scale_provenance\": \"fitted_nuisance\""));
    assert!(summary.contains("\"data_status\""));
    assert!(summary.contains("\"no_fabrication\": true"));

    let full = report.to_json();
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
}
