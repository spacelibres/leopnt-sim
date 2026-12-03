//! Passive burst acquisition and first-allocation decoding on selected ADC spans.
use super::acquisition::{refine_pss, repetition_candidates, Candidate, PssMatch, PEAK_DISTANCE};
use super::capture::{
    decode_equalized_allocation, decode_grid_allocation, first_allocation_last_slot,
    CaptureOptions, FrameReport,
};
use super::equalize::{pilot_ratios, pilot_residual, GridEqualizer};
use super::ofdm::{capture_slots, extend_slots};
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
const MAX_SYNC_WINDOWS: usize = 32;
// The virtual transmitter allocates its control record at the frame start.
// Keep a margin beyond the first allocation and observe later pilot slopes.
const PREFIX: u16 = 24;
const WARM_PREFIX: u16 = 12;
const HEADER_END: u16 = 2;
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

// These coordinates are valid only within one immutable ADC block. A crop
// starts on the 48/25 grid, and its available FIR support can differ.
#[derive(PartialEq, Eq)]
struct SyncWindowKey {
    grid_start: u64,
    length: usize,
    input_start: u64,
    input_end: u64,
}

impl SyncWindowKey {
    fn for_crop(raw_first: u64, input_len: usize, range: Range<usize>) -> Option<Self> {
        if range.is_empty() || raw_first % resample::DOWN as u64 != 0 {
            return None;
        }
        let base = |i| i * resample::DOWN + resample::TAPS / 2;
        let first = base(range.start)
            .saturating_sub(resample::TAPS - 1)
            .div_ceil(resample::UP);
        let last = base(range.end - 1) / resample::UP + 1;
        Some(Self {
            grid_start: (raw_first / resample::DOWN as u64) * resample::UP as u64
                + range.start as u64,
            length: range.len(),
            input_start: raw_first + first.min(input_len) as u64,
            input_end: raw_first + last.min(input_len) as u64,
        })
    }
}

struct SyncResults {
    candidates: Vec<Candidate>,
    refined: [Option<Option<PssMatch>>; 2],
}

impl SyncResults {
    fn new(values: &[Complex32]) -> Self {
        let mut candidates = repetition_candidates(values);
        candidates.sort_unstable_by(|a, b| b.repetition_score.total_cmp(&a.repetition_score));
        candidates.truncate(2);
        Self {
            candidates,
            refined: [None; 2],
        }
    }

    fn refine(&mut self, index: usize, values: &[Complex32]) -> Option<PssMatch> {
        let candidate = self.candidates[index];
        *self.refined[index].get_or_insert_with(|| {
            refine_pss(
                values,
                candidate.rough_epoch as f64,
                candidate.coarse_frequency_hz,
            )
            .ok()
        })
    }
}

struct CachedWindow {
    key: SyncWindowKey,
    resampled: Vec<Complex32>,
    results: SyncResults,
}

#[derive(Default)]
pub(super) struct SyncCache {
    windows: Vec<CachedWindow>,
}

