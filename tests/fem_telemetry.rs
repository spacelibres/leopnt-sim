//! Controlled frame, clock and rotation checks only. No aircraft measurement is supplied.
use serde_json::{json, Value};
use starlink_downlink::simulation::flight::{evaluate_with_reference, Flight};

fn flight(kind: &str) -> Value {
    json!({"schema":"leopnt-flight/v1","source":"frame algebra test","source_kind":kind,
        "frame":"ITRF2000","receiver_id":"test receiver","clock_id":"test clock session",
        "body_frame_id":"test body axes","antenna_frame_id":"test phase centre and axes",
        "samples":[{"utc":"2025-01-22T02:09:21Z","receiver_tick":0,
            "antenna_position_ecef_m":[6378137,0,0],"antenna_velocity_ecef_m_s":[0,0,0],
            "body_from_ecef_wxyz":[1,0,0,0],"antenna_from_body_wxyz":[1,0,0,0]}]})
}

fn assess(model: Option<&Value>, observed: &Value) -> starlink_downlink::Result<Value> {
    let model: Option<Flight> = model.map(|m| serde_json::from_value(m.clone()).unwrap());
    let reference: Flight = serde_json::from_value(observed.clone()).unwrap();
    evaluate_with_reference(&[], model.as_ref(), None, 0., Some(&reference))
}

#[test]
fn compares_phase_centre_and_noncommuting_rotations_at_one_hardware_tick() {
    let mut model = flight("structural_fem");
    let mut reference = flight("telemetry");
    let h = std::f64::consts::FRAC_1_SQRT_2;
    model["samples"][0]["body_from_ecef_wxyz"] = json!([h, 0, 0, h]);
    model["samples"][0]["antenna_from_body_wxyz"] = json!([h, h, 0, 0]);
    model["samples"][0]["antenna_position_ecef_m"] = json!([6378140, -4, 0]);
    model["samples"][0]["antenna_velocity_ecef_m_s"] = json!([-1, 2, 0]);
    reference["samples"][0]["utc"] = "2025-01-22T02:09:21.000000000Z".into();
    // Opposite sign of roll(90) * yaw(90), expressed directly in the antenna frame.
    reference["samples"][0]["antenna_from_body_wxyz"] = json!([-0.5, -0.5, 0.5, -0.5]);
    let out = assess(Some(&model), &reference).unwrap();
    let result = &out["pose_comparison"];
    let e = &result["epochs"][0];
    assert_eq!(result["epochs_with_residuals"], 1);
    assert_eq!(e["phase_centre_separation_m"], 5.0);
    assert_eq!(e["position_residual_ecef_m"], json!([3., -4., 0.]));
    assert_eq!(e["velocity_residual_ecef_m_s"], json!([-1., 2., 0.]));
    assert!(
        (e["body_rotation_difference_rad"].as_f64().unwrap() - std::f64::consts::FRAC_PI_2).abs()
            < 1e-14
    );
    assert!(e["antenna_rotation_difference_rad"].as_f64().unwrap() < 1e-14);
    assert_eq!(e["missing_inputs"], json!([]));
    assert_eq!(out["localization"]["rank"], 0);
    assert!(out["actual_simultaneously_received_count"].is_null());
}

#[test]
fn flight_clock_receiver_and_utc_must_all_match() {
    let model = flight("structural_fem");
    for (path, v, reason) in [
        (
            "/receiver_id",
            json!("B"),
            "receiver_id_missing_or_different",
        ),
        ("/clock_id", Value::Null, "clock_id_missing_or_different"),
        (
            "/samples/0/receiver_tick",
            json!(1),
            "hardware_ticks_disagree",
        ),
        (
            "/samples/0/receiver_tick",
            Value::Null,
            "missing_hardware_tick",
        ),
        (
            "/samples/0/utc",
            json!("2025-01-22T02:09:21.000000001Z"),
            "no_reference_at_model_utc",
        ),
    ] {
        let mut observed = flight("telemetry");
        *observed.pointer_mut(path).unwrap() = v;
        let out = assess(Some(&model), &observed).unwrap();
        let c = &out["pose_comparison"];
        assert_eq!(c["status"], "unavailable", "{path}");
        assert_eq!(c["epochs_with_residuals"], 0);
        let e = &c["epochs"][0];
        assert_eq!(e["time_join_status"], reason);
        for k in [
            "position_residual_ecef_m",
            "velocity_residual_ecef_m_s",
            "body_rotation_difference_rad",
            "antenna_rotation_difference_rad",
            "reference_utc",
        ] {
            assert!(e.get(k).unwrap().is_null(), "{path} {k}");
        }
    }
}

#[test]
fn missing_frames_affect_only_quantities_that_use_them() {
    let model = flight("structural_fem");
    let mut observed = flight("telemetry");
    observed["body_frame_id"] = Value::Null;
    let out = assess(Some(&model), &observed).unwrap();
    let e = &out["pose_comparison"]["epochs"][0];
    assert!(e["body_rotation_difference_rad"].is_null());
    assert_eq!(e["antenna_rotation_difference_rad"], 0.0);
    assert_eq!(e["phase_centre_separation_m"], 0.0);
    observed["body_frame_id"] = model["body_frame_id"].clone();
    observed["antenna_frame_id"] = "another origin".into();
    let out = assess(Some(&model), &observed).unwrap();
    let e = &out["pose_comparison"]["epochs"][0];
    assert_eq!(e["body_rotation_difference_rad"], 0.0);
    for name in [
        "antenna_rotation_difference_rad",
        "position_residual_ecef_m",
        "velocity_residual_ecef_m_s",
    ] {
        assert!(e.get(name).unwrap().is_null());
    }
    observed["antenna_frame_id"] = model["antenna_frame_id"].clone();
    observed["samples"][0]["antenna_position_ecef_m"] = Value::Null;
    observed["samples"][0]["antenna_from_body_wxyz"] = Value::Null;
    let out = assess(Some(&model), &observed).unwrap();
    let e = &out["pose_comparison"]["epochs"][0];
    assert!(
        e["antenna_rotation_difference_rad"].is_null() && e["phase_centre_separation_m"].is_null()
    );
    assert_eq!(e["body_rotation_difference_rad"], 0.0);
}

