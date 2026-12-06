//! Aided GNSS acquisition and navigation from the simulated ADC bands.
//!
//! The receiver knows the broadcast ephemerides and nominal ADC epoch.
//! It only gets a 10 km grid of the starting position to resolve the integer
//! millisecond ambiguity of the repeating ranging codes.
use super::{
    carrier, code, interference, light_path, orbit, propagation, quality,
    rinex::{Ephemeris, System},
    scale, sub, Band, Track, Vector, C,
};
use crate::{
    complex::Complex64,
    fft::Fft,
    navigation::{refine_ranges, vertical_sigma_m, RangeObservation, RangeOutcome},
};
use serde::{Deserialize, Serialize};
use std::{cell::RefCell, collections::BTreeMap, sync::OnceLock};

pub(super) const ADC_RATE: u32 = 4_096_000;
const N: usize = (ADC_RATE / 1000) as usize;
pub(super) const COARSE_SEARCH_M: f64 = 12_000.0;
const RESIDUAL_LIMIT_SIGMA: f64 = 5.0;
const SAMPLE_SIGMA_M: f64 = C / (ADC_RATE as f64 * 3.464_101_615_137_754_4);

type CodeSpectrum = (Vec<Complex64>, usize);
thread_local! {
    static SPECTRA: RefCell<BTreeMap<(char, u8), CodeSpectrum>> = RefCell::default();
}

#[derive(Serialize, Default)]
struct Uncertainty {
    axes: Vec<f64>,
    condition_number: Option<f64>,
    vertical_sigma_m: Option<f64>,
}

#[derive(Serialize)]
pub(super) struct Solution {
    pub(super) position_ecef_m: Option<Vector>,
    status: &'static str,
    reason: &'static str,
    rank: usize,
    identifiable_2d: bool,
    uncertainty: Uncertainty,
    missing_inputs: Vec<&'static str>,
    provenance: &'static str,
    pseudoranges: Vec<Observation>,
    clock_bias_m: Option<f64>,
    clock_provenance: &'static str,
}

#[derive(Deserialize, Serialize)]
pub(super) struct RangeSample {
    pub(super) id: String,
    pub(super) raw_pseudorange_m: f64,
    pub(super) psr_peak_ratio: f64,
    #[serde(flatten)]
    pub(super) observation: RangeObservation,
}

#[derive(Serialize)]
struct Observation {
    id: String,
    raw_pseudorange_m: f64,
    psr_peak_ratio: f64,
    postfit_residual_m: Option<f64>,
    used: bool,
    provenance: &'static str,
    #[serde(skip)]
    corrected: RangeObservation,
}

#[derive(Clone, Deserialize, Serialize)]
pub(super) struct CorrectedRange {
    pub(super) id: String,
    #[serde(flatten)]
    pub(super) observation: RangeObservation,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) single_residual_m: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) quality: Option<quality::Factors>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) quality_sigma_m: Option<f64>,
}

#[derive(Serialize)]
pub(super) struct ChannelDiagnostic {
    id: String,
    elevation_deg: f64,
    peak_ratio: Option<f64>,
    single_residual_m: Option<f64>,
    simulation_range_error_m: Option<f64>,
}

impl Solution {
    pub(super) fn major_sigma_m(&self) -> Option<f64> {
        self.uncertainty.axes.first().copied()
    }

