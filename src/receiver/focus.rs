//! Passive burst acquisition and first-allocation decoding on selected ADC spans.
use super::acquisition::{refine_pss, repetition_candidates, Candidate, PEAK_DISTANCE};
use super::capture::{decode_grid_allocation, CaptureOptions, FrameReport};
use super::equalize::{pilot_ratios, pilot_residual};
use super::ofdm::capture_slots;
use super::{resample, FFT_SIZE, SYMBOL_SAMPLES};
use crate::code5::fec::default_code;
use crate::complex::{Complex32, Complex64};
use crate::fft::Fft;
use crate::pn::Pn15;
use std::ops::Range;
use std::sync::OnceLock;

// Three periods of the repetitive PSS are exactly 400 ADC samples at 250 MS/s.
const REPETITION_LAG: usize = 400;
const CORRELATION: usize = 512;
const MAX_PROBES: usize = 24;
// The virtual transmitter allocates its control record at the frame start.
// Keep a margin beyond the first allocation and observe later pilot slopes.
const PREFIX: u16 = 24;
const WARM_PREFIX: u16 = 12;
const PILOTS: Range<u16> = 52..92;

// Provide the requested OFDM rows plus stencil and clock-error margin.
pub(super) const WARM_TAIL_SAMPLES: u64 =
    (WARM_PREFIX as u64 + 3) * SYMBOL_SAMPLES as u64 * resample::DOWN as u64 / resample::UP as u64;

#[derive(Clone, Copy, Debug)]
pub(super) struct PilotFit {
    pub scale: f64,
    pub cfo_hz: f64,
}

fn product(samples: &[Complex32], i: usize) -> (Complex64, f64, f64) {
    let a = Complex64::from(samples[i]);
    let b = Complex64::from(samples[i + REPETITION_LAG]);
    (b * a.conj(), a.norm_sqr(), b.norm_sqr())
}

pub(super) type RawPeaks = Vec<(usize, f64)>;

// Coarse only: a peak here is never published as a measured TOA.
pub(super) fn raw_peaks(samples: &[Complex32], span: Range<usize>) -> RawPeaks {
    let end = span
        .end
        .min(samples.len().saturating_sub(REPETITION_LAG + CORRELATION));
    if span.start >= end {
        return Vec::new();
    }
    let mut result = Vec::new();
    let mut best = (0, 0.0);
    let mut prev = 0.0;
    let mut middle = 0.0;
    let mut sum = Complex64::ZERO;
    let (mut a, mut b) = (0.0, 0.0);
    for i in span.start..end {
        if (i - span.start) % 65_536 == 0 {
            sum = Complex64::ZERO;
            a = 0.0;
            b = 0.0;
            for j in i..i + CORRELATION {
                let (p, x, y) = product(samples, j);
                sum += p;
                a += x;
                b += y;
            }
        }
        let score = if a > 64.0 && b > 64.0 {
            let numerator = sum.norm_sqr();
            let denominator = a * b;
            // Reject clearly weak correlations without division. Leave
            // headroom for rounding and keep the original score and
            // threshold for every candidate near or above the cutoff.
            if numerator < denominator * 0.375 {
                0.0
            } else {
                let norm = numerator / denominator;
                if norm >= 0.40 {
                    norm * a.min(b).sqrt()
                } else {
                    0.0
                }
            }
        } else {
            0.0
        };
        if middle > prev && middle > score && middle > best.1 {
            best = (i - 1, middle);
        }
        if (i - span.start) % 800 == 799 {
            if best.1 > 0.0 {
                result.push(best);
            }
            best = (0, 0.0);
        }
        prev = middle;
        middle = score;
        let (old, x0, y0) = product(samples, i);
        let (new, x1, y1) = product(samples, i + CORRELATION);
        sum = sum + new - old;
        a += x1 - x0;
        b += y1 - y0;
    }
    if best.1 > 0.0 {
        result.push(best);
    }
    result
}

fn fill(input: &[Complex32], values: &mut [Complex32], first: usize, end: usize) {
    let end = end.min(values.len());
    if first < end {
        resample::receive_range(input, first, &mut values[first..end]);
    }
}

pub(crate) fn decode(input: &[Complex32]) -> Vec<FrameReport> {
    decode_near(input, 0..input.len())
}

pub(super) fn decode_near(input: &[Complex32], search: Range<usize>) -> Vec<FrameReport> {
    decode_with_fit(input, search, None)
}

pub(super) fn decode_with_fit(
    input: &[Complex32],
    search: Range<usize>,
    fit: Option<PilotFit>,
) -> Vec<FrameReport> {
    decode_selected(input, search, fit, |_| true)
}

pub(super) fn decode_selected(
    input: &[Complex32],
    search: Range<usize>,
    fit: Option<PilotFit>,
    select: impl Fn(f64) -> bool,
) -> Vec<FrameReport> {
    decode_peaks(input, raw_peaks(input, search), fit, select)
}

