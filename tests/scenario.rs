//! Scenario geometry limits.
//!
//! The OCM fixtures are synthetic grammar inputs, not measurements.  They test
//! that the scenario code uses printed epochs only, refuses to convert
//! undeclared units, and never turns geometric rank into a centimetre claim.

use starlink_downlink::ephemeris::ocm::parse_ocm;
use starlink_downlink::scenario::{evaluate, OcmInput, Receiver, ScenarioOptions};

fn synthetic_ocm(object: &str, epoch: &str, position_km: [f64; 3]) -> OcmInput {
    let text = format!(
        "\
CCSDS_OCM_VERS = 3.0
META_START
OBJECT_NAME = {object}
OBJECT_DESIGNATOR = 99999
TIME_SYSTEM = UTC
START_TIME = {epoch}
STOP_TIME = {epoch}
META_STOP

TRAJ_START
CENTER_NAME = EARTH
TRAJ_REF_FRAME = ITRF2000
TRAJ_TYPE = CARTPV
TRAJ_UNITS = [km,km,km,km/s,km/s,km/s]
{epoch} {x} {y} {z} 0 0 0
TRAJ_STOP

COV_START
COV_REF_FRAME = ITRF2000
COV_TYPE = CARTPV
COV_ORDERING = LTM
COV_UNITS = [km,km,km,km/s,km/s,km/s]
{epoch} 1e-6 0 1e-6 0 0 1e-6 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0
COV_STOP
",
        x = position_km[0],
        y = position_km[1],
        z = position_km[2],
    );
    OcmInput {
        source: format!("{object}.txt"),
        ocm: parse_ocm(&text).unwrap(),
    }
}

fn receiver() -> Receiver {
    Receiver::new(0.0, 0.0, 0.0).unwrap()
}

#[test]
fn receiver_rejects_out_of_range_coordinates() {
    assert!(Receiver::new(91.0, 0.0, 0.0).is_err());
    assert!(Receiver::new(0.0, 181.0, 0.0).is_err());
    assert!(Receiver::new(0.0, 0.0, f64::NAN).is_err());
}

#[test]
fn single_satellite_is_underdetermined_and_not_centimetre() {
    let input = synthetic_ocm(
        "STARLINK-99999",
        "2026-11-27T15:03:42.000000Z",
        [7000.0, 0.0, 2000.0],
    );
    let report = evaluate(&[input], receiver(), ScenarioOptions::default()).unwrap();

    assert_eq!(report.status, "underdetermined");
    assert_eq!(report.theoretical.loaded_satellites, 1);
    assert_eq!(report.theoretical.common_epochs, 1);
    assert_eq!(report.theoretical.max_visible_loaded_set, 1);
    assert_eq!(report.theoretical.best_design_rank, 1);
    assert_eq!(report.theoretical.epochs_with_rank_4, 0);

    let epoch = &report.epochs[0];
    assert!(epoch.visible_count == 1);
    assert_eq!(epoch.design_rank, 1);
    assert!(!epoch.identifiable_3d);
    assert!(epoch.gdop.is_none());
    assert_eq!(epoch.visible_satellites, vec!["STARLINK-99999"]);

    assert_eq!(report.centimeter.status, "unavailable");
    assert_eq!(report.centimeter.min_satellites, None);
    assert_eq!(report.centimeter.rank, None);
    assert!(!report.centimeter.identifiable_2d);
    assert!(report
        .missing_inputs
        .contains(&"carrier_phase_observations"));
    assert_eq!(report.capture.simultaneous_reception, "unavailable");
    assert_eq!(report.theoretical.pseudorange_3d_clock_min_satellites, 4);
}

#[test]
fn covariance_is_matched_only_at_the_identical_epoch() {
    let input = synthetic_ocm(
        "STARLINK-99999",
        "2026-11-27T15:03:42.000000Z",
        [7000.0, 0.0, 2000.0],
    );
    let report = evaluate(&[input], receiver(), ScenarioOptions::default()).unwrap();
    let epoch = &report.epochs[0];
    assert_eq!(epoch.orbit_sigma_max_m, Some(1.0));
    assert_eq!(report.theoretical.orbit_sigma_max_m, Some(1.0));
    assert_eq!(epoch.epoch_raw, "2026-11-27T15:03:42.000000Z");
}

