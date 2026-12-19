//! Observable code-minus-carrier changes within continuous dual-frequency arcs.
use super::super::tdcp::phase_doppler_difference_m;
use super::{
    coefficients, frequencies_hz,
    observations::{interval_s, DualCode, DualSignal, RecordedEpoch},
    EpochComparison, Serialize,
};
use crate::simulation::gnss_broadcast::C;
use std::collections::BTreeMap;

pub(super) struct Arc<'a> {
    changes: Result<AdjacentChanges<'a>, &'static str>,
    doppler: DopplerPolicy,
}

struct AdjacentChanges<'a> {
    interval_s: f64,
    by_satellite: BTreeMap<&'a str, Result<PhaseChanges, &'static str>>,
}

#[derive(Clone, Copy, Default)]
pub(super) struct DopplerPolicy {
    pub(super) limit_m: Option<f64>,
    pub(super) screen_common_mode: bool,
}

#[derive(Serialize)]
pub(super) struct Change {
    status: &'static str,
    reason: &'static str,
    interval_s: Option<f64>,
    delta_mp_m: Option<[f64; 2]>,
    geometry_free_phase_change_m: Option<f64>,
    phase_doppler_difference_m: [Option<f64>; 2],
    doppler_screening: Option<DopplerScreening>,
    #[serde(skip_serializing_if = "Option::is_none")]
    phase_doppler_common_mode: Option<CommonModeFit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    phase_doppler_centered_m: Option<[f64; 2]>,
}

impl Change {
    pub(super) fn supports_smoothing(&self) -> bool {
        self.doppler_screening == Some(DopplerScreening::Passed) && self.delta_mp_m.is_some()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum DopplerScreening {
    Passed,
    OverLimit,
    MissingDoppler,
    CommonModeCodeUnconfirmed,
}

impl DopplerScreening {
    fn evaluate(differences: [Option<f64>; 2], limit_m: f64) -> Self {
        match differences {
            [Some(first), Some(second)] if first.abs().max(second.abs()) <= limit_m => Self::Passed,
            [Some(_), Some(_)] => Self::OverLimit,
            _ => Self::MissingDoppler,
        }
    }

    fn refusal(self) -> Option<&'static str> {
        match self {
            Self::Passed => None,
            Self::OverLimit => Some("载波相位变化与同信号多普勒积分的差超限"),
            Self::MissingDoppler => Some("缺少两路信号在两端均有效的多普勒观测"),
            Self::CommonModeCodeUnconfirmed => {
                Some("多星相位闭合差出现共模变化，缺少同样充分的码与相位连续性佐证")
            }
        }
    }
}

impl<'a> Arc<'a> {
    pub(super) fn new(
        current: &'a RecordedEpoch,
        previous: Option<&RecordedEpoch>,
        declared_interval_s: Option<f64>,
        doppler: DopplerPolicy,
    ) -> Self {
        let changes = || {
            if current.phase_break_before {
                return Err("当前历元前有 RINEX 相位中断事件");
            }
            let previous = previous.ok_or("无相邻的上一观测历元")?;
            let nominal = declared_interval_s.ok_or("RINEX 未声明采样间隔")?;
            let interval = interval_s(previous, current);
            if interval <= 0.0 || interval / nominal > 1.5 {
                return Err("相邻历元间隔超出连续相位范围");
            }
            let previous_pairs: BTreeMap<_, _> = previous
                .observations
                .iter()
                .filter_map(|row| Some((row.id.as_str(), row.dual_code?)))
                .collect();
            let by_satellite = current
                .observations
                .iter()
                .filter_map(|row| {
                    let current = row.dual_code?;
                    let result = previous_pairs
                        .get(row.id.as_str())
                        .ok_or("上一观测历元缺少同星双频码")
                        .and_then(|&previous| change_from_pairs(previous, current, interval));
                    Some((row.id.as_str(), result))
                })
                .collect();
            Ok(AdjacentChanges {
                interval_s: interval,
                by_satellite,
            })
        };
        Self {
            changes: changes(),
            doppler,
        }
    }

