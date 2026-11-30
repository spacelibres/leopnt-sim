//! Code 5 byte records after LDPC decoding and descrambling.
//!
//! The layout follows the reference implementation in
//! `experiments/E078`, `E091`, `E094`, `E095`, `E100`, `E101`, and `E137`
//! of `spacelibres/StarlinkDownlinkAnalysis`:
//!
//! ```text
//! system bytes:
//!   [ directory ][ first record ][ second record ][ later records ][ padding ]
//! directory:
//!   byte 0 = length L, byte 1 = 0, alternating tag/length entries,
//!   padding descriptor, and a reflected CRC24 in the final three bytes.
//! first record (starts at L):
//!   bit 11   fleet number (15 bits)
//!   bit 60   ECEF state (3 x binary64 position, 3 x binary32 velocity)
//!   bit 348  GPS seconds (32 bits)
//!   bit 380  GPS nanoseconds (30 bits)
//!   bit 421  frame counter (32 bits, 14-bit value used by E137)
//!   bit 963  layout-dependent selector bit
//!   tail     last 69 bytes; timing word at tail byte 34
//! ```

use crate::bits;
use crate::code5::fec::{K, N};
use crate::code5::fields::{GpsTime, OrbitalState};
use crate::pn::Pn15;
use crate::{Error, Result};

pub const WORD_BYTES: usize = 128;
pub const TAG_A: [u8; 3] = [0x01, 0xF0, 0x0F];
pub const TAG_B: [u8; 4] = [0x10, 0x00, 0xFF, 0x60];
pub const HEADER: [u8; 10] = [0x00, 0x01, 0xF0, 0x0F, 0x36, 0x0A, 0x10, 0x00, 0xFF, 0x60];
pub const OPTIONAL_HEADER: [u8; 10] = [0x00, 0x01, 0xF0, 0x0F, 0x76, 0x08, 0x10, 0x00, 0xFF, 0x60];
pub const AFTER_RECORDS: [u8; 10] = [0x01, 0x4A, 0xD6, 0x9E, 0x59, 0x00, 0x00, 0x0A, 0x80, 0x5D];
pub const SECOND_MARKER: [u8; 2] = [0x08, 0x5D];
pub const RECORD_STEP: usize = 7;
pub const RECORD_OFFSET: usize = 66;

/// PN15 phase and byte-reversal used for Code 5 systematic descrambling.
pub const PN_PHASE: i64 = 21_465;

pub const FLEET_BIT: usize = 11;
pub const FLEET_WIDTH: usize = 15;
pub const STATE_START: usize = 60;
pub const VELOCITY_START: usize = 252;
pub const STATE_END: usize = 348;
pub const GPS_SECONDS_BIT: usize = 348;
pub const GPS_SECONDS_WIDTH: usize = 32;
pub const GPS_NANOS_BIT: usize = 380;
pub const GPS_NANOS_WIDTH: usize = 30;
pub const COUNTER_BIT: usize = 421;
pub const COUNTER_WIDTH: usize = 32;
pub const TAIL_BYTES: usize = 69;
pub const TIMING_BYTE: usize = 34;
/// Offset of the 192-bit H3 ground vector inside the 69-byte tail.
pub const GROUND_VECTOR_TAIL_OFFSET: usize = 9;
/// Length of the H3 ground vector: three little-endian binary64 components.
pub const GROUND_VECTOR_BYTES: usize = 24;

pub const CRC24_POLY: u32 = 0x011F_21C5;
pub const CRC24_SEED: u32 = 0xF4C_AD4;
pub const CRC24_RESIDUE: u32 = 0x53_0AC1;

/// Parsed directory at the start of the Code 5 allocation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Directory {
    pub length: usize,
    pub record_lengths: Vec<usize>,
    pub padding_bytes: usize,
    pub record_starts: Vec<usize>,
    pub total_bytes: usize,
}

/// One 7-byte record header entry from the first record structure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecordHeader {
    pub tag: [u8; 2],
    pub id: u16,
    pub ordinal: u8,
}

/// First-record structure and optional variant detection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FirstStructure {
    pub record_offset: usize,
    pub anchor: bool,
    pub prefix: bool,
    pub rows: Vec<RecordHeader>,
    pub tags_match: bool,
    pub paired: bool,
    pub low_bit: bool,
    pub ordinals_match: bool,
    pub full_match: bool,
    pub reverse_tag_variant: bool,
    pub predicted_next_record: Option<usize>,
    pub next_record_match: bool,
}

/// Timing word from the 69-byte tail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimingWord {
    pub raw: u16,
    pub countdown: u8,
    pub groups: u8,
    pub other_bits: u16,
}

