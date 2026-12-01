//! The exact retained bytes verified by both the receiver log and lab modulator.
use crate::bits::{bytes_to_bits_msb, parse_hex_bytes};
use crate::code5::{default_code, Code5Record};
use crate::header::PduHeader;
use crate::{Error, Result};
use sha2::{Digest, Sha256};

pub(crate) struct VerifiedAllocation {
    pub header_bits: Vec<u8>,
    pub codewords: Vec<Vec<u8>>,
    pub record: Code5Record,
    pub digest: String,
}

impl VerifiedAllocation {
    pub fn parse(h1: &str, words: &[String]) -> Result<Self> {
        let invalid = |message: &str| Error::InvalidArgument {
            message: message.into(),
        };
        let header_bytes = parse_hex_bytes(h1)?;
        let h = PduHeader::from_retained(&bytes_to_bits_msb(&header_bytes))?;
        let mut digest = Sha256::new();
        digest.update(&header_bytes);
        let entries = &h.entries;
        if h.prefix != crate::receiver::header::FIRST_HEADER_PREFIX
            || h.blocks != 2
            || entries.len() != 1
            || entries[0].index_8bit != 5
        {
            return Err(invalid("unsupported first Code 5 allocation"));
        }
        if words.is_empty() || usize::from(entries[0].quantity) != words.len() {
            return Err(invalid("word count differs from the received allocation"));
        }
        let mut bits = Vec::with_capacity(words.len());
        for hex in words {
            let bytes = parse_hex_bytes(hex)?;
            digest.update(&bytes);
            let word = bytes_to_bits_msb(&bytes);
            if !default_code().is_codeword(&word)? {
                return Err(invalid("post-FEC Code 5 parity failed"));
            }
            bits.push(word);
        }
        let record = Code5Record::from_codewords(&bits)?.validate_allocation()?;
        Ok(Self {
            header_bits: bytes_to_bits_msb(&header_bytes),
            codewords: bits,
            record,
            digest: format!("{:x}", digest.finalize()),
        })
    }
}
