//! Check attitude frames against the native recorder's host read boundaries.
use super::{codec::Decoder, imu_serial, serial_record};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use starlink_downlink::bits::format_hex_bytes;
use std::{
    fs::File,
    io::{self, BufRead, BufReader, Read},
    path::Path,
};

#[derive(Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
enum Receipt {
    Start {
        schema: String,
        port: String,
        baud: u32,
        requested_duration_s: u64,
        timing_scope: String,
        host_start_unix_ns: Option<String>,
    },
    Read {
        byte_offset: String,
        length: usize,
        host_elapsed_ns: String,
    },
    End {
        status: String,
        bytes: u64,
        read_batches: usize,
        host_elapsed_ns: String,
        source_sha256: String,
    },
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

pub(super) fn inspect(path: &Path, imu_bench: bool) -> io::Result<Value> {
    let source = BufReader::new(File::open(path)?);
    let receipts = BufReader::new(File::open(serial_record::receipts_path(path))?);
    audit(source, receipts, imu_bench)
}

fn audit(mut source: impl Read, receipts: impl BufRead, imu_bench: bool) -> io::Result<Value> {
    let mut receipts = receipts.lines();
    let header = receipts
        .next()
        .transpose()?
        .ok_or_else(|| invalid("missing serial capture header"))?;
    let Receipt::Start {
        schema,
        port,
        baud,
        requested_duration_s,
        timing_scope,
        host_start_unix_ns,
    } = serde_json::from_str(&header)?
    else {
        return Err(invalid("expected serial capture header"));
    };
    if schema != "leopnt.serial-receipts/v1"
        || timing_scope != "host_read_completion"
        || port.is_empty()
        || baud == 0
        || requested_duration_s == 0
    {
        return Err(invalid("unknown serial receipt format or timing scope"));
    }

    let mut buffer = [0; serial_record::MAX_READ_BYTES];
    let mut digest = Sha256::new();
    let mut decoder = Decoder::default();
    let mut imu = imu_bench.then(imu_serial::Audit::default);
    let mut offset = 0;
    let mut read_batches_seen = 0;
    let mut last_read = 0;
    let mut frames = 0;
    let mut attitude_batches = 0;
    let mut previous_attitude_read = None;
    let mut gaps = Vec::new();

    while let Some(line) = receipts.next() {
        match serde_json::from_str::<Receipt>(&line?)? {
            Receipt::Read {
                byte_offset,
                length,
                host_elapsed_ns,
            } => {
                let tick = host_elapsed_ns.parse::<u128>().ok();
                let Some(tick) = tick.filter(|&tick| tick >= last_read) else {
                    return Err(invalid("invalid serial read completion time"));
                };
                if byte_offset.parse::<u64>() != Ok(offset) || !(1..=buffer.len()).contains(&length)
                {
                    return Err(invalid("serial read byte range does not match capture"));
                }
                let bytes = &mut buffer[..length];
                source.read_exact(bytes)?;
                digest.update(&*bytes);
                offset += length as u64;
                last_read = tick;
                read_batches_seen += 1;
                if let Some(imu) = imu.as_mut() {
                    imu.push(bytes, tick);
                    continue;
                }
                let count = decoder.push(bytes).len();
                frames += count;
                if count > 0 {
                    attitude_batches += 1;
                    if let Some(previous) = previous_attitude_read.replace(tick) {
                        gaps.push(tick - previous);
                    }
                }
            }
            Receipt::End {
                status,
                bytes,
                read_batches,
                host_elapsed_ns,
                source_sha256,
            } => {
                let end = host_elapsed_ns
                    .parse::<u128>()
                    .map_err(|_| invalid("invalid serial capture end time"))?;
                let digest = format_hex_bytes(&digest.finalize());
                if !matches!(status.as_str(), "completed" | "interrupted")
                    || end < last_read
                    || (status == "completed"
                        && end < u128::from(requested_duration_s) * 1_000_000_000)
                    || bytes != offset
                    || read_batches != read_batches_seen
                    || source_sha256 != digest
                    || receipts.next().transpose()?.is_some()
                    || source.read(&mut buffer[..1])? != 0
                {
                    return Err(invalid("serial capture does not match receipt summary"));
                }
                gaps.sort_unstable();
                let percentile_ms = |percent: usize| {
                    if gaps.is_empty() {
                        return None;
                    }
                    let index = (gaps.len() * percent).div_ceil(100) - 1;
                    Some(gaps[index] as f64 / 1_000_000.0)
                };
                let mut report = if let Some(imu) = imu {
                    imu.report()
                } else {
                    json!({
                        "schema": "leopnt.attitude-serial-preflight/v1",
                        "status": if frames > 0 {"available"} else {"unavailable"},
                        "reason": (frames == 0).then_some("no_valid_7e23_attitude_frames"),
                        "valid_quaternion_frames": frames,
                        "read_batches_with_quaternions": attitude_batches,
                        "additional_quaternions_in_same_read": frames - attitude_batches,
                        "attitude_read_interval_samples": gaps.len(),
                        "attitude_read_interval_p50_ms": percentile_ms(50),
                        "attitude_read_interval_p95_ms": percentile_ms(95),
                        "attitude_read_interval_max_ms": percentile_ms(100),
                        "device_acquisition_time": null,
                        "device_acquisition_time_reason": "the_7e23_attitude_message_carries_only_the_quaternion",
                        "gnss_attitude_time_alignment": null,
                        "body_frame_alignment": null,
                    })
                };
                report["port"] = json!(port);
                report["baud_bits_per_s"] = json!(baud);
                report["source_bytes"] = json!(offset);
                report["source_sha256"] = json!(digest);
                report["recording_status"] = json!(status);
                report["byte_coverage_verified"] = json!(true);
                report["host_recording_elapsed_ns"] = json!(host_elapsed_ns);
                report["host_start_unix_ns"] = json!(host_start_unix_ns);
                report["read_batches"] = json!(read_batches);
                report["timing_scope"] = json!(timing_scope);
                return Ok(report);
            }
            Receipt::Start { .. } => {
                return Err(invalid("unexpected second serial capture header"))
            }
        }
    }
    Err(invalid("missing serial capture receipt summary"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audit_uses_packet_completion_batch_and_leaves_sensor_time_unknown() {
        let frame = [
            0x7e, 0x23, 21, 0x16, 0, 0, 0x80, 0x3f, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x8b,
        ];
        let raw = frame.repeat(3);
        let header = json!({"event":"start","schema":"leopnt.serial-receipts/v1","port":"COM5","baud":115200,
            "requested_duration_s":1,"timing_scope":"host_read_completion"});
        let read = |offset, len, ns: u64| {
            json!({"event":"read","byte_offset":format!("{offset}"),"length":len,
            "host_elapsed_ns":ns.to_string()})
        };
        let footer = |bytes: &[u8], read_batches| {
            json!({"event":"end","status":"completed","bytes":bytes.len(),
            "read_batches":read_batches,"host_elapsed_ns":"1000000000","source_sha256":format_hex_bytes(&Sha256::digest(bytes))})
        };
        let index = format!(
            "{header}\n{}\n{}\n{}\n{}\n",
            read(0, 6, 1_000_000),
            read(6, 36, 3_000_000),
            read(42, 21, 15_000_000),
            footer(&raw, 3)
        );
        let report = audit(raw.as_slice(), index.as_bytes(), false).unwrap();
        assert_eq!(report["valid_quaternion_frames"], 3);
        assert_eq!(report["read_batches_with_quaternions"], 2);
        assert_eq!(report["additional_quaternions_in_same_read"], 1);
        assert_eq!(report["attitude_read_interval_p50_ms"], 12.0);
        assert!(report["device_acquisition_time"].is_null());
        assert!(report["gnss_attitude_time_alignment"].is_null());
        assert!(audit(&raw[..62], index.as_bytes(), false).is_err());
        let empty = format!("{header}\n{}\n", footer(&[], 0));
        let report = audit([].as_slice(), empty.as_bytes(), false).unwrap();
        assert_eq!(report["status"], "unavailable");
        assert!(report["attitude_read_interval_p50_ms"].is_null());

        let report = audit(raw.as_slice(), index.as_bytes(), true).unwrap();
        assert_eq!(report["status"], "unavailable");
        assert_eq!(report["byte_coverage_verified"], true);
        assert_eq!(report["valid_frames"], 0);
        assert!(report["sensor_acquisition_time"].is_null());
    }
}
