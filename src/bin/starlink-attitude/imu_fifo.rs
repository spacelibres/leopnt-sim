//! Byte-verified inspection for the bench-only XW Z1 hardware FIFO recorder.
use super::imu_serial::{crc16, DeviceSettings, FifoSettings, Sample as BenchSample};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub(super) const MAGIC: [u8; 4] = [0x7e, b'I', b'M', b'F'];
const FIFO_BYTES: usize = 512;
const OVERFLOW: u8 = 1;
const FULL_OR_INVALID_COUNT: u8 = 2;

#[derive(Serialize, Deserialize)]
struct Sample {
    source_byte_offset: u64,
    accelerometer_counts: [i16; 3],
    gyroscope_counts: [i16; 3],
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature_counts: Option<i16>,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Settings {
    who_am_i: u8,
    accelerometer_config: u8,
    gyroscope_config: u8,
    sample_divider: u8,
    fifo_config: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    wire_version: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    accelerometer_filter: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    fifo_sources: Option<u8>,
}

#[derive(Serialize, Deserialize)]
pub(super) struct Block {
    source_byte_offset: u64,
    host_read_completion_ns: String,
    sequence: u32,
    device_fifo_read_before_us: u64,
    device_fifo_read_after_us: u64,
    observed_fifo_bytes: usize,
    overflow_flag: bool,
    full_or_invalid_count: bool,
    continuity_segment: Option<usize>,
    device_settings: Settings,
    samples: Vec<Sample>,
}

impl Block {
    pub(super) fn has_samples(&self) -> bool {
        !self.samples.is_empty()
    }

    pub(super) fn into_samples(self) -> impl Iterator<Item = BenchSample> {
        let segment = self.continuity_segment;
        let decoded = self.device_settings;
        let settings = DeviceSettings {
            who_am_i: decoded.who_am_i,
            accelerometer_config: decoded.accelerometer_config,
            gyroscope_config: decoded.gyroscope_config,
            fifo: Some(FifoSettings {
                wire_version: decoded.wire_version.unwrap_or(1),
                sample_divider: decoded.sample_divider,
                fifo_config: decoded.fifo_config,
                accelerometer_filter: decoded.accelerometer_filter,
                fifo_sources: decoded.fifo_sources,
            }),
        };
        self.samples.into_iter().filter_map(move |row| {
            Some(BenchSample {
                source_byte_offset: row.source_byte_offset,
                continuous_segment: segment?,
                accelerometer_counts: row.accelerometer_counts,
                gyroscope_counts: row.gyroscope_counts,
                temperature_counts: row.temperature_counts,
                settings,
            })
        })
    }
}

#[derive(Default)]
pub(super) struct Audit {
    seen: bool,
    blocks: Vec<Block>,
    bad_checksums: usize,
    invalid_blocks: usize,
    unsupported_versions: usize,
    data_runs: usize,
    overflow_blocks: usize,
    suspected_full_blocks: usize,
    valid_samples: usize,
}

impl Audit {
    /// Return the validated record length or discard a byte while resynchronizing.
    pub(super) fn push_candidate(
        &mut self,
        bytes: &[u8],
        offset: u64,
        host_tick: u128,
    ) -> Option<usize> {
        self.seen = true;
        let version = *bytes.get(4)?;
        let (header_bytes, sample_bytes) = match version {
            1 => (34, 12),
            2 => (36, 14),
            _ => {
                self.unsupported_versions += 1;
                return Some(1);
            }
        };
        let count = usize::from(*bytes.get(5)?);
        if count > FIFO_BYTES / sample_bytes {
            self.invalid_blocks += 1;
            return Some(1);
        }
        let end = header_bytes + count * sample_bytes;
        let frame = bytes.get(..end + 2)?;
        if crc16(&frame[..end]) != u16::from_le_bytes(frame[end..].try_into().unwrap()) {
            self.bad_checksums += 1;
            return Some(1);
        }
        let flags = frame[6];
        let settings = Settings {
            who_am_i: frame[7],
            accelerometer_config: frame[8],
            gyroscope_config: frame[9],
            sample_divider: frame[10],
            fifo_config: frame[11],
            wire_version: (version == 2).then_some(version),
            accelerometer_filter: (version == 2).then(|| frame[34]),
            fifo_sources: (version == 2).then(|| frame[35]),
        };
        let sequence = u32::from_le_bytes(frame[12..16].try_into().unwrap());
        let before = u64::from_le_bytes(frame[16..24].try_into().unwrap());
        let after = u64::from_le_bytes(frame[24..32].try_into().unwrap());
        let observed = usize::from(u16::from_le_bytes(frame[32..34].try_into().unwrap()));
        let overflow = flags & OVERFLOW != 0;
        let full_or_invalid_count = flags & FULL_OR_INVALID_COUNT != 0;
        let valid_data =
            count > 0 && flags == 0 && observed < FIFO_BYTES && observed / sample_bytes == count;
        let valid_marker = count == 0
            && flags != 0
            && flags & !(OVERFLOW | FULL_OR_INVALID_COUNT) == 0
            && full_or_invalid_count == (observed >= FIFO_BYTES);
        if (!valid_data && !valid_marker)
            || after < before
            || !matches!(settings.who_am_i, 0x70 | 0x71)
            || [
                settings.accelerometer_config,
                settings.gyroscope_config,
                settings.sample_divider,
                settings.fifo_config,
            ] != [0x08, 0x18, 9, 0x43]
            || (version == 2 && (frame[34] != 3 || frame[35] != 0xf8))
        {
            self.invalid_blocks += 1;
            return Some(frame.len());
        }
        let continuity_segment = valid_data.then(|| {
            if let Some(segment) = self.blocks.last().and_then(|previous| {
                (sequence == previous.sequence.wrapping_add(1)
                    && before >= previous.device_fifo_read_after_us
                    && before > previous.device_fifo_read_before_us
                    && settings == previous.device_settings)
                    .then_some(previous.continuity_segment)
                    .flatten()
            }) {
                return segment;
            }
            let segment = self.data_runs;
            self.data_runs += 1;
            segment
        });
        let samples = frame[header_bytes..end]
            .chunks_exact(sample_bytes)
            .enumerate()
            .map(|(index, sample)| {
                let word = |offset| i16::from_be_bytes([sample[offset], sample[offset + 1]]);
                Sample {
                    source_byte_offset: offset + (header_bytes + index * sample_bytes) as u64,
                    accelerometer_counts: std::array::from_fn(|axis| word(2 * axis)),
                    gyroscope_counts: std::array::from_fn(|axis| word(sample_bytes - 6 + 2 * axis)),
                    temperature_counts: (version == 2).then(|| word(6)),
                }
            })
            .collect();
        self.overflow_blocks += usize::from(overflow);
        self.suspected_full_blocks += usize::from(full_or_invalid_count);
        self.valid_samples += count;
        self.blocks.push(Block {
            source_byte_offset: offset,
            host_read_completion_ns: host_tick.to_string(),
            sequence,
            device_fifo_read_before_us: before,
            device_fifo_read_after_us: after,
            observed_fifo_bytes: observed,
            overflow_flag: overflow,
            full_or_invalid_count,
            continuity_segment,
            device_settings: settings,
            samples,
        });
        Some(frame.len())
    }

