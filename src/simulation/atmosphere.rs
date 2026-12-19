//! Slant neutral-atmosphere delays derived from supplied receiver-level weather.
use crate::geodesy::Geodetic;
use serde::{Deserialize, Serialize};

#[derive(Clone, Deserialize, PartialEq, Serialize)]
pub(crate) struct Weather {
    pub(crate) source: String,
    pub(crate) available_gps_s: f64,
    pub(crate) valid_from_gps_s: f64,
    pub(crate) valid_until_gps_s: f64,
    pub(crate) pressure_hpa: f64,
    pub(crate) temperature_k: Option<f64>,
    pub(crate) vapor_pressure_hpa: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) wet_zenith_delay_budget: Option<WetZenithDelayBudget>,
}

#[derive(Clone, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct WetZenithDelayBudget {
    pub(crate) source: String,
    pub(crate) zenith_delay_m: [f64; 2],
}

#[derive(Clone, Copy, Debug, Serialize)]
pub(crate) struct SlantDelay {
    pub(crate) hydrostatic_m: f64,
    pub(crate) wet_m: Option<f64>,
    pub(crate) remaining_wet_delay_m: Option<[f64; 2]>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
pub(crate) struct NeutralAtmosphere {
    pub(crate) pressure_hpa: f64,
    pub(crate) wet_zenith_m: Option<f64>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SlantMapping {
    #[default]
    BlackEisner,
    Chao,
}

impl SlantMapping {
    pub(crate) fn model(self) -> &'static str {
        match self {
            Self::BlackEisner => "saastamoinen_black_eisner",
            Self::Chao => "saastamoinen_chao",
        }
    }

    fn factors(self, elevation_deg: f64) -> Option<[f64; 2]> {
        if !(elevation_deg > 5.0 && elevation_deg <= 90.0) {
            return None;
        }
        let elevation = elevation_deg.to_radians();
        let sine = elevation.sin();
        match self {
            Self::BlackEisner => Some([1.001 / (0.002001 + sine.powi(2)).sqrt(); 2]),
            Self::Chao if elevation_deg >= 6.0 => {
                // JPL 83-39 Rev. 5 §4.1, equations (4.7)–(4.11).
                let tangent = elevation.tan();
                Some([
                    1.0 / (sine + 0.00143 / (tangent + 0.0445)),
                    1.0 / (sine + 0.00035 / (tangent + 0.017)),
                ])
            }
            Self::Chao => None,
        }
    }
}

impl SlantDelay {
    pub(crate) fn applied_m(self) -> f64 {
        self.hydrostatic_m + self.wet_m.unwrap_or(0.0)
    }
}

impl Weather {
    pub(crate) fn valid(&self) -> bool {
        !self.source.trim().is_empty()
            && [
                self.available_gps_s,
                self.valid_from_gps_s,
                self.valid_until_gps_s,
                self.pressure_hpa,
            ]
            .into_iter()
            .all(|value| value.is_finite() && value > 0.0)
            && self.valid_from_gps_s < self.valid_until_gps_s
            && self
                .temperature_k
                .map_or(true, |value| value.is_finite() && value > 0.0)
            && self
                .vapor_pressure_hpa
                .map_or(true, |value| (0.0..self.pressure_hpa).contains(&value))
    }

    pub(crate) fn at_epoch(records: &[Self], gps_s: f64) -> Result<&Self, &'static str> {
        Self::select(records, |time| time <= gps_s)
    }

