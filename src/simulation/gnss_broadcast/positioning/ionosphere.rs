//! Broadcast Klobuchar models for GPS L1 and BeiDou B1I.
use super::super::{
    code, propagation,
    rinex::{BroadcastIonosphere, System},
    Vector, C,
};
use crate::{
    geodesy::{ecef_to_geodetic, local_enu},
    navigation::RangeObservation,
};
use std::f64::consts::{PI, TAU};

const MAX_PRODUCT_AGE_S: f64 = 86_400.0;

pub(in crate::simulation::gnss_broadcast) fn at_epoch(
    models: &[(BroadcastIonosphere, Option<f64>)],
    system: System,
    gps_s: f64,
) -> Result<BroadcastIonosphere, &'static str> {
    let available = |(model, received): &(BroadcastIonosphere, Option<f64>)| {
        let bdt_hour = ((gps_s - System::Bds.epoch_in_gps()).rem_euclid(86_400.0) / 3600.0) as u8;
        model.system == system
            && model.source_hour_bdt.map_or(true, |hour| hour == bdt_hour)
            && received.map_or(true, |time| time <= gps_s)
            && model
                .dated_gps_s()
                .is_some_and(|time| (0.0..MAX_PRODUCT_AGE_S).contains(&(gps_s - time)))
    };
    let priority = |model: &BroadcastIonosphere| {
        let geo = model.system == System::Bds && model.source_prn.is_some_and(code::bds_geo);
        (
            geo,
            model.transmitted_gps_s.is_some(),
            model.dated_gps_s().map(f64::to_bits),
        )
    };
    let model = models
        .iter()
        .filter(|entry| available(entry))
        .max_by_key(|(model, _)| priority(model))
        .map(|(model, _)| model)
        .ok_or("缺少在观测时可用且满足 24 小时龄期门限的广播电离层系数")?;
    if models
        .iter()
        .filter(|entry| available(entry))
        .any(|(other, _)| {
            priority(other) == priority(model)
                && (other.alpha != model.alpha || other.beta != model.beta)
        })
    {
        return Err("有多组同优先级广播电离层系数，无法确定唯一模型");
    }
    Ok(*model)
}

pub(in crate::simulation::gnss_broadcast) fn klobuchar(
    model: BroadcastIonosphere,
    gps_s: f64,
    latitude_deg: f64,
    longitude_deg: f64,
    azimuth_deg: f64,
    elevation_deg: f64,
) -> Option<f64> {
    if !(0.0..=90.0).contains(&elevation_deg) {
        return None;
    }
    if model.system == System::Bds {
        return bds_klobuchar(
            model,
            gps_s,
            latitude_deg,
            longitude_deg,
            azimuth_deg,
            elevation_deg,
        );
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

fn bds_klobuchar(
    model: BroadcastIonosphere,
    gps_s: f64,
    latitude_deg: f64,
    longitude_deg: f64,
    azimuth_deg: f64,
    elevation_deg: f64,
) -> Option<f64> {
    // B1I ICD v3.0 §5.2.4.7. The BDS geometry and daytime cosine differ from GPS.
    const SHELL_RATIO: f64 = 6378.0 / (6378.0 + 375.0);
    let elevation = elevation_deg.to_radians();
    let latitude = latitude_deg.to_radians();
    let (sin_azimuth, cos_azimuth) = azimuth_deg.to_radians().sin_cos();
    let projection = SHELL_RATIO * elevation.cos();
    let psi = PI / 2.0 - elevation - projection.asin();
    let pierce_latitude = (latitude.sin() * psi.cos() + latitude.cos() * psi.sin() * cos_azimuth)
        .clamp(-1.0, 1.0)
        .asin();
    let cos_latitude = pierce_latitude.cos();
    if cos_latitude.abs() <= f64::EPSILON {
        return None;
    }
    let pierce_longitude = longitude_deg.to_radians()
        + (psi.sin() * sin_azimuth / cos_latitude)
            .clamp(-1.0, 1.0)
            .asin();
    let local_time = (gps_s - System::Bds.epoch_in_gps() + (43_200.0 / PI) * pierce_longitude)
        .rem_euclid(86_400.0);
    let abs_latitude_semicircles = (pierce_latitude / PI).abs();
    let polynomial = |coefficient: [f64; 4]| {
        coefficient
            .into_iter()
            .rev()
            .fold(0.0, |acc, value| acc * abs_latitude_semicircles + value)
    };
    let amplitude = polynomial(model.alpha).max(0.0);
    let period = polynomial(model.beta).clamp(72_000.0, 172_800.0);
    let since_peak = local_time - 50_400.0;
    let delay_s = 5.0e-9
        + if since_peak.abs() < period / 4.0 {
            amplitude * (TAU * since_peak / period).cos()
        } else {
            0.0
        };
    let delay_m = C * delay_s / (1.0 - projection.powi(2)).sqrt();
    (delay_m.is_finite() && delay_m > 0.0).then_some(delay_m)
}

pub(super) fn delays(
    model: BroadcastIonosphere,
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

    fn model() -> BroadcastIonosphere {
        BroadcastIonosphere {
            system: System::Gps,
            alpha: [2.0e-8, 0.0, 0.0, 0.0],
            beta: [90_000.0, 0.0, 0.0, 0.0],
            transmitted_gps_s: Some(2000.0),
            file_generated_gps_s: Some(3000.0),
            source_prn: None,
            source_hour_bdt: None,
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
        assert!(at_epoch(&[(current, None)], System::Gps, 1999.0).is_err());
        assert!(at_epoch(&[(current, None)], System::Gps, 88_400.0).is_err());
        assert_eq!(
            at_epoch(&[(current, None)], System::Gps, 2010.0),
            Ok(current)
        );
        assert!(at_epoch(&[(current, Some(3000.0))], System::Gps, 2010.0).is_err());
        let mut conflict = current;
        conflict.alpha[0] *= 2.0;
        assert!(at_epoch(&[(current, None), (conflict, None)], System::Gps, 2010.0).is_err());
    }

    #[test]
    fn bds_uses_bdt_for_local_time_and_applies_the_b1i_mapping() {
        let bds = BroadcastIonosphere {
            system: System::Bds,
            ..model()
        };
        let gpst = System::Bds.epoch_in_gps() + 50_400.0;
        assert!((klobuchar(bds, gpst, 0.0, 0.0, 0.0, 90.0).unwrap() / C - 25e-9).abs() < 1e-15);
        let low = klobuchar(bds, gpst, 0.0, 0.0, 0.0, 15.0).unwrap();
        assert!(low > 2.0 * C * 25e-9);
        assert!(at_epoch(&[(bds, None)], System::Gps, 2010.0).is_err());
    }

    #[test]
    fn legacy_bds_hour_is_a_selector_without_inventing_a_transmit_epoch() {
        let midnight = System::Bds.epoch_in_gps();
        let legacy = BroadcastIonosphere {
            system: System::Bds,
            transmitted_gps_s: None,
            file_generated_gps_s: Some(midnight + 10.0),
            source_hour_bdt: Some(1),
            source_prn: Some(3),
            ..model()
        };
        let other_hour = BroadcastIonosphere {
            source_hour_bdt: Some(2),
            alpha: [7e-8; 4],
            ..legacy
        };
        let selected = at_epoch(
            &[(legacy, None), (other_hour, None)],
            System::Bds,
            midnight + 4000.0,
        )
        .unwrap();
        assert_eq!(selected, legacy);
        assert_eq!(selected.transmitted_gps_s, None);
        assert!(at_epoch(&[(legacy, None)], System::Bds, midnight + 3000.0).is_err());
    }
}
