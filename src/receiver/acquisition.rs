//! Blind frame detection and PSS timing refinement.
//!
//! The detector correlates the signal with a copy delayed by 256 samples over a
//! 1536-sample window.  Candidate epochs are then refined against the frozen
//! PSS template under five coarse-frequency aliases.  Neither stage uses header
//! bytes, CRCs or Code 5 parity, so the subsequent decodes remain independent
//! checks.

use crate::complex::{Complex32, Complex64};
use crate::fft::Fft;
use crate::receiver::pss;
use crate::receiver::{GRID_RATE_HZ, PSS_ALIAS_SPACING_HZ};
use crate::{Error, Result};
use std::sync::OnceLock;

/// Repetition delay used by the coarse detector.
pub const REPETITION_DELAY: usize = 256;
/// Repetition window length.
pub const REPETITION_WINDOW: usize = 1536;
/// Minimum distance between accepted repetition peaks.
pub const PEAK_DISTANCE: usize = 2112;
/// Minimum normalised repetition score.
pub const REPETITION_THRESHOLD: f32 = 0.5;
const PSS_SEARCH_RADIUS: i64 = 128;
const PSS_FFT_SIZE: usize =
    (pss::TEMPLATE_SAMPLES + 2 * PSS_SEARCH_RADIUS as usize + 1).next_power_of_two();

/// One coarse frame candidate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Candidate {
    pub rough_epoch: i64,
    pub repetition_score: f64,
    pub coarse_frequency_hz: f64,
}

/// One refined PSS match.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PssMatch {
    pub epoch: f64,
    pub score: f64,
    pub cfo_hz: f64,
    pub alias: i32,
}

/// Find repetition peaks in a 480 MS/s capture.
pub fn repetition_candidates(values: &[Complex32]) -> Vec<Candidate> {
    if values.len() < REPETITION_DELAY + REPETITION_WINDOW + 1 {
        return Vec::new();
    }
    let length = values.len() - REPETITION_DELAY - REPETITION_WINDOW + 1;
    let mut profile = vec![0.0f32; length];
    let chunk = 1usize << 20;

    for start in (0..length).step_by(chunk) {
        let stop = (start + chunk).min(length);
        let count = stop - start;
        let span = count + REPETITION_WINDOW - 1;
        let mut product = Vec::with_capacity(span + 1);
        let mut power_a = Vec::with_capacity(span + 1);
        let mut power_b = Vec::with_capacity(span + 1);
        product.push(Complex64::ZERO);
        power_a.push(0.0);
        power_b.push(0.0);
        let mut product_sum = Complex64::ZERO;
        let mut sum_a = 0.0;
        let mut sum_b = 0.0;
        for index in 0..span {
            let earlier = values[start + index];
            let later = values[start + index + REPETITION_DELAY];
            let a = Complex64::from(earlier);
            let b = Complex64::from(later);
            product_sum += b * a.conj();
            sum_a += a.norm_sqr();
            sum_b += b.norm_sqr();
            product.push(product_sum);
            power_a.push(sum_a);
            power_b.push(sum_b);
        }
        for offset in 0..count {
            let end = offset + REPETITION_WINDOW;
            let numerator = (product[end] - product[offset]).abs();
            let denominator =
                ((power_a[end] - power_a[offset]) * (power_b[end] - power_b[offset])).max(1e-30);
            profile[start + offset] = (numerator / denominator.sqrt()) as f32;
        }
    }

    let mut peaks = Vec::new();
    for index in 1..length.saturating_sub(1) {
        if profile[index] >= REPETITION_THRESHOLD
            && profile[index] > profile[index - 1]
            && profile[index] > profile[index + 1]
        {
            peaks.push(index);
        }
    }
    peaks.sort_by(|&left, &right| profile[right].total_cmp(&profile[left]));

    let mut accepted: Vec<usize> = Vec::new();
    for peak in peaks {
        if accepted
            .iter()
            .all(|&other| peak.abs_diff(other) >= PEAK_DISTANCE)
        {
            accepted.push(peak);
        }
    }
    accepted.sort_unstable();

    accepted
        .into_iter()
        .map(|peak| {
            let mut product = Complex64::ZERO;
            for offset in 0..REPETITION_WINDOW {
                let earlier = values[peak + offset];
                let later = values[peak + REPETITION_DELAY + offset];
                product += Complex64::from(later) * Complex64::from(earlier).conj();
            }
            let coarse_frequency_hz = product.arg() * GRID_RATE_HZ
                / (2.0 * std::f64::consts::PI * REPETITION_DELAY as f64);
            Candidate {
                rough_epoch: peak as i64 - 320,
                repetition_score: f64::from(profile[peak]),
                coarse_frequency_hz,
            }
        })
        .collect()
}

