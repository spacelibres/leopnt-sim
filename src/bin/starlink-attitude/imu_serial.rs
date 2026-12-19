//! Inspect UART records from the dedicated XW Z1 IMU bench program.

use super::{attitude_capture, imu_fifo};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{io, path::Path};

const MAGIC: [u8; 4] = [0x7e, b'I', b'M', b'U'];
const VERSION: u8 = 1;
const LEN: usize = 44;

pub(super) fn crc16(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0xffff, |mut crc, &byte| {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
        crc
    })
}

#[derive(Serialize, Deserialize)]
struct RegisterSample {
    pub(super) source_byte_offset: u64,
    host_read_completion_ns: String,
    pub(super) monotonic_segment: u64,
    pub(super) poll_sequence: u32,
    device_read_before_us: u64,
    device_read_after_us: u64,
    pub(super) accelerometer_counts: [i16; 3],
    pub(super) gyroscope_counts: [i16; 3],
    pub(super) temperature_counts: i16,
    who_am_i: u8,
    accelerometer_config: u8,
    gyroscope_config: u8,
}

impl RegisterSample {
    fn follows(&self, previous: &Self) -> bool {
        self.monotonic_segment == previous.monotonic_segment
            && self.poll_sequence.wrapping_sub(previous.poll_sequence) == 1
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub(super) struct FifoSettings {
    pub(super) wire_version: u8,
    pub(super) sample_divider: u8,
    pub(super) fifo_config: u8,
    pub(super) accelerometer_filter: Option<u8>,
    pub(super) fifo_sources: Option<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub(super) struct DeviceSettings {
    pub(super) who_am_i: u8,
    pub(super) accelerometer_config: u8,
    pub(super) gyroscope_config: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) fifo: Option<FifoSettings>,
}

pub(super) struct Sample {
    pub(super) source_byte_offset: u64,
    pub(super) continuous_segment: usize,
    pub(super) accelerometer_counts: [i16; 3],
    pub(super) gyroscope_counts: [i16; 3],
    pub(super) temperature_counts: Option<i16>,
    pub(super) settings: DeviceSettings,
}

#[derive(Deserialize)]
struct InspectedCapture {
    source_sha256: String,
    recording_status: String,
    host_start_unix_ns: Option<String>,
    host_recording_elapsed_ns: String,
    samples: Vec<RegisterSample>,
    fifo: Option<InspectedFifo>,
}

#[derive(Deserialize)]
struct InspectedFifo {
    blocks: Vec<imu_fifo::Block>,
}

pub(super) struct Capture {
    pub(super) source_sha256: String,
    pub(super) recording_status: String,
    pub(super) samples: Vec<Sample>,
    host_start_unix_ns: Option<String>,
    host_recording_elapsed_ns: String,
}

impl Capture {
    pub(super) fn read(path: &Path) -> io::Result<Self> {
        Self::from_report(attitude_capture::inspect(path, true)?)
    }

    pub(super) fn from_report(report: Value) -> io::Result<Self> {
        let inspected: InspectedCapture = serde_json::from_value(report)?;
        if !inspected.samples.is_empty()
            && inspected
                .fifo
                .as_ref()
                .is_some_and(|fifo| fifo.blocks.iter().any(imu_fifo::Block::has_samples))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "a bench calibration or replay capture must use one acquisition format",
            ));
        }
        let samples = if inspected.samples.is_empty() {
            inspected
                .fifo
                .into_iter()
                .flat_map(|fifo| fifo.blocks)
                .flat_map(imu_fifo::Block::into_samples)
                .collect()
        } else {
            // Collapse only adjacent direct-register frames into a continuous segment.
            let mut segment = 0;
            let mut previous = None;
            inspected
                .samples
                .iter()
                .map(|frame| {
                    if previous
                        .replace(frame)
                        .is_some_and(|prior| !frame.follows(prior))
                    {
                        segment += 1;
                    }
                    Sample {
                        source_byte_offset: frame.source_byte_offset,
                        continuous_segment: segment,
                        accelerometer_counts: frame.accelerometer_counts,
                        gyroscope_counts: frame.gyroscope_counts,
                        temperature_counts: Some(frame.temperature_counts),
                        settings: DeviceSettings {
                            who_am_i: frame.who_am_i,
                            accelerometer_config: frame.accelerometer_config,
                            gyroscope_config: frame.gyroscope_config,
                            fifo: None,
                        },
                    }
                })
                .collect()
        };
        Ok(Self {
            samples,
            source_sha256: inspected.source_sha256,
            recording_status: inspected.recording_status,
            host_start_unix_ns: inspected.host_start_unix_ns,
            host_recording_elapsed_ns: inspected.host_recording_elapsed_ns,
        })
    }

    pub(super) fn session_span(&self) -> Option<(u128, u128)> {
        let start = self.host_start_unix_ns.as_deref()?.parse::<u128>().ok()?;
        Some((
            start,
            start.checked_add(self.host_recording_elapsed_ns.parse().ok()?)?,
        ))
    }

    pub(super) fn frame_index(&self, offset: u64) -> Option<usize> {
        self.samples
            .binary_search_by_key(&offset, |frame| frame.source_byte_offset)
            .ok()
    }
}