    pub(super) fn report(self, trailing_partial: bool) -> Option<Value> {
        if !self.seen && !trailing_partial {
            return None;
        }
        Some(json!({
            "schema": "leopnt.aircraft-imu-bench-fifo-uart/v1",
            "status": if self.valid_samples > 0 { "available" } else { "unavailable" },
            "reason": (self.valid_samples == 0).then_some("no_valid_xw_imu_fifo_samples"),
            "raw_axis_frame": "sensor_axes_before_firmware_corrections",
            "axis_unit": "raw_register_counts",
            "device_timing_scope": "esp_timer_before_fifo_status_to_after_fifo_drain_status",
            "nominal_configured_fifo_rate_hz": self.blocks.first().map(|_| 100),
            "timing_provenance": {
                "device_fifo_read_timestamps_and_raw_words": "decoded",
                "host_read_completion_ns": "measured",
                "configured_rate_counts_and_continuity_segments": "derived"
            },
            "valid_data_blocks": self.blocks.iter().filter(|block| !block.samples.is_empty()).count(),
            "valid_fifo_samples": self.valid_samples,
            "continuous_received_segments": self.data_runs,
            "overflow_blocks": self.overflow_blocks,
            "full_or_invalid_count_blocks": self.suspected_full_blocks,
            "bad_checksums": self.bad_checksums,
            "invalid_blocks": self.invalid_blocks,
            "unsupported_versions": self.unsupported_versions,
            "trailing_partial_block": trailing_partial,
            "blocks": self.blocks,
            "lost_hardware_samples": null,
            "lost_hardware_samples_reason": "the_fifo_reports_overflow_without_a_hardware_sample_counter",
            "sensor_acquisition_time": null,
            "sensor_acquisition_time_reason": "the_hardware_fifo_does_not_embed_sample_timestamps",
            "gnss_imu_time_alignment": null,
            "dynamic_replay_ready": false,
        }))
    }
}
