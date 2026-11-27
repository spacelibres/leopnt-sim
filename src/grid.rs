//! OFDM resource grid and `(s, q, k)` coordinates.
//!
//! Conventions from the documentation:
//!
//! * the equivalent processing grid is 240 MHz with a 1024-point FFT and a
//!   32-sample cyclic prefix, giving 234.375 kHz subcarrier spacing;
//! * a frame has 302 occupied slots (0–301); slots 2–301 are analysed;
//! * 1020 carriers are loaded, `-512..=-3` and `2..=511`, leaving four
//!   central nulls `-2..=1`;
//! * 16 edge pilots occupy `-496..=-489` and `488..=495`;
//! * a non-pilot resource is identified by `(s, q, k)`, where `q` is the
//!   zero-based ordinal among the 1004 non-pilot carriers in a slot;
//! * resources are scanned from lower to higher frequency within a slot, then
//!   slot by slot.

use crate::{Error, Result};

pub const FFT_SIZE: usize = 1024;
pub const CYCLIC_PREFIX: usize = 32;
pub const GRID_SAMPLE_RATE_HZ: u32 = 240_000_000;
pub const SUBCARRIER_SPACING_HZ: u32 = 234_375;
pub const FRAME_RATE_HZ: u32 = 750;
pub const FRAME_PERIOD_SECONDS: f64 = 1.0 / 750.0;

pub const SLOT_COUNT: usize = 302;
pub const ANALYSED_SLOT_START: u16 = 2;
pub const ANALYSED_SLOT_END: u16 = 301;

pub const LOADED_CARRIERS_PER_SLOT: usize = 1020;
pub const EDGE_PILOTS_PER_SLOT: usize = 16;
pub const NON_PILOT_PER_SLOT: usize = 1004;
pub const NON_PILOT_TOTAL: usize = 300 * NON_PILOT_PER_SLOT;

pub const CARRIER_MIN: i16 = -512;
pub const CARRIER_MAX: i16 = 511;
pub const DC_NULL_RANGE: (i16, i16) = (-2, 1);
pub const PILOT_RANGES: [(i16, i16); 2] = [(-496, -489), (488, 495)];

/// Slot duration in samples on the 240 MHz grid, including the cyclic prefix.
pub const SLOT_SAMPLES: usize = FFT_SIZE + CYCLIC_PREFIX;

/// Return `true` for a loaded (non-null) carrier.
pub fn is_loaded(carrier: i16) -> bool {
    (-512..=-3).contains(&carrier) || (2..=511).contains(&carrier)
}

/// Return `true` for one of the four central DC nulls.
pub fn is_dc_null(carrier: i16) -> bool {
    (DC_NULL_RANGE.0..=DC_NULL_RANGE.1).contains(&carrier)
}

/// Return `true` for an edge pilot.
pub fn is_pilot(carrier: i16) -> bool {
    PILOT_RANGES
        .iter()
        .any(|&(low, high)| (low..=high).contains(&carrier))
}

/// Zero-based ordinal among the 1020 loaded carriers, including pilots.
///
/// `a(-512) = 0`, `a(-496) = 16`, `a(511) = 1019`.
pub fn carrier_ordinal(carrier: i16) -> Result<u16> {
    if !is_loaded(carrier) {
        return Err(Error::InvalidCarrier { carrier });
    }
    let ordinal = if carrier <= -3 {
        carrier + 512
    } else {
        // Skip the four central nulls between -3 and +2.
        carrier + 508
    };
    Ok(ordinal as u16)
}

/// Zero-based ordinal among the 1004 non-pilot resources in a slot.
pub fn non_pilot_ordinal(carrier: i16) -> Option<u16> {
    if !is_loaded(carrier) || is_pilot(carrier) {
        return None;
    }
    let q = if carrier <= -489 {
        carrier + 512
    } else if carrier >= 496 {
        carrier + 492
    } else if carrier <= -3 {
        carrier + 504
    } else {
        // 2..=487
        carrier + 500
    };
    Some(q as u16)
}

/// Inverse of [`non_pilot_ordinal`].
pub fn carrier_of_ordinal(q: u16) -> Result<i16> {
    let carrier = match q {
        0..=15 => q as i16 - 512,
        16..=501 => q as i16 - 504,
        502..=987 => q as i16 - 500,
        988..=1003 => q as i16 - 492,
        _ => return Err(Error::InconsistentResource { slot: 0, q, k: 0 }),
    };
    Ok(carrier)
}