/// Refine a coarse candidate against the PSS template.
pub fn refine_pss(
    values: &[Complex32],
    rough_epoch: f64,
    coarse_frequency_hz: f64,
) -> Result<PssMatch> {
    let template = pss::reference();
    let center = rough_epoch.round() as i64;
    let first = center.saturating_sub(PSS_SEARCH_RADIUS).max(0) as usize;
    let last = center
        .saturating_add(template.len() as i64 + PSS_SEARCH_RADIUS + 1)
        .max(0) as usize;
    let last = last.min(values.len());
    if last < first || last - first < template.len() {
        return Err(Error::Receiver {
            reason: "PSS template is not fully observed".to_string(),
        });
    }
    let local = &values[first..last];
    let lags = local.len() - template.len() + 1;

    let mut power_prefix = Vec::with_capacity(local.len() + 1);
    power_prefix.push(0.0f64);
    let mut total = 0.0f64;
    for value in local {
        total +=
            f64::from(value.re) * f64::from(value.re) + f64::from(value.im) * f64::from(value.im);
        power_prefix.push(total);
    }
    let template_power: f64 = template.iter().map(|value| value.norm_sqr()).sum();
    let denominators: Vec<f64> = (0..lags)
        .map(|lag| {
            let energy = power_prefix[lag + template.len()] - power_prefix[lag];
            (energy * template_power).max(1e-30).sqrt()
        })
        .collect();
    // Numerical comparison guard scaled by the complete window's energy.
    // Normalized scores of weak slices can have a larger error than those
    // of strong slices. Re-evaluate all potentially tied lags directly.
    let guard = (total * template_power).sqrt() * 1e-10;

    let mut best: Option<PssMatch> = None;
    let rotation_step = -2.0 * std::f64::consts::PI / GRID_RATE_HZ;
    for alias in -2..=2 {
        let frequency = coarse_frequency_hz + f64::from(alias) * PSS_ALIAS_SPACING_HZ;
        let corrected: Vec<Complex64> = local
            .iter()
            .enumerate()
            .map(|(index, &value)| {
                let phase = rotation_step * frequency * (first + index) as f64;
                Complex64::from(value) * Complex64::from_polar(1.0, phase)
            })
            .collect();

        let (peak, score) = best_pss_lag(&corrected, &denominators, guard);
        let mut fraction = 0.0f64;
        if peak > 0 && peak + 1 < lags {
            let before = direct_pss_score(&corrected, template, peak - 1, denominators[peak - 1]);
            let after = direct_pss_score(&corrected, template, peak + 1, denominators[peak + 1]);
            let a = before * before;
            let b = score * score;
            let c = after * after;
            let denominator = a - 2.0 * b + c;
            if denominator != 0.0 {
                fraction = (0.5 * (a - c) / denominator).clamp(-0.5, 0.5);
            }
        }
        let candidate = PssMatch {
            epoch: first as f64 + peak as f64 + fraction,
            score,
            cfo_hz: frequency,
            alias,
        };
        if best.map_or(true, |current| candidate.score > current.score) {
            best = Some(candidate);
        }
    }
    let mut best = best.ok_or(Error::Receiver {
        reason: "no PSS hypothesis".to_string(),
    })?;
    // A repetition peak can select an adjacent 256-sample PSS lobe.
    // Compare the full template at the two neighboring lobes. Keep the
    // original estimate unless the observed normalized correlation increases.
    let center = best.epoch.round() as i64;
    for delta in [-(REPETITION_DELAY as i64), REPETITION_DELAY as i64] {
        let start = center + delta;
        if start < 1 || start as usize + template.len() + 1 > values.len() {
            continue;
        }
        let mut scores = [0.; 3];
        let step = Complex64::from_polar(1., rotation_step * best.cfo_hz);
        for (n, score) in scores.iter_mut().enumerate() {
            let at = start as usize + n - 1;
            let mut phase = Complex64::ONE;
            let mut signal_power = 0.;
            let mut corr = Complex64::ZERO;
            for (&s, &reference) in values[at..at + template.len()].iter().zip(template) {
                let value = Complex64::from(s);
                corr += value * phase * reference.conj();
                signal_power += value.norm_sqr();
                phase = phase * step;
            }
            *score = corr.norm_sqr() / (signal_power * template_power).max(1e-30);
        }
        let [a, b, c] = scores;
        if b > a && b > c && b > best.score * best.score {
            best.epoch = start as f64 + (0.5 * (a - c) / (a - 2. * b + c)).clamp(-0.5, 0.5);
            best.score = b.sqrt();
        }
    }
    Ok(best)
}

fn direct_pss_score(
    corrected: &[Complex64],
    template: &[Complex64],
    lag: usize,
    denominator: f64,
) -> f64 {
    let mut correlation = Complex64::ZERO;
    for (offset, &reference) in template.iter().enumerate() {
        correlation += corrected[lag + offset] * reference.conj();
    }
    correlation.abs() / denominator
}

