//! Score a reference trajectory at the observation antenna and exact GPST epoch.
use super::{
    super::{checked_ecef, rtk_reference::Epoch, Vector},
    rigid_reference::{BodyState, LeverArm},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Metadata {
    schema: String,
    source: String,
    coordinate_frame: String,
    reference_point: String,
    reference_point_alignment_source: String,
    time_alignment_source: String,
    shares_raw_observations: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    antenna_lever_arm: Option<LeverArm>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Sample {
    gps_seconds: i64,
    gps_picoseconds: u64,
    position_ecef_m: Option<Vector>,
    usable: bool,
    quality: String,
    body_state: Option<BodyState>,
}

#[derive(Serialize)]
pub(in crate::simulation::gnss_broadcast::positioning) struct Coverage {
    metadata: Metadata,
    status: &'static str,
    quality_counts: BTreeMap<String, usize>,
    usable_reference_epochs: usize,
    rejected_reference_epochs: usize,
    matched_observation_epochs: usize,
    epochs_without_clock_reference: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    epochs_without_antenna_alignment: Option<usize>,
}

pub(in crate::simulation::gnss_broadcast::positioning) struct Track {
    metadata: Metadata,
    samples: BTreeMap<Epoch, Sample>,
    alignment_rejections: Option<usize>,
}

impl Track {
    pub(in crate::simulation::gnss_broadcast::positioning) fn read(
        text: &str,
    ) -> Result<Self, String> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Input {
            metadata: Metadata,
            epochs: Vec<Sample>,
        }

        let Input { metadata, epochs } = serde_json::from_str(text)
            .map_err(|error| format!("独立位置参考 JSON 格式无效：{error}"))?;
        if metadata.schema != "leopnt.gnss-position-reference/v1"
            || metadata.coordinate_frame != "WGS84_ECEF"
            || metadata.reference_point != "rinex_antenna_phase_centre"
            || [
                &metadata.source,
                &metadata.reference_point_alignment_source,
                &metadata.time_alignment_source,
            ]
            .iter()
            .any(|value| value.trim().is_empty())
        {
            return Err("独立位置参考缺少有效的坐标框架、天线参考点或时标依据".into());
        }
        if metadata
            .antenna_lever_arm
            .as_ref()
            .is_some_and(|lever| !lever.valid())
        {
            return Err("独立位置参考的天线杆臂、来源或原始参考点无效".into());
        }
        let mut samples = BTreeMap::new();
        let mut rejected = 0;
        for mut sample in epochs {
            if sample.gps_seconds < 0
                || sample.gps_picoseconds >= 1_000_000_000_000
                || sample.quality.trim().is_empty()
                || sample
                    .position_ecef_m
                    .is_some_and(|point| !checked_ecef(point))
                || (sample.usable && sample.position_ecef_m.is_none())
            {
                return Err("独立位置参考含无效的 GPST、质量状态或 ECEF 坐标".into());
            }
            if metadata.antenna_lever_arm.is_none() && sample.body_state.is_some() {
                return Err("独立位置参考含机体姿态，须声明天线杆臂".into());
            }
            if let Some(lever) = metadata
                .antenna_lever_arm
                .as_ref()
                .filter(|_| sample.usable)
            {
                sample.position_ecef_m = sample
                    .position_ecef_m
                    .and_then(|point| lever.position(point, sample.body_state.as_ref()));
                if sample.position_ecef_m.is_none() {
                    sample.usable = false;
                    rejected += 1;
                }
            }
            let epoch = (sample.gps_seconds, sample.gps_picoseconds);
            if samples.insert(epoch, sample).is_some() {
                return Err("独立位置参考含重复的 GPST 历元".into());
            }
        }
        Ok(Self {
            alignment_rejections: metadata.antenna_lever_arm.as_ref().map(|_| rejected),
            metadata,
            samples,
        })
    }

    pub(in crate::simulation::gnss_broadcast::positioning) fn at(
        &self,
        epoch: Epoch,
    ) -> Option<Vector> {
        let sample = self.samples.get(&epoch)?;
        if self.metadata.shares_raw_observations || !sample.usable {
            return None;
        }
        sample.position_ecef_m
    }

    pub(in crate::simulation::gnss_broadcast::positioning) fn pairing_epochs(
        &self,
    ) -> impl Iterator<Item = (Epoch, bool)> + '_ {
        self.samples.iter().filter_map(|(&time, sample)| {
            (!self.metadata.shares_raw_observations).then_some((time, sample.usable))
        })
    }

    pub(in crate::simulation::gnss_broadcast::positioning) fn report(
        &self,
        matched_observation_epochs: usize,
        epochs_without_clock_reference: usize,
    ) -> Coverage {
        let mut quality_counts = BTreeMap::new();
        let mut usable_reference_epochs = 0;
        let count = self.samples.len();
        for sample in self.samples.values() {
            *quality_counts.entry(sample.quality.as_str()).or_insert(0) += 1;
            usable_reference_epochs += usize::from(sample.usable);
        }
        let status = if self.metadata.shares_raw_observations {
            "shared_raw_observations"
        } else if matched_observation_epochs == 0 {
            "no_matched_reference_epoch"
        } else {
            "available"
        };
        Coverage {
            metadata: self.metadata.clone(),
            status,
            quality_counts: quality_counts
                .into_iter()
                .map(|(quality, count)| (quality.to_owned(), count))
                .collect(),
            usable_reference_epochs,
            rejected_reference_epochs: count - usable_reference_epochs,
            matched_observation_epochs,
            epochs_without_clock_reference,
            epochs_without_antenna_alignment: self.alignment_rejections,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn pairs_only_exact_and_usable_independent_samples() {
        let point = [crate::geodesy::WGS84_A, 0.0, 0.0];
        let mut input = json!({
            "metadata": {
                "schema": "leopnt.gnss-position-reference/v1",
                "source": "synthetic trajectory",
                "coordinate_frame": "WGS84_ECEF",
                "reference_point": "rinex_antenna_phase_centre",
                "reference_point_alignment_source": "synthetic common point",
                "time_alignment_source": "synthetic GPST",
                "shares_raw_observations": false,
            },
            "epochs": [
                {"gps_seconds":100,"gps_picoseconds":0,"position_ecef_m":point,"usable":true,"quality":"accepted"},
                {"gps_seconds":101,"gps_picoseconds":0,"position_ecef_m":null,"usable":false,"quality":"reference outage"},
            ],
        });
        let track = Track::read(&input.to_string()).unwrap();
        assert_eq!(track.at((100, 0)), Some(point));
        assert!(track.at((100, 1)).is_none());
        assert!(track.at((101, 0)).is_none());
        let coverage = track.report(1, 0);
        assert_eq!(coverage.status, "available");
        assert_eq!(coverage.usable_reference_epochs, 1);
        assert_eq!(coverage.rejected_reference_epochs, 1);
        assert_eq!(coverage.quality_counts["reference outage"], 1);

        input["metadata"]["shares_raw_observations"] = json!(true);
        let track = Track::read(&input.to_string()).unwrap();
        assert_eq!(track.at((100, 0)), None);
        assert_eq!(track.report(0, 0).status, "shared_raw_observations");

        let duplicate = input["epochs"][0].clone();
        input["epochs"].as_array_mut().unwrap().push(duplicate);
        assert!(Track::read(&input.to_string()).is_err());
        input["epochs"].as_array_mut().unwrap().pop();
        input["epochs"][1]["usable"] = json!(true);
        assert!(Track::read(&input.to_string()).is_err());
    }
}
