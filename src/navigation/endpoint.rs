//! Causal endpoint fit for individually timestamped range observations.
//! Position, motion, and receiver clock bias/drift are estimated together.

use super::{norm, position_ellipsoid, Jacobi, Vector3};
use crate::{
    doppler::SPEED_OF_LIGHT_M_S,
    geodesy::{ecef_to_geodetic, local_enu},
    simulation::{atmosphere::NeutralAtmosphere, propagation::{range_rate_jacobian, rotate_to_receive, stationary_range}},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
pub(crate) struct Range {
    pub(crate) time_from_endpoint_s: f64,
    pub(crate) satellite_ecef_m: Vector3,
    pub(crate) range_m: f64,
    pub(crate) sigma_m: f64,
    pub(crate) rover_atmosphere: Option<NeutralAtmosphere>,
}

pub(crate) fn neutral_path(
    atmosphere: NeutralAtmosphere,
    satellite: Vector3,
    point: Vector3,
    geometric_range: f64,
) -> Option<f64> {
    let received = rotate_to_receive(satellite, geometric_range / SPEED_OF_LIGHT_M_S);
    atmosphere.slant(ecef_to_geodetic(point), local_enu(point, received).elevation_deg)
        .map(|delay| delay.applied_m())
}

fn path(sample: &Range, point: Vector3) -> Option<(f64, Vector3)> {
    let (range, mut projection) = stationary_range(sample.satellite_ecef_m, point, true)?;
    let Some(atmosphere) = sample.rover_atmosphere else { return Some((range, projection)); };
    let delay = neutral_path(atmosphere, sample.satellite_ecef_m, point, range)?;
    for (axis, coefficient) in projection.iter_mut().enumerate() {
        let mut nearby = point;
        nearby[axis] += 1.0;
        let shifted = neutral_path(atmosphere, sample.satellite_ecef_m, nearby, range + *coefficient)?;
        *coefficient += shifted - delay;
    }
    Some((range + delay, projection))
}

#[derive(Clone, Copy)]
pub(crate) struct TimedRate {
    pub(crate) time_from_endpoint_s: f64,
    pub(crate) satellite_ecef_m: Vector3,
    pub(crate) rate: Rate,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
pub(crate) struct Rate {
    pub(crate) satellite_velocity_ecef_m_s: Vector3,
    pub(crate) value_m_s: f64,
    pub(crate) sigma_m_s: f64,
}

impl Rate {
    pub(crate) fn valid(self) -> bool {
        self.satellite_velocity_ecef_m_s
            .iter()
            .all(|x| x.is_finite())
            && self.value_m_s.is_finite()
            && self.sigma_m_s.is_finite()
            && self.sigma_m_s > 0.0
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ClockPrior {
    pub(crate) time_from_endpoint_s: f64,
    pub(crate) offset_m: f64,
    pub(crate) drift_m_s: f64,
    pub(crate) offset_sigma_m: f64,
    pub(crate) drift_sigma_m_s: f64,
}

#[derive(Clone, Copy)]
pub(crate) struct Options {
    pub(crate) acceleration: bool,
    pub(crate) max_axis_m: f64,
    pub(crate) radius_m: f64,
    pub(crate) max_residual_sigma: f64,
    pub(crate) clock: Option<ClockPrior>,
}

pub(crate) struct Endpoint {
    pub(crate) position_ecef_m: Option<Vector3>,
    pub(crate) rank: usize,
    pub(crate) condition: Option<f64>,
    pub(crate) longest_axis_m: Option<f64>,
    pub(crate) position_covariance_m2: Option<[[f64; 3]; 3]>,
    pub(crate) velocity_ecef_m_s: Option<Vector3>,
    pub(crate) kinematic_covariance: Option<[[f64; 6]; 6]>,
    pub(crate) clock_at_end_m: Option<f64>,
    pub(crate) rate_bias_m_s: Option<f64>,
    pub(crate) residual_degrees_of_freedom: Option<usize>,
    pub(crate) residual_sigma: Option<f64>,
    pub(crate) status: &'static str,
}

pub(crate) fn fit(ranges: &[Range], seed: Vector3, options: Options) -> Endpoint {
    fit_joint(ranges, &[], seed, options, &[])
}

pub(crate) fn fit_joint(
    ranges: &[Range],
    rates: &[TimedRate],
    seed: Vector3,
    options: Options,
    link_bias: &[Option<(u64, f64)>],
) -> Endpoint {
    match (options.acceleration, rates.is_empty()) {
        (true, false) => converge::<12>(ranges, rates, seed, options, link_bias),
        (true, true) => converge::<11>(ranges, rates, seed, options, link_bias),
        (false, false) => converge::<9>(ranges, rates, seed, options, link_bias),
        (false, true) => converge::<8>(ranges, rates, seed, options, link_bias),
    }
}

struct SharedBias {
    direction: Vec<(usize, f64)>,
    shrinkage: f64,
}

fn shared_bias_weights(
    ranges: &[Range],
    link_bias: &[Option<(u64, f64)>],
) -> Option<Vec<SharedBias>> {
    if link_bias.is_empty() {
        return Some(Vec::new());
    }
    if link_bias.len() != ranges.len() {
        return None;
    }
    let mut links = BTreeMap::<u64, Vec<(usize, f64)>>::new();
    for (index, bias) in link_bias.iter().enumerate() {
        if let Some((fleet, sigma)) = *bias {
            if !sigma.is_finite() || sigma <= 0.0 {
                return None;
            }
            links
                .entry(fleet)
                .or_default()
                .push((index, sigma / ranges[index].sigma_m));
        }
    }
    links
        .into_values()
        .map(|mut direction| {
            let length = norm(direction.iter().map(|&(_, x)| x));
            if !length.is_finite() || length <= 0.0 {
                return None;
            }
            for (_, unit) in &mut direction {
                *unit /= length;
            }
            Some(SharedBias {
                direction,
                shrinkage: 1.0 - length.hypot(1.0).recip(),
            })
        })
        .collect()
}

fn whiten_shared_bias<const N: usize>(
    rows: &mut [[f64; N]],
    residuals: &mut [f64],
    groups: &[SharedBias],
) {
    // After scaling by each row's white-noise sigma, a shared bias adds
    // one rank-one term uu^T. The inverse square root shrinks along u only.
    for group in groups {
        let mut projected_row = [0.0; N];
        let mut projected_residual = 0.0;
        for &(index, unit) in &group.direction {
            for (target, coefficient) in projected_row.iter_mut().zip(rows[index]) {
                *target += unit * coefficient;
            }
            projected_residual += unit * residuals[index];
        }
        for &(index, unit) in &group.direction {
            let correction = unit * group.shrinkage;
            for (coefficient, projected) in rows[index].iter_mut().zip(projected_row) {
                *coefficient -= correction * projected;
            }
            residuals[index] -= correction * projected_residual;
        }
    }
}

fn converge<const N: usize>(
    ranges: &[Range],
    rates: &[TimedRate],
    seed: Vector3,
    options: Options,
    link_bias: &[Option<(u64, f64)>],
) -> Endpoint {
    let mut answer = Endpoint {
        status: "no_observations",
        position_ecef_m: None,
        rank: 0,
        condition: None,
        longest_axis_m: None,
        position_covariance_m2: None,
        velocity_ecef_m_s: None,
        kinematic_covariance: None,
        clock_at_end_m: None,
        rate_bias_m_s: None,
        residual_degrees_of_freedom: None,
        residual_sigma: None,
    };
    let span = ranges
        .iter()
        .map(|r| r.time_from_endpoint_s)
        .chain(rates.iter().map(|r| r.time_from_endpoint_s))
        .map(|t| -t)
        .fold(0.0, f64::max);
    if ranges.is_empty() || span <= 0.0 {
        return answer;
    }
    if ![
        options.max_axis_m,
        options.radius_m,
        options.max_residual_sigma,
    ]
    .iter()
    .all(|x| x.is_finite() && *x > 0.0)
        || options.clock.is_some_and(|c| {
            ![c.offset_sigma_m, c.drift_sigma_m_s]
                .iter()
                .all(|x| x.is_finite() && *x > 0.0)
                || !c.time_from_endpoint_s.is_finite()
                || c.time_from_endpoint_s > 0.0
                || !c.offset_m.is_finite()
                || !c.drift_m_s.is_finite()
        })
        || ranges.iter().any(|r| {
            !r.time_from_endpoint_s.is_finite()
                || r.time_from_endpoint_s > 0.0
                || !r.range_m.is_finite()
                || !r.sigma_m.is_finite()
                || r.sigma_m <= 0.0
        })
        || rates.iter().any(|r| {
            !r.time_from_endpoint_s.is_finite() || r.time_from_endpoint_s > 0.0 || !r.rate.valid()
        })
    {
        answer.status = "invalid_observations";
        return answer;
    }
    let Some(shared_bias) = shared_bias_weights(ranges, link_bias) else {
        answer.status = "invalid_observations";
        return answer;
    };

    // Rate states are expressed as displacement/range change over this window.
    let mut state = [0.0; N];
    state[..3].copy_from_slice(&seed);
    for _ in 0..16 {
        let mut rows = Vec::with_capacity(ranges.len() + rates.len());
        let mut residuals = Vec::with_capacity(ranges.len() + rates.len());
        let accel = |i: usize| {
            if options.acceleration {
                state[i + 8]
            } else {
                0.0
            }
        };
        let point_at = |t: f64| {
            std::array::from_fn(|j| state[j] + t * state[j + 3] + (0.5 * t * t) * accel(j))
        };
        for sample in ranges {
            let t = sample.time_from_endpoint_s / span;
            let quadratic = 0.5 * t * t;
            let point = point_at(t);
            let Some((range, projection)) = path(sample, point)
            else {
                answer.status = "invalid_geometry";
                return answer;
            };
            let jacobian: [f64; N] = std::array::from_fn(|i| match i {
                0..=2 => projection[i],
                3..=5 => t * projection[i - 3],
                6 => 1.0,
                7 => t,
                8..=10 if options.acceleration => quadratic * projection[i - 8],
                _ => 0.0,
            } / sample.sigma_m);
            rows.push(jacobian);
            residuals.push((sample.range_m - range - state[6] - t * state[7]) / sample.sigma_m);
        }
        whiten_shared_bias(&mut rows, &mut residuals, &shared_bias);
        for sample in rates {
            let rate = sample.rate;
            let t = sample.time_from_endpoint_s / span;
            let point = point_at(t);
            let velocity = std::array::from_fn(|j| (state[j + 3] + t * accel(j)) / span);
            let Some((modeled, dp, dv)) = stationary_range(sample.satellite_ecef_m, point, true)
                .and_then(|(range, projection)| {
                    range_rate_jacobian(
                        sample.satellite_ecef_m,
                        point,
                        range,
                        projection,
                        rate.satellite_velocity_ecef_m_s,
                        velocity,
                    )
                })
            else {
                answer.status = "invalid_geometry";
                return answer;
            };
            rows.push(std::array::from_fn(|i| {
                (match i {
                    0..=2 => dp[i],
                    3..=5 => t * dp[i - 3] + dv[i - 3] / span,
                    8..=10 if options.acceleration => {
                        (0.5 * t * t) * dp[i - 8] + t * dv[i - 8] / span
                    }
                    i if i == N - 1 => 1.0,
                    _ => 0.0,
                }) / rate.sigma_m_s
            }));
            residuals.push((rate.value_m_s - modeled - state[N - 1]) / rate.sigma_m_s);
        }
        if let Some(clock) = options.clock {
            let mut offset = [0.0; N];
            let mut drift = [0.0; N];
            offset[6] = clock.offset_sigma_m.recip();
            let clock_t = clock.time_from_endpoint_s / span;
            offset[7] = clock_t * offset[6];
            drift[7] = (span * clock.drift_sigma_m_s).recip();
            rows.extend([offset, drift]);
            residuals.extend([
                (clock.offset_m - state[6] - clock_t * state[7]) * offset[6],
                (clock.drift_m_s * span - state[7]) * drift[7],
            ]);
        }
        let svd = Jacobi::new(rows);
        answer.rank = svd.rank;
        answer.condition = svd.observable_condition;
        if svd.rank != N || !svd.observable_condition.is_some_and(|c| c <= 1e8) {
            answer.status = "geometry_unresolved";
            return answer;
        }
        let covariance_at = |i: usize, j: usize| {
            (0..N)
                .map(|k| svd.vectors[i][k] * svd.vectors[j][k] / svd.values[k].powi(2))
                .sum::<f64>()
        };
        let covariance = std::array::from_fn(|i| std::array::from_fn(|j| covariance_at(i, j)));
        let Some(ellipsoid) = position_ellipsoid(covariance) else {
            answer.status = "invalid_geometry";
            return answer;
        };
        answer.longest_axis_m = Some(ellipsoid.axes[0]);
        answer.position_covariance_m2 = Some(std::array::from_fn(|i| {
            std::array::from_fn(|j| covariance[i][j])
        }));
        if ellipsoid.axes[0] > options.max_axis_m {
            answer.status = "weak_position_axis";
            return answer;
        }
        let step = svd.step(&residuals);
        let length = norm(step.into_iter());
        if !length.is_finite() {
            answer.status = "nonconvergent";
            return answer;
        }
        if length < 1e-4 {
            let degrees_of_freedom = residuals.len().saturating_sub(N);
            answer.residual_degrees_of_freedom = Some(degrees_of_freedom);
            if degrees_of_freedom == 0 {
                answer.status = "no_redundancy";
                return answer;
            }
            let sigma = norm(residuals.iter().copied()) / (degrees_of_freedom as f64).sqrt();
            answer.residual_sigma = Some(sigma);
            if sigma > options.max_residual_sigma {
                answer.status = "inconsistent_observations";
                return answer;
            }
            answer.position_ecef_m = Some([state[0], state[1], state[2]]);
            answer.velocity_ecef_m_s = Some(std::array::from_fn(|i| state[3 + i] / span));
            answer.kinematic_covariance = Some(std::array::from_fn(|i| {
                std::array::from_fn(|j| {
                    let si = if i < 3 { 1.0 } else { span };
                    let sj = if j < 3 { 1.0 } else { span };
                    covariance_at(i, j) / si / sj
                })
            }));
            answer.clock_at_end_m = Some(state[6]);
            answer.rate_bias_m_s = (N == 9 || N == 12).then_some(state[N - 1]);
            answer.status = "fit";
            return answer;
        }
        for (component, adjustment) in state.iter_mut().zip(step) {
            *component += adjustment;
        }
        if super::distance([state[0], state[1], state[2]], seed) > options.radius_m {
            answer.status = "outside_coarse_region";
            return answer;
        }
    }
    answer.status = "nonconvergent";
    answer
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_bias_downweights_repeated_offsets_and_preserves_differences() {
        let range = Range {
            time_from_endpoint_s: -0.1,
            satellite_ecef_m: [0.0; 3],
            range_m: 0.0,
            sigma_m: 1.0,
            rover_atmosphere: None,
        };
        let ranges = [range; 3];
        let groups = shared_bias_weights(&ranges, &[Some((7, 2.0)), Some((7, 2.0)), None]).unwrap();
        let mut rows = [[1.0, 1.0], [1.0, -1.0], [1.0, 1.0]];
        let mut residuals = [3.0, 3.0, 3.0];
        whiten_shared_bias(&mut rows, &mut residuals, &groups);
        for row in &rows[..2] {
            assert!((row[0] - 1.0 / 3.0).abs() < 1e-12);
        }
        assert_eq!(rows[0][1], 1.0);
        assert_eq!(rows[1][1], -1.0);
        assert_eq!(rows[2], [1.0, 1.0]);
        assert!((residuals[0] - 1.0).abs() < 1e-12);
        assert!((residuals[1] - 1.0).abs() < 1e-12);
        assert_eq!(residuals[2], 3.0);
    }

    #[test]
    fn carries_rover_neutral_delay_in_the_endpoint_range_prediction() {
        let point = [6_378_137.0, 0.0, 0.0];
        let mut sample = Range {
            time_from_endpoint_s: -0.1,
            satellite_ecef_m: [6_978_137.0, 0.0, 0.0],
            range_m: 600_000.0,
            sigma_m: 1.0,
            rover_atmosphere: None,
        };
        let vacuum = path(&sample, point).unwrap().0;
        sample.rover_atmosphere = Some(NeutralAtmosphere { pressure_hpa: 1000.0, wet_zenith_m: Some(0.12) });
        let actual = path(&sample, point).unwrap().0 - vacuum;
        let expected = 2.2768 / (1.0 - 0.00266) + 0.12;
        assert!((actual - expected).abs() < 1e-8);
        sample.satellite_ecef_m = [6_378_137.0, 600_000.0, 0.0];
        assert!(path(&sample, point).is_none());
    }

    fn options(acceleration: bool) -> Options {
        Options {
            acceleration,
            max_axis_m: 100.0,
            radius_m: 5000.0,
            max_residual_sigma: 4.0,
            clock: None,
        }
    }

    #[test]
    fn resolves_endpoint_and_clock_at_asynchronous_times_for_a_moving_receiver() {
        let end = [6_378_260.0, 120.0, 60.0];
        let mut ranges = Vec::new();
        for i in 0..20 {
            for (j, satellite) in [
                [7_100_000.0, 5_000.0, 5_000.0],
                [7_050_000.0, 400_000.0, 90_000.0],
                [6_800_000.0, -180_000.0, 440_000.0],
                [6_950_000.0, -280_000.0, -340_000.0],
            ]
            .into_iter()
            .enumerate()
            {
                let t = -4.0 + 0.2 * i as f64 + 0.04 * j as f64;
                let point = [
                    end[0] + 2.0 * t,
                    end[1] + 31.0 * t,
                    end[2] + 6.0 * t + 0.8 * t * t,
                ];
                let range = stationary_range(satellite, point, true).unwrap().0;
                ranges.push(Range {
                    time_from_endpoint_s: t,
                    satellite_ecef_m: satellite,
                    range_m: range + 21.0 + 0.3 * t,
                    sigma_m: 1.0,
                    rover_atmosphere: None,
                });
            }
        }
        let estimate = fit(
            &ranges,
            [end[0] - 40.0, end[1] + 20.0, end[2] - 35.0],
            options(true),
        );
        assert_eq!(estimate.rank, 11);
        assert!((estimate.clock_at_end_m.unwrap() - 21.0).abs() < 1e-5);
        let p = estimate.position_ecef_m.unwrap();
        assert!(super::super::distance(p, end) < 1e-5);
        let v = estimate.velocity_ecef_m_s.unwrap();
        assert!(super::super::distance(v, [2.0, 31.0, 6.0]) < 1e-5);
        let covariance = estimate.kinematic_covariance.unwrap();
        assert!((0..6).all(|i| covariance[i][i] > 0.0));
        assert!((0..6).all(|i| (0..6).all(|j| (covariance[i][j] - covariance[j][i]).abs() < 1e-9)));
        let mut rates = Vec::new();
        for r in &ranges {
            let t = r.time_from_endpoint_s;
            let point = [
                end[0] + 2.0 * t,
                end[1] + 31.0 * t,
                end[2] + 6.0 * t + 0.8 * t * t,
            ];
            let rate_s = r.satellite_ecef_m;
            let distance = stationary_range(rate_s, point, true).unwrap().0;
            let transit = distance / crate::doppler::SPEED_OF_LIGHT_M_S;
            let satellite_velocity = [-650.0, 7100.0, 600.0];
            let modeled = crate::simulation::propagation::range_rate(
                crate::simulation::propagation::rotate_to_receive(rate_s, transit),
                point,
                distance,
                transit,
                satellite_velocity,
                [2.0, 31.0, 6.0 + 1.6 * t],
            )
            .unwrap();
            rates.push(TimedRate {
                time_from_endpoint_s: t,
                satellite_ecef_m: r.satellite_ecef_m,
                rate: Rate {
                    satellite_velocity_ecef_m_s: satellite_velocity,
                    value_m_s: modeled + 0.42,
                    sigma_m_s: 0.25,
                },
            });
        }
        let joint = fit_joint(
            &ranges,
            &rates,
            [end[0] - 40.0, end[1] + 20.0, end[2] - 35.0],
            options(true),
            &[],
        );
        assert_eq!(joint.rank, 12);
        assert!((joint.rate_bias_m_s.unwrap() - 0.42).abs() < 1e-5);
        assert!((joint.clock_at_end_m.unwrap() - 21.0).abs() < 1e-5);
        assert!(super::super::distance(joint.velocity_ecef_m_s.unwrap(), [2.0, 31.0, 6.0]) < 1e-5);
        ranges[8].range_m += 150.0;
        let corrupted = fit(
            &ranges,
            [end[0] - 40.0, end[1] + 20.0, end[2] - 35.0],
            options(true),
        );
        assert_eq!(corrupted.status, "inconsistent_observations");
        assert!(corrupted.position_ecef_m.is_none());
    }

    #[test]
    fn one_constant_line_of_sight_leaves_the_endpoint_unresolved() {
        let ranges = [Range {
            time_from_endpoint_s: -0.2,
            satellite_ecef_m: [6_978_000.0, 0.0, 0.0],
            range_m: 600_000.0,
            sigma_m: 2.0,
            rover_atmosphere: None,
        }; 18];
        let estimate = fit(&ranges, [6_378_000.0, 0.0, 0.0], options(false));
        assert!(estimate.rank < 8);
        assert!(estimate.position_ecef_m.is_none());
    }
}
