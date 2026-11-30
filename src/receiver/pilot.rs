//! Clean carrier-phase estimation from the dedicated edge pilots.
//!
//! The 16 edge pilots carry a known PN15 four-phase reference and no data
//! modulation.  After dividing each pilot by the raw SSS channel estimate and
//! by its PN reference, the remaining phase is the temporal carrier phase plus
//! a clock-induced phase slope across subcarriers.  Summing the two edge groups
//! and removing that slope gives one complex observation per OFDM slot whose
//! argument is the common carrier phase.
//!
//! Unwrapping the per-slot phase and fitting a line gives the residual carrier
//! frequency; a quadratic term gives its rate of change.  Because the estimate
//! uses 16 known pilots in every slot and about 300 slots, it is the least noisy
//! frequency observable in this capture.  No external data is used.

use crate::complex::Complex64;
use crate::receiver::{pilots, SLOT_SECONDS};
use crate::{Error, Result};

/// Number of edge pilots used by the estimator.
pub const PILOT_COUNT: usize = 16;
/// Pilots in the lower edge group, `-496..=-489`.
const LOW_GROUP: usize = 8;
/// Centre of the lower edge group in subcarrier units.
const LOW_CENTRE: f64 = -492.5;
/// Centre of the upper edge group, `488..=495`.
const HIGH_CENTRE: f64 = 491.5;

/// Result of the dedicated pilot-phase analysis for one frame.
#[derive(Clone, Debug, PartialEq)]
pub struct PilotPhase {
    /// First analysed data slot (normally 2).
    pub first_slot: u16,
    /// Number of data slots in the fit.
    pub slots: usize,
    /// Number of pilots per slot.
    pub pilots: usize,
    /// Unwrapped common phase at the first slot, in radians.
    pub phase_intercept_rad: f64,
    /// Residual carrier frequency from the phase slope, in hertz.
    pub frequency_hz: f64,
    /// One-sigma uncertainty of `frequency_hz`, in hertz.
    pub frequency_uncertainty_hz: f64,
    /// RMS of the phase residual after the linear fit, in radians.
    pub phase_residual_rms_rad: f64,
    /// Circular coherence of the detrended phase, in `(0, 1]`.
    pub coherence: f64,
    /// Phase noise inferred from the coherence, `sqrt(-2 ln coherence)`.
    pub phase_noise_rad: f64,
    /// Mean ratio `(|low| + |high|) / sum |pilot|`; 1 means ideal addition.
    pub group_coherence: f64,
    /// Mean residual phase of each pilot relative to the common phase.
    pub per_pilot_phase_rad: Vec<f64>,
    /// Unwrapped common phase for every data slot.
    pub per_slot_phase_rad: Vec<f64>,
    /// Phase residual after removing the linear fit for every data slot.
    pub per_slot_residual_rad: Vec<f64>,
}

impl PilotPhase {
    /// Total measured carrier offset given the frequency used to capture the
    /// grid.  The pilot analysis measures the residual left after that
    /// correction.
    pub fn measured_frequency_hz(&self, capture_frequency_hz: f64) -> f64 {
        capture_frequency_hz + self.frequency_hz
    }
}

/// Linear fit of a measured-frequency series against time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DopplerSeriesFit {
    /// Fitted frequency at the first sample, in hertz.
    pub frequency_hz_at_first: f64,
    /// Fitted slope, in hertz per second.
    pub slope_hz_per_s: f64,
    /// One-sigma uncertainty of the slope, in hertz per second.
    pub slope_uncertainty_hz_per_s: f64,
    /// Weighted RMS of the fit residual, in hertz.
    pub residual_rms_hz: f64,
    /// Chi-square per degree of freedom of the weighted fit.
    pub chi_square_per_dof: f64,
    /// Number of points in the fit.
    pub points: usize,
}