/// A non-pilot resource coordinate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Resource {
    pub slot: u16,
    pub q: u16,
    pub carrier: i16,
}

impl Resource {
    /// Build a resource from its slot and non-pilot ordinal.
    pub fn new(slot: u16, q: u16) -> Result<Self> {
        if !(ANALYSED_SLOT_START..=ANALYSED_SLOT_END).contains(&slot) {
            return Err(Error::InvalidSlot { slot });
        }
        let carrier = carrier_of_ordinal(q)?;
        if non_pilot_ordinal(carrier) != Some(q) {
            return Err(Error::InconsistentResource {
                slot,
                q,
                k: carrier,
            });
        }
        Ok(Self { slot, q, carrier })
    }

    /// Build a resource from slot and carrier, verifying the coordinate.
    pub fn from_carrier(slot: u16, carrier: i16) -> Result<Self> {
        let q = non_pilot_ordinal(carrier).ok_or(Error::InvalidCarrier { carrier })?;
        Self::new(slot, q)
    }

    /// Position in the frame's scan order.
    pub fn linear_index(self) -> usize {
        (self.slot as usize - ANALYSED_SLOT_START as usize) * NON_PILOT_PER_SLOT + self.q as usize
    }

    /// The next resource in frame-scan order.
    pub fn next(self) -> Result<Self> {
        resource_from_linear(self.linear_index() + 1)
    }

    /// PN sequence index `d(s,k) = 1020 (s - 17) + a(k)`.
    pub fn pn_index(self) -> i64 {
        pn_index(self.slot, self.carrier).unwrap()
    }
}

/// PN sequence index for any loaded carrier, including pilots.
pub fn pn_index(slot: u16, carrier: i16) -> Result<i64> {
    if slot >= SLOT_COUNT as u16 {
        return Err(Error::InvalidSlot { slot });
    }
    Ok(1020 * (i64::from(slot) - 17) + i64::from(carrier_ordinal(carrier)?))
}

/// Build a resource from a frame-scan linear index.
pub fn resource_from_linear(index: usize) -> Result<Resource> {
    let slot_offset = index / NON_PILOT_PER_SLOT;
    let q = index % NON_PILOT_PER_SLOT;
    let slot = ANALYSED_SLOT_START as usize + slot_offset;
    if slot > ANALYSED_SLOT_END as usize {
        return Err(Error::InvalidSlot { slot: slot as u16 });
    }
    Resource::new(slot as u16, q as u16)
}

/// An inclusive range in frame-scan order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResourceRange {
    pub start: Resource,
    pub end: Resource,
    pub symbols: usize,
}

impl ResourceRange {
    /// Build a range from inclusive endpoints.
    pub fn new(start: Resource, end: Resource) -> Result<Self> {
        if end.linear_index() < start.linear_index() {
            return Err(Error::InvalidRange);
        }
        Ok(Self {
            start,
            end,
            symbols: end.linear_index() - start.linear_index() + 1,
        })
    }

    /// Build a range from a start resource and a positive symbol count.
    pub fn from_start_len(start: Resource, symbols: usize) -> Result<Self> {
        if symbols == 0 {
            return Err(Error::InvalidRange);
        }
        let end = resource_from_linear(start.linear_index() + symbols - 1)?;
        Self::new(start, end)
    }

    /// Iterate over every resource in the range.
    pub fn iter(&self) -> ResourceIter {
        ResourceIter {
            next: self.start.linear_index(),
            remaining: self.symbols,
        }
    }
}

/// Iterator over resources in frame-scan order.
pub struct ResourceIter {
    next: usize,
    remaining: usize,
}

