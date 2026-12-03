//! Join an independently calibrated RF clock to the antenna reference plane.

use super::pps::{counter, Time};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;

pub(super) type PacketKey<'a> = (u64, u64, u64, &'a str);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct InputPath {
    segment_start: String,
    channel_index: u64,
    pub(super) rf_reference_plane: String,
    pub(super) phase_centre_to_rf_delay_ns: f64,
    pub(super) delay_bound_ns: f64,
    pub(super) source: String,
}

pub(super) type Corrections = BTreeMap<(u64, u64), InputPath>;

pub(super) fn corrections(paths: Vec<InputPath>) -> Option<Corrections> {
    let mut bound = BTreeMap::new();
    for path in paths {
        let segment = path.segment_start.parse::<u64>().ok()?;
        if path.rf_reference_plane.trim().is_empty()
            || path.source.trim().is_empty()
            || !path.phase_centre_to_rf_delay_ns.is_finite()
            || path.phase_centre_to_rf_delay_ns < 0.0
            || !path.delay_bound_ns.is_finite()
            || path.delay_bound_ns <= 0.0
            || bound.insert((segment, path.channel_index), path).is_some()
        {
            return None;
        }
    }
    Some(bound)
}

pub(super) struct Arrivals<'a> {
    pub(super) bound: bool,
    pub(super) rates: BTreeMap<u64, f64>,
    timestamps: BTreeMap<PacketKey<'a>, Option<&'a Value>>,
    planes: BTreeMap<(u64, u64), Option<&'a str>>,
}

impl<'a> Arrivals<'a> {
    pub(super) fn from_pps(dataset: &Value, pps: &'a Value) -> Self {
        let bound = !dataset["dataset_sha512"].is_null()
            && pps["dataset_sha512"] == dataset["dataset_sha512"]
            && !dataset["metadata_sha256"].is_null()
            && pps["metadata_sha256"] == dataset["metadata_sha256"];
        let mut data = Self {
            bound,
            rates: BTreeMap::new(),
            timestamps: BTreeMap::new(),
            planes: BTreeMap::new(),
        };
        if !bound {
            return data;
        }
        for row in pps["spans"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|r| r["reason"].is_null())
        {
            if let Some((segment, rate)) = counter(&row["segment_start"]).zip(
                row["clock_rate_hz"]
                    .as_f64()
                    .filter(|&r| r.is_finite() && r > 0.0),
            ) {
                data.rates.insert(segment, rate);
            }
        }
        for row in pps["packets"].as_array().into_iter().flatten() {
            if let (Some(segment), Some(lane), Some(sample), Some(allocation)) = (
                counter(&row["segment_start"]),
                counter(&row["channel_index"]),
                counter(&row["storage_index"]),
                row["allocation_sha256"].as_str(),
            ) {
                data.timestamps
                    .entry((segment, lane, sample, allocation))
                    .and_modify(|entry| *entry = None)
                    .or_insert(Some(row));
            }
        }
        for row in pps["rf_paths"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|r| r["reason"].is_null())
        {
            if let (Some(segment), Some(channel), Some(plane)) = (
                counter(&row["segment_start"]),
                counter(&row["channel_index"]),
                row["fit"]["reference_plane"].as_str(),
            ) {
                data.planes
                    .entry((segment, channel))
                    .and_modify(|entry| *entry = None)
                    .or_insert(Some(plane));
            }
        }
        data
    }

    pub(super) fn adc_epoch_available(&self, key: PacketKey<'_>) -> bool {
        self.timestamps
            .get(&key)
            .copied()
            .flatten()
            .is_some_and(|p| !p["adc_gps_ns"].is_null())
    }

    pub(super) fn antenna_time<'b>(
        &self,
        key: PacketKey<'_>,
        paths: &'b Corrections,
    ) -> Result<(Time, &'b InputPath), &'static str> {
        let path_key = (key.0, key.1);
        let correction = paths
            .get(&path_key)
            .ok_or("fixed_site_phase_centre_path_missing")?;
        let plane = self
            .planes
            .get(&path_key)
            .copied()
            .flatten()
            .ok_or("fixed_site_rf_path_missing")?;
        if plane != correction.rf_reference_plane {
            return Err("fixed_site_rf_reference_plane_mismatch");
        }
        let packet = self
            .timestamps
            .get(&key)
            .copied()
            .flatten()
            .ok_or("fixed_site_rf_timestamp_missing")?;
        let time = Time::from_json(&packet["rf_reference_arrival"])
            .and_then(|t| t.apply(-correction.phase_centre_to_rf_delay_ns))
            .ok_or("fixed_site_rf_timestamp_missing")?;
        Ok((time, correction))
    }
}