/// Analyse the pilot phase sequence of one captured frame.
///
/// `ratios[s][p]` must be the pilot observation divided by the raw SSS channel
/// and by the PN reference, as returned by
/// [`crate::receiver::equalize::pilot_ratios`].
pub fn analyze(ratios: &[Vec<Complex64>], slots: &[u16]) -> Result<PilotPhase> {
    if ratios.len() != slots.len() {
        return Err(receiver_error("pilot ratios and slot lists differ"));
    }
    if ratios.len() < 8 {
        return Err(receiver_error("too few slots for pilot phase"));
    }

    let mut deltas = Vec::with_capacity(ratios.len());
    let mut group_coherence_sum = 0.0f64;
    for values in ratios {
        if values.len() != PILOT_COUNT {
            return Err(receiver_error("unexpected pilot count"));
        }
        let (phase_low, phase_high, group_coherence) = group_phases(values)?;
        deltas.push(wrap_pi(phase_high - phase_low));
        group_coherence_sum += group_coherence;
    }
    let group_coherence = group_coherence_sum / ratios.len() as f64;

    // The clock-induced phase slope grows with time, so the group phase
    // difference can exceed pi over a whole frame.  Unwrapping it across slots
    // keeps the per-slot slope unambiguous; the absolute phase of each group is
    // not needed, only the slope that aligns the two edge groups.
    unwrap(&mut deltas);
    let mut phases = Vec::with_capacity(ratios.len());
    for (values, &delta) in ratios.iter().zip(&deltas) {
        phases.push(derotated_phase(values, delta / (HIGH_CENTRE - LOW_CENTRE))?);
    }

    unwrap(&mut phases);
    let times: Vec<f64> = slots
        .iter()
        .map(|&slot| f64::from(slot) * SLOT_SECONDS)
        .collect();
    let (centre, scale) = centre_and_scale(&times);
    let centred: Vec<f64> = times.iter().map(|&t| (t - centre) / scale).collect();

    let (intercept_centre, slope_normalised) = linear_fit(&centred, &phases)?;
    let slope = slope_normalised / scale;
    let t_first = (times[0] - centre) / scale;
    let phase_intercept_rad = intercept_centre + slope_normalised * t_first;

    let residuals: Vec<f64> = phases
        .iter()
        .zip(&centred)
        .map(|(&phase, &t)| phase - (intercept_centre + slope_normalised * t))
        .collect();
    let phase_residual_rms_rad = rms(&residuals);
    let coherence = circular_coherence(&residuals);
    let phase_noise_rad = if coherence > 0.0 {
        (-2.0 * coherence.ln()).sqrt()
    } else {
        f64::INFINITY
    };

    let count = centred.len() as f64;
    if centred.len() < 3 {
        return Err(receiver_error("too few slots for frequency uncertainty"));
    }
    let sum_tt: f64 = centred.iter().map(|t| t * t).sum();
    let variance = residuals.iter().map(|r| r * r).sum::<f64>() / (count - 2.0);
    let slope_uncertainty_normalised = (variance / sum_tt).sqrt();
    let frequency_uncertainty_hz =
        slope_uncertainty_normalised / scale / (2.0 * std::f64::consts::PI);

    let per_pilot_phase_rad = per_pilot_phases(ratios, &phases);

    Ok(PilotPhase {
        first_slot: slots[0],
        slots: ratios.len(),
        pilots: PILOT_COUNT,
        phase_intercept_rad,
        frequency_hz: slope / (2.0 * std::f64::consts::PI),
        frequency_uncertainty_hz,
        phase_residual_rms_rad,
        coherence,
        phase_noise_rad,
        group_coherence,
        per_pilot_phase_rad,
        per_slot_phase_rad: phases,
        per_slot_residual_rad: residuals,
    })
}

