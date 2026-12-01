//! Decision-directed cancellation of complete OFDM symbols from CRC- and
//! parity-verified packets. The receiver has no channel-to-satellite map.
use super::{capture::FrameReport, non_pilot_positions, GRID_RATE_HZ, SYMBOL_SAMPLES};
use crate::complex::{Complex32, Complex64};
use crate::conv::CODED_BITS_PER_BLOCK;
use crate::simulation::code5_burst::verified_prefix_grid;
use std::ops::Range;

/// Retry only an already detected allocation whose header and complete body
/// were observed. A newly recovered packet never seeds another cancellation.
#[allow(clippy::too_many_arguments)]
pub(super) fn recover(
    frames: &[FrameReport],
    index: usize,
    candidate: &super::acquisition::Candidate,
    values: &[Complex32],
    fft: &crate::fft::Fft,
    pn: &crate::pn::Pn15,
    code: &crate::code5::fec::Code5Code,
    known_signs: &[f64],
    raw_grid_required: bool,
) -> Option<(FrameReport, super::ofdm::Grid)> {
    use super::capture::{decode_grid_allocation, Cancellation};
    use super::ofdm::capture_grid;

    let raw = &frames[index];
    if raw.status != "code5_record_unavailable" || raw.record.is_some() {
        return None;
    }
    let failed = raw
        .code5
        .iter()
        .filter(|w| !w.converged || w.syndrome_weight != 0)
        .count();
    if failed == 0 {
        return None;
    }
    let timing = Timing::from_frame(raw)?;
    let residual = residual(values, &timing, frames)?;
    let grid = capture_grid(
        &residual.samples,
        timing.epoch - residual.start as f64,
        timing.scale,
        raw.cfo_hz,
        fft,
    )
    .ok()?;
    let empty = FrameReport::new(index, candidate);
    let retry = decode_grid_allocation(empty, &grid, known_signs, code, pn);
    if !retry
        .h1
        .as_ref()
        .is_some_and(|h| h.crc_ok && Some(&h.words) == raw.h1.as_ref().map(|v| &v.words))
        || residual
            .source_digests
            .contains(&retry.allocation_sha256()?)
    {
        return None;
    }
    // Keep the original H1, arrival, tracking, pilot metrics and untouched
    // H2. The spectral callback also receives the original ADC grid.
    let observed_grid = if raw_grid_required {
        capture_grid(values, timing.epoch, timing.scale, raw.cfo_hz, fft).ok()?
    } else {
        grid
    };
    let mut frame = raw.clone();
    frame.code5 = retry.code5;
    frame.record = retry.record;
    frame.system_bytes_hex = retry.system_bytes_hex;
    frame.naif_time = retry.naif_time;
    frame.naif_geometry = retry.naif_geometry;
    frame.naif_ground_geometry = retry.naif_ground_geometry;
    frame.naif_error = retry.naif_error;
    frame.record_error = None;
    frame.bpsk_phase_retry = retry.bpsk_phase_retry;
    frame.status = retry.status;
    frame.cancellation = Some(Cancellation {
        source_allocation_sha256: residual.source_digests,
        initial_failed_words: failed,
        checked_words: raw.code5.len(),
    });
    Some((frame, observed_grid))
}

struct Residual {
    start: usize,
    samples: Vec<Complex32>,
    source_digests: Vec<String>,
}

struct Timing {
    epoch: f64,
    scale: f64,
    resources: usize,
}

impl Timing {
    fn from_frame(f: &FrameReport) -> Option<Self> {
        let h = f.h1.as_ref().filter(|h| h.crc_ok)?;
        let d = h.descriptors.first()?;
        if d.mcs != 5 || d.quantity == 0 || f.code5.len() != usize::from(d.quantity) {
            return None;
        }
        let epoch = f.pss_epoch?;
        let scale = f.sampling_scale.unwrap_or(1.0);
        if !epoch.is_finite() || !scale.is_finite() || scale <= 0. || !f.cfo_hz.is_finite() {
            return None;
        }
        Some(Self {
            epoch,
            scale,
            resources: h.words.len() * CODED_BITS_PER_BLOCK + f.code5.len() * crate::code5::N,
        })
    }

