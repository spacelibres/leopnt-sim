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

#[test]
fn calibrated_instantaneous_velocity_aids_replay_without_reusing_raw_observations() {
    use serde_json::{json, Value};
    use starlink_downlink::geodesy::EARTH_ROTATION_RAD_S;
    use std::{fs, process::Command};

    let stamp = |ms: usize| format!("2026-12-05T08:00:{:02}.{:03}Z", ms / 1000, ms % 1000);
    let origin = [6_378_137.0, 0.0, 0.0];
    let samples: Vec<_> = (0..=1200).step_by(100).map(|ms| json!({
        "utc":stamp(ms),"available_utc":stamp(ms+1),
        "gyro_rad_s":[0.0,0.0,EARTH_ROTATION_RAD_S],"specific_force_m_s2":[9.78,0.0,0.0],
    })).collect();
    let position_track = |source, solutions: Vec<Value>| json!({
        "source":source,"time_sync_source":"synthetic shared clock","uncertainty_source":"synthetic position variance",
        "reference_point":"IMU","relative_clock_bound_ms":0.1,"solutions":solutions,
    });
    let velocity_track = |source, solutions: Vec<Value>| json!({
        "source":source,"time_sync_source":"synthetic shared clock","uncertainty_source":"synthetic velocity variance",
        "independence_source":"synthetic disjoint raw innovations when IDs and RINEX spans are disjoint",
        "reference_point":"IMU","relative_clock_bound_ms":0.1,"coordinate_frame":"WGS84_ECEF",
        "measurement_kind":"instantaneous_doppler","solutions":solutions,
    });
    let position = |ms, id: Option<&str>| json!({
        "utc":stamp(ms),"available_utc":stamp(ms+2),"spatial_rank":3,"position_ecef_m":origin,
        "covariance_ecef_m2":[[1.0,0.0,0.0],[0.0,1.0,0.0],[0.0,0.0,1.0]],
        "observation_ids":id.map(|id| [id]),
    });
    let velocity = |ms, seen, id: &str| json!({
        "utc":stamp(ms),"available_utc":stamp(seen),"spatial_rank":3,"velocity_ecef_m_s":[0.0,0.0,0.0],
        "calibrated_covariance_ecef_m2_s2":[[0.01,0.003,0.0],[0.003,0.01,0.0],[0.0,0.0,0.01]],
        "observation_ids":[id],
    });
    let raw = json!({"observation_sha256":"a".repeat(64),"epochs_by_satellite":{"G03":[[44,44]]}});
    let mut repeated_raw = position(700, None);
    repeated_raw["rinex_observations"] = raw.clone();
    let gnss = position_track("synthetic GNSS code", vec![
        position(200, Some("gps-first")), position(400, Some("gps-position")),
        repeated_raw, position(800, None),
    ]);
    let ku = position_track("synthetic Ku position", vec![position(1000, Some("ku-position"))]);
    let mut no_covariance = velocity(300, 302, "gps-no-covariance");
    no_covariance.as_object_mut().unwrap().remove("calibrated_covariance_ecef_m2_s2");
    let mut outlier = velocity(500, 502, "gps-outlier");
    outlier["velocity_ecef_m_s"] = json!([0.0,100.0,0.0]);
    let mut raw_velocity = velocity(600, 604, "gps-raw");
    raw_velocity["observation_ids"] = Value::Null;
    raw_velocity["rinex_observations"] = raw;
    let mut missing_receipt = velocity(650, 652, "gps-no-receipt");
    missing_receipt["available_utc"] = Value::Null;
    let mut boundary = velocity(499, 503, "gps-uncertain-edge");
    boundary["utc"] = json!("2026-12-05T08:00:00.499900Z");
    let mut rank_deficient = velocity(550, 552, "gps-rank");
    rank_deficient["spatial_rank"] = json!(2);
    let base = json!({
        "raw_imu":{"source":"synthetic IMU","sensor_calibration_source":"synthetic FRD axes",
            "time_sync_source":"synthetic shared clock","relative_clock_bound_ms":0.1,"max_sample_gap_ms":105,
            "reference_point":"IMU","body_frame":"FRD","samples":samples},
        "inertial_replay":{
            "initialization_source":"synthetic independent initialization","reference_point":"IMU","max_arc_ms":1200,
            "max_output_latency_ms":20,"initial":{"utc":stamp(0),"available_utc":stamp(1),"position_ecef_m":origin,
                "velocity_ecef_m_s":[0.0,2.0,0.0],"body_to_ecef_wxyz":[1.0,0.0,0.0,0.0],
                "independent_of_velocity_observations":true},
            "position_aiding":{"allow_asynchronous_updates":true,"max_innovation_squared":25.0,
                "covariance_model_source":"synthetic position and velocity prior",
                "initial_position_sigma_ecef_m":[1.0,1.0,1.0],"initial_velocity_sigma_ecef_m_s":[1.0,1.0,1.0],
                "acceleration_noise_power_ecef_m2_s3":[0.01,0.01,0.01],
                "gnss":gnss,"ku":ku,
                "velocity_aiding":{"max_innovation_squared":16.0,
                    "gnss":velocity_track("synthetic GNSS instantaneous Doppler", vec![
                        velocity(100,102,"gps-first"), velocity(250,401,"gps-late"), no_covariance,
                        velocity(400,405,"gps-position"), velocity(450,452,"gps-first"), boundary, outlier,
                        rank_deficient, raw_velocity, missing_receipt, velocity(990,1015,"gps-shared-late")]),
                    "ku":velocity_track("synthetic instantaneous Ku velocity", vec![velocity(150,151,"ku-first")]),
                }
            }
        }
    });
    let path = std::env::temp_dir().join(format!("leopnt-velocity-aiding-{}.json", std::process::id()));
    let run = |manifest: &Value| {
        fs::write(&path, manifest.to_string()).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_starlink-simulate"))
            .args(["gnss-ku","reference"]).arg(&path).output().unwrap();
        fs::remove_file(&path).unwrap();
        output
    };
    let decode = |manifest: &Value| {
        let output = run(manifest);
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let select = |report: &Value, index: usize| {
        report["inertial_replay"]["rows"][index]["position_aiding"]["imu_gnss_ku"].clone()
    };
    let mut full = base.clone();
    let covariance: [[f64; 15]; 15] = std::array::from_fn(|i| std::array::from_fn(|j| {
        if i != j { 0.0 } else if i < 6 { 1.0 } else { 0.01 }
    }));
    full["inertial_replay"]["error_state"] = json!({
        "source":"synthetic error-state covariance and IMU calibration","initial_covariance":covariance,
        "gyro_bias_frd_rad_s":[0,0,0],"accelerometer_bias_frd_m_s2":[0,0,0],
        "gyro_white_psd_frd_rad2_per_s":[1e-5,1e-5,1e-5],
        "accelerometer_white_psd_frd_m2_per_s3":[0.01,0.01,0.01],
        "gyro_bias_walk_psd_frd_rad2_per_s3":[1e-7,1e-7,1e-7],
        "accelerometer_bias_walk_psd_frd_m2_per_s5":[1e-4,1e-4,1e-4],
    });
    for (model, manifest) in [("six_state", &base), ("fifteen_state", &full)] {
        let report = decode(manifest);
        let first = select(&report, 0);
        assert_eq!(first["velocity_update_events"][0]["applied"], true);
        assert_eq!(first["update_sources"], json!(["gnss"]));
        assert_eq!(first["satellite_aiding_age"]["by_source"]["gnss"]["age_ms"], 0.0);
        let second = select(&report, 1);
        assert_eq!(second["source_gate_reasons"]["gnss"], "fix_reuses_applied_observations");
        assert_eq!(second["velocity_update_events"][0]["applied"], true);
        let rejected = |index: usize, event: usize| {
            select(&report, index)["velocity_update_events"][event]["reason"].clone()
        };
        assert_eq!(rejected(2, 0), "velocity_arrived_after_deadline");
        assert_eq!(rejected(2, 1), "calibrated_velocity_covariance_unavailable_or_invalid");
        assert_eq!(rejected(3, 0), "velocity_reuses_applied_observations");
        assert_eq!(rejected(4, 0), "velocity_reuses_applied_observations");
        assert_eq!(rejected(4, 1), "velocity_time_uncertainty_crosses_imu_boundary");
        assert_eq!(rejected(4, 2), "velocity_innovation_rejected");
        assert_eq!(rejected(5, 0), "velocity_spatial_rank_below_three_or_missing");
        assert_eq!(rejected(6, 0), "velocity_availability_time_missing");
        assert_eq!(select(&report, 6)["source_gate_reasons"]["gnss"], "fix_reuses_applied_observations");
        assert_eq!(select(&report, 7)["source_gate_reasons"]["gnss"], "position_observation_lineage_missing_after_velocity_aiding");

        let metrics = |row: &Value| {
            let y = row["displacement_ecef_m"][1].as_f64().unwrap().abs();
            let vy = row["velocity_ecef_m_s"][1].as_f64().unwrap().abs();
            [y,vy]
        };
        let mut control = manifest.clone();
        control["inertial_replay"]["position_aiding"]["velocity_aiding"] = Value::Null;
        let control_report = decode(&control);
        let velocity_report = &report["inertial_replay"]["position_aiding"]["velocity_aiding"];
        assert_eq!(velocity_report["branches"]["imu_gnss_ku"]["gnss"]["applied"], 3);
        assert_eq!(velocity_report["branches"]["imu_gnss_ku"]["ku"]["applied"], 1);
        assert_eq!(velocity_report["branches"]["imu_gnss"]["ku"]["applied"], 0);
        assert_eq!(velocity_report["branches"]["imu_ku"]["gnss"]["applied"], 0);
        assert!(control_report["inertial_replay"]["position_aiding"].get("velocity_aiding").is_none());
        let before = metrics(&select(&control_report, 1));
        let after = metrics(&second);
        assert!(after[0] < before[0] / 4.0 && after[1] < 0.05);
        assert!(second["modeled_pv_covariance_ecef"][4][4].as_f64().unwrap()
            < select(&control_report, 1)["modeled_pv_covariance_ecef"][4][4].as_f64().unwrap());
        println!("{}",json!({"diagnostic":true,"model":model,"endpoint_ms":200,
            "control_position_y_abs_m":before[0],"control_velocity_y_abs_m_s":before[1],
            "aided_position_y_abs_m":after[0],"aided_velocity_y_abs_m_s":after[1],
            "joint_velocity_updates":velocity_report["branches"]["imu_gnss_ku"]}));
    }

    let mut unconfirmed = base.clone();
    unconfirmed["inertial_replay"]["initial"]["independent_of_velocity_observations"] = json!(false);
    let report = decode(&unconfirmed);
    assert_eq!(select(&report, 0)["velocity_update_events"][0]["reason"],
        "position_or_initial_observation_lineage_unconfirmed");
    let ku = &mut unconfirmed["inertial_replay"]["position_aiding"]["velocity_aiding"]["ku"];
    ku["reference_point"] = json!("Ku antenna");
    assert_eq!(select(&decode(&unconfirmed), 1)["velocity_update_events"][0]["reason"],
        "velocity_reference_point_alignment_missing");
    unconfirmed["inertial_replay"]["position_aiding"]["velocity_aiding"]["ku"]["measurement_kind"] = json!("tdcp_interval_mean");
    assert!(String::from_utf8_lossy(&run(&unconfirmed).stderr)
        .contains("requires an instantaneous WGS84 ECEF measurement"));

    let mut velocity_only = base.clone();
    velocity_only["inertial_replay"]["position_aiding"]["gnss"] = Value::Null;
    velocity_only["inertial_replay"]["position_aiding"]["ku"] = Value::Null;
    let report = decode(&velocity_only);
    assert_eq!(select(&report, 0)["velocity_update_events"][0]["applied"], true);
    assert_eq!(select(&report, 0)["update_events"], json!([]));
    let mut untracked_fix = base.clone();
    untracked_fix["inertial_replay"]["position_aiding"]["gnss"]["solutions"] = json!([position(100, None)]);
    let report = decode(&untracked_fix);
    assert_eq!(select(&report, 0)["update_events"][0]["sources"], json!(["gnss"]));
    assert_eq!(select(&report, 0)["velocity_update_events"][0]["reason"],
        "position_or_initial_observation_lineage_unconfirmed");

    let mut shared = full;
    let config = &mut shared["inertial_replay"]["position_aiding"];
    for key in ["gnss","ku"] {
        config.as_object_mut().unwrap().remove(key);
    }
    let reference: Vec<_> = (0..=1200).step_by(100).map(|ms| {
        json!({"utc":stamp(ms),"position_ecef_m":origin})
    }).collect();
    shared["independent_position"] = json!({"source":"synthetic truth","reference_point":"IMU","samples":reference});
    shared["satellite_replay"] = json!({
        "schedule":{"source":"synthetic period plan","first_utc":stamp(0),"period_ns":200000000,
            "period_count":6,"deadline_after_window_ms":10},
        "reference_point":"IMU","coordinate_alignment_source":"synthetic WGS84 ECEF",
        "gnss":gnss,"ku":position_track("synthetic Ku position", vec![position(1000, Some("ku-position"))]),
        "max_difference_squared":16,
        "inertial_comparison":{"reference_independent_of_inertial_inputs":true,"segments":[]},
    });
    let shared_report = decode(&shared);
    let report = &shared_report["satellite_replay"]["inertial_comparison"]["inertial_velocity_aiding"];
    let joint = &report["branches"]["imu_gnss_ku"];
    assert_eq!(joint["gnss"]["applied"], 2);
    assert_eq!(joint["gnss"]["rejections"]["solution_arrived_after_deadline"], 1);
    assert_eq!(joint["ku"]["applied"], 1);
}

#[test]
fn diagnostic_aiding_compares_sources_only_on_common_causal_endpoints() {
    use serde_json::{json, Value};
    use starlink_downlink::geodesy::EARTH_ROTATION_RAD_S;
    use std::{fs, process::Command};

    // Deterministic diagnostic protocol fixture, with a deliberately wrong initial velocity.
    let t = |millis| format!("2026-12-05T08:08:31.{millis:03}Z");
    let origin = [6_378_137.0, 0.0, 0.0];
    let epochs = [0, 20, 40, 60, 80, 100];
    let samples = epochs.map(|epoch| {
        json!({
            "utc":t(epoch),"available_utc":t(epoch+1),
            "gyro_rad_s":[0.0,0.0,EARTH_ROTATION_RAD_S],"specific_force_m_s2":[9.78,0,0]
        })
    });
    let reference = epochs.map(|epoch| json!({"utc":t(epoch),"position_ecef_m":origin}));
    let fix = |epoch, available, rank, y, covariance| {
        json!({
            "utc":t(epoch),"available_utc":t(available),"spatial_rank":rank,
            "position_ecef_m":[origin[0],y,0.0],"covariance_ecef_m2":[[covariance,0,0],[0,covariance,0],[0,0,covariance]]
        })
    };
    let track = |source, fixes| {
        json!({
            "source":source,"time_sync_source":"fixture clock","uncertainty_source":"fixture variance",
            "reference_point":"IMU centre","relative_clock_bound_ms":0.5,"solutions":fixes
        })
    };
    let fixture = json!({
        "raw_imu":{
            "source":"fixture IMU","sensor_calibration_source":"fixture axes",
            "time_sync_source":"fixture clock","body_frame":"FRD","reference_point":"IMU centre",
            "relative_clock_bound_ms":0.5,"max_sample_gap_ms":25.0,"samples":samples
        },
        "inertial_replay":{
            "initialization_source":"fixture seed","reference_point":"IMU centre",
            "max_arc_ms":150.0,"max_output_latency_ms":12.0,
            "initial":{
                "utc":t(0),"available_utc":t(1),"position_ecef_m":origin,
                "velocity_ecef_m_s":[0.0,20.0,0.0],"body_to_ecef_wxyz":[1.0,0.0,0.0,0.0]
            },
            "position_aiding":{
                "covariance_model_source":"fixture covariance model",
                "initial_position_sigma_ecef_m":[1,1,1],"initial_velocity_sigma_ecef_m_s":[15,15,15],
                "acceleration_noise_power_ecef_m2_s3":[0.1,0.1,0.1],"max_innovation_squared":16.0,
                "gnss":track("fixture GNSS", [
                    fix(20,22,3,0.0,0.04), fix(40,42,3,100.0,0.04), fix(60,62,2,0.0,0.04),
                    fix(80,82,3,0.0,-1.0), fix(100,102,3,0.0,0.04)
                ]),
                "ku":track("fixture Ku", [
                    fix(20,22,3,0.0,0.04), fix(40,42,3,0.0,0.04), fix(60,83,3,0.0,0.04),
                    fix(79,81,3,0.0,0.04), fix(100,102,3,0.0,0.04)
                ])
            }
        },
        "independent_position":{
            "source":"fixture independent truth","reference_point":"IMU centre","samples":reference
        }
    });
    let input = std::env::temp_dir().join(format!("leopnt-aiding-cli-{}.json", std::process::id()));
    let run = |fixture: &Value| {
        fs::write(&input, fixture.to_string()).unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_starlink-simulate"))
            .args(["gnss-ku", "reference"])
            .arg(&input)
            .output()
            .unwrap();
        fs::remove_file(&input).unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        serde_json::from_slice::<Value>(&result.stdout).unwrap()["inertial_replay"].clone()
    };
    let result = run(&fixture);
    assert_eq!(result["diagnostic"], true);
    let summary = &result["position_aiding"];
    assert_eq!(summary["common_reference_endpoints"], 5);
    assert_eq!(summary["ku"]["off_grid_solutions"], 1);
    assert_eq!(
        summary["applied_updates"]["imu_gnss_ku"],
        json!({"gnss":2,"ku":3})
    );
    assert!(summary["joint_minus_imu_p95_m"].as_f64().unwrap() < 0.0);
    assert!(summary["joint_minus_imu_ku_p95_m"].as_f64().unwrap().abs() < 1e-10);
    let rows = result["rows"].as_array().unwrap();
    let first = &rows[0]["position_aiding"];
    assert_eq!(
        first["imu_gnss_ku"]["update_sources"],
        json!(["gnss", "ku"])
    );
    for i in 0..6 {
        let combined = first["imu_gnss_ku"]["modeled_pv_covariance_ecef"][i][i]
            .as_f64()
            .unwrap();
        let single = first["imu_gnss"]["modeled_pv_covariance_ecef"][i][i]
            .as_f64()
            .unwrap();
        assert!(
            (combined - single).abs() < 1e-10,
            "{combined} differs from {single}"
        );
    }
    let hybrid = |index: usize| &rows[index]["position_aiding"]["imu_gnss_ku"];
    assert_eq!(rows[0]["position_source"], "imu_propagation");
    assert_eq!(
        hybrid(0)["position_source"],
        "imu_propagation_with_satellite_update"
    );
    assert_eq!(
        hybrid(1)["source_gate_reasons"]["gnss"],
        "innovation_rejected"
    );
    assert_eq!(hybrid(1)["update_sources"], json!(["ku"]));
    assert_eq!(
        hybrid(2)["source_gate_reasons"]["gnss"],
        "fix_spatial_rank_below_three_or_missing"
    );
    assert_eq!(
        hybrid(2)["source_gate_reasons"]["ku"],
        "fix_arrived_after_deadline"
    );
    assert_eq!(
        hybrid(3)["source_gate_reasons"]["gnss"],
        "fix_covariance_unavailable_or_invalid"
    );
    assert_eq!(
        hybrid(3)["source_gate_reasons"]["ku"],
        "no_fix_at_exact_imu_epoch"
    );
    for (i, (gnss, ku)) in [
        (0.0, 0.0),
        (20.0, 0.0),
        (40.0, 20.0),
        (60.0, 40.0),
        (0.0, 0.0),
    ]
    .into_iter()
    .enumerate()
    {
        let age = &hybrid(i)["satellite_aiding_age"];
        assert_eq!(age["by_source"]["gnss"]["age_ms"], gnss);
        assert_eq!(age["by_source"]["ku"]["age_ms"], ku);
        assert_eq!(age["latest_age_ms"], ku);
    }
    assert_eq!(hybrid(3)["position_source"], "imu_propagation");
    let y_variance = |index| {
        hybrid(index)["modeled_pv_covariance_ecef"][1][1]
            .as_f64()
            .unwrap()
    };
    assert!(y_variance(1) < y_variance(2) && y_variance(2) < y_variance(3));

    let mut missing = fixture.clone();
    missing["inertial_replay"]["position_aiding"]["ku"] = Value::Null;
    let without_ku = run(&missing);
    assert_eq!(
        without_ku["position_aiding"]["comparison_status"],
        "unavailable"
    );
    assert!(without_ku["position_aiding"]["joint_minus_imu_p95_m"].is_null());
    assert_eq!(
        without_ku["position_aiding"]["applied_updates"]["imu_gnss_ku"],
        json!({"gnss":2,"ku":0})
    );
    let no_update = &without_ku["rows"][0]["position_aiding"]["imu_ku"];
    assert_eq!(no_update["position_source"], "imu_propagation");
    let age = &no_update["satellite_aiding_age"];
    assert!(age["latest_age_ms"].is_null());
    assert_eq!(age["reason"], "no_satellite_observation_applied");
    assert_eq!(age["by_source"], json!({"gnss":null,"ku":null}));

    assert_eq!(
        summary["covariance_consistency"]["reason"],
        "no_independent_position_covariance_audit"
    );
    let mut audited = fixture.clone();
    let audit = &mut audited["independent_position"];
    audit["covariance_audit"] = json!({
        "covariance_source":"synthetic independent position uncertainty", "time_alignment_source":"synthetic exact epochs",
        "reference_point_alignment_source":"synthetic IMU point", "independent_of_replay_inputs":true,
        "serial_lag":{"interval_ns":20000000,"tolerance_ns":0}
    });
    for sample in audit["samples"].as_array_mut().unwrap() {
        sample["covariance_ecef_m2"] =
            json!([[0.0025, 0.0, 0.0], [0.0, 0.0025, 0.0], [0.0, 0.0, 0.0025]]);
    }
    let with_audit = run(&audited);
    let diagnostics = &with_audit["position_aiding"]["covariance_consistency"];
    assert_eq!(diagnostics["common_scored_endpoints"], 5);
    let joint_summary = &diagnostics["branches"]["imu_gnss_ku"];
    assert_eq!(
        diagnostics["common_branches"]["imu_gnss_ku"],
        *joint_summary
    );
    assert_eq!(joint_summary["serial_correlation"]["paired_intervals"], 4);
    assert!(joint_summary["serial_correlation"]["pearson_standardized_error_ecef"][1].is_number());
    let endpoint = &with_audit["rows"][0]["position_aiding"];
    let score = &endpoint["covariance_consistency"]["imu_gnss_ku"]["score"];
    let expected: f64 = (0..3)
        .map(|i| {
            let error = score["position_error_ecef_m"][i].as_f64().unwrap();
            let model = endpoint["imu_gnss_ku"]["modeled_pv_covariance_ecef"][i][i]
                .as_f64()
                .unwrap();
            error * error / (model + 0.0025)
        })
        .sum();
    assert!(
        (score["normalized_squared_position_error"].as_f64().unwrap() - expected).abs() < 1e-12
    );
    assert_eq!(
        with_audit["position_aiding"]["common_displacement_p95_m"],
        summary["common_displacement_p95_m"]
    );

    missing["independent_position"] = audited["independent_position"].clone();
    let with_only_gnss = run(&missing);
    let diagnostics = &with_only_gnss["position_aiding"]["covariance_consistency"];
    assert_eq!(diagnostics["common_scored_endpoints"], 0);
    assert!(diagnostics["common_branches"].is_null());
    assert_eq!(diagnostics["branches"]["imu_gnss"]["scored_endpoints"], 5);
    assert!(diagnostics["branches"]["imu_gnss_ku"]["nominal_95_percent_coverage"].is_null());

    let mut missing_covariance = audited.clone();
    let sample = &mut missing_covariance["independent_position"]["samples"][2];
    sample["covariance_ecef_m2"] = Value::Null;
    sample["sigma_m"] = json!(0.05);
    let incomplete = run(&missing_covariance);
    let diagnostics = &incomplete["position_aiding"]["covariance_consistency"];
    assert_eq!(diagnostics["common_scored_endpoints"], 4);
    let serial = &diagnostics["branches"]["imu_gnss_ku"]["serial_correlation"];
    assert_eq!(serial["paired_intervals"], 2);
    assert_eq!(
        serial["pearson_standardized_error_ecef"],
        json!([null, null, null])
    );
    assert_eq!(
        incomplete["rows"][1]["position_aiding"]["covariance_consistency"]["imu_gnss_ku"]["reason"],
        "reference_position_covariance_missing"
    );

    let mut shared = audited.clone();
    shared["independent_position"]["covariance_audit"]["independent_of_replay_inputs"] =
        json!(false);
    assert_eq!(
        run(&shared)["position_aiding"]["covariance_consistency"]["reason"],
        "reference_error_independence_not_declared"
    );
    let mut other_point = audited.clone();
    other_point["independent_position"]["reference_point"] = json!("offset antenna");
    other_point["inertial_replay"]["reference_lever_arm"] = json!({"source":"fixture arm",
        "target_reference_point":"offset antenna","imu_to_reference_frd_m":[0.25,0.0,0.0]});
    let offset = run(&other_point);
    assert_eq!(offset["position_aiding"]["common_reference_endpoints"], 5);
    assert_eq!(
        offset["position_aiding"]["covariance_consistency"]["reason"],
        "covariance_comparison_requires_reference_at_the_imu_point"
    );

    let mut challenged = audited;
    for sample in challenged["independent_position"]["samples"]
        .as_array_mut()
        .unwrap()
    {
        sample["position_ecef_m"][1] = json!(6.0);
    }
    let challenged = run(&challenged);
    let joint = &challenged["position_aiding"]["covariance_consistency"]["branches"]["imu_gnss_ku"];
    assert_eq!(joint["scored_endpoints"], 5);
    assert_eq!(joint["nominal_95_percent_coverage"], 0.0);
    assert_eq!(
        challenged["position_aiding"]["applied_updates"],
        summary["applied_updates"]
    );

    // Two fixes have the same integer nanosecond but distinct physical epochs.
    let origin_ns: u64 = result["initial_gps_ns"].as_str().unwrap().parse().unwrap();
    let stamp = |offset: u64, fraction: f64| json!({"gps_ns":(origin_ns + offset).to_string(),"fraction_ns":fraction});
    let split_fix = |offset, fraction, receipt, receipt_fraction| {
        let mut fix = fix(0, 0, 3, 0.0, 0.04);
        let fields = fix.as_object_mut().unwrap();
        fields.remove("utc");
        fields.remove("available_utc");
        fields.insert("epoch_gps".into(), stamp(offset, fraction));
        fields.insert("available_gps".into(), stamp(receipt, receipt_fraction));
        fix
    };
    let mut asynchronous = fixture;
    let aiding = &mut asynchronous["inertial_replay"]["position_aiding"];
    let gnss = aiding["gnss"]["solutions"].as_array_mut().unwrap();
    gnss.insert(0, split_fix(8_000_000, 0.125, 17_000_000, 0.5));
    gnss.insert(1, split_fix(19_500_000, 0.0, 22_000_000, 0.875));
    let ku = aiding["ku"]["solutions"].as_array_mut().unwrap();
    ku.insert(0, split_fix(8_000_000, 0.875, 11_000_000, 0.25));
    ku.insert(3, fix(45, 83, 3, 0.0, 0.04));
    ku.push(fix(120, 122, 3, 0.0, 0.04));
    let exact_only = run(&asynchronous);
    assert_eq!(
        exact_only["position_aiding"]["applied_updates"],
        summary["applied_updates"]
    );
    asynchronous["inertial_replay"]["position_aiding"]["allow_asynchronous_updates"] = json!(true);
    let enabled = run(&asynchronous);
    let summary = &enabled["position_aiding"];
    assert_eq!(summary["common_reference_endpoints"], 5);
    let joint_p95 = |report: &Value| {
        report["position_aiding"]["common_displacement_p95_m"]["imu_gnss_ku"]
            .as_f64()
            .unwrap()
    };
    assert!(joint_p95(&enabled) < joint_p95(&exact_only));
    assert_eq!(summary["ku"]["off_grid_solutions"], 4);
    assert_eq!(summary["ku"]["asynchronous_bracketed_solutions"], 3);
    assert_eq!(summary["ku"]["outside_imu_epoch_span_solutions"], 1);
    assert_eq!(
        summary["asynchronous_applied_updates"]["imu_gnss_ku"],
        json!({"gnss":1,"ku":2})
    );
    let branch = |report: &Value, index: usize| {
        report["rows"][index]["position_aiding"]["imu_gnss_ku"].clone()
    };
    let first = branch(&enabled, 0);
    let events = first["update_events"].as_array().unwrap();
    assert_eq!(events.len(), 4);
    assert_eq!(events[0]["observation_epoch"], stamp(8_000_000, 0.125));
    assert_eq!(events[0]["available"], stamp(17_000_000, 0.5));
    assert_eq!(events[0]["sources"], json!(["gnss"]));
    assert_eq!(events[1]["observation_epoch"], stamp(8_000_000, 0.875));
    assert_eq!(events[1]["available"], stamp(11_000_000, 0.25));
    assert_eq!(events[1]["sources"], json!(["ku"]));
    assert_eq!(
        events[2]["source_gate_reasons"]["gnss"],
        "fix_time_uncertainty_crosses_imu_boundary"
    );
    assert_eq!(events[2]["sources"], json!([]));
    assert_eq!(events[3]["sources"], json!(["gnss", "ku"]));
    let third = branch(&enabled, 2);
    assert_eq!(
        third["update_events"][0]["source_gate_reasons"]["ku"],
        "fix_arrived_after_deadline"
    );
    assert_eq!(third["update_events"][0]["sources"], json!([]));

    let mut gap = asynchronous.clone();
    gap["raw_imu"]["max_sample_gap_ms"] = json!(18);
    let gap = run(&gap);
    assert_eq!(gap["rows"][0]["reason"], "imu_sample_gap_exceeds_bound");
    assert!(gap["rows"][0]["position_aiding"].is_null());
    assert_eq!(gap["position_aiding"]["common_reference_endpoints"], 0);

    let mut split_only = asynchronous.clone();
    let aiding = &mut split_only["inertial_replay"]["position_aiding"];
    aiding["gnss"]["solutions"] = json!([split_fix(8_000_000, 0.125, 17_000_000, 0.5)]);
    aiding["ku"]["solutions"] = json!([split_fix(8_000_000, 0.875, 11_000_000, 0.25)]);
    split_only["raw_imu"]["samples"][2]["available_utc"] = json!(t(55));
    let split_only = run(&split_only);
    let first = branch(&split_only, 0);
    let age = &first["satellite_aiding_age"];
    assert_eq!(
        age["by_source"]["ku"]["observation_epoch"],
        stamp(8_000_000, 0.875)
    );
    let age_from_later_fraction = age["latest_age_ms"].as_f64().unwrap();
    assert!((age_from_later_fraction - (12.0 - 0.875e-6)).abs() < 1e-12);
    assert!(branch(&split_only, 1)["satellite_aiding_age"].is_null());
    let third = branch(&split_only, 2);
    assert_eq!(third["position_source"], "imu_propagation");
    let age_after_late_output = third["satellite_aiding_age"]["latest_age_ms"]
        .as_f64()
        .unwrap();
    assert!((age_after_late_output - (52.0 - 0.875e-6)).abs() < 1e-12);

    let aiding = &mut asynchronous["inertial_replay"]["position_aiding"];
    aiding["gnss"]["solutions"]
        .as_array_mut()
        .unwrap()
        .remove(1);
    aiding["ku"]["solutions"].as_array_mut().unwrap().remove(3);
    let without_rejected = run(&asynchronous);
    for index in 0..5 {
        for field in [
            "displacement_ecef_m",
            "modeled_pv_covariance_ecef",
            "satellite_aiding_age",
        ] {
            assert_eq!(
                branch(&enabled, index)[field],
                branch(&without_rejected, index)[field]
            );
        }
    }
}

#[test]
fn reused_satellite_observations_do_not_tighten_the_inertial_prior() {
    use serde_json::{json, Value};
    use starlink_downlink::geodesy::{EARTH_ROTATION_RAD_S, WGS84_A};
    use std::{fs, process::Command};

    let utc = |ms| format!("2026-12-05T08:08:31.{ms:03}Z");
    let point = [WGS84_A, 0.0, 0.0];
    let covariance = |v| [[v, 0.0, 0.0], [0.0, v, 0.0], [0.0, 0.0, v]];
    let fixture_fix = |ms, y, receiver: &str, shared: &str| {
        json!({
            "utc":utc(ms),"available_utc":utc(ms+1),"spatial_rank":3,
            "position_ecef_m":[point[0],y,0.0],"covariance_ecef_m2":covariance(0.09),
            "observation_ids":[shared,format!("synthetic:{receiver}:{ms}")],
        })
    };
    let track = |name, solutions: Vec<Value>| {
        json!({
            "source":name,"time_sync_source":"synthetic common clock","uncertainty_source":"synthetic covariance",
            "reference_point":"IMU","relative_clock_bound_ms":0.0,"solutions":solutions,
        })
    };
    let old = "synthetic:shared-reference:old";
    let new = "synthetic:shared-reference:new";
    // Reuse one biased reference pick across otherwise distinct rover observations.
    let ku: Vec<_> = (20..=240)
        .step_by(20)
        .map(|ms| fixture_fix(ms, 0.6, "rover", old))
        .chain([
            fixture_fix(260, 100.0, "rover", new),
            fixture_fix(280, 0.0, "rover", new),
        ])
        .collect();
    let gnss = vec![
        fixture_fix(20, 0.6, "gnss", old),
        fixture_fix(240, 0.0, "gnss", "synthetic:gnss:auxiliary"),
        fixture_fix(300, 0.0, "gnss", new),
    ];
    let samples: Vec<_> = (0..=300)
        .step_by(20)
        .map(|ms| {
            json!({
                "utc":utc(ms),"available_utc":utc(ms+1),"gyro_rad_s":[0,0,EARTH_ROTATION_RAD_S],
                "specific_force_m_s2":[9.78,0,0],
            })
        })
        .collect();
    let reference: Vec<_> = (0..=300)
        .step_by(20)
        .map(|ms| {
            json!({
                "utc":utc(ms),"position_ecef_m":point,"covariance_ecef_m2":covariance(0.0001),
            })
        })
        .collect();
    let guarded = json!({
        "raw_imu":{"source":"synthetic stationary IMU","sensor_calibration_source":"synthetic FRD",
            "time_sync_source":"synthetic clock","relative_clock_bound_ms":0.0,"max_sample_gap_ms":25,
            "reference_point":"IMU","body_frame":"FRD","samples":samples},
        "inertial_replay":{"initialization_source":"synthetic initial state","reference_point":"IMU",
            "max_arc_ms":300,"max_output_latency_ms":5,
            "initial":{"utc":utc(0),"available_utc":utc(1),"position_ecef_m":point,
                "velocity_ecef_m_s":[0,0,0],"body_to_ecef_wxyz":[1,0,0,0]},
            "position_aiding":{"covariance_model_source":"synthetic uncertainty",
                "initial_position_sigma_ecef_m":[0.5,0.5,0.5],"initial_velocity_sigma_ecef_m_s":[0.08,0.08,0.08],
                "acceleration_noise_power_ecef_m2_s3":[0.001,0.001,0.001],"max_innovation_squared":16,
                "gnss":track("synthetic GNSS",gnss),"ku":track("synthetic Ku",ku)}},
        "independent_position":{"source":"synthetic independent stationary truth","reference_point":"IMU",
            "samples":reference,"covariance_audit":{"covariance_source":"synthetic independent covariance",
                "time_alignment_source":"synthetic clock","reference_point_alignment_source":"synthetic IMU point",
                "independent_of_replay_inputs":true}},
    });
    let manifest = std::env::temp_dir().join(format!(
        "leopnt-observation-reuse-{}.json",
        std::process::id()
    ));
    let invoke = |input: &Value| {
        fs::write(&manifest, input.to_string()).unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_starlink-simulate"))
            .args(["gnss-ku", "reference"])
            .arg(&manifest)
            .output()
            .unwrap();
        fs::remove_file(&manifest).unwrap();
        result
    };
    let run = |input: &Value| {
        let result = invoke(input);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        serde_json::from_slice::<Value>(&result.stdout).unwrap()["inertial_replay"].clone()
    };
    let result = run(&guarded);
    let mut unmarked = guarded.clone();
    for source in ["gnss", "ku"] {
        for fix in unmarked["inertial_replay"]["position_aiding"][source]["solutions"]
            .as_array_mut()
            .unwrap()
        {
            fix.as_object_mut().unwrap().remove("observation_ids");
        }
    }
    let baseline = run(&unmarked);
    assert_eq!(baseline["available_endpoints"], 15);
    assert_eq!(
        result["available_endpoints"],
        baseline["available_endpoints"]
    );
    let reuse = &result["position_aiding"]["observation_reuse"]["branches"];
    assert_eq!(
        reuse["imu_ku"]["ku"],
        json!({"applied_with_ids":2,
        "applied_without_ids":0,"overlapping_fixes_rejected":11})
    );
    assert_eq!(
        reuse["imu_gnss_ku"]["gnss"]["overlapping_fixes_rejected"],
        1
    );
    assert_eq!(reuse["imu_gnss"]["gnss"]["overlapping_fixes_rejected"], 0);
    assert_eq!(
        baseline["position_aiding"]["observation_reuse"]["branches"]["imu_ku"]["ku"]
            ["applied_without_ids"],
        13
    );

    let mut disjoint = unmarked;
    for source in ["gnss", "ku"] {
        for (index, fix) in disjoint["inertial_replay"]["position_aiding"][source]["solutions"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .enumerate()
        {
            fix["observation_ids"] = json!([format!("synthetic:disjoint:{source}:{index}")]);
        }
    }
    assert_eq!(run(&disjoint)["rows"], baseline["rows"]);

    let rows = result["rows"].as_array().unwrap();
    let joint = |i: usize| &rows[i]["position_aiding"]["imu_gnss_ku"];
    assert_eq!(joint(0)["update_sources"], json!(["gnss", "ku"]));
    assert_eq!(joint(11)["update_sources"], json!(["gnss"]));
    assert_eq!(
        joint(11)["source_gate_reasons"]["ku"],
        "fix_reuses_applied_observations"
    );
    assert_eq!(
        joint(11)["satellite_aiding_age"]["by_source"]["ku"]["age_ms"],
        220.0
    );
    assert_eq!(
        joint(12)["source_gate_reasons"]["ku"],
        "innovation_rejected"
    );
    assert_eq!(joint(13)["update_sources"], json!(["ku"]));
    assert_eq!(
        joint(14)["source_gate_reasons"]["gnss"],
        "fix_reuses_applied_observations"
    );

    let metrics = |report: &Value| {
        let rows = report["rows"].as_array().unwrap();
        let mut errors = Vec::new();
        let mut inside = 0;
        for row in &rows[..12] {
            let score = &row["position_aiding"]["covariance_consistency"]["imu_ku"]["score"];
            let error = score["position_error_ecef_m"]
                .as_array()
                .unwrap()
                .iter()
                .map(|axis| axis.as_f64().unwrap())
                .fold(0.0_f64, f64::hypot);
            errors.push(error);
            inside += usize::from(score["inside_nominal_95_percent_ellipsoid"] == true);
        }
        errors.sort_by(f64::total_cmp);
        let sigma = rows[11]["position_aiding"]["imu_ku"]["modeled_pv_covariance_ecef"][1][1]
            .as_f64()
            .unwrap()
            .sqrt();
        (errors[(95 * errors.len()).div_ceil(100) - 1], sigma, inside)
    };
    let (old_p95, old_sigma, old_inside) = metrics(&baseline);
    let (p95, sigma, inside) = metrics(&result);
    assert!(p95 < old_p95 && sigma > 2.0 * old_sigma);
    assert_eq!(inside, 12);
    assert!(inside > old_inside);
    println!("Synthetic Ku+IMU reuse A/B: 3D P95 {old_p95:.6} -> {p95:.6} m, final Y sigma {old_sigma:.6} -> {sigma:.6} m, in ellipsoid {old_inside}/12 -> {inside}/12");

    let mut seeded = guarded.clone();
    seeded["inertial_replay"]["initial"]["observation_ids"] = json!([old]);
    let seeded = run(&seeded);
    assert_eq!(
        seeded["position_aiding"]["observation_reuse"]["initial_observation_count"],
        1
    );
    let first = &seeded["rows"][0]["position_aiding"]["imu_gnss_ku"];
    assert_eq!(
        first["source_gate_reasons"],
        json!({"gnss":"fix_reuses_applied_observations","ku":"fix_reuses_applied_observations"})
    );
    assert_eq!(
        first["satellite_aiding_age"]["reason"],
        "no_satellite_observation_applied"
    );

    let mut rinex = guarded.clone();
    let rinex_support = |first, last| {
        json!({
            "observation_sha256":"a".repeat(64),"epochs_by_satellite":{"G03":[[first,last]]},
        })
    };
    let gnss = rinex["inertial_replay"]["position_aiding"]["gnss"]["solutions"]
        .as_array_mut()
        .unwrap();
    for (fix, span) in gnss.iter_mut().zip([[0, 0], [0, 4], [5, 5]]) {
        fix.as_object_mut().unwrap().remove("observation_ids");
        fix["rinex_observations"] = rinex_support(span[0], span[1]);
    }
    let rinex_result = run(&rinex);
    let rows = rinex_result["rows"].as_array().unwrap();
    let joint = |i: usize| &rows[i]["position_aiding"]["imu_gnss_ku"];
    assert_eq!(joint(0)["update_sources"], json!(["gnss", "ku"]));
    assert_eq!(
        joint(11)["source_gate_reasons"]["gnss"],
        "fix_reuses_applied_observations"
    );
    assert_eq!(joint(14)["update_sources"], json!(["gnss"]));
    rinex["inertial_replay"]["initial"]["rinex_observations"] = rinex_support(0, 0);
    let seeded_rinex = run(&rinex);
    assert_eq!(
        seeded_rinex["position_aiding"]["observation_reuse"]["initial_rinex_observations_supplied"],
        true
    );
    assert_eq!(
        seeded_rinex["rows"][0]["position_aiding"]["imu_gnss_ku"]["update_sources"],
        json!(["ku"])
    );

    rinex["inertial_replay"]["initial"]["rinex_observations"] = rinex_support(2, 1);
    let invalid_rinex = invoke(&rinex);
    assert!(!invalid_rinex.status.success());
    assert!(String::from_utf8_lossy(&invalid_rinex.stderr)
        .contains("RINEX position observation digest"));

    let mut invalid = guarded;
    invalid["inertial_replay"]["position_aiding"]["ku"]["solutions"][0]["observation_ids"] =
        json!([old, old]);
    let invalid = invoke(&invalid);
    assert!(!invalid.status.success());
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("position observation IDs"));
}

#[test]
fn calibrated_error_state_replays_a_turn_and_propagates_uncertainty_during_an_outage() {
    use serde_json::{json, Value};
    use starlink_downlink::geodesy::EARTH_ROTATION_RAD_S;
    use std::{fs, process::Command};

    // Analytic diagnostic track with rotating body axes and injected constant IMU biases.
    let utc = |ms: u64| format!("2026-12-05T08:08:{:02}.{:03}Z", 31 + ms / 1000, ms % 1000);
    let position = |t: f64| [6_378_137.0, 2.0 * t + 0.6 * t * t, 0.0];
    let yaw = |t: f64| 0.5 * t + 0.1 * (0.6 * t).sin();
    let gyro_bias = [0.01, -0.015, 0.035];
    let accel_bias = [0.42, -0.60, 0.18];
    let samples: Vec<_> = (0..=60)
        .map(|sample| {
            let ms = sample * 100;
            let t = ms as f64 / 1000.0;
            let (sin, cos) = yaw(t).sin_cos();
            let radial_force = 9.78 - 2.0 * EARTH_ROTATION_RAD_S * (2.0 + 1.2 * t);
            json!({
                "utc":utc(ms),"available_utc":utc(ms+2),
                "gyro_rad_s":[gyro_bias[0],gyro_bias[1],
                    0.5 + 0.06 * (0.6 * t).cos() + EARTH_ROTATION_RAD_S + gyro_bias[2]],
                "specific_force_m_s2":[cos * radial_force + sin * 1.2 + accel_bias[0],
                    -sin * radial_force + cos * 1.2 + accel_bias[1],accel_bias[2]]
            })
        })
        .collect();
    let reference: Vec<_> = (0..=60)
        .map(|sample| {
            json!({
                "utc":utc(sample * 100),"position_ecef_m":position(sample as f64 / 10.0),
                "covariance_ecef_m2":[[0.0025,0,0],[0,0.0025,0],[0,0,0.0025]]
            })
        })
        .collect();
    let lever = [3.0, -0.5, 1.0];
    let solution = |ms: u64, available: u64, antenna: bool| {
        let t = ms as f64 * 1e-3;
        let mut fix = position(t);
        if antenna {
            let (sin, cos) = yaw(t).sin_cos();
            fix[0] += cos * lever[0] - sin * lever[1];
            fix[1] += sin * lever[0] + cos * lever[1];
            fix[2] += lever[2];
        }
        json!({
            "utc":utc(ms),"available_utc":utc(available),"spatial_rank":3,
            "position_ecef_m":fix,"covariance_ecef_m2":[[0.04,0,0],[0,0.04,0],[0,0,0.04]]
        })
    };
    let pass = |millis: &u64| !(3000..=4400).contains(millis);
    let gnss: Vec<_> = (200..=6000)
        .step_by(200)
        .filter(pass)
        .map(|ms| solution(ms, ms + 2, false))
        .collect();
    let ku: Vec<_> = (200..=6000)
        .step_by(200)
        .filter(pass)
        .map(|ms| if ms % 400 == 0 { ms } else { ms - 35 })
        .chain([3200])
        .map(|ms| {
            (
                ms,
                solution(ms, ms + if ms == 3200 { 100 } else { 2 }, true),
            )
        })
        .collect();
    let mut ku = ku;
    ku.sort_unstable_by_key(|(ms, _)| *ms);
    let track = |name, point, fixes| {
        json!({
            "source":name,"time_sync_source":"diagnostic clock","uncertainty_source":"diagnostic position covariance",
            "reference_point":point,"relative_clock_bound_ms":0.1,"solutions":fixes,
        })
    };
    let gnss = track("diagnostic GNSS", "IMU", gnss);
    let mut ku = track(
        "diagnostic Ku",
        "Ku antenna",
        ku.into_iter().map(|(_, fix)| fix).collect(),
    );
    ku["lever_arm"] = json!({
        "source":"diagnostic antenna offset","target_reference_point":"Ku antenna","imu_to_reference_frd_m":lever
    });
    let legacy = json!({
        "raw_imu":{
            "source":"diagnostic IMU","sensor_calibration_source":"diagnostic FRD",
            "time_sync_source":"diagnostic clock","reference_point":"IMU","body_frame":"FRD",
            "relative_clock_bound_ms":0.1,"max_sample_gap_ms":110.0,"samples":samples
        },
        "inertial_replay":{
            "initialization_source":"diagnostic seed","reference_point":"IMU",
            "max_arc_ms":6000.0,"max_output_latency_ms":14.0,
            "initial":{"utc":utc(0),"available_utc":utc(2),"position_ecef_m":position(0.0),
                "velocity_ecef_m_s":[0.0,2.0,0.0],"body_to_ecef_wxyz":[1.0,0.0,0.0,0.0]},
            "position_aiding":{
                "covariance_model_source":"diagnostic legacy covariance","initial_position_sigma_ecef_m":[0.25,0.25,0.25],
                "initial_velocity_sigma_ecef_m_s":[0.5,0.5,0.5],"acceleration_noise_power_ecef_m2_s3":[0.02,0.02,0.02],
                "allow_asynchronous_updates":true,"max_innovation_squared":25.0,"gnss":gnss,"ku":ku
            }
        },
        "independent_position":{
            "source":"diagnostic analytic track","reference_point":"IMU","samples":reference,
            "covariance_audit":{
                "covariance_source":"diagnostic reference covariance",
                "time_alignment_source":"diagnostic analytic clock",
                "reference_point_alignment_source":"diagnostic IMU point",
                "independent_of_replay_inputs":true
            }
        }
    });
    let mut full = legacy.clone();
    let initial_covariance: [[f64; 15]; 15] = std::array::from_fn(|i| {
        let sigma = [0.25_f64, 0.5, 0.12, 0.10, 0.8][i / 3];
        std::array::from_fn(|j| if j == i { sigma.powi(2) } else { 0.0 })
    });
    full["inertial_replay"]["error_state"] = json!({
        "source":"diagnostic initial covariance and IMU noise",
        "gyro_bias_frd_rad_s":[0.0,0.0,0.0],"accelerometer_bias_frd_m_s2":[0.0,0.0,0.0],
        "initial_covariance":initial_covariance,"gyro_white_psd_frd_rad2_per_s":[1e-5,1e-5,1e-5],
        "accelerometer_white_psd_frd_m2_per_s3":[0.02,0.02,0.02],"gyro_bias_walk_psd_frd_rad2_per_s3":[1e-7,1e-7,1e-7],
        "accelerometer_bias_walk_psd_frd_m2_per_s5":[1e-5,1e-5,1e-5],
    });
    let config = full["inertial_replay"]["position_aiding"]
        .as_object_mut()
        .unwrap();
    for key in [
        "covariance_model_source",
        "initial_position_sigma_ecef_m",
        "initial_velocity_sigma_ecef_m_s",
        "acceleration_noise_power_ecef_m2_s3",
    ] {
        config.remove(key);
    }

    let path = std::env::temp_dir().join(format!("leopnt-error-state-{}.json", std::process::id()));
    let run = |fixture: &Value| {
        fs::write(&path, fixture.to_string()).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_starlink-simulate"))
            .args(["gnss-ku", "reference"])
            .arg(&path)
            .output()
            .unwrap();
        fs::remove_file(&path).unwrap();
        output
    };
    let decode = |fixture: &Value| {
        let output = run(fixture);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()["inertial_replay"].clone()
    };
    let baseline = decode(&legacy);
    let result = decode(&full);
    assert_eq!(result["diagnostic"], true);
    assert!(baseline["modeled_state_uncertainty"].is_null());
    assert_eq!(
        result["modeled_state_uncertainty"]["error_state_order"]
            .as_array()
            .unwrap()
            .len(),
        15
    );
    let rows = |report: &Value| report["rows"].as_array().unwrap().clone();
    let baseline_rows = rows(&baseline);
    let modeled_rows = rows(&result);
    let combined = |row: &Value| row["position_aiding"]["imu_gnss_ku"].clone();
    let before_gap = combined(&modeled_rows[27]);
    let during_gap = combined(&modeled_rows[43]);
    assert_eq!(during_gap["position_source"], "imu_propagation");
    assert!(
        during_gap["satellite_aiding_age"]["latest_age_ms"]
            .as_f64()
            .unwrap()
            >= 1600.0
    );
    assert_eq!(
        combined(&modeled_rows[31])["source_gate_reasons"]["ku"],
        "fix_arrived_after_deadline"
    );
    let variance = |row: &Value| row["modeled_error_covariance"][1][1].as_f64().unwrap();
    assert!(variance(&during_gap) > variance(&before_gap));
    assert!(variance(&modeled_rows[43]) > variance(&modeled_rows[0]));
    let last = combined(modeled_rows.last().unwrap());
    let covariance = &last["modeled_error_covariance"];
    for i in 0..15 {
        assert!(covariance[i][i].as_f64().unwrap() > 0.0);
        for j in 0..15 {
            assert_eq!(covariance[i][j], covariance[j][i]);
            if i < 6 && j < 6 {
                assert_eq!(covariance[i][j], last["modeled_pv_covariance_ecef"][i][j]);
            }
        }
    }
    assert_eq!(
        last["modeled_imu_bias_frd"]["provenance"],
        "fitted_nuisance"
    );
    let estimated_bias = last["modeled_imu_bias_frd"]["accelerometer_frd_m_s2"][1]
        .as_f64()
        .unwrap();
    assert!(
        (estimated_bias - accel_bias[1]).abs() < 0.3,
        "{estimated_bias}"
    );
    assert!(
        result["position_aiding"]["asynchronous_applied_updates"]["imu_gnss_ku"]["ku"]
            .as_u64()
            .unwrap()
            > 3
    );
    let audit = &result["position_aiding"]["covariance_consistency"];
    assert_eq!(audit["status"], "available");
    assert!(audit["common_scored_endpoints"].as_u64().unwrap() >= 50);

    let p95 = |mut values: Vec<f64>| {
        values.sort_by(f64::total_cmp);
        values[(95 * values.len()).div_ceil(100) - 1]
    };
    let compare = |prior: &[Value], extended: &[Value]| {
        let (before, after): (Vec<_>, Vec<_>) = prior
            .iter()
            .zip(extended)
            .filter_map(|(a, b)| {
                a["position_aiding"]["common_displacement_errors_m"][3]
                    .as_f64()
                    .zip(b["position_aiding"]["common_displacement_errors_m"][3].as_f64())
            })
            .unzip();
        let count = before.len();
        assert!(count >= 50);
        (count, p95(before), p95(after))
    };
    let (count, before, after) = compare(&baseline_rows, &modeled_rows);
    eprintln!("diagnostic turn, {count} common epochs: {before:.6} -> {after:.6} m");
    eprintln!(
        "ECEF Y variance during dropout: {:.6} -> {:.6} m^2",
        variance(&before_gap),
        variance(&during_gap)
    );
    assert!(after < before * 0.75, "{before} -> {after}");

    // Correct the same biases at input for the legacy branch and from the calibration
    // for the error-state branch. The remaining IMU and satellite samples are identical.
    let mut known = legacy;
    for sample in known["raw_imu"]["samples"].as_array_mut().unwrap() {
        for (field, bias) in [
            ("gyro_rad_s", gyro_bias),
            ("specific_force_m_s2", accel_bias),
        ] {
            for (value, offset) in sample[field].as_array_mut().unwrap().iter_mut().zip(bias) {
                *value = json!(value.as_f64().unwrap() - offset);
            }
        }
    }
    let mut calibrated = full.clone();
    calibrated["inertial_replay"]["error_state"]["gyro_bias_frd_rad_s"] = json!(gyro_bias);
    calibrated["inertial_replay"]["error_state"]["accelerometer_bias_frd_m_s2"] = json!(accel_bias);
    let known = rows(&decode(&known));
    let calibrated = rows(&decode(&calibrated));
    assert_eq!(
        known[0]["body_to_ecef_wxyz"],
        calibrated[0]["body_to_ecef_wxyz"]
    );
    assert_eq!(
        known[0]["velocity_ecef_m_s"],
        calibrated[0]["velocity_ecef_m_s"]
    );
    let (count, before, after) = compare(&known, &calibrated);
    eprintln!(
        "diagnostic turn with known biases, {count} common epochs: {before:.6} -> {after:.6} m"
    );
    assert!(before < 0.02 && after < 0.02, "{before} -> {after}");

    full["inertial_replay"]["error_state"]["initial_covariance"][0][0] = json!(-1.0);
    let invalid = run(&full);
    assert!(!invalid.status.success());
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("initial inertial error covariance"));
}