/// Fit a measured frequency series against time in seconds.
///
/// Each point is weighted by `1 / uncertainty^2`; the slope uncertainty is
/// scaled by the reduced chi-square so that frame-to-frame scatter is not
/// hidden by optimistic formal errors.
pub fn fit_frequency_series(
    times_s: &[f64],
    frequencies_hz: &[f64],
    uncertainties_hz: &[f64],
) -> Result<DopplerSeriesFit> {
    if times_s.len() != frequencies_hz.len()
        || times_s.len() != uncertainties_hz.len()
        || times_s.len() < 3
    {
        return Err(receiver_error(
            "frequency series needs at least three matching points",
        ));
    }
    if times_s.iter().chain(frequencies_hz).any(|x| !x.is_finite()) {
        return Err(receiver_error(
            "frequency series needs finite times and frequencies",
        ));
    }
    let weights: Vec<f64> = uncertainties_hz
        .iter()
        .copied()
        .map(crate::doppler::inverse_variance)
        .collect::<Option<_>>()
        .ok_or_else(|| {
            receiver_error("frequency series needs finite, positive inverse variances")
        })?;
    let (centre, scale) = centre_and_scale(times_s);
    let centred: Vec<f64> = times_s.iter().map(|&t| (t - centre) / scale).collect();

    let sum_w: f64 = weights.iter().sum();
    let sum_wx: f64 = weights.iter().zip(&centred).map(|(w, x)| w * x).sum();
    let sum_wy: f64 = weights.iter().zip(frequencies_hz).map(|(w, y)| w * y).sum();
    let sum_wxx: f64 = weights.iter().zip(&centred).map(|(w, x)| w * x * x).sum();
    let sum_wxy: f64 = weights
        .iter()
        .zip(&centred)
        .zip(frequencies_hz)
        .map(|((w, x), y)| w * x * y)
        .sum();
    let determinant = sum_w * sum_wxx - sum_wx * sum_wx;
    if !determinant.is_finite() || determinant <= 0.0 {
        return Err(receiver_error("weighted fit is singular"));
    }
    let slope_normalised = (sum_w * sum_wxy - sum_wx * sum_wy) / determinant;
    let intercept_centre = (sum_wy - slope_normalised * sum_wx) / sum_w;
    let slope_hz_per_s = slope_normalised / scale;

    let residuals: Vec<f64> = frequencies_hz
        .iter()
        .zip(&centred)
        .map(|(&frequency, &t)| frequency - (intercept_centre + slope_normalised * t))
        .collect();
    let chi_square: f64 = weights.iter().zip(&residuals).map(|(w, r)| w * r * r).sum();
    let degrees = centred.len() as f64 - 2.0;
    let chi_square_per_dof = if degrees > 0.0 {
        chi_square / degrees
    } else {
        f64::NAN
    };
    let scaling = if chi_square_per_dof.is_finite() && chi_square_per_dof > 1.0 {
        chi_square_per_dof.sqrt()
    } else {
        1.0
    };
    let slope_uncertainty_hz_per_s = (sum_w / determinant).sqrt() * scaling / scale;
    let weighted_rms = (chi_square / sum_w).sqrt();
    let t_first = (times_s[0] - centre) / scale;
    let frequency_hz_at_first = intercept_centre + slope_normalised * t_first;

    Ok(DopplerSeriesFit {
        frequency_hz_at_first,
        slope_hz_per_s,
        slope_uncertainty_hz_per_s,
        residual_rms_hz: weighted_rms,
        chi_square_per_dof,
        points: centred.len(),
    })
}

/// Common carrier phase of one slot and the coherence of the two edge groups.
fn group_phases(values: &[Complex64]) -> Result<(f64, f64, f64)> {
    if values.len() != PILOT_COUNT {
        return Err(receiver_error("unexpected pilot count"));
    }
    let mut low = Complex64::ZERO;
    let mut high = Complex64::ZERO;
    let mut total_magnitude = 0.0f64;
    for (index, &value) in values.iter().enumerate() {
        total_magnitude += value.abs();
        if index < LOW_GROUP {
            low += value;
        } else {
            high += value;
        }
    }
    if low.abs() == 0.0 || high.abs() == 0.0 || total_magnitude == 0.0 {
        return Err(receiver_error("pilot groups have no energy"));
    }
    let group_coherence = (low.abs() + high.abs()) / total_magnitude;
    Ok((low.arg(), high.arg(), group_coherence))
}

/// Sum the pilots after removing a per-subcarrier phase slope.
fn derotated_phase(values: &[Complex64], slope: f64) -> Result<f64> {
    if values.len() != PILOT_COUNT {
        return Err(receiver_error("unexpected pilot count"));
    }
    let mut sum = Complex64::ZERO;
    for (index, &value) in values.iter().enumerate() {
        let carrier = f64::from(pilots()[index]);
        sum += value * Complex64::from_polar(1.0, -slope * carrier);
    }
    if sum.abs() == 0.0 {
        return Err(receiver_error("derotated pilots cancel"));
    }
    Ok(sum.arg())
}

