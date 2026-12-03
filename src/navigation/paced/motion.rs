use super::endpoint;
use serde::{Deserialize, Serialize};

const SIGMA_MULTIPLIER: f64 = 3.0;
type Vector = [f64; 3];

#[derive(Clone, Copy, Deserialize, Serialize)]
pub(crate) struct Limits {
    max_acceleration_m_s2: f64,
    max_history_age_ms: f64,
}

impl Limits {
    pub(super) fn valid(self) -> bool {
        self.max_acceleration_m_s2.is_finite()
            && self.max_acceleration_m_s2 >= 0.0
            && self.max_history_age_ms.is_finite()
            && self.max_history_age_ms > 0.0
    }
}

#[derive(Clone, Copy, Deserialize, Serialize)]
pub(crate) struct State {
    epoch_ms: f64,
    position_m: Vector,
    velocity_m_s: Vector,
    covariance: [[f64; 6]; 6],
}

impl State {
    pub(super) fn from_fit(epoch_ms: f64, fit: &endpoint::Endpoint) -> Option<Self> {
        let s = Self {
            epoch_ms,
            position_m: fit.position_ecef_m?,
            velocity_m_s: fit.velocity_ecef_m_s?,
            covariance: fit.kinematic_covariance?,
        };
        s.valid().then_some(s)
    }

    fn valid(self) -> bool {
        self.epoch_ms.is_finite()
            && self.epoch_ms >= 0.0
            && self
                .position_m
                .into_iter()
                .chain(self.velocity_m_s)
                .all(f64::is_finite)
            && self.covariance.iter().flatten().all(|v| v.is_finite())
    }
}

#[derive(Clone, Copy, Deserialize)]
pub(crate) struct Reference {
    state: State,
    available_ms: f64,
}

impl Reference {
    pub(super) fn available(state: State, available_ms: f64) -> Self {
        Self {
            state,
            available_ms,
        }
    }
}

#[derive(Serialize)]
pub(super) struct Check {
    status: &'static str,
    reference_epoch_ms: Option<f64>,
    reference_available_ms: Option<f64>,
    reference_age_ms: Option<f64>,
    position_difference_m: Option<f64>,
    position_limit_m: Option<f64>,
    velocity_difference_m_s: Option<f64>,
    velocity_limit_m_s: Option<f64>,
    rejection_reason: Option<&'static str>,
}

impl Check {
    fn without_reference(recovered: bool) -> Self {
        Self {
            status: if recovered {
                "withheld"
            } else {
                "anchor_establishment"
            },
            reference_epoch_ms: None,
            reference_available_ms: None,
            reference_age_ms: None,
            position_difference_m: None,
            position_limit_m: None,
            velocity_difference_m_s: None,
            velocity_limit_m_s: None,
            rejection_reason: recovered.then_some("recovery_without_motion_reference"),
        }
    }

    pub(super) fn rejection(&self) -> Option<&'static str> {
        self.rejection_reason
    }
}

fn sigma(covariance: &[[f64; 6]; 6], projection: [f64; 6]) -> Option<f64> {
    let mut variance = 0.0;
    for i in 0..6 {
        for j in 0..6 {
            variance += projection[i] * covariance[i][j] * projection[j];
        }
    }
    (variance.is_finite() && variance >= 0.0).then(|| variance.sqrt())
}

fn magnitude(v: Vector) -> f64 {
    v[0].hypot(v[1]).hypot(v[2])
}

fn direction(v: Vector, magnitude: f64) -> Vector {
    if magnitude > 0.0 {
        v.map(|x| x / magnitude)
    } else {
        [1.0, 0.0, 0.0]
    }
}

