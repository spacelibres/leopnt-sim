//! Matched single-frequency and first-order ionosphere-free code comparisons.
mod code_multipath;
mod smoothing;

use super::carrier_smoothing::{retained_observations, SmoothedRange, Solution};
use super::code_weights::{used_geometry, Calibration, Holdout, HoldoutScores, Trainer};
use super::{
    observations, rinex, solve_code_epoch, CodePolicy, ElevationFallback, NavIndex, Serialize,
    Meteorology, Vector,
};
use observations::DualSignal;
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
pub(super) enum Selection<'a> {
    Regular,
    PairedPrimary,
    IonosphereFree,
    SmoothedIonosphereFree(&'a BTreeMap<&'a str, &'a SmoothedRange>),
}

pub(super) struct SelectedCode {
    pub(super) primary_code: &'static str,
    pub(super) range_m: Option<f64>,
    pub(super) group_delay: GroupDelay,
}

#[derive(Clone, Copy)]
pub(super) enum GroupDelay {
    Legacy([f64; 2]),
    GpsCnav { l2c_weight: f64 },
}

pub(super) fn frequencies_hz(signal: DualSignal) -> [f64; 2] {
    // Nominal frequencies for the exact signal pair (RINEX 4.02, Tables 10 and 15).
    match signal {
        DualSignal::GpsW | DualSignal::GpsP | DualSignal::GpsY
        | DualSignal::GpsL2cM | DualSignal::GpsL2cL | DualSignal::GpsL2cCombined => {
            [1_575_420_000.0, 1_227_600_000.0]
        }
        DualSignal::BdsI => [1_561_098_000.0, 1_268_520_000.0],
        DualSignal::BdsB2i => [1_561_098_000.0, 1_207_140_000.0],
    }
}

fn coefficients(signal: DualSignal) -> [f64; 2] {
    let [first, second] = frequencies_hz(signal);
    let ratio = second / first;
    let secondary = -ratio.powi(2) / (1.0 - ratio.powi(2));
    [1.0 - secondary, secondary]
}

pub(super) fn combine(signal: DualSignal, [primary, secondary]: [f64; 2]) -> f64 {
    primary + coefficients(signal)[1] * (secondary - primary)
}

impl Selection<'_> {
    pub(super) fn is_ionosphere_free(self) -> bool {
        matches!(self, Self::IonosphereFree | Self::SmoothedIonosphereFree(_))
    }

    pub(super) fn pick(
        self,
        observation: &observations::RecordedObservation,
    ) -> Option<SelectedCode> {
        if matches!(self, Self::Regular) {
            return Some(SelectedCode {
                primary_code: observation.code,
                range_m: observation.pseudorange_m,
                group_delay: GroupDelay::Legacy([1.0, 0.0]),
            });
        }
        let pair = observation.dual_code?;
        let (range, group_delay) = if self.is_ionosphere_free() {
            // GPS LNAV time is already referred to the P(Y) ionosphere-free pair.
            // BDS legacy time is referred to B3I. B1I and B2I carry TGD1 and TGD2.
            let delay = match pair.signal {
                DualSignal::GpsW | DualSignal::GpsP | DualSignal::GpsY => GroupDelay::Legacy([0.0, 0.0]),
                DualSignal::GpsL2cM | DualSignal::GpsL2cL | DualSignal::GpsL2cCombined => {
                    GroupDelay::GpsCnav { l2c_weight: coefficients(pair.signal)[1] }
                }
                DualSignal::BdsI => GroupDelay::Legacy([coefficients(pair.signal)[0], 0.0]),
                DualSignal::BdsB2i => GroupDelay::Legacy(coefficients(pair.signal)),
            };
            let smoothed = match self {
                Self::SmoothedIonosphereFree(ranges) => {
                    ranges.get(observation.id.as_str()).map(|range| range.pseudorange_m)
                }
                _ => None,
            };
            (
                smoothed.unwrap_or_else(|| combine(pair.signal, pair.pseudoranges_m)),
                delay,
            )
        } else {
            let delay = if pair.signal.uses_gps_cnav() {
                GroupDelay::GpsCnav { l2c_weight: 0.0 }
            } else {
                GroupDelay::Legacy([1.0, 0.0])
            };
            (pair.pseudoranges_m[0], delay)
        };
        Some(SelectedCode {
            primary_code: pair.signal.codes()[0],
            range_m: (range.is_finite() && range > 0.0).then_some(range),
            group_delay,
        })
    }
}

