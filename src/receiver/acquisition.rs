//! Blind frame detection and PSS timing refinement.
//!
//! The detector correlates the signal with a copy delayed by 256 samples over a
//! 1536-sample window.  Candidate epochs are then refined against the frozen
//! PSS template under five coarse-frequency aliases.  Neither stage uses header
//! bytes, CRCs or Code 5 parity, so the subsequent decodes remain independent
//! checks.

use crate::complex::{Complex32, Complex64};
use crate::receiver::pss;
use crate::receiver::{GRID_RATE_HZ, PSS_ALIAS_SPACING_HZ};
use crate::{Error, Result};

/// Repetition delay used by the coarse detector.
pub const REPETITION_DELAY: usize = 256;
/// Repetition window length.
pub const REPETITION_WINDOW: usize = 1536;
/// Minimum distance between accepted repetition peaks.
pub const PEAK_DISTANCE: usize = 2112;
/// Minimum normalised repetition score.
pub const REPETITION_THRESHOLD: f32 = 0.5;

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
    let first = (rough_epoch.round() as i64 - 128).max(0) as usize;
    let last = ((rough_epoch.round() as i64 + template.len() as i64 + 129).max(0) as usize)
        .min(values.len());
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
    let energy: Vec<f64> = (0..lags)
        .map(|lag| power_prefix[lag + template.len()] - power_prefix[lag])
        .collect();
    let template_power: f64 = template.iter().map(|value| value.norm_sqr()).sum();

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

        let mut scores = vec![0.0f64; lags];
        for lag in 0..lags {
            let mut correlation = Complex64::ZERO;
            for (offset, &reference) in template.iter().enumerate() {
                correlation += corrected[lag + offset] * reference.conj();
            }
            let denominator = (energy[lag] * template_power).max(1e-30).sqrt();
            scores[lag] = correlation.abs() / denominator;
        }
        let peak = scores
            .iter()
            .enumerate()
            .max_by(|left, right| left.1.total_cmp(right.1))
            .map(|(index, _)| index)
            .expect("a non-empty correlation");
        let mut fraction = 0.0f64;
        if peak > 0 && peak + 1 < scores.len() {
            let a = scores[peak - 1] * scores[peak - 1];
            let b = scores[peak] * scores[peak];
            let c = scores[peak + 1] * scores[peak + 1];
            let denominator = a - 2.0 * b + c;
            if denominator != 0.0 {
                fraction = (0.5 * (a - c) / denominator).clamp(-0.5, 0.5);
            }
        }
        let candidate = PssMatch {
            epoch: first as f64 + peak as f64 + fraction,
            score: scores[peak],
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_captures_have_no_candidates() {
        let values = vec![Complex32::ZERO; 64];
        assert!(repetition_candidates(&values).is_empty());
    }
}
