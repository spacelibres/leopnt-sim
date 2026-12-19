//! Independent inputs for a diagnostic virtual signal and its receiver.
use super::{
    code, light_path,
    positioning::ionosphere,
    receiver::RangeSample,
    rinex::{BroadcastIonosphere, Ephemeris, System},
    Vector, C,
};
use crate::{
    geodesy::{ecef_to_geodetic, local_enu},
    simulation::atmosphere::{SlantDelay, Weather},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Settings {
    pub(super) inject: Option<Injection>,
    pub(super) correct: Option<Correction>,
}

impl Settings {
    pub(super) fn valid(&self) -> bool {
        self.inject.as_ref().map_or(true, Injection::valid)
            && self.correct.as_ref().map_or(true, |correction| {
                correction
                    .troposphere
                    .as_ref()
                    .map_or(true, |weather| weather.iter().all(Weather::valid))
            })
    }

    pub(super) fn wants_ionosphere_models(&self) -> bool {
        self.correct
            .as_ref()
            .is_some_and(|correct| correct.gps_ionosphere || correct.bds_ionosphere)
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Injection {
    schema: String,
    pub(super) source: String,
    valid_from_elapsed_s: f64,
    valid_until_elapsed_s: f64,
    links: BTreeMap<String, InjectedLink>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct InjectedLink {
    ionosphere: Option<DelayAndRate>,
    troposphere: Option<DelayAndRate>,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct DelayAndRate {
    delay_at_start_m: f64,
    rate_m_s: f64,
}

impl DelayAndRate {
    fn at(self, elapsed_from_start_s: f64) -> f64 {
        self.delay_at_start_m + self.rate_m_s * elapsed_from_start_s
    }

    fn valid(self, duration_s: f64) -> bool {
        [self.delay_at_start_m, self.at(duration_s)]
            .into_iter()
            .all(|value| value.is_finite() && value >= 0.0)
            && self.rate_m_s.abs() < C / 4.0
    }
}

/// Positive ionospheric group delay advances the phase. Neutral delay
/// retards both. A missing component describes the declared test subset.
#[derive(Clone, Copy, Serialize)]
pub(super) struct Effects {
    ionospheric_delay_m: Option<f64>,
    neutral_delay_m: Option<f64>,
    pub(super) code_delay_m: f64,
    pub(super) phase_delay_m: f64,
}

impl Effects {
    fn new(ionospheric_delay_m: Option<f64>, neutral_delay_m: Option<f64>) -> Self {
        let ionosphere = ionospheric_delay_m.unwrap_or(0.0);
        let neutral = neutral_delay_m.unwrap_or(0.0);
        Self {
            ionospheric_delay_m,
            neutral_delay_m,
            code_delay_m: neutral + ionosphere,
            phase_delay_m: neutral - ionosphere,
        }
    }
}

#[derive(Serialize)]
pub(super) struct InjectedEffects {
    reason: &'static str,
    pub(super) delay: Option<Effects>,
    pub(super) code_rate_m_s: Option<f64>,
    pub(super) phase_rate_m_s: Option<f64>,
}

impl Injection {
    fn valid(&self) -> bool {
        let duration = self.valid_until_elapsed_s - self.valid_from_elapsed_s;
        self.schema == "leopnt.gnss-iq-atmosphere/v1"
            && !self.source.trim().is_empty()
            && self.valid_from_elapsed_s.is_finite()
            && self.valid_from_elapsed_s >= 0.0
            && duration.is_finite()
            && duration > 0.0
            && !self.links.is_empty()
            && self.links.iter().all(|(id, link)| {
                let supported = match id.as_bytes() {
                    [system @ (b'G' | b'C'), tens @ b'0'..=b'9', ones @ b'0'..=b'9'] => {
                        let system = if *system == b'G' {
                            System::Gps
                        } else {
                            System::Bds
                        };
                        code::supported(system, (*tens - b'0') * 10 + (*ones - b'0'))
                    }
                    _ => false,
                };
                supported
                    && (link.ionosphere.is_some() || link.troposphere.is_some())
                    && link.ionosphere.map_or(true, |law| law.valid(duration))
                    && link.troposphere.map_or(true, |law| law.valid(duration))
                    && link.ionosphere.zip(link.troposphere).map_or(
                        true,
                        |(ionosphere, neutral)| {
                            [0.0, duration]
                                .into_iter()
                                .all(|time| (ionosphere.at(time) + neutral.at(time)).is_finite())
                        },
                    )
            })
    }

    pub(super) fn at(&self, id: &str, at: f64, aperture_s: f64) -> InjectedEffects {
        let unavailable = |reason| InjectedEffects {
            reason,
            delay: None,
            code_rate_m_s: None,
            phase_rate_m_s: None,
        };
        let Some(link) = self.links.get(id) else {
            return unavailable("卫星未列入此诊断注入");
        };
        if at < self.valid_from_elapsed_s || at + aperture_s > self.valid_until_elapsed_s {
            return unavailable("诊断注入时段未覆盖整个 IQ 窗");
        }
        let time = at - self.valid_from_elapsed_s;
        let delay = Effects::new(
            link.ionosphere.map(|law| law.at(time)),
            link.troposphere.map(|law| law.at(time)),
        );
        let ionosphere_rate = link.ionosphere.map_or(0.0, |law| law.rate_m_s);
        let neutral_rate = link.troposphere.map_or(0.0, |law| law.rate_m_s);
        InjectedEffects {
            reason: "按显式诊断输入生成传播偏差",
            delay: Some(delay),
            code_rate_m_s: Some(neutral_rate + ionosphere_rate),
            phase_rate_m_s: Some(neutral_rate - ionosphere_rate),
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Correction {
    #[serde(default)]
    gps_ionosphere: bool,
    #[serde(default)]
    bds_ionosphere: bool,
    troposphere: Option<Vec<Weather>>,
}

#[derive(Clone, Default, PartialEq)]
pub(super) struct AppliedProducts {
    model: Option<BroadcastIonosphere>,
    weather: Option<Weather>,
}

#[derive(Serialize)]
pub(super) struct AppliedCorrection {
    pub(super) id: String,
    ionosphere_status: &'static str,
    ionosphere_model: Option<BroadcastIonosphere>,
    troposphere_status: &'static str,
    weather_source: Option<String>,
    tropospheric_delay: Option<SlantDelay>,
    pub(super) delay: Option<Effects>,
    #[serde(skip)]
    pub(super) products: AppliedProducts,
}

impl Correction {
    pub(super) fn for_range(
        &self,
        models: &[(BroadcastIonosphere, Option<f64>)],
        ephemeris: Ephemeris,
        receiver: Vector,
        gps_s: f64,
        sample: &mut RangeSample,
    ) -> AppliedCorrection {
        let (_, point, _) = light_path(ephemeris, gps_s, receiver);
        let enu = local_enu(receiver, point);
        let geodetic = ecef_to_geodetic(receiver);
        let enabled = match ephemeris.system {
            System::Gps => self.gps_ionosphere,
            System::Bds => self.bds_ionosphere,
            System::Other => false,
        };
        let ionosphere = if enabled {
            ionosphere::at_epoch(models, ephemeris.system, gps_s).and_then(|model| {
                let azimuth = enu.azimuth_deg(receiver).ok_or("电离层路径方位不可用")?;
                let delay = ionosphere::klobuchar(
                    model,
                    gps_s,
                    geodetic.latitude_deg,
                    geodetic.longitude_deg,
                    azimuth,
                    enu.elevation_deg,
                )
                .ok_or("电离层模型超出适用范围")?;
                Ok((model, delay))
            })
        } else {
            Err("未启用该星座的电离层改正")
        };
        let troposphere = self
            .troposphere
            .as_deref()
            .ok_or("未启用对流层改正")
            .and_then(|records| {
                let weather = Weather::at_epoch(records, gps_s)?;
                let delay = weather
                    .slant(geodetic, enu.elevation_deg)
                    .filter(|delay| delay.applied_m().is_finite())
                    .ok_or("接收端位置或仰角超出对流层模型支持范围")?;
                Ok((weather, delay))
            });
        let ionosphere_delay = ionosphere.ok().map(|(_, delay)| delay);
        let neutral_delay = troposphere
            .as_ref()
            .ok()
            .map(|(_, delay)| delay.applied_m());
        let delay = (ionosphere_delay.is_some() || neutral_delay.is_some())
            .then(|| Effects::new(ionosphere_delay, neutral_delay));
        if let Some(delay) = delay {
            sample.observation.pseudorange_m -= delay.code_delay_m;
            sample.carrier_phase_m -= delay.phase_delay_m;
        }
        let model = ionosphere.ok().map(|(model, _)| model);
        let weather = troposphere
            .as_ref()
            .ok()
            .map(|(weather, _)| Weather {
                wet_zenith_delay_budget: None,
                ..(*weather).clone()
            });
        AppliedCorrection {
            id: sample.id.clone(),
            ionosphere_status: ionosphere.err().unwrap_or("已应用广播电离层改正"),
            ionosphere_model: model,
            troposphere_status: troposphere.as_ref().map_or_else(
                |reason| *reason,
                |(_, delay)| {
                    if delay.wet_m.is_some() {
                        "已应用静力和湿延迟改正"
                    } else {
                        "已应用静力改正，湿参数缺失"
                    }
                },
            ),
            weather_source: weather.as_ref().map(|weather| weather.source.clone()),
            tropospheric_delay: troposphere.ok().map(|(_, delay)| delay),
            delay,
            products: AppliedProducts { model, weather },
        }
    }
}
