//! Codewords are from the reference IQ report. Latches and channel labels are
//! test instrumentation only; the reference capture has no hardware lock log.
use serde_json::{json, Value};
use starlink_downlink::receiver::locks::ReceiverLog;
use starlink_downlink::simulation::flight::{self, Flight};

fn allocation() -> Value {
    let reference: Value =
        serde_json::from_str(include_str!("../docs/250msps_code5_full.json")).unwrap();
    let f = &reference["frames"][0];
    let words: String = f["h1"]["words"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s.as_str().unwrap().trim_start_matches("0x"))
        .collect();
    json!({"first_tick":2,"last_tick":3,"h1_hex":words,
        "codewords_hex":f["code5"].as_array().unwrap().iter().map(|w| &w["codeword_hex"]).collect::<Vec<_>>()})
}

fn locked(id: &str, allocation: &Value) -> Value {
    json!({"channel_id":id, "tracking":true, "lock_start_tick":1, "allocation":allocation})
}
fn log(channels: &[Value]) -> Value {
    json!({"schema":"leopnt-receiver-locks/v1", "source":"test-only latch with reference Code 5 bytes",
        "receiver_id":"test receiver","clock_id":"test clock session","snapshot_mode":"single_hardware_latch",
        "channel_inventory_complete":true,"channel_ids":channels.iter().map(|c| &c["channel_id"]).collect::<Vec<_>>(),
        "snapshots":[{"tick":4,"channels":channels}]})
}
fn run(input: Value) -> Value {
    let log: ReceiverLog = serde_json::from_value(input).unwrap();
    json!(log.evaluate().unwrap())
}
const COUNT: &str = "actual_simultaneously_received_count";
const BAND_COUNT: &str = "actual_in_band_simultaneously_received_count";

#[test]
fn inconsistent_utc_cannot_date_a_fix_but_preserves_independent_locks() {
    let mut input: Value = serde_json::from_str(include_str!(
        "../viewer/web/reports/four-code5-diagnostic.json"
    ))
    .unwrap();
    let base = input["snapshots"][0].clone();
    let tags = [
        "2026-11-29T13:42:42.999999999Z",
        "2026-11-29T13:42:43.000000001Z",
        "2026-11-29T13:42:43.000000002Z",
        "2026-11-29T13:42:43Z",
        "2026-02-30T00:00:00Z",
        "2026-11-29T23:59:60Z",
        "2026-11-29T13:42:43.000000003Z",
    ];
    let mut rows = Vec::new();
    for (i, tag) in tags.iter().enumerate() {
        let mut row = base.clone();
        let tick = u64::MAX - 6 + i as u64;
        row["tick"] = json!(tick);
        row["utc"] = json!(tag);
        for c in row["channels"].as_array_mut().unwrap() {
            if let Some(range) = c.get_mut("corrected_range") {
                range["tick"] = json!(tick);
            }
        }
        rows.push(row);
    }
    rows.reverse();
    input["snapshots"] = json!(rows);
    let mut report = serde_json::from_value::<ReceiverLog>(input)
        .unwrap()
        .evaluate()
        .unwrap();
    report.bind_ranges(&[], &[]).unwrap();
    let result = json!(report);
    for (i, row) in result["snapshots"].as_array().unwrap().iter().enumerate() {
        assert_eq!(row["diagnostic_lock_count"], 5);
        let ranges = row["ranging"]["observations"].as_array().unwrap();
        if i == 0 || i == 6 {
            assert_eq!(row["utc"], tags[i]);
            assert_eq!(ranges.len(), 4);
            assert!(row["rejected_utc"].is_null());
        } else {
            assert!(ranges.is_empty());
            assert!(row["utc"].is_null());
            assert_eq!(row["rejected_utc"], tags[i]);
            let reason = if i < 4 {
                "utc_reverses_hardware_tick_order"
            } else {
                "invalid_latch_utc"
            };
            assert_eq!(row["utc_unavailable_reason"], reason);
            assert_eq!(row["ranging"]["excluded"][0]["reason"], reason);
        }
    }
}

#[test]
fn pss_telemetry_uses_the_exact_large_counter_before_the_latch() {
    let pss = u64::MAX - 3;
    let utc = "2026-11-27T22:43:42.123456789Z";
    let mut a = allocation();
    a["first_tick"] = (pss + 1).into();
    a["last_tick"] = (pss + 2).into();
    a["pss_arrival"] = json!({"receiver_tick":pss,"adc_channel_index":0,
        "phase_centre_id":"test antenna","phase_centre_source":"test port wiring"});
    let mut input = log(&[locked("A", &a)]);
    input["diagnostic"] = true.into();
    input["snapshots"][0]["tick"] = u64::MAX.into();
    input["adc_clock"] = json!({"model":"one_receiver_tick_per_complex_sample",
        "source":"test counter calibration","receiver_tick_bounds":[pss-1,u64::MAX],
        "original_stream_bounds":[0,4]});
    let data = json!({"schema":"leopnt-flight/v1", "source":"test-only telemetry",
        "source_kind":"telemetry","frame":"ITRF2000","receiver_id":"test receiver",
        "clock_id":"test clock session","antenna_phase_centre_id":"test antenna",
        "samples":[{"utc":utc,"receiver_tick":pss,"antenna_position_ecef_m":[6378137.,0.,0.]}]});
    let pose_at = |flight: Value, digest| {
        let mut locks = serde_json::from_value::<ReceiverLog>(input.clone())
            .unwrap()
            .evaluate()
            .unwrap();
        locks.bind_arrival_poses(Some(&serde_json::from_value(flight).unwrap()), digest);
        json!(locks)["snapshots"][0]["channels"][0]["pss_iq_address"]["counter_telemetry"].clone()
    };
    let hash = "a".repeat(64);
    let ok = pose_at(data.clone(), Some(&hash));
    assert_eq!(ok["sample"]["receiver_tick"], pss);
    assert_eq!(
        ok["sample"]["antenna_position_ecef_m"],
        data["samples"][0]["antenna_position_ecef_m"]
    );
    assert!(ok["sample"]["position_ellipsoid_basis_ecef_m"].is_null());
    assert!(pose_at(data.clone(), None)["sample"].is_null());
    let mut adjacent = data.clone();
    adjacent["samples"][0]["receiver_tick"] = (pss + 1).into();
    assert_eq!(
        pose_at(adjacent, Some(&hash))["reason"],
        "no_telemetry_at_pss_tick"
    );
    let mut structural = data;
    structural["source_kind"] = "structural_fem".into();
    assert_eq!(
        pose_at(structural, Some(&hash))["reason"],
        "missing_flight_telemetry"
    );
}

