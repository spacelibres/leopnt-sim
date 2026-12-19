//! Eligibility and observed coverage for the Doppler atmosphere-rate correction.
use super::{norm, observations, tdcp, validation, velocity, Fix, NavIndex, TroposphereEpoch};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Ord, PartialOrd, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Status {
    MissingAtmosphereModel,
    NoPreviousEpoch,
    MissingCodePosition,
    MissingPairedDoppler,
    MissingReceiverClock,
    MissingNominalInterval,
    PhaseBreak,
    WeatherProductChange,
    UnsupportedInterval,
    NoContinuousAtmosphere,
    NoCorrectedVelocity,
    Applied,
}

#[derive(Serialize)]
pub(super) struct EpochAudit {
    status: Status,
    calculated_rate_satellites: usize,
    applied_rate_satellites: usize,
    #[serde(skip)]
    matched_static_speed_m_s: Option<[f64; 2]>,
}

impl From<Status> for EpochAudit {
    fn from(status: Status) -> Self {
        Self {
            status,
            calculated_rate_satellites: 0,
            applied_rate_satellites: 0,
            matched_static_speed_m_s: None,
        }
    }
}

fn product(weather: Option<&TroposphereEpoch>) -> Option<(&str, [f64; 2])> {
    let weather = weather?;
    weather.source.as_deref().zip(weather.validity_gps_s)
}

pub(super) fn correct(
    current: &mut Fix,
    previous: Option<&Fix>,
    phase_break: bool,
    nominal_interval_s: Option<f64>,
    nav: &NavIndex,
    atmosphere_enabled: bool,
    rate_policy: velocity::Policy,
) -> EpochAudit {
    if !atmosphere_enabled {
        return Status::MissingAtmosphereModel.into();
    }
    let Some(previous) = previous else {
        return Status::NoPreviousEpoch.into();
    };
    let Some(point) = current.position_ecef_m else {
        return Status::MissingCodePosition.into();
    };
    if !current
        .ranges
        .iter()
        .any(|range| range.used && range.observed_doppler_hz.is_some())
    {
        return Status::MissingPairedDoppler.into();
    }
    let Some((now, old)) = current.reference_epoch.zip(previous.reference_epoch) else {
        return Status::MissingReceiverClock.into();
    };
    let Some(cadence_s) = nominal_interval_s else {
        return Status::MissingNominalInterval.into();
    };
    if phase_break {
        return Status::PhaseBreak.into();
    }
    if product(current.troposphere.as_ref()) != product(previous.troposphere.as_ref()) {
        return Status::WeatherProductChange.into();
    }
    let interval_s = now.interval_s_since(old);
    let recorded_interval_s = observations::gps_interval_s(
        (previous.gps_seconds, previous.gps_picoseconds),
        (current.gps_seconds, current.gps_picoseconds),
    );
    if !tdcp::supported_interval(interval_s, Some(recorded_interval_s))
        || interval_s > 1.5 * cadence_s
    {
        return Status::UnsupportedInterval.into();
    }

    let previous_by_satellite: BTreeMap<_, _> = previous
        .ranges
        .iter()
        .map(|row| (row.id.as_str(), row))
        .collect();
    for row in current
        .ranges
        .iter_mut()
        .filter(|row| row.used && row.observed_doppler_hz.is_some())
    {
        let Some(old) = previous_by_satellite.get(row.id.as_str()) else {
            continue;
        };
        if old.used && old.code == row.code && old.nav_record_index == row.nav_record_index {
            row.atmospheric_range_rate_m_s = row
                .phase_atmosphere_delta(old)
                .ok()
                .flatten()
                .map(|delta| delta / interval_s)
                .filter(|rate| rate.is_finite());
        }
    }
    let calculated = current
        .ranges
        .iter()
        .filter(|row| row.atmospheric_range_rate_m_s.is_some())
        .count();
    if calculated == 0 {
        return Status::NoContinuousAtmosphere.into();
    }

    let baseline = current
        .velocity
        .ecef_m_s
        .map(norm)
        .filter(|speed| speed.is_finite());
    let baseline_used_cn0 = current.velocity.uses_cn0_weights;
    let baseline_satellites: Vec<_> = current
        .ranges
        .iter()
        .map(|range| range.doppler_used)
        .collect();
    let ephemerides: Vec<_> = current
        .ranges
        .iter()
        .map(|row| nav.orbits.get(&row.id)?.get(row.nav_record_index?).copied())
        .collect();
    (current.velocity, current.doppler_cn0) =
        velocity::solve(&mut current.ranges, &ephemerides, point, rate_policy);
    let applied = current.velocity.ecef_m_s.map_or(0, |_| {
        current
            .ranges
            .iter()
            .filter(|row| row.doppler_used && row.atmospheric_range_rate_m_s.is_some())
            .count()
    });
    let corrected = current
        .velocity
        .ecef_m_s
        .map(norm)
        .filter(|speed| speed.is_finite());
    let identical_satellites = current
        .ranges
        .iter()
        .map(|range| range.doppler_used)
        .eq(baseline_satellites);
    EpochAudit {
        status: if applied > 0 {
            Status::Applied
        } else {
            Status::NoCorrectedVelocity
        },
        calculated_rate_satellites: calculated,
        applied_rate_satellites: applied,
        matched_static_speed_m_s: baseline
            .zip(corrected)
            .filter(|_| {
                applied > 0
                    && identical_satellites
                    && baseline_used_cn0 == current.velocity.uses_cn0_weights
            })
            .map(|(before, after)| [before, after]),
    }
}

#[derive(Serialize)]
pub(super) struct Summary {
    assessed_epochs: usize,
    applied_velocity_epochs: usize,
    applied_satellite_epochs: usize,
    epoch_status_counts: BTreeMap<Status, usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    static_reference: Option<StaticScores>,
}

#[derive(Serialize)]
struct StaticScores {
    paired_epochs: usize,
    speed_p95_before_m_s: Option<f64>,
    speed_p95_after_m_s: Option<f64>,
}

pub(super) fn summarize(epochs: &[Fix], has_static_reference: bool) -> Summary {
    let mut result = Summary {
        assessed_epochs: 0,
        applied_velocity_epochs: 0,
        applied_satellite_epochs: 0,
        epoch_status_counts: BTreeMap::new(),
        static_reference: None,
    };
    let mut static_speeds = [Vec::new(), Vec::new()];
    for audit in epochs
        .iter()
        .filter_map(|row| row.doppler_atmosphere.as_ref())
    {
        result.assessed_epochs += 1;
        result.applied_velocity_epochs += usize::from(audit.applied_rate_satellites > 0);
        result.applied_satellite_epochs += audit.applied_rate_satellites;
        *result.epoch_status_counts.entry(audit.status).or_default() += 1;
        if let Some([before, after]) = audit
            .matched_static_speed_m_s
            .filter(|_| has_static_reference)
        {
            static_speeds[0].push(before);
            static_speeds[1].push(after);
        }
    }
    if has_static_reference {
        for values in &mut static_speeds {
            values.sort_unstable_by(f64::total_cmp);
        }
        result.static_reference = Some(StaticScores {
            paired_epochs: static_speeds[0].len(),
            speed_p95_before_m_s: validation::percentile(&static_speeds[0], 95),
            speed_p95_after_m_s: validation::percentile(&static_speeds[1], 95),
        });
    }
    result
}