pub(super) fn check(
    current: State,
    reference: Option<Reference>,
    deadline_ms: f64,
    limits: Limits,
    recovered: bool,
) -> Check {
    let Some(reference) = reference.filter(|r| {
        let age = current.epoch_ms - r.state.epoch_ms;
        r.state.valid()
            && age > 0.0
            && age <= limits.max_history_age_ms
            && (r.state.epoch_ms..=deadline_ms).contains(&r.available_ms)
    }) else {
        return Check::without_reference(recovered);
    };
    let prior = reference.state;
    let age_ms = current.epoch_ms - prior.epoch_ms;
    let time = age_ms * 1e-3;
    let dp = std::array::from_fn(|i| {
        current.position_m[i] - (prior.position_m[i] + time * prior.velocity_m_s[i])
    });
    let dv = std::array::from_fn(|i| current.velocity_m_s[i] - prior.velocity_m_s[i]);
    let position = magnitude(dp);
    let velocity = magnitude(dv);
    let p = direction(dp, position);
    let v = direction(dv, velocity);
    let prior_p = sigma(
        &prior.covariance,
        [p[0], p[1], p[2], time * p[0], time * p[1], time * p[2]],
    );
    let current_p = sigma(&current.covariance, [p[0], p[1], p[2], 0.0, 0.0, 0.0]);
    let rate = [0.0, 0.0, 0.0, v[0], v[1], v[2]];
    // Position and velocity fits can share samples. Adding the projected
    // sigmas bounds the difference sigma without assuming independence.
    let position_limit = prior_p
        .zip(current_p)
        .map(|(a, b)| SIGMA_MULTIPLIER * (a + b) + 0.5 * limits.max_acceleration_m_s2 * time * time)
        .filter(|v| v.is_finite());
    let velocity_limit = sigma(&prior.covariance, rate)
        .zip(sigma(&current.covariance, rate))
        .map(|(a, b)| SIGMA_MULTIPLIER * (a + b) + limits.max_acceleration_m_s2 * time)
        .filter(|v| v.is_finite());
    let rejection = if position_limit.is_none() || velocity_limit.is_none() {
        Some("motion_uncertainty_unavailable")
    } else if position > position_limit.unwrap() || velocity > velocity_limit.unwrap() {
        Some("motion_inconsistent")
    } else {
        None
    };
    Check {
        status: if rejection.is_some() {
            "withheld"
        } else {
            "consistent"
        },
        reference_epoch_ms: Some(prior.epoch_ms),
        reference_available_ms: Some(reference.available_ms),
        reference_age_ms: Some(age_ms),
        position_difference_m: Some(position),
        position_limit_m: position_limit,
        velocity_difference_m_s: Some(velocity),
        velocity_limit_m_s: velocity_limit,
        rejection_reason: rejection,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guards_motion_with_only_a_recent_published_reference() {
        let covariance =
            std::array::from_fn(|i| std::array::from_fn(|j| if i == j { 0.25 } else { 0.0 }));
        let prior = State {
            epoch_ms: 200.0,
            position_m: [6_378_000.0, 0.0, 0.0],
            velocity_m_s: [0.0, 24.0, 0.0],
            covariance,
        };
        let normal = State {
            epoch_ms: 1200.0,
            position_m: [6_378_000.0, 26.0, 0.0],
            velocity_m_s: [0.0, 28.0, 0.0],
            ..prior
        };
        let limits = Limits {
            max_acceleration_m_s2: 8.0,
            max_history_age_ms: 2500.0,
        };
        let reference = Reference::available(prior, 340.0);
        assert_eq!(
            check(normal, Some(reference), 1300.0, limits, true).rejection(),
            None
        );
        let jump = State {
            position_m: [6_378_100.0, 26.0, 0.0],
            ..normal
        };
        assert_eq!(
            check(jump, Some(reference), 1300.0, limits, true).rejection(),
            Some("motion_inconsistent")
        );
        for reference in [
            Reference::available(prior, 1500.0),
            Reference::available(prior, 10.0),
        ] {
            assert_eq!(
                check(normal, Some(reference), 1300.0, limits, true).rejection(),
                Some("recovery_without_motion_reference")
            );
        }
        let later = State {
            epoch_ms: 3000.0,
            ..normal
        };
        assert_eq!(
            check(later, Some(reference), 3100.0, limits, true).rejection(),
            Some("recovery_without_motion_reference")
        );
        assert_eq!(
            check(later, Some(reference), 3100.0, limits, false).rejection(),
            None
        );
    }
}
