//! OCM and manifest parser limits.
//!
//! The OCM fixtures below are synthetic parser inputs, not measurements and
//! not Starlink products.  They exist to exercise the grammar, the derived
//! covariance expansion, and the unavailable paths.  No number here is
//! presented as a real orbit.

use starlink_downlink::ephemeris::manifest::{
    duplicate_satellites, extract_satellite_id, parse_manifest, unique_entries,
};
use starlink_downlink::ephemeris::ocm::{parse_ocm, ManeuverTime};

const SYNTHETIC_OCM: &str = "\
CCSDS_OCM_VERS = 3.0
COMMENT TIME_LAST_OBSERVATION_GPS_NS = 1479827128640012636
CREATION_DATE = 2026-11-27T15:08:29.454991Z
ORIGINATOR = SYNTHETIC
MESSAGE_ID = STARLINK-99999_1

META_START
OBJECT_NAME = STARLINK-99999
OBJECT_DESIGNATOR = 99999
TIME_SYSTEM = UTC
EPOCH_TZERO = 2026-11-27T15:03:42.000000Z
START_TIME = 2026-11-27T15:03:42.000000Z
STOP_TIME = 2026-11-27T15:04:42.000000Z
META_STOP

TRAJ_START
CENTER_NAME = EARTH
TRAJ_REF_FRAME = ITRF2000
TRAJ_TYPE = CARTPV
TRAJ_UNITS = [km,km,km,km/s,km/s,km/s]
2026-11-27T15:03:42.000000Z 1.0 2.0 3.0 4.0 5.0 6.0
2026-11-27T15:04:42.000000Z 1.1 2.1 3.1 4.1 5.1 6.1
TRAJ_STOP

COV_START
COV_REF_FRAME = ITRF2000
COV_TYPE = CARTPV
COV_ORDERING = LTM
COV_UNITS = [km,km,km,km/s,km/s,km/s]
2026-11-27T15:03:42.000000Z 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21
COV_STOP

MAN_START
MAN_ID = 0
MAN_BASIS = PLANNED
MAN_REF_FRAME = NTW_ROTATING
MAN_COMPOSITION = TIME_ABSOLUTE, MAN_DURA, ACC_X, ACC_Y, ACC_Z
MAN_UNITS = [n/a, s, km/s**2, km/s**2, km/s**2]
2026-11-27T16:37:52.521686Z 106.33852 0.0 3.0736337716029256e-07 -0.0
MAN_STOP
";

#[test]
fn parses_synthetic_ocm_end_to_end() {
    let ocm = parse_ocm(SYNTHETIC_OCM).unwrap();
    assert_eq!(ocm.version, "3.0");
    assert_eq!(ocm.message_id(), Some("STARLINK-99999_1"));
    assert_eq!(ocm.object_name(), Some("STARLINK-99999"));
    assert_eq!(ocm.object_designator(), Some("99999"));
    assert_eq!(ocm.time_system(), Some("UTC"));
    assert_eq!(
        ocm.comment_value("TIME_LAST_OBSERVATION_GPS_NS"),
        Some("1479827128640012636")
    );

    assert_eq!(ocm.trajectories.len(), 1);
    let trajectory = &ocm.trajectories[0];
    assert_eq!(trajectory.ref_frame.as_deref(), Some("ITRF2000"));
    assert_eq!(trajectory.trajectory_type.as_deref(), Some("CARTPV"));
    assert_eq!(trajectory.states.len(), 2);
    assert_eq!(trajectory.states[0].position_km, Some([1.0, 2.0, 3.0]));
    assert_eq!(trajectory.states[0].velocity_km_s, Some([4.0, 5.0, 6.0]));
    assert_eq!(
        trajectory.states[0].epoch.unix_ns,
        Some(1_795_791_822_000_000_000)
    );
    assert!(trajectory.states[0]
        .epoch
        .et_seconds
        .is_some_and(f64::is_finite));

    assert_eq!(ocm.covariances.len(), 1);
    let covariance = &ocm.covariances[0];
    assert_eq!(covariance.ordering.as_deref(), Some("LTM"));
    let matrix = covariance.epochs[0].matrix.expect("LTM matrix");
    assert_eq!(matrix[0][0], 1.0);
    assert_eq!(matrix[1][0], 2.0);
    assert_eq!(matrix[0][1], 2.0);
    assert_eq!(matrix[1][1], 3.0);
    assert_eq!(matrix[2][0], 4.0);
    assert_eq!(matrix[5][5], 21.0);

    assert_eq!(ocm.maneuvers.len(), 1);
    let record = &ocm.maneuvers[0].records[0];
    assert!(matches!(record.time, ManeuverTime::Utc(_)));
    assert_eq!(record.values.len(), 4);
    assert_eq!(record.values[0], 106.33852);
}

#[test]
fn missing_meta_stays_none_and_is_not_defaulted() {
    let text = "\
CCSDS_OCM_VERS = 3.0
TRAJ_START
TRAJ_TYPE = CARTPV
TRAJ_UNITS = [km,km,km,km/s,km/s,km/s]
2026-11-27T15:03:42.000000Z 1 2 3 4 5 6
TRAJ_STOP
";
    let ocm = parse_ocm(text).unwrap();
    assert!(ocm.meta.is_none());
    assert_eq!(ocm.object_name(), None);
    assert_eq!(ocm.time_system(), None);
    assert_eq!(ocm.epoch_tzero(), None);
    assert_eq!(ocm.start_time(), None);
    assert_eq!(ocm.stop_time(), None);
    assert!(ocm.covariances.is_empty());
    assert!(ocm.maneuvers.is_empty());
    assert_eq!(ocm.trajectories[0].states.len(), 1);
}

