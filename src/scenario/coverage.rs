//! Temporal overlap of explicitly supplied orbit states, independent of any receiver.
use super::{trajectory_issue, OcmInput};
use crate::ephemeris::ocm::StateVector;
use crate::{Error, Result};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

/// Original SpaceX state rows used to bind an IQ packet and replay its
/// allocation in a diagnostic flight. The caller supplies both sets of UTCs.
pub fn replay_ocm_states(raw: &[u8], times: &[String]) -> Result<serde_json::Value> {
    use crate::ephemeris::ocm::{parse_ocm, Epoch};
    let invalid = |s: &str| Error::Scenario { reason: s.into() };
    let text = std::str::from_utf8(raw).map_err(|_| invalid("OCM must be UTF-8"))?;
    let ocm = parse_ocm(text)?;
    let unique_keys = |fields: &[crate::ephemeris::ocm::Field], keys: &[&str]| {
        keys.iter()
            .all(|k| fields.iter().filter(|f| f.key == *k).count() == 1)
    };
    if !unique_keys(&ocm.header_fields, &["ORIGINATOR", "MESSAGE_ID"])
        || !ocm.meta.as_ref().is_some_and(|m| {
            unique_keys(
                &m.fields,
                &["OBJECT_NAME", "TIME_SYSTEM", "START_TIME", "STOP_TIME"],
            )
        })
    {
        return Err(invalid(
            "missing or ambiguous OCM identity or coverage declarations",
        ));
    }
    let name = ocm
        .object_name()
        .ok_or_else(|| invalid("missing OCM OBJECT_NAME"))?;
    let message = ocm
        .message_id()
        .ok_or_else(|| invalid("missing OCM MESSAGE_ID"))?;
    if ocm.version != "3.0"
        || ocm.originator() != Some("SPACEX/USA")
        || !name
            .strip_prefix("STARLINK-")
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        || !message.starts_with(&format!("{name}_"))
    {
        return Err(invalid(
            "unsupported OCM origin, version or object identity",
        ));
    }
    let lo = Epoch::parse_utc(
        ocm.start_time()
            .ok_or_else(|| invalid("missing OCM START_TIME"))?,
    )?
    .canonical_utc;
    let hi = Epoch::parse_utc(
        ocm.stop_time()
            .ok_or_else(|| invalid("missing OCM STOP_TIME"))?,
    )?
    .canonical_utc;
    if lo > hi {
        return Err(invalid("reversed OCM coverage"));
    }
    let wanted = times
        .iter()
        .map(|t| Epoch::parse_utc(t).map(|e| e.canonical_utc))
        .collect::<Result<BTreeSet<_>>>()?;
    let mut states = BTreeMap::new();
    for t in &ocm.trajectories {
        if !unique_keys(
            &t.fields,
            &["CENTER_NAME", "TRAJ_REF_FRAME", "TRAJ_TYPE", "TRAJ_UNITS"],
        ) {
            return Err(invalid("missing or ambiguous OCM trajectory declarations"));
        }
        if trajectory_issue(&ocm, t).is_some() {
            continue;
        }
        for row in &t.states {
            let utc = &row.epoch.canonical_utc;
            if !wanted.contains(utc) || utc < &lo || utc > &hi {
                continue;
            }
            let (Some(p), Some(v)) = (row.position_km, row.velocity_km_s) else {
                continue;
            };
            let state = [p.map(|x| x * 1000.), v.map(|x| x * 1000.)];
            if !state.iter().flatten().all(|x| x.is_finite())
                || states.insert(utc, state).is_some_and(|s| s != state)
            {
                return Err(invalid("nonfinite or conflicting exact OCM CARTPV rows"));
            }
        }
    }
    Ok(serde_json::json!({"object":name, "message_id":message,
        "sha256":crate::bits::sha256_hex(raw), "states":states}))
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct OrbitCoverage {
    pub object_names: Vec<String>,
    pub any_object_epochs: usize,
    pub common_epochs: Option<usize>,
    pub first_common_utc: Option<String>,
    pub last_common_utc: Option<String>,
    pub missing_inputs: Vec<String>,
    pub reason: &'static str,
    pub provenance: &'static str,
}

/// Counts distinct UTC instants, using only explicitly named, frame-compatible
/// CARTPV states. No coordinates or RF observations are needed for this count.
pub fn orbit_coverage(inputs: &[OcmInput]) -> Result<OrbitCoverage> {
    let mut names = BTreeSet::new();
    let mut usable_names = BTreeSet::new();
    let mut epochs: BTreeMap<&str, BTreeMap<&str, &StateVector>> = BTreeMap::new();
    let mut missing = BTreeSet::new();
    if inputs.is_empty() {
        missing.insert("named OCM input".into());
    }
    for input in inputs {
        let Some(name) = input.ocm.object_name().filter(|s| !s.trim().is_empty()) else {
            missing.insert(format!("{}: OBJECT_NAME", input.source));
            continue;
        };
        names.insert(name);
        for t in &input.ocm.trajectories {
            if trajectory_issue(&input.ocm, t).is_some() {
                continue;
            }
            for state in &t.states {
                if state.position_km.is_none() || state.velocity_km_s.is_none() {
                    continue;
                }
                usable_names.insert(name);
                let key = state.epoch.canonical_utc.as_str();
                if let Some(prior) = epochs.entry(key).or_default().insert(name, state) {
                    if prior.position_km != state.position_km
                        || prior.velocity_km_s != state.velocity_km_s
                    {
                        return Err(Error::Scenario {
                            reason: format!("conflicting OCM states for {name} at {key}"),
                        });
                    }
                }
            }
        }
    }
    for name in names.difference(&usable_names) {
        missing.insert(format!(
            "{name}: no usable UTC/EARTH/ITRF2000 CARTPV position and velocity in km and km/s"
        ));
    }
    let mut count = 0;
    let mut first = None;
    let mut last = None;
    if missing.is_empty() {
        for (&utc, objects) in &epochs {
            if objects.len() == names.len() {
                count += 1;
                first.get_or_insert(utc);
                last = Some(utc);
            }
        }
    }
    let reason = if !missing.is_empty() {
        "Coverage of the full requested input set requires the missing orbit metadata or states."
    } else if count == 0 {
        "The supplied named objects have no common printed UTC instant."
    } else {
        "Shared UTC instants count published states for every requested object. Receiver visibility and RF reception require separate observations."
    };
    Ok(OrbitCoverage {
        object_names: names.into_iter().map(str::to_owned).collect(),
        any_object_epochs: epochs.len(),
        common_epochs: missing.is_empty().then_some(count),
        first_common_utc: first.map(str::to_owned),
        last_common_utc: last.map(str::to_owned),
        missing_inputs: missing.into_iter().collect(),
        reason,
        provenance: "derived",
    })
}

/// Actual ECEF metre states for the selected printed UTC instants, or the
/// full loaded timeline when no instants are specified. No propagation.
pub fn printed_positions<'a>(
    inputs: &'a [OcmInput],
    selected: Option<&BTreeSet<String>>,
) -> Result<BTreeMap<&'a str, BTreeMap<&'a str, [f64; 3]>>> {
    let mut epochs: BTreeMap<_, BTreeMap<_, _>> = BTreeMap::new();
    for input in inputs {
        let Some(name) = input.ocm.object_name().filter(|s| !s.trim().is_empty()) else {
            continue;
        };
        for traj in &input.ocm.trajectories {
            if trajectory_issue(&input.ocm, traj).is_some() {
                continue;
            }
            for state in &traj.states {
                let utc = state.epoch.canonical_utc.as_str();
                if selected.is_some_and(|set| !set.contains(utc)) {
                    continue;
                }
                if let (Some(km), Some(_)) = (state.position_km, state.velocity_km_s) {
                    let metres = km.map(|x| x * 1000.);
                    if !metres.iter().all(|v| v.is_finite()) {
                        return Err(Error::Scenario {
                            reason: format!("nonfinite OCM position for {name} at {utc}"),
                        });
                    }
                    if epochs
                        .entry(utc)
                        .or_default()
                        .insert(name, metres)
                        .is_some_and(|old| old != metres)
                    {
                        return Err(Error::Scenario {
                            reason: format!("conflicting OCM position for {name} at {utc}"),
                        });
                    }
                }
            }
        }
    }
    Ok(epochs)
}