    pub(super) fn change(&self, satellite: &str) -> Change {
        let values = (|| {
            let changes = self.changes.as_ref().map_err(|&reason| reason)?;
            let current = changes
                .by_satellite
                .get(satellite)
                .ok_or("当前历元缺少同星双频码")?;
            let current = current.as_ref().map_err(|&reason| reason)?;
            Ok((changes, current))
        })();
        match values {
            Ok((changes, values)) => {
                let phase_doppler_common_mode = self.doppler.limit_m.and_then(|limit| {
                    if !self.doppler.screen_common_mode || values.complete_doppler().is_none() {
                        return None;
                    }
                    let others = changes.by_satellite.iter().filter_map(|(&id, sample)| {
                        let sample = sample.as_ref().ok()?;
                        (id != satellite && sample.signal == values.signal).then_some(sample)
                    });
                    estimate_common_mode(others, limit)
                });
                let phase_doppler_centered_m = phase_doppler_common_mode
                    .as_ref()
                    .filter(|fit| fit.code_confirmed())
                    .zip(values.complete_doppler())
                    .map(|(fit, raw)| raw.map(|difference| difference - fit.offset_m));
                let doppler_screening = self.doppler.limit_m.map(|limit| {
                    if phase_doppler_common_mode
                        .as_ref()
                        .is_some_and(|fit| !fit.code_confirmed())
                    {
                        return DopplerScreening::CommonModeCodeUnconfirmed;
                    }
                    let differences = phase_doppler_centered_m
                        .map_or(values.doppler_difference_m, |centered| centered.map(Some));
                    DopplerScreening::evaluate(differences, limit)
                });
                let refusal = doppler_screening.and_then(DopplerScreening::refusal);
                Change {
                    status: if refusal.is_some() {
                        "unavailable"
                    } else {
                        "available"
                    },
                    reason: refusal.unwrap_or("已计算同星同信号在相邻历元间的双频码与载波组合变化"),
                    interval_s: Some(changes.interval_s),
                    delta_mp_m: refusal.is_none().then_some(values.delta_mp_m),
                    geometry_free_phase_change_m: Some(values.geometry_free_m),
                    phase_doppler_difference_m: values.doppler_difference_m,
                    doppler_screening,
                    phase_doppler_common_mode,
                    phase_doppler_centered_m,
                }
            }
            Err(reason) => Change {
                status: "unavailable",
                reason,
                interval_s: None,
                delta_mp_m: None,
                geometry_free_phase_change_m: None,
                phase_doppler_difference_m: [None; 2],
                doppler_screening: None,
                phase_doppler_common_mode: None,
                phase_doppler_centered_m: None,
            },
        }
    }
}

struct PhaseChanges {
    signal: DualSignal,
    delta_mp_m: [f64; 2],
    geometry_free_m: f64,
    doppler_difference_m: [Option<f64>; 2],
}

impl PhaseChanges {
    fn complete_doppler(&self) -> Option<[f64; 2]> {
        let [first, second] = self.doppler_difference_m;
        Some([first?, second?])
    }
}

#[derive(Serialize)]
struct CommonModeFit {
    provenance: &'static str,
    offset_m: f64,
    eligible_satellites: usize,
    phase_witnesses: usize,
    code_witnesses: usize,
}

fn has_witness_quorum(witnesses: usize, eligible: usize) -> bool {
    // Require three distinct other satellites as well as a strict majority.
    witnesses >= 3 && witnesses > eligible / 2
}

impl CommonModeFit {
    fn code_confirmed(&self) -> bool {
        has_witness_quorum(self.code_witnesses, self.eligible_satellites)
    }
}

fn estimate_common_mode<'a>(
    other_satellites: impl Iterator<Item = &'a PhaseChanges>,
    limit_m: f64,
) -> Option<CommonModeFit> {
    let samples: Vec<_> = other_satellites
        .filter_map(|sample| Some((sample.complete_doppler()?, sample.delta_mp_m)))
        .collect();
    let eligible_satellites = samples.len();
    if eligible_satellites < 3 {
        return None;
    }
    let mut midpoints: Vec<_> = samples
        .iter()
        .map(|([first, second], _)| 0.5 * first + 0.5 * second)
        .collect();
    midpoints.sort_unstable_by(f64::total_cmp);
    let offset_m =
        0.5 * midpoints[(eligible_satellites - 1) / 2] + 0.5 * midpoints[eligible_satellites / 2];
    if offset_m.abs() <= limit_m {
        return None;
    }
    let mut phase_witnesses = 0;
    let mut code_witnesses = 0;
    for (differences, delta_mp) in samples {
        if differences
            .iter()
            .all(|difference| (difference - offset_m).abs() <= limit_m)
        {
            phase_witnesses += 1;
            code_witnesses += usize::from(delta_mp.iter().all(|change| change.abs() <= limit_m));
        }
    }
    has_witness_quorum(phase_witnesses, eligible_satellites).then_some(CommonModeFit {
        provenance: "fitted_nuisance",
        offset_m,
        eligible_satellites,
        phase_witnesses,
        code_witnesses,
    })
}

