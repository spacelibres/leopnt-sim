//! Reference-based range noise calibration and held-out comparisons.
use super::validation::{error_components, PositionErrors};
use super::{ionosphere, observations::DualSignal, propagation, rinex, Fix, Meteorology, Vector, C};
use crate::geodesy::{ecef_to_geodetic, local_enu};
use rinex::System;
use serde::{Deserialize, Serialize};

#[derive(Deserialize, Serialize)]
pub(super) struct Calibration {
    pub(super) source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    training_observation_sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    training_gps_seconds: Option<[i64; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_abs_reference_residual_m: Option<f64>,
    bins: Vec<Bin>,
}

#[derive(Deserialize, Serialize)]
struct Bin {
    #[serde(flatten)]
    bounds: Bounds,
    sigma_m: f64,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
struct Bounds {
    system: System,
    elevation_deg: [f64; 2],
    cn0_db_hz: [f64; 2],
    #[serde(skip_serializing_if = "Option::is_none")]
    ionosphere_free_pair: Option<DualSignal>,
    #[serde(skip_serializing_if = "Option::is_none")]
    secondary_cn0_db_hz: Option<[f64; 2]>,
}

impl Bounds {
    fn valid(self) -> bool {
        let valid_cn0 = |bounds: [f64; 2]| {
            bounds.iter().all(|value| value.is_finite()) && bounds[0] < bounds[1]
        };
        self.system != System::Other
            && self.elevation_deg.iter().all(|e| (0.0..=90.0).contains(e))
            && self.elevation_deg[0] < self.elevation_deg[1]
            && valid_cn0(self.cn0_db_hz)
            && match (self.ionosphere_free_pair, self.secondary_cn0_db_hz) {
                (None, None) => true,
                (Some(pair), Some(bounds)) => pair.system() == self.system && valid_cn0(bounds),
                _ => false,
            }
    }

    fn overlaps(self, other: Self) -> bool {
        let overlaps = |a: [f64; 2], b: [f64; 2]| a[1] > b[0] && b[1] > a[0];
        self.system == other.system
            && self.ionosphere_free_pair == other.ionosphere_free_pair
            && overlaps(self.elevation_deg, other.elevation_deg)
            && overlaps(self.cn0_db_hz, other.cn0_db_hz)
            && self
                .secondary_cn0_db_hz
                .zip(other.secondary_cn0_db_hz)
                .map_or(true, |(a, b)| overlaps(a, b))
    }

    fn includes(
        self,
        system: System,
        elevation: f64,
        pair: Option<DualSignal>,
        cn0: [Option<f64>; 2],
    ) -> bool {
        self.system == system
            && self.ionosphere_free_pair == pair
            && cn0[0].is_some_and(|value| (self.cn0_db_hz[0]..self.cn0_db_hz[1]).contains(&value))
            && self.secondary_cn0_db_hz.map_or(true, |bounds| {
                cn0[1].is_some_and(|value| (bounds[0]..bounds[1]).contains(&value))
            })
            && ((self.elevation_deg[0]..self.elevation_deg[1]).contains(&elevation)
                || (elevation == 90.0 && self.elevation_deg[1] == 90.0))
    }
}

impl Calibration {
    pub(super) fn has_dual_bins(&self) -> bool {
        self.bins
            .iter()
            .any(|bin| bin.bounds.ionosphere_free_pair.is_some())
    }

    pub(super) fn has_single_bins(&self) -> bool {
        self.bins
            .iter()
            .any(|bin| bin.bounds.ionosphere_free_pair.is_none())
    }

    pub(super) fn valid(&self) -> bool {
        !self.source.trim().is_empty()
            && !self.bins.is_empty()
            && self
                .training_observation_sha256
                .as_ref()
                .map_or(true, |value| {
                    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
                })
            && self
                .training_gps_seconds
                .map_or(true, |[first, last]| first <= last)
            && self
                .max_abs_reference_residual_m
                .map_or(true, |limit| limit.is_finite() && limit > 0.0)
            && self.bins.iter().enumerate().all(|(index, bin)| {
                bin.bounds.valid()
                    && bin.sigma_m.is_finite()
                    && bin.sigma_m > 0.0
                    && self.bins[..index]
                        .iter()
                        .all(|other| !bin.bounds.overlaps(other.bounds))
            })
    }

