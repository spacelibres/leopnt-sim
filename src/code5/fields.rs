//! Decoded Code 5 system fields and the reflected CRC24 primitive.
//!
//! The input is the 1024-bit system block **after Code 5 descrambling**.  The
//! repository does not publish the descrambler, so callers must supply the
//! already-descrambled bits.
//!
//! The changelog establishes two exact bit ranges inside the 1024-bit system
//! block:
//!
//! * bits 60–347: three IEEE-754 binary64 position components followed by
//!   three binary32 velocity components;
//! * bits 348–409: a 62-bit GPS time field.
//!
//! The 62-bit time field is confirmed by the reference E095 implementation as
//! `32 s + 30 ns`; `GpsLayout` keeps the split explicit for completeness.
//!
//! The recovered directory polynomial is `0x11F21C5`, reflected.  Two affine
//! degrees of freedom remain in its initialization, so this module provides
//! the CRC primitive and leaves the initial value/xor-out to the caller.

use crate::bits;
use crate::code5::fec::K;
use crate::{Error, Result};

pub const STATE_START: usize = 60;
pub const STATE_BITS: usize = 288;
pub const GPS_START: usize = 348;
pub const GPS_BITS: usize = 62;
pub const SYSTEM_BYTES: usize = K / 8;

/// Byte order of packed multi-byte fields.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ByteOrder {
    #[default]
    Big,
    Little,
}

/// A 1024-bit Code 5 systematic block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SystemBlock {
    bits: Vec<u8>,
}

impl SystemBlock {
    pub fn from_bits(bits: &[u8]) -> Result<Self> {
        if bits.len() != K {
            return Err(Error::InvalidBitLength {
                expected: K,
                actual: bits.len(),
            });
        }
        bits::validate(bits)?;
        Ok(Self {
            bits: bits.to_vec(),
        })
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        if bytes.len() != SYSTEM_BYTES {
            return Err(Error::Code5Input {
                reason: format!(
                    "system block needs {SYSTEM_BYTES} bytes, found {}",
                    bytes.len()
                ),
            });
        }
        Self::from_bits(&bits::bytes_to_bits_msb(bytes))
    }

    pub fn bits(&self) -> &[u8] {
        &self.bits
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        bits::bits_to_bytes_msb(&self.bits).expect("system block is byte aligned")
    }

    /// Read up to 64 bits, most-significant bit first.
    pub fn read_bits(&self, start: usize, count: usize) -> Result<u64> {
        if count == 0 || count > 64 || start + count > K {
            return Err(Error::Code5Input {
                reason: format!("bit range {start}+{count} is outside the system block"),
            });
        }
        let mut value = 0u64;
        for &bit in &self.bits[start..start + count] {
            value = (value << 1) | u64::from(bit);
        }
        Ok(value)
    }

    pub fn read_u64(&self, start: usize, order: ByteOrder) -> Result<u64> {
        let value = self.read_bits(start, 64)?;
        Ok(match order {
            ByteOrder::Big => value,
            ByteOrder::Little => value.swap_bytes(),
        })
    }

    pub fn read_u32(&self, start: usize, order: ByteOrder) -> Result<u32> {
        let value = self.read_bits(start, 32)? as u32;
        Ok(match order {
            ByteOrder::Big => value,
            ByteOrder::Little => value.swap_bytes(),
        })
    }

    /// Parse the ECEF state at bits 60–347.
    pub fn orbital_state(&self, order: ByteOrder) -> Result<OrbitalState> {
        let mut offset = STATE_START;
        let mut position = [0.0f64; 3];
        for component in &mut position {
            *component = f64::from_bits(self.read_u64(offset, order)?);
            offset += 64;
        }
        let mut velocity = [0.0f32; 3];
        for component in &mut velocity {
            *component = f32::from_bits(self.read_u32(offset, order)?);
            offset += 32;
        }
        debug_assert_eq!(offset, STATE_START + STATE_BITS);
        let state = OrbitalState { position, velocity };
        if !state.position.iter().all(|value| value.is_finite())
            || !state.velocity.iter().all(|value| value.is_finite())
        {
            return Err(Error::Code5Input {
                reason: "orbital state contains a non-finite value".to_string(),
            });
        }
        Ok(state)
    }

    /// Parse the 62-bit GPS field with the default 32 s + 30 ns split.
    pub fn gps_time(&self) -> Result<GpsTime> {
        self.gps_time_with_layout(GpsLayout::default())
    }

    pub fn gps_time_with_layout(&self, layout: GpsLayout) -> Result<GpsTime> {
        if layout.seconds_bits > 32 || layout.nanoseconds_bits > 32 {
            return Err(Error::Code5Input {
                reason: "GPS component widths must not exceed 32 bits".to_string(),
            });
        }
        if layout.seconds_bits + layout.nanoseconds_bits > GPS_BITS {
            return Err(Error::Code5Input {
                reason: "GPS layout exceeds the 62-bit field".to_string(),
            });
        }
        let raw = self.read_bits(GPS_START, GPS_BITS)?;
        let seconds = self.read_bits(GPS_START, layout.seconds_bits)? as u32;
        let nanoseconds =
            self.read_bits(GPS_START + layout.seconds_bits, layout.nanoseconds_bits)? as u32;
        Ok(GpsTime {
            seconds,
            nanoseconds,
            raw,
        })
    }
}

/// ECEF position and velocity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OrbitalState {
    /// Three binary64 components, metres.
    pub position: [f64; 3],
    /// Three binary32 components, metres per second.
    pub velocity: [f32; 3],
}

