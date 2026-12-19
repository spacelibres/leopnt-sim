//! Export GNSS velocity estimates with their time support and raw dependencies.

use super::{rinex_origin::Mapping, Fix, Vector};
use crate::{navigation::rates::Covariance3, simulation::rinex_observations::RinexObservations};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Serialize)]
pub(super) struct Handoff {
    doppler: Option<Observation>,
    tdcp: Option<Observation>,
}

#[derive(Serialize)]
struct Epoch {
    gps_seconds: i64,
    gps_picoseconds: u64,
    reception_epoch: Option<super::observations::ReferenceEpoch>,
}

impl From<&Fix> for Epoch {
    fn from(fix: &Fix) -> Self {
        Self {
            gps_seconds: fix.gps_seconds,
            gps_picoseconds: fix.gps_picoseconds,
            reception_epoch: fix.reference_epoch,
        }
    }
}

#[derive(Serialize)]
struct Observation {
    kind: &'static str,
    coordinate_frame: &'static str,
    reference_point: &'static str,
    velocity_ecef_m_s: Vector,
    formal_covariance_ecef_m2_s2: Option<Covariance3>,
    covariance_scope: &'static str,
    calibrated_covariance_ecef_m2_s2: Option<Covariance3>,
    interval_start: Option<Epoch>,
    interval_end: Epoch,
    measurement_observations: Option<RinexObservations>,
    rinex_observations: Option<RinexObservations>,
    available_gps: Option<u64>,
    availability_reason: &'static str,
    provenance: &'static str,
}

struct Support<'a> {
    digest: Option<&'a str>,
    current: &'a Fix,
    previous: Option<&'a Fix>,
    index: usize,
}

impl Support<'_> {
    fn records(
        &self,
        satellites: impl Iterator<Item = (usize, String)>,
    ) -> Option<RinexObservations> {
        let mut epochs_by_satellite = BTreeMap::<String, Vec<[usize; 2]>>::new();
        for (index, id) in satellites {
            let intervals = epochs_by_satellite.entry(id).or_default();
            if let Some(last) = intervals
                .last_mut()
                .filter(|last| last[1].checked_add(1) == Some(index))
            {
                last[1] = index;
            } else {
                intervals.push([index, index]);
            }
        }
        let observation_sha256 = self.digest?.to_owned();
        (!epochs_by_satellite.is_empty()).then_some(RinexObservations {
            observation_sha256,
            epochs_by_satellite,
        })
    }

    fn measurement(
        &self,
        satellite: impl Fn(&super::Range) -> bool,
        difference: bool,
    ) -> Option<RinexObservations> {
        let used: Vec<_> = self
            .current
            .ranges
            .iter()
            .filter(|range| satellite(range))
            .map(|range| range.id.clone())
            .collect();
        let end = used.iter().cloned().map(|id| (self.index, id));
        if difference {
            let first = self.index.checked_sub(1)?;
            self.records(used.iter().cloned().map(|id| (first, id)).chain(end))
        } else {
            self.records(end)
        }
    }

    fn dependencies(&self, uses_previous: bool) -> Option<RinexObservations> {
        let retained = |fix: &Fix, index| {
            fix.ranges
                .iter()
                .filter(|range| range.used)
                .map(move |range| (index, range.id.clone()))
                .collect::<Vec<_>>()
        };
        let previous = if uses_previous {
            retained(self.previous?, self.index.checked_sub(1)?)
        } else {
            Vec::new()
        };
        self.records(
            previous
                .into_iter()
                .chain(retained(self.current, self.index)),
        )
    }
}

impl Handoff {
    pub(super) fn from_fix(
        current: &Fix,
        previous: Option<&Fix>,
        index: usize,
        digest: Option<&str>,
    ) -> Self {
        let support = Support {
            digest,
            current,
            previous,
            index,
        };
        let doppler = current.velocity.ecef_m_s.map(|velocity| {
            let uses_previous = current
                .ranges
                .iter()
                .any(|range| range.doppler_used && range.atmospheric_range_rate_m_s.is_some());
            Observation::new(
                "instantaneous_doppler",
                velocity,
                current.velocity.formal_covariance(),
                None,
                current,
                support.measurement(|range| range.doppler_used, false),
                support.dependencies(uses_previous),
            )
        });
        let tdcp = current
            .tdcp
            .as_ref()
            .zip(previous)
            .and_then(|(solution, first)| {
                Some(Observation::new(
                    "tdcp_interval_mean",
                    solution.average_velocity_ecef_m_s?,
                    solution.formal_covariance_ecef_m2_s2,
                    Some(first),
                    current,
                    support.measurement(|range| range.tdcp_residual_m.is_some(), true),
                    support.dependencies(true),
                ))
            });
        Self { doppler, tdcp }
    }

    pub(super) fn remap(&mut self, mapping: &Mapping) -> Result<(), &'static str> {
        for observation in [&mut self.doppler, &mut self.tdcp].into_iter().flatten() {
            mapping.remap(&mut observation.measurement_observations)?;
            mapping.remap(&mut observation.rinex_observations)?;
        }
        Ok(())
    }
}

impl Observation {
    fn new(
        kind: &'static str,
        velocity_ecef_m_s: Vector,
        formal_covariance_ecef_m2_s2: Option<Covariance3>,
        start: Option<&Fix>,
        end: &Fix,
        measurement_observations: Option<RinexObservations>,
        rinex_observations: Option<RinexObservations>,
    ) -> Self {
        Self {
            kind,
            coordinate_frame: "WGS84_ECEF",
            reference_point: "rinex_receiver_antenna",
            velocity_ecef_m_s,
            formal_covariance_ecef_m2_s2,
            covariance_scope: "formal_conditional_on_code_geometry_and_retained_observations",
            calibrated_covariance_ecef_m2_s2: None,
            interval_start: start.map(Epoch::from),
            interval_end: end.into(),
            measurement_observations,
            rinex_observations,
            available_gps: None,
            availability_reason: "recorded_velocity_delivery_time_missing",
            provenance: "derived",
        }
    }
}