    pub(super) fn sigma(
        &self,
        system: System,
        elevation_deg: f64,
        pair: Option<DualSignal>,
        cn0_db_hz: [Option<f64>; 2],
    ) -> Option<f64> {
        self.bins
            .iter()
            .find(|bin| bin.bounds.includes(system, elevation_deg, pair, cn0_db_hz))
            .map(|bin| bin.sigma_m)
    }
}

#[derive(Deserialize, Serialize)]
pub(super) struct Training {
    source: String,
    minimum_samples: usize,
    minimum_epochs: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_abs_reference_residual_m: Option<f64>,
    bins: Vec<Bounds>,
}

impl Training {
    pub(super) fn has_dual_bins(&self) -> bool {
        self.bins
            .iter()
            .any(|bin| bin.ionosphere_free_pair.is_some())
    }

    pub(super) fn valid(&self) -> bool {
        !self.source.trim().is_empty()
            && self.minimum_samples >= 3
            && self.minimum_epochs >= 2
            && self
                .max_abs_reference_residual_m
                .map_or(true, |limit| limit.is_finite() && limit > 0.0)
            && !self.bins.is_empty()
            && self.bins.iter().enumerate().all(|(i, bounds)| {
                bounds.valid() && self.bins[..i].iter().all(|other| !bounds.overlaps(*other))
            })
    }
}

#[derive(Default)]
struct Accumulator {
    samples: usize,
    epochs: usize,
    last_epoch: Option<usize>,
    squared_m: f64,
    rejected_samples: usize,
    largest_rejected_residual: Option<RejectedResidual>,
}

#[derive(Serialize)]
struct RejectedResidual {
    satellite: String,
    observation_gps_seconds: i64,
    observation_gps_picoseconds: u64,
    signed_reference_residual_m: f64,
}

pub(super) struct Trainer<'a> {
    config: &'a Training,
    minimum_elevation_deg: f64,
    bins: Vec<Accumulator>,
}

#[derive(Serialize)]
pub(super) struct TrainingReport {
    status: &'static str,
    reason: &'static str,
    method: &'static str,
    provenance: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_abs_reference_residual_m: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rejected_samples: Option<usize>,
    bins: Vec<TrainingBin>,
    pub(super) calibration: Option<Calibration>,
}

#[derive(Serialize)]
struct TrainingBin {
    #[serde(flatten)]
    bounds: Bounds,
    samples: usize,
    epochs: usize,
    sigma_m: Option<f64>,
    reason: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rejected_samples: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    largest_rejected_residual: Option<RejectedResidual>,
}

impl<'a> Trainer<'a> {
    pub(super) fn new(config: &'a Training, minimum_elevation_deg: Option<f64>) -> Self {
        Self {
            config,
            minimum_elevation_deg: minimum_elevation_deg.unwrap_or(0.0),
            bins: (0..config.bins.len())
                .map(|_| Accumulator::default())
                .collect(),
        }
    }

