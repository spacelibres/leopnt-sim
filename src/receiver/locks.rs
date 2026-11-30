//! Distinct verified Starlink identities at a single receiver hardware latch.
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::code5::{Code5Record, VerifiedAllocation};
use crate::simulation::flight::{time_key, Flight};
use crate::simulation::DOWNLINK_BAND_HZ;
use crate::{Error, Result};

mod adc;
mod pose_at_pss;
pub use adc::recording_clock_check;
use adc::{AdcClock, PssArrival};
mod antenna;
use antenna::{antenna_port_evidence, AntennaInput, InputSlot};
mod height;
use height::{HeightConstraint, HeightReference};
mod ranges;
use ranges::ReportedRange;

fn invalid(reason: impl Into<String>) -> Error {
    Error::InvalidArgument {
        message: reason.into(),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReceiverLog {
    schema: String,
    #[serde(default)]
    diagnostic: bool,
    source: Option<String>,
    receiver_id: Option<String>,
    clock_id: Option<String>,
    /// Source establishing that this session's decoded Code 5 coordinates
    /// already use the telemetry's ITRF2000 realization at the stated epochs.
    code5_itrf2000_source: Option<String>,
    antenna_phase_centre_id: Option<String>,
    height_references: Option<Vec<HeightReference>>,
    adc_clock: Option<AdcClock>,
    snapshot_mode: Option<String>,
    channel_inventory_complete: Option<bool>,
    channel_ids: Option<Vec<String>>,
    snapshots: Option<Vec<Snapshot>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    tick: Option<u64>,
    utc: Option<String>,
    channels: Option<Vec<Channel>>,
    height_constraint: Option<HeightConstraint>,
    range_fit_limit: Option<RangeFitLimit>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RangeFitLimit {
    tick: Option<u64>,
    degrees_of_freedom: Option<usize>,
    max_weighted_sum_squares: Option<f64>,
    source: Option<String>,
    provenance: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Channel {
    channel_id: String,
    antenna_input: Option<AntennaInput>,
    tracking: Option<bool>,
    lock_start_tick: Option<u64>,
    allocation: Option<Allocation>,
    rf_bounds_hz: Option<[f64; 2]>,
    rf_measurement_source: Option<String>,
    corrected_range: Option<ReportedRange>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Allocation {
    pss_arrival: Option<PssArrival>,
    first_tick: Option<u64>,
    last_tick: Option<u64>,
    h1_hex: Option<String>,
    codewords_hex: Option<Vec<String>>,
}

struct PreviousLock {
    tick: u64,
    // None denotes an explicitly unlocked channel.
    start: Option<u64>,
    fleet: Option<u16>,
}

impl Channel {
    fn check_history(
        &self,
        tick: Option<u64>,
        fleet: Option<u16>,
        history: &mut BTreeMap<String, PreviousLock>,
    ) -> Result<()> {
        let (Some(tick), Some(locked)) = (tick, self.tracking) else {
            return Ok(());
        };
        let start = if locked {
            let Some(start) = self.lock_start_tick.filter(|start| *start <= tick) else {
                return Ok(());
            };
            Some(start)
        } else {
            None
        };
        let mut session_fleet = fleet;
        if let Some(prior) = history.get(&self.channel_id) {
            if start.is_some_and(|s| s <= prior.tick) {
                if start != prior.start || fleet.zip(prior.fleet).is_some_and(|(a, b)| a != b) {
                    return Err(invalid(format!(
                        "{}: uninterrupted lock contradicts an earlier hardware snapshot",
                        self.channel_id
                    )));
                }
                // Used only to detect contradictions. Never fills missing identities.
                session_fleet = fleet.or(prior.fleet);
            }
        }
        history.insert(
            self.channel_id.clone(),
            PreviousLock {
                tick,
                start,
                fleet: session_fleet,
            },
        );
        Ok(())
    }

    fn calibrated_bounds(&self) -> Option<[f64; 2]> {
        if self.tracking != Some(true) {
            return None;
        }
        let [low, high] = self.rf_bounds_hz?;
        if !present(&self.rf_measurement_source)
            || !low.is_finite()
            || !high.is_finite()
            || low <= 0.0
            || low > high
        {
            return None;
        }
        Some([low, high])
    }

    fn in_band(&self) -> Option<bool> {
        let [low, high] = self.calibrated_bounds()?;
        let [start, end] = DOWNLINK_BAND_HZ.map(|f| f as f64);
        if low >= start && high <= end {
            Some(true)
        } else if high < start || low > end {
            Some(false)
        } else {
            None
        }
    }

    fn validated_record(&self, tick: Option<u64>) -> Result<Option<(Code5Record, String)>> {
        match self.tracking {
            None => return Err(invalid("channel lock state is unknown")),
            Some(false) if self.allocation.is_some() || self.lock_start_tick.is_some() => {
                return Err(invalid("unlocked channel carries active-lock evidence"))
            }
            Some(false) => return Ok(None),
            Some(true) => {}
        }
        let a = self
            .allocation
            .as_ref()
            .ok_or_else(|| invalid("missing active-lock allocation"))?;
        let (Some(start), Some(first), Some(last), Some(latch)) =
            (self.lock_start_tick, a.first_tick, a.last_tick, tick)
        else {
            return Err(invalid("missing lock, allocation or snapshot ticks"));
        };
        if !(start <= first && first <= last && last <= latch) {
            return Err(invalid(
                "allocation outside the current uninterrupted lock at the latch",
            ));
        }
        let h1 = a
            .h1_hex
            .as_deref()
            .ok_or_else(|| invalid("missing first PDU header"))?;
        let words = a
            .codewords_hex
            .as_ref()
            .ok_or_else(|| invalid("missing post-FEC codewords"))?;
        let allocation = VerifiedAllocation::parse(h1, words)?;
        Ok(Some((allocation.record, allocation.digest)))
    }
}

#[derive(Serialize)]
pub struct LockReport {
    schema: &'static str,
    diagnostic: bool,
    status: &'static str,
    missing_inputs: Vec<String>,
    source: Option<String>,
    receiver_id: Option<String>,
    clock_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    code5_itrf2000_source: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    antenna_phase_centre_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    adc_clock: Option<AdcClock>,
    snapshot_mode: Option<String>,
    channel_inventory_complete: Option<bool>,
    channel_ids: Option<Vec<String>>,
    snapshots: Vec<Assessed>,
    field_provenance: Value,
    reason: &'static str,
}

#[derive(Serialize)]
struct Assessed {
    tick: Option<u64>,
    utc: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rejected_utc: Option<String>,
    utc_unavailable_reason: Option<&'static str>,
    channels: Vec<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ranging: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    height_constraint: Option<HeightConstraint>,
    #[serde(skip_serializing_if = "Option::is_none")]
    height_reference_check: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    range_fit_limit: Option<RangeFitLimit>,
    actual_simultaneously_received_count: Option<usize>,
    actual_in_band_simultaneously_received_count: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    diagnostic_lock_count: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    diagnostic_in_band_count: Option<usize>,
    lock_evidence: LockEvidence,
    in_band_reason: &'static str,
    status: &'static str,
    provenance: &'static str,
    missing_inputs: Vec<String>,
}

#[derive(Serialize)]
struct FleetBounds {
    verified_fleet_numbers: Option<Vec<u16>>,
    minimum_count: Option<usize>,
    maximum_count: Option<usize>,
    at_least_four: Option<bool>,
    provenance: &'static str,
}

impl FleetBounds {
    fn from_latch(verified: &BTreeSet<u16>, maximum: Option<usize>, usable: bool) -> Self {
        let maximum_count = maximum.filter(|_| usable);
        // An empty verified subset in a partial log does not measure zero locks.
        let minimum_count = (usable && (!verified.is_empty() || maximum_count == Some(0)))
            .then_some(verified.len());
        let at_least_four = if minimum_count.is_some_and(|n| n >= 4) {
            Some(true)
        } else if maximum_count.is_some_and(|n| n < 4) {
            Some(false)
        } else {
            None
        };
        Self {
            verified_fleet_numbers: usable.then(|| verified.iter().copied().collect()),
            minimum_count,
            maximum_count,
            at_least_four,
            provenance: if minimum_count.is_some() || maximum_count.is_some() {
                "derived"
            } else {
                "unavailable"
            },
        }
    }
}

#[derive(Serialize)]
struct LockEvidence {
    diagnostic: bool,
    all: FleetBounds,
    in_band: FleetBounds,
    four_fleet_overlap: Value,
    antenna_ports_at_latch: Value,
    reason: &'static str,
}

// Every eligible uninterrupted lock ends at this latch. After deduplicating
// identities, the fourth earliest start is the first tick covered by four.
fn four_fleet_overlap(starts: &BTreeMap<u16, u64>, latch: Option<u64>, usable: bool) -> Value {
    if let Some(end) = latch.filter(|_| usable && starts.len() >= 4) {
        let mut onsets: Vec<_> = starts.values().copied().collect();
        onsets.sort_unstable();
        let start = onsets[3];
        let fleets: Vec<_> = starts
            .iter()
            .filter_map(|(fleet, onset)| (*onset <= start).then_some(fleet))
            .collect();
        return json!({"status":"available","provenance":"derived",
            "start_tick":start,"end_tick":end,"elapsed_ticks":end-start,"fleet_numbers":fleets,
            "reason":"These verified identities were continuously tracked throughout this inclusive interval according to the current channel locks."});
    }
    json!({"status":"unavailable","provenance":"unavailable","start_tick":null,
        "end_tick":null,"elapsed_ticks":null,"fleet_numbers":null,
        "reason":if usable {"requires_four_distinct_verified_current_locks"} else {"requires_consistent_documented_hardware_latch"}})
}

fn present(value: &Option<String>) -> bool {
    value.as_ref().is_some_and(|s| !s.trim().is_empty())
}

// Rows are sorted by hardware tick. Mark both ends of every reversal, since
// the records alone cannot identify which UTC association was wrong.
fn latch_times(
    rows: &[Snapshot],
    continuous: bool,
) -> Vec<std::result::Result<String, &'static str>> {
    let mut times: Vec<_> = rows
        .iter()
        .map(|row| {
            let raw = row
                .utc
                .as_deref()
                .ok_or("No UTC was recorded for this hardware latch.")?;
            time_key(raw).map_err(|_| "invalid_latch_utc")
        })
        .collect();
    if !continuous {
        return times;
    }
    let valid = rows
        .iter()
        .zip(&times)
        .enumerate()
        .filter_map(|(i, (row, t))| {
            row.tick?;
            Some((i, t.as_ref().ok()?.as_str()))
        });
    let mut conflicts = vec![false; rows.len()];
    let mut latest = None;
    for (i, utc) in valid.clone() {
        if latest.is_some_and(|s| utc < s) {
            conflicts[i] = true;
        }
        latest = latest.max(Some(utc));
    }
    let mut earliest = None;
    for (i, utc) in valid.rev() {
        if earliest.is_some_and(|s| utc > s) {
            conflicts[i] = true;
        }
        earliest = Some(earliest.map_or(utc, |s: &str| s.min(utc)));
    }
    for (entry, conflict) in times.iter_mut().zip(conflicts) {
        if conflict {
            *entry = Err("utc_reverses_hardware_tick_order");
        }
    }
    times
}

impl ReceiverLog {
    pub fn evaluate(self) -> Result<LockReport> {
        if self.schema != "leopnt-receiver-locks/v1" {
            return Err(invalid("unsupported receiver lock log schema"));
        }
        let mut required = Vec::new();
        for (field, value) in [
            ("source", &self.source),
            ("receiver_id", &self.receiver_id),
            ("clock_id", &self.clock_id),
        ] {
            if !present(value) {
                required.push(field.to_owned());
            }
        }
        if self.snapshot_mode.as_deref() != Some("single_hardware_latch") {
            required.push("single_hardware_latch".into());
        }
        let clock_declared = required.is_empty();
        let mut roster = BTreeSet::new();
        for id in self.channel_ids.iter().flatten() {
            if id.trim().is_empty() || !roster.insert(id.as_str()) {
                return Err(invalid("blank or duplicate channel in receiver inventory"));
            }
        }
        if roster.is_empty() || self.channel_inventory_complete != Some(true) {
            required.push("complete receiver channel inventory".into());
        }
        let mut ticks = BTreeSet::new();
        let mut history = BTreeMap::new();
        let mut rows = self.snapshots.unwrap_or_default();
        let mut snapshots = Vec::with_capacity(rows.len());
        rows.sort_by_key(|r| r.tick);
        let times = latch_times(&rows, clock_declared);
        for (row, time) in rows.into_iter().zip(times) {
            let mut missing = required.clone();
            match row.tick {
                Some(t) if !ticks.insert(t) => {
                    return Err(invalid("duplicate hardware snapshot tick"))
                }
                None => missing.push("hardware snapshot tick".into()),
                _ => {}
            }
            let utc_unavailable_reason = time.as_ref().err().copied();
            let utc = time.ok();
            let mut seen = BTreeSet::new();
            let mut fleets = BTreeSet::new();
            let mut lock_starts = BTreeMap::<u16, u64>::new();
            let mut in_band = BTreeSet::new();
            let mut unknown_band = BTreeSet::new();
            let channel_states = row.channels.unwrap_or_default();
            let mut unresolved_slots = 0;
            let mut unresolved_band_slots = 0;
            let mut channels = Vec::with_capacity(channel_states.len());
            let mut inputs = Vec::with_capacity(channel_states.len());
            for ch in &channel_states {
                if ch.channel_id.trim().is_empty() || !seen.insert(ch.channel_id.as_str()) {
                    return Err(invalid("blank or duplicate channel within snapshot"));
                }
                let (verified, reason) = match ch.validated_record(row.tick) {
                    Ok(record) => (record, None),
                    Err(e) => {
                        unresolved_slots += 1;
                        if ch.in_band() != Some(false) {
                            unresolved_band_slots += 1;
                        }
                        missing.push(format!("{}: {e}", ch.channel_id));
                        (None, Some(e.to_string()))
                    }
                };
                let fleet = verified.as_ref().map(|(record, _)| record.fleet_number);
                let input = ch.antenna_input.as_ref().filter(|p| p.documented());
                inputs.push(InputSlot {
                    port: input.and_then(|p| p.port_id.as_deref()),
                    fleet,
                    could_be_locked: reason.is_some() || ch.tracking == Some(true),
                    in_band: ch.in_band(),
                });
                if self.snapshot_mode.as_deref() == Some("single_hardware_latch") {
                    ch.check_history(row.tick, fleet, &mut history)?;
                }
                fleets.extend(fleet);
                if let (Some(id), Some(start)) = (fleet, ch.lock_start_tick) {
                    lock_starts
                        .entry(id)
                        .and_modify(|t| *t = (*t).min(start))
                        .or_insert(start);
                }
                let band_match = fleet.and_then(|_| ch.in_band());
                if let Some(id) = fleet {
                    match band_match {
                        Some(true) => {
                            in_band.insert(id);
                        }
                        None => {
                            unknown_band.insert(id);
                        }
                        Some(false) => {}
                    }
                }
                let mut entry = json!({"channel_id":ch.channel_id, "tracking":ch.tracking,
                    "in_configured_band":band_match, "rf_bounds_hz":ch.calibrated_bounds(), "rf_measurement_source":ch.rf_measurement_source,
                    "fleet_number":fleet, "verified_lock_start_tick":fleet.and(ch.lock_start_tick),
                    "identity_reason":reason.or_else(|| (ch.tracking == Some(false)).then(|| "unlocked".to_string()))});
                if let Some(input) = input {
                    entry["antenna_input"] = json!(input);
                } else if ch.antenna_input.is_some() {
                    entry["antenna_input"] = json!({"port_id":null,"status":"unavailable",
                        "reason":"missing_antenna_port_id_or_routing_source"});
                }
                if let Some((r, digest)) = verified {
                    entry["code5_state"] = json!({
                        "allocation_sha256": digest,
                        "gps_ns": r.gps.total_nanoseconds().map(|n| n.to_string()),
                        "satellite_ecef_m": Some(r.orbital_state.position).filter(|v| v.iter().all(|n| n.is_finite())),
                        "ground_vector_ecef_m": r.ground_vector,
                        "h3_reference": crate::h3grid::search_reference(r.ground_vector)
                    });
                }
                if let Some((a, arrival)) = ch
                    .allocation
                    .as_ref()
                    .and_then(|a| Some((a, a.pss_arrival.as_ref()?)))
                {
                    entry["pss_iq_address"] = arrival.address(
                        self.adc_clock.as_ref(),
                        ch.lock_start_tick,
                        a.first_tick,
                        clock_declared
                            && fleet.is_some()
                            && (self.channel_inventory_complete != Some(true)
                                || roster.contains(ch.channel_id.as_str())),
                    );
                }
                if let Some(range) = &ch.corrected_range {
                    entry["reported_corrected_range"] = json!(range);
                }
                channels.push(entry);
            }
            if seen != roster {
                missing.push("snapshot channel set differs from receiver inventory".into());
            }
            let count = missing.is_empty().then_some(fleets.len());
            let band_count =
                (count.is_some() && unknown_band.is_subset(&in_band)).then_some(in_band.len());
            let inventory_complete =
                self.channel_inventory_complete == Some(true) && !roster.is_empty();
            let conflicting_inventory =
                self.channel_inventory_complete == Some(true) && !seen.is_subset(&roster);
            let usable = clock_declared
                && row.tick.is_some()
                && !conflicting_inventory
                && unresolved_slots < seen.len();
            // One uninterrupted tracking identity per slot in the v1 log.
            // Unreported or unresolved slots can each add at most one new identity.
            let unreported = inventory_complete.then(|| roster.difference(&seen).count());
            let band_bounds = FleetBounds::from_latch(
                &in_band,
                unreported
                    .map(|n| in_band.union(&unknown_band).count() + unresolved_band_slots + n),
                usable,
            );
            let lock_evidence = LockEvidence {
                diagnostic: self.diagnostic,
                four_fleet_overlap: four_fleet_overlap(&lock_starts, row.tick, usable),
                antenna_ports_at_latch: antenna_port_evidence(
                    &inputs,
                    unreported,
                    usable,
                    &band_bounds,
                ),
                all: FleetBounds::from_latch(
                    &fleets,
                    unreported.map(|n| fleets.len() + unresolved_slots + n),
                    usable,
                ),
                in_band: band_bounds,
                reason: if !clock_declared || row.tick.is_none() {
                    "Missing documented receiver, common hardware clock, latch mode or tick."
                } else if conflicting_inventory {
                    "A reported channel is outside the declared complete receiver inventory."
                } else if !usable {
                    "No channel supplied a validated identity or a consistent unlocked state at this latch."
                } else if !inventory_complete {
                    "Verified distinct identities give positive lower bounds. The total number of tracking slots is unknown."
                } else {
                    "Verified identities give lower bounds. Upper bounds include unresolved or unreported slots and distinct identities with uncertain RF."
                },
            };
            snapshots.push(Assessed {
                tick: row.tick,
                rejected_utc: row.utc.filter(|_| utc.is_none()),
                utc_unavailable_reason,
                utc,
                channels,
                ranging: None,
                height_reference_check: row.height_constraint.as_ref().and_then(|height| height.reference_check(
                    self.height_references.as_deref().unwrap_or_default(), &self.antenna_phase_centre_id, row.tick, clock_declared)),
                height_constraint: row.height_constraint,
                range_fit_limit: row.range_fit_limit,
                actual_simultaneously_received_count: count.filter(|_| !self.diagnostic),
                actual_in_band_simultaneously_received_count: band_count.filter(|_| !self.diagnostic),
                diagnostic_lock_count: count.filter(|_| self.diagnostic),
                diagnostic_in_band_count: band_count.filter(|_| self.diagnostic),
                lock_evidence,
                in_band_reason: if count.is_none() { "Incomplete evidence for an exact count. See lock_evidence for the supported bounds." }
                    else if band_count.is_none() { "An identified fleet lacks an unambiguous calibrated RF band assignment." }
                    else { "Distinct fleets with calibrated RF bounds inside the configured band at this latch." },
                status: if count.is_some() {
                    "available"
                } else {
                    "unavailable"
                },
                provenance: if count.is_some() {
                    "derived"
                } else {
                    "unavailable"
                },
                missing_inputs: missing,
            });
        }
        let any_available = snapshots.iter().any(|s| s.status == "available");
        if snapshots.is_empty() {
            required.push("hardware snapshots".into());
        } else if !any_available {
            required.push(
                "complete, verified channel states at a latch; see snapshot missing_inputs".into(),
            );
        }
        Ok(LockReport {
            schema: "leopnt-receiver-lock-report/v1",
            diagnostic: self.diagnostic,
            status: if any_available { "available" } else { "unavailable" },
            missing_inputs: required,
            source: self.source,
            receiver_id: self.receiver_id,
            clock_id: self.clock_id,
            code5_itrf2000_source: self.code5_itrf2000_source.filter(|s| !s.trim().is_empty()),
            antenna_phase_centre_id: self.antenna_phase_centre_id.filter(|s| !s.trim().is_empty()),
            adc_clock: self.adc_clock,
            snapshot_mode: self.snapshot_mode,
            channel_inventory_complete: self.channel_inventory_complete,
            channel_ids: self.channel_ids,
            snapshots,
            field_provenance:json!({"decoded":["channels.fleet_number","channels.code5_state.satellite_ecef_m","channels.code5_state.ground_vector_ecef_m"], "measured":["tick","utc","channels.tracking","channels.rf_bounds_hz"],
                "derived":["channels.code5_state.gps_ns","channels.code5_state.h3_reference.matching_cells","actual_simultaneously_received_count","actual_in_band_simultaneously_received_count","channels.in_configured_band","diagnostic_lock_count","diagnostic_in_band_count"], "fitted_nuisance":[],
                "lock_evidence":{"decoded":["all.verified_fleet_numbers[]","in_band.verified_fleet_numbers[]","four_fleet_overlap.fleet_numbers[]"],"measured":["channels.verified_lock_start_tick (receiver tick)"],"derived":["all.minimum_count","all.maximum_count","in_band.minimum_count","in_band.maximum_count","all.at_least_four","in_band.at_least_four","four_fleet_overlap.start_tick (receiver tick)","four_fleet_overlap.end_tick (receiver tick)","four_fleet_overlap.elapsed_ticks (tick difference)"],"count_unit":"distinct fleet identities at one latch","fitted_nuisance":[]},
                "unavailable":["unobserved epochs","unidentified active locks","navigation accuracy","UTC at latches carrying rejected_utc (the original log label is retained verbatim)"],
                "adc_clock":{"measured":["receiver_tick_bounds (receiver ticks)","original_stream_bounds (original complex samples)","pss_iq_address.receiver_tick","pss_iq_address.adc_channel_index (zero-based input channel)"],"derived":["pss_iq_address.original_stream_index (complex samples)"],"fitted_nuisance":[]},
                "antenna_ports_at_latch":{"decoded":["ports.*.verified_fleet_numbers[] (Code 5 fleet identity)"],"measured":["channels.antenna_input (documented exclusive physical input at the latch)"],"derived":["ports.*.minimum_count","ports.*.maximum_count","ports.*.at_least_four","at_least_four_on_one_port"],"count_unit":"distinct in-band fleet identities at one port and one latch","fitted_nuisance":[]},
                "range_fit_limit":{"measured":["tick (hardware clock ticks)"],"derived":["degrees_of_freedom (independent range count minus solved rank)"],"max_weighted_sum_squares":"dimensionless; declared provenance and source required for this latch and degrees of freedom"},
                "relative_height_fields":{"measured":["height_constraint.relative_height.bounds_m","height_reference_check.reference.bounds_m"],"derived":["height_reference_check.absolute_bounds_m"],"unit":"metres in the declared height datum","fitted_nuisance":[]},
                "range_fields":{"decoded":["ranging.observations[].satellite_ecef_m (decoded_code5)","ranging.observations[].h3_search_center_ecef_m"],"measured":["reported_corrected_range.tick","reported_corrected_range.sigma_m","ranging.observations[].sigma_m","ranging.observations[].latch_tick","height_constraint.tick","height_constraint.bounds_m"], "derived":["reported_corrected_range.value_m","ranging.observations[].pseudorange_m","ranging.observations[].state_gps_ns","ranging.observations[].satellite_ecef_m (OCM)"],"fitted_nuisance":[]}}),
            reason:"Exact counts require a complete tracking-channel inventory at the recorded hardware latch. Each snapshot provides the bounds supported by its identified channels. Receiver time, latch method and uninterrupted lock association come from the source log."})
    }
}

impl LockReport {
    /// Join on explicit hardware identity and tick, preserving unpaired snapshots in the report.
    pub fn attach(&self, flight: &Flight, report: &mut Value) -> Result<()> {
        let by_tick: BTreeMap<_, _> = self
            .snapshots
            .iter()
            .filter_map(|s| s.tick.map(|t| (t, s)))
            .collect();
        let same_clock = present(&self.receiver_id)
            && present(&self.clock_id)
            && self.receiver_id == flight.receiver_id
            && self.clock_id == flight.clock_id;
        let epochs = report["epochs"]
            .as_array_mut()
            .ok_or_else(|| invalid("missing flight epochs"))?;
        for e in epochs.iter_mut() {
            let utc = time_key(
                e["utc"]
                    .as_str()
                    .ok_or_else(|| invalid("missing flight UTC"))?,
            )?;
            let tick = e["receiver_tick"].as_u64();
            let paired = tick.and_then(|t| by_tick.get(&t).copied());
            let (count, join, reason) = match paired {
                _ if !same_clock => (
                    None,
                    "clock_mismatch",
                    "receiver and uninterrupted hardware clock must match",
                ),
                None => (
                    None,
                    "no_snapshot",
                    "no receiver snapshot at the exact flight hardware tick",
                ),
                Some(s) if s.rejected_utc.is_some() => (
                    None,
                    "rejected_latch_utc",
                    "receiver latch UTC is invalid or contradicts its counter sequence",
                ),
                Some(s) if s.utc.as_ref().is_some_and(|u| u != &utc) => (
                    None,
                    "utc_conflict",
                    "receiver and flight UTC disagree at the same hardware tick",
                ),
                Some(s) if s.actual_simultaneously_received_count.is_none() => (
                    None,
                    "matched",
                    "incomplete receiver evidence; see snapshot missing_inputs",
                ),
                Some(s) => (
                    s.actual_simultaneously_received_count,
                    "matched",
                    "same receiver, clock and hardware tick; complete snapshot",
                ),
            };
            e["receiver_clock_join_status"] = join.into();
            e["lock_evidence"] = if join == "matched" {
                json!(paired.map(|s| &s.lock_evidence))
            } else {
                Value::Null
            };
            e["actual_simultaneously_received_count"] = json!(count);
            e["actual_in_band_simultaneously_received_count"] =
                json!(count.and_then(|_| paired?.actual_in_band_simultaneously_received_count));
            e["reception_provenance"] = if count.is_some() {
                "derived"
            } else {
                "unavailable"
            }
            .into();
            e["reception_reason"] = reason.into();
        }
        let (count, band_count, reason) = match epochs.as_slice() {
            [e] => (e["actual_simultaneously_received_count"].clone(), e["actual_in_band_simultaneously_received_count"].clone(), e["reception_reason"].clone()),
            _ => (Value::Null, Value::Null, "Reception counts refer to individual hardware latches. See epochs and receiver_log.snapshots.".into())
        };
        report["field_provenance"]["actual_simultaneously_received_count"] = if count.is_null() {
            "unavailable"
        } else {
            "derived"
        }
        .into();
        report["field_provenance"]["actual_in_band_simultaneously_received_count"] =
            if band_count.is_null() {
                "unavailable"
            } else {
                "derived"
            }
            .into();
        report["actual_in_band_simultaneously_received_count"] = band_count;
        report["actual_simultaneously_received_count"] = count;
        report["reception_reason"] = reason;
        report["receiver_log"] = json!(self);
        Ok(())
    }
}
