//! Receiver side: from raw 250 MS/s IQ to validated Code 5 payloads.
//!
//! The published 250 MS/s capture stores a 240 MHz OFDM waveform.  It is first
//! resampled onto the 480 MS/s grid used by the reference receiver, after which
//! each analysed slot is a 2048-point FFT with a 64-sample cyclic prefix
//! (2112 samples).  Acquisition uses the repeated pilot structure and a frozen
//! PSS template; header and Code 5 bits are then recovered from the equalized
//! non-pilot resources.
//!
//! All constants in this module are tied to the 250 MS/s capture.  Nothing here
//! mixes in the older 480 MS/s recording.

pub mod acquisition;
mod cancellation;
pub mod capture;
pub mod equalize;
pub(crate) mod focus;
pub mod explain;
pub mod header;
pub mod locks;
pub mod ofdm;
pub mod pilot;
pub mod pss;
pub mod resample;
pub mod sss;
pub mod tracking;

use std::sync::OnceLock;

use crate::complex::Complex64;
use crate::pn::Pn15;

/// Receiver grid rate after the 48/25 resampling step.
pub const GRID_RATE_HZ: f64 = 480_000_000.0;
/// Sample rate of the published capture.
pub const SOURCE_RATE_HZ: f64 = 250_000_000.0;
/// FFT length on the 480 MS/s grid.
pub const FFT_SIZE: usize = 2048;
/// Cyclic prefix on the 480 MS/s grid.
pub const CP_SAMPLES: usize = 64;
/// Full OFDM symbol length, including the cyclic prefix.
pub const SYMBOL_SAMPLES: usize = FFT_SIZE + CP_SAMPLES;
/// Duration of one OFDM symbol.
pub const SLOT_SECONDS: f64 = 4.4e-6;
/// Subcarrier spacing of the 240 MHz grid.
pub const SUBCARRIER_SPACING_HZ: f64 = 234_375.0;
/// Spacing between PSS frequency hypotheses.
pub const PSS_ALIAS_SPACING_HZ: f64 = GRID_RATE_HZ / 256.0;
/// Number of analysed data slots in a complete frame.
pub const COMPLETE_SLOT: u16 = 301;
/// First analysed data slot (slot 1 is the SSS symbol).
pub const FIRST_DATA_SLOT: u16 = 2;

/// The 1020 loaded carriers, `-512..=-3` followed by `2..=511`.
pub fn loaded_carriers() -> &'static [i16] {
    static CARRIERS: OnceLock<Vec<i16>> = OnceLock::new();
    CARRIERS.get_or_init(|| {
        let mut carriers = Vec::with_capacity(1020);
        carriers.extend(-512..=-3);
        carriers.extend(2..=511);
        carriers
    })
}

/// The 16 edge pilots, ordered from low to high frequency.
pub fn pilots() -> &'static [i16] {
    static PILOTS: OnceLock<Vec<i16>> = OnceLock::new();
    PILOTS.get_or_init(|| {
        let mut pilots = Vec::with_capacity(16);
        pilots.extend(-496..=-489);
        pilots.extend(488..=495);
        pilots
    })
}

/// Indexes into [`pilots`] used for phase and gain training.
pub const TRAIN_PILOT_INDEXES: [usize; 8] = [0, 2, 4, 6, 8, 10, 12, 14];

/// Indexes into [`pilots`] held out of training.
pub const RESERVED_PILOT_INDEXES: [usize; 8] = [1, 3, 5, 7, 9, 11, 13, 15];

/// Positions of the pilots inside [`loaded_carriers`].
pub fn pilot_positions() -> &'static [usize] {
    static POSITIONS: OnceLock<Vec<usize>> = OnceLock::new();
    POSITIONS.get_or_init(|| {
        let carriers = loaded_carriers();
        pilots()
            .iter()
            .map(|pilot| {
                carriers
                    .iter()
                    .position(|carrier| carrier == pilot)
                    .expect("every pilot is a loaded carrier")
            })
            .collect()
    })
}

/// Positions of the non-pilot resources inside [`loaded_carriers`].
pub fn non_pilot_positions() -> &'static [usize] {
    static POSITIONS: OnceLock<Vec<usize>> = OnceLock::new();
    POSITIONS.get_or_init(|| {
        let carriers = loaded_carriers();
        carriers
            .iter()
            .enumerate()
            .filter(|(_, carrier)| !pilots().contains(carrier))
            .map(|(index, _)| index)
            .collect()
    })
}

/// Zero-based ordinal of a loaded carrier, including pilots.
pub fn carrier_ordinal(carrier: i16) -> i64 {
    if carrier < 0 {
        i64::from(carrier) + 512
    } else {
        i64::from(carrier) + 508
    }
}

/// PN15 sequence index `d = 1020 (s - 17) + a(k)`.
pub fn pn_index(slot: u16, carrier: i16) -> i64 {
    1020 * (i64::from(slot) - 17) + carrier_ordinal(carrier)
}

/// Four-phase PN reference for a loaded carrier in a slot.
pub fn pn_quarter(slot: u16, carrier: i16, pn: &Pn15) -> u8 {
    pn.phase_quarter(pn_index(slot, carrier))
}

/// Unit PN reference `exp(j pi rho / 2)`.
pub fn pn_reference(slot: u16, carrier: i16, pn: &Pn15) -> Complex64 {
    Complex64::from_quarter_turns(pn_quarter(slot, carrier, pn))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn carrier_plans_have_the_documented_sizes() {
        assert_eq!(loaded_carriers().len(), 1020);
        assert_eq!(pilots().len(), 16);
        assert_eq!(non_pilot_positions().len(), 1004);
        assert_eq!(pilot_positions().len(), 16);
        assert_eq!(loaded_carriers()[0], -512);
        assert_eq!(loaded_carriers()[510], 2);
        assert_eq!(loaded_carriers()[1019], 511);
    }

    #[test]
    fn pilot_positions_match_the_carrier_plan() {
        for (&position, &pilot) in pilot_positions().iter().zip(pilots()) {
            assert_eq!(loaded_carriers()[position], pilot);
            assert!(pilots().contains(&pilot));
        }
        for &position in non_pilot_positions() {
            assert!(!pilots().contains(&loaded_carriers()[position]));
        }
    }

    #[test]
    fn pn_reference_matches_the_frozen_phase() {
        let pn = Pn15::new();
        // (s, k) = (17, -512) has d = 0 and phase 3.
        assert_eq!(pn_quarter(17, -512, &pn), 3);
        assert_eq!(
            pn_reference(17, -512, &pn),
            Complex64::from_quarter_turns(3)
        );
        // The first negative-edge pilot, k = -496, has d = 16 and phase 0.
        assert_eq!(pn_quarter(17, -496, &pn), 0);
    }
}
