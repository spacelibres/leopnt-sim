//! Error type shared by all layers.

use std::fmt;
use std::io;

/// Result alias used throughout the crate.
pub type Result<T> = std::result::Result<T, Error>;

/// Errors raised while parsing or unpacking the downlink.
#[derive(Debug)]
pub enum Error {
    /// Underlying I/O failure.
    Io(io::Error),
    /// A raw IQ file must contain a whole number of interleaved `i16` pairs.
    InvalidIqLength { bytes: usize },
    /// The loaded sample count differs from the expected count.
    SampleCountMismatch { expected: usize, actual: usize },
    /// A subcarrier index is not in the loaded plan.
    InvalidCarrier { carrier: i16 },
    /// A slot index lies outside the analysed frame.
    InvalidSlot { slot: u16 },
    /// A resource ordinal does not match its subcarrier.
    InconsistentResource { slot: u16, q: u16, k: i16 },
    /// A resource range is empty or not ordered in scan order.
    InvalidRange,
    /// A bit vector has an unexpected length.
    InvalidBitLength { expected: usize, actual: usize },
    /// A value is neither zero nor one where a bit was required.
    InvalidBit { value: u8 },
    /// A convolutional coding block is not 114 coded bits.
    InvalidCodingBlock { bits: usize },
    /// A header does not contain the declared number of 32-bit blocks.
    InvalidHeaderLength { blocks: usize, bits: usize },
    /// The CRC computed from the retained bits differs from the received byte.
    CrcMismatch { computed: u8, observed: u8 },
    /// One block did not end in the six-zero tail.
    NonZeroTail { block: usize },
    /// Re-encoding a decoded block does not reproduce the received bits.
    ReencodingMismatch { block: usize, mismatches: usize },
    /// The Viterbi trellis has no path ending in the zero state.
    NoViterbiPath,
    /// The header layout could not be interpreted unambiguously.
    InvalidHeader { reason: String },
    /// A CSV row is malformed.
    InvalidCsv { line: usize, reason: String },
    /// A textual number could not be parsed.
    InvalidNumber { field: &'static str, value: String },
    /// The requested frame is not present in the dataset.
    UnknownFrame { frame: String },
    /// No working allocation unit is defined for an MCS index.
    UnsupportedAllocation { mcs: u16 },
    /// A command-line argument is missing or malformed.
    InvalidArgument { message: String },
    /// A Code 5 input vector is malformed.
    Code5Input { reason: String },
    /// The frozen Code 5 matrix does not have the documented structure.
    Code5Structure { reason: String },
    /// The IQ receiver could not complete an acquisition or demodulation step.
    Receiver { reason: String },
    /// A Starlink ephemeris manifest line is malformed.
    Manifest { line: usize, reason: String },
    /// A CCSDS OCM line or section is malformed.
    Ocm { line: usize, reason: String },
    /// An ephemeris download failed.
    EphemerisFetch { url: String, reason: String },
    /// A receiver/scenario input is invalid or a scenario cannot be evaluated.
    Scenario { reason: String },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "I/O error: {e}"),
            Self::InvalidIqLength { bytes } => {
                write!(f, "IQ file length {bytes} is not a multiple of 4 bytes")
            }
            Self::SampleCountMismatch { expected, actual } => {
                write!(f, "expected {expected} complex samples, found {actual}")
            }
            Self::InvalidCarrier { carrier } => {
                write!(f, "subcarrier {carrier} is not loaded")
            }
            Self::InvalidSlot { slot } => write!(f, "slot {slot} is outside 0..=301"),
            Self::InconsistentResource { slot, q, k } => write!(
                f,
                "resource (s={slot}, q={q}, k={k}) is not consistent with the carrier plan"
            ),
            Self::InvalidRange => write!(f, "resource range is empty or unordered"),
            Self::InvalidBitLength { expected, actual } => {
                write!(f, "expected {expected} bits, found {actual}")
            }
            Self::InvalidBit { value } => write!(f, "value {value} is not a bit"),
            Self::InvalidCodingBlock { bits } => {
                write!(f, "coding block has {bits} bits, expected 114")
            }
            Self::InvalidHeaderLength { blocks, bits } => write!(
                f,
                "header with {blocks} blocks carries {bits} retained bits, expected {}",
                blocks * 32
            ),
            Self::CrcMismatch { computed, observed } => write!(
                f,
                "CRC mismatch: computed 0x{computed:02X}, observed 0x{observed:02X}"
            ),
            Self::NonZeroTail { block } => {
                write!(f, "block {block} does not end in six zero tail bits")
            }
            Self::ReencodingMismatch { block, mismatches } => write!(
                f,
                "block {block} re-encoding differs in {mismatches} coded bits"
            ),
            Self::NoViterbiPath => write!(f, "no Viterbi path reaches the zero state"),
            Self::InvalidHeader { reason } => write!(f, "invalid PDU header: {reason}"),
            Self::InvalidCsv { line, reason } => {
                write!(f, "CSV line {line}: {reason}")
            }
            Self::InvalidNumber { field, value } => {
                write!(f, "cannot parse {field} from {value:?}")
            }
            Self::UnknownFrame { frame } => write!(f, "unknown frame {frame:?}"),
            Self::UnsupportedAllocation { mcs } => {
                write!(f, "no working allocation unit for MCS index {mcs}")
            }
            Self::InvalidArgument { message } => write!(f, "{message}"),
            Self::Code5Input { reason } => write!(f, "invalid Code 5 input: {reason}"),
            Self::Code5Structure { reason } => {
                write!(f, "invalid Code 5 structure: {reason}")
            }
            Self::Receiver { reason } => write!(f, "receiver: {reason}"),
            Self::Manifest { line, reason } => {
                write!(f, "ephemeris manifest line {line}: {reason}")
            }
            Self::Ocm { line, reason } => {
                write!(f, "OCM line {line}: {reason}")
            }
            Self::EphemerisFetch { url, reason } => {
                write!(f, "ephemeris download {url}: {reason}")
            }
            Self::Scenario { reason } => write!(f, "scenario: {reason}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<io::Error> for Error {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}