#[derive(Default)]
pub(super) struct Audit {
    pending: Vec<u8>,
    consumed: u64,
    samples: Vec<RegisterSample>,
    unsupported_versions: u64,
    bad_checksums: u64,
    invalid_records: u64,
    sequence_gaps: u64,
    missing_poll_slots: u64,
    max_read_width_us: Option<u64>,
    max_sample_read_start_gap_us: Option<u64>,
    fifo: imu_fifo::Audit,
}

impl Audit {
    pub(super) fn push(&mut self, bytes: &[u8], host_tick: u128) {
        self.pending.extend_from_slice(bytes);
        let mut cursor = 0;
        while let Some(candidate) = self
            .pending
            .get(cursor..)
            .filter(|bytes| bytes.len() >= MAGIC.len())
        {
            if candidate.starts_with(&imu_fifo::MAGIC) {
                let Some(length) =
                    self.fifo
                        .push_candidate(candidate, self.consumed + cursor as u64, host_tick)
                else {
                    break;
                };
                cursor += length;
                continue;
            }
            if !candidate.starts_with(&MAGIC) {
                cursor += 1;
                continue;
            }
            let Some(&version) = candidate.get(4) else {
                break;
            };
            if version != VERSION {
                self.unsupported_versions += 1;
                cursor += 1;
                continue;
            }
            let Some(frame) = candidate.get(..LEN) else {
                break;
            };
            if crc16(&frame[..42]) != u16::from_le_bytes(frame[42..].try_into().unwrap()) {
                self.bad_checksums += 1;
                cursor += 1;
                continue;
            }
            let before = u64::from_le_bytes(frame[9..17].try_into().unwrap());
            let after = u64::from_le_bytes(frame[17..25].try_into().unwrap());
            if after < before || !matches!(frame[39], 0x70 | 0x71) || frame[40..42] != [0x08, 0x18]
            {
                self.invalid_records += 1;
                cursor += LEN;
                continue;
            }
            let sequence = u32::from_le_bytes(frame[5..9].try_into().unwrap());
            let width = after - before;
            self.max_read_width_us = self.max_read_width_us.max(Some(width));
            let mut segment = 0;
            if let Some(last) = self.samples.last() {
                segment = last.monotonic_segment;
                let step = sequence.wrapping_sub(last.poll_sequence);
                if before >= last.device_read_after_us
                    && before > last.device_read_before_us
                    && (1..0x8000_0000).contains(&step)
                {
                    let gap = before - last.device_read_before_us;
                    self.max_sample_read_start_gap_us =
                        self.max_sample_read_start_gap_us.max(Some(gap));
                    self.sequence_gaps += u64::from(step > 1);
                    self.missing_poll_slots += u64::from(step - 1);
                } else {
                    segment += 1;
                }
            }
            let word = |index: usize| i16::from_be_bytes([frame[index], frame[index + 1]]);
            self.samples.push(RegisterSample {
                source_byte_offset: self.consumed + cursor as u64,
                host_read_completion_ns: host_tick.to_string(),
                monotonic_segment: segment,
                poll_sequence: sequence,
                device_read_before_us: before,
                device_read_after_us: after,
                accelerometer_counts: std::array::from_fn(|axis| word(25 + 2 * axis)),
                gyroscope_counts: std::array::from_fn(|axis| word(33 + 2 * axis)),
                temperature_counts: word(31),
                who_am_i: frame[39],
                accelerometer_config: frame[40],
                gyroscope_config: frame[41],
            });
            cursor += LEN;
        }
        self.consumed += cursor as u64;
        self.pending.drain(..cursor);
    }