/// Later record type and counter/field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LaterRecord {
    Type01 { counter: u32 },
    Type03 { counter: u32 },
    Type02 { field: u32 },
    Other { tag: u8 },
}

/// A fully parsed Code 5 allocation.
#[derive(Clone, Debug, PartialEq)]
pub struct Code5Record {
    pub directory: Directory,
    pub span: usize,
    pub crc_ok: bool,
    pub first: FirstStructure,
    pub orbital_state: OrbitalState,
    pub gps: GpsTime,
    pub counter: u32,
    pub counter_14bit: u16,
    pub fleet_number: u16,
    pub second: Option<Vec<[u8; 8]>>,
    pub later: Vec<LaterRecord>,
    pub timing: Option<TimingWord>,
    pub selector_65: Option<u8>,
    pub optional_ids: Vec<u16>,
    pub record_bit_963: Option<u8>,
    pub tail_slots: Option<[u8; 8]>,
    /// Decoded H3 ground vector in WGS84 ECEF metres.
    pub ground_vector: Option<[f64; 3]>,
    pub zero_tail: Option<bool>,
    pub padding_zero: Option<bool>,
    pub capacity: bool,
}

impl Code5Record {
    /// Check the directory CRC and capacity after verifying all declared words.
    pub(crate) fn validate_allocation(self) -> Result<Self> {
        if !self.crc_ok || !self.capacity {
            return Err(code5_input(
                "Code 5 directory failed CRC24 or allocation capacity check",
            ));
        }
        Ok(self)
    }

    /// Parse an allocation from concatenated de-scrambled system bytes.
    ///
    /// `word_count` is the number of 128-byte Code 5 system blocks in the
    /// allocation and is used for the capacity check.
    pub fn from_system_bytes(data: &[u8], word_count: usize) -> Result<Self> {
        let directory = parse_directory(data)?;
        let length = directory.length;
        if data.len() < length {
            return Err(code5_input("directory exceeds the supplied bytes"));
        }
        if data.len() < 7 {
            return Err(code5_input("record span is not available"));
        }
        let span = (u16::from_le_bytes([data[5], data[6]]) >> 4) as usize;

        let observed_crc: [u8; 3] = data[length - 3..length]
            .try_into()
            .expect("three directory CRC bytes");
        let crc_ok = directory_crc24(&data[..length - 3]) == observed_crc;

        let first = parse_first_structure(data);
        if data.len() < length + span {
            return Err(code5_input(format!(
                "first record needs {} bytes, found {}",
                length + span,
                data.len()
            )));
        }
        let record = &data[length..length + span];

        let mut position = [0.0f64; 3];
        for (index, component) in position.iter_mut().enumerate() {
            let raw = read_bits_le(record, STATE_START + index * 64, 64)?;
            *component = f64::from_bits(raw);
        }
        let mut velocity = [0.0f32; 3];
        for (index, component) in velocity.iter_mut().enumerate() {
            let raw = read_bits_le(record, VELOCITY_START + index * 32, 32)? as u32;
            *component = f32::from_bits(raw);
        }
        let orbital_state = OrbitalState { position, velocity };

        let seconds = read_bits_le(record, GPS_SECONDS_BIT, GPS_SECONDS_WIDTH)? as u32;
        let nanoseconds = read_bits_le(record, GPS_NANOS_BIT, GPS_NANOS_WIDTH)? as u32;
        let gps_raw = read_bits_le(record, GPS_SECONDS_BIT, GPS_SECONDS_WIDTH + GPS_NANOS_WIDTH)?;
        let gps = GpsTime {
            seconds,
            nanoseconds,
            raw: gps_raw,
        };
        let counter = read_bits_le(record, COUNTER_BIT, COUNTER_WIDTH)? as u32;
        let fleet_number = read_bits_le(record, FLEET_BIT, FLEET_WIDTH)? as u16;

        let mut second = None;
        let mut later = Vec::new();
        for (index, &record_length) in directory.record_lengths.iter().enumerate() {
            let start = directory.record_starts[index];
            let end = start + record_length;
            if end > data.len() {
                continue;
            }
            let payload = &data[start..end];
            if index == 1 {
                second = parse_second_record(payload).ok();
            } else if index >= 2 {
                later.push(parse_later_record(payload));
            }
        }

        let timing = if record.len() >= TAIL_BYTES {
            let tail = &record[record.len() - TAIL_BYTES..];
            Some(decode_timing_word(u16::from_le_bytes([
                tail[TIMING_BYTE],
                tail[TIMING_BYTE + 1],
            ])))
        } else {
            None
        };

        let selector_65 = record.get(65).copied();
        let optional_ids = parse_optional_ids(record, span);
        let record_bit_963 = record.get(120).map(|byte| (byte >> 3) & 1);
        let (tail_slots, zero_tail, ground_vector) = if record.len() >= TAIL_BYTES {
            let tail = &record[record.len() - TAIL_BYTES..];
            let slots = tail[36..44].try_into().ok();
            (
                slots,
                Some(tail[44..].iter().all(|&byte| byte == 0)),
                read_ground_vector(tail),
            )
        } else {
            (None, None, None)
        };

        let padding_zero = if directory.padding_bytes == 0 {
            Some(true)
        } else {
            let start = directory
                .total_bytes
                .saturating_sub(directory.padding_bytes);
            if directory.total_bytes <= data.len() {
                Some(
                    data[start..directory.total_bytes]
                        .iter()
                        .all(|&byte| byte == 0),
                )
            } else {
                None
            }
        };

        let capacity = directory.total_bytes == WORD_BYTES * word_count;
        Ok(Self {
            directory,
            span,
            crc_ok,
            first,
            orbital_state,
            gps,
            counter,
            counter_14bit: (counter & 0x3FFF) as u16,
            fleet_number,
            second,
            later,
            timing,
            selector_65,
            optional_ids,
            record_bit_963,
            tail_slots,
            ground_vector,
            zero_tail,
            padding_zero,
            capacity,
        })
    }

