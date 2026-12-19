//! Independent, same-point position scoring for the modeled aiding covariance.
use super::{super::PositionInput, aiding::BRANCHES, gps_ns, json, Result, Value, Vector};
use crate::{
    navigation::inertial::{cholesky, position_covariance, solve, POSITION_95_THRESHOLD},
    simulation::numerics::{dot, sub},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

type Matrix3 = [[f64; 3]; 3];
pub(super) type Estimate = std::result::Result<(Vector, Matrix3), &'static str>;

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::simulation::gnss_ku::reference) struct Input {
    covariance_source: String,
    time_alignment_source: String,
    reference_point_alignment_source: String,
    independent_of_replay_inputs: bool,
    serial_lag: Option<Lag>,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Lag {
    interval_ns: u64,
    tolerance_ns: u64,
}

impl Lag {
    fn valid(self) -> bool {
        u128::from(self.tolerance_ns) * 2 < u128::from(self.interval_ns)
    }
}

struct Sample {
    position: Vector,
    covariance: std::result::Result<Matrix3, &'static str>,
}

struct Track {
    source: String,
    assumptions: Input,
    data: BTreeMap<u64, Sample>,
}

#[derive(Serialize)]
struct Score {
    position_error_ecef_m: Vector,
    standardized_error_ecef: Vector,
    normalized_squared_position_error: f64,
    inside_nominal_95_percent_ellipsoid: bool,
}

fn score(
    (position, modeled): (Vector, Matrix3),
    reference: &Sample,
) -> std::result::Result<Score, &'static str> {
    let modeled = position_covariance(modeled).ok_or("modeled_position_covariance_invalid")?;
    let reference_covariance = reference.covariance?;
    let difference_covariance = std::array::from_fn(|i| {
        std::array::from_fn(|j| modeled[i][j] + reference_covariance[i][j])
    });
    let lower = cholesky(difference_covariance).ok_or("combined_position_covariance_invalid")?;
    let error = sub(position, reference.position);
    let normalized_squared = dot(error, solve(&lower, error));
    let standardized = std::array::from_fn(|i| error[i] / difference_covariance[i][i].sqrt());
    if !normalized_squared.is_finite()
        || normalized_squared < 0.0
        || !standardized.iter().all(|value| value.is_finite())
    {
        return Err("normalized_position_error_unavailable");
    }
    Ok(Score {
        position_error_ecef_m: error,
        standardized_error_ecef: standardized,
        normalized_squared_position_error: normalized_squared,
        inside_nominal_95_percent_ellipsoid: normalized_squared <= POSITION_95_THRESHOLD,
    })
}

#[derive(Default)]
struct Correlation {
    count: usize,
    prior_mean: Vector,
    subsequent_mean: Vector,
    prior_spread: Vector,
    subsequent_spread: Vector,
    cross_spread: Vector,
}

impl Correlation {
    fn observe(&mut self, prior: Vector, subsequent: Vector) {
        self.count += 1;
        // Center each lagged sample series with the online covariance recurrence.
        for i in 0..3 {
            let a = prior[i] - self.prior_mean[i];
            let b = subsequent[i] - self.subsequent_mean[i];
            self.prior_mean[i] += a / self.count as f64;
            self.subsequent_mean[i] += b / self.count as f64;
            self.prior_spread[i] += a * (prior[i] - self.prior_mean[i]);
            self.subsequent_spread[i] += b * (subsequent[i] - self.subsequent_mean[i]);
            self.cross_spread[i] += a * (subsequent[i] - self.subsequent_mean[i]);
        }
    }

    fn report(&self) -> Value {
        let coefficients: [Option<f64>; 3] = std::array::from_fn(|i| {
            let prior = self.prior_spread[i];
            let subsequent = self.subsequent_spread[i];
            if self.count < 3
                || !prior.is_finite()
                || !subsequent.is_finite()
                || prior <= 0.0
                || subsequent <= 0.0
            {
                return None;
            }
            let value = self.cross_spread[i] / prior.sqrt() / subsequent.sqrt();
            value.is_finite().then(|| value.clamp(-1.0, 1.0))
        });
        json!({"paired_intervals":self.count,"pearson_standardized_error_ecef":coefficients,
            "reason":if self.count < 3 { Some("fewer_than_three_qualified_consecutive_intervals") }
                else if coefficients.iter().all(Option::is_none) {Some("lagged_error_variance_unavailable")}
                else {None}})
    }
}

