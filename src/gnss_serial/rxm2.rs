//! CASIC R6.1.7 RXM2-MEASX, §3.11.1. Time is receiver-local, even when valid.
use crate::doppler::SPEED_OF_LIGHT_M_S;

const FRACTION_PER_MILLISECOND: i64 = 1 << 30;
const MILLISECONDS_PER_WEEK: i64 = 604_800_000;
pub(super) const MAX_PAYLOAD_LEN: usize = 16 + 32 * u8::MAX as usize;

pub(super) struct Frame<'a> {
    pub(super) week: u16,
    pub(super) clock_jump: bool,
    tow: Option<i64>,
    entries: &'a [u8],
}

impl<'a> Frame<'a> {
    pub(super) fn read(body: &'a [u8]) -> Option<Self> {
        let header = body.get(..16)?;
        let entries = &body[16..];
        if entries.len() != usize::from(header[11]) * 32 {
            return None;
        }
        let whole_ms = u32::from_le_bytes(header[0..4].try_into().ok()?);
        let sub_ms = i32::from_le_bytes(header[4..8].try_into().ok()?);
        let tow = i64::from(whole_ms) * FRACTION_PER_MILLISECOND + i64::from(sub_ms);
        // Week, time of week and the receiver's timing reliability flag.
        let valid = header[12] & 0x0b == 0x0b
            && (0..MILLISECONDS_PER_WEEK * FRACTION_PER_MILLISECOND).contains(&tow);
        Some(Self {
            week: u16::from_le_bytes(header[8..10].try_into().ok()?),
            clock_jump: header[12] & 16 != 0,
            tow: valid.then_some(tow),
            entries,
        })
    }

    pub(super) fn tow_s(&self) -> Option<f64> {
        self.tow
            .map(|tow| tow as f64 / (1000 * FRACTION_PER_MILLISECOND) as f64)
    }

    pub(super) fn epoch_100ns(&self) -> Option<i64> {
        let tow = self.tow?;
        let whole_ticks = (i64::from(self.week) * MILLISECONDS_PER_WEEK
            + tow / FRACTION_PER_MILLISECOND)
            * 10_000;
        let fractional_ticks = (tow % FRACTION_PER_MILLISECOND * 10_000
            + FRACTION_PER_MILLISECOND / 2)
            / FRACTION_PER_MILLISECOND;
        Some(whole_ticks + fractional_ticks)
    }

    pub(super) fn measurements(&self) -> impl Iterator<Item = Measurement<'a>> {
        self.entries.chunks_exact(32).map(Measurement::read)
    }
}

pub(super) struct Measurement<'a>(&'a [u8; 32]);

impl<'a> Measurement<'a> {
    pub(super) fn read(entry: &'a [u8]) -> Self {
        Self(entry.try_into().unwrap())
    }

    pub(super) fn flags(&self) -> u8 {
        self.0[30]
    }

    pub(super) fn prn(&self) -> u8 {
        self.0[21]
    }

    pub(super) fn lock_ms(&self) -> u16 {
        u16::from_le_bytes(self.0[24..26].try_into().unwrap())
    }

    pub(super) fn cn0_db_hz(&self) -> f64 {
        f64::from(self.0[26])
    }

    pub(super) fn code_m(&self) -> Option<f64> {
        let metres = f64::from_le_bytes(self.0[..8].try_into().unwrap());
        // A tracked code with unresolved integer-millisecond ambiguity is not a range.
        (self.flags() & 0x11 == 0x11 && metres.is_finite() && metres > 0.0).then_some(metres)
    }

    pub(super) fn phase_m(&self) -> Option<f64> {
        let metres = f64::from_le_bytes(self.0[8..16].try_into().unwrap());
        (self.flags() & 2 != 0 && metres.is_finite()).then_some(metres)
    }

    pub(super) fn phase_rate_m_s(&self) -> Option<f64> {
        let rate = f64::from(f32::from_le_bytes(self.0[16..20].try_into().unwrap()));
        (self.flags() & 2 != 0 && rate.is_finite()).then_some(rate)
    }

    pub(super) fn rinex_signal(&self) -> Option<(char, &'static str, f64)> {
        // CASBIN signal IDs, not UBX signal IDs. Use only the reference channels
        // whose observation code is unambiguous in RINEX 3.05.
        let (system, band, frequency_hz) = match (self.0[20], self.0[22], self.prn()) {
            (0, 0, 1..=32) => ('G', "1C", 1_575_420_000.0),
            (1, 10 | 11, 1..=63) => ('C', "2I", 1_561_098_000.0),
            (1, 12 | 13, 1..=63) => ('C', "6I", 1_268_520_000.0),
            (1, 17 | 18, 1..=63) => ('C', "7I", 1_207_140_000.0),
            _ => return None,
        };
        Some((system, band, SPEED_OF_LIGHT_M_S / frequency_hz))
    }
}