#[test]
fn different_ocm_grids_are_not_merged_without_interpolation() {
    let first = synthetic_ocm(
        "STARLINK-1",
        "2026-11-27T15:03:42.000000Z",
        [7000.0, 0.0, 2000.0],
    );
    let second = synthetic_ocm(
        "STARLINK-2",
        "2026-11-27T15:04:42.000000Z",
        [0.0, 7000.0, 2000.0],
    );
    let report = evaluate(&[first, second], receiver(), ScenarioOptions::default()).unwrap();

    assert_eq!(report.theoretical.loaded_satellites, 2);
    assert_eq!(report.theoretical.common_epochs, 2);
    assert_eq!(report.theoretical.multi_satellite_epochs, 0);
    assert_eq!(report.theoretical.max_visible_loaded_set, 1);
    assert!(report.epochs.iter().all(|epoch| epoch.visible_count <= 1));
    assert!(report.epochs.iter().all(|epoch| epoch.satellite_count == 1));
}

#[test]
fn identical_epochs_group_and_four_satellites_give_theoretical_rank_four() {
    let epoch = "2026-11-27T15:03:42.000000Z";
    let inputs = vec![
        synthetic_ocm("STARLINK-1", epoch, [7000.0, 0.0, 0.0]),
        synthetic_ocm("STARLINK-2", epoch, [7000.0, 5000.0, 0.0]),
        synthetic_ocm("STARLINK-3", epoch, [7000.0, 0.0, 5000.0]),
        synthetic_ocm("STARLINK-4", epoch, [7000.0, -5000.0, 5000.0]),
    ];
    let report = evaluate(&inputs, receiver(), ScenarioOptions::default()).unwrap();

    assert_eq!(report.theoretical.loaded_satellites, 4);
    assert_eq!(report.theoretical.common_epochs, 1);
    assert_eq!(report.theoretical.multi_satellite_epochs, 1);
    assert_eq!(report.theoretical.max_visible_loaded_set, 4);
    assert_eq!(report.epochs[0].satellite_count, 4);
    assert_eq!(report.theoretical.best_design_rank, 4);
    assert_eq!(report.theoretical.epochs_with_rank_4, 1);
    assert!(report.theoretical.best_gdop.is_some_and(f64::is_finite));

    // Even with theoretical rank four, the centimetre claim stays unavailable.
    assert_eq!(report.centimeter.status, "unavailable");
    assert_eq!(report.centimeter.min_satellites, None);
}

#[test]
fn undeclared_units_are_not_converted() {
    let text = "\
CCSDS_OCM_VERS = 3.0
META_START
OBJECT_NAME = STARLINK-99999
TIME_SYSTEM = UTC
META_STOP
TRAJ_START
TRAJ_REF_FRAME = ITRF2000
TRAJ_TYPE = CARTPV
TRAJ_UNITS = [m,m,m,m/s,m/s,m/s]
2026-11-27T15:03:42.000000Z 7000000 0 2000000 0 0 0
TRAJ_STOP
";
    let input = OcmInput {
        source: "synthetic.txt".to_string(),
        ocm: parse_ocm(text).unwrap(),
    };
    let report = evaluate(&[input], receiver(), ScenarioOptions::default()).unwrap();
    assert_eq!(report.theoretical.loaded_satellites, 0);
    assert_eq!(report.status, "unavailable");
    assert_eq!(report.unusable.len(), 1);
    assert!(report.unusable[0].reason.contains("TRAJ_UNITS"));
}

#[test]
fn elevation_mask_is_validated() {
    let input = synthetic_ocm(
        "STARLINK-99999",
        "2026-11-27T15:03:42.000000Z",
        [7000.0, 0.0, 2000.0],
    );
    let error = evaluate(
        &[input],
        receiver(),
        ScenarioOptions {
            elevation_mask_deg: 91.0,
        },
    )
    .unwrap_err();
    assert!(format!("{error}").contains("elevation mask"));
}