#[derive(Default)]
struct Summary {
    count: usize,
    inside: usize,
    mean_normalized_squared_error: Option<f64>,
    last: Option<(u64, Vector)>,
    lag: Correlation,
}

impl Summary {
    fn observe(&mut self, interval: [u64; 2], score: &Score, lag: Option<Lag>) {
        self.count += 1;
        self.inside += usize::from(score.inside_nominal_95_percent_ellipsoid);
        let mean = self.mean_normalized_squared_error.unwrap_or(0.0);
        self.mean_normalized_squared_error =
            Some(mean + (score.normalized_squared_position_error - mean) / self.count as f64);
        let [start, end] = interval;
        if let Some((lag, (before, prior))) = lag.zip(self.last) {
            if before == start && (end - start).abs_diff(lag.interval_ns) <= lag.tolerance_ns {
                self.lag.observe(prior, score.standardized_error_ecef);
            }
        }
        self.last = Some((end, score.standardized_error_ecef));
    }

    fn report(&self, lag: Option<Lag>) -> Value {
        json!({"scored_endpoints":self.count,"inside_nominal_95_percent_ellipsoid":self.inside,
            "nominal_95_percent_coverage":(self.count > 0).then(|| self.inside as f64 / self.count as f64),
            "mean_normalized_squared_position_error":self.mean_normalized_squared_error,
            "serial_correlation":lag.map(|_| self.lag.report())})
    }
}

pub(super) struct Audit {
    reference: std::result::Result<Track, &'static str>,
    branches: [Summary; 3],
    common_branches: [Summary; 3],
}

impl Audit {
    pub(super) fn new(reference: Option<&PositionInput>, reference_point: &str) -> Result<Self> {
        let mut audit = Self {
            reference: Err("no_independent_position_covariance_audit"),
            branches: std::array::from_fn(|_| Summary::default()),
            common_branches: std::array::from_fn(|_| Summary::default()),
        };
        let Some((reference, input)) = reference.and_then(|reference| {
            reference
                .covariance_audit
                .as_ref()
                .map(|input| (reference, input))
        }) else {
            return Ok(audit);
        };
        if reference.reference_point.as_deref() != Some(reference_point) {
            audit.reference = Err("covariance_comparison_requires_reference_at_the_imu_point");
        } else if !input.independent_of_replay_inputs {
            audit.reference = Err("reference_error_independence_not_declared");
        } else if [
            &input.covariance_source,
            &input.time_alignment_source,
            &input.reference_point_alignment_source,
        ]
        .iter()
        .any(|value| value.trim().is_empty())
            || input.serial_lag.is_some_and(|lag| !lag.valid())
        {
            audit.reference = Err("invalid_reference_covariance_provenance_or_serial_lag");
        } else {
            let data = reference
                .samples
                .iter()
                .map(|sample| {
                    Ok((
                        gps_ns(&sample.utc)?,
                        Sample {
                            position: sample.position_ecef_m,
                            covariance: sample
                                .covariance_ecef_m2
                                .ok_or("reference_position_covariance_missing")
                                .and_then(|covariance| {
                                    position_covariance(covariance)
                                        .ok_or("reference_position_covariance_invalid")
                                }),
                        },
                    ))
                })
                .collect::<Result<_>>()?;
            audit.reference = Ok(Track {
                source: reference.source.clone(),
                assumptions: input.clone(),
                data,
            });
        }
        Ok(audit)
    }

    pub(super) fn observe(
        &mut self,
        interval: [u64; 2],
        estimates: [Estimate; 3],
    ) -> Option<Value> {
        let reference = self.reference.as_ref().ok()?;
        let sample = reference.data.get(&interval[1]);
        let scores = estimates.map(|estimate| {
            estimate.and_then(|estimate| {
                score(
                    estimate,
                    sample.ok_or("no_independent_position_at_endpoint")?,
                )
            })
        });
        if let [Ok(a), Ok(b), Ok(c)] = &scores {
            for (summary, score) in self.common_branches.iter_mut().zip([a, b, c]) {
                summary.observe(interval, score, reference.assumptions.serial_lag);
            }
        }
        Some(Value::Object(
            BRANCHES
                .into_iter()
                .zip(self.branches.iter_mut().zip(scores))
                .map(|(name, (summary, score))| {
                    if let Ok(score) = &score {
                        summary.observe(interval, score, reference.assumptions.serial_lag);
                    }
                    (
                        name.to_owned(),
                        json!({"score":score.as_ref().ok(),"reason":score.err()}),
                    )
                })
                .collect(),
        ))
    }

