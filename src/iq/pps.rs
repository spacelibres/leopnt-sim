//! Audit a hardware PPS-to-ADC clock transfer without using satellite times.
//! PPS pairs are supplied by the instrument operator and bound to the capture.

use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;

mod rf;
pub(super) use rf::Time;

const NS_PER_SEC: u64 = 1_000_000_000;
pub(super) type ClockSpan = (u64, Option<u64>);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Evidence {
    schema: String,
    #[serde(default)]
    diagnostic: bool,
    dataset_sha512: String,
    metadata_sha256: String,
    clock_id: String,
    pps_source: String,
    latch_bound_ns: f64,
    holdout_limit_ns: f64,
    rate_limit_ppm: f64,
    spans: Vec<Span>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Span {
    segment_start: String,
    edges: Vec<Edge>,
    #[serde(default)]
    rf_paths: Vec<rf::Input>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Edge {
    tick: String,
    gps_ns: String,
}

impl Edge {
    fn counters(&self) -> Option<(u64, u64)> {
        Some((self.tick.parse().ok()?, self.gps_ns.parse().ok()?))
    }
}

pub(super) fn counter(value: &Value) -> Option<u64> {
    value.as_u64().or_else(|| value.as_str()?.parse().ok())
}

pub(super) fn digest_matches(value: &Value, supplied: &str, len: usize) -> bool {
    supplied.len() == len
        && supplied.bytes().all(|b| b.is_ascii_hexdigit())
        && value
            .as_str()
            .is_some_and(|hash| hash.eq_ignore_ascii_case(supplied))
}

pub(super) fn peak_fraction(window: &Value, packet: &Value, storage: u64) -> Option<f64> {
    let offset = storage.checked_sub(counter(&window["sample_start"])?)?;
    if offset >= counter(&window["sample_count"])? {
        return None;
    }
    packet["pss_sample_offset"]
        .as_f64()
        .filter(|n| *n >= 0.0 && n.floor() == offset as f64)
        .map(f64::fract)
}

pub(crate) struct Transfer {
    first_tick: u64,
    last_tick: u64,
    gps_start: u64,
    elapsed_ns: u64,
    pub(crate) max_holdout_ns: f64,
    pub(crate) holdout_count: usize,
    pub(crate) clock_rate_hz: f64,
}

impl Transfer {
    fn fit(span: Span, nominal_rate: f64, evidence: &Evidence) -> Result<Self, &'static str> {
        let edges: Vec<(u64, u64)> = span
            .edges
            .iter()
            .map(Edge::counters)
            .collect::<Option<_>>()
            .ok_or("invalid_pps_edge")?;
        Self::fit_edges(&edges, nominal_rate, evidence.rate_limit_ppm)
    }

    pub(crate) fn fit_edges(
        edges: &[(u64, u64)],
        nominal_rate: f64,
        rate_limit_ppm: f64,
    ) -> Result<Self, &'static str> {
        if edges.iter().any(|&(_, gps)| gps % NS_PER_SEC != 0) {
            return Err("invalid_pps_edge");
        }
        if edges.len() < 3 {
            return Err("requires_two_anchors_and_one_holdout");
        }
        if edges.windows(2).any(|pair| {
            let [(t0, g0), (t1, g1)] = [pair[0], pair[1]];
            t0 >= t1 || g1.checked_sub(g0) != Some(NS_PER_SEC)
        }) {
            return Err("pps_edges_not_consecutive_and_monotonic");
        }
        let [(first_tick, gps_start), (last_tick, gps_end)] = [edges[0], edges[edges.len() - 1]];
        let elapsed_ns = gps_end - gps_start;
        let clock_rate_hz = (last_tick - first_tick) as f64 * NS_PER_SEC as f64 / elapsed_ns as f64;
        let ppm = (clock_rate_hz / nominal_rate - 1.0).abs() * 1e6;
        if ppm > rate_limit_ppm {
            return Err("pps_rate_outside_bound");
        }
        let mut transfer = Self {
            first_tick,
            last_tick,
            gps_start,
            elapsed_ns,
            max_holdout_ns: 0.0,
            holdout_count: edges.len() - 2,
            clock_rate_hz,
        };
        for &(tick, gps) in &edges[1..edges.len() - 1] {
            let (whole_ns, remainder) = transfer.offset(tick).ok_or("invalid_pps_edge")?;
            let fraction = remainder as f64 / (last_tick - first_tick) as f64;
            // Difference first, preserving the precision of the absolute time tag.
            let difference = i128::from(whole_ns) - i128::from(gps - gps_start);
            transfer.max_holdout_ns = transfer
                .max_holdout_ns
                .max((difference as f64 + fraction).abs());
        }
        Ok(transfer)
    }

    fn offset(&self, tick: u64) -> Option<(u64, u64)> {
        if !(self.first_tick..=self.last_tick).contains(&tick) {
            return None;
        }
        let ticks = u128::from(self.last_tick - self.first_tick);
        let ns_ticks = u128::from(tick - self.first_tick) * u128::from(self.elapsed_ns);
        Some(((ns_ticks / ticks) as u64, (ns_ticks % ticks) as u64))
    }

    pub(crate) fn gps_at(&self, tick: u64) -> Option<u64> {
        let (ns, remainder) = self.offset(tick)?;
        self.gps_start.checked_add(ns)?.checked_add(u64::from(
            remainder >= (self.last_tick - self.first_tick).div_ceil(2),
        ))
    }
}