#[test]
fn pss_to_latch_displacement_requires_both_recorded_ends_on_one_phase_centre() {
    let tick = u64::MAX - 3;
    let start = "2026-11-27T22:43:42.123456789Z";
    let end = "2026-11-27T22:43:42.123456801Z";
    let mut a = allocation();
    a["first_tick"] = (tick + 1).into();
    a["last_tick"] = (tick + 2).into();
    a["pss_arrival"] = json!({"receiver_tick":tick,"adc_channel_index":0,
        "phase_centre_id":"antenna","phase_centre_source":"test input wiring"});
    let mut input = log(&[locked("A", &a)]);
    input["diagnostic"] = true.into();
    input["antenna_phase_centre_id"] = "antenna".into();
    input["snapshots"][0]["tick"] = u64::MAX.into();
    input["snapshots"][0]["utc"] = end.into();
    input["adc_clock"] = json!({"model":"one_receiver_tick_per_complex_sample",
        "source":"test clock","receiver_tick_bounds":[tick-1,u64::MAX],"original_stream_bounds":[0,4]});
    let flight = json!({"schema":"leopnt-flight/v1","source":"test two-point telemetry",
        "source_kind":"telemetry","frame":"ITRF2000","receiver_id":"test receiver","clock_id":"test clock session",
        "antenna_phase_centre_id":"antenna","samples":[{"utc":end,"receiver_tick":u64::MAX,
        "antenna_position_ecef_m":[6378137.,0.,0.]},{"utc":start,"receiver_tick":tick,
        "antenna_position_ecef_m":[6378137.,0.,0.]}]});
    let check = |log: &Value, data: &Value| {
        let mut locks = serde_json::from_value::<ReceiverLog>(log.clone())
            .unwrap()
            .evaluate()
            .unwrap();
        locks.bind_arrival_poses(
            Some(&serde_json::from_value(data.clone()).unwrap()),
            Some(&"a".repeat(64)),
        );
        json!(locks)["snapshots"][0]["channels"][0]["pss_iq_address"]["counter_telemetry"].clone()
    };
    let stationary = check(&input, &flight);
    assert_eq!(stationary["latch_displacement"]["latch_tick"], u64::MAX);
    assert_eq!(stationary["latch_displacement"]["elapsed_ticks"], 3);
    assert_eq!(stationary["latch_displacement"]["distance_m"], 0.);
    assert!(stationary["latch_displacement"]["latch_position_ellipsoid_basis_ecef_m"].is_null());
    assert_eq!(
        stationary["latch_displacement"]["latch_covariance_reason"],
        "missing_latch_position_covariance"
    );
    assert_eq!(
        stationary["latch_displacement"]["delta_ecef_m"],
        json!([0., 0., 0.])
    );
    for (path, value, reason) in [
        (
            "/samples/0/receiver_tick",
            json!(tick + 2),
            "no_telemetry_at_latch_tick",
        ),
        (
            "/samples/0/utc",
            json!(start),
            "latch_utc_disagrees_with_telemetry",
        ),
        (
            "/samples/0/antenna_position_ecef_m",
            Value::Null,
            "missing_latch_antenna_position",
        ),
    ] {
        let mut data = flight.clone();
        *data.pointer_mut(path).unwrap() = value;
        let result = check(&input, &data);
        assert_eq!(result["status"], "available");
        assert!(result["latch_displacement"].is_null());
        assert_eq!(result["latch_displacement_reason"], reason);
    }
    input["antenna_phase_centre_id"] = "other".into();
    let result = check(&input, &flight);
    assert!(result["latch_displacement"].is_null());
    assert_eq!(
        result["latch_displacement_reason"],
        "missing_matching_latch_phase_centre"
    );
}