fn change_from_pairs(
    previous: DualCode,
    current: DualCode,
    interval_s: f64,
) -> Result<PhaseChanges, &'static str> {
    if previous.signal != current.signal {
        return Err("相邻历元使用的码和载波信号组合改变");
    }
    let ([Some(old_1), Some(old_2)], [Some(new_1), Some(new_2)]) =
        (previous.carrier_phase, current.carrier_phase)
    else {
        return Err("相邻历元缺少与两路码配对的载波相位");
    };
    if [old_1, old_2]
        .iter()
        .any(|phase| phase.loss_of_lock_indicator.unwrap_or(0) & 2 != 0)
        || [new_1, new_2]
            .iter()
            .any(|phase| phase.loss_of_lock_indicator.unwrap_or(0) & 3 != 0)
    {
        return Err("载波存在失锁或半周标志");
    }
    let wavelengths = frequencies_hz(current.signal).map(|frequency| C / frequency);
    let delta_cycles = [new_1.cycles - old_1.cycles, new_2.cycles - old_2.cycles];
    let delta_phase = [
        delta_cycles[0] * wavelengths[0],
        delta_cycles[1] * wavelengths[1],
    ];
    let delta_geometry_free = delta_phase[0] - delta_phase[1];
    let secondary = coefficients(current.signal)[1];
    let factors = [2.0 * secondary, 2.0 * (secondary - 1.0)];
    let delta_mp = std::array::from_fn(|i| {
        current.pseudoranges_m[i] - previous.pseudoranges_m[i] - delta_phase[i]
            + factors[i] * delta_geometry_free
    });
    if delta_mp.iter().all(|value| value.is_finite()) && delta_geometry_free.is_finite() {
        let doppler_difference_m = std::array::from_fn(|i| {
            phase_doppler_difference_m(
                wavelengths[i],
                delta_cycles[i],
                [previous.doppler_hz[i], current.doppler_hz[i]],
                interval_s,
            )
        });
        Ok(PhaseChanges {
            signal: current.signal,
            delta_mp_m: delta_mp,
            geometry_free_m: delta_geometry_free,
            doppler_difference_m,
        })
    } else {
        Err("码与载波组合变化超出可计算范围")
    }
}

#[derive(Serialize)]
pub(super) struct Summary {
    status: &'static str,
    reason: &'static str,
    provenance: &'static str,
    paired_code_samples: usize,
    continuous_changes: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    doppler_screening: Option<DopplerSummary>,
    satellites: Vec<Satellite>,
}

#[derive(Serialize)]
struct DopplerSummary {
    limit_m: f64,
    passed: usize,
    over_limit: usize,
    missing_doppler: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    common_mode: Option<CommonModeSummary>,
}

#[derive(Default, Serialize)]
struct CommonModeSummary {
    passed_after_centering: usize,
    over_limit_after_centering: usize,
    code_continuity_unconfirmed: usize,
}

