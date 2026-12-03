//! Channel estimation and equalization on the captured grid.
//!
//! The SSS symbol supplies one complex channel estimate per subcarrier.  It is
//! smoothed with a short Gaussian kernel, the edge pilots then provide a
//! residual linear phase and a per-slot gain, and the PN15 reference is removed
//! from every non-pilot resource.

use crate::complex::Complex64;
use crate::pn::Pn15;
use crate::receiver::ofdm::{Grid, TrainingGrid, TrainingRow};
use crate::receiver::{
    loaded_carriers, non_pilot_positions, pilot_positions, pilots, pn_reference, sss,
    RESERVED_PILOT_INDEXES, SUBCARRIER_SPACING_HZ, TRAIN_PILOT_INDEXES,
};
use crate::{Error, Result};

/// Clock and carrier residual estimated from the training pilots.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PilotResidual {
    pub frequency_hz: f64,
    pub clock_fraction: f64,
    pub training_slots: usize,
}

/// Equalized non-pilot observations plus held-out pilot diagnostics.
#[derive(Clone, Debug)]
pub struct Equalized {
    /// Row-major `slot x 1004` non-pilot symbols with PN removed.
    pub non_pilot: Vec<Complex64>,
    pub reserved_pilot_evm: f64,
    pub reserved_pilot_errors: usize,
    pub reserved_pilot_count: usize,
}

/// Pilot observations divided by their PN reference.
pub fn pilot_ratios(grid: &Grid) -> Result<Vec<Vec<Complex64>>> {
    let sss_row = grid
        .spectra
        .first()
        .ok_or_else(|| receiver_error("grid has no SSS row"))?;
    let channel = raw_sss_channel(sss_row);
    let pn = Pn15::new();
    let positions = pilot_positions();
    let mut ratios = Vec::with_capacity(grid.data_rows().len());
    for (row, &slot) in grid.data_rows().iter().zip(grid.data_slots()) {
        let mut slot_ratios = Vec::with_capacity(positions.len());
        for (index, &position) in positions.iter().enumerate() {
            let reference = pn_reference(slot, pilots()[index], &pn);
            slot_ratios.push((row[position] / channel[position]) / reference);
        }
        ratios.push(slot_ratios);
    }
    Ok(ratios)
}

/// Estimate carrier and clock residuals from training pilots.
///
/// The phase is differenced between adjacent slots, so the estimate does not
/// depend on an unwrap over the whole 50 ms record.  A residual carrier of a
/// few tens of kHz moves the per-slot phase by well under `pi`, which keeps the
/// difference unambiguous.
pub fn pilot_residual(ratios: &[Vec<Complex64>], slots: &[u16]) -> Result<PilotResidual> {
    fit_pilot_residual(slots, |row, train| ratios[row][TRAIN_PILOT_INDEXES[train]])
}

pub(super) fn training_residual(grid: &TrainingGrid) -> Result<PilotResidual> {
    let sss_row = grid
        .spectra
        .first()
        .ok_or_else(|| receiver_error("grid has no SSS row"))?;
    let carriers = TRAIN_PILOT_INDEXES.map(|i| pilots()[i]);
    let channel: TrainingRow = std::array::from_fn(|i| sss_row[i] / sss::reference(carriers[i]));
    let pn = Pn15::new();
    let slots = &grid.slots[1..];
    let ratios: Vec<TrainingRow> = grid.spectra[1..]
        .iter()
        .zip(slots)
        .map(|(row, &slot)| {
            std::array::from_fn(|i| (row[i] / channel[i]) / pn_reference(slot, carriers[i], &pn))
        })
        .collect();
    fit_pilot_residual(slots, |row, train| ratios[row][train])
}

