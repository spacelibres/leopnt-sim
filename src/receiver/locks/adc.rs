//! Corroborate the ADC interval containing a packet's PSS against a receiver
//! counter. Neither a decoded message epoch nor a file offset is a clock anchor.
use super::present;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct AdcClock {
    model: Option<String>,
    source: Option<String>,
    dataset_sha512: Option<String>,
    metadata_sha256: Option<String>,
    receiver_tick_bounds: Option<[u64; 2]>,
    original_stream_bounds: Option<[u64; 2]>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PssArrival {
    receiver_tick: Option<u64>,
    adc_channel_index: Option<usize>,
    phase_centre_id: Option<String>,
    phase_centre_source: Option<String>,
    utc: Option<String>,
}

impl PssArrival {
    pub(super) fn address(
        &self,
        clock: Option<&AdcClock>,
        lock_start: Option<u64>,
        first_allocation_tick: Option<u64>,
        usable_lock: bool,
    ) -> Value {
        let result = (|| {
            if !usable_lock {
                return Err("verified_lock_and_clock_session");
            }
            let c = clock.ok_or("missing_adc_clock")?;
            if c.model.as_deref() != Some("one_receiver_tick_per_complex_sample")
                || !present(&c.source)
            {
                return Err("documented_one_to_one_sample_clock");
            }
            let [lo, hi] = c.receiver_tick_bounds.ok_or("missing_counter_bounds")?;
            let [first, last] = c.original_stream_bounds.ok_or("missing_stream_bounds")?;
            if hi <= lo || last <= first || hi - lo != last - first {
                return Err("inconsistent_counter_and_sample_bounds");
            }
            let tick = self.receiver_tick.ok_or("missing_recorded_pss_tick")?;
            let lane = self.adc_channel_index.ok_or("missing_adc_channel_index")?;
            if !(lo..=hi).contains(&tick)
                || !lock_start
                    .zip(first_allocation_tick)
                    .is_some_and(|(start, end)| (start..=end).contains(&tick))
            {
                return Err("pss_outside_clock_interval_or_current_lock");
            }
            Ok((tick, lane, first + (tick - lo)))
        })();
        let mut address = match result {
            Ok((tick, lane, index)) => json!({"status":"available", "receiver_tick":tick,
                "adc_channel_index":lane, "original_stream_index":index, "reason":null}),
            Err(reason) => {
                json!({"status":"unavailable","receiver_tick":null,"adc_channel_index":null,
                "original_stream_index":null,"reason":reason})
            }
        };
        if self.phase_centre_id.is_some()
            || self.phase_centre_source.is_some()
            || self.utc.is_some()
        {
            address["antenna_at_pss"] = json!({"phase_centre_id":self.phase_centre_id,
                "source":self.phase_centre_source,"utc":self.utc});
        }
        address
    }
}

// The browser's JSON bridge carries u64 values beyond 2^53 as decimal strings.
fn counter(v: &Value) -> Option<u64> {
    v.as_u64().or_else(|| v.as_str()?.parse().ok())
}

// A PSS occurrence corroborates the packet used for the geometry. Its range
// and uncertainty still belong to the independent correction producer.
fn range_at_latch<'a>(snapshot: &'a Value, channel: &Value, clock: &Value) -> Option<&'a Value> {
    let tick = counter(&snapshot["tick"])?;
    let state = &channel["code5_state"];
    let clock_id = clock.as_str()?;
    let utc = snapshot["utc"].as_str()?;
    let gps = state["gps_ns"].as_str()?;
    let channel_id = channel["channel_id"].as_str()?;
    let mut matches = snapshot["ranging"]["observations"]
        .as_array()?
        .iter()
        .filter(|r| {
            r["geometry_source"] == "decoded_code5"
                && r["channel_id"] == channel_id
                && r["fleet_number"] == channel["fleet_number"]
                && r["code5_allocation_sha256"] == state["allocation_sha256"]
                && r["state_gps_ns"] == gps
                && r["clock_id"] == clock_id
                && r["utc"] == utc
                && counter(&r["latch_tick"]) == Some(tick)
                && ["pseudorange_m", "sigma_m"]
                    .iter()
                    .all(|k| r[k].as_f64().is_some_and(|x| x.is_finite() && x > 0.0))
                && [
                    "timing_reference_source",
                    "correction_source",
                    "uncertainty_source",
                ]
                .iter()
                .all(|k| r[k].as_str().is_some_and(|s| !s.trim().is_empty()))
        });
    let row = matches.next()?;
    matches.next().is_none().then_some(row)
}