#[test]
fn relative_height_needs_a_unique_survey_datum_clock_and_antenna_reference() {
    let mut input = log(&[locked("A", &allocation())]);
    input["diagnostic"] = json!(true);
    input["antenna_phase_centre_id"] = json!("test antenna");
    let reference = json!({"id":"test mark","datum":"WGS84_ellipsoid","bounds_m":[-10.,-8.],
        "source":"diagnostic surveyed interval"});
    input["height_references"] = json!([reference]);
    input["snapshots"][0]["height_constraint"] = json!({"tick":4,"datum":"WGS84_ellipsoid",
        "source":"diagnostic co-latched differential height of the antenna",
        "relative_height":{"reference_id":"test mark","phase_centre_id":"test antenna","bounds_m":[10.,12.]}});
    let check = |data| run(data)["snapshots"][0]["height_reference_check"].clone();
    let accepted = check(input.clone());
    assert_eq!(accepted["absolute_bounds_m"], json!([0., 4.]));
    assert_eq!(accepted["reference"], reference);
    assert_eq!(accepted["provenance"], "derived");
    for (pointer, value, reason) in [
        (
            "/height_references",
            json!([]),
            "missing_or_ambiguous_height_reference",
        ),
        (
            "/height_references",
            json!([reference, reference]),
            "missing_or_ambiguous_height_reference",
        ),
        (
            "/height_references/0/datum",
            json!("EGM2008_orthometric"),
            "height_reference_datum_mismatch",
        ),
        (
            "/height_references/0/source",
            json!(" "),
            "missing_height_measurement_source",
        ),
        (
            "/height_references/0/bounds_m",
            json!(null),
            "invalid_reference_height_interval",
        ),
        (
            "/snapshots/0/height_constraint/relative_height/bounds_m",
            json!([3., 2.]),
            "invalid_relative_height_interval",
        ),
        (
            "/snapshots/0/height_constraint/tick",
            json!(3),
            "relative_height_requires_same_receiver_latch",
        ),
        (
            "/antenna_phase_centre_id",
            json!("other"),
            "relative_height_phase_centre_mismatch",
        ),
    ] {
        let mut bad = input.clone();
        *bad.pointer_mut(pointer).unwrap() = value;
        let result = check(bad);
        assert_eq!(result["reason"], reason);
        assert_eq!(result["status"], "unavailable");
        assert!(result["absolute_bounds_m"].is_null());
    }
    input["snapshots"][0]["height_constraint"]["bounds_m"] = json!([0., 4.]);
    assert_eq!(
        check(input)["reason"],
        "conflicting_absolute_and_relative_height"
    );
}

#[test]
fn verified_code5_ranges_bind_to_the_exact_allocation_without_an_external_orbit() {
    let mut input = log(&[locked("A", &allocation())]);
    input["diagnostic"] = true.into();
    let reference: Value =
        serde_json::from_str(include_str!("../docs/250msps_code5_summary.json")).unwrap();
    let first = &reference["frames"][0];
    let state = run(input.clone())["snapshots"][0]["channels"][0]["code5_state"].clone();
    let xyz = &first["ecef_position_m"];
    assert_eq!(
        state["satellite_ecef_m"],
        json!([xyz["x"], xyz["y"], xyz["z"]])
    );
    assert_eq!(
        state["h3_reference"]["matching_cells"]
            .as_array()
            .unwrap()
            .len(),
        10
    );
    assert_eq!(state["h3_reference"]["encoded_resolution"], Value::Null);
    input["snapshots"][0]["utc"] = first["naif_time"]["utc"].clone();
    let channel = &mut input["snapshots"][0]["channels"][0];
    channel["rf_bounds_hz"] = json!(starlink_downlink::simulation::DOWNLINK_BAND_HZ);
    channel["rf_measurement_source"] = "diagnostic band bounds".into();
    channel["corrected_range"] = json!({
        "tick":4, "value_m": 550000., "sigma_m": 2., "fleet_number":31848,
        "model":"decoded_code5_state_range_plus_receiver_clock",
        "code5_state_gps_ns":state["gps_ns"], "code5_allocation_sha256":state["allocation_sha256"],
        "timing_reference_source":"synthetic timing relationship for this test only",
        "correction_source":"test only, range referred to the exact decoded ECEF vector",
        "uncertainty_model":"independent_one_sigma", "uncertainty_source":"test assumption"
    });
    let bound = |v: Value| {
        let mut report = serde_json::from_value::<ReceiverLog>(v)
            .unwrap()
            .evaluate()
            .unwrap();
        report.bind_ranges(&[], &[]).unwrap();
        json!(report)["snapshots"][0]["ranging"].clone()
    };
    let rows = bound(input.clone());
    assert_eq!(rows["observations"].as_array().unwrap().len(), 1);
    let r = &rows["observations"][0];
    assert_eq!(r["satellite_ecef_m"], state["satellite_ecef_m"]);
    assert_eq!(r["h3_search_center_ecef_m"], state["ground_vector_ecef_m"]);
    assert_eq!(r["geometry_source"], "decoded_code5");
    for key in [
        "code5_state_gps_ns",
        "code5_allocation_sha256",
        "timing_reference_source",
        "correction_source",
        "sigma_m",
        "tick",
    ] {
        let mut missing = input.clone();
        missing["snapshots"][0]["channels"][0]["corrected_range"][key] = Value::Null;
        let bad = bound(missing);
        assert_eq!(bad["observations"], json!([]), "{key}");
        assert_eq!(bad["excluded"].as_array().unwrap().len(), 1);
    }
}

#[test]
fn real_header_and_codewords_identify_the_same_fleet_on_two_channels() {
    let a = allocation();
    let channels = [locked("A", &a), locked("B", &a)];
    let result = run(log(&channels));
    let s = &result["snapshots"][0];
    assert_eq!(s[COUNT], 1);
    assert_eq!(s["channels"][0]["fleet_number"], 31848);
    assert_eq!(s["channels"][1]["fleet_number"], 31848);
    assert!(s["utc"].is_null());
    assert!(s[BAND_COUNT].is_null());
    let mut input = log(&channels);
    let ch = &mut input["snapshots"][0]["channels"][0];
    // Exercise band endpoints only, without asserting the tuning of the recording.
    ch["rf_bounds_hz"] = json!(starlink_downlink::simulation::DOWNLINK_BAND_HZ);
    ch["rf_measurement_source"] = "test-only band boundary".into();
    assert_eq!(run(input.clone())["snapshots"][0][BAND_COUNT], 1);
    input["snapshots"][0]["channels"][0]["claimed_fleet_number"] = Value::Null;
    assert!(serde_json::from_value::<ReceiverLog>(input).is_err());
}