pub(super) fn decode_peaks(
    input: &[Complex32],
    mut peaks: RawPeaks,
    fit: Option<PilotFit>,
    select: impl Fn(f64) -> bool,
) -> Vec<FrameReport> {
    if peaks.is_empty() {
        return Vec::new();
    }
    let length = resample::output_length(input.len());
    let mut values = vec![Complex32::ZERO; length];
    peaks.sort_unstable_by(|a, b| b.1.total_cmp(&a.1));
    static FFT: OnceLock<Fft> = OnceLock::new();
    let fft = FFT.get_or_init(|| Fft::new(FFT_SIZE));
    let pn = Pn15::new();
    let code = default_code();
    let signs = super::capture::known_prefix_signs();
    let pss_threshold = CaptureOptions::default().pss_threshold;
    let mut found = Vec::new();
    let mut tried: Vec<i64> = Vec::new();
    let mut candidates = Vec::new();
    let mut frames = Vec::new();
    for (peak, _) in peaks.into_iter().take(MAX_PROBES) {
        let center = peak * resample::UP / resample::DOWN;
        let start = center.saturating_sub(1_500);
        let stop = (center + 3_100).min(length);
        if tried
            .iter()
            .any(|&v| v.abs_diff(center as i64) < PEAK_DISTANCE as u64 / 2)
        {
            continue;
        }
        tried.push(center as i64);
        fill(input, &mut values, start, stop);
        let mut local = repetition_candidates(&values[start..stop]);
        local.sort_unstable_by(|a, b| b.repetition_score.total_cmp(&a.repetition_score));
        for local in local.into_iter().take(2) {
            let rough = start as i64 + local.rough_epoch;
            if found
                .iter()
                .any(|&v: &i64| v.abs_diff(rough) < PEAK_DISTANCE as u64 / 2)
            {
                continue;
            }
            let candidate = Candidate {
                rough_epoch: rough,
                ..local
            };
            let Ok(mut pss) = refine_pss(
                &values[start..stop],
                local.rough_epoch as f64,
                local.coarse_frequency_hz,
            ) else {
                continue;
            };
            pss.epoch += start as f64;
            if pss.score < pss_threshold {
                continue;
            }
            let origin = pss.epoch.floor() as usize;
            if found
                .iter()
                .any(|&v: &i64| v.abs_diff(origin as i64) < PEAK_DISTANCE as u64 / 2)
            {
                continue;
            }
            found.push(origin as i64);
            if !select(pss.epoch) {
                continue;
            }
            let prefix = if fit.is_some() { WARM_PREFIX } else { PREFIX };
            let prefix_start = origin.saturating_sub(32);
            let prefix_end = origin + (prefix as usize + 1) * SYMBOL_SAMPLES + 96;
            // The PSS refinement already filled start..stop on this grid.
            fill(input, &mut values, prefix_start, start.min(prefix_end));
            fill(input, &mut values, stop.max(prefix_start), prefix_end);
            let mut frame = FrameReport::new(frames.len(), &candidate);
            frame.pss_epoch = Some(pss.epoch);
            frame.pss_score = Some(pss.score);
            let retained = if let Some(fit) = fit {
                // Beyond the adjacent-symbol unambiguous interval, a
                // pilot estimate from the preceding frame is too stale.
                if (fit.cfo_hz - pss.cfo_hz).abs() > 0.5 / super::SLOT_SECONDS {
                    frame.status = "prior_cfo_outside_interval".into();
                    candidates.push(candidate);
                    frames.push(frame);
                    continue;
                }
                frame.sampling_scale = Some(fit.scale);
                fit
            } else {
                fill(
                    input,
                    &mut values,
                    (origin + PILOTS.start as usize * SYMBOL_SAMPLES).saturating_sub(480),
                    origin + PILOTS.end as usize * SYMBOL_SAMPLES + 480,
                );
                let (mut scale, mut frequency) = (1.0, pss.cfo_hz);
                for _ in 0..2 {
                    let Ok(pilots) = capture_slots(
                        &values,
                        pss.epoch,
                        scale,
                        frequency,
                        fft,
                        std::iter::once(1).chain(PILOTS),
                    ) else {
                        break;
                    };
                    let Ok(residual) = pilot_ratios(&pilots)
                        .and_then(|ratios| pilot_residual(&ratios, pilots.data_slots()))
                    else {
                        break;
                    };
                    frequency += residual.frequency_hz;
                    scale *= 1.0 + residual.clock_fraction;
                    if !scale.is_finite() || (scale - 1.0).abs() > 0.001 {
                        break;
                    }
                    frame.sampling_scale = Some(scale);
                }
                PilotFit {
                    scale,
                    cfo_hz: frequency,
                }
            };
            if !retained.scale.is_finite() || (retained.scale - 1.0).abs() > 0.001 {
                continue;
            }
            frame.cfo_hz = retained.cfo_hz;
            let Ok(grid) = capture_slots(
                &values,
                pss.epoch,
                retained.scale,
                retained.cfo_hz,
                fft,
                1..=prefix,
            ) else {
                candidates.push(candidate);
                frames.push(frame);
                continue;
            };
            frame.last_observed_slot = grid.slots.last().copied();
            candidates.push(candidate);
            frames.push(decode_grid_allocation(frame, &grid, &signs, code, &pn));
        }
    }
    // The prefix-only attempt does not observe enough context for
    // decision-directed cancellation. A cold retry can still perform it.
    if fit.is_some() {
        return frames;
    }
    for index in 0..frames.len() {
        if let Some((frame, _)) = super::cancellation::recover(
            &frames,
            index,
            &candidates[index],
            &values,
            fft,
            &pn,
            code,
            &signs,
            false,
        ) {
            frames[index] = frame;
        }
    }
    frames
}
