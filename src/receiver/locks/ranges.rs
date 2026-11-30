//! Verify the scope of upstream corrected observations before they reach PVT.
use super::{present, LockReport};
use crate::scenario::{printed_positions, OcmInput};
use crate::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ReportedRange {
    tick: Option<u64>,
    value_m: Option<f64>,
    sigma_m: Option<f64>,
    model: Option<String>,
    object_name: Option<String>,
    fleet_number: Option<u16>,
    association_source: Option<String>,
    correction_source: Option<String>,
    /// Point to which the producer reduced this range using correction_source.
    #[serde(skip_serializing_if = "Option::is_none")]
    phase_centre_id: Option<String>,
    uncertainty_source: Option<String>,
    uncertainty_model: Option<String>,
    ocm_sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    code5_allocation_sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    code5_state_gps_ns: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    timing_reference_source: Option<String>,
}

impl LockReport {
    pub fn has_bound_ranges(&self) -> bool {
        self.snapshots.iter().any(|s| {
            s.ranging.as_ref().is_some_and(|r| {
                r["observations"]
                    .as_array()
                    .is_some_and(|rows| !rows.is_empty())
            })
        })
    }

    /// Each observation must reference the exact file used by its correction
    /// producer. Prefer losing a repeated identity to assuming independence.
    pub fn bind_ranges(&mut self, orbits: &[OcmInput], files: &[Value]) -> Result<()> {
        let epochs: BTreeSet<_> = self
            .snapshots
            .iter()
            .filter(|s| {
                s.channels
                    .iter()
                    .any(|c| c.get("reported_corrected_range").is_some())
            })
            .filter_map(|s| s.utc.clone())
            .collect();
        let mut states = BTreeMap::new();
        if !epochs.is_empty() {
            let hashes: BTreeMap<_, _> = files
                .iter()
                .filter(|f| f["role"] == "ocm")
                .filter_map(|f| Some((f["path"].as_str()?, f["sha256"].as_str()?)))
                .collect();
            for o in orbits {
                let Some(hash) = hashes.get(o.source.as_str()) else {
                    continue;
                };
                for (utc, objects) in printed_positions(std::slice::from_ref(o), Some(&epochs))? {
                    for (name, xyz) in objects {
                        states.insert((utc, name, *hash), xyz);
                    }
                }
            }
        }
        let common_clock = present(&self.source)
            && present(&self.receiver_id)
            && present(&self.clock_id)
            && self.snapshot_mode.as_deref() == Some("single_hardware_latch");
        for s in &mut self.snapshots {
            if !s
                .channels
                .iter()
                .any(|c| c.get("reported_corrected_range").is_some())
            {
                continue;
            }
            let mut accepted: BTreeMap<String, Vec<Value>> = BTreeMap::new();
            let mut excluded = Vec::new();
            for c in &s.channels {
                let Some(r) = c.get("reported_corrected_range") else {
                    if c["tracking"] == true {
                        excluded.push(json!({"channel_id": c["channel_id"], "reason":"missing_corrected_range"}));
                    }
                    continue;
                };
                let fleet = c["fleet_number"].as_u64();
                let code5 = r["model"] == "decoded_code5_state_range_plus_receiver_clock";
                let state = &c["code5_state"];
                let hash = r["ocm_sha256"].as_str().unwrap_or("");
                let name = if code5 {
                    fleet.map(|n| format!("fleet {n}")).unwrap_or_default()
                } else {
                    r["object_name"].as_str().unwrap_or("").to_owned()
                };
                let xyz = if code5 {
                    state
                        .get("satellite_ecef_m")
                        .filter(|v| !v.is_null())
                        .cloned()
                } else {
                    states
                        .get(&(s.utc.as_deref().unwrap_or(""), name.as_str(), hash))
                        .map(|v| json!(v))
                };
                let reason = if s.rejected_utc.is_some() {
                    s.utc_unavailable_reason
                } else if !common_clock
                    || s.utc.is_none()
                    || s.tick.is_none()
                    || r["tick"].as_u64() != s.tick
                {
                    Some("common_hardware_latch_tick_and_utc")
                } else if self.channel_inventory_complete == Some(true)
                    && !self
                        .channel_ids
                        .iter()
                        .flatten()
                        .any(|id| c["channel_id"] == id.as_str())
                {
                    Some("channel_in_declared_receiver_inventory")
                } else if fleet.is_none() || c["tracking"] != true {
                    Some("verified_current_lock_identity")
                } else if fleet != r["fleet_number"].as_u64()
                    || name.trim().is_empty()
                    || (!code5
                        && !r["association_source"]
                            .as_str()
                            .is_some_and(|v| !v.trim().is_empty()))
                {
                    Some(if code5 {
                        "matching_verified_code5_fleet"
                    } else {
                        "documented_decoded_fleet_to_OCM_object_association"
                    })
                } else if c["in_configured_band"] != true {
                    Some("calibrated_10.7_to_12.7_GHz_assignment")
                } else if r["phase_centre_id"].as_str().is_some_and(|id| {
                    id.trim().is_empty() || Some(id) != self.antenna_phase_centre_id.as_deref()
                }) {
                    Some("corrected_range_phase_centre_must_match_receiver_reference")
                } else if code5
                    && (r["code5_allocation_sha256"].as_str().is_none()
                        || r["code5_allocation_sha256"] != state["allocation_sha256"]
                        || state["gps_ns"].as_str().is_none()
                        || r["code5_state_gps_ns"] != state["gps_ns"]
                        || !r["timing_reference_source"]
                            .as_str()
                            .is_some_and(|v| !v.trim().is_empty())
                        || !r["ocm_sha256"].is_null())
                {
                    Some("matching_code5_allocation_state_epoch_and_documented_signal_timing")
                } else if (!code5 && r["model"] != "ocm_reception_epoch_range_plus_receiver_clock")
                    || !r["correction_source"]
                        .as_str()
                        .is_some_and(|s| !s.trim().is_empty())
                {
                    Some(if code5 {
                        "documented_correction_to_decoded_code5_geometry"
                    } else {
                        "documented_correction_to_reception_epoch_OCM_geometry"
                    })
                } else if !r["value_m"]
                    .as_f64()
                    .is_some_and(|v| v.is_finite() && v > 0.)
                {
                    Some("positive_corrected_pseudorange_m")
                } else if r["uncertainty_model"] != "independent_one_sigma"
                    || !r["sigma_m"]
                        .as_f64()
                        .is_some_and(|v| v.is_finite() && v > 0.)
                    || !r["uncertainty_source"]
                        .as_str()
                        .is_some_and(|s| !s.trim().is_empty())
                {
                    Some("independent_one_sigma_uncertainty_and_source")
                } else if xyz.is_none() {
                    Some(if code5 {
                        "finite_decoded_code5_state"
                    } else {
                        "matching_OCM_digest_object_and_exact_UTC"
                    })
                } else {
                    None
                };
                if let Some(reason) = reason {
                    excluded.push(json!({"channel_id": c["channel_id"], "reason": reason}));
                } else {
                    let mut observation = json!({
                        "name":name, "fleet_number":fleet, "channel_id":c["channel_id"], "utc":s.utc, "latch_tick":s.tick,
                        "clock_id":self.clock_id, "satellite_ecef_m": xyz,
                        "pseudorange_m":r["value_m"], "sigma_m":r["sigma_m"]
                    });
                    if let Some(port) = c["antenna_input"]["port_id"].as_str() {
                        observation["antenna_port_id"] = json!(port);
                    } else if c["antenna_input"]["status"] == "unavailable" {
                        observation["antenna_input_reason"] = c["antenna_input"]["reason"].clone();
                    }
                    if let Some(id) = r["phase_centre_id"].as_str() {
                        observation["phase_centre_id"] = json!(id);
                    }
                    if code5 {
                        observation["geometry_source"] = json!("decoded_code5");
                        observation["code5_allocation_sha256"] = state["allocation_sha256"].clone();
                        observation["state_gps_ns"] = state["gps_ns"].clone();
                        for key in [
                            "timing_reference_source",
                            "correction_source",
                            "uncertainty_source",
                        ] {
                            observation[key] = r[key].clone();
                        }
                        if state["h3_reference"]["status"] == "available" {
                            observation["h3_search_center_ecef_m"] =
                                state["ground_vector_ecef_m"].clone();
                        }
                    } else {
                        observation["ocm_sha256"] = json!(hash);
                    }
                    accepted.entry(name).or_default().push(observation);
                }
            }
            let mut fleet_counts = BTreeMap::new();
            for r in accepted.values().flatten() {
                *fleet_counts.entry(r["fleet_number"].as_u64()).or_insert(0) += 1;
            }
            let mut observations = Vec::new();
            for (_, mut rows) in accepted {
                if rows.len() == 1 && fleet_counts[&rows[0]["fleet_number"].as_u64()] == 1 {
                    observations.append(&mut rows);
                } else {
                    excluded.extend(rows.iter().map(|r| {
                        json!({"channel_id":r["channel_id"],
                        "reason":"non_independent_fleet_or_OCM_object_ranges"})
                    }));
                }
            }
            // Legacy calibrated observations have no routing metadata. Once
            // distinct inputs (or mapped and unmapped inputs) occur together,
            // their physical reference must be established before mixing them.
            let ports: BTreeSet<_> = observations
                .iter()
                .map(|r| r["antenna_port_id"].as_str())
                .collect();
            let mixed_ports = ports.len() > 1;
            let unverified_input = observations
                .iter()
                .any(|r| r["antenna_input_reason"].is_string());
            let refers_to_target = observations
                .iter()
                .any(|r| r["phase_centre_id"].is_string());
            if mixed_ports || unverified_input || refers_to_target {
                observations.retain(|r| {
                    if r["phase_centre_id"].is_string() {
                        true
                    } else {
                        excluded.push(json!({"channel_id":r["channel_id"],
                            "reason":"common_corrected_range_phase_centre_required"}));
                        false
                    }
                });
            }
            s.ranging =
                Some(json!({"epoch_utc":s.utc,"observations":observations,"excluded":excluded}));
        }
        Ok(())
    }
}