    pub(crate) fn at_epoch_parts(records: &[Self], seconds: i64, picoseconds: u64) -> Result<&Self, &'static str> {
        // Subtract the whole seconds first. Adding the fraction to absolute GPS
        // seconds would round a just-before-boundary epoch onto that boundary.
        let fractional_seconds = picoseconds as f64 * 1e-12;
        Self::select(records, |time| time - seconds as f64 <= fractional_seconds)
    }

    fn select(records: &[Self], reached: impl Fn(f64) -> bool) -> Result<&Self, &'static str> {
        let mut within_validity = false;
        let mut selected = None;
        for record in records {
            if reached(record.valid_from_gps_s) && !reached(record.valid_until_gps_s) {
                within_validity = true;
                if reached(record.available_gps_s) && selected.replace(record).is_some() {
                    return Err("到达且覆盖本历元的气象记录有多条");
                }
            }
        }
        selected.ok_or(if within_validity {
            "覆盖本历元的气象记录尚未到达"
        } else {
            "缺少覆盖本历元的气象有效时段"
        })
    }

    pub(crate) fn neutral(&self) -> NeutralAtmosphere {
        let wet_zenith_m = self
            .temperature_k
            .zip(self.vapor_pressure_hpa)
            .map(|(temperature, vapor)| 0.002277 * (1255.0 / temperature + 0.05) * vapor);
        NeutralAtmosphere {
            pressure_hpa: self.pressure_hpa,
            wet_zenith_m,
        }
    }

    pub(crate) fn slant(&self, receiver: Geodetic, elevation_deg: f64) -> Option<SlantDelay> {
        self.slant_with_mapping(receiver, elevation_deg, SlantMapping::BlackEisner)
    }

    pub(crate) fn slant_with_mapping(
        &self,
        receiver: Geodetic,
        elevation_deg: f64,
        mapping: SlantMapping,
    ) -> Option<SlantDelay> {
        let factors = mapping.factors(elevation_deg)?;
        let mut delay = self.neutral().mapped_delay(receiver, factors)?;
        delay.remaining_wet_delay_m = self.wet_budget().ok().and_then(|budget| {
            let applied = delay.wet_m.unwrap_or(0.0);
            let residual = budget
                .zenith_delay_m
                .map(|zenith| factors[1] * zenith - applied);
            residual
                .iter()
                .all(|value| value.is_finite())
                .then_some(residual)
        });
        Some(delay)
    }

    pub(crate) fn wet_budget(&self) -> Result<&WetZenithDelayBudget, &'static str> {
        let budget = self
            .wet_zenith_delay_budget
            .as_ref()
            .ok_or("缺少湿天顶延迟的独立界限")?;
        let [lower, upper] = budget.zenith_delay_m;
        if budget.source.trim().is_empty() || !(0.0 <= lower && lower <= upper && upper.is_finite())
        {
            return Err("湿天顶延迟界限或来源无效");
        }
        Ok(budget)
    }
}

impl NeutralAtmosphere {
    pub(crate) fn slant(self, receiver: Geodetic, elevation_deg: f64) -> Option<SlantDelay> {
        self.mapped_delay(receiver, SlantMapping::BlackEisner.factors(elevation_deg)?)
    }