impl Iterator for ResourceIter {
    type Item = Resource;

    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            return None;
        }
        let resource = resource_from_linear(self.next).ok()?;
        self.next += 1;
        self.remaining -= 1;
        Some(resource)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn carrier_and_ordinal_plan_matches_documentation() {
        assert_eq!(carrier_ordinal(-512).unwrap(), 0);
        assert_eq!(carrier_ordinal(-496).unwrap(), 16);
        assert_eq!(carrier_ordinal(511).unwrap(), 1019);
        assert!(is_loaded(-3) && is_loaded(2));
        assert!(is_dc_null(-2) && is_dc_null(1));
        assert!(is_pilot(-496) && is_pilot(495));
    }

    #[test]
    fn non_pilot_ordinals_skip_pilots_and_nulls() {
        assert_eq!(non_pilot_ordinal(-512), Some(0));
        assert_eq!(non_pilot_ordinal(-488), Some(16));
        assert_eq!(non_pilot_ordinal(-3), Some(501));
        assert_eq!(non_pilot_ordinal(2), Some(502));
        assert_eq!(non_pilot_ordinal(487), Some(987));
        assert_eq!(non_pilot_ordinal(496), Some(988));
        assert_eq!(non_pilot_ordinal(511), Some(1003));
        assert_eq!(non_pilot_ordinal(-496), None);
        assert_eq!(non_pilot_ordinal(0), None);

        for q in 0..NON_PILOT_PER_SLOT as u16 {
            let carrier = carrier_of_ordinal(q).unwrap();
            assert_eq!(non_pilot_ordinal(carrier), Some(q));
        }
    }

    #[test]
    fn resource_examples_match_documentation() {
        let first = Resource::new(2, 0).unwrap();
        assert_eq!(first.carrier, -512);
        let later = Resource::new(10, 843).unwrap();
        assert_eq!(later.carrier, 343);
        assert_eq!(first.pn_index(), 1020 * (2 - 17));
    }

    #[test]
    fn pdu_and_code5_ranges_have_documented_lengths() {
        let pdu1 = ResourceRange::new(Resource::new(2, 0).unwrap(), Resource::new(2, 227).unwrap())
            .unwrap();
        assert_eq!(pdu1.symbols, 228);

        let code5 = ResourceRange::new(
            Resource::new(2, 228).unwrap(),
            Resource::new(10, 387).unwrap(),
        )
        .unwrap();
        assert_eq!(code5.symbols, 8192);

        let pdu2 = ResourceRange::new(
            Resource::new(10, 388).unwrap(),
            Resource::new(10, 843).unwrap(),
        )
        .unwrap();
        assert_eq!(pdu2.symbols, 456);

        let f256_pdu2 = ResourceRange::new(
            Resource::new(8, 348).unwrap(),
            Resource::new(8, 803).unwrap(),
        )
        .unwrap();
        assert_eq!(f256_pdu2.symbols, 456);

        let f256_code5 = ResourceRange::new(
            Resource::new(2, 228).unwrap(),
            Resource::new(8, 347).unwrap(),
        )
        .unwrap();
        assert_eq!(f256_code5.symbols, 6144);
    }

    #[test]
    fn f250_working_map_is_reproduced() {
        let rows = [
            ((2, 0), (2, 227), 228),
            ((2, 228), (10, 387), 8192),
            ((10, 388), (10, 843), 456),
            ((10, 844), (12, 883), 2048),
            ((12, 884), (171, 991), 159_744),
            ((171, 992), (208, 707), 36_864),
            ((208, 708), (211, 972), 3277),
            ((211, 973), (300, 95), 88_479),
            ((300, 96), (301, 1003), 1912),
        ];
        let mut total = 0;
        for ((s0, q0), (s1, q1), expected) in rows {
            let range = ResourceRange::new(
                Resource::new(s0, q0).unwrap(),
                Resource::new(s1, q1).unwrap(),
            )
            .unwrap();
            assert_eq!(range.symbols, expected, "range ({s0},{q0})..({s1},{q1})");
            total += range.symbols;
        }
        assert_eq!(total, NON_PILOT_TOTAL);

        let start = Resource::new(10, 844).unwrap();
        let range = ResourceRange::from_start_len(start, 2048).unwrap();
        assert_eq!(range.end, Resource::new(12, 883).unwrap());
    }

    #[test]
    fn rejects_invalid_coordinates() {
        assert!(matches!(
            Resource::new(1, 0),
            Err(Error::InvalidSlot { slot: 1 })
        ));
        assert!(matches!(
            Resource::new(2, 1004),
            Err(Error::InconsistentResource { .. })
        ));
    }
}