#[test]
fn tiny_and_half_turns_are_resolved_and_empty_or_wrong_sources_are_explicit() {
    let mut model = flight("structural_fem");
    let mut observed = flight("telemetry");
    for angle in [1e-12f64, std::f64::consts::PI] {
        let half = angle / 2.0;
        model["samples"][0]["body_from_ecef_wxyz"] = json!([-half.cos(), 0, -half.sin(), 0]);
        let out = assess(Some(&model), &observed).unwrap();
        let actual = out["pose_comparison"]["epochs"][0]["body_rotation_difference_rad"]
            .as_f64()
            .unwrap();
        assert!((actual - angle).abs() <= angle * f64::EPSILON);
    }
    let no_model = assess(None, &observed).unwrap();
    assert!(no_model["pose_comparison"]
        .get("epochs_with_residuals")
        .unwrap()
        .is_null());
    assert_eq!(no_model["pose_comparison"]["status"], "unavailable");
    assert!(assess(Some(&observed), &observed).is_err());
    let duplicate = observed["samples"][0].clone();
    observed["samples"].as_array_mut().unwrap().push(duplicate);
    assert!(assess(Some(&model), &observed).is_err());
    observed["samples"] = json!([]);
    let empty = assess(Some(&model), &observed).unwrap();
    assert_eq!(empty["pose_comparison"]["epochs_with_residuals"], 0);
    assert_eq!(empty["pose_comparison"]["reference_sample_count"], 0);
}

#[test]
fn cli_pairs_capture_to_the_supplied_measured_reference_and_hashes_it() {
    use std::{fs, process::Command};
    let dir =
        std::env::temp_dir().join(format!("leopnt-fem-reference-test-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let model = flight("structural_fem");
    let mut reference = flight("telemetry");
    reference["source"] = "fixture: measured reference".into();
    reference["samples"][0]["utc"] = "2025-01-22T02:09:21.000000001Z".into();
    let model_path = dir.join("model.json");
    let reference_path = dir.join("measured.json");
    let meta = dir.join("framing.sigmf-meta");
    let raw = serde_json::to_vec(&reference).unwrap();
    fs::write(&model_path, model.to_string()).unwrap();
    fs::write(&reference_path, &raw).unwrap();
    fs::write(dir.join("framing.sigmf-data"), [0; 16]).unwrap();
    // Segment starts are join fixtures only. No physical receiver observation is implied.
    fs::write(&meta,json!({"global":{"core:version":"1.2.6","core:datatype":"ci16_le","core:sample_rate":250000000},
        "captures":[{"core:sample_start":0,"core:datetime":model["samples"][0]["utc"]},
            {"core:sample_start":2,"core:datetime":reference["samples"][0]["utc"]}],"annotations":[]}).to_string()).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_starlink-simulate"))
        .args(["flight", "--telemetry"])
        .arg(&model_path)
        .arg("--reference-telemetry")
        .arg(&reference_path)
        .arg("--sigmf")
        .arg(&meta)
        .output()
        .unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let r: Value = serde_json::from_slice(&output.stdout).unwrap();
    let acq = &r["acquisitions"][0];
    assert_eq!(acq["pose_time_source_kind"], "telemetry");
    assert_eq!(acq["pose_time_source"], reference["source"]);
    assert_eq!(
        acq["segments"][0]["time_join_status"],
        "no_exact_flight_epoch"
    );
    assert_eq!(
        acq["segments"][1]["matching_flight_sample_utc"],
        reference["samples"][0]["utc"]
    );
    assert_eq!(r["pose_comparison"]["epochs_with_residuals"], 0);
    assert!(r["pose_comparison"]["residual_uncertainty"]
        .get("covariance")
        .unwrap()
        .is_null());
    let evidence = r["input_files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["role"] == "reference_telemetry")
        .unwrap();
    assert_eq!(
        evidence["sha256"],
        json!(starlink_downlink::bits::sha256_hex(&raw))
    );
}

#[test]
fn ecef_differences_use_the_physical_origin_independently_of_antenna_axes() {
    let mut model = flight("structural_fem");
    let mut observed = flight("telemetry");
    model["antenna_phase_centre_id"] = "test origin".into();
    observed["antenna_phase_centre_id"] = model["antenna_phase_centre_id"].clone();
    observed["antenna_frame_id"] = "another axis convention".into();
    let out = assess(Some(&model), &observed).unwrap();
    let row = &out["pose_comparison"]["epochs"][0];
    assert_eq!(row["phase_centre_separation_m"], 0.0);
    assert!(row["antenna_rotation_difference_rad"].is_null());
    observed["antenna_frame_id"] = model["antenna_frame_id"].clone();
    observed["antenna_phase_centre_id"] = "different origin".into();
    let out = assess(Some(&model), &observed).unwrap();
    let row = &out["pose_comparison"]["epochs"][0];
    assert!(row.get("position_residual_ecef_m").unwrap().is_null());
    assert!(row.get("velocity_residual_ecef_m_s").unwrap().is_null());
    assert_eq!(row["antenna_rotation_difference_rad"], 0.0);
}
