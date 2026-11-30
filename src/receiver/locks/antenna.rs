//! Physical input of a tracking channel at a single hardware latch.
use super::{present, FleetBounds};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct AntennaInput {
    pub(super) port_id: Option<String>,
    source: Option<String>,
}

impl AntennaInput {
    pub(super) fn documented(&self) -> bool {
        present(&self.port_id) && present(&self.source)
    }
}

pub(super) struct InputSlot<'a> {
    pub(super) port: Option<&'a str>,
    pub(super) fleet: Option<u16>,
    pub(super) could_be_locked: bool,
    pub(super) in_band: Option<bool>,
}

pub(super) fn antenna_port_evidence(
    slots: &[InputSlot<'_>],
    unreported: Option<usize>,
    usable: bool,
    receiver_in_band: &FleetBounds,
) -> Value {
    let ports: BTreeSet<_> = slots.iter().filter_map(|s| s.port).collect();
    if !usable || ports.is_empty() {
        let ruled_out = receiver_in_band.at_least_four == Some(false);
        return json!({"status":if ruled_out {"available"} else {"unavailable"},
            "provenance":if ruled_out {"derived"} else {"unavailable"}, "ports":null,
            "at_least_four_on_one_port":ruled_out.then_some(false),
            "reason":if ruled_out {"receiver_in_band_upper_bound_below_four"}
                else if !usable {"requires_consistent_documented_hardware_latch"}
                else {"missing_documented_antenna_input"}});
    }
    let mut bounds = BTreeMap::new();
    for port in ports {
        let mut verified = BTreeSet::new();
        let mut possible = BTreeSet::new();
        let mut unidentified = 0;
        for slot in slots {
            if slot.port.is_some_and(|p| p != port)
                || !slot.could_be_locked
                || slot.in_band == Some(false)
            {
                continue;
            }
            if let Some(fleet) = slot.fleet {
                possible.insert(fleet);
                if slot.port == Some(port) && slot.in_band == Some(true) {
                    verified.insert(fleet);
                }
            } else {
                unidentified += 1;
            }
        }
        // An unassigned slot can extend the upper bound for each port, but
        // does not establish that a signal reached any particular port.
        let maximum = unreported.map(|n| n + unidentified + possible.len());
        bounds.insert(port, FleetBounds::from_latch(&verified, maximum, true));
    }
    let available = bounds.values().any(|b| b.provenance == "derived");
    let four = if bounds.values().any(|b| b.at_least_four == Some(true)) {
        Some(true)
    } else if receiver_in_band.at_least_four == Some(false)
        || bounds.values().all(|b| b.at_least_four == Some(false))
    {
        // A port absent from the mapping can only see unassigned slots,
        // already allowed in the upper bound for every listed port.
        Some(false)
    } else {
        None
    };
    json!({"status":if available {"available"} else {"unavailable"},
        "provenance":if available {"derived"} else {"unavailable"}, "ports":bounds, "at_least_four_on_one_port":four,
        "reason":if available {"single_latch_documented_inputs_and_calibrated_rf"}
            else {"missing_in_band_identities_or_complete_inventory"}})
}