#[derive(Default)]
pub(super) struct Accumulator<'a> {
    collect_comparison: bool,
    minimum_elevation_deg: Option<f64>,
    fallback_elevation_deg: Option<f64>,
    code_residual_limit_m: Option<f64>,
    code_double_exclusion: bool,
    phase_doppler: code_multipath::DopplerPolicy,
    total_epochs: usize,
    available_epochs: [usize; 2],
    same_geometry_epochs: usize,
    rows: Vec<EpochComparison>,
    errors: [Vec<[f64; 3]>; 2],
    weights: Option<WeightComparison<'a>>,
    applied_weights: Option<WeightComparison<'a>>,
    smoother: Option<smoothing::Trial>,
    observation_sha256: Option<&'a str>,
}

struct WeightComparison<'a> {
    calibration: &'a Calibration,
    holdout: Holdout,
    scores: HoldoutScores,
}

#[derive(Serialize)]
struct AppliedWeights {
    calibration_source: String,
    available_epochs: usize,
    weighted_epochs: usize,
    equal_weight_fallback_epochs: usize,
    independent_comparison: Holdout,
}

#[derive(Serialize)]
struct CalibratedFix {
    position: Solution,
    weights_applied: bool,
    weights_reason: Option<&'static str>,
}

impl Comparison {
    pub(super) fn remap_observations(
        &mut self,
        lineage: &super::rinex_origin::Mapping,
    ) -> Result<(), &'static str> {
        for row in &mut self.rows {
            lineage.remap(&mut row.ionosphere_free_fix.rinex_observations)?;
            if let Some(calibrated) = &mut row.ionosphere_free_calibrated_fix {
                lineage.remap(&mut calibrated.position.rinex_observations)?;
            }
            if let Some(smoothed) = &mut row.ionosphere_free_smoothed_fix {
                lineage.remap(&mut smoothed.rinex_observations)?;
            }
        }
        Ok(())
    }
}

