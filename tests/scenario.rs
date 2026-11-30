//! Scenario geometry limits.
//!
//! The OCM fixtures are synthetic grammar inputs, not measurements.  They test
//! that the scenario code uses printed epochs only, refuses to convert
//! undeclared units, and never turns geometric rank into a centimetre claim.

use starlink_downlink::ephemeris::ocm::parse_ocm;
use starlink_downlink::scenario::{evaluate, OcmInput, Receiver, ScenarioOptions};

fn synthetic_ocm(object: &str, epoch: &str, position_km: [f64; 3]) -> OcmInput {
    OcmInput {
        source: format!("{object}.txt"),
        ocm: parse_ocm(&synthetic_ocm_text(object, epoch, position_km)).unwrap(),
    }
}

fn synthetic_ocm_text(object: &str, epoch: &str, position_km: [f64; 3]) -> String {
    format!(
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
    )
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
    assert_eq!(report.theoretical.common_epochs, Some(1));
    assert_eq!(report.theoretical.max_visible_loaded_set, Some(1));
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
    assert_eq!(report.centimeter.rank, Some(0));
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
    assert_eq!(report.theoretical.any_object_epochs, 2);
    assert_eq!(report.theoretical.common_epochs, Some(0));
    assert_eq!(report.theoretical.multi_satellite_epochs, 0);
    assert_eq!(report.theoretical.max_visible_loaded_set, None);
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
    assert_eq!(report.theoretical.common_epochs, Some(1));
    assert_eq!(report.theoretical.multi_satellite_epochs, 1);
    assert_eq!(report.theoretical.max_visible_loaded_set, Some(4));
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

#[test]
fn invalid_position_variance_is_unavailable() {
    let text = synthetic_ocm_text(
        "STARLINK-99999",
        "2026-11-27T15:03:42.000000Z",
        [7000.0, 0.0, 2000.0],
    )
    .replace(" 1e-6 0 1e-6", " -1e-6 0 1e-6");
    let report = evaluate(
        &[OcmInput {
            source: "synthetic.txt".into(),
            ocm: parse_ocm(&text).unwrap(),
        }],
        receiver(),
        ScenarioOptions::default(),
    )
    .unwrap();
    assert!(report.tracks[0].epochs[0].orbit_position_sigma_m.is_none());
    assert!(report.theoretical.orbit_sigma_max_m.is_none());
}

#[test]
fn simulate_cli_keeps_theoretical_and_observed_rank_distinct() {
    let text = synthetic_ocm_text(
        "STARLINK-99999",
        "2026-11-27T15:03:42.000000Z",
        [7000.0, 0.0, 2000.0],
    );
    let path =
        std::env::temp_dir().join(format!("leopnt-sim-rank-test-{}.ocm", std::process::id()));
    std::fs::write(&path, text).unwrap();
    let result = std::process::Command::new(env!("CARGO_BIN_EXE_starlink-simulate"))
        .arg("--ocm")
        .arg(&path)
        .args(["--lat", "0", "--lon", "0", "--alt", "0", "--json"])
        .output()
        .unwrap();
    std::fs::remove_file(path).unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let plan: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(plan["theoretical_geometry"]["best_design_rank"], 1);
    assert_eq!(plan["localization"]["rank"], 0);
    assert_eq!(plan["localization"]["status"], "unavailable");
    assert!(plan["localization"].get("position").unwrap().is_null());
    assert!(!plan["centimeter_localization"]["missing_inputs"]
        .as_array()
        .unwrap()
        .is_empty());
}

mod flight_receiver {
    use super::{receiver, synthetic_ocm};
    use serde_json::{json, Value};
    use starlink_downlink::simulation::flight::{evaluate, Antenna, Flight};

    // Algebraic test vectors only. They do not describe an aircraft or RF capture.
    const UTC: &str = "2026-11-27T15:03:42Z";
    fn pose() -> Value {
        json!({"utc":UTC, "antenna_position_ecef_m":receiver().ecef_m(),
               "antenna_velocity_ecef_m_s":[2,0,0], "position_covariance_ecef_m2":[[4,0,0],[0,1,0],[0,0,1]],
               "body_from_ecef_wxyz":[1,0,0,0], "antenna_from_body_wxyz":[1,0,0,0]})
    }
    fn flight(rows: Vec<Value>) -> Flight {
        serde_json::from_value(
            json!({"schema":"leopnt-flight/v1","source":"algebra test fixture",
            "source_kind":"telemetry","frame":"ITRF2000","samples":rows}),
        )
        .unwrap()
    }
    fn antenna() -> Antenna {
        serde_json::from_value(json!({"schema":"leopnt-antenna/v1","source":"algebra test fixture",
            "source_kind":"calibration","receiver_threshold_dbm":-210,"receiver_threshold_source":"test fixture",
            "cells":[{"utc":UTC,"frequency_hz":11000000000u64,"azimuth_deg":[0,15],"elevation_deg":[-5,5],"gain_bounds_dbi":[0,3]}],
            "links":[{"utc":UTC,"object_name":"TEST","frequency_hz":11000000000u64,"source":"link test fixture","provenance":"measured","eirp_towards_receiver_dbm":0,"additional_loss_db":0}]})).unwrap()
    }

    #[test]
    fn geometry_uses_relative_velocity_and_projects_covariance() {
        let input = synthetic_ocm("TEST", "2026-11-27T15:03:42.000000Z", [7000., 0., 0.]);
        let report = evaluate(&[input], &flight(vec![pose()]), Some(&antenna()), 0.).unwrap();
        let epoch = &report["epochs"][0];
        let sat = &epoch["satellites"][0];
        assert_eq!(epoch["geometrically_visible_loaded_count"], 1);
        assert_eq!(epoch["nominal_link_eligible_loaded_count"], 1);
        assert_eq!(sat["range_rate_m_s"], -2.);
        assert_eq!(sat["rx_position_range_sigma_m"], 2.);
        let r = sat["range_m"].as_f64().unwrap();
        assert_eq!(sat["los_cov_from_rx_position"][0][0], 0.);
        assert!(
            (sat["los_cov_from_rx_position"][1][1].as_f64().unwrap() * r * r - 1.).abs() < 1e-12
        );
        assert_eq!(sat["position_ecef_m"], json!([7_000_000.0, 0.0, 0.0]));
        assert!(sat["los_cov_from_attitude"].is_null());
        assert_eq!(sat["los_antenna_xyz"], json!([1., 0., 0.]));
        assert_eq!(
            report["field_provenance"]["pose_and_covariance"],
            "measured"
        );
        assert!(report["actual_simultaneously_received_count"].is_null());
        assert_eq!(report["localization"]["rank"], 0);
        assert!(report["localization"]["position"].is_null());
    }

    #[test]
    fn body_and_mount_quaternions_compose_and_change_antenna_coverage() {
        // 90 degree yaw takes +X to +Y; a mount roll then takes +Y to +Z.
        let h = std::f64::consts::FRAC_1_SQRT_2;
        let mut p = pose();
        p["body_from_ecef_wxyz"] = json!([h, 0, 0, h]);
        p["antenna_from_body_wxyz"] = json!([h, h, 0, 0]);
        let input = synthetic_ocm("TEST", UTC, [7000., 0., 0.]);
        let report = evaluate(&[input], &flight(vec![p]), Some(&antenna()), 0.).unwrap();
        let e = &report["epochs"][0];
        let dir = &e["satellites"][0]["los_antenna_xyz"];
        for (i, expected) in [0., 0., 1.].iter().enumerate() {
            assert!((dir[i].as_f64().unwrap() - expected).abs() < 1e-14);
        }
        assert_eq!(e["geometrically_visible_loaded_count"], 1);
        assert!(e["nominal_link_eligible_loaded_count"].is_null());
    }

    #[test]
    fn absent_pose_components_clock_match_and_partial_catalogue_stay_unavailable() {
        let mut p = pose();
        for field in [
            "antenna_velocity_ecef_m_s",
            "position_covariance_ecef_m2",
            "body_from_ecef_wxyz",
        ] {
            p[field] = Value::Null;
        }
        let inputs = [
            synthetic_ocm("A", UTC, [7000., 0., 0.]),
            synthetic_ocm("B", "2026-11-27T15:03:42.000000001Z", [7000., 0., 0.]),
        ];
        let r = evaluate(&inputs, &flight(vec![p]), None, 0.).unwrap();
        let e = &r["epochs"][0];
        assert_eq!(e["satellites"].as_array().unwrap().len(), 1);
        for field in [
            "los_antenna_xyz",
            "range_rate_m_s",
            "rx_position_range_sigma_m",
            "frequency_hz",
            "received_power_bounds_dbm",
        ] {
            assert!(e["satellites"][0].get(field).unwrap().is_null(), "{field}");
        }
        assert!(e["geometrically_visible_loaded_count"].is_null());
        assert!(e["nominal_link_eligible_loaded_count"].is_null());
        let empty = evaluate(&inputs, &flight(vec![]), None, 0.).unwrap();
        assert_eq!(empty["geometry_status"], "unavailable");
        let mut p = pose();
        p["antenna_position_ecef_m"] = Value::Null;
        let r = evaluate(&inputs, &flight(vec![p]), None, 0.).unwrap();
        assert_eq!(r["geometry_status"], "unavailable");
        assert!(r["epochs"][0]["geometrically_visible_loaded_count"].is_null());
        assert!(r["epochs"][0]["satellites"].as_array().unwrap().is_empty());
    }
    #[test]
    fn link_threshold_gain_coverage_and_loss_have_independent_missing_paths() {
        let inputs = [synthetic_ocm("TEST", UTC, [7000., 0., 0.])];
        let f = flight(vec![pose()]);
        let mut a = antenna();
        let count = |a: &Antenna| {
            evaluate(&inputs, &f, Some(a), 0.).unwrap()["epochs"][0]
                ["nominal_link_eligible_loaded_count"]
                .clone()
        };
        a.receiver_threshold_dbm = Some(0.);
        assert_eq!(count(&a), 0);
        let r = evaluate(&inputs, &f, Some(&a), 0.).unwrap();
        let power = &r["epochs"][0]["satellites"][0]["received_power_bounds_dbm"];
        a.receiver_threshold_dbm =
            Some((power[0].as_f64().unwrap() + power[1].as_f64().unwrap()) / 2.);
        assert!(count(&a).is_null());
        a.receiver_threshold_dbm = Some(-210.);
        a.cells[0].utc = Some("2026-11-27T15:03:43Z".into());
        assert!(count(&a).is_null());
        a.cells[0].utc = None;
        a.links[0].additional_loss_db = None;
        assert!(count(&a).is_null());
        a.links[0].frequency_hz = 1;
        assert!(evaluate(&inputs, &f, Some(&a), 0.).is_err());
    }
    #[test]
    fn small_angle_uncertainty_is_projected_in_antenna_axes() {
        let mut p = pose();
        p["attitude_covariance_antenna_rad2"] = json!([[1, 0, 0], [0, 2, 0], [0, 0, 3]]);
        let inputs = [synthetic_ocm("TEST", UTC, [7000., 0., 0.])];
        let r = evaluate(&inputs, &flight(vec![p]), None, 0.).unwrap();
        let sat = &r["epochs"][0]["satellites"][0];
        assert_eq!(
            sat["los_cov_from_attitude"],
            json!([[0., 0., 0.], [0., 3., 0.], [0., 0., 2.]])
        );
        let mut a = antenna();
        a.receiver_threshold_source = None;
        assert!(evaluate(&inputs, &flight(vec![pose()]), Some(&a), 0.).is_err());
    }

    // Algebraic covariance checks. The hardware and RF fields in these fixtures
    // do not describe a measured airframe or an actual flight.
    #[test]
    fn cross_covariance_changes_the_pointing_contour_at_the_same_nominal_pose() {
        let inputs = [synthetic_ocm("TEST", UTC, [7000., 0., 0.])];
        let r = 7e6 - receiver().ecef_m()[0];
        let mut a = antenna();
        a.cells[0].azimuth_deg = [8.8, 25.0];
        let mut p = pose();
        let yaw = 10f64.to_radians() / 2.0;
        p["antenna_from_body_wxyz"] = json!([yaw.cos(), 0, 0, yaw.sin()]);
        p["position_covariance_ecef_m2"] =
            json!([[0, 0, 0], [0, (r * 0.01).powi(2), 0], [0, 0, 0]]);
        p["attitude_covariance_antenna_rad2"] =
            json!([[0, 0, 0], [0, 0, 0], [0, 0, 0.02f64.powi(2)]]);
        for rho in [-0.5, 0., 0.5] {
            p["position_attitude_cross_covariance_m_rad"] =
                json!([[0, 0, 0], [0, 0, rho * r * 0.01 * 0.02], [0, 0, 0]]);
            let out = evaluate(&inputs, &flight(vec![p.clone()]), Some(&a), 0.).unwrap();
            let sat = &out["epochs"][0]["satellites"][0];
            let var = sat["pointing_az_el_cov_rad2"][0][0].as_f64().unwrap();
            assert!((var - (0.0005 - 0.0004 * rho)).abs() < 1e-15);
            assert_eq!(
                sat["nominal_gain_cell_contains_linearized_1sigma"],
                rho > 0.
            );
            assert_eq!(sat["passes_nominal_link_model"], true);
            assert!(out["actual_simultaneously_received_count"].is_null());
        }
        p["position_attitude_cross_covariance_m_rad"] = Value::Null;
        let out = evaluate(&inputs, &flight(vec![p]), Some(&a), 0.).unwrap();
        let sat = &out["epochs"][0]["satellites"][0];
        for key in [
            "los_cov_from_receiver_pose",
            "pointing_az_el_cov_rad2",
            "nominal_gain_cell_contains_linearized_1sigma",
        ] {
            assert!(sat.get(key).unwrap().is_null());
        }
        assert!(sat["los_cov_from_attitude"].is_array());
    }

    #[test]
    fn pole_and_pattern_seam_preserve_the_direction_information_that_exists() {
        let inputs = [synthetic_ocm("TEST", UTC, [7000., 0., 0.])];
        let mut a = antenna();
        a.cells[0].azimuth_deg = [345., 360.];
        let mut p = pose();
        p["position_covariance_ecef_m2"] = serde_json::to_value([[0.; 3]; 3]).unwrap();
        p["attitude_covariance_antenna_rad2"] = serde_json::to_value([[0.; 3]; 3]).unwrap();
        p["position_attitude_cross_covariance_m_rad"] = serde_json::to_value([[0.; 3]; 3]).unwrap();
        p["antenna_from_body_wxyz"] = json!([1, 0, 0, -1e-20]);
        let out = evaluate(&inputs, &flight(vec![p.clone()]), Some(&a), 0.).unwrap();
        let sat = &out["epochs"][0]["satellites"][0];
        assert_eq!(sat["passes_nominal_link_model"], true);
        assert_eq!(sat["nominal_gain_cell_contains_linearized_1sigma"], true);
        a.cells[0].azimuth_deg = [0., 360.];
        a.cells[0].elevation_deg = [-90., 90.];
        let t = std::f64::consts::FRAC_1_SQRT_2;
        p["antenna_from_body_wxyz"] = json!([t, 0, -t, 0]);
        let out = evaluate(&inputs, &flight(vec![p]), Some(&a), 0.).unwrap();
        let sat = &out["epochs"][0]["satellites"][0];
        assert!(sat["los_cov_from_receiver_pose"].is_array());
        assert!(sat.get("pointing_az_el_cov_rad2").unwrap().is_null());
        assert!(sat
            .get("nominal_gain_cell_contains_linearized_1sigma")
            .unwrap()
            .is_null());
        assert_eq!(sat["passes_nominal_link_model"], true);
    }

    #[test]
    fn exact_zero_marginal_determines_cross_terms_but_missing_marginal_does_not() {
        let inputs = [synthetic_ocm("TEST", UTC, [7000., 0., 0.])];
        let mut p = pose();
        p["attitude_covariance_antenna_rad2"] = serde_json::to_value([[0.; 3]; 3]).unwrap();
        let r = evaluate(&inputs, &flight(vec![p.clone()]), None, 0.).unwrap();
        let e = &r["epochs"][0];
        assert_eq!(
            e["cross_covariance_basis"],
            "derived_zero_from_zero_marginal"
        );
        assert!(e["position_attitude_cross_covariance_m_rad"].is_null());
        assert!(e["satellites"][0]["pointing_az_el_cov_rad2"].is_array());
        assert!(e["satellites"][0]
            .get("nominal_gain_cell_contains_linearized_1sigma")
            .unwrap()
            .is_null());
        p["attitude_covariance_antenna_rad2"] = Value::Null;
        let r = evaluate(&inputs, &flight(vec![p.clone()]), None, 0.).unwrap();
        assert!(r["epochs"][0]["satellites"][0]["los_cov_from_receiver_pose"].is_null());
        p["position_covariance_ecef_m2"] = serde_json::to_value([[0.; 3]; 3]).unwrap();
        p["position_attitude_cross_covariance_m_rad"] = json!([[1, 0, 0], [0, 0, 0], [0, 0, 0]]);
        assert!(evaluate(&inputs, &flight(vec![p]), None, 0.).is_err());
    }

    #[test]
    fn joint_covariance_matches_a_finite_difference_of_a_rotating_off_axis_pose() {
        let inputs = [synthetic_ocm("TEST", UTC, [7000., 300., 400.])];
        let dx = [2., -4., 1.];
        let da = [1. / 256., -1. / 512., 1. / 128.];
        let outer = |a: [f64; 3], b: [f64; 3]| a.map(|x| b.map(|y| x * y));
        let mut p = pose();
        p["position_covariance_ecef_m2"] = json!(outer(dx, dx));
        p["attitude_covariance_antenna_rad2"] = json!(outer(da, da));
        p["position_attitude_cross_covariance_m_rad"] = json!(outer(dx, da));
        let t = std::f64::consts::FRAC_1_SQRT_2;
        p["body_from_ecef_wxyz"] = json!([t, t, 0, 0]);
        let sat = |p| {
            evaluate(&inputs, &flight(vec![p]), None, 0.).unwrap()["epochs"][0]["satellites"][0]
                .clone()
        };
        let nominal = sat(p.clone());
        // Differentiate the actual reported direction along one correlated
        // error mode. These perturbed poses exist only inside this test.
        let magnitude = da.iter().map(|x| x * x).sum::<f64>().sqrt();
        let h = 1e-3;
        let directions = [-h, h].map(|step| {
            let rx = receiver().ecef_m();
            let loc = [0, 1, 2].map(|j| rx[j] + step * dx[j]);
            let angle = 0.5 * step * magnitude;
            let [qx, qy, qz] = da.map(|v| v * angle.sin() / magnitude);
            let mut q = p.clone();
            q["antenna_position_ecef_m"] = json!(loc);
            q["antenna_from_body_wxyz"] = json!([angle.cos(), qx, qy, qz]);
            let result = sat(q);
            [0, 1, 2].map(|i| result["los_antenna_xyz"][i].as_f64().unwrap())
        });
        let diff = |a: f64, b: f64| (b - a) / (2. * h);
        let d = [0, 1, 2].map(|i| diff(directions[0][i], directions[1][i]));
        let angles = directions.map(|[x, y, z]| [y.atan2(x), z.atan2(x.hypot(y))]);
        let dp = [0, 1].map(|i| diff(angles[0][i], angles[1][i]));
        for (field, expected) in [
            ("los_cov_from_receiver_pose", d.as_slice()),
            ("pointing_az_el_cov_rad2", dp.as_slice()),
        ] {
            for (i, x) in expected.iter().enumerate() {
                for (j, y) in expected.iter().enumerate() {
                    let actual = nominal[field][i][j].as_f64().unwrap();
                    assert!((actual - x * y).abs() < 2e-12, "{field} {i},{j}");
                }
            }
        }
    }

    #[test]
    fn physically_impossible_cross_terms_and_zero_variance_rows_are_rejected() {
        let mut p = pose();
        p["position_covariance_ecef_m2"] = json!([[1e200, 0, 0], [0, 0, 1e-200], [0, 1e-200, 0]]);
        assert!(evaluate(&[], &flight(vec![p]), None, 0.).is_err());
        let mut p = pose();
        p["attitude_covariance_antenna_rad2"] = json!([[1, 0, 0], [0, 1, 0], [0, 0, 1]]);
        // Single cross entries satisfy Cauchy-Schwarz individually but their
        // full six-dimensional quadratic form can still have a negative direction.
        p["position_attitude_cross_covariance_m_rad"] = json!([[0, 0, 0], [1, 1, 0], [0, 0, 0]]);
        assert!(evaluate(&[], &flight(vec![p]), None, 0.).is_err());
    }

    #[test]
    fn invalid_attitude_covariance_or_duplicate_states_are_rejected() {
        let inputs = [synthetic_ocm("TEST", UTC, [7000., 0., 0.])];
        for (field, value) in [
            ("body_from_ecef_wxyz", json!([0, 0, 0, 0])),
            (
                "position_covariance_ecef_m2",
                json!([[1, 2, 0], [2, 1, 0], [0, 0, 1]]),
            ),
            (
                "position_covariance_ecef_m2",
                json!([[1, 0, 0], [1, 1, 0], [0, 0, 1]]),
            ),
        ] {
            let mut p = pose();
            p[field] = value;
            assert!(evaluate(&inputs, &flight(vec![p]), None, 0.).is_err());
        }
        assert!(evaluate(&inputs, &flight(vec![pose(), pose()]), None, 0.).is_err());
        let repeated = [
            synthetic_ocm("TEST", UTC, [7000., 0., 0.]),
            synthetic_ocm("TEST", UTC, [7000., 1., 0.]),
        ];
        assert!(evaluate(&repeated, &flight(vec![pose()]), None, 0.).is_err());
    }
}

#[test]
fn unnamed_track_cannot_be_counted_as_a_satellite() {
    let mut input = synthetic_ocm("TEST", "2026-11-27T15:03:42Z", [7000., 0., 0.]);
    input.ocm = parse_ocm(
        &synthetic_ocm_text("TEST", "2026-11-27T15:03:42Z", [7000., 0., 0.])
            .replace("OBJECT_NAME = TEST\n", ""),
    )
    .unwrap();
    let report = evaluate(&[input], receiver(), ScenarioOptions::default()).unwrap();
    assert!(report.tracks.is_empty());
    assert!(report.unusable[0].reason.contains("OBJECT_NAME"));
}

#[test]
fn additional_arc_of_the_same_satellite_does_not_raise_satellite_count() {
    let inputs = [
        synthetic_ocm("TEST", "2026-11-27T15:03:42Z", [7000., 0., 0.]),
        synthetic_ocm("TEST", "2026-11-27T15:04:42Z", [7000., 0., 0.]),
    ];
    let report = evaluate(&inputs, receiver(), ScenarioOptions::default()).unwrap();
    assert_eq!(report.theoretical.loaded_satellites, 1);
    assert!(report.tracks[0].epochs[0].azimuth_deg.is_none());
}

#[test]
fn complete_set_count_uses_utc_instants_and_distinguishes_zero_from_unknown() {
    use starlink_downlink::scenario::orbit_coverage;
    // Test inputs exercise timestamp and set arithmetic only.
    let first = "2026-11-27T15:03:42Z";
    let later = "2026-11-27T15:04:42Z";
    let inputs = [
        synthetic_ocm("A", first, [7000., 0., 0.]),
        synthetic_ocm("A", later, [-7000., 0., 0.]),
        synthetic_ocm("B", "2026-11-27T15:04:42.000000000Z", [-7000., 1., 0.]),
    ];
    let coverage = orbit_coverage(&inputs).unwrap();
    assert_eq!(coverage.any_object_epochs, 2);
    assert_eq!(coverage.common_epochs, Some(1));
    assert_eq!(coverage.first_common_utc, coverage.last_common_utc);
    assert_eq!(
        coverage.first_common_utc.as_deref(),
        Some("2026-11-27T15:04:42.000000000Z")
    );
    let scenario = evaluate(&inputs, receiver(), ScenarioOptions::default()).unwrap();
    assert_eq!(scenario.theoretical.common_epochs, Some(1));
    assert_eq!(scenario.theoretical.any_object_epochs, 2);
    // At the shared epoch both objects are below the horizon; the earlier single
    // visible object cannot set a maximum for the complete set.
    assert_eq!(scenario.theoretical.max_visible_loaded_set, Some(0));
    assert_eq!(
        scenario.theoretical.max_visible_epoch.as_deref(),
        Some(later)
    );

    let unknown = orbit_coverage(&[]).unwrap();
    assert!(unknown.common_epochs.is_none());
    assert!(!unknown.missing_inputs.is_empty());
    let disjoint = orbit_coverage(&[
        synthetic_ocm("A", first, [7000., 0., 0.]),
        synthetic_ocm("B", "2026-11-27T15:03:42.000000001Z", [7000., 0., 0.]),
    ])
    .unwrap();
    assert_eq!(disjoint.common_epochs, Some(0));
    assert!(disjoint.first_common_utc.is_none());
}

#[test]
fn repeated_orbit_sources_agree_or_fail_at_the_same_instant() {
    use starlink_downlink::scenario::orbit_coverage;
    let t = "2026-11-27T15:03:42Z";
    let identical = [
        synthetic_ocm("A", t, [7000., 0., 0.]),
        synthetic_ocm("A", t, [7000., 0., 0.]),
    ];
    let c = orbit_coverage(&identical).unwrap();
    assert_eq!(c.common_epochs, Some(1));
    assert_eq!(c.object_names, vec!["A"]);
    let conflict = [
        synthetic_ocm("A", t, [7000., 0., 0.]),
        synthetic_ocm("A", "2026-11-27T15:03:42.000Z", [7000., 1., 0.]),
    ];
    assert!(orbit_coverage(&conflict).is_err());
    assert!(evaluate(&conflict, receiver(), ScenarioOptions::default()).is_err());
}

#[test]
fn missing_receiver_cli_reports_orbit_overlap_without_a_location() {
    let path = std::env::temp_dir().join(format!("leopnt-overlap-test-{}.ocm", std::process::id()));
    std::fs::write(
        &path,
        synthetic_ocm_text("TEST", "2026-11-27T15:03:42Z", [7000., 0., 0.]),
    )
    .unwrap();
    let run = std::process::Command::new(env!("CARGO_BIN_EXE_starlink-scenario"))
        .arg("--ocm")
        .arg(&path)
        .args(["--lat", "0", "--json"])
        .output()
        .unwrap();
    std::fs::remove_file(path).unwrap();
    assert!(run.status.success());
    let r: serde_json::Value = serde_json::from_slice(&run.stdout).unwrap();
    assert_eq!(r["orbit_coverage"]["common_epochs"], 1);
    assert_eq!(r["supplied_receiver_components"]["latitude_deg"], 0.);
    assert!(r["receiver"]["latitude_deg"].is_null());
    assert!(r
        .get("geometrically_visible_loaded_count")
        .unwrap()
        .is_null());
    assert_eq!(r["centimeter_localization"]["rank"], 0);
}

#[test]
fn covariance_epoch_spelling_and_conflicting_copies_have_distinct_outcomes() {
    let utc = "2026-11-27T15:03:42Z";
    let text = synthetic_ocm_text("TEST", utc, [7000., 0., 0.]);
    let (_, cov) = text.split_once("COV_START").unwrap();
    let same_instant = cov.replace(utc, "2026-11-27T15:03:42.000000Z");
    let run = |ocm: &str| {
        evaluate(
            &[OcmInput {
                source: "units-test".into(),
                ocm: parse_ocm(ocm).unwrap(),
            }],
            receiver(),
            ScenarioOptions::default(),
        )
    };
    let r = run(&text.replace(cov, &same_instant)).unwrap();
    assert_eq!(r.theoretical.orbit_sigma_max_m, Some(1.));
    let both = format!(
        "{text}\nCOV_START{}",
        same_instant.replace(" 1e-6 ", " 2e-6 ")
    );
    assert!(run(&both)
        .unwrap_err()
        .to_string()
        .contains("conflicting OCM covariance"));
}

#[test]
fn incomplete_named_input_keeps_complete_set_coverage_unavailable() {
    let good = synthetic_ocm("A", "2026-11-27T15:03:42Z", [7000., 0., 0.]);
    let mut bad = synthetic_ocm("B", "2026-11-27T15:03:42Z", [7000., 0., 0.]);
    bad.ocm.trajectories[0].units = None;
    let inputs = [good, bad];
    let c = starlink_downlink::scenario::orbit_coverage(&inputs).unwrap();
    let r = evaluate(&inputs, receiver(), ScenarioOptions::default()).unwrap();
    assert!(r.theoretical.common_epochs.is_none());
    assert!(r.theoretical.max_visible_loaded_set.is_none());
    assert_eq!(c.any_object_epochs, 1);
    assert_eq!(c.common_epochs, None);
    assert_eq!(c.first_common_utc, None);
    assert!(!c.missing_inputs.is_empty());
}

#[test]
fn missing_telemetry_preserves_independent_orbit_and_capture_evidence() {
    use serde_json::{json, Value};
    use std::{fs, process::Command};
    let folder = std::env::temp_dir().join(format!("leopnt-flight-sources-{}", std::process::id()));
    fs::create_dir(&folder).unwrap();
    let orbit = folder.join("orbit.txt");
    fs::write(
        &orbit,
        synthetic_ocm_text("TEST", "2026-11-27T15:03:42Z", [7000., 0., 0.]),
    )
    .unwrap();
    let capture = folder.join("framing.sigmf-meta");
    // A four-sample framing test, with no RF or aircraft measurement.
    fs::write(folder.join("framing.sigmf-data"), [0; 16]).unwrap();
    fs::write(&capture, json!({"global":{"core:version":"1.2.6","core:datatype":"ci16_le","core:sample_rate":250000000},
        "captures":[{"core:sample_start":0}],"annotations":[]}).to_string()).unwrap();
    let log = folder.join("unavailable-locks.json");
    fs::write(
        &log,
        json!({"schema":"leopnt-receiver-locks/v1","snapshots":[]}).to_string(),
    )
    .unwrap();
    let run = |args: &[(&str, &std::path::Path)]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_starlink-simulate"));
        command.arg("flight");
        for (key, path) in args {
            command.arg(key).arg(path);
        }
        let run = command.output().unwrap();
        assert!(
            run.status.success(),
            "{}",
            String::from_utf8_lossy(&run.stderr)
        );
        serde_json::from_slice::<Value>(&run.stdout).unwrap()
    };
    let combined = run(&[
        ("--sigmf", &capture),
        ("--ocm", &orbit),
        ("--receiver-log", &log),
    ]);
    assert_eq!(combined["orbit_coverage"]["common_epochs"], 1);
    assert_eq!(combined["acquisitions"][0]["dataset"]["sample_count"], 4);
    assert_eq!(combined["receiver_log"]["status"], "unavailable");
    assert_eq!(combined["epochs"], json!([]));
    for field in [
        "flight_source",
        "pose_source_kind",
        "receiver_id",
        "clock_id",
        "actual_simultaneously_received_count",
    ] {
        assert!(combined.get(field).unwrap().is_null(), "{field}");
    }
    assert_eq!(
        combined["field_provenance"]["pose_and_covariance"],
        "unavailable"
    );
    assert_eq!(combined["field_provenance"]["receiver_tick"], "unavailable");
    assert_eq!(combined["localization"]["rank"], 0);
    assert!(combined["localization"].get("position").unwrap().is_null());
    let iq_only = run(&[("--sigmf", &capture)]);
    assert_eq!(iq_only["acquisitions"], combined["acquisitions"]);
    assert!(iq_only["orbit_coverage"]
        .get("common_epochs")
        .unwrap()
        .is_null());
    let orbit_only = run(&[("--ocm", &orbit)]);
    assert_eq!(orbit_only["orbit_coverage"], combined["orbit_coverage"]);
    let telemetry = folder.join("empty.json");
    fs::write(&telemetry, json!({"schema":"leopnt-flight/v1","source":"declared empty test log","source_kind":"telemetry","frame":"ITRF2000","samples":[]}).to_string()).unwrap();
    let empty = run(&[("--telemetry", &telemetry)]);
    assert_eq!(empty["flight_source"], "declared empty test log");
    assert_ne!(empty["geometry_reason"], combined["geometry_reason"]);
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn scene_ellipsoid_reproduces_the_full_supplied_covariance() {
    use starlink_downlink::simulation::flight::position_ellipsoid_basis;
    let c = [[4.0, -2.0, 0.0], [-2.0, 5.0, 0.0], [0.0, 0.0, 0.0]];
    let b = position_ellipsoid_basis(c).unwrap();
    for (i, row) in c.iter().enumerate() {
        for (j, expected) in row.iter().enumerate() {
            let got = (0..3).map(|k| b[i][k] * b[j][k]).sum::<f64>();
            assert!((got - expected).abs() < 1e-12);
        }
    }
    assert!(position_ellipsoid_basis([[0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0; 3]]).is_err());
}