/// Mean per-pilot phase relative to the common phase, weighted by magnitude.
fn per_pilot_phases(ratios: &[Vec<Complex64>], common: &[f64]) -> Vec<f64> {
    let mut weighted = [0.0f64; PILOT_COUNT];
    let mut weights = [0.0f64; PILOT_COUNT];
    for (values, &phase) in ratios.iter().zip(common) {
        for (index, &value) in values.iter().enumerate() {
            let magnitude = value.abs();
            weighted[index] += magnitude * wrap_pi(value.arg() - phase);
            weights[index] += magnitude;
        }
    }
    weighted
        .iter()
        .zip(&weights)
        .map(|(&value, &weight)| if weight > 0.0 { value / weight } else { 0.0 })
        .collect()
}

fn centre_and_scale(values: &[f64]) -> (f64, f64) {
    let count = values.len() as f64;
    let centre = values.iter().sum::<f64>() / count;
    let variance = values
        .iter()
        .map(|value| (value - centre).powi(2))
        .sum::<f64>()
        / count;
    let scale = variance.sqrt();
    if scale == 0.0 {
        (centre, 1.0)
    } else {
        (centre, scale)
    }
}

fn linear_fit(x: &[f64], y: &[f64]) -> Result<(f64, f64)> {
    if x.len() != y.len() || x.len() < 2 {
        return Err(receiver_error("least squares needs matching vectors"));
    }
    let count = x.len() as f64;
    let sum_x: f64 = x.iter().sum();
    let sum_y: f64 = y.iter().sum();
    let sum_xx: f64 = x.iter().map(|value| value * value).sum();
    let sum_xy: f64 = x.iter().zip(y).map(|(x, y)| x * y).sum();
    let denominator = count * sum_xx - sum_x * sum_x;
    if denominator == 0.0 {
        return Err(receiver_error("least squares design is singular"));
    }
    let slope = (count * sum_xy - sum_x * sum_y) / denominator;
    let intercept = (sum_y - slope * sum_x) / count;
    Ok((intercept, slope))
}

fn wrap_pi(value: f64) -> f64 {
    let two_pi = 2.0 * std::f64::consts::PI;
    (value + std::f64::consts::PI).rem_euclid(two_pi) - std::f64::consts::PI
}

fn unwrap(values: &mut [f64]) {
    let mut offset = 0.0f64;
    for index in 1..values.len() {
        let difference = values[index] + offset - values[index - 1];
        if difference > std::f64::consts::PI {
            offset -= 2.0 * std::f64::consts::PI;
        } else if difference < -std::f64::consts::PI {
            offset += 2.0 * std::f64::consts::PI;
        }
        values[index] += offset;
    }
}

fn rms(values: &[f64]) -> f64 {
    (values.iter().map(|value| value * value).sum::<f64>() / values.len() as f64).sqrt()
}

fn circular_coherence(residuals: &[f64]) -> f64 {
    let mut sum = Complex64::ZERO;
    for &value in residuals {
        sum += Complex64::from_polar(1.0, value);
    }
    sum.abs() / residuals.len() as f64
}