/// Inspect a timestamp log alongside already decoded and digest-verified SigMF
/// events and, if supplied, independent calibration pulses for an RF path.
pub fn inspect(evidence_bytes: &[u8], dataset: &Value, windows: &[Value]) -> Value {
    let unavailable = |reason: &str| {
        json!({"status":"unavailable", "reason":reason, "spans":[], "packets":[],
            "available_packets":0, "receiver_position":null, "rf_group_delay_ns":null, "rf_reference_packets":0, "rf_paths":[]})
    };
    if dataset["event"] != "dataset_end" || dataset["diagnostic"] == true {
        return unavailable("requires_nondiagnostic_recording");
    }
    let Ok(mut evidence) = serde_json::from_slice::<Evidence>(evidence_bytes) else {
        return unavailable("invalid_pps_schema");
    };
    if evidence.schema != "leopnt.adc-pps/v1"
        || evidence.clock_id.trim().is_empty()
        || evidence.pps_source.trim().is_empty()
        || evidence.spans.is_empty()
        || ![
            evidence.latch_bound_ns,
            evidence.holdout_limit_ns,
            evidence.rate_limit_ppm,
        ]
        .into_iter()
        .all(|x| x.is_finite() && x > 0.0)
    {
        return unavailable("invalid_pps_schema");
    }
    if !digest_matches(&dataset["dataset_sha512"], &evidence.dataset_sha512, 128)
        || !digest_matches(&dataset["metadata_sha256"], &evidence.metadata_sha256, 64)
    {
        return unavailable("pps_recording_digest_mismatch");
    }
    let Some(rate) = dataset["sample_rate_hz"]
        .as_f64()
        .filter(|r| r.is_finite() && *r > 0.0)
    else {
        return unavailable("missing_nominal_sample_rate");
    };

    let mut by_segment = BTreeMap::<u64, Vec<Span>>::new();
    for span in std::mem::take(&mut evidence.spans) {
        let Ok(segment) = span.segment_start.parse::<u64>() else {
            return unavailable("invalid_segment_start");
        };
        by_segment.entry(segment).or_default().push(span);
    }
    let mut transfers = BTreeMap::new();
    let mut paths = BTreeMap::new();
    let mut coverage = BTreeMap::new();
    for (segment, spans) in by_segment {
        let sections = match partition_spans(spans) {
            Ok(sections) => sections,
            Err(reason) => return unavailable(reason),
        };
        let mut brackets = Vec::new();
        for (bracket, mut span) in sections {
            let key = (segment, bracket.map(|[first, _]| first));
            if let Some(bracket) = bracket {
                brackets.push(bracket);
            }
            let inputs = std::mem::take(&mut span.rf_paths);
            let fit = Transfer::fit(span, rate, &evidence);
            for input in inputs {
                let path_key = (key, input.channel_index);
                let model = accepted(&fit, evidence.holdout_limit_ns)
                    .and_then(|transfer| rf::Path::fit(input, transfer));
                paths
                    .entry(path_key)
                    .and_modify(|entry| *entry = Err("duplicate_rf_path"))
                    .or_insert(model);
            }
            transfers.insert(key, fit);
        }
        coverage.insert(segment, brackets);
    }

    let mut segment_reports = BTreeMap::new();
    let mut packets = Vec::new();
    let mut available_packets = 0;
    let mut rf_reference_packets = 0;
    for window in windows {
        let segment = counter(&window["capture_segment_sample_start"]);
        let first_tick = counter(&window["metadata_at_segment_start_global_index"]);
        if let Some(segment) = segment {
            segment_reports.insert(segment, first_tick.is_some());
        }
        for record in window["verified_code5_records"]
            .as_array()
            .into_iter()
            .flatten()
        {
            let sample = counter(&record["pss_sample"]["storage_index"]);
            let tick = counter(&record["pss_sample"]["original_stream_index"]);
            let channel = record["channel_index"].as_u64();
            let address: Result<u64, &str> = (|| {
                let index = sample.ok_or("missing_pss_storage_index")?;
                let window_start =
                    counter(&window["sample_start"]).ok_or("missing_window_bounds")?;
                let count = counter(&window["sample_count"]).ok_or("missing_window_bounds")?;
                index
                    .checked_sub(window_start)
                    .filter(|&n| n < count)
                    .ok_or("pss_outside_window")?;
                let mapped = segment
                    .zip(first_tick)
                    .and_then(|(start, first)| first.checked_add(index.checked_sub(start)?));
                let tick = tick
                    .filter(|t| Some(*t) == mapped)
                    .ok_or("pss_counter_mismatch")?;
                Ok(tick)
            })();
            let receiver_span = (|| {
                let (segment, _) = segment.zip(first_tick).ok_or("missing_iq_global_index")?;
                let sections = coverage.get(&segment).ok_or("pps_segment_not_provided")?;
                if sections.is_empty() {
                    return Ok((segment, None));
                }
                let tick = address?;
                let index = sections.partition_point(|[_, last]| *last < tick);
                let &[first, _] = sections
                    .get(index)
                    .filter(|[first, _]| *first <= tick)
                    .ok_or("pss_outside_pps_bracket")?;
                Ok((segment, Some(first)))
            })();
            let transfer = receiver_span.and_then(|key|
                accepted(&transfers[&key], evidence.holdout_limit_ns)
            );
            let calibrated = transfer.and_then(|fit| {
                fit.gps_at(address?)
                    .map(|ns| ns.to_string())
                    .ok_or("pss_outside_pps_bracket")
            });
            let rf_arrival = (|| {
                let key = (receiver_span?, channel.ok_or("rf_path_missing")?);
                let path = paths
                    .get(&key)
                    .ok_or("rf_path_missing")?
                    .as_ref()
                    .map_err(|&reason| reason)?;
                let fit = transfer?;
                let tick = address?;
                let subsample = sample
                    .and_then(|index| peak_fraction(window, record, index))
                    .ok_or("missing_consistent_pss_fraction")?;
                let center_hz = window["metadata_center_frequency_hz"].as_f64();
                path.arrival(fit, tick, subsample, center_hz)
            })();
            available_packets += usize::from(calibrated.is_ok());
            rf_reference_packets += usize::from(rf_arrival.is_ok());
            packets.push(json!({
                "segment_start": segment.map(|s| s.to_string()),
                "pps_span_start_tick":receiver_span.ok().and_then(|(_, start)| start.map(|tick| tick.to_string())),
                "storage_index": sample.map(|i| i.to_string()),
                "channel_index": record["channel_index"],
                "allocation_sha256": record["allocation_sha256"],
                "adc_gps_ns": calibrated.as_ref().ok(),
                "reason": calibrated.err(),
                "rf_reference_arrival":rf_arrival.as_ref().ok(),
                "rf_reason":rf_arrival.err(),
            }));
        }
    }

    let spans: Vec<_> = transfers
        .into_iter()
        .map(|((segment, start), transfer)| {
            let fit = transfer.as_ref().ok();
            let reason = accepted(&transfer, evidence.holdout_limit_ns).err().or_else(|| {
                match segment_reports.get(&segment) {
                    Some(true) => None,
                    Some(false) => Some("missing_iq_global_index"),
                    None => Some("iq_segment_absent"),
                }
            });
            json!({"segment_start":segment.to_string(), "reason": reason,
            "pps_span_start_tick":start.map(|tick| tick.to_string()),
            "first_tick":fit.map(|f| f.first_tick.to_string()),
            "last_tick":fit.map(|f| f.last_tick.to_string()),
            "clock_rate_hz":fit.map(|f| f.clock_rate_hz),
            "holdout_count":fit.map(|f| f.holdout_count),
            "max_holdout_residual_ns":fit.map(|f| f.max_holdout_ns)})
        })
        .collect();
    let paths: Vec<_> = paths
        .into_iter()
        .map(|(((segment, start), channel), result)| {
            let component = result.as_ref().ok();
            json!({
                "segment_start":segment.to_string(),
                "pps_span_start_tick":start.map(|tick| tick.to_string()),
                "channel_index":channel,
                "fit":component,
                "rf_delay_ns":component.and_then(rf::Path::delay_ns),
                "reason":result.as_ref().err().copied().or_else(|| component.and_then(rf::Path::reason)),
            })
        })
        .collect();
    let status = if available_packets == 0 {
        "unavailable"
    } else {
        "adc_time_available"
    };
    json!({
        "status":status,
        "diagnostic":evidence.diagnostic,
        "reason":(available_packets == 0).then_some("no_verified_pss_with_calibrated_adc_time"),
        "evidence_sha256":crate::bits::sha256_hex(evidence_bytes),
        "metadata_sha256":dataset["metadata_sha256"],
        "dataset_sha512":dataset["dataset_sha512"],
        "clock_id":evidence.clock_id,
        "pps_source":evidence.pps_source,
        "stated_latch_bound_ns":evidence.latch_bound_ns,
        "holdout_limit_ns":evidence.holdout_limit_ns,
        "rate_limit_ppm":evidence.rate_limit_ppm,
        "spans":spans,
        "available_packets":available_packets,
        "packets":packets,
        "rf_paths":paths,
        "rf_reference_packets":rf_reference_packets,
        "antenna_arrival_time":null,
        "rf_group_delay_ns":null,
        "receiver_position":null,
        "provenance": {
            "measured":"operator-supplied independent PPS latches and decoded-IQ PSS sample addresses",
            "derived":"GPS time of the integer ADC sample and corrected arrival at the declared RF plane inside both brackets",
            "fitted_nuisance":"ADC clock slope from the PPS endpoints and RF timing delay from the training pulses",
            "unavailable":"independent verification of the hardware sources, continuous jitter, antenna phase-centre time and transmit timing",
        },
    })
}