    /// Parse from complete 2048-bit Code 5 codewords.
    pub fn from_codewords(codewords: &[Vec<u8>]) -> Result<Self> {
        let pn = Pn15::new();
        let mut data = Vec::with_capacity(codewords.len() * WORD_BYTES);
        for codeword in codewords {
            data.extend_from_slice(&descramble_codeword(codeword, &pn)?);
        }
        Self::from_system_bytes(&data, codewords.len())
    }

    /// WGS84 geodetic position of the decoded satellite state.
    pub fn satellite_geodetic(&self) -> crate::geodesy::Geodetic {
        crate::geodesy::ecef_to_geodetic(self.orbital_state.position)
    }

    /// WGS84 geodetic position of the decoded H3 ground vector.
    pub fn ground_geodetic(&self) -> Option<crate::geodesy::Geodetic> {
        self.ground_vector.map(crate::geodesy::ecef_to_geodetic)
    }

    /// Geocentric radius of the decoded satellite state, in metres.
    pub fn satellite_geocentric_radius_m(&self) -> f64 {
        crate::geodesy::geocentric_radius(self.orbital_state.position)
    }
}

/// Descramble one 2048-bit Code 5 codeword into its 128-byte system block.
pub fn descramble_codeword(codeword: &[u8], pn: &Pn15) -> Result<[u8; WORD_BYTES]> {
    if codeword.len() != N {
        return Err(Error::InvalidBitLength {
            expected: N,
            actual: codeword.len(),
        });
    }
    descramble_hard_bits(&codeword[..K], pn)
}

/// Descramble 1024 systematic hard bits into 128 bytes.
///
/// `pn[r] = P[(21465 + (r XOR 7)) mod 32767]`; the result is packed LSB-first.
pub fn descramble_hard_bits(hard_bits: &[u8], pn: &Pn15) -> Result<[u8; WORD_BYTES]> {
    if hard_bits.len() != K {
        return Err(Error::InvalidBitLength {
            expected: K,
            actual: hard_bits.len(),
        });
    }
    bits::validate(hard_bits)?;
    let mut bytes = [0u8; WORD_BYTES];
    for (index, &bit) in hard_bits.iter().enumerate() {
        let scramble = pn.bit(PN_PHASE + (index ^ 7) as i64);
        bytes[index / 8] |= (bit ^ scramble) << (index % 8);
    }
    Ok(bytes)
}

/// Extract the 192-bit H3 ground vector from the 69-byte tail.
///
/// The field is three little-endian binary64 WGS84 ECEF components at tail
/// offset 9.  A real H3 centre lies on the ellipsoid, so the extraction also
/// rejects non-finite values and points that fail the ellipsoid equation.
fn read_ground_vector(tail: &[u8]) -> Option<[f64; 3]> {
    let start = GROUND_VECTOR_TAIL_OFFSET;
    let end = start + GROUND_VECTOR_BYTES;
    if tail.len() < end {
        return None;
    }
    let mut vector = [0.0f64; 3];
    for (index, value) in vector.iter_mut().enumerate() {
        let offset = start + 8 * index;
        let bytes: [u8; 8] = tail[offset..offset + 8].try_into().ok()?;
        *value = f64::from_le_bytes(bytes);
        if !value.is_finite() {
            return None;
        }
    }
    let radius = crate::geodesy::geocentric_radius(vector);
    if !(6_000_000.0..=6_500_000.0).contains(&radius) {
        return None;
    }
    if crate::geodesy::ellipsoid_residual(vector).abs() > 1.0e-9 {
        return None;
    }
    Some(vector)
}