    pub(super) fn add_epoch(
        &mut self,
        index: usize,
        fix: &Fix,
        reference: Vector,
        ionosphere_models: [Option<Result<rinex::BroadcastIonosphere, &'static str>>; 2],
        meteorology: Meteorology<'_>,
    ) {
        let receiver = ecef_to_geodetic(reference);
        let gps_s = fix.reference_epoch.map_or(
            fix.gps_seconds as f64 + fix.gps_picoseconds as f64 * 1e-12,
            |time| time.gps_seconds as f64 + time.gps_picoseconds as f64 * 1e-12,
        );
        for (system, model) in [System::Gps, System::Bds]
            .into_iter()
            .zip(ionosphere_models)
        {
            let rows: Vec<_> = fix
                .ranges
                .iter()
                .filter(|range| range.id.starts_with(system.code()))
                .filter_map(|range| {
                    let satellite_m = range.satellite_ecef_at_emission_m?;
                    let (distance, _) =
                        propagation::stationary_range(satellite_m, reference, true)?;
                    let received = propagation::rotate_to_receive(satellite_m, distance / C);
                    let look = local_enu(reference, received);
                    if !(self.minimum_elevation_deg..=90.0).contains(&look.elevation_deg) {
                        return None;
                    }
                    let iono_m = match model {
                        Some(Ok(model)) => ionosphere::klobuchar(
                            model,
                            gps_s,
                            receiver.latitude_deg,
                            receiver.longitude_deg,
                            look.azimuth_deg(reference)?,
                            look.elevation_deg,
                        )?,
                        Some(Err(_)) => return None,
                        None => 0.0,
                    };
                    let tropo_m = match meteorology {
                        Some(Ok((weather, mapping))) => {
                            weather.slant_with_mapping(receiver, look.elevation_deg, mapping)?.applied_m()
                        }
                        Some(Err(_)) => return None,
                        None => 0.0,
                    };
                    let offset_from_reference_m =
                        range.corrected_pseudorange_m? - distance - iono_m - tropo_m;
                    offset_from_reference_m.is_finite().then_some((
                        offset_from_reference_m,
                        look.elevation_deg,
                        range.ionosphere_free_pair,
                        [range.cn0_db_hz, range.secondary_cn0_db_hz],
                        range.id.as_str(),
                    ))
                })
                .collect();
            // Use the other three or more signals for the clock. A single
            // outlier cannot define its own nuisance clock correction.
            if rows.len() < 4 {
                continue;
            }
            for (i, &(offset, elevation, signal, cn0, satellite)) in rows.iter().enumerate() {
                let Some(bin) = self
                    .config
                    .bins
                    .iter()
                    .position(|bin| bin.includes(system, elevation, signal, cn0))
                else {
                    continue;
                };
                let mut other: Vec<_> = rows
                    .iter()
                    .enumerate()
                    .filter_map(|(j, row)| (i != j).then_some(row.0))
                    .collect();
                other.sort_unstable_by(f64::total_cmp);
                let clock = 0.5 * (other[(other.len() - 1) / 2] + other[other.len() / 2]);
                self.add_sample(bin, index, offset - clock, satellite, fix);
            }
        }
    }

    fn add_sample(&mut self, bin: usize, epoch: usize, error_m: f64, satellite: &str, fix: &Fix) {
        let acc = &mut self.bins[bin];
        if self
            .config
            .max_abs_reference_residual_m
            .is_some_and(|limit| error_m.abs() > limit)
        {
            acc.rejected_samples += 1;
            if acc
                .largest_rejected_residual
                .as_ref()
                .map_or(true, |largest| {
                    error_m.abs() > largest.signed_reference_residual_m.abs()
                })
            {
                acc.largest_rejected_residual = Some(RejectedResidual {
                    satellite: satellite.to_owned(),
                    observation_gps_seconds: fix.gps_seconds,
                    observation_gps_picoseconds: fix.gps_picoseconds,
                    signed_reference_residual_m: error_m,
                });
            }
            return;
        }
        acc.samples += 1;
        if acc.last_epoch != Some(epoch) {
            acc.epochs += 1;
            acc.last_epoch = Some(epoch);
        }
        acc.squared_m += error_m.powi(2);
    }

    pub(super) fn finish(
        self,
        observation: &str,
        training_gps_seconds: Option<[i64; 2]>,
    ) -> TrainingReport {
        let limit = self.config.max_abs_reference_residual_m;
        let bins: Vec<_> = self
            .config
            .bins
            .iter()
            .zip(self.bins)
            .map(|(&bounds, acc)| {
                let enough_samples = acc.samples >= self.config.minimum_samples
                    && acc.epochs >= self.config.minimum_epochs;
                let sigma_m = enough_samples
                    .then(|| (acc.squared_m / acc.samples as f64).sqrt())
                    .filter(|value| value.is_finite() && *value > 0.0);
                TrainingBin {
                    bounds,
                    samples: acc.samples,
                    epochs: acc.epochs,
                    sigma_m,
                    reason: sigma_m.is_none().then_some(if enough_samples {
                        "独立几何残差未给出正的有限尺度"
                    } else {
                        "该区间缺少足量的独立参考同历元选星样本"
                    }),
                    rejected_samples: limit.map(|_| acc.rejected_samples),
                    largest_rejected_residual: acc.largest_rejected_residual,
                }
            })
            .collect();
        let calibrated: Vec<_> = bins
            .iter()
            .filter_map(|bin| {
                Some(Bin {
                    bounds: bin.bounds,
                    sigma_m: bin.sigma_m?,
                })
            })
            .collect();
        let calibration = (!calibrated.is_empty()).then(|| Calibration {
            source: self.config.source.clone(),
            bins: calibrated,
            training_observation_sha256: crate::bits::sha256_hex(observation.as_bytes()),
            training_gps_seconds,
            max_abs_reference_residual_m: limit,
        });
        let (status, reason) = if calibration.is_some() {
            (
                "available",
                "已生成有足量参考样本的区间权重，待独立留出对照",
            )
        } else {
            ("unavailable", "没有区间达到标定要求")
        };
        TrainingReport {
            status,
            reason,
            method: "reference_range_rms_with_leave_one_out_constellation_clock",
            provenance: "fitted_nuisance",
            max_abs_reference_residual_m: limit,
            rejected_samples: limit
                .map(|_| bins.iter().filter_map(|bin| bin.rejected_samples).sum()),
            bins,
            calibration,
        }
    }
}

#[derive(Serialize)]
pub(super) struct Holdout {
    pub(super) status: &'static str,
    pub(super) reason: &'static str,
    provenance: &'static str,
    training_observation_sha256: Option<String>,
    evaluation_observation_sha256: Option<String>,
    total_epochs: usize,
    common_epochs: usize,
    equal_weight_fixes: Option<usize>,
    calibrated_fixes: Option<usize>,
    calibrated_weight_epochs: Option<usize>,
    equal_weight_p95_m: Option<[f64; 3]>,
    calibrated_p95_m: Option<[f64; 3]>,
    all_reference_errors: Option<HoldoutReferenceErrors>,
}

#[derive(Serialize)]
struct HoldoutReferenceErrors {
    equal_weight: PositionErrors,
    calibrated: PositionErrors,
}

impl Holdout {
    pub(super) fn new(model: &Calibration, input: &str, observed: &[Fix]) -> Self {
        let span = observed
            .first()
            .zip(observed.last())
            .map(|(first, last)| [first.gps_seconds, last.gps_seconds]);
        Self::for_span(model, input, observed.len(), span)
    }

