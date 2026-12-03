//! GPS L1 broadcast Klobuchar model with explicit product availability.
use super::super::{propagation, rinex::GpsIonosphere, Vector, C};
use crate::{
    geodesy::{ecef_to_geodetic, local_enu},
    navigation::RangeObservation,
};
use std::f64::consts::{PI, TAU};

const MAX_PRODUCT_AGE_S: f64 = 86_400.0;

pub(super) fn at_epoch(
    models: &[GpsIonosphere],
    gps_s: f64,
) -> Result<GpsIonosphere, &'static str> {
    let is_available = |model: &&GpsIonosphere| {
        (0.0..MAX_PRODUCT_AGE_S).contains(&(gps_s - model.product_epoch_gps_s))
    };
    let model = models
        .iter()
        .filter(is_available)
        .max_by(|a, b| a.product_epoch_gps_s.total_cmp(&b.product_epoch_gps_s))
        .ok_or("缺少在观测历元前已生成且 24 小时内的 GPS 电离层系数")?;
    if models
        .iter()
        .any(|other| other.product_epoch_gps_s == model.product_epoch_gps_s && other != model)
    {
        return Err("同一生成时刻的 GPS 电离层系数冲突");
    }
    Ok(*model)
}

fn klobuchar(
    model: GpsIonosphere,
    gps_s: f64,
    latitude_deg: f64,
    longitude_deg: f64,
    azimuth_deg: f64,
    elevation_deg: f64,
) -> Option<f64> {
    if !(0.0..=90.0).contains(&elevation_deg) {
        return None;
    }
    let elevation = elevation_deg / 180.0;
    let (sin_azimuth, cos_azimuth) = azimuth_deg.to_radians().sin_cos();
    let psi = 0.0137 / (elevation + 0.11) - 0.022;
    let latitude = (latitude_deg / 180.0 + psi * cos_azimuth).clamp(-0.416, 0.416);
    let longitude =
        longitude_deg.rem_euclid(360.0) / 180.0 + psi * sin_azimuth / (PI * latitude).cos();
    let geomagnetic_latitude = latitude + 0.064 * (PI * (longitude - 1.617)).cos();
    let local_time = (43_200.0 * longitude + gps_s.rem_euclid(604_800.0)).rem_euclid(86_400.0);
    let polynomial = |coefficients: [f64; 4]| {
        coefficients
            .into_iter()
            .rev()
            .fold(0.0, |acc, value| acc * geomagnetic_latitude + value)
    };
    let amplitude = polynomial(model.alpha).max(0.0);
    let period = polynomial(model.beta).max(72_000.0);
    let phase = TAU * (local_time - 50_400.0) / period;
    let slant = 1.0 + 16.0 * (0.53 - elevation).powi(3);
    let mut delay_s = 5.0e-9;
    if phase.abs() < 1.57 {
        let squared = phase * phase;
        delay_s += amplitude * (1.0 - squared / 2.0 + squared * squared / 24.0);
    }
    let delay_m = slant * C * delay_s;
    (delay_m.is_finite() && delay_m > 0.0).then_some(delay_m)
}

pub(super) fn gps_delays(
    model: GpsIonosphere,
    gps_s: f64,
    receiver: Vector,
    ranges: &[RangeObservation],
) -> Option<Vec<f64>> {
    let location = ecef_to_geodetic(receiver);
    ranges
        .iter()
        .map(|range| {
            let (distance, _) = propagation::stationary_range(range.satellite_m, receiver, true)?;
            let emitted = propagation::rotate_to_receive(range.satellite_m, distance / C);
            let look = local_enu(receiver, emitted);
            klobuchar(
                model,
                gps_s,
                location.latitude_deg,
                location.longitude_deg,
                look.azimuth_deg(receiver)?,
                look.elevation_deg,
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model() -> GpsIonosphere {
        GpsIonosphere {
            alpha: [2.0e-8, 0.0, 0.0, 0.0],
            beta: [90_000.0, 0.0, 0.0, 0.0],
            product_epoch_gps_s: 2000.0,
        }
    }

    #[test]
    fn compares_expected_zenith_daytime_and_night_delays() {
        let slant = 1.0 + 16.0 * 0.03_f64.powi(3);
        let at_peak = klobuchar(model(), 50_400.0, 0.0, 0.0, 0.0, 90.0).unwrap();
        let at_night = klobuchar(model(), 0.0, 0.0, 0.0, 0.0, 90.0).unwrap();
        assert!((at_peak - C * 25e-9 * slant).abs() < 1e-10);
        assert!((at_night - C * 5e-9 * slant).abs() < 1e-10);
        assert!(klobuchar(model(), 0.0, 0.0, 0.0, 0.0, -1.0).is_none());
    }

    #[test]
    fn withholds_future_expired_and_conflicting_products() {
        let current = model();
        assert!(at_epoch(&[current], 1999.0).is_err());
        assert!(at_epoch(&[current], 88_400.0).is_err());
        assert_eq!(at_epoch(&[current], 2010.0), Ok(current));
        let mut conflict = current;
        conflict.alpha[0] *= 2.0;
        assert!(at_epoch(&[current, conflict], 2010.0).is_err());
    }
}