fn best_pss_lag(corrected: &[Complex64], denominators: &[f64], guard: f64) -> (usize, f64) {
    let template = pss::reference();
    // Direct correlation is cheap when the capture edge leaves few lags.
    let estimate = (denominators.len() > 32 && guard.is_finite() && guard > 0.0)
        .then(|| fft_pss_lags(corrected));
    let lower = estimate
        .as_ref()
        .map(|lags| {
            lags.iter()
                .zip(denominators)
                .map(|(corr, denom)| (corr.abs() - guard) / denom)
                .fold(f64::NEG_INFINITY, f64::max)
        })
        .filter(|value| value.is_finite());
    denominators
        .iter()
        .enumerate()
        .filter(|&(lag, denom)| match (&estimate, lower) {
            (Some(lags), Some(lower)) => {
                let upper = (lags[lag].abs() + guard) / denom;
                !upper.is_finite() || upper >= lower
            }
            _ => true,
        })
        .map(|(lag, &denom)| (lag, direct_pss_score(corrected, template, lag, denom)))
        .max_by(|left, right| left.1.total_cmp(&right.1))
        .expect("a non-empty correlation")
}

fn fft_pss_lags(corrected: &[Complex64]) -> Vec<Complex64> {
    static REFERENCE: OnceLock<(Fft, Vec<Complex64>)> = OnceLock::new();
    let (fft, reference) = REFERENCE.get_or_init(|| {
        let fft = Fft::new(PSS_FFT_SIZE);
        let mut spectrum = vec![Complex64::ZERO; PSS_FFT_SIZE];
        spectrum[..pss::TEMPLATE_SAMPLES].copy_from_slice(pss::reference());
        fft.forward(&mut spectrum);
        spectrum.iter_mut().for_each(|bin| *bin = bin.conj());
        (fft, spectrum)
    });
    let mut output = vec![Complex64::ZERO; PSS_FFT_SIZE];
    output[..corrected.len()].copy_from_slice(corrected);
    fft.forward(&mut output);
    for (bin, &reference) in output.iter_mut().zip(reference) {
        *bin = *bin * reference;
    }
    fft.inverse(&mut output);
    // At these lags the entire reference lies inside the observed array.
    // The FFT's circular correlation therefore has no wrapped terms.
    output.truncate(corrected.len() - pss::TEMPLATE_SAMPLES + 1);
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_captures_have_no_candidates() {
        let values = vec![Complex32::ZERO; 64];
        assert!(repetition_candidates(&values).is_empty());
    }

    #[test]
    fn fft_shortlist_keeps_direct_peak_in_noisy_and_repetitive_windows() {
        let template = pss::reference();
        let template_power = template.iter().map(|z| z.norm_sqr()).sum::<f64>();
        for delay in [0, 1, 17, 128, 256, 257] {
            for amplitude in [1.0, 1e-3, 0.0] {
                let mut input: Vec<_> = (0..template.len() + 257)
                    .map(|i| Complex64::new((i % 17) as f64 * 0.001, (i % 31) as f64 * 0.001))
                    .collect();
                for (sample, &pilot) in input[delay..delay + template.len()]
                    .iter_mut()
                    .zip(template)
                {
                    *sample += pilot * amplitude;
                }
                let denominators = input
                    .windows(template.len())
                    .map(|window| {
                        let power = window.iter().map(|z| z.norm_sqr()).sum::<f64>();
                        (power * template_power).max(1e-30).sqrt()
                    })
                    .collect::<Vec<_>>();
                let guard = (input.iter().map(|z| z.norm_sqr()).sum::<f64>() * template_power)
                    .sqrt()
                    * 1e-10;
                let direct = best_pss_lag(&input, &denominators, 0.);
                let shortlisted = best_pss_lag(&input, &denominators, guard);
                assert_eq!(shortlisted.0, direct.0);
                assert_eq!(shortlisted.1.to_bits(), direct.1.to_bits());
            }
        }
    }

    #[test]
    fn fft_shortlist_preserves_tie_breaking_when_all_lags_agree() {
        let samples = vec![Complex64::ONE; pss::TEMPLATE_SAMPLES + 257];
        let denominators = vec![1.; 258];
        let direct = best_pss_lag(&samples, &denominators, 0.);
        let shortlisted = best_pss_lag(&samples, &denominators, 1e-7);
        assert_eq!(direct.0, 257);
        assert_eq!(shortlisted, direct);
    }

    #[test]
    fn pss_search_retains_all_five_frequency_aliases() {
        let coarse = 115_000.0;
        let epoch = 184;
        for alias in -2..=2 {
            let frequency = coarse + f64::from(alias) * PSS_ALIAS_SPACING_HZ;
            let mut observed = vec![Complex32::ZERO; pss::TEMPLATE_SAMPLES + 356];
            for (i, &pilot) in pss::reference().iter().enumerate() {
                let sample = i + epoch;
                let phase = std::f64::consts::TAU * frequency * sample as f64 / GRID_RATE_HZ;
                let z = pilot * Complex64::from_polar(1.0, phase);
                observed[sample] = Complex32::new(z.re as f32, z.im as f32);
            }
            let matched = refine_pss(&observed, 180.0, coarse).unwrap();
            assert_eq!(matched.alias, alias);
            assert!((matched.epoch - epoch as f64).abs() < 0.01);
        }
    }
}