fn accepted<'a>(
    fit: &'a Result<Transfer, &'static str>,
    holdout_limit_ns: f64,
) -> Result<&'a Transfer, &'static str> {
    let fit = fit.as_ref().map_err(|&reason| reason)?;
    if fit.max_holdout_ns > holdout_limit_ns {
        return Err("pps_holdout_failed");
    }
    Ok(fit)
}

fn partition_spans(spans: Vec<Span>) -> Result<Vec<(Option<[u64; 2]>, Span)>, &'static str> {
    if spans.len() == 1 {
        return Ok(spans.into_iter().map(|span| (None, span)).collect());
    }
    let mut sections = spans
        .into_iter()
        .map(|span| {
            let bounds = span.edges.first().and_then(Edge::counters)
                .zip(span.edges.last().and_then(Edge::counters))
                .ok_or("invalid_pps_span_bounds")?;
            if bounds.0.0 > bounds.1.0 || bounds.0.1 > bounds.1.1 {
                return Err("invalid_pps_span_bounds");
            }
            Ok((bounds, span))
        })
        .collect::<Result<Vec<_>, _>>()?;
    sections.sort_by_key(|(bounds, _)| bounds.0.0);
    if sections.windows(2).any(|pair| {
        let (_, prior_end) = pair[0].0;
        let (next_start, _) = pair[1].0;
        prior_end.0 >= next_start.0 || prior_end.1 >= next_start.1
    }) {
        return Err("overlapping_or_reversed_pps_spans");
    }
    Ok(sections.into_iter().map(|((first, last), span)| (Some([first.0, last.0]), span)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    const TICK: u64 = 9_007_199_254_741_007;
    const GPS: u64 = 1_419_379_200_000_000_000;
    const RATE: u64 = 250_000_000;

    fn input() -> (Value, Value, Vec<Value>) {
        let data = "a".repeat(128);
        let meta = "b".repeat(64);
        let evidence = json!({
            "schema":"leopnt.adc-pps/v1",
            "dataset_sha512":data, "metadata_sha256":meta,
            "clock_id":"fixture", "pps_source":"synthetic PPS",
            "holdout_limit_ns":10.0, "rate_limit_ppm":1.0, "latch_bound_ns":6.0,
            "spans":[{"segment_start":"0","edges":[
                {"tick":TICK.to_string(), "gps_ns":GPS.to_string()},
                {"tick":(TICK+RATE+1).to_string(), "gps_ns":(GPS+NS_PER_SEC).to_string()},
                {"tick":(TICK+2*RATE).to_string(),"gps_ns":(GPS+2*NS_PER_SEC).to_string()}
            ]}]
        });
        let end = json!({"event":"dataset_end", "dataset_sha512":data, "metadata_sha256":meta, "sample_rate_hz":RATE});
        let index = RATE / 2 + 3;
        let windows = vec![json!({
            "capture_segment_sample_start":0, "metadata_at_segment_start_global_index":TICK.to_string(),
            "sample_start":index-3,"sample_count":1000,
            "verified_code5_records":[{"channel_index":0, "allocation_sha256":"c".repeat(64),
                "pss_sample":{"original_stream_index":(TICK+index).to_string(), "storage_index":index}}]
        })];
        (evidence, end, windows)
    }

    fn run(evidence: &Value, end: &Value, windows: &[Value]) -> Value {
        inspect(&serde_json::to_vec(evidence).unwrap(), end, windows)
    }

    #[test]
    fn tests_independent_holdout_and_preserves_epoch_and_counter_precision() {
        let (evidence, end, windows) = input();
        let result = run(&evidence, &end, &windows);
        assert_eq!(result["status"], "adc_time_available");
        assert_eq!(result["spans"][0]["holdout_count"], 1);
        assert_eq!(result["spans"][0]["max_holdout_residual_ns"], 4.0);
        assert_eq!(
            result["packets"][0]["adc_gps_ns"],
            (GPS + 500_000_012).to_string()
        );
        assert!(result["rf_group_delay_ns"].is_null());
        assert!(result["receiver_position"].is_null());
    }

    #[test]
    fn bad_holdout_missing_counter_and_outside_time_prevent_adc_timestamp() {
        let (mut evidence, end, mut windows) = input();
        evidence["holdout_limit_ns"] = json!(2.0);
        let rejected = run(&evidence, &end, &windows);
        assert_eq!(rejected["status"], "unavailable");
        assert_eq!(rejected["packets"][0]["reason"], "pps_holdout_failed");
        assert!(rejected["packets"][0]["adc_gps_ns"].is_null());

        evidence["holdout_limit_ns"] = json!(10.0);
        windows[0]["metadata_at_segment_start_global_index"] = Value::Null;
        let missing = run(&evidence, &end, &windows);
        assert_eq!(missing["packets"][0]["reason"], "missing_iq_global_index");
        assert!(missing["packets"][0]["adc_gps_ns"].is_null());

        let index = 3 * RATE;
        windows[0]["metadata_at_segment_start_global_index"] = json!(TICK.to_string());
        windows[0]["sample_start"] = json!(index - 1);
        windows[0]["verified_code5_records"][0]["pss_sample"] = json!({
            "storage_index":index, "original_stream_index":(TICK+index).to_string()
        });
        assert_eq!(
            run(&evidence, &end, &windows)["packets"][0]["reason"],
            "pss_outside_pps_bracket"
        );
    }

    fn rf_input() -> (Value, Value, Vec<Value>) {
        let (mut evidence, end, mut windows) = input();
        let observations: Vec<_> = [60_000_000, 90_000_000, 180_000_000, 230_000_000]
            .into_iter()
            .enumerate()
            .map(|(i, sample)| {
                json!({
                    "adc_tick":(TICK + sample).to_string(),
                    "adc_subsample":0.25,
                    "launch_gps_ns":(GPS + 4 * sample + 1 - 120 - u64::from(i == 3) * 2).to_string()
                })
            })
            .collect();
        evidence["diagnostic"] = json!(true);
        evidence["spans"][0]["rf_paths"] = json!([{
            "channel_index":0, "center_frequency_hz":11_700_000_000.0,
            "source":"synthetic loopback", "reference_plane":"test fixture output plane",
            "marker_reference":"matched_pss_timing_marker",
            "fixture_delay_ns":40.0, "fixture_bound_ns":0.5,
            "holdout_limit_ns":4.0, "training_count":2,
            "observations":observations
        }]);
        windows[0]["metadata_center_frequency_hz"] = json!(11_700_000_000.0);
        windows[0]["verified_code5_records"][0]["pss_sample_offset"] = json!(3.625);
        (evidence, end, windows)
    }

    #[test]
    fn rf_reference_arrival_subtracts_path_delay_using_the_pss_fraction() {
        let (evidence, end, mut windows) = rf_input();
        let result = run(&evidence, &end, &windows);
        assert_eq!(result["status"], "adc_time_available");
        assert_eq!(result["rf_reference_packets"], 1);
        assert_eq!(result["rf_paths"][0]["fit"]["max_holdout_residual_ns"], 2.0);
        assert_eq!(result["rf_paths"][0]["rf_delay_ns"], 80.0);
        assert_eq!(
            result["packets"][0]["adc_gps_ns"],
            (GPS + 500_000_012).to_string()
        );
        assert_eq!(
            result["packets"][0]["rf_reference_arrival"]["gps_ns"],
            (GPS + 499_999_934).to_string()
        );
        assert_eq!(
            result["packets"][0]["rf_reference_arrival"]["fraction_ns"],
            0.5
        );
        assert!(result["antenna_arrival_time"].is_null());
        assert!(result["receiver_position"].is_null());

        let record = &mut windows[0]["verified_code5_records"][0];
        record["fleet_number"] = json!(5);
        record["counter"] = json!(1);
        record["decoded_gps_ns"] = json!((GPS + 498_000_000).to_string());
        record["satellite_position_ecef_m"] = json!([6_900_000.0, 350_000.0, 100_000.0]);
        let site = json!({
            "schema":"leopnt.ku-fixed-site/v1","diagnostic":true,
            "dataset_sha512":end["dataset_sha512"],"metadata_sha256":end["metadata_sha256"],
            "survey_source":"synthetic station", "latitude_deg":0.0,"longitude_deg":0.0,
            "ellipsoid_height_m":0.0,"survey_bound_m":0.1,"sample_start":"0",
            "sample_end_exclusive":(2 * RATE).to_string(),
            "antenna_paths":[{"segment_start":"0","channel_index":0,
                "rf_reference_plane":"test fixture output plane","phase_centre_to_rf_delay_ns":17.0,
                "delay_bound_ns":1.0,"source":"synthetic antenna reference"}],
        });
        let fixed = super::super::fixed_site::inspect(&serde_json::to_vec(&site).unwrap(), &end, &windows, &result);
        let audit = &fixed["packets"][0]["absolute"]["receiver_timing_calibration"];
        assert_eq!(audit["adc_pick"]["original_stream_index"], (TICK + RATE / 2 + 3).to_string());
        assert_eq!(audit["adc_pick"]["fractional_sample"], 0.625);
        assert_eq!(audit["pps"]["holdout"]["maximum_absolute_residual_ns"], 4.0);
        assert_eq!(audit["rf"]["holdout"]["maximum_absolute_residual_ns"], 2.0);
        assert_eq!(audit["pps"]["evidence_sha256"], result["evidence_sha256"]);
        assert_eq!(fixed["packets"][0]["absolute"]["declared_phase_centre_delay_bound_ns"], 1.0);
    }

    #[test]
    fn independent_pps_and_rf_spans_leave_the_uncovered_adc_ticks_untimed() {
        let (mut evidence, dataset, windows) = rf_input();
        let first = evidence["spans"][0].clone();
        let mut second = first.clone();
        for edge in second["edges"].as_array_mut().unwrap() {
            for (field, offset) in [("tick", 4 * RATE), ("gps_ns", 4 * NS_PER_SEC)] {
                edge[field] = json!((counter(&edge[field]).unwrap() + offset).to_string());
            }
        }
        for pulse in second["rf_paths"][0]["observations"].as_array_mut().unwrap() {
            pulse["adc_tick"] = json!((counter(&pulse["adc_tick"]).unwrap() + 4 * RATE).to_string());
            pulse["launch_gps_ns"] =
                json!((counter(&pulse["launch_gps_ns"]).unwrap() + 4 * NS_PER_SEC - 20).to_string());
        }
        // Reverse the input order to exercise lookup by absolute counter.
        evidence["spans"] = json!([second, first]);
        let shifted = |shift: u64| {
            let mut window = windows[0].clone();
            window["sample_start"] = json!(counter(&window["sample_start"]).unwrap() + shift);
            let address = &mut window["verified_code5_records"][0]["pss_sample"];
            address["storage_index"] = json!(counter(&address["storage_index"]).unwrap() + shift);
            address["original_stream_index"] =
                json!((counter(&address["original_stream_index"]).unwrap() + shift).to_string());
            window
        };
        let windows = [shifted(0), shifted(3 * RATE), shifted(4 * RATE)];
        let report = run(&evidence, &dataset, &windows);
        assert_eq!(report["available_packets"], 2);
        assert_eq!(report["rf_reference_packets"], 2);
        assert_eq!(report["packets"][0]["pps_span_start_tick"], TICK.to_string());
        assert_eq!(report["packets"][1]["reason"], "pss_outside_pps_bracket");
        assert!(report["packets"][1]["rf_reference_arrival"].is_null());
        assert_eq!(report["packets"][2]["pps_span_start_tick"], (TICK + 4 * RATE).to_string());
        assert_eq!(report["rf_paths"][0]["rf_delay_ns"], 80.0);
        assert_eq!(report["rf_paths"][1]["rf_delay_ns"], 100.0);

        let arrivals = super::super::phase_centre::Arrivals::from_pps(&dataset, &report);
        let sample = RATE / 2 + 3;
        let allocation = "c".repeat(64);
        let first_key = (0, 0, sample, allocation.as_str());
        let second_key = (0, 0, sample + 4 * RATE, allocation.as_str());
        let start = Time::from_json(&report["packets"][0]["rf_reference_arrival"]).unwrap();
        assert!(arrivals.support_after_arrival_ms(first_key, TICK + sample, sample + 100, &start).is_some());
        assert!(arrivals.support_after_arrival_ms(first_key, TICK + sample, 4 * RATE, &start).is_none());
        assert!(arrivals.calibrated_rate_between(first_key, second_key).is_none());

        evidence["spans"][0]["edges"][0]["tick"] = json!((TICK + 2 * RATE).to_string());
        assert_eq!(
            run(&evidence, &dataset, &windows)["reason"],
            "overlapping_or_reversed_pps_spans"
        );
    }

    #[test]
    fn rf_rejects_holdout_drift_retunes_and_inconsistent_subsample_addresses() {
        let (mut evidence, end, mut windows) = rf_input();
        evidence["spans"][0]["rf_paths"][0]["holdout_limit_ns"] = json!(1.0);
        let rejected = run(&evidence, &end, &windows);
        assert_eq!(rejected["packets"][0]["rf_reason"], "rf_holdout_failed");
        assert!(rejected["rf_paths"][0]["rf_delay_ns"].is_null());
        assert_eq!(rejected["available_packets"], 1);
        assert_eq!(rejected["rf_reference_packets"], 0);

        evidence["spans"][0]["rf_paths"][0]["holdout_limit_ns"] = json!(3.0);
        windows[0]["metadata_center_frequency_hz"] = json!(11_750_000_000.0);
        assert_eq!(
            run(&evidence, &end, &windows)["packets"][0]["rf_reason"],
            "rf_center_frequency_mismatch"
        );
        windows[0]["metadata_center_frequency_hz"] = json!(11_700_000_000.0);
        windows[0]["verified_code5_records"][0]["pss_sample_offset"] = json!(4.625);
        assert_eq!(
            run(&evidence, &end, &windows)["packets"][0]["rf_reason"],
            "missing_consistent_pss_fraction"
        );
    }

    #[test]
    fn refuses_to_extrapolate_rf_correction_beyond_calibration_injections() {
        let (evidence, end, mut windows) = rf_input();
        let ix = 240_000_003;
        windows[0]["sample_start"] = json!(ix - 3);
        windows[0]["verified_code5_records"][0]["pss_sample"] = json!({
            "storage_index":ix,
            "original_stream_index":(TICK + ix).to_string()
        });
        let report = run(&evidence, &end, &windows);
        assert_eq!(report["available_packets"], 1);
        assert_eq!(report["rf_reference_packets"], 0);
        assert_eq!(
            report["packets"][0]["rf_reason"],
            "pss_outside_rf_calibration_bracket"
        );
    }

    #[test]
    fn rejects_swapped_recording_and_simulation() {
        let (evidence, mut end, windows) = input();
        end["metadata_sha256"] = json!("d".repeat(64));
        assert_eq!(
            run(&evidence, &end, &windows)["reason"],
            "pps_recording_digest_mismatch"
        );
        end["diagnostic"] = json!(true);
        assert_eq!(
            run(&evidence, &end, &windows)["reason"],
            "requires_nondiagnostic_recording"
        );
    }
}