/// Parse the directory.  See `experiments/E100` `parse_directory`.
pub fn parse_directory(data: &[u8]) -> Result<Directory> {
    if data.len() < 2 || data[1] != 0 {
        return Err(code5_input("invalid Code 5 directory prefix"));
    }
    let length = data[0] as usize;
    if !(18..=WORD_BYTES.min(data.len())).contains(&length) {
        return Err(code5_input(format!(
            "directory length {length} is outside 18..={}",
            WORD_BYTES.min(data.len())
        )));
    }

    let body = &data[2..length - 3];
    let mut position = 0;
    let mut record_lengths = Vec::new();
    loop {
        let tag: &[u8] = if record_lengths.len() % 2 == 0 {
            &TAG_A
        } else {
            &TAG_B
        };
        if body[position..].len() < tag.len() + 2 || !body[position..].starts_with(tag) {
            break;
        }
        position += tag.len();
        let mut value = u16::from_le_bytes([body[position], body[position + 1]]) as usize;
        position += 2;
        if tag == TAG_A {
            if value & 15 != 6 {
                return Err(code5_input("unexpected flags after 01 f0 0f"));
            }
            value >>= 4;
        }
        if value == 0 {
            return Err(code5_input("zero-length Code 5 record"));
        }
        record_lengths.push(value);
    }
    if record_lengths.len() < 2 {
        return Err(code5_input("missing first record pair"));
    }

    let padding_bytes = if record_lengths.len() % 2 == 1 {
        if body[position..].len() < 3 || body[position] != 0x80 || body[position + 2] >> 4 != 0xF {
            return Err(code5_input("invalid three-byte padding field"));
        }
        let value = u16::from_le_bytes([body[position + 1], body[position + 2]]);
        position += 3;
        usize::from(value & 0x0FFF)
    } else {
        if body[position..].len() < 2 || body[position] & 15 != 8 {
            return Err(code5_input("invalid two-byte padding field"));
        }
        let value = u16::from_le_bytes([body[position], body[position + 1]]);
        position += 2;
        usize::from(value >> 4)
    };
    if body[position..].iter().any(|&byte| byte != 0xFF) {
        return Err(code5_input("unexpected bytes before the directory CRC"));
    }

    let mut record_starts = Vec::with_capacity(record_lengths.len());
    let mut offset = length;
    for &record_length in &record_lengths {
        record_starts.push(offset);
        offset += record_length;
    }
    let total_bytes = offset + padding_bytes;
    Ok(Directory {
        length,
        record_lengths,
        padding_bytes,
        record_starts,
        total_bytes,
    })
}

/// Parse the first-record 7-byte header structure.
pub fn parse_first_structure(data: &[u8]) -> FirstStructure {
    let offset = data.first().copied().unwrap_or(0) as usize;
    let record_offset = offset + RECORD_OFFSET;
    let anchor = data.len() >= offset + RECORD_STEP
        && data[offset..offset + 2] == [0x00, 0x46]
        && data[offset + 4..offset + RECORD_STEP] == [0x00, 0x30, 0x70];
    let prefix = data.get(1..11) == Some(&HEADER[..]);

    let mut rows = Vec::new();
    for index in 0..4 {
        let start = record_offset + index * RECORD_STEP;
        if start + RECORD_STEP <= data.len() {
            rows.push(RecordHeader {
                tag: [data[start], data[start + 1]],
                id: u16::from_le_bytes([data[start + 2], data[start + 3]]),
                ordinal: data[start + 4],
            });
        }
    }

    let tags_match = rows.len() == 4
        && rows[0].tag == [0x40, 0x3F]
        && rows[1].tag == [0x40, 0xBF]
        && rows[2].tag == [0x40, 0x3F]
        && rows[3].tag == [0x40, 0xBF];
    let paired = rows.len() == 4 && rows[0].id == rows[1].id && rows[2].id == rows[3].id;
    let low_bit = rows.len() == 4 && (rows[0].id ^ rows[2].id) == 1;
    let ordinals_match = rows.len() == 4 && rows.iter().map(|row| row.ordinal).eq([0, 32, 64, 96]);
    let full_match = prefix && anchor && tags_match && paired && low_bit && ordinals_match;

    let alternate_order = rows.len() == 4
        && rows[0].id == rows[3].id
        && rows[1].id == rows[2].id
        && rows[0].tag == [0x40, 0xBF]
        && rows[1].tag == [0x40, 0x3F]
        && rows[2].tag == [0x40, 0xBF]
        && rows[3].tag == [0x40, 0x3F]
        && low_bit
        && ordinals_match;
    let reverse_tag_variant = prefix && anchor && alternate_order;

    let predicted_next_record = if prefix {
        Some(record_offset + 28)
    } else if data.get(1..11) == Some(&OPTIONAL_HEADER[..]) {
        Some(record_offset)
    } else {
        None
    };
    let next_record_match = predicted_next_record.is_some_and(|start| {
        start + AFTER_RECORDS.len() <= data.len()
            && data[start..start + AFTER_RECORDS.len()] == AFTER_RECORDS
    });

    FirstStructure {
        record_offset,
        anchor,
        prefix,
        rows,
        tags_match,
        paired,
        low_bit,
        ordinals_match,
        full_match,
        reverse_tag_variant,
        predicted_next_record,
        next_record_match,
    }
}