#[derive(Serialize)]
struct Satellite {
    satellite: String,
    codes: [&'static str; 2],
    changes: usize,
    rms_change_m: Option<[f64; 2]>,
}

impl Summary {
    pub(super) fn from_rows(rows: &[EpochComparison], doppler: DopplerPolicy) -> Self {
        let mut paired_code_samples = 0;
        let mut continuous_changes = 0;
        let mut doppler_screening = doppler.limit_m.map(|limit_m| DopplerSummary {
            limit_m,
            passed: 0,
            over_limit: 0,
            missing_doppler: 0,
            common_mode: doppler.screen_common_mode.then(CommonModeSummary::default),
        });
        let mut by_satellite = BTreeMap::new();
        for pair in rows.iter().flat_map(|row| &row.pairs) {
            paired_code_samples += 1;
            if let Some((summary, status)) = doppler_screening
                .as_mut()
                .zip(pair.code_multipath_change.doppler_screening)
            {
                match status {
                    DopplerScreening::Passed => summary.passed += 1,
                    DopplerScreening::OverLimit => summary.over_limit += 1,
                    DopplerScreening::MissingDoppler => summary.missing_doppler += 1,
                    DopplerScreening::CommonModeCodeUnconfirmed => {}
                }
                if let Some(common_mode) = summary.common_mode.as_mut().filter(|_| {
                    pair.code_multipath_change
                        .phase_doppler_common_mode
                        .is_some()
                }) {
                    match status {
                        DopplerScreening::Passed => common_mode.passed_after_centering += 1,
                        DopplerScreening::OverLimit => common_mode.over_limit_after_centering += 1,
                        DopplerScreening::MissingDoppler => {}
                        DopplerScreening::CommonModeCodeUnconfirmed => {
                            common_mode.code_continuity_unconfirmed += 1;
                        }
                    }
                }
            }
            let entry = by_satellite
                .entry((&pair.satellite, pair.codes))
                .or_insert((0, [0.0_f64; 2]));
            if let Some(delta) = pair.code_multipath_change.delta_mp_m {
                continuous_changes += 1;
                entry.0 += 1;
                for (norm, value) in entry.1.iter_mut().zip(delta) {
                    *norm = norm.hypot(value);
                }
            }
        }
        let satellites = by_satellite
            .into_iter()
            .map(|((satellite, codes), (changes, norms))| Satellite {
                satellite: satellite.clone(),
                codes,
                changes,
                rms_change_m: (changes > 0 && norms.iter().all(|value| value.is_finite()))
                    .then(|| norms.map(|norm| norm / (changes as f64).sqrt())),
            })
            .collect();
        Self {
            status: if continuous_changes > 0 {
                "available"
            } else {
                "unavailable"
            },
            reason: if continuous_changes > 0 {
                "已统计连续历元的码与载波组合变化"
            } else if doppler_screening.as_ref().is_some_and(|summary| {
                summary.over_limit > 0
                    || summary.missing_doppler > 0
                    || summary
                        .common_mode
                        .as_ref()
                        .is_some_and(|fit| fit.code_continuity_unconfirmed > 0)
            }) {
                "没有双频组合变化通过多普勒复核"
            } else {
                "缺少连续历元且同信号码与载波均可用的样本"
            },
            provenance: "derived",
            paired_code_samples,
            continuous_changes,
            doppler_screening,
            satellites,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::gnss_broadcast::observations::CarrierPhase;

    #[test]
    fn refuses_to_bridge_unknown_cadence_and_missing_epochs() {
        let header = |value, label| format!("{value:60}{label}\n");
        let input = header(
            "     3.05           O: OBSERVATION DATA G",
            "RINEX VERSION / TYPE",
        ) + &header("G    1 C1W", "SYS / # / OBS TYPES")
            + &header("", "END OF HEADER")
            + "> 2024 01 01 00 00 11.0000000  0  0\n"
            + "> 2024 01 01 00 00 12.0000000  0  0\n"
            + "> 2024 01 01 00 00 14.0000000  0  0\n";
        let file = super::super::observations::read(&input).unwrap();
        let [first, second, third] = &file.epochs[..] else {
            panic!("fixture has three epochs");
        };
        assert_eq!(
            Arc::new(second, Some(first), None, DopplerPolicy::default())
                .changes
                .err(),
            Some("RINEX 未声明采样间隔")
        );
        assert_eq!(
            Arc::new(third, Some(second), Some(1.0), DopplerPolicy::default())
                .changes
                .err(),
            Some("相邻历元间隔超出连续相位范围")
        );
        assert!(
            Arc::new(second, Some(first), Some(1.0), DopplerPolicy::default())
                .changes
                .is_ok()
        );
    }

    #[test]
    fn removes_geometry_dispersion_and_constant_bias_but_retains_changes_in_each_code() {
        for signal in [DualSignal::GpsW, DualSignal::BdsI, DualSignal::BdsB2i] {
            let [f1, f2] = frequencies_hz(signal);
            let gamma = (f1 / f2).powi(2);
            let sample = |distance: f64, iono: f64, noise_m: [f64; 2]| DualCode {
                signal,
                pseudoranges_m: [
                    distance + iono + 4.7 + noise_m[0],
                    distance + gamma * iono - 3.2 + noise_m[1],
                ],
                cn0_db_hz: [None; 2],
                doppler_hz: [None; 2],
                carrier_phase: [
                    Some(CarrierPhase {
                        cycles: (distance - iono) * f1 / C + 12_025.0,
                        loss_of_lock_indicator: Some(0),
                    }),
                    Some(CarrierPhase {
                        cycles: (distance - gamma * iono) * f2 / C - 19_317.0,
                        loss_of_lock_indicator: None,
                    }),
                ],
            };
            let previous = sample(22_003_577.0, 11.0, [0.0; 2]);
            let current = sample(22_013_992.4, 14.0, [-2.2, 6.7]);
            let changes = change_from_pairs(previous, current, 1.0).unwrap();
            let delta = changes.delta_mp_m;
            let phase = changes.geometry_free_m;
            assert!((delta[0] + 2.2).abs() < 1e-6, "{signal:?} {delta:?}");
            assert!((delta[1] - 6.7).abs() < 1e-6, "{signal:?} {delta:?}");
            assert!((phase - 3.0 * (gamma - 1.0)).abs() < 1e-6);
            let steady = sample(22_013_992.4, 14.0, [0.0; 2]);
            assert!(change_from_pairs(previous, steady, 1.0)
                .unwrap()
                .delta_mp_m
                .iter()
                .all(|value| value.abs() < 1e-6));
        }
    }

    #[test]
    fn requires_closure_on_both_links_and_checks_the_magnitude() {
        let check = |range| DopplerScreening::evaluate(range, 0.25);
        assert_eq!(check([Some(0.25), Some(-0.25)]), DopplerScreening::Passed);
        assert_eq!(check([Some(0.0), Some(-0.26)]), DopplerScreening::OverLimit);
        assert_eq!(check([None, Some(0.0)]), DopplerScreening::MissingDoppler);
    }

    #[test]
    fn common_mode_requires_other_satellites_and_separate_code_corroboration() {
        let sample = |signal, raw_m, mp_m| {
            Ok(PhaseChanges {
                signal,
                delta_mp_m: [mp_m; 2],
                geometry_free_m: 0.0,
                doppler_difference_m: raw_m,
            })
        };
        let stable = |signal| sample(signal, [Some(0.7); 2], 0.0);
        let by_satellite = BTreeMap::from([
            ("G13", stable(DualSignal::GpsW)),
            ("G03", stable(DualSignal::GpsW)),
            ("G07", stable(DualSignal::GpsW)),
            ("G11", stable(DualSignal::GpsP)),
            ("C15", stable(DualSignal::BdsI)),
        ]);
        let policy = DopplerPolicy {
            limit_m: Some(0.15),
            screen_common_mode: true,
        };
        let change = |by_satellite| {
            Arc {
                changes: Ok(AdjacentChanges {
                    interval_s: 1.0,
                    by_satellite,
                }),
                doppler: policy,
            }
            .change("G13")
        };
        let unsupported = change(by_satellite);
        assert_eq!(
            unsupported.doppler_screening,
            Some(DopplerScreening::OverLimit)
        );
        assert!(unsupported.phase_doppler_common_mode.is_none());

        let unconfirmed = change(BTreeMap::from([
            ("G13", stable(DualSignal::GpsW)),
            ("G03", stable(DualSignal::GpsW)),
            ("G07", stable(DualSignal::GpsW)),
            ("G11", sample(DualSignal::GpsW, [Some(0.7); 2], -0.7)),
        ]));
        assert_eq!(
            unconfirmed.doppler_screening,
            Some(DopplerScreening::CommonModeCodeUnconfirmed)
        );
        let fit = unconfirmed.phase_doppler_common_mode.unwrap();
        assert_eq!((fit.phase_witnesses, fit.code_witnesses), (3, 2));
        assert!(unconfirmed.delta_mp_m.is_none());
    }
}
