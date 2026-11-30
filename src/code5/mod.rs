//! Code 5 payload coding.
//!
//! The frozen QC-LDPC parameters come from Figure 12(a) of the project paper
//! and from the Code 5 entries in `docs/CHANGELOG.md`.  The FEC layer is fully
//! specified and structurally validated; higher-layer record fields are only
//! partially specified by the available material.

mod allocation;
pub(crate) use allocation::VerifiedAllocation;
pub mod fec;
pub mod fields;
pub mod gf2;
pub mod record;

pub use fec::{
    bits_to_bytes_msb, default_code, llr_from_hard_bits, Code5Code, DecodeConfig, DecodeResult,
    BASE_COLS, BASE_MATRIX, BASE_ROWS, CHECK_NODES, DEFAULT_ETA, DEFAULT_ITERATIONS, K, N, PARITY,
    Z,
};
pub use fields::{
    crc24_reflected, reflect24, ByteOrder, GpsLayout, GpsTime, OrbitalState, SystemBlock,
    CRC24_MASK, CRC24_POLY, GPS_BITS, GPS_START, STATE_BITS, STATE_START, SYSTEM_BYTES,
};
pub use record::{
    descramble_codeword, descramble_hard_bits, directory_crc24, parse_directory,
    parse_first_structure, parse_later_record, parse_second_record, Code5Record, Directory,
    FirstStructure, LaterRecord, RecordHeader, TimingWord, AFTER_RECORDS, COUNTER_BIT,
    CRC24_RESIDUE, CRC24_SEED, FLEET_BIT, FLEET_WIDTH, GPS_NANOS_BIT, GPS_NANOS_WIDTH,
    GPS_SECONDS_BIT, GPS_SECONDS_WIDTH, GROUND_VECTOR_BYTES, GROUND_VECTOR_TAIL_OFFSET, HEADER,
    OPTIONAL_HEADER, PN_PHASE, RECORD_OFFSET, RECORD_STEP, SECOND_MARKER, TAG_A, TAG_B, TAIL_BYTES,
    TIMING_BYTE, WORD_BYTES,
};