    pub(super) fn for_span(
        model: &Calibration,
        input: &str,
        total_epochs: usize,
        span: Option<[i64; 2]>,
    ) -> Self {
        let training_observation_sha256 = model.training_observation_sha256.clone();
        let evaluation_observation_sha256 = crate::bits::sha256_hex(input.as_bytes());
        let (status, reason) = match (
            training_observation_sha256.as_deref(),
            model.training_gps_seconds,
        ) {
            (None, _) | (_, None) => (
                "unavailable",
                "标定表缺少训练录波摘要或时段，无法核对独立留出",
            ),
            (Some(training), Some([first, last]))
                if evaluation_observation_sha256
                    .as_ref()
                    .is_some_and(|hash| hash.eq_ignore_ascii_case(training))
                    || span.is_some_and(|[start, end]| start <= last && end >= first) =>
            {
                ("unavailable", "对照录波与训练录波相同或时段重叠")
            }
            (Some(_), Some(_)) if evaluation_observation_sha256.is_some() && span.is_some() => {
                ("pending", "已核对标定摘要与录波时段")
            }
            _ => ("unavailable", "缺少对照录波摘要或有效录波时段"),
        };
        Self {
            status,
            reason,
            provenance: "derived",
            training_observation_sha256,
            evaluation_observation_sha256,
            total_epochs,
            common_epochs: 0,
            equal_weight_fixes: None,
            calibrated_fixes: None,
            calibrated_weight_epochs: None,
            equal_weight_p95_m: None,
            calibrated_p95_m: None,
            all_reference_errors: None,
        }
    }

    pub(super) fn compare(&mut self, equal: &[Fix], weighted: &[Fix]) {
        let mut scores = HoldoutScores::default();
        for (equal, weighted) in equal.iter().zip(weighted) {
            scores.add(equal, weighted, true);
        }
        self.summarize(scores);
    }