impl SyncCache {
    fn window(
        &mut self,
        key: SyncWindowKey,
        input: &[Complex32],
        range: Range<usize>,
    ) -> &mut CachedWindow {
        if let Some(index) = self.windows.iter().position(|entry| entry.key == key) {
            return &mut self.windows[index];
        }
        let mut resampled = vec![Complex32::ZERO; range.len()];
        resample::receive_range(input, range.start, &mut resampled);
        let results = SyncResults::new(&resampled);
        if self.windows.len() == MAX_SYNC_WINDOWS {
            self.windows.remove(0);
        }
        self.windows.push(CachedWindow {
            key,
            resampled,
            results,
        });
        self.windows.last_mut().unwrap()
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
    decode_peaks(input, raw_peaks(input, search), fit, select, None, false)
}

pub(super) fn decode_peaks(
    input: &[Complex32],
    mut peaks: RawPeaks,
    fit: Option<PilotFit>,
    select: impl Fn(f64) -> bool,
    mut cached: Option<(u64, &mut SyncCache)>,
    record_only: bool,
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
    let mut tried = Vec::new();
    let mut candidates = Vec::new();
    let mut frames = Vec::new();
    let mut deferred_prefix = Vec::new();
    for (peak, _) in peaks.into_iter().take(MAX_PROBES) {
        let center = peak * resample::UP / resample::DOWN;
        let start = center.saturating_sub(1_500);
        let stop = (center + 3_100).min(length);
        if tried
            .iter()
            .any(|&v: &i64| v.abs_diff(center as i64) < PEAK_DISTANCE as u64 / 2)
        {
            continue;
        }
        tried.push(center as i64);
        let range = start..stop;
        let cache_entry = cached.as_mut().and_then(|(raw_first, cache)| {
            SyncWindowKey::for_crop(*raw_first, input.len(), range.clone())
                .map(|key| (key, &mut **cache))
        });
        let mut local_results;
        let results = if let Some((key, cache)) = cache_entry {
            let window = cache.window(key, input, range.clone());
            values[range.clone()].copy_from_slice(&window.resampled);
            &mut window.results
        } else {
            fill(input, &mut values, start, stop);
            local_results = SyncResults::new(&values[range.clone()]);
            &mut local_results
        };
        for index in 0..results.candidates.len() {
            let local = results.candidates[index];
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
            let Some(mut pss) = results.refine(index, &values[range.clone()]) else {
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
            let extent = |slots: u16| origin + (usize::from(slots) + 1) * SYMBOL_SAMPLES + 96;
            let prefix_end = extent(prefix);
            let initial_end = if record_only {
                extent(HEADER_END)
            } else {
                prefix_end
            };
            // The PSS refinement already filled start..stop on this grid.
            fill(input, &mut values, prefix_start, start.min(initial_end));
            fill(input, &mut values, stop.max(prefix_start), initial_end);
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
                if record_only {
                    deferred_prefix.push(stop.max(initial_end)..prefix_end);
                }
                continue;
            }
            frame.cfo_hz = retained.cfo_hz;
            if record_only {
                let mut try_short = || {
                    let mut grid = capture_slots(
                        &values,
                        pss.epoch,
                        retained.scale,
                        retained.cfo_hz,
                        fft,
                        1..=HEADER_END,
                    )
                    .ok()?;
                    let mut equalizer = GridEqualizer::new(&grid).ok()?;
                    equalizer.append(grid.data_rows(), grid.data_slots()).ok()?;
                    let last = first_allocation_last_slot(equalizer.non_pilot(), &signs)
                        .filter(|&last| last < prefix)?;
                    let short_end = extent(last);
                    let header_rows = grid.data_rows().len();
                    fill(input, &mut values, stop.max(initial_end), short_end);
                    extend_slots(
                        &mut grid,
                        &values,
                        pss.epoch,
                        retained.scale,
                        retained.cfo_hz,
                        fft,
                        last,
                    )
                    .ok()?;
                    if grid.slots.last() != Some(&last) {
                        return None;
                    }
                    equalizer
                        .append(
                            &grid.data_rows()[header_rows..],
                            &grid.data_slots()[header_rows..],
                        )
                        .ok()?;
                    let mut short = frame.clone();
                    short.last_observed_slot = Some(last);
                    let decoded = decode_equalized_allocation(
                        short,
                        &grid,
                        equalizer.finish(),
                        &signs,
                        code,
                        &pn,
                    );
                    decoded.record.is_some().then_some((decoded, short_end))
                };
                if let Some((decoded, short_end)) = try_short() {
                    deferred_prefix.push(stop.max(short_end)..prefix_end);
                    candidates.push(candidate);
                    frames.push(decoded);
                    continue;
                }
                fill(input, &mut values, stop.max(initial_end), prefix_end);
            }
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
    // Interference cancellation uses the original sample view across
    // candidate boundaries, including prefixes already decoded elsewhere.
    if frames
        .iter()
        .any(|frame| frame.record.is_none() && frame.status == "code5_record_unavailable")
    {
        for range in deferred_prefix {
            fill(input, &mut values, range.start, range.end);
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sync_cache_reuses_aligned_crops_only_with_the_same_filter_support() {
        let input: Vec<_> = (0..4096)
            .map(|i| Complex32::new((i % 19) as f32 - 7.0, (i % 31) as f32 + 2.0))
            .collect();
        let full = 400..2000;
        let aligned = 352..1952;
        let clipped = 16..1616;
        let mut cache = SyncCache::default();
        let key = SyncWindowKey::for_crop(0, input.len(), full.clone()).unwrap();
        let expected = cache.window(key, &input, full.clone()).resampled.clone();
        let key = SyncWindowKey::for_crop(25, input.len() - 25, aligned.clone()).unwrap();
        let reused = &cache.window(key, &input[25..], aligned.clone()).resampled;
        let mut independent = vec![Complex32::ZERO; aligned.len()];
        resample::receive_range(&input[25..], aligned.start, &mut independent);
        assert_eq!(reused, &expected);
        assert_eq!(reused, &independent);
        assert_eq!(cache.windows.len(), 1);

        let key = SyncWindowKey::for_crop(200, input.len() - 200, clipped.clone()).unwrap();
        let actual = &cache.window(key, &input[200..], clipped.clone()).resampled;
        let mut expected_clipped = vec![Complex32::ZERO; clipped.len()];
        resample::receive_range(&input[200..], clipped.start, &mut expected_clipped);
        assert_eq!(actual, &expected_clipped);
        assert_ne!(actual, &expected);
        assert_eq!(cache.windows.len(), 2);

        let short = &input[..1096];
        let key = SyncWindowKey::for_crop(0, short.len(), full.clone()).unwrap();
        let actual = &cache.window(key, short, full.clone()).resampled;
        let mut expected_short = vec![Complex32::ZERO; full.len()];
        resample::receive_range(short, full.start, &mut expected_short);
        assert_eq!(actual, &expected_short);
        assert_ne!(actual, &expected);
        assert_eq!(cache.windows.len(), 3);
    }
}
