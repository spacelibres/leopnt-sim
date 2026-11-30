//! Flight telemetry recorded at the ADC sample containing a verified PSS.
use super::{present, LockReport};
use crate::simulation::flight::{position_ellipsoid_basis, time_key, Flight, PoseSource};
use serde_json::{json, Value};
use std::collections::BTreeMap;

struct LatchPose {
    tick: u64,
    utc: String,
    position: [f64; 3],
    basis: Result<[[f64; 3]; 3], &'static str>,
}

impl LatchPose {
    fn displacement_from(
        &self,
        tick: u64,
        utc: &str,
        position: [f64; 3],
    ) -> Result<Value, &'static str> {
        if self.tick < tick || self.tick.cmp(&tick) != self.utc.as_str().cmp(utc) {
            return Err("pss_telemetry_conflicts_with_latch_time");
        }
        let delta: [f64; 3] = std::array::from_fn(|i| self.position[i] - position[i]);
        let distance = delta[0].hypot(delta[1]).hypot(delta[2]);
        if !distance.is_finite() {
            return Err("nonfinite_antenna_displacement");
        }
        Ok(json!({
            "latch_tick":self.tick, "latch_utc":self.utc, "elapsed_ticks":self.tick - tick,
            "delta_ecef_m":delta, "distance_m":distance, "provenance":"derived",
            "latch_position_ellipsoid_basis_ecef_m":self.basis.as_ref().ok(),
            "latch_covariance_reason":self.basis.as_ref().err()
        }))
    }
}