    pub(super) fn summarize(&mut self, scores: HoldoutScores) {
        let HoldoutScores {
            fixes,
            applied,
            paired_errors: errors,
            all_errors: [equal, weighted],
        } = scores;
        self.equal_weight_fixes = Some(fixes[0]);
        self.calibrated_fixes = Some(fixes[1]);
        self.calibrated_weight_epochs = Some(applied);
        self.all_reference_errors = Some(HoldoutReferenceErrors {
            equal_weight: PositionErrors::from_samples(equal),
            calibrated: PositionErrors::from_samples(weighted),
        });
        self.common_epochs = errors[0].len();
        if self.common_epochs == 0 {
            self.status = "unavailable";
            self.reason = "没有同参考历元、同参与星且应用标定权重的对照位置";
            return;
        }
        let p95 = |values: &[[f64; 3]]| {
            std::array::from_fn(|axis| {
                let mut values: Vec<_> = values.iter().map(|row| row[axis]).collect();
                values.sort_unstable_by(f64::total_cmp);
                values[(95 * values.len()).div_ceil(100) - 1]
            })
        };
        self.equal_weight_p95_m = Some(p95(&errors[0]));
        self.calibrated_p95_m = Some(p95(&errors[1]));
        self.status = "available";
        self.reason = "已对比有独立参考且实际应用权重的共同历元";
    }
}

pub(super) fn used_geometry(
    fix: &Fix,
) -> impl Iterator<Item = (&str, Option<usize>, Option<bool>)> {
    fix.ranges.iter().filter(|range| range.used).map(|range| {
        (
            range.id.as_str(),
            range.nav_record_index,
            range.tropospheric_delay.map(|delay| delay.wet_m.is_some()),
        )
    })
}

#[derive(Default)]
pub(super) struct HoldoutScores {
    fixes: [usize; 2],
    applied: usize,
    paired_errors: [Vec<[f64; 3]>; 2],
    all_errors: [Vec<[f64; 3]>; 2],
}

impl HoldoutScores {
    pub(super) fn add(&mut self, equal: &Fix, weighted: &Fix, score_allowed: bool) {
        for (index, fix) in [equal, weighted].into_iter().enumerate() {
            if fix.position_ecef_m.is_some() {
                self.fixes[index] += 1;
                self.all_errors[index].extend(fix.reference_error.as_ref().map(error_components));
            }
        }
        let applied = weighted.position_ecef_m.is_some()
            && weighted
                .ranges
                .iter()
                .any(|range| range.used && range.code_sigma_m.is_some());
        self.applied += usize::from(applied);
        if !applied
            || !score_allowed
            || equal.gps_seconds != weighted.gps_seconds
            || equal.gps_picoseconds != weighted.gps_picoseconds
            || !used_geometry(equal).eq(used_geometry(weighted))
        {
            return;
        }
        if let Some((e, w)) = equal
            .reference_error
            .as_ref()
            .zip(weighted.reference_error.as_ref())
        {
            for (values, error) in self.paired_errors.iter_mut().zip([e, w]) {
                values.push([error.horizontal_m, error.up_m.abs(), error.spatial_m]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn requires_the_exact_pair_and_both_carrier_to_noise_intervals() {
        let single =
            json!({"system":"GPS", "elevation_deg":[0,90], "cn0_db_hz":[30,60], "sigma_m":2});
        let dual = |secondary, pair| {
            json!({
                "system":"GPS", "elevation_deg":[0,90], "cn0_db_hz":[30,60],
                "ionosphere_free_pair":pair, "secondary_cn0_db_hz":secondary, "sigma_m":4
            })
        };
        let calibration = |bins| {
            serde_json::from_value::<Calibration>(json!({
                "source":"schema fixture", "bins":bins
            }))
            .unwrap()
        };
        let bins = vec![single, dual([20, 30], "C1W/C2W"), dual([30, 45], "C1W/C2W")];
        let model = calibration(bins.clone());
        assert!(model.valid());
        let lookup = |pair, cn0| model.sigma(System::Gps, 90.0, pair, cn0);
        assert_eq!(lookup(None, [Some(43.0), None]), Some(2.0));
        assert_eq!(
            lookup(Some(DualSignal::GpsW), [Some(43.0), Some(30.0)]),
            Some(4.0)
        );
        assert_eq!(lookup(Some(DualSignal::GpsW), [Some(43.0), None]), None);
        assert_eq!(
            lookup(Some(DualSignal::GpsP), [Some(43.0), Some(27.0)]),
            None
        );
        assert_eq!(
            lookup(Some(DualSignal::GpsW), [Some(43.0), Some(45.0)]),
            None
        );
        assert!(!calibration(vec![bins[1].clone(), dual([25, 35], "C1W/C2W")]).valid());
        assert!(!calibration(vec![dual([20, 30], "C2I/C6I")]).valid());
        let mut missing_secondary = bins[1].clone();
        missing_secondary
            .as_object_mut()
            .unwrap()
            .remove("secondary_cn0_db_hz");
        assert!(!calibration(vec![missing_secondary]).valid());
    }
}