    pub(super) fn corrected_ranges(
        &self,
        coarse: Vector,
        elapsed_s: f64,
        preceding: Option<&[quality::PreviousEpoch]>,
    ) -> Vec<CorrectedRange> {
        let eligible: Vec<_> = self
            .pseudoranges
            .iter()
            .filter(|p| p.used || self.status == "underdetermined")
            .collect();
        let reference = preceding.map(|_| {
            [b'G', b'C'].map(|system| {
                quality::peak_reference(
                    eligible
                        .iter()
                        .filter(|p| p.id.as_bytes().first() == Some(&system))
                        .map(|p| p.psr_peak_ratio)
                        .collect(),
                )
            })
        });
        eligible
            .into_iter()
            .map(|p| {
                let quality = preceding.zip(reference).map(|(history, peaks)| {
                    quality::weight(
                        &p.id,
                        coarse,
                        p.corrected.satellite_m,
                        p.psr_peak_ratio,
                        peaks[usize::from(!p.id.starts_with('G'))],
                        elapsed_s,
                        history,
                    )
                });
                CorrectedRange {
                    id: p.id.clone(),
                    observation: p.corrected,
                    single_residual_m: preceding.and(p.postfit_residual_m),
                    quality,
                    quality_sigma_m: quality.map(|q| p.corrected.sigma_m / q.applied.sqrt()),
                }
            })
            .collect()
    }

    pub(super) fn channel_diagnostics(&self, links: &[super::Link]) -> Vec<ChannelDiagnostic> {
        links
            .iter()
            .map(|link| {
                let observation = self
                    .pseudoranges
                    .iter()
                    .find(|observation| observation.id == link.id);
                ChannelDiagnostic {
                    id: link.id.clone(),
                    elevation_deg: link.elevation_deg,
                    peak_ratio: observation.map(|o| o.psr_peak_ratio),
                    single_residual_m: observation.and_then(|o| o.postfit_residual_m),
                    simulation_range_error_m: observation
                        .map(|o| o.raw_pseudorange_m - link.modeled_code_range_m),
                }
            })
            .collect()
    }
}

fn fft() -> &'static Fft {
    static FFT: OnceLock<Fft> = OnceLock::new();
    FFT.get_or_init(|| Fft::new(N))
}