    fn mapped_delay(self, receiver: Geodetic, [dry, wet]: [f64; 2]) -> Option<SlantDelay> {
        // The pressure applies at receiver height, with no sea-level reduction.
        let gravity = 1.0
            - 0.00266 * (2.0 * receiver.latitude_deg.to_radians()).cos()
            - 0.00028 * receiver.height_m / 1000.0;
        let hydrostatic_m = dry * 0.0022768 * self.pressure_hpa / gravity;
        let wet_m = self.wet_zenith_m.map(|zenith| wet * zenith);
        (hydrostatic_m.is_finite()
            && hydrostatic_m > 0.0
            && wet_m.map_or(true, |value| value.is_finite() && value >= 0.0))
        .then_some(SlantDelay {
            hydrostatic_m,
            wet_m,
            remaining_wet_delay_m: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chao_separates_dry_and_wet_mapping_including_the_wet_bound() {
        let weather = Weather {
            source: "synthetic fixture".into(),
            available_gps_s: 110.0,
            valid_from_gps_s: 100.0,
            valid_until_gps_s: 120.0,
            pressure_hpa: 1000.0,
            temperature_k: Some(290.0),
            vapor_pressure_hpa: Some(12.0),
            wet_zenith_delay_budget: Some(WetZenithDelayBudget {
                source: "synthetic independent bound".into(),
                zenith_delay_m: [0.1, 0.2],
            }),
        };
        let receiver = Geodetic { latitude_deg: 45.0, longitude_deg: 0.0, height_m: 0.0 };
        let chao = |elevation| weather.slant_with_mapping(receiver, elevation, SlantMapping::Chao);
        let zenith = chao(90.0).unwrap();
        assert_eq!(zenith.hydrostatic_m, weather.slant(receiver, 90.0).unwrap().hydrostatic_m);
        let at_six = chao(6.0).unwrap();
        let dry_ratio = at_six.hydrostatic_m / zenith.hydrostatic_m;
        let wet_ratio = at_six.wet_m.unwrap() / zenith.wet_m.unwrap();
        assert!((dry_ratio - 8.76523931825844).abs() < 1e-12);
        assert!((wet_ratio - 9.311432013994468).abs() < 1e-12);
        let bound = at_six.remaining_wet_delay_m.unwrap();
        assert!((bound[1] - bound[0] - 0.1 * wet_ratio).abs() < 1e-12);
        assert!(chao(5.99).is_none() && chao(f64::NAN).is_none());
        assert!(weather.slant(receiver, 5.99).is_some());
        let pressure_only = Weather { temperature_k: None, vapor_pressure_hpa: None, ..weather };
        let delay = pressure_only.slant_with_mapping(receiver, 6.0, SlantMapping::Chao).unwrap();
        assert_eq!(delay.hydrostatic_m, at_six.hydrostatic_m);
        assert!(delay.wet_m.is_none());
        assert!((delay.remaining_wet_delay_m.unwrap()[0] - 0.1 * wet_ratio).abs() < 1e-12);
    }

    #[test]
    fn maps_dry_and_wet_terms_and_respects_weather_support() {
        let mut weather = Weather {
            source: "synthetic fixture".into(),
            available_gps_s: 110.0,
            valid_from_gps_s: 100.0,
            valid_until_gps_s: 120.0,
            pressure_hpa: 1000.0,
            temperature_k: Some(290.0),
            vapor_pressure_hpa: Some(12.0),
            wet_zenith_delay_budget: None,
        };
        let receiver = Geodetic {
            latitude_deg: 45.0,
            longitude_deg: 0.0,
            height_m: 0.0,
        };
        assert!(weather.valid());
        let zenith = weather.slant(receiver, 90.0).unwrap();
        let low = weather.slant(receiver, 15.0).unwrap();
        assert!((zenith.hydrostatic_m - 2.2768).abs() < 1e-10);
        assert!((zenith.wet_m.unwrap() - 0.1196131655).abs() < 1e-9);
        assert!(low.applied_m() > 3.0 * zenith.applied_m());
        assert!(weather.slant(receiver, 5.0).is_none());
        assert_eq!(Weather::at_epoch(std::slice::from_ref(&weather), 109.0).err(),
            Some("覆盖本历元的气象记录尚未到达"));
        assert!(Weather::at_epoch(std::slice::from_ref(&weather), 110.0).is_ok());
        assert_eq!(Weather::at_epoch(std::slice::from_ref(&weather), 120.0).err(),
            Some("缺少覆盖本历元的气象有效时段"));
        assert_eq!(Weather::at_epoch(&[weather.clone(), weather.clone()], 115.0).err(),
            Some("到达且覆盖本历元的气象记录有多条"));
        let mut arrived_after_expiry = weather.clone();
        arrived_after_expiry.available_gps_s = weather.valid_until_gps_s;
        assert!(arrived_after_expiry.valid());
        let records = [arrived_after_expiry, weather.clone()];
        assert!(Weather::at_epoch(&records, 115.0).is_ok_and(|record| record == &weather));
        assert!(Weather::at_epoch(&records[..1], 115.0).is_err());
        let whole_gps_second = 1_394_496_030;
        let record = Weather { available_gps_s: whole_gps_second as f64,
            valid_from_gps_s: (whole_gps_second - 1) as f64,
            valid_until_gps_s: (whole_gps_second + 1) as f64, ..weather.clone() };
        let records = std::slice::from_ref(&record);
        assert!(Weather::at_epoch_parts(records, whole_gps_second - 1, 999_999_999_999).is_err());
        assert!(Weather::at_epoch_parts(records, whole_gps_second, 0).is_ok());
        assert!(Weather::at_epoch_parts(records, whole_gps_second, 999_999_999_999).is_ok());
        assert!(Weather::at_epoch_parts(records, whole_gps_second + 1, 0).is_err());
        weather.vapor_pressure_hpa = None;
        assert!(weather.slant(receiver, 90.0).unwrap().wet_m.is_none());
        assert!(weather
            .slant(receiver, 90.0)
            .unwrap()
            .remaining_wet_delay_m
            .is_none());
        weather.wet_zenith_delay_budget = Some(WetZenithDelayBudget {
            source: "synthetic independent wet delay budget".into(),
            zenith_delay_m: [0.1, 0.2],
        });
        assert_eq!(
            weather.slant(receiver, 90.0).unwrap().remaining_wet_delay_m,
            Some([0.1, 0.2])
        );
        let low = weather
            .slant(receiver, 15.0)
            .unwrap()
            .remaining_wet_delay_m
            .unwrap();
        assert!(low[0] > 0.3 && low[1] > 0.6);
        weather.vapor_pressure_hpa = Some(12.0);
        let estimated = weather.slant(receiver, 90.0).unwrap();
        let wet = estimated.wet_m.unwrap();
        assert_eq!(
            estimated.remaining_wet_delay_m,
            Some([0.1 - wet, 0.2 - wet])
        );
        weather
            .wet_zenith_delay_budget
            .as_mut()
            .unwrap()
            .zenith_delay_m = [0.2, 0.1];
        let invalid = weather.slant(receiver, 90.0).unwrap();
        assert!(invalid.remaining_wet_delay_m.is_none());
        assert_eq!(invalid.applied_m(), estimated.applied_m());
    }
}
