//! Causal finite-window carrier smoothing on continuous, screened phase arcs.
use super::super::{carrier, rinex, Vector, C};
use super::{
    checked_ecef, code_quality::Residuals, fit_code_epoch, local_enu, pdop, ClockBias, Coordinates,
    Fix, RangeObservation, Uncertainty, MAX_GEOMETRY_DOP,
};
use serde::Serialize;
use std::collections::{BTreeMap, VecDeque};

pub(crate) type Stamp = i128;
const PICOSECONDS_PER_SECOND: Stamp = 1_000_000_000_000;

#[derive(Clone, Copy)]
pub(crate) struct Sample {
    time: Stamp,
    code_minus_phase_m: f64,
}

#[derive(Clone, Copy)]
pub(crate) struct IonosphereAlignment {
    product_gps_s: f64,
    slant_delay_m: f64,
}

pub(crate) fn age_s(time: Stamp, sample_time: Stamp) -> f64 {
    (time - sample_time) as f64 / PICOSECONDS_PER_SECOND as f64
}

#[derive(Default)]
pub(crate) struct Arc {
    samples: VecDeque<Sample>,
    code_minus_phase_sum_m: f64,
    ionosphere_product_gps_s: Option<f64>,
}

impl Arc {
    pub(crate) fn push(
        &mut self,
        time: Stamp,
        code_m: f64,
        phase_m: f64,
        window_s: f64,
        ionosphere: Option<IonosphereAlignment>,
    ) -> Option<SmoothedRange> {
        let product_gps_s = ionosphere.map(|model| model.product_gps_s);
        if product_gps_s != self.ionosphere_product_gps_s {
            self.samples.clear();
            self.code_minus_phase_sum_m = 0.0;
            self.ionosphere_product_gps_s = product_gps_s;
        }
        // Phase advance has the opposite sign to code delay. Align the modeled
        // phase term with the code before differencing across epochs.
        let aligned_phase_m = phase_m + ionosphere.map_or(0.0, |model| 2.0 * model.slant_delay_m);
        while self
            .samples
            .front()
            .is_some_and(|sample| age_s(time, sample.time) > window_s)
        {
            self.code_minus_phase_sum_m -= self.samples.pop_front()?.code_minus_phase_m;
        }
        let code_minus_phase_m = code_m - aligned_phase_m;
        self.samples.push_back(Sample {
            time,
            code_minus_phase_m,
        });
        self.code_minus_phase_sum_m += code_minus_phase_m;
        let count = self.samples.len();
        let oldest = self.samples.front()?;
        (count > 1).then(|| SmoothedRange {
            sample_count: count,
            history_age_s: age_s(time, oldest.time),
            pseudorange_m: aligned_phase_m + self.code_minus_phase_sum_m / count as f64,
            gps_ionosphere_aligned: product_gps_s.is_some(),
        })
    }
}

#[derive(Serialize)]
pub(crate) struct SmoothedRange {
    sample_count: usize,
    history_age_s: f64,
    pub(crate) pseudorange_m: f64,
    gps_ionosphere_aligned: bool,
}

#[derive(Serialize)]
pub(super) struct Solution {
    status: &'static str,
    reason: &'static str,
    provenance: &'static str,
    rank: usize,
    identifiable_2d: bool,
    condition_number: Option<f64>,
    pdop: Option<f64>,
    uncertainty: Uncertainty,
    missing_inputs: Vec<&'static str>,
    smoothed_satellites: usize,
    clock_biases: Vec<ClockBias>,
    position_ecef_m: Option<Vector>,
    position_wgs84: Option<Coordinates>,
    reference_error_3d_m: Option<f64>,
    reference_up_error_m: Option<f64>,
}

impl Solution {
    fn unavailable() -> Self {
        Self {
            status: "unavailable",
            reason: "当前历元缺少通过检验的伪距位置",
            provenance: "unavailable",
            rank: 0,
            identifiable_2d: false,
            condition_number: None,
            pdop: None,
            uncertainty: Uncertainty::default(),
            missing_inputs: vec!["validated_current_code_and_continuous_carrier"],
            smoothed_satellites: 0,
            clock_biases: Vec::new(),
            position_ecef_m: None,
            position_wgs84: None,
            reference_error_3d_m: None,
            reference_up_error_m: None,
        }
    }
}

pub(super) struct Smoother {
    window_s: f64,
    arcs: BTreeMap<String, Arc>,
}

impl Smoother {
    pub(super) fn new(window_s: f64) -> Self {
        Self {
            window_s,
            arcs: BTreeMap::new(),
        }
    }