/// Working split of the 62-bit GPS field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GpsLayout {
    pub seconds_bits: usize,
    pub nanoseconds_bits: usize,
}

impl Default for GpsLayout {
    fn default() -> Self {
        Self {
            seconds_bits: 32,
            nanoseconds_bits: 30,
        }
    }
}

/// Decoded GPS time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GpsTime {
    pub seconds: u32,
    pub nanoseconds: u32,
    pub raw: u64,
}

impl GpsTime {
    pub fn is_valid(&self) -> bool {
        self.nanoseconds < 1_000_000_000
    }

    /// Exact GPS nanoseconds since the GPS epoch, if the decoded remainder is valid.
    pub fn total_nanoseconds(&self) -> Option<i64> {
        self.is_valid()
            .then(|| i64::from(self.seconds) * 1_000_000_000 + i64::from(self.nanoseconds))
    }
}

/// Recovered Code 5 directory polynomial, including the implicit degree-24
/// term.
pub const CRC24_POLY: u32 = 0x11F21C5;
pub const CRC24_MASK: u32 = 0x00FF_FFFF;

/// Reverse the low 24 bits.
pub fn reflect24(value: u32) -> u32 {
    let mut reversed = 0u32;
    for bit in 0..24 {
        if value & (1 << bit) != 0 {
            reversed |= 1 << (23 - bit);
        }
    }
    reversed
}

/// Reflected CRC24 over bytes, LSB-first within each byte.
///
/// This is a generic primitive.  The exact Code 5 directory CRC, including the
/// recovered seed and residue, is [`crate::code5::record::directory_crc24`].
pub fn crc24_reflected(data: &[u8], init: u32) -> u32 {
    let polynomial = reflect24(CRC24_POLY & CRC24_MASK);
    let mut register = init & CRC24_MASK;
    for &byte in data {
        for bit in 0..8 {
            let input = (byte >> bit) & 1;
            let feedback = ((register & 1) as u8) ^ input;
            register >>= 1;
            if feedback != 0 {
                register ^= polynomial;
            }
        }
    }
    register & CRC24_MASK
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set_bits(target: &mut [u8], start: usize, value: u64, count: usize) {
        for offset in 0..count {
            target[start + offset] = ((value >> (count - 1 - offset)) & 1) as u8;
        }
    }

    fn block_with_state_and_time(order: ByteOrder) -> SystemBlock {
        let mut bits = vec![0u8; K];
        let position = [1.5f64, -2.25, 3.75];
        let velocity = [10.0f32, -20.0, 30.5];
        let mut offset = STATE_START;
        for value in position {
            let raw = match order {
                ByteOrder::Big => value.to_bits(),
                ByteOrder::Little => value.to_bits().swap_bytes(),
            };
            set_bits(&mut bits, offset, raw, 64);
            offset += 64;
        }
        for value in velocity {
            let raw = match order {
                ByteOrder::Big => value.to_bits(),
                ByteOrder::Little => value.to_bits().swap_bytes(),
            };
            set_bits(&mut bits, offset, u64::from(raw), 32);
            offset += 32;
        }
        set_bits(&mut bits, GPS_START, 123_456, 32);
        set_bits(&mut bits, GPS_START + 32, 789, 30);
        SystemBlock::from_bits(&bits).unwrap()
    }

    #[test]
    fn parses_state_and_time_in_both_byte_orders() {
        for order in [ByteOrder::Big, ByteOrder::Little] {
            let block = block_with_state_and_time(order);
            let state = block.orbital_state(order).unwrap();
            assert_eq!(state.position, [1.5, -2.25, 3.75]);
            assert_eq!(state.velocity, [10.0, -20.0, 30.5]);
            let time = block.gps_time().unwrap();
            assert_eq!(time.seconds, 123_456);
            assert_eq!(time.nanoseconds, 789);
            assert!(time.is_valid());
        }
    }

    #[test]
    fn zero_block_parses_to_zero_state() {
        let block = SystemBlock::from_bits(&[0; K]).unwrap();
        let state = block.orbital_state(ByteOrder::Big).unwrap();
        assert_eq!(state.position, [0.0; 3]);
        assert_eq!(state.velocity, [0.0; 3]);
        let time = block.gps_time().unwrap();
        assert_eq!(time.seconds, 0);
        assert_eq!(time.nanoseconds, 0);
    }

    #[test]
    fn crc24_reflection_matches_a_normal_bitwise_implementation() {
        fn normal(bits: &[u8], init: u32) -> u32 {
            let mut register = init & CRC24_MASK;
            for &bit in bits {
                let feedback = ((register >> 23) & 1) ^ u32::from(bit);
                register = (register << 1) & CRC24_MASK;
                if feedback != 0 {
                    register ^= CRC24_POLY & CRC24_MASK;
                }
            }
            register
        }

        let data = [0x12u8, 0x34, 0x56, 0xAB, 0x00, 0xFF];
        let init = 0xAB_CDEF;
        let lsb_first_bits: Vec<u8> = data
            .iter()
            .flat_map(|byte| (0..8).map(move |bit| (byte >> bit) & 1))
            .collect();
        let reference = normal(&lsb_first_bits, init);
        let reflected = crc24_reflected(&data, reflect24(init));
        assert_eq!(reflected, reflect24(reference));
    }

    #[test]
    fn rejects_wrong_system_block_length() {
        assert!(matches!(
            SystemBlock::from_bytes(&[0; SYSTEM_BYTES - 1]),
            Err(Error::Code5Input { .. })
        ));
    }
}