#[test]
fn incomplete_identity_bad_timing_or_bad_parity_cannot_publish_a_count() {
    let a = allocation();
    let pristine = log(&[locked("A", &a)]);
    let bad_crc = format!("{}00", &a["h1_hex"].as_str().unwrap()[..14]);
    let encoded = a["codewords_hex"][0].as_str().unwrap();
    let modified = format!(
        "{:02x}{}",
        u8::from_str_radix(&encoded[..2], 16).unwrap() ^ 1,
        &encoded[2..]
    );
    for (path, value) in [
        ("/source", Value::Null),
        ("/clock_id", Value::Null),
        ("/receiver_id", Value::Null),
        ("/snapshot_mode", json!("sequential_poll")),
        ("/channel_ids", json!(["A", "B"])),
        ("/channel_ids", Value::Null),
        ("/channel_inventory_complete", Value::Null),
        ("/channel_inventory_complete", json!(false)),
        ("/snapshots/0/tick", Value::Null),
        ("/snapshots/0/channels/0/tracking", Value::Null),
        ("/snapshots/0/channels/0/lock_start_tick", json!(3)),
        ("/snapshots/0/channels/0/allocation/last_tick", json!(5)),
        ("/snapshots/0/channels/0/allocation/h1_hex", json!(bad_crc)),
        (
            "/snapshots/0/channels/0/allocation/codewords_hex",
            json!([]),
        ),
        (
            "/snapshots/0/channels/0/allocation/codewords_hex/0",
            json!(modified),
        ),
        ("/snapshots/0/channels/0/allocation", Value::Null),
    ] {
        let mut bad = pristine.clone();
        *bad.pointer_mut(path).unwrap() = value;
        let s = &run(bad)["snapshots"][0];
        assert_eq!(s["status"], "unavailable", "{path}");
        assert!(s.get(COUNT).unwrap().is_null(), "{path}");
        assert!(s.get(BAND_COUNT).unwrap().is_null(), "{path}");
        assert!(
            !s["missing_inputs"].as_array().unwrap().is_empty(),
            "{path}"
        );
    }
}

#[test]
fn measured_no_locks_and_uncertain_rf_are_distinct() {
    let off = json!({"channel_id":"A","tracking":false});
    let result = run(log(&[off]));
    assert_eq!(result["snapshots"][0][COUNT], 0);
    assert_eq!(result["snapshots"][0][BAND_COUNT], 0);
    let mut c = locked("A", &allocation());
    let [low, high] = starlink_downlink::simulation::DOWNLINK_BAND_HZ;
    for (bounds, source, expected) in [
        ([low, high], Value::Null, Value::Null),
        ([low - 1, low], "algebra test".into(), Value::Null),
        ([high, low], "algebra test".into(), Value::Null),
        ([high + 1, high + 2], "algebra test".into(), json!(0)),
    ] {
        c["rf_bounds_hz"] = json!(bounds);
        c["rf_measurement_source"] = source;
        let row = &run(log(&[c.clone()]))["snapshots"][0];
        assert_eq!(row[COUNT], 1);
        assert_eq!(row[BAND_COUNT], expected);
    }
}

#[test]
fn flight_join_requires_matching_hardware_identity_tick_and_consistent_utc() {
    let utc = "2025-01-22T02:09:21Z";
    let mut input = log(&[json!({"channel_id":"A","tracking":false})]);
    input["snapshots"][0]["utc"] = utc.into();
    let report = serde_json::from_value::<ReceiverLog>(input)
        .unwrap()
        .evaluate()
        .unwrap();
    let reference = json!({"schema":"leopnt-flight/v1","source":"join test","source_kind":"telemetry",
        "frame":"ITRF2000","receiver_id":"test receiver","clock_id":"test clock session","samples":[{"utc":utc,"receiver_tick":4}]});
    for (path, value, expected) in [
        (
            "/samples/0/utc",
            json!("2025-01-22T02:09:21.000000000Z"),
            json!(0),
        ),
        (
            "/samples/0/utc",
            json!("2025-01-22T02:09:21.000000001Z"),
            Value::Null,
        ),
        ("/receiver_id", json!("another receiver"), Value::Null),
        ("/clock_id", json!("another boot"), Value::Null),
        ("/samples/0/receiver_tick", Value::Null, Value::Null),
        ("/samples/0/receiver_tick", json!(5), Value::Null),
    ] {
        let mut input = reference.clone();
        *input.pointer_mut(path).unwrap() = value;
        let f: Flight = serde_json::from_value(input).unwrap();
        let mut result = flight::evaluate(&[], &f, None, 0.).unwrap();
        report.attach(&f, &mut result).unwrap();
        assert_eq!(result[COUNT], expected, "{path}");
        assert_eq!(result["epochs"][0][BAND_COUNT], expected, "{path}");
        let evidence = &result["epochs"][0]["lock_evidence"];
        if expected.is_null() {
            assert!(evidence.is_null(), "{path}");
        } else {
            assert_eq!(evidence["in_band"]["maximum_count"], 0, "{path}");
            assert_eq!(evidence["in_band"]["at_least_four"], false, "{path}");
        }
        assert!(result["localization"]["position"].is_null());
        assert_eq!(result["localization"]["rank"], 0);
    }
    let f: Flight = serde_json::from_value(reference).unwrap();
    for (label, status, expected) in [
        (Value::Null, "matched", json!(0)),
        (
            json!("2025-02-30T02:09:21Z"),
            "rejected_latch_utc",
            Value::Null,
        ),
    ] {
        let mut raw = log(&[json!({"channel_id":"A","tracking":false})]);
        raw["snapshots"][0]["utc"] = label;
        let locks = serde_json::from_value::<ReceiverLog>(raw)
            .unwrap()
            .evaluate()
            .unwrap();
        let mut result = flight::evaluate(&[], &f, None, 0.).unwrap();
        locks.attach(&f, &mut result).unwrap();
        assert_eq!(result["epochs"][0]["receiver_clock_join_status"], status);
        assert_eq!(result["epochs"][0][COUNT], expected);
        assert!(result["localization"]["position"].is_null());
    }
}