fn receiver_error(message: &str) -> Error {
    Error::Receiver {
        reason: message.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthesise(
        slots: usize,
        frequency_hz: f64,
        clock_phase_per_carrier: f64,
        noise: f64,
    ) -> (Vec<Vec<Complex64>>, Vec<u16>) {
        let mut ratios = Vec::with_capacity(slots);
        let mut slot_numbers = Vec::with_capacity(slots);
        let mut seed = 1u64;
        for index in 0..slots {
            let slot = (2 + index) as u16;
            slot_numbers.push(slot);
            let time = f64::from(slot) * SLOT_SECONDS;
            let common = 2.0 * std::f64::consts::PI * frequency_hz * time;
            let mut values = Vec::with_capacity(PILOT_COUNT);
            for &pilot in pilots() {
                let phase =
                    common + clock_phase_per_carrier * f64::from(pilot) * time / SLOT_SECONDS;
                let mut value = Complex64::from_polar(1.0, phase);
                if noise > 0.0 {
                    let (re, im) = unit_noise(&mut seed);
                    value += Complex64::new(noise * re, noise * im);
                }
                values.push(value);
            }
            ratios.push(values);
        }
        (ratios, slot_numbers)
    }

    fn unit_noise(seed: &mut u64) -> (f64, f64) {
        let mut next = || {
            *seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((*seed >> 11) as f64) / ((1u64 << 53) as f64) * 2.0 - 1.0
        };
        (next(), next())
    }

    #[test]
    fn recovers_a_clean_phase_ramp() {
        let frequency = 3_217.0;
        let (ratios, slots) = synthesise(200, frequency, 0.0, 0.0);
        let analysis = analyze(&ratios, &slots).unwrap();
        assert!((analysis.frequency_hz - frequency).abs() < 1e-6);
        assert!(analysis.phase_residual_rms_rad < 1e-9);
        assert!((analysis.coherence - 1.0).abs() < 1e-12);
        assert!(analysis.frequency_uncertainty_hz < 1e-6);
    }

    #[test]
    fn clock_slope_does_not_bias_the_common_phase() {
        let frequency = -1_543.0;
        let (ratios, slots) = synthesise(150, frequency, 0.0002, 0.0);
        let analysis = analyze(&ratios, &slots).unwrap();
        assert!((analysis.frequency_hz - frequency).abs() < 1e-6);
        assert!(analysis.phase_residual_rms_rad < 1e-9);
        assert!(
            (analysis.phase_intercept_rad
                - 2.0 * std::f64::consts::PI * frequency * f64::from(slots[0]) * SLOT_SECONDS)
                .abs()
                < 1e-9
        );
    }

    #[test]
    fn coherence_falls_with_phase_noise() {
        let (clean, slots) = synthesise(200, 500.0, 0.0, 0.0);
        let (noisy, _) = synthesise(200, 500.0, 0.0, 0.25);
        let clean = analyze(&clean, &slots).unwrap();
        let noisy = analyze(&noisy, &slots).unwrap();
        assert!(noisy.coherence < clean.coherence);
        assert!(noisy.phase_noise_rad > clean.phase_noise_rad);
        assert!((noisy.frequency_hz - 500.0).abs() < 100.0);
    }

    #[test]
    fn frequency_series_fit_recovers_the_rate() {
        let times: Vec<f64> = (0..10).map(|index| index as f64 * 5.33e-3).collect();
        let frequencies: Vec<f64> = times.iter().map(|time| 120.0 + 35.0 * time).collect();
        let uncertainties = vec![1.0e-3; times.len()];
        let fit = fit_frequency_series(&times, &frequencies, &uncertainties).unwrap();
        assert!((fit.frequency_hz_at_first - 120.0).abs() < 1e-9);
        assert!((fit.slope_hz_per_s - 35.0).abs() < 1e-9);
        assert!(fit.slope_uncertainty_hz_per_s < 0.1);
        assert!(fit.residual_rms_hz < 1e-9);
        assert_eq!(fit.points, 10);
    }

    #[test]
    fn weighted_fit_rejects_missing_precision_and_nonfinite_data() {
        let x = [0.0, 1.0, 2.0];
        for sigma in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert!(fit_frequency_series(&x, &x, &[1.0, sigma, 1.0]).is_err());
        }
        assert!(fit_frequency_series(&x, &[0.0, f64::NAN, 2.0], &[1.0; 3]).is_err());
        assert!(fit_frequency_series(&[0.0; 3], &x, &[1.0; 3]).is_err());
    }

    #[test]
    fn weighted_fit_downweights_a_noisy_point() {
        let times: Vec<f64> = (0..10).map(|index| index as f64 * 5.33e-3).collect();
        let mut frequencies: Vec<f64> = times.iter().map(|time| 120.0 + 35.0 * time).collect();
        frequencies.push(10_000.0);
        let mut times_with_outlier = times.clone();
        times_with_outlier.push(50.0e-3);
        let mut uncertainties = vec![1.0; times.len()];
        uncertainties.push(1.0e9);
        let fit = fit_frequency_series(&times_with_outlier, &frequencies, &uncertainties).unwrap();
        assert!((fit.slope_hz_per_s - 35.0).abs() < 1e-3);
    }
}