pub fn recording_clock_check<'a>(
    log: &Value,
    log_digest: Option<&str>,
    dataset: &Value,
    records: impl Iterator<Item = &'a Value>,
) -> Option<Value> {
    let snapshots = log["snapshots"].as_array()?;
    if log["adc_clock"].is_null()
        && !snapshots.iter().any(|s| {
            s["channels"]
                .as_array()
                .is_some_and(|cs| cs.iter().any(|c| !c["pss_iq_address"].is_null()))
        })
    {
        return None;
    }
    let clock = &log["adc_clock"];
    let digest_matches = |key: &str, size| {
        clock[key]
            .as_str()
            .zip(dataset[key].as_str())
            .is_some_and(|(a, b)| {
                a.len() == size
                    && a.bytes().all(|n| n.is_ascii_hexdigit())
                    && a.eq_ignore_ascii_case(b)
            })
    };
    let bound_files =
        digest_matches("dataset_sha512", 128) && digest_matches("metadata_sha256", 64);
    let sourced_log =
        log_digest.is_some_and(|d| d.len() == 64 && d.bytes().all(|b| b.is_ascii_hexdigit()));
    let mut index = BTreeMap::new();
    let mut unanchored = BTreeSet::new();
    for (i, r) in records.enumerate() {
        let (Some(digest), Some(lane), Some(fleet)) = (
            r["allocation_sha256"].as_str(),
            r["channel_index"].as_u64(),
            r["fleet_number"].as_u64(),
        ) else {
            continue;
        };
        let key = (digest, fleet, lane);
        let Some(sample) = counter(&r["pss_sample"]["original_stream_index"]) else {
            unanchored.insert(key);
            continue;
        };
        if let Some(storage) = counter(&r["pss_sample"]["storage_index"]) {
            index
                .entry((key, sample))
                .and_modify(|hit| *hit = None)
                .or_insert(Some((i, storage)));
        }
    }
    let mut rows = Vec::new();
    for s in snapshots {
        let mut checks = Vec::new();
        let mut fleets = BTreeSet::new();
        let mut ranged_fleets = BTreeSet::new();
        let mut ranged_ticks = BTreeSet::new();
        let mut ticks = BTreeSet::new();
        for c in s["channels"].as_array().into_iter().flatten() {
            let a = &c["pss_iq_address"];
            if a.is_null() {
                continue;
            }
            let hit = (|| {
                if dataset["diagnostic"] == true {
                    return Err("diagnostic_iq_has_no_hardware_clock");
                }
                if a["status"] != "available" {
                    return Err(a["reason"].as_str().unwrap_or("missing_pss_address"));
                }
                if !bound_files {
                    return Err("recording_or_metadata_digest_mismatch");
                }
                let digest = c["code5_state"]["allocation_sha256"]
                    .as_str()
                    .ok_or("missing_verified_allocation")?;
                let fleet = c["fleet_number"].as_u64().ok_or("missing_verified_fleet")?;
                let tick = counter(&a["receiver_tick"]).ok_or("missing_recorded_pss_tick")?;
                let sample =
                    counter(&a["original_stream_index"]).ok_or("missing_original_stream_sample")?;
                let lane = a["adc_channel_index"]
                    .as_u64()
                    .ok_or("missing_adc_channel_index")?;
                let key = (digest, fleet, lane);
                let (i, storage) = index
                    .get(&(key, sample))
                    .ok_or_else(|| {
                        if unanchored.contains(&key) {
                            "missing_iq_original_stream_index"
                        } else {
                            "no_matching_iq_event"
                        }
                    })?
                    .ok_or("ambiguous_iq_event")?;
                fleets.insert(fleet);
                ticks.insert(tick);
                Ok(
                    json!({"status":"available","reason":null,"receiver_tick":tick,"adc_channel_index":lane,
                    "original_stream_index":sample,"storage_index":storage,"record_index":i}),
                )
            })();
            let mut check = hit.unwrap_or_else(|reason| json!({"status":"unavailable","reason":reason,
                "receiver_tick":null,"adc_channel_index":null,"original_stream_index":null,"storage_index":null,"record_index":null}));
            check["channel_id"] = c["channel_id"].clone();
            check["fleet_number"] = c["fleet_number"].clone();
            check["allocation_sha256"] = c["code5_state"]["allocation_sha256"].clone();
            let range = (check["status"] == "available" && sourced_log)
                .then(|| range_at_latch(s, c, &log["clock_id"]))
                .flatten();
            if let Some(row) = range {
                ranged_fleets.insert(c["fleet_number"].as_u64().expect("IQ-matched fleet"));
                ranged_ticks.insert(check["receiver_tick"].as_u64().expect("IQ-matched tick"));
                check["corrected_range_at_latch"] = json!({
                    "pseudorange_m":row["pseudorange_m"], "sigma_m":row["sigma_m"],
                    "timing_reference_source":row["timing_reference_source"],
                    "correction_source":row["correction_source"], "uncertainty_source":row["uncertainty_source"]
                });
            } else {
                check["corrected_range_at_latch"] = Value::Null;
                check["range_reason"] = if check["status"] != "available" {
                    json!("no_corroborated_adc_event")
                } else if !sourced_log {
                    json!("missing_receiver_log_digest")
                } else {
                    json!("no_unique_accepted_code5_range_at_this_latch")
                };
            }
            if let Some(pose) = a.get("counter_telemetry") {
                if check["status"] == "available" {
                    check["pss_telemetry"] = pose.clone();
                } else {
                    check["pss_telemetry"] = json!({"status":"unavailable","provenance":"unavailable",
                        "reason":"no_corroborated_adc_event","sample":null,
                        "latch_displacement":null,"latch_displacement_reason":"no_corroborated_adc_event"});
                }
            }
            checks.push(check);
        }
        let span = (fleets.len() >= 2).then(|| ticks.last().unwrap() - ticks.first().unwrap());
        let endpoints = ranged_ticks
            .first()
            .zip(ranged_ticks.last())
            .filter(|_| ranged_fleets.len() >= 2);
        for check in &mut checks {
            if check["corrected_range_at_latch"].is_object() {
                let offset = endpoints
                    .and_then(|(first, _)| check["receiver_tick"].as_u64()?.checked_sub(*first));
                check["corrected_range_at_latch"]["offset_from_first_ranged_peak_ticks"] =
                    json!(offset);
            }
        }
        rows.push(json!({"tick":s["tick"],"channels":checks,"matched_fleets":fleets,"matched_range_fleets":ranged_fleets,"receive_span_ticks":span,
            "ranged_receive_span_ticks":endpoints.map(|(first, last)| last-first),
            "ranged_span_reason":endpoints.is_none().then_some("requires_two_distinct_iq_matched_corrected_range_fleets"),
            "span_reason":span.is_none().then_some("requires_two_distinct_corroborated_fleets")}));
    }
    Some(
        json!({"diagnostic": log["diagnostic"] == true || dataset["diagnostic"] == true,
        "receiver_log_sha256":log_digest,"receiver_id":log["receiver_id"],"clock_id":log["clock_id"],
        "dataset_sha512":dataset["dataset_sha512"],"metadata_sha256":dataset["metadata_sha256"],"snapshots":rows,
        "scope":"PSS-containing ADC sample on the documented receiver counter. No transmit-time or propagation calibration.",
        "field_provenance":{"decoded":["channels.fleet_number","matched_fleets[]","matched_range_fleets[] (decoded fleet identifiers)"],"measured":["tick","channels.receiver_tick","channels.corrected_range_at_latch.sigma_m (reported one-sigma, metres)"],
          "derived":["channels.corrected_range_at_latch.pseudorange_m (producer-corrected metres)","channels.adc_channel_index","channels.storage_index","channels.original_stream_index","channels.record_index","receive_span_ticks","ranged_receive_span_ticks (receiver ticks)","channels.corrected_range_at_latch.offset_from_first_ranged_peak_ticks (receiver ticks)"],
          "fitted_nuisance":[]}}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    // Isolate the matcher's counter arithmetic after decoding. These identities
    // and clock values are test controls, never a capture or flight result.
    #[test]
    fn four_distinct_events_retain_the_exact_span_and_an_observed_zero() {
        let first = u64::MAX - 31;
        let clock = AdcClock {
            source: Some("test counter".into()),
            model: Some("one_receiver_tick_per_complex_sample".into()),
            dataset_sha512: Some("a".repeat(128)),
            metadata_sha256: Some("b".repeat(64)),
            receiver_tick_bounds: Some([first, u64::MAX]),
            original_stream_bounds: Some([0, 31]),
        };
        let dataset =
            json!({"dataset_sha512":clock.dataset_sha512,"metadata_sha256":clock.metadata_sha256});
        for offsets in [[0, 1, 2, 31], [0, 0, 0, 0]] {
            let mut records = Vec::new();
            let mut channels = Vec::new();
            let mut observations = Vec::new();
            let utc = "2025-01-01T00:00:00.000000000Z";
            let log_hash = "c".repeat(64);
            for (fleet, offset) in offsets.into_iter().enumerate() {
                let tick = first + offset;
                let digest = format!("{fleet:064x}");
                let event = PssArrival {
                    receiver_tick: Some(tick),
                    adc_channel_index: Some(0),
                    phase_centre_id: None,
                    phase_centre_source: None,
                    utc: None,
                };
                let address = event.address(Some(&clock), Some(first), Some(u64::MAX), true);
                assert_eq!(address["original_stream_index"], offset);
                channels.push(json!({"channel_id":format!("test {fleet}"),"code5_state":{"allocation_sha256":digest,"gps_ns":"100"},
                    "fleet_number":fleet,"pss_iq_address":address}));
                observations.push(json!({"geometry_source":"decoded_code5","code5_allocation_sha256":digest,
                    "channel_id":format!("test {fleet}"),"fleet_number":fleet,"latch_tick":u64::MAX,
                    "utc":utc,"state_gps_ns":"100","clock_id":"test clock","pseudorange_m":1234.0,"sigma_m":5.0,
                    "correction_source":"test correction","timing_reference_source":"test timing","uncertainty_source":"test noise"}));
                records.push(json!({"channel_index":0,"fleet_number":fleet,"allocation_sha256":digest,
                    "pss_sample":{"original_stream_index":offset.to_string(),"storage_index":offset}}));
            }
            let log = json!({"diagnostic":true,"clock_id":"test clock","adc_clock":clock,"snapshots":[{"tick":u64::MAX,"utc":utc,"channels":channels,"ranging":{"observations":observations}}]});
            let check =
                recording_clock_check(&log, Some(&log_hash), &dataset, records.iter().rev())
                    .unwrap();
            let snapshot = &check["snapshots"][0];
            assert_eq!(snapshot["matched_fleets"], json!([0, 1, 2, 3]));
            assert_eq!(snapshot["receive_span_ticks"], offsets[3]);
            assert_eq!(snapshot["ranged_receive_span_ticks"], offsets[3]);
            for (channel, delta) in snapshot["channels"].as_array().unwrap().iter().zip(offsets) {
                assert_eq!(
                    channel["corrected_range_at_latch"]["offset_from_first_ranged_peak_ticks"],
                    delta
                );
            }
            assert_eq!(snapshot["channels"][0]["receiver_tick"], first);
            assert_eq!(snapshot["channels"][0]["record_index"], 3);
            assert_eq!(snapshot["matched_range_fleets"], json!([0, 1, 2, 3]));
            assert_eq!(
                snapshot["channels"][0]["corrected_range_at_latch"]["sigma_m"],
                5.0
            );
            for (key, bad) in [
                ("latch_tick", json!(u64::MAX - 1)),
                ("utc", json!("different UTC")),
                ("clock_id", json!("other")),
                ("geometry_source", json!("ocm")),
                ("state_gps_ns", json!("101")),
                ("channel_id", json!("other")),
                ("fleet_number", json!(3)),
                ("code5_allocation_sha256", json!("different")),
                ("sigma_m", Value::Null),
                ("correction_source", Value::Null),
            ] {
                let mut input = log.clone();
                input["snapshots"][0]["ranging"]["observations"][0][key] = bad;
                let checked =
                    recording_clock_check(&input, Some(&log_hash), &dataset, records.iter())
                        .unwrap();
                let row = &checked["snapshots"][0];
                assert_eq!(row["matched_fleets"], json!([0, 1, 2, 3]), "{key}");
                assert_eq!(row["matched_range_fleets"], json!([1, 2, 3]), "{key}");
                assert_eq!(row["receive_span_ticks"], offsets[3]);
                assert_eq!(row["ranged_receive_span_ticks"], offsets[3] - offsets[1]);
                assert_eq!(
                    row["channels"][1]["corrected_range_at_latch"]
                        ["offset_from_first_ranged_peak_ticks"],
                    0
                );
                assert!(
                    row["channels"][0]["corrected_range_at_latch"].is_null(),
                    "{key}"
                );
            }
            let mut repeated = log.clone();
            repeated["snapshots"][0]["ranging"]["observations"]
                .as_array_mut()
                .unwrap()
                .push(observations[0].clone());
            let checked =
                recording_clock_check(&repeated, Some(&log_hash), &dataset, records.iter())
                    .unwrap();
            assert_eq!(
                checked["snapshots"][0]["matched_range_fleets"],
                json!([1, 2, 3])
            );
            let unsourced = recording_clock_check(&log, None, &dataset, records.iter()).unwrap();
            assert!(unsourced["snapshots"][0]["ranged_receive_span_ticks"].is_null());
            let mut single = log.clone();
            single["snapshots"][0]["ranging"]["observations"]
                .as_array_mut()
                .unwrap()
                .truncate(1);
            let one =
                recording_clock_check(&single, Some(&log_hash), &dataset, records.iter()).unwrap();
            let one = &one["snapshots"][0];
            assert!(one["ranged_receive_span_ticks"].is_null());
            assert!(one["ranged_span_reason"].is_string());
            assert!(one["channels"][0]["corrected_range_at_latch"]
                ["offset_from_first_ranged_peak_ticks"]
                .is_null());
            assert_eq!(
                unsourced["snapshots"][0]["channels"][0]["range_reason"],
                "missing_receiver_log_digest"
            );
            let diagnostic = json!({"diagnostic":true,"dataset_sha512":clock.dataset_sha512,"metadata_sha256":clock.metadata_sha256});
            let no = recording_clock_check(&log, None, &diagnostic, records.iter()).unwrap();
            assert_eq!(no["snapshots"][0]["matched_fleets"], json!([]));
            assert_eq!(no["snapshots"][0]["matched_range_fleets"], json!([]));
            assert!(no["snapshots"][0]["receive_span_ticks"].is_null());
        }
    }
}