impl LockReport {
    /// The log supplies a candidate hardware address. The IQ matcher separately
    /// verifies the files, lane, packet and original sample before exposing a pose.
    pub fn bind_arrival_poses(&mut self, flight: Option<&Flight>, digest: Option<&str>) {
        let telemetry = flight.filter(|f| {
            matches!(f.source_kind, PoseSource::Telemetry)
                && f.frame == "ITRF2000"
                && !f.source.trim().is_empty()
        });
        let mut poses = BTreeMap::new();
        for p in telemetry.into_iter().flat_map(|f| &f.samples) {
            if let Some(tick) = p.receiver_tick {
                poses
                    .entry(tick)
                    .and_modify(|entry| *entry = None)
                    .or_insert(Some(p));
            }
        }
        for snapshot in &mut self.snapshots {
            let latch_pose = (|| {
                let flight = telemetry.ok_or("missing_flight_telemetry")?;
                if !present(&self.antenna_phase_centre_id)
                    || self.antenna_phase_centre_id != flight.antenna_phase_centre_id
                {
                    return Err("missing_matching_latch_phase_centre");
                }
                let tick = snapshot.tick.ok_or("missing_latch_tick")?;
                let pose = poses
                    .get(&tick)
                    .ok_or("no_telemetry_at_latch_tick")?
                    .ok_or("ambiguous_telemetry_at_latch_tick")?;
                let utc = time_key(&pose.utc).map_err(|_| "invalid_telemetry_utc")?;
                if snapshot.rejected_utc.is_some()
                    || snapshot.utc.as_ref().is_some_and(|t| t != &utc)
                {
                    return Err("latch_utc_disagrees_with_telemetry");
                }
                let position = pose
                    .antenna_position_ecef_m
                    .ok_or("missing_latch_antenna_position")?;
                let basis = pose
                    .position_covariance_ecef_m2
                    .ok_or("missing_latch_position_covariance")
                    .and_then(|cov| {
                        position_ellipsoid_basis(cov)
                            .map_err(|_| "invalid_latch_position_covariance")
                    });
                Ok(LatchPose {
                    tick,
                    utc,
                    position,
                    basis,
                })
            })();
            for channel in &mut snapshot.channels {
                let Some(address) = channel.get_mut("pss_iq_address") else {
                    continue;
                };
                if telemetry.is_none() && address.get("antenna_at_pss").is_none() {
                    continue;
                }
                let check = (|| {
                    if address["status"] != "available" {
                        return Err("unverified_pss_counter_address");
                    }
                    let f = telemetry.ok_or("missing_flight_telemetry")?;
                    if !present(&self.receiver_id)
                        || !present(&self.clock_id)
                        || f.receiver_id != self.receiver_id
                        || f.clock_id != self.clock_id
                    {
                        return Err("different_telemetry_receiver_or_clock");
                    }
                    let source_digest = digest
                        .filter(|d| d.len() == 64 && d.bytes().all(|b| b.is_ascii_hexdigit()))
                        .ok_or("missing_telemetry_file_digest")?;
                    let target = &address["antenna_at_pss"];
                    let id = target["phase_centre_id"]
                        .as_str()
                        .filter(|s| !s.trim().is_empty());
                    if id.is_none()
                        || id != f.antenna_phase_centre_id.as_deref()
                        || !target["source"]
                            .as_str()
                            .is_some_and(|s| !s.trim().is_empty())
                    {
                        return Err("missing_matching_pss_antenna_phase_centre_and_source");
                    }
                    let tick = address["receiver_tick"]
                        .as_u64()
                        .ok_or("missing_recorded_pss_tick")?;
                    let pose = poses
                        .get(&tick)
                        .ok_or("no_telemetry_at_pss_tick")?
                        .ok_or("ambiguous_telemetry_at_pss_tick")?;
                    let utc = time_key(&pose.utc).map_err(|_| "invalid_telemetry_utc")?;
                    if let Some(raw) = target["utc"].as_str() {
                        if time_key(raw).as_deref().ok() != Some(utc.as_str()) {
                            return Err("pss_utc_disagrees_with_telemetry");
                        }
                    }
                    if let Some((latch, latch_utc)) = snapshot.tick.zip(snapshot.utc.as_deref()) {
                        if tick.cmp(&latch) != utc.as_str().cmp(latch_utc) {
                            return Err("pss_telemetry_conflicts_with_latch_time");
                        }
                    }
                    let position = pose
                        .antenna_position_ecef_m
                        .ok_or("missing_pss_antenna_position")?;
                    let basis = pose
                        .position_covariance_ecef_m2
                        .map(position_ellipsoid_basis)
                        .transpose()
                        .map_err(|_| "invalid_telemetry_position_covariance")?;
                    let displacement = latch_pose
                        .as_ref()
                        .map_err(|e| *e)
                        .and_then(|end| end.displacement_from(tick, &utc, position));
                    Ok(
                        json!({"status":"available","provenance":"measured","diagnostic":self.diagnostic,"reason":null,
                        "source":f.source,"telemetry_sha256":source_digest,"frame":f.frame,
                        "phase_centre_id":id,"phase_centre_source":target["source"],
                        "latch_displacement":displacement.as_ref().ok(),
                        "latch_displacement_reason":displacement.as_ref().err(),
                        "sample":{"utc":utc,"receiver_tick":tick,"antenna_position_ecef_m":position,
                            "body_from_ecef_wxyz":pose.body_from_ecef_wxyz,"antenna_from_body_wxyz":pose.antenna_from_body_wxyz,
                            "position_ellipsoid_basis_ecef_m":basis},
                        "field_provenance":{"measured":["sample.receiver_tick","latch_displacement.latch_tick","sample.antenna_position_ecef_m",
                          "sample.body_from_ecef_wxyz","sample.antenna_from_body_wxyz"],
                          "derived":["sample.utc","sample.position_ellipsoid_basis_ecef_m","telemetry_sha256",
                          "latch_displacement.latch_utc","latch_displacement.elapsed_ticks (receiver ticks)",
                          "latch_displacement.delta_ecef_m (latch minus PSS, ITRF2000 metres)","latch_displacement.distance_m (metres)",
                          "latch_displacement.latch_position_ellipsoid_basis_ecef_m (ITRF2000 metres)"],
                          "fitted_nuisance":[]}}),
                    )
                })();
                address["counter_telemetry"] = check.unwrap_or_else(|reason|
                    json!({"status":"unavailable","provenance":"unavailable","reason":reason,"sample":Value::Null,
                        "latch_displacement":null,"latch_displacement_reason":reason}));
            }
        }
    }
}