#[test]
fn duplicate_channels_or_ticks_are_rejected() {
    let ch = json!({"channel_id":"A","tracking":false});
    let r = log(&[ch.clone(), ch]);
    let mut dup_tick = log(&[json!({"channel_id":"B","tracking":false})]);
    let second = dup_tick["snapshots"][0].clone();
    dup_tick["snapshots"].as_array_mut().unwrap().push(second);
    for input in [r, dup_tick] {
        let parsed: ReceiverLog = serde_json::from_value(input).unwrap();
        assert!(parsed.evaluate().is_err());
    }
}

#[test]
fn no_lock_state_carries_through_a_gap_or_an_explicit_loss() {
    let channel = locked("A", &allocation());
    let mut input = log(&[channel]);
    let mut next = input["snapshots"][0].clone();
    next["tick"] = 6.into();
    next["channels"][0]["allocation"] = Value::Null;
    input["snapshots"].as_array_mut().unwrap().insert(0, next);
    let result = run(input.clone());
    assert_eq!(result["snapshots"][0][COUNT], 1);
    assert!(result["snapshots"][1].get(COUNT).unwrap().is_null());
    input["snapshots"]
        .as_array_mut()
        .unwrap()
        .push(json!({"tick":5,"channels":[{"channel_id":"A","tracking":false}]}));
    let parsed = serde_json::from_value::<ReceiverLog>(input).unwrap();
    assert!(parsed.evaluate().is_err());
}

#[test]
fn every_archived_allocation_passes_the_receiver_log_byte_checks() {
    let reference: Value =
        serde_json::from_str(include_str!("../docs/250msps_code5_full.json")).unwrap();
    for frame in reference["frames"].as_array().unwrap() {
        let mut a = allocation();
        a["h1_hex"] = json!(frame["h1"]["words"]
            .as_array()
            .unwrap()
            .iter()
            .map(|w| w.as_str().unwrap().trim_start_matches("0x"))
            .collect::<String>());
        a["codewords_hex"] = json!(frame["code5"]
            .as_array()
            .unwrap()
            .iter()
            .map(|w| &w["codeword_hex"])
            .collect::<Vec<_>>());
        let s = &run(log(&[locked("test", &a)]))["snapshots"][0];
        assert_eq!(s[COUNT], 1);
        assert_eq!(s["channels"][0]["fleet_number"], frame["record"]["fleet"]);
    }
}