    pub(super) fn report(&self) -> Value {
        let track = match &self.reference {
            Ok(track) => track,
            Err(reason) => {
                return json!({"status":"unavailable","reason":reason,"provenance":"unavailable",
                    "common_scored_endpoints":null,"branches":null,"common_branches":null})
            }
        };
        let any = self.branches.iter().any(|branch| branch.count > 0);
        let summarize = |items: &[Summary; 3]| -> BTreeMap<_, _> {
            BRANCHES
                .into_iter()
                .zip(
                    items
                        .iter()
                        .map(|branch| branch.report(track.assumptions.serial_lag)),
                )
                .collect()
        };
        let common_endpoints = self.common_branches[0].count;
        json!({
            "status":if any {"available"} else {"unavailable"},
            "reason":(!any).then_some("no_exact_independent_endpoint_with_supported_position_covariances"),
            "provenance":"derived",
            "reference_source":track.source,"assumptions":track.assumptions,
            "position_degrees_of_freedom":3,"nominal_95_percent_squared_threshold":POSITION_95_THRESHOLD,
            "common_scored_endpoints":common_endpoints,"branches":summarize(&self.branches),
            "common_branches":(common_endpoints > 0).then(|| summarize(&self.common_branches)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scores_absolute_errors_with_both_covariances_and_keeps_the_nominal_boundary() {
        let diagonal = |variance| {
            std::array::from_fn(|i| std::array::from_fn(|j| if i == j { variance } else { 0.0 }))
        };
        let sample = Sample {
            position: [6_378_137.0, 0.0, 0.0],
            covariance: Ok(diagonal(1.0)),
        };
        let modeled = diagonal(3.0);
        let result = score(([6_378_137.0, 4.0, 0.0], modeled), &sample).unwrap();
        assert_eq!(result.normalized_squared_position_error, 4.0);
        assert_eq!(result.standardized_error_ecef, [0.0, 2.0, 0.0]);
        assert!(result.inside_nominal_95_percent_ellipsoid);
        let distant = score(([6_378_137.0, 6.0, 0.0], modeled), &sample).unwrap();
        assert_eq!(distant.normalized_squared_position_error, 9.0);
        assert!(!distant.inside_nominal_95_percent_ellipsoid);
        assert!(score(([6_378_137.0, 0.0, 0.0], diagonal(-1.0)), &sample).is_err());

        let mut correlated = modeled;
        correlated[0][1] = 1.0;
        correlated[1][0] = 1.0;
        let result = score(([6_378_141.0, 0.0, 0.0], correlated), &sample).unwrap();
        assert!((result.normalized_squared_position_error - 64.0 / 15.0).abs() < 1e-12);
    }

    #[test]
    fn lag_correlation_excludes_missing_adjacent_endpoints_and_off_lag_intervals() {
        let mut summary = Summary::default();
        let lag = Some(Lag {
            interval_ns: 20,
            tolerance_ns: 1,
        });
        for ([start, end], value) in [
            ([0, 20], 1.0),
            ([20, 40], 2.0),
            ([40, 60], 4.0),
            ([80, 100], 8.0),
            ([100, 120], 16.0),
            ([120, 145], 32.0),
            ([145, 165], 64.0),
        ] {
            summary.observe(
                [start, end],
                &Score {
                    position_error_ecef_m: [0.0; 3],
                    standardized_error_ecef: [value, -value, 0.0],
                    normalized_squared_position_error: 1.0,
                    inside_nominal_95_percent_ellipsoid: true,
                },
                lag,
            );
        }
        let result = summary.report(lag);
        assert_eq!(result["scored_endpoints"], 7);
        let stats = &result["serial_correlation"];
        assert_eq!(stats["paired_intervals"], 4);
        for axis in 0..2 {
            assert!(
                (stats["pearson_standardized_error_ecef"][axis]
                    .as_f64()
                    .unwrap()
                    - 1.0)
                    .abs()
                    < 1e-14
            );
        }
        assert!(stats["pearson_standardized_error_ecef"][2].is_null());
    }
}