fn match_code(
    iq: &[i16],
    system: System,
    prn: u8,
    reference_s: f64,
    coarse_delay_s: f64,
    doppler_hz: f64,
    tracking: bool,
) -> Option<(f64, f64)> {
    if !matches!(iq.len() / (2 * N), 1 | 2 | 5)
        || iq.len() % (2 * N) != 0
        || iq.iter().all(|v| *v == 0)
    {
        return None;
    }
    let d1 = system == System::Bds && !code::bds_geo(prn);
    let start = reference_s - coarse_delay_s;
    let step_s = 1.0 / f64::from(ADC_RATE);
    let rotation = Complex64::from_polar(1.0, -std::f64::consts::TAU * doppler_hz * step_s);
    let mut phase = Complex64::ONE;
    let wiped: Vec<_> = iq
        .chunks_exact(2)
        .enumerate()
        .map(|(i, pair)| {
            let s = code::secondary(start + i as f64 * step_s, d1);
            let value = Complex64::new(f64::from(pair[0]) * s, f64::from(pair[1]) * s) * phase;
            phase = phase * rotation;
            value
        })
        .collect();
    let mut periods = wiped.chunks_exact(N);
    let mut data = periods.next()?.to_vec();
    // Code-period folding only seeds the FFT. Fractional refinement uses all
    // samples and the Doppler-adjusted chip clock across the whole aperture.
    for period in periods {
        for (sum, &sample) in data.iter_mut().zip(period) {
            *sum += sample;
        }
    }
    fft().forward(&mut data);
    let width = SPECTRA.with(|cell| {
        let mut spectra = cell.borrow_mut();
        let key = (system.code(), prn);
        if let std::collections::btree_map::Entry::Vacant(slot) = spectra.entry(key) {
            let chips = code::chips(system, prn)?;
            let scale = chips.len() as f64 / N as f64;
            let mut replica = (0..N)
                .map(|i| {
                    Complex64::new(
                        code::sample_chip(&chips, i as f64 * scale, scale / 2.0),
                        0.0,
                    )
                })
                .collect::<Vec<_>>();
            fft().forward(&mut replica);
            slot.insert((replica, (1.5 / scale).ceil() as usize));
        }
        let (spectrum, width) = &spectra[&key];
        for (received, local) in data.iter_mut().zip(spectrum) {
            *received = *received * local.conj();
        }
        Some(*width)
    })?;
    fft().inverse(&mut data);
    let energy = |i: isize| {
        let c = data[i.rem_euclid(N as isize) as usize];
        c.re.hypot(c.im)
    };
    let nominal = ((coarse_delay_s - reference_s) * f64::from(ADC_RATE)).rem_euclid(N as f64);
    let middle = nominal.round() as isize;
    let radius = (COARSE_SEARCH_M / (C * step_s)).floor() as isize;
    let candidates = middle - radius..=middle + radius;
    let peak_radius = if tracking { 3 } else { radius };
    let peak = (middle - peak_radius..=middle + peak_radius)
        .max_by(|&a, &b| energy(a).total_cmp(&energy(b)))?;
    if peak.abs_diff(middle) >= peak_radius as usize {
        return None;
    }
    let prompt = energy(peak);
    let sidelobe = candidates
        .filter(|&k| k.abs_diff(peak) > width)
        .map(energy)
        .fold(0.0_f64, f64::max);
    if prompt <= 2.0 * sidelobe || prompt <= f64::MIN_POSITIVE {
        return None;
    }
    // Refine the fractional sample against the ADC aperture pulse.
    let chips = code::chips(system, prn)?;
    let chip_per_sample = chips.len() as f64 / N as f64;
    let rate = 1.0 + doppler_hz / carrier(system) as f64;
    let half_aperture = rate * chip_per_sample / 2.0;
    let matched_power = |offset: f64| {
        let lag = peak as f64 + offset;
        let delay = coarse_delay_s + (lag - nominal) * step_s;
        let tx_clock = reference_s - delay;
        let mut projection = Complex64::ZERO;
        let mut norm = 0.0;
        for (i, &sample) in wiped.iter().enumerate() {
            let dt = i as f64 * step_s;
            let sign = code::secondary(start + dt, d1) * code::secondary(tx_clock + dt * rate, d1);
            let replica = sign
                * code::sample_chip(
                    &chips,
                    (i as f64 * rate - lag) * chip_per_sample,
                    half_aperture,
                );
            projection = projection + sample * replica;
            norm += replica * replica;
        }
        (projection.re * projection.re + projection.im * projection.im) / norm
    };
    let (mut lo, mut hi) = (-0.8, 0.8);
    for _ in 0..9 {
        let left = (2.0 * lo + hi) / 3.0;
        let right = (lo + 2.0 * hi) / 3.0;
        if matched_power(left) > matched_power(right) {
            hi = right;
        } else {
            lo = left;
        }
    }
    let offset = (lo + hi) / 2.0;
    let shift = peak as f64 + offset - nominal;
    if tracking && shift.abs() > 2.5 {
        return None;
    }
    let delay = coarse_delay_s + shift * step_s;
    let ratio = prompt / sidelobe.max(f64::MIN_POSITIVE);
    ratio.is_finite().then_some((delay, ratio))
}

struct Detection {
    ephemeris: Ephemeris,
    clock_correction_s: f64,
    peak_ratio: f64,
}

#[derive(Deserialize)]
pub(super) struct TrackingAid {
    previous: super::isolation::PreviousFix,
    ranges: Vec<TrackedRange>,
}

#[derive(Deserialize)]
struct TrackedRange {
    id: String,
    raw_pseudorange_m: f64,
    psr_peak_ratio: f64,
}

pub(super) struct TrackingContext<'a> {
    previous_position: Vector,
    position: Vector,
    velocity: Vector,
    ranges: &'a [TrackedRange],
}

impl TrackingAid {
    pub(super) fn at(&self, elapsed: f64) -> Option<TrackingContext<'_>> {
        let cycle = (elapsed * 5.0).round();
        if !(1.0..=u32::MAX as f64).contains(&cycle)
            || (elapsed * 5.0 - cycle).abs() > 1e-7
        {
            return None;
        }
        Some(TrackingContext {
            previous_position: self.previous.position_ecef_m,
            position: self.previous.predict(cycle as u32)?,
            velocity: self.previous.velocity_ecef_m_s,
            ranges: &self.ranges,
        })
    }
}