    pub(super) fn process(
        &mut self,
        fix: &mut Fix,
        code_residual_limit_m: Option<f64>,
    ) -> Solution {
        let mut result = Solution::unavailable();
        let mut preceding = std::mem::take(&mut self.arcs);
        let Some(seed) = fix.position_ecef_m else {
            return result;
        };
        let stamp = Stamp::from(fix.gps_seconds) * PICOSECONDS_PER_SECOND
            + Stamp::from(fix.gps_picoseconds);
        let gps_model_product = fix
            .gps_ionosphere
            .as_ref()
            .and_then(|model| model.model_product_gps_s);
        let mut groups = [Vec::new(), Vec::new()];
        for range in fix.ranges.iter_mut().filter(|range| range.used) {
            let (Some(raw_m), Some(corrected_m), Some(satellite_m)) = (
                range.observed_pseudorange_m,
                range.corrected_pseudorange_m,
                range.satellite_ecef_at_emission_m,
            ) else {
                continue;
            };
            let gps = range.id.starts_with('G');
            let system = if gps {
                rinex::System::Gps
            } else {
                rinex::System::Bds
            };
            if let Some(phase) = range.observed_carrier_phase.filter(|phase| {
                phase
                    .loss_of_lock_indicator
                    .map_or(true, |flag| flag & 2 == 0)
            }) {
                // A published TDCP residual means this exact satellite pair passed
                // phase, Doppler, ephemeris, time and common geometry checks.
                let mut arc = if range.tdcp_residual_m.is_some() {
                    preceding.remove(&range.id).unwrap_or_default()
                } else {
                    Arc::default()
                };
                let phase_m = phase.cycles * (C / carrier(system) as f64);
                let ionosphere = range.ionospheric_delay_m.zip(gps_model_product).map(
                    |(slant_delay_m, product_gps_s)| IonosphereAlignment {
                        product_gps_s,
                        slant_delay_m,
                    },
                );
                range.carrier_smoothing =
                    arc.push(stamp, raw_m, phase_m, self.window_s, ionosphere);
                self.arcs.insert(range.id.clone(), arc);
            }
            let offset_m = range
                .carrier_smoothing
                .as_ref()
                .map_or(0.0, |smoothed| smoothed.pseudorange_m - raw_m);
            result.smoothed_satellites += usize::from(range.carrier_smoothing.is_some());
            groups[usize::from(!gps)].push(RangeObservation {
                satellite_m,
                pseudorange_m: corrected_m + offset_m - range.ionospheric_delay_m.unwrap_or(0.0),
                sigma_m: 1.0,
            });
        }
        if result.smoothed_satellites == 0 {
            result.reason = "缺少窗口内的连续相位历史";
            return result;
        }
        let fit = fit_code_epoch(&groups, seed);
        result.rank = fit.spatial_rank;
        result.condition_number = fit.condition;
        result.pdop = pdop(&fit);
        let Some(point) = fit
            .position
            .filter(|&point| checked_ecef(point))
            .filter(|_| result.pdop.is_some_and(|value| value <= MAX_GEOMETRY_DOP))
        else {
            result.status = "underdetermined";
            result.reason = "相位平滑位置未通过几何门限";
            return result;
        };
        let Some(residuals) = Residuals::evaluate(&groups, point) else {
            result.reason = "相位平滑解的伪距残差不可用";
            return result;
        };
        let sigma_m = residuals.sigma_m();
        if sigma_m
            .zip(code_residual_limit_m)
            .is_some_and(|(sigma, limit)| sigma > limit)
        {
            result.reason = "相位平滑解的伪距残差超限";
            return result;
        }
        if let Some(sigma_m) = sigma_m.filter(|sigma| *sigma > 0.0) {
            result.uncertainty.axes = fit.unit_axes.iter().map(|axis| axis * sigma_m).collect();
            result.uncertainty.range_residual_sigma_m = Some(sigma_m);
        }
        result.status = "available";
        result.reason = "相位平滑伪距的当前历元位置";
        result.provenance = "derived";
        result.identifiable_2d = true;
        result.missing_inputs.clear();
        result.position_ecef_m = Some(point);
        result.position_wgs84 = Some(point.into());
        result.clock_biases = residuals
            .groups
            .into_iter()
            .enumerate()
            .filter_map(|(index, group)| {
                group.map(|group| ClockBias {
                    system: [rinex::System::Gps, rinex::System::Bds][index],
                    bias_m: group.clock_m,
                    provenance: "fitted_nuisance",
                })
            })
            .collect();
        if let Some(error) = &fix.reference_error {
            let enu = local_enu(error.reference_ecef_m, point);
            result.reference_error_3d_m = Some(enu.range_m);
            result.reference_up_error_m = Some(enu.up_m);
        }
        result
    }
}

