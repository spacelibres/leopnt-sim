//! Ranging-code replicas from IS-GPS-200 and BDS-SIS-ICD-B1I-3.0 table 4-1.
use super::{rinex::System, SAMPLE_RATE};

const GPS_TAPS: [(u8, u8); 32] = [
    (2, 6),
    (3, 7),
    (4, 8),
    (5, 9),
    (1, 9),
    (2, 10),
    (1, 8),
    (2, 9),
    (3, 10),
    (2, 3),
    (3, 4),
    (5, 6),
    (6, 7),
    (7, 8),
    (8, 9),
    (9, 10),
    (1, 4),
    (2, 5),
    (3, 6),
    (4, 7),
    (5, 8),
    (6, 9),
    (1, 3),
    (4, 6),
    (5, 7),
    (6, 8),
    (7, 9),
    (8, 10),
    (1, 6),
    (2, 7),
    (3, 8),
    (4, 9),
];

const BDS_TAPS: [(u8, u8, u8); 63] = [
    (1, 3, 0),
    (1, 4, 0),
    (1, 5, 0),
    (1, 6, 0),
    (1, 8, 0),
    (1, 9, 0),
    (1, 10, 0),
    (1, 11, 0),
    (2, 7, 0),
    (3, 4, 0),
    (3, 5, 0),
    (3, 6, 0),
    (3, 8, 0),
    (3, 9, 0),
    (3, 10, 0),
    (3, 11, 0),
    (4, 5, 0),
    (4, 6, 0),
    (4, 8, 0),
    (4, 9, 0),
    (4, 10, 0),
    (4, 11, 0),
    (5, 6, 0),
    (5, 8, 0),
    (5, 9, 0),
    (5, 10, 0),
    (5, 11, 0),
    (6, 8, 0),
    (6, 9, 0),
    (6, 10, 0),
    (6, 11, 0),
    (8, 9, 0),
    (8, 10, 0),
    (8, 11, 0),
    (9, 10, 0),
    (9, 11, 0),
    (10, 11, 0),
    (1, 2, 7),
    (1, 3, 4),
    (1, 3, 6),
    (1, 3, 8),
    (1, 3, 10),
    (1, 3, 11),
    (1, 4, 5),
    (1, 4, 9),
    (1, 5, 6),
    (1, 5, 8),
    (1, 5, 10),
    (1, 5, 11),
    (1, 6, 9),
    (1, 8, 9),
    (1, 9, 10),
    (1, 9, 11),
    (2, 3, 7),
    (2, 5, 7),
    (2, 7, 9),
    (3, 4, 5),
    (3, 4, 9),
    (3, 5, 6),
    (3, 5, 8),
    (3, 5, 10),
    (3, 5, 11),
    (3, 6, 9),
];

pub(super) fn bds_geo(prn: u8) -> bool {
    matches!(prn, 1..=5 | 59..=63)
}

pub(super) fn supported(system: System, prn: u8) -> bool {
    match system {
        System::Gps => (1..=32).contains(&prn),
        System::Bds => (1..=63).contains(&prn),
        System::Other => false,
    }
}

fn mask(stages: &[u8]) -> u16 {
    stages
        .iter()
        .filter(|&&n| n != 0)
        .fold(0, |m, &n| m | (1 << (n - 1)))
}

pub(super) fn chips(system: System, prn: u8) -> Option<Vec<i8>> {
    if !supported(system, prn) {
        return None;
    }
    let index = usize::from(prn - 1);
    let (last, mut g1, mut g2, feedback1, feedback2, phases) = if system == System::Gps {
        let (a, b) = GPS_TAPS[index];
        (
            10,
            0x3ff,
            0x3ff,
            mask(&[3, 10]),
            mask(&[2, 3, 6, 8, 9, 10]),
            mask(&[a, b]),
        )
    } else {
        let (a, b, c) = BDS_TAPS[index];
        (
            11,
            0x2aa,
            0x2aa,
            mask(&[1, 7, 8, 9, 10, 11]),
            mask(&[1, 2, 3, 4, 5, 8, 9, 11]),
            mask(&[a, b, c]),
        )
    };
    let trim = (1u16 << last) - 1;
    let length = if system == System::Gps { 1023 } else { 2046 };
    Some(
        (0..length)
            .map(|_| {
                let chip = ((g1 >> (last - 1)) ^ (g2 & phases).count_ones() as u16) & 1;
                g1 = ((g1 << 1) & trim) | ((g1 & feedback1).count_ones() as u16 & 1);
                g2 = ((g2 << 1) & trim) | ((g2 & feedback2).count_ones() as u16 & 1);
                1 - 2 * chip as i8
            })
            .collect(),
    )
}

pub(super) fn secondary(clock: f64, bds_d1: bool) -> f64 {
    if bds_d1 && b"00000100110101001110"[(clock * 1000.0).floor().rem_euclid(20.0) as usize] == b'1'
    {
        -1.0
    } else {
        1.0
    }
}

pub(super) fn sample_chip(chips: &[i8], phase: f64, half_width: f64) -> f64 {
    let chip = phase.floor();
    let x = phase - chip;
    let index = (chip as isize).rem_euclid(chips.len() as isize) as usize;
    let centre = f64::from(chips[index]);
    let left = (half_width - x).max(0.0);
    let right = (x + half_width - 1.0).max(0.0);
    if left > 0.0 {
        let before = f64::from(chips[(index + chips.len() - 1) % chips.len()]);
        centre + (before - centre) * left / (2.0 * half_width)
    } else if right > 0.0 {
        let after = f64::from(chips[(index + 1) % chips.len()]);
        centre + (after - centre) * right / (2.0 * half_width)
    } else {
        centre
    }
}

pub(super) fn accumulate(
    iq: &mut [[f64; 2]],
    chips: &[i8],
    code_s: f64,
    fractional_rate: f64,
    phase_cycles: f64,
    doppler_hz: f64,
    weight: f64,
    bds_d1: bool,
    aperture_rate: Option<u32>,
) {
    let n = chips.len() as f64;
    let chip_rate = n * 1000.0;
    let rate = aperture_rate.unwrap_or(SAMPLE_RATE);
    let half_width = if aperture_rate.is_some() {
        (1.0 + fractional_rate) * chip_rate / f64::from(rate) / 2.0
    } else {
        0.0
    };
    let phase = phase_cycles.rem_euclid(1.0);
    for (i, pair) in iq.iter_mut().enumerate() {
        let dt = i as f64 / f64::from(rate);
        let clock = code_s + dt * (1.0 + fractional_rate);
        let (s, c) = (std::f64::consts::TAU * (phase + dt * doppler_hz)).sin_cos();
        let symbol =
            weight * secondary(clock, bds_d1) * sample_chip(chips, clock * chip_rate, half_width);
        pair[0] += symbol * c;
        pair[1] += symbol * s;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranging_codes_have_valid_prns_and_known_gps_prefix() {
        let g01 = chips(System::Gps, 1).unwrap();
        assert_eq!(g01.len(), 1023);
        assert_eq!(&g01[..10], &[-1, -1, 1, 1, -1, 1, 1, 1, 1, 1]);
        assert!(chips(System::Gps, 33).is_none());
        let c01 = chips(System::Bds, 1).unwrap();
        assert_eq!(c01.len(), 2046);
        assert_ne!(c01, chips(System::Bds, 63).unwrap());
        assert!(chips(System::Bds, 64).is_none());
    }
}