#[derive(Default, Serialize)]
pub(super) struct TrackingReport {
    followed: Vec<String>,
    reacquired: Vec<String>,
    lost: Vec<String>,
}

fn assisted_delay(e: Ephemeris, gps_s: f64, context: &TrackingContext<'_>) -> Option<f64> {
    let id = e.id();
    let prior = context.ranges.iter().find(|range| {
        range.id == id
            && range.psr_peak_ratio.is_finite()
            && range.psr_peak_ratio >= 2.5
            && range.raw_pseudorange_m.is_finite()
            && range.raw_pseudorange_m > 0.0
    })?;
    let last = gps_s - 0.2;
    if !e.available(last - 0.15, last) {
        return None;
    }
    let (sat, _, transit) = light_path(e, last, context.previous_position);
    let residual = prior.raw_pseudorange_m - C * (transit - (sat.clock_s - e.tgd));
    (residual.abs() <= 150.0).then_some(residual / C)
}

fn acquire(
    band: &Band,
    e: Ephemeris,
    gps_s: f64,
    reference_s: f64,
    coarse: Vector,
    tracking: Option<&TrackingContext<'_>>,
    report: &mut TrackingReport,
) -> Option<interference::Acquired<Detection>> {
    if e.system != band.system || !e.available(gps_s - 0.15, gps_s) {
        return None;
    }
    let measure = |rx, rv, prior_offset: Option<f64>| {
        let (state, point, transit) = light_path(e, gps_s, rx);
        let left = orbit(e, gps_s - transit - 0.25);
        let right = orbit(e, gps_s - transit + 0.25);
        let velocity = scale(sub(right.position, left.position), 2.0);
        let range_rate = propagation::range_rate(point, rx, C * transit, transit, velocity, rv)?;
        let doppler =
            carrier(e.system) as f64 * ((right.clock_s - left.clock_s) * 2.0 - range_rate / C);
        let clock_correction_s = state.clock_s - e.tgd;
        let (delay, peak_ratio) = match_code(
            &band.iq,
            e.system,
            e.prn,
            reference_s,
            transit - clock_correction_s + prior_offset.unwrap_or(0.0),
            doppler,
            prior_offset.is_some(),
        )?;
        interference::Acquired::new(
            Detection { ephemeris: e, clock_correction_s, peak_ratio },
            e.system,
            e.prn,
            reference_s,
            delay,
            doppler,
            band.iq.len() / 2,
        )
    };
    if let Some((context, offset)) = tracking.and_then(|t| assisted_delay(e, gps_s, t).map(|offset| (t, offset))) {
        let id = e.id();
        if let Some(channel) = measure(context.position, context.velocity, Some(offset)) {
            report.followed.push(id);
            return Some(channel);
        }
        let fallback = measure(coarse, [0.0; 3], None);
        if fallback.is_some() {
            report.reacquired.push(id);
        } else {
            report.lost.push(id);
        }
        return fallback;
    }
    measure(coarse, [0.0; 3], None)
}