/// Parse the 13/21-byte second record.
pub fn parse_second_record(payload: &[u8]) -> Result<Vec<[u8; 8]>> {
    if payload.len() < 13 || payload[..2] != SECOND_MARKER || payload.last().copied() != Some(0) {
        return Err(code5_input("unexpected second-record wrapper"));
    }
    let size = u16::from_le_bytes([payload[2], payload[3]]) as usize;
    if size % 8 != 0 || size != payload.len() - 5 {
        return Err(code5_input(
            "inconsistent second-record length or entry size",
        ));
    }
    Ok(payload[4..4 + size]
        .chunks_exact(8)
        .map(|chunk| chunk.try_into().expect("eight-byte entry"))
        .collect())
}

/// Parse a record after the second one.
pub fn parse_later_record(payload: &[u8]) -> LaterRecord {
    let Some(&tag) = payload.first() else {
        return LaterRecord::Other { tag: 0 };
    };
    if payload.len() >= 5 {
        let value = u32::from_le_bytes([payload[1], payload[2], payload[3], payload[4]]);
        match tag {
            1 => {
                return LaterRecord::Type01 {
                    counter: value >> 11,
                }
            }
            3 => {
                return LaterRecord::Type03 {
                    counter: value >> 11,
                }
            }
            2 => return LaterRecord::Type02 { field: value },
            _ => {}
        }
    }
    LaterRecord::Other { tag }
}

/// Decode the 16-bit tail timing word.
pub fn decode_timing_word(raw: u16) -> TimingWord {
    TimingWord {
        raw,
        countdown: ((raw >> 1) & 0x3F) as u8,
        groups: ((raw >> 9) & 7) as u8,
        other_bits: raw & !0x0E7E,
    }
}

/// Predicted countdown value for a frame counter (E137).
pub fn countdown(frame_counter: u32, period: u32, phase: u32, reload_phase: Option<u32>) -> u32 {
    if let Some(reload) = reload_phase {
        if frame_counter % period == reload {
            return period;
        }
    }
    (phase + period - (frame_counter % period) - 1) % period + 1
}

/// Map a tail bit to Code 5 allocation resources (E137).
pub fn tail_resource_positions(
    length: usize,
    span: usize,
    start_bit: usize,
    width: usize,
) -> Vec<usize> {
    let first = 8 * (length + span - TAIL_BYTES + TIMING_BYTE) + start_bit;
    (first..first + width)
        .map(|bit| 228 + (bit / 1024) * 2048 + bit % 1024)
        .collect()
}

/// Recovered Code 5 directory CRC24.
pub fn directory_crc24(prefix: &[u8]) -> [u8; 3] {
    let mut polynomial = view_lsb_first(prefix);
    polynomial = shift_left(&polynomial, 24);
    for bit in 0..24 {
        if (CRC24_SEED >> bit) & 1 != 0 {
            xor_at(&mut polynomial, 8 * (prefix.len() + 3) + bit);
        }
    }
    let remainder = polynomial_remainder(polynomial);
    let mut value = 0u32;
    for (bit, &set) in remainder.iter().enumerate() {
        if set {
            value |= 1 << bit;
        }
    }
    value ^= CRC24_RESIDUE;
    [
        ((value >> 16) as u8).reverse_bits(),
        ((value >> 8) as u8).reverse_bits(),
        (value as u8).reverse_bits(),
    ]
}

fn parse_optional_ids(record: &[u8], span: usize) -> Vec<u16> {
    if span < 69 + 66 || record.len() < span {
        return Vec::new();
    }
    let selected = &record[66..span - 69];
    selected
        .chunks_exact(7)
        .map(|entry| u16::from_le_bytes([entry[2], entry[3]]))
        .collect()
}

