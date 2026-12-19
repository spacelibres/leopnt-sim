//! Compare a bounded relative C/N0 weight on the already accepted Doppler rows.
use super::{
    super::validation::percentile, fit_rates, integrity, norm, rates, Range, Serialize, Vector,
    Velocity,
};
use std::collections::BTreeMap;

const WEIGHT_SPAN_DB: f64 = 10.0;

#[derive(Serialize)]
struct WeightedSatellite {
    satellite: String,
    cn0_db_hz: f64,
    relative_weight: f64,
}

#[derive(Serialize)]
pub(in crate::simulation::gnss_broadcast::positioning) struct Comparison {
    status: &'static str,
    satellites: Vec<WeightedSatellite>,
    weighted: Option<Velocity>,
    #[serde(skip)]
    equal_velocity: Option<Vector>,
    #[serde(skip_serializing_if = "Option::is_none")]
    primary_selection: Option<PrimarySelection>,
}

#[derive(Serialize)]
struct PrimarySelection {
    status: &'static str,
    candidate_unweighted_sigma_m_s: Option<f64>,
}

impl Comparison {
    pub(super) fn select_primary(&mut self, equal: &mut Velocity, limit: Option<f64>) {
        let sigma = self.weighted.as_ref().and_then(integrity::sigma);
        let select = || -> Result<Velocity, &'static str> {
            let weighted = self
                .weighted
                .as_ref()
                .filter(|fit| fit.ecef_m_s.is_some())
                .ok_or(self.status)?;
            if self.satellites.iter().all(|row| row.relative_weight == 1.0) {
                return Err("uniform_cn0_weights");
            }
            if let Some(limit) = limit {
                let raw_sigma = sigma.ok_or("weighted_insufficient_redundancy")?;
                if raw_sigma > limit {
                    return Err("weighted_residual_exceeds_limit");
                }
            }
            let audit = equal
                .residual_check
                .as_ref()
                .map(|audit| {
                    audit.check_exclusion(weighted).map(|error| audit.rechecked(sigma, error))
                })
                .transpose()?;
            let mut fit = weighted.clone();
            fit.residual_check = audit;
            fit.uses_cn0_weights = true;
            fit.reason = "按载噪比加权的同历元多普勒速度解";
            Ok(fit)
        };
        let status = match select() {
            Ok(weighted) => {
                *equal = weighted;
                "applied"
            }
            Err(reason) => reason,
        };
        self.primary_selection = Some(PrimarySelection {
            status,
            candidate_unweighted_sigma_m_s: sigma,
        });
    }
}

pub(super) fn compare(
    baseline: &Velocity,
    mut groups: [Vec<rates::Observation>; 2],
    indices: &[Vec<usize>; 2],
    ranges: &[Range],
) -> Comparison {
    let mut comparison = Comparison {
        status: "baseline_velocity_unavailable",
        satellites: Vec::new(),
        weighted: None,
        equal_velocity: baseline.ecef_m_s,
        primary_selection: None,
    };
    if baseline.ecef_m_s.is_none() {
        return comparison;
    }

    let mut samples = Vec::new();
    for (rows, indices) in groups.iter_mut().zip(indices) {
        if rows.len() < 2 {
            rows.clear();
            continue;
        }
        for (row, &index) in rows.iter_mut().zip(indices) {
            let range = &ranges[index];
            let Some(cn0) = range
                .cn0_db_hz
                .filter(|&value| value.is_finite() && value > 0.0)
            else {
                comparison.status = "missing_declared_cn0";
                return comparison;
            };
            samples.push((row, range.id.as_str(), cn0));
        }
    }
    let strongest = samples
        .iter()
        .map(|sample| sample.2)
        .fold(f64::NEG_INFINITY, f64::max);
    let raw_weight = |cn0: f64| 10_f64.powf((cn0 - strongest).max(-WEIGHT_SPAN_DB) / 10.0);
    let mean = samples
        .iter()
        .map(|sample| raw_weight(sample.2))
        .sum::<f64>()
        / samples.len() as f64;
    for (row, id, cn0) in samples {
        row.weight = raw_weight(cn0) / mean;
        comparison.satellites.push(WeightedSatellite {
            satellite: id.to_owned(),
            cn0_db_hz: cn0,
            relative_weight: row.weight,
        });
    }

    let weighted = fit_rates(&groups, Velocity::awaiting_rates());
    comparison.status = if weighted.ecef_m_s.is_some() {
        "available"
    } else {
        "weighted_velocity_unavailable"
    };
    comparison.weighted = Some(weighted);
    comparison
}

#[derive(Default)]
pub(in crate::simulation::gnss_broadcast::positioning) struct Accumulator {
    epoch_status_counts: BTreeMap<&'static str, usize>,
    errors_m_s: [Vec<f64>; 2],
    primary_selection_counts: BTreeMap<&'static str, usize>,
}

#[derive(Serialize)]
pub(in crate::simulation::gnss_broadcast::positioning) struct Summary {
    order: [&'static str; 2],
    reference_source: &'static str,
    maximum_weight_ratio: f64,
    epoch_status_counts: BTreeMap<&'static str, usize>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    primary_selection_counts: BTreeMap<&'static str, usize>,
    scored_epochs: usize,
    p95_3d_m_s: [Option<f64>; 2],
    rmse_3d_m_s: [Option<f64>; 2],
}

impl Accumulator {
    pub(in crate::simulation::gnss_broadcast::positioning) fn observe(
        &mut self,
        comparison: Option<&Comparison>,
        reference: Option<Vector>,
        requested_primary: bool,
    ) {
        let status = comparison.map_or("missing_code_position", |report| report.status);
        *self.epoch_status_counts.entry(status).or_default() += 1;
        if requested_primary {
            let status = comparison
                .and_then(|report| report.primary_selection.as_ref())
                .map_or("missing_code_position", |selection| selection.status);
            *self.primary_selection_counts.entry(status).or_default() += 1;
        }
        let Some((reference, (baseline, weighted))) =
            reference.zip(comparison.and_then(|report| {
                report
                    .equal_velocity
                    .zip(report.weighted.as_ref()?.ecef_m_s)
            }))
        else {
            return;
        };
        for (errors, velocity) in self.errors_m_s.iter_mut().zip([baseline, weighted]) {
            errors.push(norm(std::array::from_fn(|i| velocity[i] - reference[i])));
        }
    }

    pub(in crate::simulation::gnss_broadcast::positioning) fn finish(
        self,
        reference_source: &'static str,
    ) -> Summary {
        let mut errors = self.errors_m_s;
        let scored_epochs = errors[0].len();
        for values in &mut errors {
            values.sort_unstable_by(f64::total_cmp);
        }
        Summary {
            order: ["equal", "cn0_weighted"],
            reference_source,
            maximum_weight_ratio: 10_f64.powf(WEIGHT_SPAN_DB / 10.0),
            epoch_status_counts: self.epoch_status_counts,
            primary_selection_counts: self.primary_selection_counts,
            scored_epochs,
            p95_3d_m_s: std::array::from_fn(|i| percentile(&errors[i], 95)),
            rmse_3d_m_s: errors.map(|row| {
                (!row.is_empty()).then(|| {
                    (row.iter().map(|error| error * error).sum::<f64>() / row.len() as f64).sqrt()
                })
            }),
        }
    }
}
