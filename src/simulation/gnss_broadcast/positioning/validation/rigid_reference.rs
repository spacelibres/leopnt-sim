//! Register an independently observed rigid-body reference at the GNSS antenna.
use crate::simulation::{
    attitude::{normalize, rotate},
    checked_ecef,
    numerics::{add, cross, Vector},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LeverArm {
    source: String,
    source_reference_point: String,
    source_to_antenna_frd_m: Vector,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct BodyState {
    frd_to_ecef_quaternion_wxyz: [f64; 4],
    angular_velocity_relative_to_ecef_frd_rad_s: Option<Vector>,
}

impl LeverArm {
    pub(super) fn valid(&self) -> bool {
        !self.source.trim().is_empty()
            && !self.source_reference_point.trim().is_empty()
            && self
                .source_to_antenna_frd_m
                .iter()
                .all(|value| value.is_finite())
    }

    pub(super) fn position(&self, source: Vector, state: Option<&BodyState>) -> Option<Vector> {
        let Some(q) = self.attitude(state) else {
            return (self.source_to_antenna_frd_m == [0.0; 3]).then_some(source);
        };
        let antenna = add(source, rotate(q, self.source_to_antenna_frd_m));
        checked_ecef(antenna).then_some(antenna)
    }

    pub(super) fn velocity(&self, source: Vector, state: Option<&BodyState>) -> Option<Vector> {
        if self.source_to_antenna_frd_m == [0.0; 3] {
            return Some(source);
        }
        let q = self.attitude(state)?;
        let omega = state?.angular_velocity_relative_to_ecef_frd_rad_s?;
        let antenna = add(
            source,
            rotate(q, cross(omega, self.source_to_antenna_frd_m)),
        );
        antenna
            .iter()
            .all(|value| value.is_finite())
            .then_some(antenna)
    }

    fn attitude(&self, state: Option<&BodyState>) -> Option<[f64; 4]> {
        normalize(state?.frd_to_ecef_quaternion_wxyz).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::FRAC_1_SQRT_2;

    #[test]
    fn a_turn_transports_position_and_velocity_with_the_declared_frame_and_sign() {
        let arm = LeverArm {
            source: "synthetic survey".into(),
            source_reference_point: "synthetic IMU centre".into(),
            source_to_antenna_frd_m: [0.5, 0.0, 0.0],
        };
        let state = BodyState {
            frd_to_ecef_quaternion_wxyz: [FRAC_1_SQRT_2, 0.0, 0.0, FRAC_1_SQRT_2],
            angular_velocity_relative_to_ecef_frd_rad_s: Some([0.0, 0.0, 2.0]),
        };
        let point = [crate::geodesy::WGS84_A, 0.0, 0.0];
        let projected = arm.position(point, Some(&state)).unwrap();
        assert_eq!(projected[0], point[0]);
        assert!((projected[1] - 0.5).abs() < 1e-12);
        let speed = arm.velocity([5.0, 0.0, 0.0], Some(&state)).unwrap();
        assert!((speed[0] - 4.0).abs() < 1e-12);
        assert!(speed[1].abs() < 1e-12);
        assert!(arm.position(point, None).is_none());
        let missing_rate = BodyState {
            angular_velocity_relative_to_ecef_frd_rad_s: None,
            ..state
        };
        assert!(arm.position(point, Some(&missing_rate)).is_some());
        assert!(arm.velocity([5.0, 0.0, 0.0], Some(&missing_rate)).is_none());
    }
}