pub(super) fn acquire_ranges<'a>(
    tracks: impl IntoIterator<Item = &'a Track>,
    bands: &[Band],
    gps_s: f64,
    reference_s: f64,
    coarse: Vector,
    tracking: Option<TrackingContext<'_>>,
) -> (Vec<RangeSample>, Option<TrackingReport>) {
    let mut samples = Vec::new();
    let mut report = TrackingReport::default();
    let tracks: Vec<_> = tracks.into_iter().collect();
    for band in bands.iter().filter(|band| band.sample_rate_hz == ADC_RATE) {
        let mut channels: Vec<_> = tracks
            .iter()
            .filter_map(|t| {
                acquire(band, t.eph, gps_s, reference_s, coarse, tracking.as_ref(), &mut report)
            })
            .collect();
        interference::refine(&band.iq, &mut channels);
        for channel in channels {
            let Detection {
                ephemeris: e,
                clock_correction_s,
                peak_ratio,
            } = channel.metadata;
            let corrected_time = channel.delay_s + clock_correction_s;
            let emitted = orbit(e, gps_s - corrected_time);
            let raw_pseudorange_m = C * channel.delay_s;
            samples.push(RangeSample {
                id: e.id(),
                raw_pseudorange_m,
                psr_peak_ratio: peak_ratio,
                observation: RangeObservation {
                    satellite_m: emitted.position,
                    pseudorange_m: raw_pseudorange_m + C * (emitted.clock_s - e.tgd),
                    sigma_m: SAMPLE_SIGMA_M,
                },
            });
        }
    }
    (samples, tracking.map(|_| report))
}

