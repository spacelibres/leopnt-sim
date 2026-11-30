//! Structural signal planning limits.

use starlink_downlink::scenario::{SatelliteTrack, TrackEpoch};
use starlink_downlink::simulation::{plan_from_epoch, CaptureStructure};

fn track() -> SatelliteTrack {
    SatelliteTrack {
        source: "synthetic.txt".to_string(),
        object_name: Some("STARLINK-99999".to_string()),
        object_designator: Some("99999".to_string()),
        ref_frame: Some("ITRF2000".to_string()),
        epochs: vec![],
    }
}

fn epoch() -> TrackEpoch {
    TrackEpoch {
        epoch_raw: "2026-11-27T15:03:42.000000Z".to_string(),
        unix_ns: Some(1_795_791_822_000_000_000),
        et_seconds: None,
        position_ecef_m: [7_000_000.0, 0.0, 2_000_000.0],
        velocity_ecef_m_s: [0.0, 0.0, 0.0],
        elevation_deg: 45.0,
        azimuth_deg: Some(90.0),
        range_m: 1_000_000.0,
        range_rate_m_s: -1000.0,
        visible: true,
        orbit_position_sigma_m: None,
        covariance_epoch_raw: None,
    }
}

#[test]
fn capture_structure_matches_the_receiver_constants() {
    let structure = CaptureStructure::published();
    structure.validate().unwrap();
    assert_eq!(structure.sample_rate_hz, 250_000_000);
    assert_eq!(structure.complex_samples, 12_500_000);
    assert_eq!(structure.fft_size, 1024);
    assert_eq!(structure.cyclic_prefix, 32);
    assert_eq!(structure.non_pilot_total, 301_200);
    assert_eq!(structure.complete_frames(), 37);
    assert!(structure.has_partial_frame());
}

#[test]
fn plan_uses_the_ocm_anchor_and_labels_the_model() {
    let plan = plan_from_epoch(&track(), &epoch(), None, Some(3)).unwrap();
    assert_eq!(plan.frames.len(), 3);
    assert_eq!(plan.satellite_id, "STARLINK-99999");
    assert_eq!(plan.anchor_epoch_raw, "2026-11-27T15:03:42.000000Z");
    assert_eq!(plan.frames[0].range_m, Some(1_000_000.0));
    assert_eq!(plan.frames[0].time_offset_s, 0.0);
    assert_eq!(plan.frames[1].range_m, None);
    assert!(plan.frames[1].range_rate_m_s.is_none() && plan.frames[1].geometric_delay_s.is_none());
    assert_eq!(
        plan.frames[0].geometric_delay_s,
        Some(1_000_000.0 / starlink_downlink::doppler::SPEED_OF_LIGHT_M_S)
    );
    assert_eq!(plan.frames[0].doppler_hz, None);
    assert_eq!(plan.provenance, "derived");
    assert_eq!(plan.frames[0].provenance, "derived");
}

#[test]
fn carrier_doppler_is_diagnostic_and_sign_checked() {
    let plan = plan_from_epoch(&track(), &epoch(), Some(11_000_000_000.0), Some(1)).unwrap();
    let expected = 11_000_000_000.0 * 1000.0 / starlink_downlink::doppler::SPEED_OF_LIGHT_M_S;
    let doppler = plan.frames[0].doppler_hz.unwrap();
    assert!((doppler - expected).abs() < 1.0e-9);
    assert!(doppler > 0.0);
}

#[test]
fn invalid_carrier_is_rejected() {
    assert!(plan_from_epoch(&track(), &epoch(), Some(10_000_000_000.0), Some(1)).is_err());
    assert!(plan_from_epoch(&track(), &epoch(), Some(0.0), Some(1)).is_err());
    assert!(plan_from_epoch(&track(), &epoch(), Some(-1.0), Some(1)).is_err());
    assert!(plan_from_epoch(&track(), &epoch(), Some(f64::NAN), Some(1)).is_err());
}

#[test]
fn raw_iq_and_demodulation_are_reported_unavailable() {
    let plan = plan_from_epoch(&track(), &epoch(), None, Some(1)).unwrap();
    assert_eq!(plan.receiver_feasibility.status, "unavailable");
    assert!(plan.receiver_feasibility.structure_compatible);
    assert!(!plan.receiver_feasibility.raw_iq_available);
    assert!(plan.missing_inputs.contains(&"ofdm_modulator"));
    assert!(plan.missing_inputs.contains(&"receiver_frontend"));
    assert_eq!(plan.receiver_feasibility.provenance, "unavailable");
}

#[test]
fn frame_limit_cannot_exceed_the_capture() {
    let plan = plan_from_epoch(&track(), &epoch(), None, Some(10_000)).unwrap();
    assert_eq!(plan.frames.len(), 37);
}
