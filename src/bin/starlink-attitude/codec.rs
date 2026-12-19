const HEADER: [u8; 2] = [0x7e, 0x23];

#[derive(Default)]
pub struct Decoder {
    pending: Vec<u8>,
    consumed: u64,
}

impl Decoder {
    pub fn push(&mut self, bytes: &[u8]) -> Vec<[f32; 4]> {
        let mut quaternions = Vec::new();
        self.feed(bytes, |_, quaternion| quaternions.push(quaternion));
        quaternions
    }

    /// The callback receives the exclusive byte boundary of each verified frame.
    pub(super) fn feed(&mut self, bytes: &[u8], mut emit: impl FnMut(u64, [f32; 4])) {
        self.pending.extend_from_slice(bytes);
        let mut cursor = 0;
        while self.pending.len() - cursor >= 3 {
            let available = &self.pending[cursor..];
            if !available.starts_with(&HEADER) {
                cursor += 1;
                continue;
            }
            let length = usize::from(available[2]);
            if !(5..=64).contains(&length) {
                cursor += 1;
                continue;
            }
            if available.len() < length {
                break;
            }
            let (payload, checksum) = available[..length].split_at(length - 1);
            if payload
                .iter()
                .fold(0u8, |sum, &byte| sum.wrapping_add(byte))
                != checksum[0]
            {
                cursor += 1;
                continue;
            }
            if length == 21 && payload[3] == 0x16 {
                let q = std::array::from_fn(|i| {
                    let offset = 4 + i * 4;
                    f32::from_le_bytes(payload[offset..offset + 4].try_into().unwrap())
                });
                let norm_squared: f32 = q.iter().map(|v| v * v).sum();
                if (0.98..=1.02).contains(&norm_squared) {
                    emit(self.consumed + (cursor + length) as u64, q);
                }
            }
            cursor += length;
        }
        self.pending.drain(..cursor);
        self.consumed += cursor as u64;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A verified 0x16 record from COM3, including the wire checksum.
    const FRAME: [u8; 21] = [
        0x7e, 0x23, 0x15, 0x16, 0xf0, 0x23, 0xfa, 0xbe, 0xbc, 0xaf, 0xbd, 0xbe, 0x1e, 0x19, 0x03,
        0xbf, 0x1c, 0x44, 0x19, 0x3f, 0x2e,
    ];

    #[test]
    fn fragmented_and_corrupt_frames() {
        let mut decoder = Decoder::default();
        let mut damaged = FRAME;
        damaged[8] ^= 2;
        assert!(decoder.push(&damaged).is_empty());
        assert!(decoder.push(&[0x7e, 0x23, 0xff, 0xa0]).is_empty());
        assert!(decoder.push(&FRAME[..8]).is_empty());
        let q = decoder.push(&FRAME[8..]);
        assert_eq!(q.len(), 1);
        assert!((q[0][0] - (-0.48855543)).abs() < 1e-7);
    }

    #[test]
    fn rejects_non_finite_quaternion_with_valid_checksum() {
        let mut frame = FRAME;
        frame[4..8].copy_from_slice(&f32::NAN.to_le_bytes());
        frame[20] = frame[..20]
            .iter()
            .fold(0, |sum: u8, &byte| sum.wrapping_add(byte));
        assert!(Decoder::default().push(&frame).is_empty());
    }

    #[test]
    fn offsets_point_to_the_checksum_even_across_reads() {
        let mut decoder = Decoder::default();
        let mut broken = FRAME;
        broken[20] ^= 2;
        let mut ends = Vec::new();
        let mut feed = |bytes| decoder.feed(bytes, |end, _| ends.push(end));
        feed(&[0, 1, 2]);
        feed(&broken);
        feed(&FRAME[..7]);
        feed(&FRAME[7..]);
        feed(&FRAME);
        assert_eq!(ends, [45, 66]);
    }
}