#[test]
fn non_cartpv_state_keeps_values_but_claims_no_position() {
    let text = "\
CCSDS_OCM_VERS = 3.0
TRAJ_START
TRAJ_TYPE = AD
TRAJ_UNITS = [km,km,km,km/s,km/s,km/s]
2026-11-27T15:03:42.000000Z 1 2 3 4 5 6
TRAJ_STOP
";
    let ocm = parse_ocm(text).unwrap();
    let state = &ocm.trajectories[0].states[0];
    assert_eq!(state.values, vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
    assert_eq!(state.position_km, None);
    assert_eq!(state.velocity_km_s, None);
}

#[test]
fn cartpv_with_wrong_component_count_is_rejected() {
    let text = "\
CCSDS_OCM_VERS = 3.0
TRAJ_START
TRAJ_TYPE = CARTPV
2026-11-27T15:03:42.000000Z 1 2 3 4 5
TRAJ_STOP
";
    let error = parse_ocm(text).unwrap_err();
    assert!(format!("{error}").contains("expected 6"));
}

#[test]
fn missing_version_is_rejected() {
    let text = "\
TRAJ_START
TRAJ_TYPE = CARTPV
2026-11-27T15:03:42.000000Z 1 2 3 4 5 6
TRAJ_STOP
";
    let error = parse_ocm(text).unwrap_err();
    assert!(format!("{error}").contains("CCSDS_OCM_VERS"));
}

#[test]
fn non_utc_time_system_is_rejected_instead_of_reinterpreted() {
    let text = "\
CCSDS_OCM_VERS = 3.0
META_START
TIME_SYSTEM = TAI
META_STOP
";
    let error = parse_ocm(text).unwrap_err();
    assert!(format!("{error}").contains("TAI"));
}

#[test]
fn epoch_fraction_is_exact_in_nanoseconds() {
    let text = "\
CCSDS_OCM_VERS = 3.0
TRAJ_START
TRAJ_TYPE = CARTPV
2026-11-27T15:03:42.123456Z 1 2 3 4 5 6
TRAJ_STOP
";
    let ocm = parse_ocm(text).unwrap();
    assert_eq!(
        ocm.trajectories[0].states[0].epoch.unix_ns,
        Some(1_795_791_822_123_456_000)
    );
}

#[test]
fn nanosecond_overflow_of_fraction_is_rejected() {
    let text = "\
CCSDS_OCM_VERS = 3.0
TRAJ_START
TRAJ_TYPE = CARTPV
2026-11-27T15:03:42.1234567890Z 1 2 3 4 5 6
TRAJ_STOP
";
    let error = parse_ocm(text).unwrap_err();
    assert!(format!("{error}").contains("fractional digits"));
}

#[test]
fn manifest_extracts_the_token_without_normalising_it() {
    let text = "\
MEME_100005_STARLINK-38122_3311003_Operational_1480068240_UNCLASSIFIED.txt
MEME_100001_STARLINK-00007_3311003_Operational_1480068240_UNCLASSIFIED.txt
";
    let entries = parse_manifest(text).unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].satellite_id, "STARLINK-38122");
    assert_eq!(entries[1].satellite_id, "STARLINK-00007");
    assert_eq!(
        entries[0].ocm_url(),
        "https://starlink.com/public-files/ephemerides/STARLINK-38122.txt"
    );
    assert_eq!(
        extract_satellite_id("prefix STARLINK-42 suffix"),
        Some("STARLINK-42")
    );
}

#[test]
fn manifest_rejects_a_line_without_a_satellite() {
    let text = "MEME_100005_UNCLASSIFIED.txt\n";
    let error = parse_manifest(text).unwrap_err();
    assert!(format!("{error}").contains("STARLINK-"));
}

#[test]
fn manifest_rejects_a_line_with_two_different_satellites() {
    let text = "MEME_1_STARLINK-1_2_STARLINK-2.txt\n";
    let error = parse_manifest(text).unwrap_err();
    assert!(format!("{error}").contains("more than one satellite"));
}

#[test]
fn manifest_rejects_a_token_followed_by_letters() {
    let text = "MEME_STARLINK-12abc_UNCLASSIFIED.txt\n";
    let error = parse_manifest(text).unwrap_err();
    assert!(format!("{error}").contains("STARLINK-"));
}

#[test]
fn full_covariance_must_be_symmetric() {
    let text = "\
CCSDS_OCM_VERS = 3.0
COV_START
COV_TYPE = CARTPV
COV_ORDERING = FULL
2026-11-27T15:03:42.000000Z 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36
COV_STOP
";
    let error = parse_ocm(text).unwrap_err();
    assert!(format!("{error}").contains("not symmetric"));
}

#[test]
fn manifest_duplicates_are_reported_and_can_be_removed() {
    let text = "\
MEME_1_STARLINK-1.txt
MEME_2_STARLINK-1.txt
MEME_3_STARLINK-2.txt
";
    let entries = parse_manifest(text).unwrap();
    assert_eq!(duplicate_satellites(&entries), vec!["STARLINK-1"]);
    let unique = unique_entries(entries);
    assert_eq!(unique.len(), 2);
    assert_eq!(unique[0].satellite_id, "STARLINK-1");
    assert_eq!(unique[1].satellite_id, "STARLINK-2");
}