fn fit_pilot_residual(
    slots: &[u16],
    ratio: impl Fn(usize, usize) -> Complex64,
) -> Result<PilotResidual> {
    let used: Vec<usize> = slots
        .iter()
        .enumerate()
        .filter(|(_, &slot)| (50..=289).contains(&slot))
        .map(|(index, _)| index)
        .collect();
    if used.len() < 32 {
        return Err(receiver_error(
            "insufficient training slots for clock/frequency",
        ));
    }

    let mut total = Complex64::ZERO;
    let mut per_pilot = [Complex64::ZERO; 8];
    let mut pairs = 0usize;
    for window in used.windows(2) {
        let (earlier, later) = (window[0], window[1]);
        if slots[later] != slots[earlier] + 1 {
            continue;
        }
        for (training, accumulator) in per_pilot.iter_mut().enumerate() {
            let increment = ratio(later, training) * ratio(earlier, training).conj();
            total += increment;
            *accumulator += increment;
        }
        pairs += 1;
    }
    if pairs == 0 {
        return Err(receiver_error("no adjacent training slots"));
    }

    let frequency_hz = total.arg() / (2.0 * std::f64::consts::PI * 4.4e-6);

    let pilot_k: Vec<f64> = TRAIN_PILOT_INDEXES
        .iter()
        .map(|&index| f64::from(pilots()[index]))
        .collect();
    let slopes: Vec<f64> = per_pilot.iter().map(|value| value.arg() / 4.4e-6).collect();
    let (_, slope) = linear_fit(&pilot_k, &slopes)?;

    Ok(PilotResidual {
        frequency_hz,
        clock_fraction: -slope / (2.0 * std::f64::consts::PI * SUBCARRIER_SPACING_HZ),
        training_slots: pairs + 1,
    })
}

/// Equalize all data slots and remove the PN15 reference.
pub fn equalize_grid(grid: &Grid) -> Result<Equalized> {
    let mut equalizer = GridEqualizer::new(grid)?;
    equalizer.append(grid.data_rows(), grid.data_slots())?;
    Ok(equalizer.finish())
}

/// Incremental equalization retains the same SSS estimate and pilot totals
/// when the first data symbol is checked before subsequent symbols arrive.
pub(super) struct GridEqualizer {
    channel: Vec<Complex64>,
    pn: Pn15,
    non_pilot: Vec<Complex64>,
    held_sum: f64,
    held_errors: usize,
    held_count: usize,
}

impl GridEqualizer {
    pub(super) fn new(grid: &Grid) -> Result<Self> {
        let sss_row = grid
            .spectra
            .first()
            .ok_or_else(|| receiver_error("grid has no SSS row"))?;
        Ok(Self {
            channel: smoothed_sss_channel(sss_row),
            pn: Pn15::new(),
            non_pilot: Vec::new(),
            held_sum: 0.0,
            held_errors: 0,
            held_count: 0,
        })
    }

    pub(super) fn append(&mut self, rows: &[Vec<Complex64>], slots: &[u16]) -> Result<()> {
        let carriers = loaded_carriers();
        let positions = pilot_positions();
        let positions_to_keep = non_pilot_positions();
        self.non_pilot.reserve(rows.len() * positions_to_keep.len());
        for (row, &slot) in rows.iter().zip(slots) {
            let pn_row: Vec<Complex64> = carriers
                .iter()
                .map(|&carrier| pn_reference(slot, carrier, &self.pn))
                .collect();
            let equal: Vec<Complex64> = row
                .iter()
                .zip(&self.channel)
                .map(|(&value, &estimate)| value / estimate)
                .collect();

            let mut training = Vec::with_capacity(TRAIN_PILOT_INDEXES.len());
            for &pilot in TRAIN_PILOT_INDEXES.iter() {
                let position = positions[pilot];
                training.push(equal[position] / pn_row[position]);
            }
            let mut phases: Vec<f64> = training.iter().map(|value| value.arg()).collect();
            unwrap(&mut phases);
            let frequencies: Vec<f64> = TRAIN_PILOT_INDEXES
                .iter()
                .map(|&index| f64::from(pilots()[index]))
                .collect();
            let (intercept, slope) = linear_fit(&frequencies, &phases)?;
            let gain = median_absolute(&training);

            let corrected = correct_phase(&equal, carriers, intercept, slope, gain);

            for &reserved in RESERVED_PILOT_INDEXES.iter() {
                let position = positions[reserved];
                let held = corrected[position] / pn_row[position];
                self.held_sum += (held - Complex64::ONE).norm_sqr();
                if held.arg().abs() > std::f64::consts::FRAC_PI_4 {
                    self.held_errors += 1;
                }
                self.held_count += 1;
            }

            for &position in positions_to_keep {
                self.non_pilot
                    .push(corrected[position] * pn_row[position].conj());
            }
        }

        Ok(())
    }