fn read_bits_le(data: &[u8], start: usize, width: usize) -> Result<u64> {
    if width == 0 || width > 64 || start + width > data.len() * 8 {
        return Err(code5_input(format!(
            "bit range {start}+{width} is outside the record"
        )));
    }
    let mut value = 0u64;
    for offset in 0..width {
        let position = start + offset;
        let bit = (data[position / 8] >> (position % 8)) & 1;
        value |= u64::from(bit) << offset;
    }
    Ok(value)
}

fn view_lsb_first(data: &[u8]) -> Vec<bool> {
    let mut output = vec![false; data.len() * 8];
    for (index, &byte) in data.iter().enumerate() {
        for bit in 0..8 {
            let position = 8 * (data.len() - 1 - index) + (7 - bit);
            output[position] = (byte >> bit) & 1 != 0;
        }
    }
    output
}

fn shift_left(value: &[bool], amount: usize) -> Vec<bool> {
    let mut output = vec![false; amount];
    output.extend_from_slice(value);
    output
}

fn xor_at(value: &mut Vec<bool>, position: usize) {
    if value.len() <= position {
        value.resize(position + 1, false);
    }
    value[position] = !value[position];
}

fn polynomial_remainder(mut value: Vec<bool>) -> Vec<bool> {
    while let Some(high) = value.iter().rposition(|&bit| bit) {
        if high < 24 {
            break;
        }
        for bit in 0..24 {
            if (CRC24_POLY >> bit) & 1 != 0 {
                value[high - 24 + bit] = !value[high - 24 + bit];
            }
        }
        value[high] = false;
    }
    value.truncate(24);
    value
}