#[derive(Serialize)]
pub(super) struct Comparison {
    status: &'static str,
    reason: &'static str,
    provenance: &'static str,
    reference_p95_order: [&'static str; 3],
    total_epochs: usize,
    paired_code_epochs: usize,
    mono_available_epochs: usize,
    ionosphere_free_available_epochs: usize,
    same_geometry_epochs: usize,
    common_reference_epochs: usize,
    mono_reference_p95_m: Option<[f64; 3]>,
    ionosphere_free_reference_p95_m: Option<[f64; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ionosphere_free_weight_holdout: Option<Holdout>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ionosphere_free_applied_weights: Option<AppliedWeights>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ionosphere_free_carrier_smoothing: Option<smoothing::Summary>,
    code_multipath: code_multipath::Summary,
    rows: Vec<EpochComparison>,
}

#[derive(Serialize)]
struct EpochComparison {
    gps_seconds: i64,
    gps_picoseconds: u64,
    mono_fix_status: &'static str,
    mono_fix_reason: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    mono_elevation_fallback: Option<ElevationFallback>,
    ionosphere_free_fix_status: &'static str,
    ionosphere_free_fix_reason: &'static str,
    ionosphere_free_fix: Solution,
    scored: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    ionosphere_free_calibrated_fix: Option<CalibratedFix>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ionosphere_free_smoothed_fix: Option<Solution>,
    pairs: Vec<Pair>,
}

#[derive(Serialize)]
struct Pair {
    satellite: String,
    #[serde(skip)]
    signal: DualSignal,
    codes: [&'static str; 2],
    observed_cn0_db_hz: [Option<f64>; 2],
    observed_pseudoranges_m: [f64; 2],
    observed_phase: [Option<observations::CarrierPhase>; 2],
    observed_doppler_hz: [Option<f64>; 2],
    code_multipath_change: code_multipath::Change,
    combination_coefficients: [f64; 2],
    equal_independent_noise_gain: f64,
    raw_ionosphere_free_m: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    smoothed_ionosphere_free: Option<SmoothedRange>,
    #[serde(skip_serializing_if = "Option::is_none")]
    smoothing_startup_check: Option<smoothing::StartupDecision>,
    #[serde(skip_serializing_if = "Option::is_none")]
    smoothing_code_screen: Option<smoothing::CodeScreenDecision>,
    mono_group_delay_s: Option<f64>,
    ionosphere_free_group_delay_s: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    mono_gps_cnav: Option<super::GpsCnavEvidence>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ionosphere_free_gps_cnav: Option<super::GpsCnavEvidence>,
    mono_used: bool,
    ionosphere_free_used: bool,
    mono_reason: Option<&'static str>,
    ionosphere_free_reason: Option<&'static str>,
}

type Models = [Option<Result<rinex::BroadcastIonosphere, &'static str>>; 2];

impl<'a> Accumulator<'a> {
    pub(super) fn new(
        collect_comparison: bool,
        phase_doppler_limit_m: Option<f64>,
        screen_common_mode: bool,
        observation_sha256: Option<&'a str>,
        minimum_elevation_deg: Option<f64>,
        fallback_elevation_deg: Option<f64>,
        code_residual_limit_m: Option<f64>,
        code_double_exclusion: bool,
    ) -> Self {
        Self {
            collect_comparison,
            minimum_elevation_deg,
            fallback_elevation_deg,
            code_residual_limit_m,
            code_double_exclusion,
            observation_sha256,
            phase_doppler: code_multipath::DopplerPolicy {
                limit_m: phase_doppler_limit_m,
                screen_common_mode,
            },
            ..Self::default()
        }
    }

    pub(super) fn use_holdout(&mut self, calibration: &'a Calibration, mut holdout: Holdout) {
        if !calibration.has_dual_bins() {
            holdout.status = "unavailable";
            holdout.reason = "标定表缺少双频组合权重分箱";
        }
        self.weights = Some(WeightComparison {
            calibration,
            holdout,
            scores: HoldoutScores::default(),
        });
    }

    pub(super) fn enable_smoothing(
        &mut self,
        window_s: f64,
        startup_limit_m: Option<f64>,
        code_screen_limit_m: Option<f64>,
    ) {
        self.smoother = Some(smoothing::Trial::new(window_s, startup_limit_m, code_screen_limit_m));
    }

    pub(super) fn apply_weights(&mut self, calibration: &'a Calibration, holdout: Holdout) {
        self.applied_weights = Some(WeightComparison {
            calibration,
            holdout,
            scores: HoldoutScores::default(),
        });
    }

    pub(super) fn add_epoch(
        &mut self,
        index: usize,
        source: &observations::ObservationFile,
        nav: &NavIndex,
        seed: Option<Vector>,
        reference: Option<Vector>,
        models: Models,
        weather: Meteorology<'_>,
        training: Option<&mut Trainer<'_>>,
    ) {
        let epoch = &source.epochs[index];
        self.total_epochs += 1;
        if !epoch
            .observations
            .iter()
            .any(|observation| observation.dual_code.is_some())
        {
            if let Some(smoother) = &mut self.smoother {
                smoother.reset();
            }
            return;
        }
        let geometry_policy = CodePolicy {
            minimum_elevation_deg: self.minimum_elevation_deg,
            ..CodePolicy::default()
        };
        let position_policy = Some(CodePolicy {
            metric_limit: self.code_residual_limit_m,
            fallback_elevation_deg: self.fallback_elevation_deg,
            double_exclusion: self.code_double_exclusion,
            ..geometry_policy
        });
        let mut dual = solve_code_epoch(
            epoch,
            source,
            nav,
            seed,
            reference,
            [None; 2],
            weather,
            position_policy,
            Selection::IonosphereFree,
        );
        if let (Some(trainer), Some(reference)) = (training, reference) {
            trainer.add_epoch(index, &dual, reference, [None; 2], weather);
        }
        if !self.collect_comparison {
            return;
        }
        let mono = solve_code_epoch(
            epoch,
            source,
            nav,
            seed,
            reference,
            models,
            weather,
            position_policy,
            Selection::PairedPrimary,
        );
        let weather_supported = |fix: &super::Fix| {
            weather.is_none()
                || fix
                    .troposphere
                    .as_ref()
                    .is_some_and(|value| value.hydrostatic_satellites > 0)
        };
        let ionosphere_free_calibrated_fix = self.applied_weights.as_mut().map(|weights| {
            let mut calibrated = solve_code_epoch(
                epoch,
                source,
                nav,
                seed,
                reference,
                [None; 2],
                weather,
                position_policy.map(|policy| CodePolicy {
                    calibration: Some(weights.calibration),
                    ..policy
                }),
                Selection::IonosphereFree,
            );
            if weights.holdout.status == "pending" {
                weights.scores.add(&dual, &calibrated, weather_supported(&dual));
            }
            if calibrated.position_ecef_m.is_some() {
                calibrated.rinex_observations = retained_observations(
                    self.observation_sha256,
                    index,
                    calibrated.ranges.iter().filter(|range| range.used).map(|range| (range.id.as_str(), None)),
                );
            }
            CalibratedFix {
                weights_applied: calibrated.position_ecef_m.is_some()
                    && calibrated.ranges.iter().any(|range| range.used && range.code_sigma_m.is_some()),
                weights_reason: calibrated.code_weight_status,
                position: Solution::from_code_fix(calibrated, 0),
            }
        });
        if let Some(weights) = self
            .weights
            .as_mut()
            .filter(|weights| weights.holdout.status == "pending")
        {
            // A weights holdout isolates the weights. Run its equal-weight
            // baseline without residual exclusion when the position uses it.
            let unfiltered = self.code_residual_limit_m.map(|_| {
                solve_code_epoch(
                    epoch,
                    source,
                    nav,
                    seed,
                    reference,
                    [None; 2],
                    weather,
                    Some(geometry_policy),
                    Selection::IonosphereFree,
                )
            });
            let equal_weight = unfiltered.as_ref().unwrap_or(&dual);
            let weighted = solve_code_epoch(
                epoch,
                source,
                nav,
                seed,
                reference,
                [None; 2],
                weather,
                Some(CodePolicy {
                    calibration: Some(weights.calibration),
                    ..geometry_policy
                }),
                Selection::IonosphereFree,
            );
            weights.scores.add(equal_weight, &weighted, weather_supported(equal_weight));
        }
        for (i, fix) in [&mono, &dual].into_iter().enumerate() {
            self.available_epochs[i] += usize::from(fix.position_ecef_m.is_some());
        }
        let matched = mono.position_ecef_m.is_some()
            && dual.position_ecef_m.is_some()
            && used_geometry(&mono).eq(used_geometry(&dual));
        self.same_geometry_epochs += usize::from(matched);
        let atmosphere_supported = [
            (
                models[0].is_some(),
                mono.used_counts[0],
                mono.gps_ionosphere.as_ref(),
            ),
            (
                models[1].is_some(),
                mono.used_counts[1],
                mono.bds_ionosphere.as_ref(),
            ),
        ]
        .into_iter()
        .all(|(requested, count, summary)| {
            !requested || count == 0 || summary.is_some_and(|value| value.applied_satellites > 0)
        }) && (weather.is_none()
            || mono
                .troposphere
                .as_ref()
                .is_some_and(|value| value.hydrostatic_satellites > 0));
        let scored = matched
            && atmosphere_supported
            && mono.reference_error.is_some()
            && dual.reference_error.is_some();
        if scored {
            for (errors, fix) in self.errors.iter_mut().zip([&mono, &dual]) {
                if let Some(error) = &fix.reference_error {
                    errors.push([error.horizontal_m, error.up_m.abs(), error.spatial_m]);
                }
            }
        }
        let previous = index.checked_sub(1).map(|index| &source.epochs[index]);
        let arc = code_multipath::Arc::new(
            epoch,
            previous,
            source.continuity_interval_s(),
            self.phase_doppler,
        );
        let mut pairs: Vec<_> = epoch
            .observations
            .iter()
            .filter_map(|observation| observation.dual_code.map(|pair| (observation, pair)))
            .zip(mono.ranges.iter().zip(&dual.ranges))
            .map(|((observation, pair), (mono, dual))| {
                let coefficients = coefficients(pair.signal);
                let raw = combine(pair.signal, pair.pseudoranges_m);
                Pair {
                    satellite: observation.id.clone(),
                    signal: pair.signal,
                    codes: pair.signal.codes(),
                    observed_cn0_db_hz: pair.cn0_db_hz,
                    observed_pseudoranges_m: pair.pseudoranges_m,
                    observed_phase: pair.carrier_phase,
                    observed_doppler_hz: pair.doppler_hz,
                    code_multipath_change: arc.change(&observation.id),
                    combination_coefficients: coefficients,
                    equal_independent_noise_gain: coefficients[0].hypot(coefficients[1]),
                    raw_ionosphere_free_m: (raw.is_finite() && raw > 0.0).then_some(raw),
                    smoothed_ionosphere_free: None,
                    smoothing_startup_check: None,
                    smoothing_code_screen: None,
                    mono_group_delay_s: mono.code_group_delay_s,
                    ionosphere_free_group_delay_s: dual.code_group_delay_s,
                    mono_gps_cnav: mono.gps_cnav_evidence,
                    ionosphere_free_gps_cnav: dual.gps_cnav_evidence,
                    mono_used: mono.used,
                    ionosphere_free_used: dual.used,
                    mono_reason: mono.reason,
                    ionosphere_free_reason: dual.reason,
                }
            })
            .collect();
        let ionosphere_free_smoothed_fix = self.smoother.as_mut().map(|smoother| {
            smoother.prepare(epoch, index, &mut pairs);
            let smoothed: BTreeMap<_, _> = pairs
                .iter()
                .filter_map(|pair| {
                    Some((
                        pair.satellite.as_str(),
                        pair.smoothed_ionosphere_free.as_ref()?,
                    ))
                })
                .collect();
            if smoothed.is_empty() {
                return Solution::without_history();
            }
            let mut solution = solve_code_epoch(
                epoch,
                source,
                nav,
                dual.position_ecef_m,
                reference,
                [None; 2],
                weather,
                position_policy,
                Selection::SmoothedIonosphereFree(&smoothed),
            );
            let used_smoothed = solution
                .ranges
                .iter()
                .filter(|range| range.used && smoothed.contains_key(range.id.as_str()))
                .count();
            smoother.record(&dual, &solution, used_smoothed, weather_supported(&dual));
            if solution.position_ecef_m.is_some() {
                if used_smoothed == 0 {
                    return Solution::without_history();
                }
                solution.rinex_observations = retained_observations(
                    self.observation_sha256,
                    index,
                    solution.ranges.iter().filter(|range| range.used).map(|range| {
                        (range.id.as_str(), smoothed.get(range.id.as_str()).copied())
                    }),
                );
            }
            Solution::from_code_fix(solution, used_smoothed)
        });
        if dual.position_ecef_m.is_some() {
            dual.rinex_observations = retained_observations(
                self.observation_sha256,
                index,
                dual.ranges.iter().filter(|range| range.used).map(|range| (range.id.as_str(), None)),
            );
        }
        self.rows.push(EpochComparison {
            gps_seconds: epoch.gps_seconds,
            gps_picoseconds: epoch.gps_picoseconds,
            mono_fix_status: mono.status,
            mono_fix_reason: mono.reason,
            mono_elevation_fallback: mono.elevation_fallback,
            ionosphere_free_fix_status: dual.status,
            ionosphere_free_fix_reason: dual.reason,
            ionosphere_free_fix: Solution::from_code_fix(dual, 0),
            scored,
            ionosphere_free_calibrated_fix,
            ionosphere_free_smoothed_fix,
            pairs,
        });
    }

    pub(super) fn finish(self) -> Comparison {
        let n = self.errors[0].len();
        let reason = if self.rows.is_empty() {
            "缺少同星同历元的受支持双频码观测"
        } else if self.same_geometry_epochs == 0 {
            "缺少使用相同卫星及星历的双路位置"
        } else if n == 0 {
            "缺少匹配的独立参考或已应用的大气改正"
        } else {
            "已用相同卫星及星历和同历元独立参考评分"
        };
        Comparison {
            status: if n > 0 { "available" } else { "unavailable" },
            reason,
            provenance: "derived",
            reference_p95_order: ["horizontal", "vertical", "spatial"],
            total_epochs: self.total_epochs,
            paired_code_epochs: self.rows.len(),
            mono_available_epochs: self.available_epochs[0],
            ionosphere_free_available_epochs: self.available_epochs[1],
            same_geometry_epochs: self.same_geometry_epochs,
            common_reference_epochs: n,
            mono_reference_p95_m: p95(&self.errors[0]),
            ionosphere_free_reference_p95_m: p95(&self.errors[1]),
            ionosphere_free_weight_holdout: self.weights.map(|mut weights| {
                if weights.holdout.status == "pending" {
                    weights.holdout.summarize(weights.scores);
                }
                weights.holdout
            }),
            ionosphere_free_applied_weights: self.applied_weights.map(|mut weights| {
                if weights.holdout.status == "pending" {
                    weights.holdout.summarize(weights.scores);
                }
                let (available, weighted) = self.rows.iter()
                    .filter_map(|row| row.ionosphere_free_calibrated_fix.as_ref())
                    .filter(|fix| fix.position.available())
                    .fold((0, 0), |(total, weighted), fix| (total + 1, weighted + usize::from(fix.weights_applied)));
                AppliedWeights {
                    calibration_source: weights.calibration.source.clone(),
                    available_epochs: available,
                    weighted_epochs: weighted,
                    equal_weight_fallback_epochs: available - weighted,
                    independent_comparison: weights.holdout,
                }
            }),
            ionosphere_free_carrier_smoothing: self
                .smoother
                .map(|trial| trial.finish(self.total_epochs)),
            code_multipath: code_multipath::Summary::from_rows(&self.rows, self.phase_doppler),
            rows: self.rows,
        }
    }
}

fn p95(records: &[[f64; 3]]) -> Option<[f64; 3]> {
    let count = records.len();
    (count > 0).then(|| {
        std::array::from_fn(|axis| {
            let mut values: Vec<_> = records.iter().map(|record| record[axis]).collect();
            values.sort_unstable_by(f64::total_cmp);
            values[(95 * count).div_ceil(100) - 1]
        })
    })
}