    pub(super) fn non_pilot(&self) -> &[Complex64] {
        &self.non_pilot
    }

    pub(super) fn finish(self) -> Equalized {
        Equalized {
            non_pilot: self.non_pilot,
            reserved_pilot_evm: (self.held_sum / self.held_count.max(1) as f64).sqrt(),
            reserved_pilot_errors: self.held_errors,
            reserved_pilot_count: self.held_count,
        }
    }
}

fn correct_phase(
    equalized: &[Complex64],
    carriers: &[i16],
    intercept: f64,
    slope: f64,
    gain: f64,
) -> Vec<Complex64> {
    let at = carriers.partition_point(|&carrier| carrier < 0);
    let mut corrected = Vec::with_capacity(equalized.len());
    let step = Complex64::from_polar(1.0, -slope);
    // Loaded carriers are consecutive on each side of the DC gap.
    // Re-anchor the phasor periodically at the measured row's fitted phase.
    const BLOCK: usize = 64;
    for (samples, bins) in [
        (&equalized[..at], &carriers[..at]),
        (&equalized[at..], &carriers[at..]),
    ] {
        for (samples, bins) in samples.chunks(BLOCK).zip(bins.chunks(BLOCK)) {
            let mut phase = Complex64::from_polar(1.0, -(intercept + slope * f64::from(bins[0])));
            for &value in samples {
                corrected.push(value * phase / gain);
                phase = phase * step;
            }
        }
    }
    corrected
}

/// Recover the common BPSK phase from the non-pilot symbols themselves
/// when edge-pilot interference prevents header or allocation validation.
pub(super) fn bpsk_allocation(grid: &Grid, pn: &Pn15, count: usize) -> Option<Vec<Complex64>> {
    let channel = smoothed_sss_channel(grid.spectra.first()?);
    let positions = non_pilot_positions();
    if grid.data_rows().len() * positions.len() < count {
        return None;
    }
    let mut result = Vec::with_capacity(count);
    let mut previous_axis = Complex64::ONE;
    for (row, &slot) in grid.data_rows().iter().zip(grid.data_slots()) {
        let start = result.len();
        let mut squared = Complex64::ZERO;
        for &k in positions.iter().take(count - start) {
            let value = (row[k] / channel[k]) * pn_reference(slot, loaded_carriers()[k], pn).conj();
            let power = value.norm_sqr();
            if !power.is_finite() {
                return None;
            }
            if power > 0. {
                squared += (value * value) * (1.0 / power);
            }
            result.push(value);
        }
        if squared.norm_sqr() == 0. {
            return None;
        }
        let mut axis = Complex64::from_polar(1., 0.5 * squared.arg());
        if (axis * previous_axis.conj()).re < 0. {
            axis = axis * -1.;
        }
        previous_axis = axis;
        for value in &mut result[start..] {
            *value = *value * axis.conj();
        }
        if result.len() == count {
            break;
        }
    }
    Some(result)
}

/// Complex gain `sum conj(reference) observed / sum |reference|^2`.
pub fn reference_gain(observed: &[Complex64], reference: &[f64]) -> Result<Complex64> {
    if observed.len() != reference.len() || observed.is_empty() {
        return Err(receiver_error("gain vectors have different lengths"));
    }
    let mut numerator = Complex64::ZERO;
    let mut denominator = 0.0f64;
    for (&value, &expected) in observed.iter().zip(reference) {
        numerator += value * expected;
        denominator += expected * expected;
    }
    if denominator == 0.0 {
        return Err(receiver_error("reference gain is undefined"));
    }
    Ok(numerator / denominator)
}

fn raw_sss_channel(sss_row: &[Complex64]) -> Vec<Complex64> {
    let carriers = loaded_carriers();
    debug_assert_eq!(sss_row.len(), carriers.len());
    sss_row
        .iter()
        .zip(carriers)
        .map(|(&observed, &carrier)| observed / sss::reference(carrier))
        .collect()
}