#[test]
fn satellite_replay_compares_standalone_and_joint_positions_without_imu() {
    use serde_json::{json, Value};
    use std::{fs, process::Command};

    let x = starlink_downlink::geodesy::WGS84_A;
    let stamp = |millis: u64, fraction_ns: f64| json!({"gps_ns":(100_000_000_000 + millis * 1_000_000).to_string(), "fraction_ns":fraction_ns});
    let covariance = json!([[4.0, 0.0, 0.0], [0.0, 4.0, 0.0], [0.0, 0.0, 4.0]]);
    let fix = |millis, fraction, ready, position, rank, covariance: &Value| {
        json!({
            "epoch_gps":stamp(millis, fraction), "available_gps":stamp(ready, 0.0),
            "position_ecef_m":position, "spatial_rank":rank, "covariance_ecef_m2":covariance
        })
    };
    let channel = |name, solutions| {
        json!({
            "source":name, "time_sync_source":"synthetic shared GPST", "uncertainty_source":"synthetic covariance",
            "reference_point":"common antenna", "relative_clock_bound_ms":0.5, "solutions":solutions,
        })
    };
    let mut gnss = channel(
        "synthetic GNSS",
        vec![
            fix(100, 0.125, 105, [x + 2.0, 4.0, 0.0], 3, &covariance),
            fix(120, 0.0, 125, [x + 30.0, 0.0, 0.0], 3, &covariance),
            fix(250, 0.0, 449, [x + 2.0, 0.0, 0.0], 3, &covariance),
            fix(480, 0.0, 520, [x + 2.0, 2.0, 0.0], 3, &covariance),
            fix(650, 0.0, 660, [x, 0.0, 0.0], 3, &Value::Null),
            fix(900, 0.0, 910, [x + 2.0, 100.0, 0.0], 3, &covariance),
        ],
    );
    gnss["solutions"][1]["completed_gps"] = stamp(124, 0.0);
    let mut ku = channel(
        "synthetic Ku",
        vec![
            fix(100, 0.125, 107, [x + 2.0, -4.0, 0.0], 3, &covariance),
            fix(250, 0.0, 452, [x + 1.0, 0.0, 0.0], 3, &covariance),
            fix(497, 0.0, 530, [x + 2.0, -2.0, 0.0], 3, &covariance),
            fix(650, 0.0, 661, [x, 0.0, 0.0], 2, &covariance),
            fix(900, 0.0, 910, [x + 2.0, -100.0, 0.0], 3, &covariance),
            fix(1200, 0.0, 1210, [x, 0.0, 0.0], 3, &covariance),
        ],
    );
    ku["solutions"][3]["spatial_condition_number"] = json!(8.0);
    let original = json!({"satellite_replay":{
        "schedule":{"source":"synthetic 5 Hz plan","first_epoch_gps":stamp(0, 0.0),
            "period_ns":200_000_000,"period_count":6,"deadline_after_window_ms":50.0},
        "reference_point":"common antenna","coordinate_alignment_source":"synthetic common WGS84 ECEF",
        "max_difference_squared":16.0,"gnss":gnss,"ku":ku,
        "reference":{
            "source":"synthetic RTK","reference_point":"common antenna",
            "alignment_source":"synthetic shared antenna and clock","independent_of_solutions":true,
            "limits":{"max_skew_ms":5.0,"max_speed_m_s":0.0,"reference_position_bound_m":0.0,"relative_clock_bound_ms":0.0},
            "rtk_text":format!("% GPST x-ecef(m) y-ecef(m) z-ecef(m) Q\n0 100.100000000125 {x} 0 0 1\n0 100.12 {x} 0 0 1\n0 100.25 {x} 0 0 1\n0 100.48 {x} 0 0 2\n0 100.497 {x} 0 0 1\n0 100.9 {x} 0 0 1\n")
        },
    }});
    let path = std::env::temp_dir().join(format!(
        "leopnt-satellite-replay-{}.json",
        std::process::id()
    ));
    let replay = |input: &Value| {
        fs::write(&path, serde_json::to_vec(input).unwrap()).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_starlink-simulate"))
            .args(["gnss-ku", "reference"])
            .arg(&path)
            .output()
            .unwrap();
        fs::remove_file(&path).unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let report = replay(&original);
    assert!(report["inertial_replay"].is_null());
    let track = &report["satellite_replay"];
    let rows = &track["rows"];
    assert_eq!(track["diagnostic"], true);
    assert_eq!(track["schedule"]["period_count"], 6);
    assert_eq!(track["schedule"]["windows_without_input_records"], 1);
    assert_eq!(track["sources"]["ku"]["outside_planned_windows"], 1);
    assert_eq!(track["reference"]["nonfixed_rtk_rows"], 1);
    assert!(track["hardware_publication"].is_null());
    assert_eq!(track["branches"]["gnss"]["admitted_fixes"], 4);
    assert_eq!(track["branches"]["ku"]["admitted_fixes"], 3);
    assert_eq!(track["branches"]["gnss_ku"]["admitted_fixes"], 1);
    assert_eq!(
        track["branches"]["gnss_ku"]["longest_run_without_admitted_fix_ms"],
        1000.0
    );
    assert_eq!(rows[0]["gnss"]["observation_epoch"], stamp(120, 0.0));
    assert_eq!(rows[0]["gnss"]["solver_completed_epoch"], stamp(124, 0.0));
    assert_eq!(rows[0]["gnss"]["inputs_ready_epoch"], stamp(125, 0.0));
    assert_eq!(rows[0]["gnss_ku"]["observation_epoch"], stamp(100, 0.125));
    assert_eq!(rows[0]["gnss_ku"]["inputs_ready_epoch"], stamp(107, 0.0));
    assert!(rows[0]["gnss_ku"]["solver_completed_epoch"].is_null());
    assert_eq!(
        rows[0]["gnss_ku"]["position_ecef_m"],
        json!([x + 2.0, 0.0, 0.0])
    );
    assert_eq!(rows[1]["ku"]["reason"], "solution_arrived_after_deadline");
    assert_eq!(
        rows[2]["gnss_ku"]["reason"],
        "no_time_compatible_satellite_pair"
    );
    assert_eq!(
        rows[3]["gnss"]["reason"],
        "position_covariance_missing_or_invalid"
    );
    assert_eq!(rows[3]["ku"]["rank"], 2);
    assert_eq!(rows[3]["ku"]["status"], "underdetermined");
    assert_eq!(rows[3]["ku"]["spatial_condition_number"], 8.0);
    assert!(rows[3]["ku"]["position_ecef_m"].is_null());
    assert_eq!(rows[4]["gnss_ku"]["reason"], "gnss_ku_disagreement");
    let paired = &track["paired_comparison"];
    assert_eq!(paired["common_same_epoch_scored_windows"], 1);
    assert_eq!(
        paired["same_epoch_errors"]["gnss_ku"]["p95_position_error_bands_m"][2],
        json!([2.0, 2.0])
    );
    for branch in ["gnss", "ku"] {
        let value = paired["same_epoch_errors"][branch]["p95_position_error_bands_m"][2][0]
            .as_f64()
            .unwrap();
        assert!((value - 20.0_f64.sqrt()).abs() < 1e-15);
    }
    assert_eq!(
        paired["p95_gain_vs_gnss_outcome"][2],
        "improvement_exceeds_reference_bounds"
    );

    let mut uncertain = original.clone();
    uncertain["satellite_replay"]["ku"]["solutions"][1]["available_gps"] = stamp(450, 0.0);
    let result = replay(&uncertain);
    assert_eq!(
        result["satellite_replay"]["rows"][1]["ku"]["reason"],
        "solution_deadline_uncertain"
    );
    assert_eq!(
        result["satellite_replay"]["rows"][1]["ku"]["inputs_ready_epoch"],
        stamp(450, 0.0)
    );

    let mut shared_reference = original.clone();
    shared_reference["satellite_replay"]["reference"]["rtk_text"] = Value::Null;
    shared_reference["independent_position"] = json!({
        "source":"synthetic independent trajectory","reference_point":"common antenna",
        "samples":[{"utc":"1980-01-06T00:01:40.100Z","position_ecef_m":[x,0.0,0.0]}],
    });
    let result = replay(&shared_reference);
    let reference = &result["satellite_replay"];
    assert_eq!(
        reference["reference"]["source"],
        "synthetic independent trajectory"
    );
    assert_eq!(
        reference["paired_comparison"]["common_same_epoch_scored_windows"],
        1
    );
    assert!(reference["reference"]["rtk_text_sha256"].is_null());

    let mut asynchronous = original.clone();
    asynchronous["satellite_replay"]["motion_bound"] = json!({
        "source":"synthetic motion envelope","max_skew_ms":20.0,"speed_upper_m_s":4.0,
    });
    let result = replay(&asynchronous);
    let track = &result["satellite_replay"];
    let joint = &track["rows"][2]["gnss_ku"];
    assert_eq!(track["branches"]["gnss_ku"]["admitted_fixes"], 2);
    assert_eq!(
        track["paired_comparison"]["common_same_epoch_scored_windows"],
        1
    );
    assert_eq!(joint["observation_epoch"], stamp(497, 0.0));
    assert_eq!(
        joint["joint_inputs"]["gnss_observation_epoch"],
        stamp(480, 0.0)
    );
    assert_eq!(joint["joint_inputs"]["nominal_epoch_skew_ms"], 17.0);
    let allowance = &joint["joint_inputs"]["source_motion_allowance_m"];
    assert!((allowance[0].as_f64().unwrap() - 0.070).abs() < 1e-12);
    assert!((allowance[1].as_f64().unwrap() - 0.002).abs() < 1e-12);
    assert_eq!(
        joint["uncertainty"]["kind"],
        "conditional_second_moment_bound"
    );
    assert!(
        joint["uncertainty"]["matrix_ecef_m2"][0][0]
            .as_f64()
            .unwrap()
            > 8.0
    );

    let mut same = original;
    same["satellite_replay"]["ku"]["solutions"][0]["position_ecef_m"] = json!([x + 2.0, 4.0, 0.0]);
    let result = replay(&same);
    assert_eq!(
        result["satellite_replay"]["paired_comparison"]["p95_gain_vs_ku_outcome"][2],
        "no_improvement"
    );
    same["satellite_replay"]["reference"]["independent_of_solutions"] = json!(false);
    let result = replay(&same);
    let track = &result["satellite_replay"];
    assert_eq!(
        track["reference_reason"],
        "reference_independence_not_declared"
    );
    assert_eq!(track["branches"]["gnss_ku"]["admitted_fixes"], 1);
    assert_eq!(track["branches"]["gnss_ku"]["scored_fixes"], 0);
    assert!(track["paired_comparison"]["p95_gain_vs_ku_bands_m"].is_null());
}

#[test]
fn shared_dynamic_comparison_scores_turn_outage_and_recovery_from_the_same_tracks() {
    use serde_json::{json, Value};
    use starlink_downlink::geodesy::{EARTH_ROTATION_RAD_S, WGS84_A};
    use std::{fs, process::Command};

    // Synthetic synchronized data with a rotating two-metre class antenna offset.
    let stamp = |ms: u64| format!("2026-12-05T08:08:{:02}.{:03}Z", 31 + ms / 1000, ms % 1000);
    let antenna = "synthetic shared antenna";
    let lever = [1.5, 0.5, 0.25];
    let yaw = |time: f64| 0.4 * time;
    let true_antenna = |ms: u64| {
        let time = ms as f64 * 1e-3;
        let (sin, cos) = yaw(time).sin_cos();
        [
            WGS84_A + cos * lever[0] - sin * lever[1],
            2.0 * time + sin * lever[0] + cos * lever[1],
            lever[2],
        ]
    };
    let solution = |ms, received, noise| {
        let mut position = true_antenna(ms);
        position[1] += noise;
        json!({
            "utc":stamp(ms),"available_utc":stamp(received),"position_ecef_m":position,"spatial_rank":3,
            "covariance_ecef_m2":[[0.16,0,0],[0,0.16,0],[0,0,0.16]],
        })
    };
    let make_track = |source, noisy: bool, include_late: bool| {
        let mut fixes: Vec<_> = (200..=3200)
            .step_by(200)
            .filter(|ms| !(1400..=1800).contains(ms))
            .map(|ms| {
                let noise = if !noisy {
                    0.0
                } else if ms % 400 == 0 {
                    0.32
                } else {
                    -0.32
                };
                (ms, solution(ms, ms + 2, noise))
            })
            .collect();
        if include_late {
            // The ordinary IMU endpoint deadline is 1750 ms. The shared schedule cutoff is 1740 ms.
            fixes.push((1690, solution(1690, 1745, 0.12)));
            fixes.sort_unstable_by_key(|(ms, _)| *ms);
        }
        json!({
            "source":source,"time_sync_source":"synthetic common clock","uncertainty_source":"synthetic covariance",
            "reference_point":antenna,"relative_clock_bound_ms":0.0,
            "solutions":fixes.into_iter().map(|(_, fix)| fix).collect::<Vec<_>>(),
        })
    };
    let samples: Vec<_> = (0..=3200)
        .step_by(100)
        .map(|ms| {
            let (sin, cos) = yaw(ms as f64 * 1e-3).sin_cos();
            let radial = 9.780 - 4.0 * EARTH_ROTATION_RAD_S;
            json!({"utc":stamp(ms),"available_utc":stamp(ms + 1),
            "gyro_rad_s":[0.0,0.0,0.4 + EARTH_ROTATION_RAD_S],
            "specific_force_m_s2":[cos * radial,-sin * radial,0.0]})
        })
        .collect();
    let independent: Vec<_> = (0..=3200)
        .step_by(100)
        .map(|ms| json!({"utc":stamp(ms),"position_ecef_m":true_antenna(ms)}))
        .collect();
    let covariance: [[f64; 15]; 15] =
        std::array::from_fn(|i| std::array::from_fn(|j| if i == j { 0.04 } else { 0.0 }));
    let base = json!({
        "independent_position":{"source":"synthetic independent position","reference_point":antenna,"samples":independent},
        "raw_imu":{"source":"synthetic IMU","sensor_calibration_source":"synthetic FRD calibration",
            "time_sync_source":"synthetic common clock","relative_clock_bound_ms":0.0,"max_sample_gap_ms":110,
            "reference_point":"IMU","body_frame":"FRD","samples":samples},
        "inertial_replay":{
            "initialization_source":"synthetic initial state","reference_point":"IMU","max_arc_ms":3200,
            "max_output_latency_ms":50,"initial":{"utc":stamp(0),"available_utc":stamp(1),
                "position_ecef_m":[WGS84_A,0,0],"velocity_ecef_m_s":[0,2,0],"body_to_ecef_wxyz":[1,0,0,0]},
            "reference_lever_arm":{"source":"synthetic known lever arm","target_reference_point":antenna,"imu_to_reference_frd_m":lever},
            "position_aiding":{"allow_asynchronous_updates":true,"max_innovation_squared":25},
            "error_state":{"source":"synthetic 15-state covariance","initial_covariance":covariance,
                "gyro_bias_frd_rad_s":[0,0,0],"accelerometer_bias_frd_m_s2":[0,0,0],
                "gyro_white_psd_frd_rad2_per_s":[1e-5,1e-5,1e-5],"accelerometer_white_psd_frd_m2_per_s3":[0.02,0.02,0.02],
                "gyro_bias_walk_psd_frd_rad2_per_s3":[1e-7,1e-7,1e-7],"accelerometer_bias_walk_psd_frd_m2_per_s5":[1e-4,1e-4,1e-4]}
        },
        "satellite_replay":{
            "schedule":{"source":"synthetic planned 5 Hz windows","first_utc":stamp(100),
                "period_ns":200000000,"period_count":16,"deadline_after_window_ms":40},
            "reference_point":antenna,"coordinate_alignment_source":"synthetic WGS84 ECEF alignment",
            "gnss":make_track("synthetic GNSS",true,false),"ku":make_track("synthetic Ku",true,true),
            "max_difference_squared":16,
            "reference":{"reference_point":antenna,"alignment_source":"synthetic GPST and antenna",
                "independent_of_solutions":true,"limits":{"max_skew_ms":20,"max_speed_m_s":5,
                    "relative_clock_bound_ms":0,"reference_position_bound_m":0}},
            "inertial_comparison":{"reference_independent_of_inertial_inputs":true,"segments":[
                {"label":"Turn","source":"synthetic scheduled turn","phase":"turn","first_period":0,"period_count":6},
                {"label":"Loss","source":"synthetic scheduled loss","phase":"satellite_outage","first_period":6,"period_count":3},
                {"label":"Recovery","source":"synthetic scheduled restoration","phase":"recovery","first_period":9,"period_count":7}
            ]}
        }
    });
    let path = std::env::temp_dir().join(format!(
        "leopnt-dynamic-comparison-{}.json",
        std::process::id()
    ));
    let run = |manifest: &Value| {
        fs::write(&path, manifest.to_string()).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_starlink-simulate"))
            .args(["gnss-ku", "reference"])
            .arg(&path)
            .output()
            .unwrap();
        fs::remove_file(&path).unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let native = run(&base);
    let comparison = &native["satellite_replay"]["inertial_comparison"];
    let overview = &comparison["overview"];
    assert_eq!(
        comparison["satellite_input_binding"],
        "same_tracks_and_declared_window_deadlines"
    );
    assert_eq!(overview["satellite_joint"]["admitted_fixes"], 13);
    assert_eq!(overview["inertial_aided"]["admitted_fixes"], 16);
    assert_eq!(overview["paired"]["common_scored_windows"], 13);
    assert_eq!(
        overview["paired"]["p95_improvement_outcome"][2],
        "degradation_exceeds_reference_bounds"
    );
    let loss = &comparison["segments"][1]["metrics"];
    assert_eq!(loss["inertial_fixes_without_satellite_joint"], 3);
    assert_eq!(loss["inertial_aided"]["scored_fixes"], 3);
    assert!(loss["paired"]["p95_improvement_bands_m"].is_null());
    assert!(
        loss["inertial_continuity"]["modeled_sigma_change_ecef_m"][1]
            .as_f64()
            .unwrap()
            > 0.0
    );
    assert_eq!(
        loss["inertial_continuity"]["longest_age_since_satellite_update_ms"],
        600.0
    );
    assert_eq!(
        comparison["rows"][8]["inertial"]["position_source"],
        "imu_propagation"
    );
    assert!(comparison["rows"][8]["inertial"]["hardware_publication"].is_null());
    let recovery = &comparison["segments"][2]["metrics"]["recovery"];
    assert_eq!(
        recovery["first_satellite_joint_epoch_from_segment_start_ms"],
        100.0
    );
    for source in ["gnss", "ku"] {
        assert_eq!(
            recovery["first_inertial_position_with_new_aiding_by_source"][source]
                ["position_epoch_from_segment_start_ms"],
            100.0
        );
    }
    assert_eq!(
        native["inertial_replay"]["rows"][16]["position_aiding"]["imu_gnss_ku"]
            ["source_gate_reasons"]["ku"],
        "solution_arrived_after_deadline"
    );

    let browser_request =
        json!({"operation":"satellite_position_replay","manifest_json":base.to_string()});
    let browser = starlink_downlink::simulation::browser::execute(
        &serde_json::to_vec(&browser_request).unwrap(),
    )
    .unwrap();
    assert_eq!(browser["inertial_comparison"], *comparison);

    let mut interrupted = base.clone();
    interrupted["raw_imu"]["samples"]
        .as_array_mut()
        .unwrap()
        .retain(|sample| {
            let utc = sample["utc"].as_str().unwrap();
            utc <= stamp(800).as_str() || utc >= stamp(1300).as_str()
        });
    let without_restart = run(&interrupted);
    let at_epoch = |report: &Value, ms| {
        report["inertial_replay"]["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["utc"] == stamp(ms))
            .unwrap()
            .clone()
    };
    assert_eq!(
        at_epoch(&without_restart, 1500)["reason"],
        "requires_new_initial_state_after_discontinuity"
    );
    assert_eq!(
        without_restart["satellite_replay"]["inertial_comparison"]["overview"]["inertial_aided"]
            ["admitted_fixes"],
        4
    );
    let (sin, cos) = (yaw(1.3) / 2.0).sin_cos();
    let mut fresh_error_state = base["inertial_replay"]["error_state"].clone();
    fresh_error_state["initial_covariance"][0][0] = json!(0.64);
    interrupted["inertial_replay"]["reinitializations"] = json!([{
        "initialization_source":"synthetic independent state at the second arc",
        "relative_clock_bound_ms":2.0,
        "initial":{"utc":stamp(1300),"available_utc":stamp(1449),
            "position_ecef_m":[WGS84_A,2.6,0],"velocity_ecef_m_s":[0,2,0],
            "body_to_ecef_wxyz":[cos,0,0,sin]},
        "error_state":fresh_error_state,
    }]);
    let resumed = run(&interrupted);
    assert_eq!(
        at_epoch(&resumed, 1300)["reason"],
        "imu_sample_gap_exceeds_bound"
    );
    assert_eq!(
        at_epoch(&resumed, 1400)["reason"],
        "input_arrived_after_deadline"
    );
    let first_resumed = at_epoch(&resumed, 1500);
    assert_eq!(first_resumed["status"], "available");
    assert!(
        first_resumed["position_aiding"]["imu_gnss_ku"]["modeled_error_covariance"][0][0]
            .as_f64()
            .unwrap()
            > 0.5
    );
    assert_eq!(
        first_resumed["position_aiding"]["imu_gnss_ku"]["satellite_aiding_age"]["reason"],
        "no_satellite_observation_applied"
    );
    let resumed_comparison = &resumed["satellite_replay"]["inertial_comparison"];
    assert_eq!(
        resumed_comparison["overview"]["inertial_aided"]["admitted_fixes"],
        11
    );
    assert_eq!(
        resumed_comparison["inertial_reinitializations"][0]["initialization_source"],
        "synthetic independent state at the second arc"
    );
    assert_eq!(
        resumed_comparison["inertial_reinitializations"][0]["relative_clock_bound_ms"],
        2.0
    );
    assert_eq!(
        resumed_comparison["unused_inertial_reinitializations"],
        json!([])
    );
    let browser_request =
        json!({"operation":"satellite_position_replay","manifest_json":interrupted.to_string()});
    let browser = starlink_downlink::simulation::browser::execute(
        &serde_json::to_vec(&browser_request).unwrap(),
    )
    .unwrap();
    assert_eq!(browser["inertial_comparison"], *resumed_comparison);

    let mut seeded_with_gnss = interrupted.clone();
    seeded_with_gnss["inertial_replay"]["reinitializations"][0]["initial"]["observation_ids"] =
        json!(["synthetic restart observation"]);
    let fixes = seeded_with_gnss["satellite_replay"]["gnss"]["solutions"]
        .as_array_mut()
        .unwrap();
    let used_in_seed = fixes
        .iter_mut()
        .find(|fix| fix["utc"] == stamp(2000))
        .unwrap();
    used_in_seed["observation_ids"] = json!(["synthetic restart observation"]);
    let reused = run(&seeded_with_gnss);
    assert_eq!(
        at_epoch(&reused, 2000)["position_aiding"]["imu_gnss_ku"]["source_gate_reasons"]["gnss"],
        "fix_reuses_applied_observations"
    );
    let mut wrong_epoch = interrupted.clone();
    wrong_epoch["inertial_replay"]["reinitializations"][0]["initial"]["utc"] = json!(stamp(1301));
    let request =
        json!({"operation":"satellite_position_replay","manifest_json":wrong_epoch.to_string()});
    let result =
        starlink_downlink::simulation::browser::execute(&serde_json::to_vec(&request).unwrap());
    assert!(result
        .unwrap_err()
        .to_string()
        .contains("must match a recorded IMU sample"));

    assert!(comparison["delivery_trace"].is_null());
    let origin: u64 = comparison["rows"][0]["inertial"]["estimate_epoch"]["gps_ns"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    let gps = |offset_ns: i64| json!({"gps_ns":origin.checked_add_signed(offset_ns).unwrap().to_string(),"fraction_ns":0});

    let mut timed = base.clone();
    let satellite = &mut timed["satellite_replay"];
    satellite["schedule"]["period_count"] = json!(2);
    satellite["inertial_comparison"]["segments"] = json!([]);
    for source in ["gnss", "ku"] {
        satellite[source]["solutions"][0]["available_utc"] = json!(stamp(237));
    }
    timed["inertial_replay"]["max_arc_ms"] = json!(500);
    fs::write(&path, timed.to_string()).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_starlink-simulate"))
        .args(["gnss-ku", "fusion-timing"])
        .arg(&path)
        .output()
        .unwrap();
    #[cfg(windows)]
    let process_output = Command::new(env!("CARGO_BIN_EXE_starlink-simulate"))
        .args(["gnss-ku", "fusion-timing"])
        .arg(&path)
        .arg("--consumer-process")
        .env_remove("LEOPNT_HOST_CAPTURE_SESSION")
        .output()
        .unwrap();
    fs::remove_file(&path).unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let actual: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(actual["timing_scope"], "native_monotonic_clock_replay");
    assert!(actual["hardware_publication"].is_null());
    let trace = &actual["delivery_trace_input"];
    assert_eq!(trace["require_replay_input_binding"], true);
    let receipt_rows = trace["rows"].as_array().unwrap();
    assert_eq!(receipt_rows.len(), 2);
    let ns = |event: &Value| event["gps_ns"].as_str().unwrap().parse::<u64>().unwrap();
    assert!(ns(&receipt_rows[0]["solver"]["epoch"]) >= ns(&gps(37_000_000)));
    assert!(ns(&trace["consumer_observation"]["until"]) >= ns(&gps(300_000_000)));
    for row in receipt_rows {
        assert_eq!(
            row["solver"]["payload_json"],
            row["consumer"]["payload_json"]
        );
        assert!(ns(&row["consumer"]["epoch"]) >= ns(&row["solver"]["epoch"]));
        let payload: Value = serde_json::from_str(row["solver"]["payload_json"].as_str().unwrap()).unwrap();
        assert_eq!(payload["replay_input_sha256"], actual["replay_input_sha256"]);
    }
    timed["satellite_replay"]["inertial_comparison"]["delivery_trace"] = trace.clone();
    let audited = run(&timed);
    assert_eq!(
        audited["satellite_replay"]["inertial_comparison"]["delivery_trace"],
        actual["delivery_trace"]
    );
    assert_eq!(actual["delivery_trace"]["replay_input_binding"]["matching_solver_and_consumer_payloads"], 2);
    let mut different_inputs = timed.clone();
    different_inputs["raw_imu"]["source"] = json!("diagnostic substitute input source");
    let wrong_context = run(&different_inputs);
    let wrong_trace = &wrong_context["satellite_replay"]["inertial_comparison"]["delivery_trace"];
    assert_eq!(wrong_trace["on_time_periods"], 0);
    assert_eq!(wrong_trace["recorded_outcomes"]["solver_payload_replay_input_digest_mismatch"], 2);
    assert_eq!(wrong_trace["completion_to_consumer_samples"], 0);
    let mut missing_digest = timed.clone();
    for row in missing_digest["satellite_replay"]["inertial_comparison"]["delivery_trace"]["rows"].as_array_mut().unwrap() {
        let mut payload: Value = serde_json::from_str(row["solver"]["payload_json"].as_str().unwrap()).unwrap();
        payload.as_object_mut().unwrap().remove("replay_input_sha256");
        let payload = json!(payload.to_string());
        row["solver"]["payload_json"] = payload.clone();
        row["consumer"]["payload_json"] = payload;
    }
    let missing = run(&missing_digest);
    let missing_trace = &missing["satellite_replay"]["inertial_comparison"]["delivery_trace"];
    assert_eq!(missing_trace["recorded_outcomes"]["solver_payload_replay_input_digest_missing"], 2);
    assert_eq!(missing_trace["on_time_periods"], 0);

    #[cfg(windows)]
    {
        assert!(process_output.status.success(), "{}", String::from_utf8_lossy(&process_output.stderr));
        let process: Value = serde_json::from_slice(&process_output.stdout).unwrap();
        assert_eq!(process["timing_scope"], "native_cross_process_pipe_replay");
        assert!(process["hardware_publication"].is_null());
        let host = &process["host_receipts"];
        assert_ne!(host["solver_process_id"], host["consumer_process_id"]);
        let tick = |value: &Value| value.as_str().unwrap().parse::<u64>().unwrap();
        let origin_tick = tick(&host["solver_host_monotonic"]["start_tick"]);
        let frequency = tick(&host["solver_host_monotonic"]["ticks_per_second"]);
        assert_eq!(host["solver_host_monotonic"]["capture_session"], host["consumer_host_monotonic"]["capture_session"]);
        assert!(tick(&host["consumer_host_monotonic"]["start_tick"]) <= origin_tick);
        let pipe_trace = &process["delivery_trace_input"];
        let pipe_rows = pipe_trace["rows"].as_array().unwrap();
        assert_eq!(pipe_rows.len(), receipt_rows.len());
        for ((row, host_row), queue_row) in pipe_rows.iter().zip(host["rows"].as_array().unwrap()).zip(receipt_rows) {
            assert_eq!(row["period"], host_row["period"]);
            assert_eq!(row["solver"]["payload_json"], queue_row["solver"]["payload_json"]);
            assert_eq!(row["solver"]["payload_json"], row["consumer"]["payload_json"]);
            let receipt = tick(&host_row["consumer_received_tick"]);
            assert!(receipt > tick(&host_row["solver_completed_tick"]));
            let elapsed_ns = u128::from(receipt - origin_tick) * 1_000_000_000 / u128::from(frequency);
            assert_eq!(u128::from(ns(&row["consumer"]["epoch"]) - ns(&pipe_trace["consumer_observation"]["from"])), elapsed_ns);
        }
        timed["satellite_replay"]["inertial_comparison"]["delivery_trace"] = pipe_trace.clone();
        let audited = run(&timed);
        assert_eq!(audited["satellite_replay"]["inertial_comparison"]["delivery_trace"], process["delivery_trace"]);
        fs::write(&path, timed.to_string()).unwrap();
        let cli = Command::new(env!("CARGO_BIN_EXE_starlink-simulate"))
            .args(["gnss-ku", "fusion-audit"])
            .arg(&path)
            .output()
            .unwrap();
        fs::remove_file(&path).unwrap();
        assert!(cli.status.success(), "{}", String::from_utf8_lossy(&cli.stderr));
        let output: Value = serde_json::from_slice(&cli.stdout).unwrap();
        assert_eq!(output["status"], "available");
        assert_eq!(output["delivery_trace"], process["delivery_trace"]);
    }

    let deliveries = |comparison: &Value, solve_delay_ns: i64| -> Vec<Value> {
        comparison["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                let period = row["period"].as_i64().unwrap();
                let endpoint = &row["inertial"];
                let payload = json!({
                    "estimate_epoch":endpoint["estimate_epoch"],"position_ecef_m":endpoint["position_ecef_m"],
                    "covariance_ecef_m2":endpoint["uncertainty"]["matrix_ecef_m2"],
                    "last_applied_satellite_epochs":endpoint["last_applied_satellite_epochs"],
                }).to_string();
                let complete = period * 200_000_000 + solve_delay_ns;
                json!({"period":period,"solver":{"epoch":gps(complete),"payload_json":payload},
                    "consumer":{"epoch":gps(complete + 10_000_000),"payload_json":payload}})
            })
            .collect()
    };
    let mut delivery_manifest = base.clone();
    let trace = &mut delivery_manifest["satellite_replay"]["inertial_comparison"]["delivery_trace"];
    *trace = json!({
        "solver_log_source":"synthetic solver events","consumer_log_source":"synthetic consumer events",
        "clock_alignment_source":"synthetic common GPST","solver_relative_clock_bound_ms":0,
        "consumer_relative_clock_bound_ms":0,"consumer_observation":{"from":gps(-100_000_000),"until":gps(3_100_000_000)},
        "rows":deliveries(comparison, 10_000_000),
    });
    let healthy = run(&delivery_manifest);
    let comparison_with_delivery = &healthy["satellite_replay"]["inertial_comparison"];
    assert!(comparison_with_delivery["hardware_publication"].is_null());
    let delivery_report = &comparison_with_delivery["delivery_trace"];
    assert_eq!(delivery_report["on_time_periods"], 16);
    assert_eq!(delivery_report["confirmed_fresh_receipts"], 16);
    assert!(delivery_report["aiding_freshness"].is_null());
    assert_eq!(delivery_report["completion_to_consumer_samples"], 16);
    assert_eq!(
        delivery_report["p95_completion_to_consumer_bounds_ms"],
        json!([10.0, 10.0])
    );
    let ready = ns(&comparison["rows"][0]["inertial"]["inputs_ready_epoch"]);
    let first_ready_ms = (ready as i64 - origin as i64) as f64 * 1e-6;
    let first_latency = &delivery_report["rows"][0]["causal_latency"];
    assert_eq!(first_latency["estimate_to_consumer_bounds_ms"], json!([20.0, 20.0]));
    assert_eq!(
        first_latency["inputs_ready_to_completion_bounds_ms"],
        json!([10.0 - first_ready_ms, 10.0 - first_ready_ms])
    );
    assert_eq!(delivery_report["causal_latency"]["sample_count"], 16);
    assert_eq!(
        delivery_report["longest_run_without_confirmed_delivery_ns"],
        0
    );
    assert_eq!(
        delivery_report["rolling_on_time_consumer_cadence"]
            ["every_complete_window_has_exactly_one_receipt"],
        true
    );
    let mut narrow_observation = delivery_manifest.clone();
    let trace = &mut narrow_observation["satellite_replay"]["inertial_comparison"]["delivery_trace"];
    trace["consumer_relative_clock_bound_ms"] = json!(0.5);
    trace["consumer_observation"] = json!({"from":gps(19_750_000),"until":gps(3_020_250_000)});
    let narrow_report = run(&narrow_observation);
    let narrow = &narrow_report["satellite_replay"]["inertial_comparison"]["delivery_trace"];
    assert_eq!(narrow["on_time_periods"], 14);
    assert_eq!(narrow["confirmed_fresh_receipts"], 14);
    assert_eq!(narrow["causal_latency"]["sample_count"], 14);
    assert_eq!(narrow["recorded_outcomes"]["consumer_event_observation_boundary_uncertain"], 2);
    for i in [0, 15] {
        assert!(narrow["rows"][i]["causal_latency"].is_null());
    }

    let mut gapped_observation = delivery_manifest.clone();
    let trace = &mut gapped_observation["satellite_replay"]["inertial_comparison"]["delivery_trace"];
    trace["consumer_observation_gaps"] = json!([{"from":gps(200_000_000),"until":gps(600_000_000)}]);
    let gapped_report = run(&gapped_observation);
    let gapped = &gapped_report["satellite_replay"]["inertial_comparison"]["delivery_trace"];
    assert_eq!(gapped["on_time_periods"], 14);
    assert_eq!(gapped["recorded_outcomes"]["consumer_event_in_observation_gap"], 2);
    assert_eq!(gapped["consumer_observation_segmentation"]["observed_planned_duration_lower_bound_ns"], 2_800_000_000u64);
    assert_eq!(gapped["rolling_on_time_consumer_cadence"]["complete_window_start_count"], 2_400_000_002u64);
    assert_eq!(gapped["longest_run_without_confirmed_delivery_ns"], 400_000_000);
    let mut with_aiding_limits = delivery_manifest.clone();
    let trace = &mut with_aiding_limits["satellite_replay"]["inertial_comparison"]["delivery_trace"];
    trace["aiding_age_limits"] = json!({
        "source":"synthetic age limits", "gnss_max_age_ms":50, "ku_max_age_ms":50,
    });
    let freshness_report = run(&with_aiding_limits);
    let freshness = &freshness_report["satellite_replay"]["inertial_comparison"]["delivery_trace"];
    assert_eq!(freshness["on_time_periods"], 16);
    assert_eq!(freshness["aiding_freshness"]["on_time_periods_by_aiding_age"],
        json!({"within_limit":13,"exceeded":3,"uncertain":0}));
    assert_eq!(freshness["aiding_freshness"]["longest_run_without_on_time_dual_fresh_aiding_ns"], 600_000_000);
    assert_eq!(freshness["rows"][8]["causal_latency"]["latest_aiding_to_consumer_bounds_ms"]["ku"], json!([620.0,620.0]));
    let trace = &mut with_aiding_limits["satellite_replay"]["inertial_comparison"]["delivery_trace"];
    trace["consumer_relative_clock_bound_ms"] = json!(0.5);
    trace["aiding_age_limits"]["gnss_max_age_ms"] = json!(20);
    let bound_report = run(&with_aiding_limits);
    let bound = &bound_report["satellite_replay"]["inertial_comparison"]["delivery_trace"]["rows"][0];
    assert_eq!(bound["outcome"], "on_time");
    assert_eq!(bound["aiding_age_assessment"], json!({"gnss":"uncertain","ku":"within_limit"}));

    let mut rounded = delivery_manifest.clone();
    let trace = &mut rounded["satellite_replay"]["inertial_comparison"]["delivery_trace"];
    let modify = |row: &mut Value, field: &str, indices: &[usize], next: fn(f64) -> f64| {
        let original = row["solver"]["payload_json"].as_str().unwrap();
        let mut payload: Value = serde_json::from_str(original).unwrap();
        let mut value = &mut payload[field];
        for &index in indices {
            value = &mut value[index];
        }
        *value = json!(next(value.as_f64().unwrap()));
        let changed = json!(payload.to_string());
        row["solver"]["payload_json"] = changed.clone();
        row["consumer"]["payload_json"] = changed;
    };
    modify(&mut trace["rows"][0], "position_ecef_m", &[0], |x| {
        f64::from_bits(x.to_bits() + 1)
    });
    modify(&mut trace["rows"][1], "covariance_ecef_m2", &[0, 0], |x| {
        x + 1e-6
    });
    let strict_numeric = run(&rounded);
    let strict_numeric =
        &strict_numeric["satellite_replay"]["inertial_comparison"]["delivery_trace"];
    assert_eq!(strict_numeric["on_time_periods"], 14);
    rounded["satellite_replay"]["inertial_comparison"]["delivery_trace"]["endpoint_matching"] =
        json!("cross_platform_roundoff");
    let portable_numeric = run(&rounded);
    let portable_numeric =
        &portable_numeric["satellite_replay"]["inertial_comparison"]["delivery_trace"];
    assert_eq!(portable_numeric["on_time_periods"], 15);
    assert_eq!(
        portable_numeric["rows"][1]["outcome"],
        "solver_payload_does_not_match_fused_endpoint"
    );

    let mut reordered = delivery_manifest.clone();
    reordered["satellite_replay"]["schedule"]["deadline_after_window_ms"] = json!(250);
    reordered["raw_imu"]["relative_clock_bound_ms"] = json!(0.25);
    let wider_deadline = run(&reordered);
    let trace = &mut reordered["satellite_replay"]["inertial_comparison"]["delivery_trace"];
    trace["consumer_relative_clock_bound_ms"] = json!(0.5);
    trace["rows"] = json!(deliveries(
        &wider_deadline["satellite_replay"]["inertial_comparison"],
        55_000_000
    ));
    let rows = trace["rows"].as_array_mut().unwrap();
    rows[0]["consumer"]["epoch"] = gps(270_000_000);
    rows[2]["consumer"]["epoch"] = gps(664_500_000);
    rows[4]["consumer"]["epoch"] = gps(1_065_000_000);
    rows.reverse();
    let reordered_report = run(&reordered);
    let reordered_delivery =
        &reordered_report["satellite_replay"]["inertial_comparison"]["delivery_trace"];
    let outcomes = &reordered_delivery["rows"];
    assert_eq!(
        outcomes[0]["outcome"],
        "repeated_or_out_of_order_observation"
    );
    assert_eq!(outcomes[2]["outcome"], "consumer_receipt_order_uncertain");
    assert_eq!(outcomes[4]["outcome"], "consumer_receipt_order_uncertain");
    for period in [1, 3, 5] {
        assert_eq!(outcomes[period]["outcome"], "on_time");
    }
    assert_eq!(reordered_delivery["on_time_periods"], 13);
    assert_eq!(reordered_delivery["confirmed_fresh_receipts"], 13);
    assert_eq!(reordered_delivery["completion_to_consumer_samples"], 16);
    assert_eq!(reordered_delivery["causal_latency"]["sample_count"], 16);
    let first_age = (270_000_000 - (ns(&wider_deadline["satellite_replay"]["inertial_comparison"]
        ["rows"][0]["inertial"]["estimate_epoch"]) - origin)) as f64 * 1e-6;
    let bounds = &outcomes[0]["causal_latency"]["estimate_to_consumer_bounds_ms"];
    assert_eq!(bounds, &json!([first_age - 0.75, first_age + 0.75]));
    assert_eq!(
        reordered_delivery["longest_run_without_confirmed_delivery_ns"],
        200_000_000
    );
    assert_eq!(
        reordered_delivery["rolling_on_time_consumer_cadence"]["every_complete_window_has_receipt"],
        false
    );
    let browser_request =
        json!({"operation":"satellite_position_replay","manifest_json":reordered.to_string()});
    let browser = starlink_downlink::simulation::browser::execute(
        &serde_json::to_vec(&browser_request).unwrap(),
    )
    .unwrap();
    assert_eq!(
        browser["inertial_comparison"]["delivery_trace"],
        *reordered_delivery
    );

    let trace = &mut delivery_manifest["satellite_replay"]["inertial_comparison"]["delivery_trace"];
    trace["consumer_relative_clock_bound_ms"] = json!(0.5);
    let rows = trace["rows"].as_array_mut().unwrap();
    rows[1]["consumer"] = Value::Null;
    rows[2]["consumer"]["payload_json"] = json!(format!(
        "{} ",
        rows[2]["solver"]["payload_json"].as_str().unwrap()
    ));
    let mut altered: Value =
        serde_json::from_str(rows[3]["solver"]["payload_json"].as_str().unwrap()).unwrap();
    altered["covariance_ecef_m2"][0][0] = json!(999);
    for stage in ["solver", "consumer"] {
        rows[3][stage]["payload_json"] = json!(altered.to_string());
        rows[4][stage]["payload_json"] = rows[3]["solver"]["payload_json"].clone();
    }
    rows[5]["solver"]["epoch"] = gps(990_000_000);
    rows[6]["consumer"]["epoch"] = gps(1_341_000_000);
    rows[7]["consumer"]["epoch"] = gps(1_540_000_000);
    rows[8]["consumer"]["epoch"] = gps(1_605_000_000);
    rows[9]["consumer"]["epoch"] = gps(3_101_000_000);
    rows.remove(0);
    let damaged = run(&delivery_manifest);
    let damaged = &damaged["satellite_replay"]["inertial_comparison"]["delivery_trace"];
    assert_eq!(damaged["windows_without_log_record"], 1);
    assert_eq!(damaged["on_time_periods"], 6);
    assert_eq!(damaged["confirmed_fresh_receipts"], 8);
    assert!(
        damaged["rolling_fresh_consumer_cadence"]["guaranteed_covered_fraction"].as_f64().unwrap()
            > damaged["rolling_on_time_consumer_cadence"]["guaranteed_covered_fraction"].as_f64().unwrap()
    );
    assert_eq!(damaged["completion_to_consumer_samples"], 8);
    assert_eq!(damaged["causal_latency"]["sample_count"], 8);
    assert!(damaged["rows"][0]["causal_latency"].is_null());
    assert_eq!(
        damaged["p95_completion_to_consumer_bounds_ms"],
        json!([130.5, 131.5])
    );
    assert_eq!(
        damaged["longest_run_without_confirmed_delivery_ns"],
        2_000_000_000u64
    );
    assert!(
        !damaged["rolling_on_time_consumer_cadence"]["every_complete_window_has_receipt"]
            .as_bool()
            .unwrap()
    );
    for reason in [
        "consumer_event_missing",
        "consumer_payload_does_not_match_solver_bytes",
        "solver_payload_does_not_match_fused_endpoint",
        "no_matching_admitted_fused_endpoint",
        "completion_before_input_ready",
        "receipt_after_deadline",
        "delivery_timing_uncertain",
        "receipt_before_completion",
        "consumer_event_outside_observation_interval",
    ] {
        assert_eq!(damaged["recorded_outcomes"][reason], 1, "{reason}");
    }

    let mut asynchronous = base.clone();
    for source in ["gnss", "ku"] {
        asynchronous["satellite_replay"][source]["solutions"][0] = solution(190, 192, 0.32);
    }
    let strict = run(&asynchronous);
    let strict = &strict["satellite_replay"]["inertial_comparison"];
    assert_eq!(strict["overview"]["paired"]["common_scored_windows"], 12);
    assert_eq!(
        strict["rows"][0]["paired_reason"],
        "no_time_compatible_causal_inertial_endpoint"
    );
    asynchronous["satellite_replay"]["inertial_comparison"]["epoch_alignment"] =
        json!({"source":"synthetic speed envelope","max_skew_ms":11,"speed_upper_m_s":5});
    let bounded = run(&asynchronous);
    let bounded = &bounded["satellite_replay"]["inertial_comparison"];
    assert_eq!(bounded["overview"]["paired"]["common_scored_windows"], 13);
    assert_eq!(
        bounded["overview"]["paired"]["exact_nominal_epoch_windows"],
        12
    );
    assert_eq!(
        bounded["rows"][0]["paired"]["inertial_minus_satellite_epoch_ms"],
        10.0
    );
    assert!(
        (bounded["rows"][0]["paired"]["motion_allowance_m"]
            .as_f64()
            .unwrap()
            - 0.05)
            .abs()
            < 1e-12
    );

    let mut later_observation = asynchronous;
    later_observation["satellite_replay"]["gnss"]["solutions"]
        .as_array_mut()
        .unwrap()
        .insert(1, solution(195, 197, 0.32));
    let report = run(&later_observation);
    let comparison = &report["satellite_replay"]["inertial_comparison"];
    assert_eq!(
        comparison["overview"]["paired"]["common_scored_windows"],
        12
    );
    assert_eq!(
        comparison["rows"][0]["paired_reason"],
        "no_time_compatible_causal_inertial_endpoint"
    );

    let mut clean = base.clone();
    clean["satellite_replay"]["gnss"] = make_track("synthetic GNSS", false, false);
    clean["satellite_replay"]["ku"] = make_track("synthetic Ku", false, true);
    let report = run(&clean);
    let comparison = &report["satellite_replay"]["inertial_comparison"];
    assert_eq!(
        comparison["overview"]["paired"]["p95_improvement_outcome"][2],
        "degradation_exceeds_reference_bounds"
    );
    let mut shared_reference = base.clone();
    shared_reference["satellite_replay"]["reference"]["independent_of_solutions"] = json!(false);
    let report = run(&shared_reference);
    let comparison = &report["satellite_replay"]["inertial_comparison"];
    assert_eq!(
        comparison["overview"]["inertial_aided"]["admitted_fixes"],
        16
    );
    assert!(comparison["overview"]["paired"]["p95_improvement_bands_m"].is_null());
    assert_eq!(
        comparison["reference_reason"],
        "reference_independence_not_declared"
    );
    let mut initializer_reference = base.clone();
    initializer_reference["satellite_replay"]["inertial_comparison"]
        ["reference_independent_of_inertial_inputs"] = json!(false);
    let report = run(&initializer_reference);
    let comparison = &report["satellite_replay"]["inertial_comparison"];
    assert_eq!(
        comparison["reference_reason"],
        "inertial_reference_independence_not_declared"
    );
    assert_eq!(
        comparison["overview"]["satellite_joint"]["scored_fixes"],
        13
    );
    assert_eq!(comparison["overview"]["inertial_aided"]["scored_fixes"], 0);
    assert!(comparison["overview"]["paired"]["p95_improvement_bands_m"].is_null());
    let mut missing_imu = base;
    missing_imu["raw_imu"] = Value::Null;
    let report = run(&missing_imu);
    let comparison = &report["satellite_replay"]["inertial_comparison"];
    assert_eq!(comparison["status"], "unavailable");
    assert_eq!(
        comparison["reason"],
        "synchronized_imu_measurements_missing"
    );
    assert_eq!(
        comparison["overview"]["satellite_joint"]["admitted_fixes"],
        13
    );
}

#[test]
fn hardware_publication_needs_original_samples_and_fresh_consumer_receipts() {
    use serde_json::{json, Value};
    use sha2::{Digest, Sha256, Sha512};
    use std::{fs, path::Path, process::Command};

    // Byte and timestamp fixtures exercise the CLI without claiming field evidence.
    let folder = std::env::temp_dir().join(format!("leopnt-reference-cli-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let log = folder.join("publication.json");
    let capture = folder.join("test.iq");
    let iq_fixture = b"deterministic test bytes";
    let report = json!({
        "hardware_publication": {
            "source":"test logger","clock_source":"test clock","consumer_source":"test consumer",
            "capture_sha512":format!("{:X}", Sha512::digest(iq_fixture)),
            "relative_clock_bound_ms":2.0,"max_publish_age_ms":100.0,
            "deadline_after_window_ms":50.0,"period_count":8,
            "windows":[
                {"period":0,"observation_ms":180.0,"completed_ms":250.0,"publish_ms":470.0},
                {"period":1,"observation_ms":390.0,"completed_ms":405.0,"publish_ms":420.0},
                {"period":2,"observation_ms":390.0,"completed_ms":610.0,"publish_ms":620.0},
                {"period":3,"observation_ms":790.0,"completed_ms":825.0,"publish_ms":875.0},
                {"period":4,"observation_ms":990.0,"completed_ms":1030.0,"publish_ms":1050.5},
                {"period":5,"observation_ms":1190.0,"completed_ms":null,"publish_ms":1220.0},
                {"period":6,"observation_ms":null,"completed_ms":null,"publish_ms":null},
                {"period":7,"observation_ms":1210.0,"completed_ms":1240.0,"publish_ms":1245.0}
            ]
        }
    });
    fs::write(&log, report.to_string()).unwrap();
    fs::write(&capture, iq_fixture).unwrap();
    let assess = |capture: Option<&Path>| {
        let output = Command::new(env!("CARGO_BIN_EXE_starlink-simulate"))
            .args(["gnss-ku", "reference"])
            .arg(&log)
            .args(capture)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let unbound = assess(None);
    let matched = assess(Some(&capture));
    fs::write(&capture, b"different test bytes").unwrap();
    let mismatch = assess(Some(&capture));
    fs::write(&capture, iq_fixture).unwrap();
    let mut tied = report.clone();
    tied["hardware_publication"]["period_count"] = json!(6);
    tied["hardware_publication"]["windows"] = json!([
        {"period":0,"observation_ms":190.0,"completed_ms":394.0,"publish_ms":410.0},
        {"period":1,"observation_ms":390.0,"completed_ms":405.0,"publish_ms":410.0},
        {"period":2,"observation_ms":390.0,"completed_ms":610.0,"publish_ms":620.0},
        {"period":3,"observation_ms":790.0,"completed_ms":805.0,"publish_ms":820.0},
        {"period":4,"observation_ms":790.0,"completed_ms":810.0,"publish_ms":820.0},
        {"period":5,"observation_ms":790.0,"completed_ms":1210.0,"publish_ms":1220.0}
    ]);
    fs::write(&log, tied.to_string()).unwrap();
    let tied = assess(Some(&capture));
    let mut no_timed_receipts = report.clone();
    for window in no_timed_receipts["hardware_publication"]["windows"]
        .as_array_mut()
        .unwrap()
    {
        window["completed_ms"] = Value::Null;
    }
    fs::write(&log, no_timed_receipts.to_string()).unwrap();
    let no_timed_receipts = assess(Some(&capture));

    let meta = folder.join("test.sigmf-meta");
    let mut metadata = json!({
        "global":{
            "core:version":"1.2.6","core:datatype":"ci16_le","core:sample_rate":250000000,
            "core:offset":40,"core:dataset":"test.iq",
            "core:sha512":format!("{:x}", Sha512::digest(iq_fixture))
        },
        "captures":[
            {"core:sample_start":40,"core:global_index":1_000},
            {"core:sample_start":42,"core:global_index":175_001_000},
            {"core:sample_start":44,"core:global_index":250_001_000}
        ],
        "annotations":[]
    });
    let mut addressed = report;
    addressed["hardware_publication"]["period_count"] = json!(5);
    addressed["hardware_publication"]["windows"] = json!([
        {"period":0,"observation_sample_index":41,"observation_ms":0.000004,"completed_ms":5,"publish_ms":50},
        {"period":1,"observation_sample_index":"41","observation_ms":0.000009,"completed_ms":201,"publish_ms":230},
        {"period":2,"observation_sample_index":46,"observation_ms":410,"completed_ms":425,"publish_ms":450},
        {"period":3,"observation_sample_index":42,"observation_ms":700,"completed_ms":728,"publish_ms":755},
        {"period":4,"observation_sample_index":42,"observation_ms":900,"completed_ms":923,"publish_ms":940}
    ]);
    let verify_samples = |manifest: &mut Value, metadata: &Value| {
        let raw = metadata.to_string();
        manifest["hardware_publication"]["capture_metadata_sha256"] =
            json!(format!("{:x}", Sha256::digest(raw.as_bytes())));
        fs::write(&meta, raw).unwrap();
        fs::write(&log, manifest.to_string()).unwrap();
        assess(Some(&meta))
    };
    let timestamps_only = verify_samples(&mut addressed, &metadata);
    let put_payload = |manifest: &mut Value, period: usize, payload: &Value| {
        let body = payload.to_string();
        let window = &mut manifest["hardware_publication"]["windows"][period];
        window["solver_fix_payload"] = json!(body);
        window["consumer_fix_payload"] = window["solver_fix_payload"].clone();
    };
    let sample_id = |channel, sample| {
        format!(
            "ku-iq-pss:{:x}:{channel}:{sample}",
            Sha512::digest(iq_fixture)
        )
    };
    for (period, sample) in [(0, 41), (1, 41), (3, 42)] {
        put_payload(
            &mut addressed,
            period,
            &json!({
                "period":period,"status":"fit","diagnostic":false,
                "state_rank":8,"state_dimension":8,"condition_number":90.0,
                "estimated_ecef_m":[6378137.0,0.0,0.0],
                "formal_position_covariance_ecef_m2":[[1.0,0.0,0.0],[0.0,1.0,0.0],[0.0,0.0,1.0]],
                "observation_ids":[sample_id(0, sample)]
            }),
        );
    }
    let sample_verified = verify_samples(&mut addressed, &metadata);
    let mut mismatched_receipts = addressed.clone();
    let cached = addressed["hardware_publication"]["windows"][0]["solver_fix_payload"].clone();
    let reused = &mut mismatched_receipts["hardware_publication"]["windows"][1];
    reused["solver_fix_payload"] = cached.clone();
    reused["consumer_fix_payload"] = cached;
    let mismatched = &mut mismatched_receipts["hardware_publication"]["windows"][3];
    mismatched["consumer_fix_payload"] = json!(format!(
        "{}\n",
        mismatched["solver_fix_payload"].as_str().unwrap()
    ));
    let mismatched_receipts = verify_samples(&mut mismatched_receipts, &metadata);

    let mut invalid_positions = addressed.clone();
    let payload = |period: usize| {
        serde_json::from_str::<Value>(
            addressed["hardware_publication"]["windows"][period]["solver_fix_payload"]
                .as_str()
                .unwrap(),
        )
        .unwrap()
    };
    let mut future_input = addressed.clone();
    let mut later_fix = payload(0);
    later_fix["observation_ids"] = json!([sample_id(0, 41), sample_id(0, 42)]);
    put_payload(&mut future_input, 0, &later_fix);
    let future_input = verify_samples(&mut future_input, &metadata);
    let mut rank_deficient = payload(0);
    rank_deficient["state_rank"] = json!(7);
    put_payload(&mut invalid_positions, 0, &rank_deficient);
    let mut unknown_lane = payload(1);
    unknown_lane["observation_ids"] = json!([sample_id(1, 41)]);
    put_payload(&mut invalid_positions, 1, &unknown_lane);
    let mut diagnostic_fix = payload(3);
    diagnostic_fix["diagnostic"] = json!(true);
    put_payload(&mut invalid_positions, 3, &diagnostic_fix);
    let invalid_positions = verify_samples(&mut invalid_positions, &metadata);
    let mut wrong_metadata = addressed.clone();
    wrong_metadata["hardware_publication"]["capture_metadata_sha256"] = json!("0".repeat(64));
    fs::write(&log, wrong_metadata.to_string()).unwrap();
    let wrong_metadata = assess(Some(&meta));
    metadata["captures"][1]
        .as_object_mut()
        .unwrap()
        .remove("core:global_index");
    let missing_span_clock = verify_samples(&mut addressed, &metadata);
    addressed["hardware_publication"]["windows"][0]
        .as_object_mut()
        .unwrap()
        .remove("observation_sample_index");
    let missing_address = verify_samples(&mut addressed, &metadata);
    metadata["captures"] = json!([{"core:sample_start":40}]);
    let short_capture = verify_samples(&mut addressed, &metadata);

    fs::remove_file(&meta).unwrap();
    fs::remove_file(&capture).unwrap();
    fs::remove_file(&log).unwrap();
    fs::remove_dir(&folder).unwrap();

    for (result, expected) in [(&unbound, "unavailable"), (&mismatch, "mismatch")] {
        let release = &result["hardware_publication"];
        assert_eq!(release["capture_verification"]["status"], expected);
        assert_eq!(release["timing_scope"], "reported_publication_age");
        assert_eq!(release["end_to_end"]["status"], "unavailable");
        assert!(release["end_to_end"]["on_time_fraction"].is_null());
        assert!(release["end_to_end"]["period_outcomes"].is_null());
        assert!(release["end_to_end"]["p95_publish_age_ms"].is_null());
        assert!(release["end_to_end"]["p95_publish_age_bounds_ms"].is_null());
        assert!(release["end_to_end"]["publish_age_samples"].is_null());
    }
    let release = &matched["hardware_publication"];
    assert_eq!(release["capture_verification"]["status"], "matched");
    assert_eq!(release["certain_on_time"], 5);
    assert_eq!(release["p95_publish_age_ms"], 290.0);
    assert_eq!(release["end_to_end"]["status"], "unavailable");
    assert!(release["end_to_end"]["on_time_fraction"].is_null());
    let end_to_end = &release["reported_schedule"];
    assert_eq!(end_to_end["status"], "available");
    assert_eq!(end_to_end["certain_on_time"], 1);
    assert_eq!(end_to_end["uncertain_on_time"], 1);
    assert_eq!(end_to_end["on_time_fraction"], 1.0 / 8.0);
    assert_eq!(end_to_end["longest_gap_without_on_time_fix_ms"], 1200.0);
    assert_eq!(end_to_end["publish_age_samples"], 3);
    assert_eq!(end_to_end["p95_publish_age_ms"], 85.0);
    assert_eq!(end_to_end["p95_publish_age_bounds_ms"], json!([83.0, 87.0]));
    assert!(end_to_end["publish_age_reason"].is_null());
    assert_eq!(end_to_end["p95_observation_to_completion_ms"], 40.0);
    assert_eq!(end_to_end["p95_completion_to_consumer_ms"], 50.0);
    assert_eq!(end_to_end["p95_fresh_publish_interval_ms"], 455.0);
    assert_eq!(
        end_to_end["period_outcomes"],
        json!([
            "repeated_or_out_of_order_observation",
            "on_time",
            "repeated_or_out_of_order_observation",
            "late",
            "timing_uncertain",
            "missing_completion",
            "no_consumer_publication",
            "before_scheduled_period"
        ])
    );
    let tied = &tied["hardware_publication"]["reported_schedule"];
    assert_eq!(tied["publish_age_samples"], 1);
    assert_eq!(tied["p95_publish_age_ms"], 20.0);
    assert_eq!(tied["on_time_fraction"], 1.0 / 6.0);
    assert!(tied["p95_fresh_publish_interval_ms"].is_null());
    assert_eq!(
        tied["period_outcomes"],
        json!([
            "consumer_receipt_order_uncertain",
            "on_time",
            "repeated_or_out_of_order_observation",
            "consumer_receipt_order_uncertain",
            "consumer_receipt_order_uncertain",
            "repeated_or_out_of_order_observation"
        ])
    );
    let no_age = &no_timed_receipts["hardware_publication"]["reported_schedule"];
    assert_eq!(no_age["status"], "available");
    assert_eq!(no_age["publish_age_samples"], 0);
    assert!(no_age["p95_publish_age_ms"].is_null());
    assert!(no_age["p95_publish_age_bounds_ms"].is_null());
    assert_eq!(
        no_age["publish_age_reason"],
        "no_fresh_consumer_receipts_with_confirmed_timing"
    );

    let verified = &sample_verified["hardware_publication"]["end_to_end"];
    assert_eq!(verified["status"], "available");
    assert_eq!(verified["sample_bound_publications"], 3);
    assert_eq!(verified["verified_position_publications"], 3);
    assert_eq!(verified["on_time_fraction"], 2.0 / 5.0);
    assert_eq!(
        verified["period_outcomes"],
        json!([
            "on_time",
            "repeated_or_out_of_order_observation",
            "observation_sample_not_recorded",
            "on_time",
            "observation_sample_time_mismatch"
        ])
    );
    let timestamps_only = &timestamps_only["hardware_publication"]["end_to_end"];
    assert_eq!(timestamps_only["sample_bound_publications"], 3);
    assert_eq!(timestamps_only["verified_position_publications"], 0);
    assert_eq!(timestamps_only["status"], "unavailable");
    assert!(timestamps_only["on_time_fraction"].is_null());
    assert_eq!(
        timestamps_only["position_outcomes"][0],
        "missing_solver_fix_payload"
    );
    let mismatched_receipts = &mismatched_receipts["hardware_publication"]["end_to_end"];
    assert_eq!(mismatched_receipts["on_time_fraction"], 1.0 / 5.0);
    assert_eq!(
        mismatched_receipts["period_outcomes"][1],
        "solver_fix_period_mismatch"
    );
    assert_eq!(
        mismatched_receipts["period_outcomes"][3],
        "consumer_fix_payload_mismatch"
    );
    let future_input = &future_input["hardware_publication"]["end_to_end"];
    assert_eq!(
        future_input["period_outcomes"][0],
        "solver_fix_latest_observation_sample_mismatch"
    );
    let invalid_positions = &invalid_positions["hardware_publication"]["end_to_end"];
    assert_eq!(invalid_positions["status"], "unavailable");
    assert_eq!(
        invalid_positions["position_outcomes"][0],
        "solver_position_rank_or_condition_invalid"
    );
    assert_eq!(
        invalid_positions["position_outcomes"][1],
        "solver_fix_observation_address_invalid"
    );
    assert_eq!(
        invalid_positions["position_outcomes"][3],
        "solver_fix_hardware_provenance_missing_or_diagnostic"
    );
    let wrong_metadata = &wrong_metadata["hardware_publication"];
    assert_eq!(wrong_metadata["capture_verification"]["status"], "matched");
    assert_eq!(
        wrong_metadata["capture_verification"]["sample_timeline"]["metadata_digest_matched"],
        false
    );
    assert_eq!(wrong_metadata["end_to_end"]["status"], "unavailable");
    let unknown_clock = &missing_span_clock["hardware_publication"]["end_to_end"];
    assert_eq!(
        unknown_clock["period_outcomes"][3],
        "observation_sample_clock_undetermined"
    );
    let missing_address = &missing_address["hardware_publication"]["end_to_end"];
    assert_eq!(
        missing_address["period_outcomes"][0],
        "missing_observation_sample_index"
    );
    let short_capture = &short_capture["hardware_publication"]["end_to_end"];
    assert_eq!(short_capture["status"], "unavailable");
    assert_eq!(short_capture["nominal_capture_extent_ms"], 0.000024);
    assert!(short_capture["on_time_fraction"].is_null());
}