    pub(super) fn report(self) -> Value {
        let last = self.samples.last();
        let trailing_partial = self
            .pending
            .windows(MAGIC.len())
            .any(|bytes| bytes == MAGIC)
            || (1..MAGIC.len()).any(|count| self.pending.ends_with(&MAGIC[..count]));
        let trailing_fifo = self.pending.starts_with(&imu_fifo::MAGIC)
            || self.pending.ends_with(&imu_fifo::MAGIC[..3]);
        let mut result = json!({
            "schema": "leopnt.aircraft-imu-bench-uart/v1",
            "status": if last.is_some() {"available"} else {"unavailable"},
            "reason": last.is_none().then_some("no_valid_xw_imu_bench_uart_records"),
            "scope": "xw_imu_bench_register_image",
            "provenance": "decoded_and_derived",
            "raw_axis_frame": "sensor_axes_before_firmware_corrections",
            "axis_and_temperature_unit": "raw_register_counts",
            "device_timing_scope": "esp_timer_before_data_ready_status_to_after_register_burst",
            "device_timing_origin": "local_esp_timer_initialization",
            "sensor_acquisition_time": null,
            "gnss_imu_time_alignment": null,
            "independent_imu_calibration": null,
            "dynamic_replay_ready": false,
            "valid_frames": self.samples.len(),
            "bad_checksums": self.bad_checksums,
            "unsupported_versions": self.unsupported_versions,
            "invalid_records": self.invalid_records,
            "trailing_partial_frame": trailing_partial,
            "monotonic_segments": last.map_or(0, |sample| sample.monotonic_segment + 1),
            "observed_sequence_gaps": self.sequence_gaps,
            "missing_poll_slots_within_segments": self.missing_poll_slots,
            "maximum_device_read_width_us": self.max_read_width_us,
            "maximum_observed_read_start_gap_us": self.max_sample_read_start_gap_us,
            "samples": self.samples,
        });
        if let Some(fifo) = self.fifo.report(trailing_fifo) {
            if last.is_none() && fifo["status"] == "available" {
                result["status"] = json!("available");
                result["reason"] = Value::Null;
                result["scope"] = json!("xw_imu_fifo_bench");
                result["device_timing_scope"] = fifo["device_timing_scope"].clone();
            }
            result["fifo"] = fifo;
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: [u8; LEN] = [
        126, 73, 77, 85, 1, 254, 255, 255, 255, 10, 0, 0, 0, 0, 0, 0, 0, 25, 0, 0, 0, 0, 0, 0, 0,
        0, 1, 255, 254, 111, 0, 16, 10, 128, 1, 0, 0, 0, 50, 112, 8, 24, 173, 38,
    ];

    fn recheck(mut frame: [u8; LEN]) -> [u8; LEN] {
        let crc = crc16(&frame[..42]);
        frame[42..].copy_from_slice(&crc.to_le_bytes());
        frame
    }

    fn fifo_block(
        sequence: u32,
        read_us: u64,
        observed: u16,
        flags: u8,
        raw: &[[i16; 6]],
    ) -> Vec<u8> {
        let mut bytes = vec![
            0x7e,
            b'I',
            b'M',
            b'F',
            1,
            raw.len() as u8,
            flags,
            0x70,
            0x08,
            0x18,
            9,
            0x43,
        ];
        bytes.extend(sequence.to_le_bytes());
        bytes.extend(read_us.to_le_bytes());
        bytes.extend((read_us + 40).to_le_bytes());
        bytes.extend(observed.to_le_bytes());
        for sample in raw {
            for axis in sample {
                bytes.extend(axis.to_be_bytes());
            }
        }
        bytes.extend(crc16(&bytes).to_le_bytes());
        bytes
    }

    #[test]
    fn fifo_batches_preserve_sample_order_and_split_continuity_at_faults() {
        let first = fifo_block(
            4,
            100,
            25,
            0,
            &[
                [100, -101, 102, -103, 104, -105],
                [200, -201, 202, -203, 204, -205],
            ],
        );
        let next = fifo_block(5, 200, 12, 0, &[[3; 6]]);
        let overflow = fifo_block(6, 300, 512, 3, &[]);
        let wrong_count = fifo_block(7, 400, 11, 0, &[[0; 6]]);
        let mut bad_crc = fifo_block(8, 500, 12, 0, &[[0; 6]]);
        bad_crc[34] ^= 1;
        let after = fifo_block(9, 600, 12, 0, &[[4; 6]]);
        let after_wire_gap = fifo_block(11, 700, 12, 0, &[[5; 6]]);
        let mut audit = Audit::default();
        audit.push(&first[..20], 1);
        audit.push(&first[20..], 2);
        for bytes in [
            &next,
            &overflow,
            &wrong_count,
            &bad_crc,
            &after,
            &after_wire_gap,
        ] {
            audit.push(bytes, 3);
        }
        audit.push(&after[..40], 4);
        let report = audit.report();
        let fifo = &report["fifo"];
        assert_eq!(report["status"], "available");
        assert_eq!(report["valid_frames"], 0);
        assert_eq!(fifo["valid_data_blocks"], 4);
        assert_eq!(fifo["valid_fifo_samples"], 5);
        assert_eq!(fifo["continuous_received_segments"], 3);
        assert_eq!(fifo["bad_checksums"], 1);
        assert_eq!(fifo["invalid_blocks"], 1);
        assert_eq!(fifo["overflow_blocks"], 1);
        assert_eq!(fifo["full_or_invalid_count_blocks"], 1);
        assert_eq!(fifo["trailing_partial_block"], true);
        assert_eq!(fifo["blocks"][0]["host_read_completion_ns"], "2");
        assert_eq!(fifo["blocks"][0]["samples"][0]["source_byte_offset"], 34);
        assert_eq!(fifo["blocks"][0]["samples"][1]["source_byte_offset"], 46);
        assert_eq!(
            fifo["blocks"][0]["samples"][0]["gyroscope_counts"],
            json!([-103, 104, -105])
        );
        assert_eq!(fifo["blocks"][1]["continuity_segment"], 0);
        assert!(fifo["blocks"][2]["continuity_segment"].is_null());
        assert_eq!(fifo["blocks"][3]["continuity_segment"], 1);
        assert_eq!(fifo["blocks"][4]["continuity_segment"], 2);
        assert!(fifo["sensor_acquisition_time"].is_null());
        assert!(fifo["lost_hardware_samples"].is_null());
        assert!(fifo["gnss_imu_time_alignment"].is_null());
        assert_eq!(report["dynamic_replay_ready"], false);
    }

    #[test]
    fn fifo_v2_import_keeps_sample_temperature_and_rejects_mixed_acquisition_formats() {
        let mut v2 = vec![0x7e, b'I', b'M', b'F', 2, 1, 0, 0x70, 0x08, 0x18, 9, 0x43];
        v2.extend(0u32.to_le_bytes());
        v2.extend(1_000u64.to_le_bytes());
        v2.extend(1_050u64.to_le_bytes());
        v2.extend(14u16.to_le_bytes());
        v2.extend([3, 0xf8]);
        for axis in [1i16, 2, 3, -1200, 4, 5, 6] {
            v2.extend(axis.to_be_bytes());
        }
        v2.extend(crc16(&v2).to_le_bytes());
        let mut audit = Audit::default();
        audit.push(&v2, 1);
        let add_metadata = |mut report: Value| {
            report["source_sha256"] = json!("fixture");
            report["recording_status"] = json!("completed");
            report["host_recording_elapsed_ns"] = json!("1000000000");
            report
        };
        let capture = Capture::from_report(add_metadata(audit.report())).unwrap();
        let sample = &capture.samples[0];
        assert_eq!(sample.source_byte_offset, 36);
        assert_eq!(sample.accelerometer_counts, [1, 2, 3]);
        assert_eq!(sample.gyroscope_counts, [4, 5, 6]);
        assert_eq!(sample.temperature_counts, Some(-1200));
        assert_eq!(sample.settings.fifo.unwrap().fifo_sources, Some(0xf8));

        let mut mixed = Audit::default();
        mixed.push(&v2, 1);
        mixed.push(&FRAME, 2);
        assert_eq!(
            Capture::from_report(add_metadata(mixed.report()))
                .err()
                .unwrap()
                .kind(),
            io::ErrorKind::InvalidData
        );
    }

    #[test]
    fn decodes_signed_axes_and_reports_verified_gaps_after_corrupt_serial_bytes() {
        let mut audit = Audit::default();
        let mut damaged = FRAME;
        damaged[32] ^= 1;
        audit.push(&damaged, 15);
        audit.push(&[0x7e, b'I', b'M', b'U', 2], 20);
        audit.push(&FRAME[..19], 30);
        audit.push(&FRAME[19..], 40);

        let mut wrapped = FRAME;
        wrapped[5..9].copy_from_slice(&1u32.to_le_bytes());
        wrapped[9..17].copy_from_slice(&30_010u64.to_le_bytes());
        wrapped[17..25].copy_from_slice(&30_030u64.to_le_bytes());
        audit.push(&recheck(wrapped), 50);
        let mut restarted = FRAME;
        restarted[5..9].copy_from_slice(&0u32.to_le_bytes());
        audit.push(&recheck(restarted), 60);

        let mut wrong_ranges = FRAME;
        wrong_ranges[40] = 0;
        audit.push(&recheck(wrong_ranges), 70);
        audit.push(&FRAME[..5], 75);
        let report = audit.report();
        assert_eq!(report["bad_checksums"], 1);
        assert_eq!(report["unsupported_versions"], 1);
        assert_eq!(report["invalid_records"], 1);
        assert_eq!(report["valid_frames"], 3);
        assert_eq!(report["maximum_device_read_width_us"], 20);
        assert_eq!(report["maximum_observed_read_start_gap_us"], 30_000);
        assert_eq!(report["missing_poll_slots_within_segments"], 2);
        assert_eq!(report["monotonic_segments"], 2);
        assert_eq!(report["trailing_partial_frame"], true);
        assert_eq!(report["samples"][0]["source_byte_offset"], 49);
        assert_eq!(report["samples"][0]["host_read_completion_ns"], "40");
        assert_eq!(
            report["samples"][0]["accelerometer_counts"],
            json!([1, -2, 28_416])
        );
        assert_eq!(
            report["samples"][0]["gyroscope_counts"],
            json!([-32_767, 0, 50])
        );
        assert_eq!(report["samples"][0]["temperature_counts"], 4106);
        assert!(report["sensor_acquisition_time"].is_null());
        assert!(report["gnss_imu_time_alignment"].is_null());
    }
}