fn smoothed_sss_channel(sss_row: &[Complex64]) -> Vec<Complex64> {
    let raw = raw_sss_channel(sss_row);
    let mut channel = Vec::with_capacity(raw.len());
    channel.extend_from_slice(&gaussian_smooth(&raw[..510]));
    channel.extend_from_slice(&gaussian_smooth(&raw[510..]));
    channel
}

fn gaussian_smooth(values: &[Complex64]) -> Vec<Complex64> {
    const SIGMA: f64 = 2.0;
    let radius = (4.0 * SIGMA + 0.5) as isize;
    let mut kernel = Vec::with_capacity((2 * radius + 1) as usize);
    let mut normalisation = 0.0f64;
    for offset in -radius..=radius {
        let weight = (-0.5 * (offset as f64 / SIGMA).powi(2)).exp();
        kernel.push(weight);
        normalisation += weight;
    }
    for weight in &mut kernel {
        *weight /= normalisation;
    }
    let last = values.len().saturating_sub(1) as isize;
    (0..values.len())
        .map(|index| {
            let mut accumulator = Complex64::ZERO;
            for (offset, &weight) in kernel.iter().enumerate() {
                let neighbour = (index as isize + offset as isize - radius).clamp(0, last) as usize;
                accumulator += values[neighbour] * weight;
            }
            accumulator
        })
        .collect()
}

fn unwrap(values: &mut [f64]) {
    let mut offset = 0.0f64;
    for index in 1..values.len() {
        let difference = values[index] - values[index - 1];
        if difference > std::f64::consts::PI {
            offset -= 2.0 * std::f64::consts::PI;
        } else if difference < -std::f64::consts::PI {
            offset += 2.0 * std::f64::consts::PI;
        }
        values[index] += offset;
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

fn median_absolute(values: &[Complex64]) -> f64 {
    let mut magnitudes: Vec<f64> = values.iter().map(|value| value.abs()).collect();
    magnitudes.sort_by(f64::total_cmp);
    let middle = magnitudes.len() / 2;
    if magnitudes.len() % 2 == 0 {
        (magnitudes[middle - 1] + magnitudes[middle]) / 2.0
    } else {
        magnitudes[middle]
    }
}

fn receiver_error(message: &str) -> Error {
    Error::Receiver {
        reason: message.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anchored_phase_correction_agrees_with_direct_evaluation() {
        let carriers = loaded_carriers();
        let equalized: Vec<_> = carriers
            .iter()
            .map(|&k| Complex64::new((f64::from(k) * 0.27).sin(), (f64::from(k) * 0.137).cos()))
            .collect();
        let gain = 1.17;
        for (intercept, slope) in [(0.2, -0.08), (-1.7, 0.0), (2.3, 0.000_127), (-1.1, 0.3)] {
            let output = correct_phase(&equalized, carriers, intercept, slope, gain);
            for ((&value, &k), &actual) in equalized.iter().zip(carriers).zip(&output) {
                let phase = -(intercept + slope * f64::from(k));
                let expected = value * Complex64::from_polar(1.0, phase) / gain;
                assert!((actual - expected).abs() <= 2e-13 * expected.abs().max(1.0));
            }
        }
    }

    #[test]
    fn linear_fit_recovers_a_line() {
        let x = [0.0, 1.0, 2.0, 3.0];
        let y = [1.0, 3.0, 5.0, 7.0];
        let (intercept, slope) = linear_fit(&x, &y).unwrap();
        assert!((intercept - 1.0).abs() < 1e-12);
        assert!((slope - 2.0).abs() < 1e-12);
    }

    #[test]
    fn unwrap_removes_full_turns() {
        let mut values = [0.0, 2.0, -3.0];
        unwrap(&mut values);
        assert!((values[0] - 0.0).abs() < 1e-12);
        assert!((values[1] - 2.0).abs() < 1e-12);
        assert!((values[2] - (2.0 * std::f64::consts::PI - 3.0)).abs() < 1e-12);
    }

    #[test]
    fn median_handles_even_lengths() {
        let values = [
            Complex64::new(1.0, 0.0),
            Complex64::new(3.0, 0.0),
            Complex64::new(2.0, 0.0),
            Complex64::new(4.0, 0.0),
        ];
        assert!((median_absolute(&values) - 2.5).abs() < 1e-12);
    }
}