#[test]
fn cli_reports_receiver_evidence_without_orbit_files() {
    let dir = std::env::temp_dir().join(format!("leopnt-latch-cli-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let log_file = dir.join("locks.json");
    let flight_file = dir.join("poses.json");
    let data = log(&[locked("test", &allocation())]);
    let raw = serde_json::to_vec(&data).unwrap();
    std::fs::write(&log_file, &raw).unwrap();
    std::fs::write(&flight_file, serde_json::to_vec(&json!({
        "schema":"leopnt-flight/v1","source":"test-only hardware join","source_kind":"telemetry","frame":"ITRF2000",
        "receiver_id":"test receiver","clock_id":"test clock session",
        "samples":[{"utc":"2025-01-22T02:09:21Z","receiver_tick":4}]
    })).unwrap()).unwrap();
    for with_flight in [false, true] {
        let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_starlink-simulate"));
        cmd.args(["flight", "--receiver-log"]).arg(&log_file);
        if with_flight {
            cmd.arg("--telemetry").arg(&flight_file);
        }
        let run = cmd.output().unwrap();
        assert!(
            run.status.success(),
            "{}",
            String::from_utf8_lossy(&run.stderr)
        );
        let r: Value = serde_json::from_slice(&run.stdout).unwrap();
        if with_flight {
            assert_eq!(r[COUNT], 1);
            assert_eq!(r["geometry_status"], "unavailable");
            assert_eq!(r["localization"]["rank"], 0);
        } else {
            assert_eq!(r["snapshots"][0][COUNT], 1);
        }
        assert_eq!(
            r["input_files"][0]["sha256"],
            json!(starlink_downlink::bits::sha256_hex(&raw))
        );
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn missing_channel_rows_and_empty_logs_do_not_claim_zero() {
    let mut data = log(&[json!({"channel_id":"A","tracking":false})]);
    data["snapshots"][0]["channels"] = Value::Null;
    let r = run(data.clone());
    assert_eq!(r["status"], "unavailable");
    assert!(r["snapshots"][0].get(COUNT).unwrap().is_null());
    let b = &r["snapshots"][0]["lock_evidence"]["in_band"];
    assert!(b["minimum_count"].is_null() && b["maximum_count"].is_null());
    assert!(b["at_least_four"].is_null());
    data["snapshots"] = Value::Null;
    let r = run(data);
    assert_eq!(r["status"], "unavailable");
    assert!(r["snapshots"].as_array().unwrap().is_empty());
    assert!(!r["missing_inputs"].as_array().unwrap().is_empty());
}

#[test]
fn band_locks_are_attributed_only_to_documented_physical_inputs_at_each_latch() {
    let mut log: Value = serde_json::from_str(include_str!(
        "../viewer/web/reports/four-code5-diagnostic.json"
    ))
    .unwrap();
    let evidence = |log: &Value| run(log.clone())["snapshots"][0]["lock_evidence"].clone();
    let initial = evidence(&log);
    assert!(initial["antenna_ports_at_latch"]["ports"].is_null());
    assert!(initial["antenna_ports_at_latch"]["at_least_four_on_one_port"].is_null());
    let mut three = log.clone();
    three["channel_ids"].as_array_mut().unwrap().truncate(3);
    three["snapshots"][0]["channels"]
        .as_array_mut()
        .unwrap()
        .truncate(3);
    let unassigned = evidence(&three);
    assert!(unassigned["antenna_ports_at_latch"]["ports"].is_null());
    assert_eq!(
        unassigned["antenna_ports_at_latch"]["at_least_four_on_one_port"],
        false
    );
    assert_eq!(initial["in_band"]["minimum_count"], 5);
    let route = |name| json!({"port_id":name,"source":"test RF switch readback at the latch"});
    for (i, c) in log["snapshots"][0]["channels"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .enumerate()
    {
        c["antenna_input"] = route(if i < 3 { "top" } else { "side" });
    }
    let limits = |row: &Value, port: &str| {
        let b = &row["antenna_ports_at_latch"]["ports"][port];
        json!([b["minimum_count"], b["maximum_count"], b["at_least_four"]])
    };
    let split = evidence(&log);
    assert_eq!(
        split["antenna_ports_at_latch"]["at_least_four_on_one_port"],
        false
    );
    assert_eq!(limits(&split, "top"), json!([3, 3, false]));
    assert_eq!(limits(&split, "side"), json!([2, 2, false]));
    assert_eq!(split["in_band"]["at_least_four"], true);
    let mut idle = log.clone();
    for c in idle["snapshots"][0]["channels"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .skip(3)
    {
        *c = json!({"channel_id":c["channel_id"], "antenna_input":route("side"), "tracking":false});
    }
    assert_eq!(limits(&evidence(&idle), "side"), json!([0, 0, false]));
    log["snapshots"][0]["channels"][3]["antenna_input"] = route("top");
    assert_eq!(
        evidence(&log)["antenna_ports_at_latch"]["at_least_four_on_one_port"],
        true
    );
    assert_eq!(limits(&evidence(&log), "top"), json!([4, 4, true]));
    let mut changed = log["snapshots"][0].clone();
    changed["tick"] = json!(u64::MAX);
    changed["channels"][2]["antenna_input"] = route("side");
    let mut switched = log.clone();
    switched["snapshots"].as_array_mut().unwrap().push(changed);
    let checked = run(switched);
    assert_eq!(
        limits(&checked["snapshots"][1]["lock_evidence"], "top"),
        json!([3, 3, false])
    );
    // Moving the switch does not interrupt the receiver's recorded identity.
    assert_eq!(
        checked["snapshots"][1]["lock_evidence"]["in_band"]["minimum_count"],
        5
    );
    log["snapshots"][0]["channels"][3]["antenna_input"]["source"] = json!(" ");
    let partial = evidence(&log);
    assert!(partial["antenna_ports_at_latch"]["at_least_four_on_one_port"].is_null());
    assert_eq!(limits(&partial, "top"), json!([3, 4, null]));
    assert_eq!(limits(&partial, "side"), json!([1, 2, false]));
    // A second channel for a known identity cannot add a possible new fleet.
    log["snapshots"][0]["channels"][3]["allocation"] =
        log["snapshots"][0]["channels"][0]["allocation"].clone();
    assert_eq!(limits(&evidence(&log), "top"), json!([3, 3, false]));
    log["snapshots"][0]["channels"][1]["rf_measurement_source"] = Value::Null;
    assert_eq!(limits(&evidence(&log), "top"), json!([2, 3, false]));
    log["snapshots"][0]["channels"]
        .as_array_mut()
        .unwrap()
        .pop();
    assert_eq!(limits(&evidence(&log), "top"), json!([2, 4, null]));
    log["channel_inventory_complete"] = false.into();
    assert_eq!(limits(&evidence(&log), "top"), json!([2, null, null]));
    log["snapshot_mode"] = "sequential_poll".into();
    assert!(evidence(&log)["antenna_ports_at_latch"]["ports"].is_null());
}

#[test]
fn corrected_ranges_from_distinct_antenna_inputs_need_a_common_reference() {
    let mut log: Value = serde_json::from_str(include_str!(
        "../viewer/web/reports/four-code5-diagnostic.json"
    ))
    .unwrap();
    let ranges = |input: &Value| {
        let mut report = serde_json::from_value::<ReceiverLog>(input.clone())
            .unwrap()
            .evaluate()
            .unwrap();
        report.bind_ranges(&[], &[]).unwrap();
        json!(report)["snapshots"][0]["ranging"].clone()
    };
    let baseline = ranges(&log)["observations"].clone();
    assert_eq!(baseline.as_array().unwrap().len(), 4);
    for (i, c) in log["snapshots"][0]["channels"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .enumerate()
    {
        c["antenna_input"] =
            json!({"port_id":if i < 3 {"top"} else {"side"},"source":"diagnostic switch readback"});
    }
    let mixed = ranges(&log);
    assert!(mixed["observations"].as_array().unwrap().is_empty());
    assert!(mixed["excluded"]
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r["reason"] == "common_corrected_range_phase_centre_required"));
    let mut unsourced = log.clone();
    for c in unsourced["snapshots"][0]["channels"]
        .as_array_mut()
        .unwrap()
    {
        c["antenna_input"]["source"] = Value::Null;
    }
    assert!(ranges(&unsourced)["observations"]
        .as_array()
        .unwrap()
        .is_empty());
    // A common name on the receiver alone cannot calibrate separate RF paths.
    log["antenna_phase_centre_id"] = "test reference".into();
    assert!(ranges(&log)["observations"].as_array().unwrap().is_empty());
    for c in log["snapshots"][0]["channels"].as_array_mut().unwrap() {
        if let Some(r) = c.get_mut("corrected_range") {
            r["phase_centre_id"] = "test reference".into();
        }
    }
    let corrected = ranges(&log);
    for (i, b) in baseline.as_array().unwrap().iter().enumerate() {
        assert_eq!(
            corrected["observations"][i]["pseudorange_m"],
            b["pseudorange_m"]
        );
        assert_eq!(
            corrected["observations"][i]["phase_centre_id"],
            "test reference"
        );
    }
    log["snapshots"][0]["channels"][1]["corrected_range"]["phase_centre_id"] =
        "other origin".into();
    assert_eq!(ranges(&log)["observations"].as_array().unwrap().len(), 3);
    log["snapshots"][0]["channels"][2]["corrected_range"]["correction_source"] = Value::Null;
    assert_eq!(ranges(&log)["observations"].as_array().unwrap().len(), 2);
    log["antenna_phase_centre_id"] = Value::Null;
    assert!(ranges(&log)["observations"].as_array().unwrap().is_empty());
}

#[test]
fn four_identity_overlap_requires_a_common_clock_and_distinct_uninterrupted_locks() {
    let mut log: Value = serde_json::from_str(include_str!(
        "../viewer/web/reports/four-code5-diagnostic.json"
    ))
    .unwrap();
    let end = u64::MAX;
    let row = &mut log["snapshots"][0];
    row["tick"] = json!(end);
    let channels = row["channels"].as_array_mut().unwrap();
    for (c, age) in channels.iter_mut().zip([2, 20, 10, 5, 1]) {
        c["lock_start_tick"] = json!(end - age);
        c["allocation"]["first_tick"] = json!(end);
        c["allocation"]["last_tick"] = json!(end);
        c.as_object_mut().unwrap().remove("corrected_range");
    }
    let mut duplicate = channels[0].clone();
    duplicate["channel_id"] = json!("second tracker for the same test signal");
    duplicate["lock_start_tick"] = json!(end - 50);
    channels.push(duplicate);
    // A partial inventory can prove the four known locks overlap.
    log["channel_inventory_complete"] = json!(false);
    let overlap =
        |l: &Value| run(l.clone())["snapshots"][0]["lock_evidence"]["four_fleet_overlap"].clone();
    let r = overlap(&log);
    assert_eq!(r["start_tick"], end - 5);
    assert_eq!(r["end_tick"], end);
    assert_eq!(r["elapsed_ticks"], 5);
    assert_eq!(r["fleet_numbers"], json!([0, 1, 2, 3]));
    for c in log["snapshots"][0]["channels"].as_array_mut().unwrap() {
        c["lock_start_tick"] = json!(end);
    }
    let instant = overlap(&log);
    assert_eq!(instant["elapsed_ticks"], 0);
    assert_eq!(instant["fleet_numbers"], json!([0, 1, 2, 3, 4]));
    let mut unsynchronized = log.clone();
    unsynchronized["snapshot_mode"] = json!("sequential_poll");
    assert!(overlap(&unsynchronized)["start_tick"].is_null());
    // Five distinct signals across two disjoint locks, three in each latch.
    let mut disjoint = log.clone();
    let all = log["snapshots"][0]["channels"].as_array().unwrap();
    let mut latches = Vec::new();
    for (start, group) in [(0, &all[0..3]), (20, &all[2..5])] {
        let mut group = group.to_vec();
        for c in &mut group {
            c["lock_start_tick"] = json!(start);
            c["allocation"]["first_tick"] = json!(start + 1);
            c["allocation"]["last_tick"] = json!(start + 2);
        }
        latches.push(json!({"tick":start+10,"channels":group}));
    }
    disjoint["snapshots"] = json!(latches);
    assert!(run(disjoint)["snapshots"]
        .as_array()
        .unwrap()
        .iter()
        .all(|s| s["lock_evidence"]["four_fleet_overlap"]["elapsed_ticks"].is_null()));
    log["snapshots"][0]["channels"]
        .as_array_mut()
        .unwrap()
        .drain(2..5);
    let missing = overlap(&log);
    assert_eq!(missing["status"], "unavailable");
    for key in ["start_tick", "end_tick", "elapsed_ticks", "fleet_numbers"] {
        assert!(missing[key].is_null());
    }
}

#[test]
fn partial_common_latches_bound_distinct_fleets_without_inventing_an_exact_count() {
    let mut log: Value = serde_json::from_str(include_str!(
        "../viewer/web/reports/four-code5-diagnostic.json"
    ))
    .unwrap();
    let scope = |log: &Value| run(log.clone())["snapshots"][0].clone();
    let limits = |s: &Value, kind: &str| {
        let b = &s["lock_evidence"][kind];
        json!([b["minimum_count"], b["maximum_count"], b["at_least_four"]])
    };
    let complete = scope(&log);
    assert_eq!(limits(&complete, "in_band"), json!([5, 5, true]));
    assert_eq!(complete["lock_evidence"]["diagnostic"], true);
    assert!(complete[COUNT].is_null());
    // Four actual packets in the test latch; no reported state for its fifth slot.
    log["snapshots"][0]["channels"]
        .as_array_mut()
        .unwrap()
        .pop();
    let four = scope(&log);
    assert!(four["diagnostic_lock_count"].is_null());
    assert_eq!(limits(&four, "all"), json!([4, 5, true]));
    assert_eq!(limits(&four, "in_band"), json!([4, 5, true]));
    assert_eq!(
        four["lock_evidence"]["in_band"]["verified_fleet_numbers"],
        json!([0, 1, 2, 3])
    );
    // A fourth verified identity has ambiguous RF; it could still be in-band.
    log["snapshots"][0]["channels"][3]["rf_measurement_source"] = Value::Null;
    assert_eq!(limits(&scope(&log), "in_band"), json!([3, 5, null]));
    log["channel_inventory_complete"] = false.into();
    let unknown_capacity = scope(&log);
    assert_eq!(limits(&unknown_capacity, "all"), json!([4, null, true]));
    assert_eq!(limits(&unknown_capacity, "in_band"), json!([3, null, null]));
    // No shared clock, no latch, or a contradictory complete roster cannot
    // establish even the positive simultaneous lower bound.
    for field in ["source", "clock_id", "receiver_id", "snapshot_mode"] {
        let mut bad = log.clone();
        bad[field] = Value::Null;
        assert_eq!(limits(&scope(&bad), "all"), json!([null, null, null]));
    }
    let mut bad = log.clone();
    bad["snapshots"][0]["tick"] = Value::Null;
    assert_eq!(limits(&scope(&bad), "all"), json!([null, null, null]));
    log["channel_inventory_complete"] = true.into();
    log["snapshots"][0]["channels"][0]["channel_id"] = "undeclared".into();
    assert_eq!(limits(&scope(&log), "in_band"), json!([null, null, null]));
}

#[test]
fn bounds_deduplicate_rf_ambiguity_and_leave_unidentified_slots_unresolved() {
    let mut a = locked("A", &allocation());
    a["rf_bounds_hz"] = json!(starlink_downlink::simulation::DOWNLINK_BAND_HZ);
    a["rf_measurement_source"] = "test input".into();
    let b = locked("B", &allocation()); // same fleet, RF absent
    let mut c = locked("C", &allocation());
    c["allocation"] = Value::Null;
    c["rf_bounds_hz"] = json!([10_000_000_000_u64, 10_000_000_001_u64]);
    c["rf_measurement_source"] = "test input".into();
    let mut hardware = log(&[a.clone(), b, c]);
    let snap = &run(hardware.clone())["snapshots"][0];
    assert_eq!(snap["lock_evidence"]["diagnostic"], false);
    assert!(snap[COUNT].is_null() && snap[BAND_COUNT].is_null());
    for (kind, limit) in [("all", 2), ("in_band", 1)] {
        let b = &snap["lock_evidence"][kind];
        assert_eq!(b["verified_fleet_numbers"], json!([31848]));
        assert_eq!(b["minimum_count"], 1);
        assert_eq!(b["maximum_count"], limit);
        assert_eq!(b["at_least_four"], false);
    }
    hardware["snapshots"][0]["channels"] = json!([{"channel_id":"A","tracking":false}]);
    let partial = &run(hardware)["snapshots"][0]["lock_evidence"]["all"];
    assert!(partial["minimum_count"].is_null());
    assert_eq!(partial["maximum_count"], 2);
    assert_eq!(partial["at_least_four"], false);
    let none = run(log(&[json!({"channel_id":"A","tracking":false})]));
    let b = &none["snapshots"][0]["lock_evidence"]["in_band"];
    assert_eq!(b["minimum_count"], 0);
    assert_eq!(b["maximum_count"], 0);
}

#[test]
fn diagnostic_fleet_words_are_reproducible_from_the_reference_layout() {
    use starlink_downlink::bits::{bytes_to_bits_msb, format_hex_bytes, parse_hex_bytes};
    use starlink_downlink::code5::{default_code, descramble_codeword, FLEET_BIT, FLEET_WIDTH, K};
    use starlink_downlink::pn::Pn15;
    // Only the fleet bit field and its LDPC parity change in these fixture words.
    // They are laboratory codewords and carry no physical identity claim.
    let a = allocation();
    let bytes = parse_hex_bytes(a["codewords_hex"][0].as_str().unwrap()).unwrap();
    let original = bytes_to_bits_msb(&bytes);
    let block = descramble_codeword(&original, &Pn15::new()).unwrap();
    let first = usize::from(block[0]) * 8 + FLEET_BIT;
    let mut words = Vec::new();
    for fleet in 0..8usize {
        let mut systematic = original[..K].to_vec();
        for j in 0..FLEET_WIDTH {
            let i = first + j;
            systematic[i] ^= ((block[i / 8] >> (i % 8)) & 1) ^ ((fleet >> j) & 1) as u8;
        }
        let output = default_code().encode_systematic(&systematic).unwrap();
        words.push(format_hex_bytes(
            &starlink_downlink::code5::bits_to_bytes_msb(&output),
        ));
    }
    let stored: Vec<String> = serde_json::from_str(include_str!(
        "../viewer/tests/fixtures/diagnostic-fleet-first-words.json"
    ))
    .unwrap();
    assert_eq!(words, stored);
}