    fn boundary(&self, slot: usize) -> usize {
        (self.epoch + slot as f64 * SYMBOL_SAMPLES as f64 * self.scale).ceil() as usize
    }
}

fn residual(values: &[Complex32], target: &Timing, frames: &[FrameReport]) -> Option<Residual> {
    let width = non_pilot_positions().len();
    // Match the interpolation stencil used by capture_grid.
    let start = target.boundary(0).saturating_sub(16);
    let stop = target
        .boundary(2 + target.resources.div_ceil(width))
        .saturating_add(16)
        .min(values.len());
    if start >= stop {
        return None;
    }
    let mut result: Option<Residual> = None;
    for source in frames
        .iter()
        .filter(|f| f.record.is_some() && f.cancellation.is_none())
    {
        let Some(timing) = Timing::from_frame(source) else {
            continue;
        };
        let slots = 2 + timing.resources / width;
        if timing.boundary(0) >= stop || timing.boundary(slots) <= start {
            continue;
        }
        let Some(digest) = source.allocation_sha256() else {
            continue;
        };
        let header: String = source
            .h1
            .as_ref()?
            .words
            .iter()
            .map(|w| format!("{w:08x}"))
            .collect();
        let words: Vec<_> = source
            .code5
            .iter()
            .map(|w| w.codeword_hex.clone())
            .collect();
        let Ok(template) = verified_prefix_grid(&header, &words) else {
            continue;
        };
        let output = result.get_or_insert_with(|| Residual {
            start,
            samples: values[start..stop].to_vec(),
            source_digests: Vec::new(),
        });
        let mut fitted = false;
        for slot in 0..slots {
            let bounds = timing.boundary(slot)..timing.boundary(slot + 1);
            if bounds.start < stop && bounds.end > start && bounds.end <= values.len() {
                fitted |=
                    subtract_symbol(values, &template, &timing, bounds, source.cfo_hz, output);
            }
        }
        if fitted {
            output.source_digests.push(digest);
        }
    }
    result.filter(|r| !r.source_digests.is_empty())
}

// Fit a complex gain to the original samples of this symbol. Subtract only
// its overlap with the failed allocation. No unknown resource is synthesized.
fn subtract_symbol(
    values: &[Complex32],
    template: &[Complex32],
    timing: &Timing,
    bounds: Range<usize>,
    frequency: f64,
    output: &mut Residual,
) -> bool {
    let mut basis = Vec::with_capacity(bounds.len());
    let mut cross = Complex64::ZERO;
    let mut power = 0.;
    for j in bounds.clone() {
        let delta = j as f64 - timing.epoch;
        let x = delta / timing.scale;
        let k = x.floor() as usize;
        let Some(pair) = template.get(k..k + 2) else {
            break;
        };
        let fraction = x.fract();
        let reference = (Complex64::from(pair[0]) * (1. - fraction)
            + Complex64::from(pair[1]) * fraction)
            * Complex64::from_polar(1., std::f64::consts::TAU * frequency * delta / GRID_RATE_HZ);
        cross += reference.conj() * Complex64::from(values[j]);
        power += reference.norm_sqr();
        basis.push(reference);
    }
    if power <= 0. || !power.is_finite() {
        return false;
    }
    let gain = cross * (1. / power);
    if gain.norm_sqr() == 0. || !gain.norm_sqr().is_finite() {
        return false;
    }
    for (j, reference) in bounds.zip(basis) {
        if let Some(sample) = j
            .checked_sub(output.start)
            .and_then(|i| output.samples.get_mut(i))
        {
            let fitted = reference * gain;
            sample.re -= fitted.re as f32;
            sample.im -= fitted.im as f32;
        }
    }
    true
}