#[derive(Serialize)]
pub(super) struct Summary {
    window_s: f64,
    available_epochs: usize,
    paired_reference_epochs: usize,
    baseline_rmse_3d_m: Option<f64>,
    smoothed_rmse_3d_m: Option<f64>,
    baseline_p95_3d_m: Option<f64>,
    smoothed_p95_3d_m: Option<f64>,
    baseline_up_rmse_m: Option<f64>,
    smoothed_up_rmse_m: Option<f64>,
}

pub(super) fn summarize(window_s: f64, epochs: &[Fix]) -> Summary {
    let mut available_epochs = 0;
    let mut paired_spatial = [Vec::new(), Vec::new()];
    let mut up_sum_squares = [0.0; 2];
    for (epoch, smoothed) in epochs.iter().filter_map(|epoch| {
        epoch
            .carrier_smoothing
            .as_ref()
            .map(|smoothed| (epoch, smoothed))
    }) {
        available_epochs += usize::from(smoothed.position_ecef_m.is_some());
        if let (Some(base), Some(spatial), Some(up)) = (
            &epoch.reference_error,
            smoothed.reference_error_3d_m,
            smoothed.reference_up_error_m,
        ) {
            paired_spatial[0].push(base.spatial_m);
            paired_spatial[1].push(spatial);
            up_sum_squares[0] += base.up_m.powi(2);
            up_sum_squares[1] += up.powi(2);
        }
    }
    let count = paired_spatial[0].len();
    let rms = |ss: f64| (count > 0).then(|| (ss / count as f64).sqrt());
    let [(baseline_rmse_3d_m, baseline_p95_3d_m), (smoothed_rmse_3d_m, smoothed_p95_3d_m)] =
        paired_spatial.map(|mut values| {
            values.sort_unstable_by(f64::total_cmp);
            (
                rms(values.iter().map(|value| value.powi(2)).sum()),
                (count > 0).then(|| values[(95 * count).div_ceil(100) - 1]),
            )
        });
    Summary {
        window_s,
        available_epochs,
        paired_reference_epochs: count,
        baseline_rmse_3d_m,
        smoothed_rmse_3d_m,
        baseline_p95_3d_m,
        smoothed_p95_3d_m,
        baseline_up_rmse_m: rms(up_sum_squares[0]),
        smoothed_up_rmse_m: rms(up_sum_squares[1]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn advances_to_current_epoch_and_expires_samples_by_precise_age() {
        let mut arc = Arc::default();
        let start = 1_480_241_495 * PICOSECONDS_PER_SECOND;
        // The constant carrier ambiguity cancels while the current phase carries motion.
        assert!(arc.push(start, 102.0, 1000.0, 1.0, None).is_none());
        let mid = arc
            .push(start + PICOSECONDS_PER_SECOND, 110.0, 1010.0, 1.0, None)
            .unwrap();
        assert_eq!(mid.sample_count, 2);
        assert_eq!(mid.history_age_s, 1.0);
        assert_eq!(mid.pseudorange_m, 111.0);
        let end = arc
            .push(
                start + PICOSECONDS_PER_SECOND + 125,
                112.0,
                1010.0,
                1.0,
                None,
            )
            .unwrap();
        assert_eq!(end.sample_count, 2);
        assert_eq!(end.history_age_s, 125e-12);
        assert_eq!(end.pseudorange_m, 111.0);
    }

    #[test]
    fn aligns_modeled_ionosphere_and_restarts_when_the_model_changes() {
        let mut raw = Arc::default();
        let mut corrected = Arc::default();
        let model = |product_gps_s, slant_delay_m| {
            Some(IonosphereAlignment {
                product_gps_s,
                slant_delay_m,
            })
        };
        assert!(raw.push(0, 101.0, 999.0, 2.0, None).is_none());
        assert!(corrected
            .push(0, 101.0, 999.0, 2.0, model(1.0, 1.0))
            .is_none());
        let raw = raw
            .push(PICOSECONDS_PER_SECOND, 102.0, 1002.0, 2.0, None)
            .unwrap();
        let aligned = corrected
            .push(PICOSECONDS_PER_SECOND, 102.0, 1002.0, 2.0, model(1.0, 0.0))
            .unwrap();
        assert_eq!(raw.pseudorange_m, 103.0);
        assert_eq!(aligned.pseudorange_m, 102.0);
        assert!(aligned.gps_ionosphere_aligned);
        assert!(corrected
            .push(
                2 * PICOSECONDS_PER_SECOND,
                104.0,
                1004.0,
                2.0,
                model(2.0, 0.0)
            )
            .is_none());
        assert!(corrected
            .push(3 * PICOSECONDS_PER_SECOND, 106.0, 1006.0, 2.0, None)
            .is_none());
    }
}