pub(super) fn solve_ranges(samples: &[RangeSample], coarse: Vector) -> Solution {
    let mut result = Solution {
        position_ecef_m: None,
        status: "underdetermined",
        reason: "少于四条独立测距或几何秩不足",
        rank: 0,
        identifiable_2d: false,
        uncertainty: Uncertainty::default(),
        missing_inputs: vec!["four_independent_code_phase_observations"],
        provenance: "unavailable",
        pseudoranges: samples
            .iter()
            .map(|sample| Observation {
                id: sample.id.clone(),
                raw_pseudorange_m: sample.raw_pseudorange_m,
                psr_peak_ratio: sample.psr_peak_ratio,
                postfit_residual_m: None,
                used: false,
                provenance: "measured",
                corrected: sample.observation,
            })
            .collect(),
        clock_bias_m: None,
        clock_provenance: "unavailable",
    };
    if result.pseudoranges.is_empty() {
        result.status = "unavailable";
        result.reason = "没有可确认的 ADC 码相位峰";
        return result;
    }
    let mut selected: Vec<_> = (0..result.pseudoranges.len()).collect();
    loop {
        let input: Vec<_> = selected
            .iter()
            .map(|&index| result.pseudoranges[index].corrected)
            .collect();
        let fit = refine_ranges(
            &input,
            true,
            [coarse[0], coarse[1], coarse[2], 0.0],
            Some(coarse),
            true,
        );
        result.rank = fit.geometry.as_ref().map_or(0, |g| g.rank);
        result.uncertainty.condition_number =
            fit.geometry.as_ref().and_then(|g| g.condition_number);
        let RangeOutcome::Converged(fit) = fit.outcome else {
            return result;
        };
        if let Some((i, _)) = fit
            .normalized_residuals
            .iter()
            .enumerate()
            .filter(|(_, r)| r.abs() > RESIDUAL_LIMIT_SIGMA)
            .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
        {
            if selected.len() <= 4 {
                result.status = "unavailable";
                result.reason = "码相位位置解的测距残差超限";
                return result;
            }
            selected.remove(i);
            continue;
        }
        if !super::checked_ecef(fit.point_m)
            || super::dot(sub(fit.point_m, coarse), sub(fit.point_m, coarse)).sqrt()
                > COARSE_SEARCH_M
        {
            result.status = "unavailable";
            result.reason = "码相位位置解超出公里级辅助范围";
            return result;
        }
        result.status = "available";
        result.reason = "ADC 码相位测距的四状态联合解";
        result.position_ecef_m = Some(fit.point_m);
        result.identifiable_2d = true;
        result.uncertainty.axes = fit.axes.to_vec();
        result.uncertainty.vertical_sigma_m =
            Some(vertical_sigma_m(fit.point_m, fit.covariance_m2));
        result.missing_inputs.clear();
        result.provenance = "derived";
        result.clock_bias_m = Some(fit.clock_bias_m);
        result.clock_provenance = "fitted_nuisance";
        for (index, residual) in selected.into_iter().zip(fit.normalized_residuals) {
            let observation = &mut result.pseudoranges[index];
            observation.used = true;
            observation.postfit_residual_m = Some(residual * observation.corrected.sigma_m);
        }
        return result;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn correlates_adc_slices_and_rejects_an_empty_band() {
        let delay = 0.071_234_531;
        let coarse = delay + 0.000_017;
        let reference = 0.117;
        let doppler = -1441.0;
        for system in [System::Gps, System::Bds] {
            let chips = code::chips(system, 6).unwrap();
            for milliseconds in [1, 2, 5] {
                let mut signal = vec![[0.0; 2]; N * milliseconds];
                code::accumulate(
                    &mut signal,
                    &chips,
                    reference - delay,
                    doppler / carrier(system) as f64,
                    0.2,
                    doppler,
                    1.0,
                    system == System::Bds,
                    Some(ADC_RATE),
                );
                let samples: Vec<_> = signal
                    .into_iter()
                    .flat_map(|pair| pair.map(|v| (8191.0 * v) as i16))
                    .collect();
                let (estimated, ratio) =
                    match_code(&samples, system, 6, reference, coarse, doppler, false).unwrap();
                assert!((estimated - delay).abs() <= 0.5 / f64::from(ADC_RATE));
                assert!(ratio > 2.0);
                let (tracked, _) =
                    match_code(&samples, system, 6, reference, delay, doppler, true).unwrap();
                assert!((tracked - delay).abs() <= 0.5 / f64::from(ADC_RATE));
                let wrong = delay + 14.0 / f64::from(ADC_RATE);
                assert!(match_code(&samples, system, 6, reference, wrong, doppler, true).is_none());
            }
        }
        let absent = solve_ranges(&[], [6_380_000.0, 0.0, 0.0]);
        assert_eq!(absent.status, "unavailable");
        assert!(absent.position_ecef_m.is_none());
    }

    #[test]
    fn removes_overlapping_codes_from_the_same_adc_slice() {
        let reference = 0.117;
        let signals = [
            (1, 0.071_234_531, -1441.0, 1.0, 0.24),
            (6, 0.069_132_852, 2317.0, 0.46, 0.55),
            (7, 0.074_632_914, -1311.0, 0.20, 0.83),
            (9, 0.077_343_787, -4987.0, 0.52, 0.17),
        ];
        for system in [System::Gps, System::Bds] {
            let mut signal = vec![[0.0; 2]; N];
            for (prn, delay, doppler, amplitude, phase) in signals {
                code::accumulate(
                    &mut signal,
                    &code::chips(system, prn).unwrap(),
                    reference - delay,
                    doppler / carrier(system) as f64,
                    phase,
                    doppler,
                    amplitude,
                    system == System::Bds && !code::bds_geo(prn),
                    Some(ADC_RATE),
                );
            }
            let adc: Vec<_> = signal
                .into_iter()
                .flat_map(|pair| pair.map(|v| (8191.0 * v).round() as i16))
                .collect();
            let mut channels: Vec<_> = signals
                .iter()
                .map(|&(prn, delay, doppler, _, _)| {
                    let (estimate, _) =
                        match_code(&adc, system, prn, reference, delay + 0.000_017, doppler, false)
                            .unwrap();
                    interference::Acquired::new(delay, system, prn, reference, estimate, doppler, N)
                        .unwrap()
                })
                .collect();
            let largest_error_m = |channels: &[interference::Acquired<f64>]| {
                channels
                    .iter()
                    .map(|c| C * (c.delay_s - c.metadata).abs())
                    .fold(0.0, f64::max)
            };
            let before = largest_error_m(&channels);
            interference::refine(&adc, &mut channels);
            let after = largest_error_m(&channels);
            assert!(
                after < 0.3 && after < before,
                "{system:?} errors {before} m and {after} m"
            );
        }
    }
}