fn code5_input(reason: impl Into<String>) -> Error {
    Error::Code5Input {
        reason: reason.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descrambles_with_the_frozen_pn_phase() {
        let pn = Pn15::new();
        let bytes = descramble_hard_bits(&[0u8; K], &pn).unwrap();
        assert_eq!(
            &bytes[..16],
            &[
                0x03, 0xF6, 0x08, 0x34, 0x30, 0xB8, 0xA3, 0x93, 0xC9, 0x68, 0xB7, 0x73, 0xB3, 0x29,
                0xAA, 0xF5
            ]
        );
    }

    #[test]
    fn parses_the_h3_ground_vector_from_the_tail() {
        let tail = hex_bytes(concat!(
            "014ad69e5900000a805d74532cc65126",
            "c148777d45ccd754c157a817acd76448",
            "416b0202202020202020200400000000",
            "00000000000000000000000000000000",
            "0000000000",
        ));
        assert_eq!(tail.len(), TAIL_BYTES);
        assert_eq!(&tail[..10], &AFTER_RECORDS);
        let vector = read_ground_vector(&tail).expect("H3 ground vector");
        assert!((vector[0] + 731_363.086_574_207_6).abs() < 1e-6);
        assert!((vector[1] + 5_463_857.085_782_833).abs() < 1e-6);
        assert!((vector[2] - 3_197_359.344_471_972).abs() < 1e-6);
        assert!(crate::geodesy::ellipsoid_residual(vector).abs() < 1e-12);
        let geodetic = crate::geodesy::ecef_to_geodetic(vector);
        assert!((geodetic.latitude_deg - 30.281_491_407_582).abs() < 1e-9);
        assert!((geodetic.longitude_deg + 97.623_993_083_531).abs() < 1e-9);
        assert!(geodetic.height_m.abs() < 1e-6);
    }

    #[test]
    fn directory_crc_matches_the_reference_vector() {
        let prefix = hex_bytes("18 00 01 f0 0f 36 0a 10 00 ff 60 15 00 01 f0 0f 26 0f 80 3e f0");
        assert_eq!(directory_crc24(&prefix), [0x3D, 0x69, 0xC6]);
    }

    #[test]
    fn parses_both_directory_terminal_forms() {
        let first = hex_bytes("14 00 01 f0 0f 76 08 10 00 ff 60 15 00 08 05 ff ff 00 00 00");
        let directory = parse_directory(&first).unwrap();
        assert_eq!(directory.record_lengths, vec![135, 21]);
        assert_eq!(directory.padding_bytes, 80);
        assert_eq!(directory.record_starts, vec![20, 155]);
        assert_eq!(directory.total_bytes, 256);

        let second =
            hex_bytes("18 00 01 f0 0f 76 08 10 00 ff 60 15 00 01 f0 0f 26 09 80 3a f0 00 00 00");
        let directory = parse_directory(&second).unwrap();
        assert_eq!(directory.record_lengths, vec![135, 21, 146]);
        assert_eq!(directory.padding_bytes, 58);
        assert_eq!(directory.total_bytes, 384);
    }

    #[test]
    fn rejects_corrupted_directories() {
        let header = hex_bytes("14 00 01 f0 0f 76 08 10 00 ff 60 15 00 08 05 ff ff 00 00 00");
        for (index, value) in [(5usize, 0x77u8), (13, 0x09), (16, 0)] {
            let mut frame = header.clone();
            frame[index] = value;
            assert!(parse_directory(&frame).is_err());
        }
        assert!(parse_directory(&header[..header.len() - 4]).is_err());
    }

    #[test]
    fn parses_first_record_structure() {
        let mut data = vec![0u8; 256];
        data[0] = 32;
        data[1..11].copy_from_slice(&HEADER);
        data[32..39].copy_from_slice(&[0x00, 0x46, 0x40, 0x00, 0x00, 0x30, 0x70]);
        data[98..126].copy_from_slice(&hex_bytes(
            "40 3f 23 11 00 04 00 40 bf 23 11 20 04 00 \
             40 3f 22 11 40 04 00 40 bf 22 11 60 04 40",
        ));
        let structure = parse_first_structure(&data);
        assert_eq!(structure.record_offset, 98);
        assert!(structure.full_match);
        assert_eq!(
            structure.rows.iter().map(|row| row.id).collect::<Vec<_>>(),
            vec![0x1123, 0x1123, 0x1122, 0x1122]
        );

        data[0] = 34;
        assert!(!parse_first_structure(&data).full_match);
    }

    #[test]
    fn optional_header_predicts_the_earlier_marker() {
        let mut data = vec![0u8; 128];
        data[0] = 24;
        data[1..11].copy_from_slice(&OPTIONAL_HEADER);
        data[24..31].copy_from_slice(&[0x00, 0x46, 0xE3, 0x03, 0x00, 0x30, 0x70]);
        data[90..100].copy_from_slice(&AFTER_RECORDS);
        let structure = parse_first_structure(&data);
        assert_eq!(structure.predicted_next_record, Some(90));
        assert!(structure.next_record_match);
    }

    #[test]
    fn parses_second_and_later_records() {
        let item = hex_bytes("08 5d 08 00 78 8f 6e 07 28 3f 00 00 00");
        let entries = parse_second_record(&item).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(&entries[0], &item[4..12]);

        let counter = (11249u32 << 11) | 0x77F;
        let mut header = vec![0x01];
        header.extend_from_slice(&counter.to_le_bytes());
        assert_eq!(
            parse_later_record(&header),
            LaterRecord::Type01 { counter: 11249 }
        );
        header[0] = 0x03;
        assert_eq!(
            parse_later_record(&header),
            LaterRecord::Type03 { counter: 11249 }
        );
    }

    #[test]
    fn decodes_timing_and_tail_positions() {
        let first = decode_timing_word(0x0E6A);
        assert_eq!(
            (first.countdown, first.groups, first.other_bits),
            (53, 7, 0)
        );
        let second = decode_timing_word(0x0181);
        assert_eq!(
            (second.countdown, second.groups, second.other_bits),
            (0, 0, 0x0181)
        );
        assert_eq!(
            tail_resource_positions(24, 135, 1, 6),
            (1221..1227).collect::<Vec<_>>()
        );
        assert_eq!(
            tail_resource_positions(24, 163, 1, 6),
            (2469..2475).collect::<Vec<_>>()
        );
    }

    #[test]
    fn unpacks_state_from_a_record_payload() {
        let values = [7_000_001.25f64, -1202.5, 840.75, -12.125, 7480.5, 0.5];
        let mut raw = Vec::new();
        for value in &values[..3] {
            raw.extend_from_slice(&value.to_le_bytes());
        }
        for value in &values[3..] {
            raw.extend_from_slice(&(*value as f32).to_le_bytes());
        }
        let mut record = vec![0u8; 44];
        for bit_index in 0..288 {
            let bit = (raw[bit_index / 8] >> (bit_index % 8)) & 1;
            let position = STATE_START + bit_index;
            record[position / 8] |= bit << (position % 8);
        }
        let position = [
            f64::from_bits(read_bits_le(&record, STATE_START, 64).unwrap()),
            f64::from_bits(read_bits_le(&record, STATE_START + 64, 64).unwrap()),
            f64::from_bits(read_bits_le(&record, STATE_START + 128, 64).unwrap()),
        ];
        let velocity = [
            f32::from_bits(read_bits_le(&record, VELOCITY_START, 32).unwrap() as u32),
            f32::from_bits(read_bits_le(&record, VELOCITY_START + 32, 32).unwrap() as u32),
            f32::from_bits(read_bits_le(&record, VELOCITY_START + 64, 32).unwrap() as u32),
        ];
        assert_eq!(position, [7_000_001.25, -1202.5, 840.75]);
        assert_eq!(velocity, [-12.125, 7480.5, 0.5]);
    }

    #[test]
    fn parses_a_complete_synthetic_allocation() {
        let mut data = vec![0u8; 256];
        data[0] = 20;
        data[1] = 0;
        data[2..17].copy_from_slice(&hex_bytes("01 f0 0f 36 0a 10 00 ff 60 15 00 48 03 ff ff"));
        let crc = directory_crc24(&data[..17]);
        data[17..20].copy_from_slice(&crc);

        let record = &mut data[20..183];
        record[66..94].copy_from_slice(&hex_bytes(
            "40 3f 23 11 00 04 00 40 bf 23 11 20 04 00 \
             40 3f 22 11 40 04 00 40 bf 22 11 60 04 00",
        ));

        let mut raw = Vec::new();
        for value in [7_000_001.25f64, -1202.5, 840.75] {
            raw.extend_from_slice(&value.to_le_bytes());
        }
        for value in [-12.125f32, 7480.5, 0.5] {
            raw.extend_from_slice(&value.to_le_bytes());
        }
        set_bytes_le(record, STATE_START, &raw);
        set_int_le(record, GPS_SECONDS_BIT, 123_456, 32);
        set_int_le(record, GPS_NANOS_BIT, 789, 30);
        set_int_le(record, COUNTER_BIT, 11_249, 32);
        record[65] = 0x11;
        record[128..130].copy_from_slice(&0x0E6Au16.to_le_bytes());
        record[120] |= 1 << 3;
        // The fixed anchor overwrites the low fleet bits, as in the reference.
        record[..7].copy_from_slice(&[0x00, 0x46, 0x40, 0x00, 0x00, 0x30, 0x70]);

        let second = &mut data[183..204];
        second[..4].copy_from_slice(&hex_bytes("08 5d 10 00"));
        for entry in second[4..20].chunks_exact_mut(8) {
            entry.copy_from_slice(&hex_bytes("78 8f 6e 07 28 3f 00 00"));
        }

        let parsed = Code5Record::from_system_bytes(&data, 2).unwrap();
        assert_eq!(parsed.directory.length, 20);
        assert_eq!(parsed.directory.record_lengths, vec![163, 21]);
        assert_eq!(parsed.directory.padding_bytes, 52);
        assert_eq!(parsed.directory.total_bytes, 256);
        assert!(parsed.capacity);
        assert!(parsed.crc_ok);
        assert!(parsed.first.full_match);
        assert_eq!(parsed.optional_ids, vec![0x1123, 0x1123, 0x1122, 0x1122]);
        assert_eq!(
            parsed.orbital_state.position,
            [7_000_001.25, -1202.5, 840.75]
        );
        assert_eq!(parsed.orbital_state.velocity, [-12.125, 7480.5, 0.5]);
        assert_eq!(parsed.gps.seconds, 123_456);
        assert_eq!(parsed.gps.nanoseconds, 789);
        assert_eq!(parsed.counter, 11_249);
        assert_eq!(parsed.counter_14bit, 11_249);
        assert_eq!(parsed.second.as_ref().unwrap().len(), 2);
        assert_eq!(parsed.timing.unwrap().raw, 0x0E6A);
        assert_eq!(parsed.selector_65, Some(0x11));
        assert_eq!(parsed.record_bit_963, Some(1));
        assert_eq!(parsed.padding_zero, Some(true));
    }

    fn set_int_le(target: &mut [u8], start: usize, value: u64, width: usize) {
        for bit in 0..width {
            let position = start + bit;
            target[position / 8] |= (((value >> bit) & 1) as u8) << (position % 8);
        }
    }

    fn set_bytes_le(target: &mut [u8], start: usize, source: &[u8]) {
        for bit in 0..source.len() * 8 {
            let position = start + bit;
            let value = (source[bit / 8] >> (bit % 8)) & 1;
            target[position / 8] |= value << (position % 8);
        }
    }

    fn hex_bytes(text: &str) -> Vec<u8> {
        let compact: String = text.chars().filter(|ch| !ch.is_whitespace()).collect();
        (0..compact.len())
            .step_by(2)
            .map(|index| u8::from_str_radix(&compact[index..index + 2], 16).unwrap())
            .collect()
    }
}
