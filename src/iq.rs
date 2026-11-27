//! Raw IQ input.
//!
//! The published recording is little-endian signed `int16`, interleaved I and
//! Q.  It contains 12,500,000 complex samples at 250 MS/s (50 ms).

use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

use crate::complex::Complex32;
use crate::{Error, Result};

/// Receiver sampling rate of the published capture.
pub const SAMPLE_RATE_HZ: u32 = 250_000_000;
/// Complex samples in the published 50 ms capture.
pub const COMPLEX_SAMPLES: usize = 12_500_000;
/// Capture duration in seconds.
pub const DURATION_SECONDS: f64 = 0.05;
/// Raw file size in bytes.
pub const FILE_BYTES: usize = COMPLEX_SAMPLES * 4;

/// Decode little-endian interleaved `int16` bytes into complex samples.
///
/// The byte slice must contain a whole number of I/Q pairs.  An optional
/// expected sample count is checked when the whole capture is read.
pub fn decode_interleaved_i16(bytes: &[u8], expected: Option<usize>) -> Result<Vec<Complex32>> {
    if bytes.len() % 4 != 0 {
        return Err(Error::InvalidIqLength { bytes: bytes.len() });
    }

    let actual = bytes.len() / 4;
    if let Some(expected) = expected {
        if actual != expected {
            return Err(Error::SampleCountMismatch { expected, actual });
        }
    }

    let mut samples = Vec::with_capacity(actual);
    for pair in bytes.chunks_exact(4) {
        let i = i16::from_le_bytes([pair[0], pair[1]]);
        let q = i16::from_le_bytes([pair[2], pair[3]]);
        samples.push(Complex32::new(f32::from(i), f32::from(q)));
    }
    Ok(samples)
}

/// Read and decode a raw IQ file.
pub fn read_file(path: impl AsRef<Path>) -> Result<Vec<Complex32>> {
    let file = File::open(path)?;
    read(BufReader::new(file))
}

/// Read and decode raw IQ bytes from any reader.
pub fn read(mut reader: impl Read) -> Result<Vec<Complex32>> {
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes)?;
    decode_interleaved_i16(&bytes, None)
}

/// Streaming reader for captures that should not be held in memory.
pub struct IqReader<R> {
    inner: R,
    remaining: Option<usize>,
    buffer: [u8; 4],
}

impl<R: Read> IqReader<R> {
    /// Create a reader with no declared sample count.
    pub fn new(inner: R) -> Self {
        Self {
            inner,
            remaining: None,
            buffer: [0; 4],
        }
    }

    /// Create a reader that stops after `samples` complex values.
    pub fn with_expected_samples(inner: R, samples: usize) -> Self {
        Self {
            inner,
            remaining: Some(samples),
            buffer: [0; 4],
        }
    }

    /// Read the next complex sample.
    ///
    /// Returns `Ok(None)` at a clean end of input.
    pub fn next_sample(&mut self) -> Result<Option<Complex32>> {
        if self.remaining == Some(0) {
            return Ok(None);
        }
        match read_full(&mut self.inner, &mut self.buffer)? {
            0 => Ok(None),
            4 => {
                if let Some(remaining) = &mut self.remaining {
                    *remaining -= 1;
                }
                let i = i16::from_le_bytes([self.buffer[0], self.buffer[1]]);
                let q = i16::from_le_bytes([self.buffer[2], self.buffer[3]]);
                Ok(Some(Complex32::new(f32::from(i), f32::from(q))))
            }
            read => Err(Error::InvalidIqLength { bytes: read }),
        }
    }
}

impl<R: Read> Iterator for IqReader<R> {
    type Item = Result<Complex32>;

    fn next(&mut self) -> Option<Self::Item> {
        match self.next_sample() {
            Ok(Some(sample)) => Some(Ok(sample)),
            Ok(None) => None,
            Err(error) => Some(Err(error)),
        }
    }
}

fn read_full(reader: &mut impl Read, buffer: &mut [u8]) -> Result<usize> {
    let mut filled = 0;
    while filled < buffer.len() {
        match reader.read(&mut buffer[filled..])? {
            0 => break,
            read => filled += read,
        }
    }
    Ok(filled)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_bytes(i: i16, q: i16) -> [u8; 4] {
        let mut bytes = [0; 4];
        bytes[..2].copy_from_slice(&i.to_le_bytes());
        bytes[2..].copy_from_slice(&q.to_le_bytes());
        bytes
    }

    #[test]
    fn decodes_little_endian_pairs() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&sample_bytes(1, 2));
        bytes.extend_from_slice(&sample_bytes(-1, 0));
        let samples = decode_interleaved_i16(&bytes, Some(2)).unwrap();
        assert_eq!(
            samples,
            vec![Complex32::new(1.0, 2.0), Complex32::new(-1.0, 0.0)]
        );
    }

    #[test]
    fn rejects_partial_pairs() {
        assert!(matches!(
            decode_interleaved_i16(&[0, 0, 0], None),
            Err(Error::InvalidIqLength { bytes: 3 })
        ));
    }

    #[test]
    fn streaming_matches_bulk_decode() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&sample_bytes(10, -20));
        bytes.extend_from_slice(&sample_bytes(30, -40));
        let bulk = decode_interleaved_i16(&bytes, None).unwrap();

        let mut reader = IqReader::new(&bytes[..]);
        let mut streamed = Vec::new();
        while let Some(sample) = reader.next_sample().unwrap() {
            streamed.push(sample);
        }
        assert_eq!(bulk, streamed);
    }
}
