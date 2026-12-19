//! Inspect the XW Z1 telemetry snapshots saved by the browser positioning trial.
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use starlink_downlink::bits::format_hex_bytes;
use starlink_downlink::ephemeris::ocm::Epoch;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read};
use std::path::Path;

#[derive(Default, Deserialize)]
#[serde(default)]
struct Aircraft {
    t: Option<f64>,
    dt: Option<f64>,
    txf: Option<u32>,
    rax: Option<f64>,
    ray: Option<f64>,
    raz: Option<f64>,
    rgx: Option<f64>,
    rgy: Option<f64>,
    rgz: Option<f64>,
    gx: Option<f64>,
    gy: Option<f64>,
    gz: Option<f64>,
    gbx: Option<f64>,
    gby: Option<f64>,
    gbz: Option<f64>,
    landed: Option<u8>,
    armed: Option<u8>,
}

#[derive(Deserialize)]
struct EpochLog {
    event: String,
    details: Option<EpochDetails>,
}

#[derive(Deserialize)]
struct EpochDetails {
    aircraft: Option<Aircraft>,
    module: Option<ModuleFix>,
}

#[derive(Deserialize)]
struct ModuleFix {
    utc: Option<String>,
}

#[derive(Clone, Copy, PartialEq)]
struct TimedAxes {
    device_loop_s: f64,
    txf: u32,
    acceleration: [f64; 3],
    gyro: [f64; 3],
}

fn axes(x: Option<f64>, y: Option<f64>, z: Option<f64>) -> Option<[f64; 3]> {
    let value = [x?, y?, z?];
    value
        .iter()
        .all(|component| component.is_finite())
        .then_some(value)
}

impl Aircraft {
    fn device_loop_s(&self) -> Option<f64> {
        self.t.filter(|time| time.is_finite() && *time >= 0.0)
    }
}

fn percentile(values: &mut [f64], quantile_percent: usize) -> Option<f64> {
    values.sort_by(f64::total_cmp);
    (quantile_percent * values.len())
        .div_ceil(100)
        .checked_sub(1)
        .map(|i| values[i])
}

#[derive(Default)]
struct Evidence {
    malformed_lines: u64,
    epochs: u64,
    with_aircraft: u64,
    six_axis_rows: u64,
    with_both_six_axis_and_dated_gnss_fields: u64,
    with_aircraft_and_dated_gnss_fields: u64,
    with_device_time_and_counter: u64,
    firmware_reports_armed: u64,
    firmware_reports_not_landed: u64,
    repeated_snapshot_rows: u64,
    same_loop_tag_changed_rows: u64,
    time_or_counter_decreases: u64,
    device_steps_ms: Vec<f64>,
    txf_steps: Vec<f64>,
    firmware_loop_period_ms: Vec<f64>,
    gyro_norm_residual_rad_s: Vec<f64>,
    previous: Option<TimedAxes>,
}

impl Evidence {
    fn inspect_epoch(&mut self, details: Option<EpochDetails>) {
        self.epochs += 1;
        let Some(details) = details else {
            self.previous = None;
            return;
        };
        let Some(imu) = details.aircraft else {
            self.previous = None;
            return;
        };
        self.with_aircraft += 1;
        let dated_gnss = details
            .module
            .as_ref()
            .and_then(|fix| fix.utc.as_deref())
            .is_some_and(|utc| Epoch::parse_utc(utc).is_ok());
        self.with_aircraft_and_dated_gnss_fields += u64::from(dated_gnss);
        let (Some(acceleration), Some(gyro)) = (
            axes(imu.rax, imu.ray, imu.raz),
            axes(imu.rgx, imu.rgy, imu.rgz),
        ) else {
            self.previous = None;
            return;
        };
        self.six_axis_rows += 1;
        self.with_both_six_axis_and_dated_gnss_fields += u64::from(dated_gnss);
        self.firmware_reports_armed += u64::from(imu.armed == Some(1));
        self.firmware_reports_not_landed += u64::from(imu.landed == Some(0));
        let current = imu
            .device_loop_s()
            .zip(imu.txf)
            .map(|(device_loop_s, txf)| TimedAxes {
                device_loop_s,
                txf,
                acceleration,
                gyro,
            });
        self.with_device_time_and_counter += u64::from(current.is_some());
        let previous = std::mem::replace(&mut self.previous, current);
        if let (Some(previous), Some(current)) = (previous, current) {
            if previous == current {
                self.repeated_snapshot_rows += 1;
                return;
            }
            if current.device_loop_s < previous.device_loop_s || current.txf < previous.txf {
                self.time_or_counter_decreases += 1;
            } else if current.device_loop_s == previous.device_loop_s {
                self.same_loop_tag_changed_rows += 1;
            } else {
                self.device_steps_ms
                    .push((current.device_loop_s - previous.device_loop_s) * 1000.0);
                self.txf_steps.push(f64::from(current.txf - previous.txf));
            }
        }
        if let Some(dt) = imu.dt.filter(|time| time.is_finite() && *time > 0.0) {
            self.firmware_loop_period_ms.push(dt * 1000.0);
        }
        if let (Some(bias), Some(body_gyro)) = (
            axes(imu.gbx, imu.gby, imu.gbz),
            axes(imu.gx, imu.gy, imu.gz),
        ) {
            let unbiased = std::array::from_fn(|axis| gyro[axis] - bias[axis]);
            let norm = |v: [f64; 3]| v[0].hypot(v[1]).hypot(v[2]);
            let residual = (norm(unbiased) - norm(body_gyro)).abs();
            if residual.is_finite() {
                self.gyro_norm_residual_rad_s.push(residual);
            }
        }
    }

    fn report(mut self, source_sha256: String, source_bytes: u64, native: bool) -> Value {
        let scope = if native {
            "native_aircraft_telemetry_capture"
        } else {
            "browser_sampled_aircraft_telemetry_previous_trials"
        };
        let schema = if native {
            "leopnt.aircraft-imu-capture-audit/v1"
        } else {
            "leopnt.aircraft-imu-browser-archive/v1"
        };
        let mut result = json!({
            "schema":schema,"source_sha256":source_sha256,"source_bytes":source_bytes,
            "status":if self.six_axis_rows>0 {"available"} else {"unavailable"},
            "reason":(self.six_axis_rows==0).then_some("no_xw_drone_six_axis_snapshots"),
            "scope":scope,
            "data_provenance":"decoded_and_derived",
            "raw_axes":{"accelerometer":["rax","ray","raz"],"accelerometer_unit":"m/s^2",
                "gyroscope":["rgx","rgy","rgz"],"gyroscope_unit":"rad/s","frame":"imu_sensor_axes_before_firmware_corrections"},
            "malformed_lines":self.malformed_lines,"six_axis_snapshot_rows":self.six_axis_rows,
            "six_axis_rows_with_device_loop_and_counter":self.with_device_time_and_counter,
            "with_aircraft_and_dated_gnss_fields":self.with_aircraft_and_dated_gnss_fields,
            "with_six_axis_and_dated_gnss_fields":self.with_both_six_axis_and_dated_gnss_fields,
            "six_axis_rows_reporting_armed":self.firmware_reports_armed,
            "six_axis_rows_reporting_not_landed":self.firmware_reports_not_landed,
            "repeated_snapshot_rows":self.repeated_snapshot_rows,"same_loop_tag_changed_rows":self.same_loop_tag_changed_rows,
            "time_or_counter_decreases":self.time_or_counter_decreases,
            "device_loop_tag_interval_samples":self.device_steps_ms.len(),
            "device_loop_tag_interval_p50_ms":percentile(&mut self.device_steps_ms,50),
            "device_loop_tag_interval_p95_ms":percentile(&mut self.device_steps_ms,95),
            "transmitted_frame_counter_step_p50":percentile(&mut self.txf_steps,50),
            "transmitted_frame_counter_step_p95":percentile(&mut self.txf_steps,95),
            "reported_firmware_loop_period_p50_ms":percentile(&mut self.firmware_loop_period_ms,50),
            "gyro_internal_consistency_samples":self.gyro_norm_residual_rad_s.len(),
            "raw_minus_firmware_bias_vs_body_gyro_norm_p95_rad_s":percentile(&mut self.gyro_norm_residual_rad_s,95),
            "imu_sample_acquisition_timestamps":null,"gnss_imu_time_alignment":null,"independent_imu_calibration":null,
            "dynamic_replay_ready":false,
            "dynamic_replay_reason":if native {
                "firmware telemetry omits sensor sample timestamps and independent clock or calibration evidence"
            } else {"legacy snapshots omit intervening imu samples, sensor sample timestamps and clock or calibration evidence"},
        });
        if native {
            result["telemetry_records_inspected"] = json!(self.epochs);
        } else {
            result["logged_epochs"] = json!(self.epochs);
            result["epoch_rows_with_aircraft"] = json!(self.with_aircraft);
        }
        result
    }
}

pub(super) fn inspect(path: &Path) -> io::Result<Value> {
    let mut file = BufReader::new(File::open(path)?);
    let mut line = Vec::new();
    let mut digest = Sha256::new();
    let mut byte_count = 0;
    let mut audit = Evidence::default();
    while file.read_until(b'\n', &mut line)? > 0 {
        byte_count += line.len() as u64;
        digest.update(&line);
        match serde_json::from_slice::<EpochLog>(&line) {
            Ok(record) if record.event == "epoch" => audit.inspect_epoch(record.details),
            Ok(_) => {}
            Err(_) => audit.malformed_lines += 1,
        }
        line.clear();
    }
    Ok(audit.report(format_hex_bytes(&digest.finalize()), byte_count, false))
}

#[derive(Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
enum Receipt {
    Start {
        schema: String,
        bridge_session: String,
        start_bridge_us: u64,
        requested_duration_s: u64,
    },
    Read {
        byte_offset: u64,
        byte_count: usize,
        body_read_finished_bridge_us: u64,
        transport: String,
        stream_connection: Option<u64>,
        complete_record: bool,
    },
    End {
        status: String,
        elapsed_bridge_us: u64,
        source_bytes: u64,
        source_sha256: String,
        stream_reads: u64,
        snapshot_reads: u64,
        incomplete_reads: u64,
    },
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

const LONG_STREAM_GAP_US: u64 = 200_000;

#[derive(Clone, Copy)]
struct StreamReceipt {
    connection: u64,
    source_byte_offset: u64,
    host_us: u64,
    counter: Option<u32>,
    device_loop_s: Option<f64>,
}

fn compare_loop_tags(
    before: StreamReceipt,
    after: StreamReceipt,
    adjacent_reads: bool,
) -> Result<f64, &'static str> {
    if before.connection != after.connection {
        return Err("different_stream_connection");
    }
    if !adjacent_reads {
        return Err("intervening_capture_read");
    }
    let (Some((counter_before, counter_after)), Some((loop_before, loop_after))) = (
        before.counter.zip(after.counter),
        before.device_loop_s.zip(after.device_loop_s),
    ) else {
        return Err("missing_send_counter_or_device_loop_tag");
    };
    if counter_after.checked_sub(counter_before) != Some(1) {
        return Err("nonconsecutive_send_counter");
    }
    if loop_after < loop_before {
        return Err("device_loop_tag_decreased");
    }
    let interval_ms = (loop_after - loop_before) * 1_000.0;
    if !interval_ms.is_finite() {
        return Err("device_loop_tag_interval_out_of_range");
    }
    Ok(interval_ms)
}

#[derive(Default)]
struct StreamTiming {
    first_us: Option<u64>,
    previous: Option<StreamReceipt>,
    within_connection_ms: Vec<f64>,
    across_connection_ms: Vec<f64>,
    counter_pairs: u64,
    counter_pairs_with_step_other_than_one: u64,
    long_gaps: Vec<Value>,
    long_gaps_with_comparable_loop_tags: usize,
}

impl StreamTiming {
    fn record(&mut self, after: StreamReceipt, adjacent_reads: bool) {
        self.first_us.get_or_insert(after.host_us);
        let Some(before) = self.previous.replace(after) else {
            return;
        };
        let gap_us = after.host_us - before.host_us;
        let gap_ms = gap_us as f64 / 1_000.0;
        if before.connection == after.connection {
            self.within_connection_ms.push(gap_ms);
            if let Some((before, after)) = before.counter.zip(after.counter) {
                self.counter_pairs += 1;
                self.counter_pairs_with_step_other_than_one +=
                    u64::from(after.checked_sub(before) != Some(1));
            }
        } else {
            self.across_connection_ms.push(gap_ms);
        }
        if gap_us > LONG_STREAM_GAP_US {
            let loop_gap = compare_loop_tags(before, after, adjacent_reads);
            self.long_gaps_with_comparable_loop_tags += usize::from(loop_gap.is_ok());
            self.long_gaps.push(json!({
                "source_byte_offsets": [before.source_byte_offset, after.source_byte_offset],
                "connections": [before.connection, after.connection],
                "host_receipt_gap_ms": gap_ms,
                "reported_device_loop_tags_s": [before.device_loop_s, after.device_loop_s],
                "reported_send_counters": [before.counter, after.counter],
                "reported_loop_tag_gap_ms": loop_gap.ok(),
                "host_gap_minus_reported_loop_tag_gap_ms": loop_gap.ok().map(|ms| gap_ms - ms),
                "unavailable_reason": loop_gap.err(),
            }));
        }
    }

    fn report(mut self, start_us: u64, stop_us: u64) -> Value {
        let connections = self.first_us.map(|_| self.across_connection_ms.len() + 1);
        json!({
            "timing_scope": "host_read_completion_for_complete_stream_records",
            "connections_with_complete_records": connections,
            "first_record_after_start_ms": self.first_us.map(|tick| (tick - start_us) as f64 / 1000.0),
            "last_record_before_deadline_ms": self.previous.map(|receipt| (stop_us - receipt.host_us) as f64 / 1000.0),
            "within_connection_interval_samples": self.within_connection_ms.len(),
            "within_connection_p50_ms": percentile(&mut self.within_connection_ms, 50),
            "within_connection_p95_ms": percentile(&mut self.within_connection_ms, 95),
            "within_connection_max_ms": percentile(&mut self.within_connection_ms, 100),
            "across_connection_interval_samples": self.across_connection_ms.len(),
            "across_connection_max_ms": percentile(&mut self.across_connection_ms, 100),
            "within_connection_send_counter_pairs": self.counter_pairs,
            "within_connection_send_counter_pairs_with_step_other_than_one": self.counter_pairs_with_step_other_than_one,
            "long_receipt_gaps": {
                "strict_threshold_ms": LONG_STREAM_GAP_US / 1000,
                "count": self.long_gaps.len(),
                "count_with_comparable_loop_tags": self.long_gaps_with_comparable_loop_tags,
                "device_time_scope": "reported_firmware_loop_snapshot_tag_not_sensor_acquisition_or_socket_send_time",
                "records": self.long_gaps,
            },
        })
    }
}

pub(super) fn inspect_capture(path: &Path) -> io::Result<Value> {
    let sidecar = super::imu_capture::receipts_path(path);
    let receipts = BufReader::new(File::open(sidecar)?);
    audit_capture(BufReader::new(File::open(path)?), receipts)
}

fn audit_capture(mut source: impl Read, receipts: impl BufRead) -> io::Result<Value> {
    let mut receipts = receipts.lines();
    let header = receipts
        .next()
        .transpose()?
        .ok_or_else(|| invalid("no aircraft IMU receipt header"))?;
    let Receipt::Start {
        schema,
        bridge_session,
        start_bridge_us,
        requested_duration_s,
    } = serde_json::from_str(&header)?
    else {
        return Err(invalid("expected aircraft IMU receipt header"));
    };
    if schema != "leopnt.aircraft-imu-receipts/v1" || bridge_session.parse::<u128>().is_err() {
        return Err(invalid(
            "unknown aircraft IMU receipt schema or bridge session",
        ));
    }
    let stop_us = requested_duration_s
        .checked_mul(1_000_000)
        .and_then(|span| start_bridge_us.checked_add(span))
        .filter(|value| *value > start_bridge_us)
        .ok_or_else(|| invalid("invalid aircraft IMU capture duration"))?;
    let mut last_us = start_bridge_us;
    let mut offset = 0;
    let (mut stream_count, mut snapshot_count, mut incomplete_count) = (0, 0, 0);
    let mut previous_connection = None;
    let mut digest = Sha256::new();
    let mut audit = Evidence::default();
    let mut bytes = Vec::new();
    let mut stream_timing = StreamTiming::default();
    while let Some(line) = receipts.next() {
        match serde_json::from_str::<Receipt>(&line?)? {
            Receipt::Read {
                byte_offset,
                byte_count,
                body_read_finished_bridge_us: tick,
                transport,
                stream_connection,
                complete_record,
            } => {
                if byte_offset != offset
                    || byte_count == 0
                    || byte_count as u64 > super::MAX_TELEMETRY_BYTES + 1
                    || tick < last_us
                    || tick >= stop_us
                {
                    return Err(invalid(
                        "aircraft read byte range or clock order is invalid",
                    ));
                }
                match (transport.as_str(), stream_connection) {
                    ("firmware_http_stream", Some(connection)) if connection > 0 => {
                        stream_count += 1
                    }
                    ("firmware_http_snapshot", None) => snapshot_count += 1,
                    _ => {
                        return Err(invalid(
                            "aircraft read transport or stream connection is invalid",
                        ))
                    }
                }
                let adjacent_stream_reads = complete_record
                    && stream_connection.is_some()
                    && stream_connection == previous_connection;
                if !adjacent_stream_reads {
                    audit.previous = None;
                }
                previous_connection = stream_connection;
                last_us = tick;
                bytes.resize(byte_count, 0);
                source.read_exact(&mut bytes)?;
                if complete_record
                    && stream_connection.is_some()
                    && (!bytes.ends_with(b"\n") || byte_count as u64 > super::MAX_TELEMETRY_BYTES)
                {
                    return Err(invalid("aircraft stream record is missing its closing newline or exceeds the size limit"));
                }
                digest.update(&bytes);
                offset += byte_count as u64;
                if complete_record {
                    let decoded = serde_json::from_slice::<Aircraft>(&bytes);
                    if let Some(connection) = stream_connection {
                        stream_timing.record(
                            StreamReceipt {
                                connection,
                                source_byte_offset: byte_offset,
                                host_us: tick,
                                counter: decoded.as_ref().ok().and_then(|row| row.txf),
                                device_loop_s: decoded
                                    .as_ref()
                                    .ok()
                                    .and_then(Aircraft::device_loop_s),
                            },
                            adjacent_stream_reads,
                        );
                    }
                    match decoded {
                        Ok(aircraft) => audit.inspect_epoch(Some(EpochDetails {
                            aircraft: Some(aircraft),
                            module: None,
                        })),
                        Err(_) => {
                            audit.malformed_lines += 1;
                            audit.previous = None;
                        }
                    }
                } else {
                    incomplete_count += 1;
                    previous_connection = None;
                }
            }
            Receipt::End {
                status,
                elapsed_bridge_us,
                source_bytes,
                source_sha256,
                stream_reads,
                snapshot_reads,
                incomplete_reads,
            } => {
                let computed = format_hex_bytes(&digest.finalize());
                let duration_reached = elapsed_bridge_us >= stop_us - start_bridge_us;
                let valid_status = match status.as_str() {
                    "completed" => offset > 0 && duration_reached,
                    "unavailable" => offset == 0 && duration_reached,
                    "interrupted" => !duration_reached,
                    _ => false,
                };
                if receipts.next().transpose()?.is_some()
                    || source.read(&mut [0; 1])? != 0
                    || source_sha256 != computed
                    || source_bytes != offset
                    || elapsed_bridge_us < last_us - start_bridge_us
                    || !valid_status
                    || (stream_reads, snapshot_reads, incomplete_reads)
                        != (stream_count, snapshot_count, incomplete_count)
                {
                    return Err(invalid("aircraft receipt summary disagrees with the captured bytes or read records"));
                }
                let mut report = audit.report(computed, offset, true);
                report["byte_coverage_verified"] = json!(true);
                report["capture_status"] = json!(status);
                report["capture_reads"] = json!({"stream":stream_reads,"snapshots":snapshot_reads,"incomplete":incomplete_reads});
                report["stream_receipt_timing"] = stream_timing.report(start_bridge_us, stop_us);
                return Ok(report);
            }
            Receipt::Start { .. } => {
                return Err(invalid("unexpected second aircraft receipt header"))
            }
        }
    }
    Err(invalid(
        "aircraft receipt log ended before byte coverage could be verified",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_six_axes_without_promoting_duplicate_snapshots_or_a_same_row_gnss_date() {
        let details = |t, txf| {
            serde_json::from_value(json!({"aircraft":{
            "t":t,"txf":txf,"rax":0.0,"ray":0.0,"raz":9.8,"rgx":0.25,"rgy":0.0,"rgz":0.0,
            "gx":0.0,"gy":0.125,"gz":0.0,"gbx":0.125,"gby":0.0,"gbz":0.0,"landed":1,"armed":0,
        },"module":{"utc":"2026-12-10T03:22:49.200Z"}}))
            .unwrap()
        };
        let mut audit = Evidence::default();
        audit.inspect_epoch(Some(details(12.0, 100)));
        audit.inspect_epoch(Some(details(12.0, 100)));
        audit.inspect_epoch(Some(details(12.25, 116)));
        audit.inspect_epoch(Some(
            serde_json::from_value(json!({"aircraft":{"qx":0.0,"qw":1.0}})).unwrap(),
        ));
        let report = audit.report("unused".into(), 0, false);
        assert_eq!(report["six_axis_snapshot_rows"], 3);
        assert_eq!(report["repeated_snapshot_rows"], 1);
        assert_eq!(report["device_loop_tag_interval_p50_ms"], 250.0);
        assert_eq!(report["transmitted_frame_counter_step_p50"], 16.0);
        assert_eq!(
            report["raw_minus_firmware_bias_vs_body_gyro_norm_p95_rad_s"],
            0.0
        );
        assert!(report["gnss_imu_time_alignment"].is_null());
        assert!(report["imu_sample_acquisition_timestamps"].is_null());
    }

    #[test]
    fn native_capture_requires_matching_bytes_and_a_receipt_footer() {
        let body =
            b"{\"rax\":0.0,\"ray\":0.0,\"raz\":9.79,\"rgx\":0.002,\"rgy\":0.0,\"rgz\":0.0}\n";
        let header = json!({"event":"start","schema":"leopnt.aircraft-imu-receipts/v1","bridge_session":"12",
            "start_bridge_us":3,"requested_duration_s":5});
        let read = json!({"event":"read","byte_offset":0,"byte_count":body.len(),"body_read_finished_bridge_us":20,
            "transport":"firmware_http_stream","stream_connection":1,"complete_record":true});
        let end = json!({"event":"end","status":"completed","elapsed_bridge_us":5_100_000,"source_bytes":body.len(),
            "source_sha256":format_hex_bytes(&Sha256::digest(body)),"stream_reads":1,"snapshot_reads":0,"incomplete_reads":0});
        let index = format!("{header}\n{read}\n{end}\n");
        let report = audit_capture(body.as_slice(), index.as_bytes()).unwrap();
        assert_eq!(report["byte_coverage_verified"], true);
        assert_eq!(report["six_axis_snapshot_rows"], 1);
        assert!(report["imu_sample_acquisition_timestamps"].is_null());
        let mut damaged = *body;
        damaged[0] = b' ';
        assert!(audit_capture(damaged.as_slice(), index.as_bytes()).is_err());
        assert!(audit_capture(body.as_slice(), format!("{header}\n{read}\n").as_bytes()).is_err());
        let mut early_end = end;
        early_end["elapsed_bridge_us"] = json!(1_000);
        let early_index = format!("{header}\n{read}\n{early_end}\n");
        assert!(audit_capture(body.as_slice(), early_index.as_bytes()).is_err());
    }

    #[test]
    fn host_delivery_gaps_distinguish_reconnections_from_serialized_frames() {
        let mut timing = StreamTiming::default();
        let receipt = |connection, host_us, counter, device_loop_s| StreamReceipt {
            connection,
            host_us,
            source_byte_offset: host_us,
            counter,
            device_loop_s,
        };
        timing.record(receipt(1, 30_000, Some(9), Some(32.0)), false);
        timing.record(receipt(1, 42_000, Some(10), Some(32.125)), true);
        timing.record(receipt(1, 462_000, Some(11), Some(32.25)), true);
        timing.record(receipt(2, 1_462_000, Some(23), Some(33.25)), false);
        let report = timing.report(0, 1_500_000);
        assert_eq!(report["connections_with_complete_records"], 2);
        assert_eq!(report["within_connection_p95_ms"], 420.0);
        assert_eq!(report["across_connection_max_ms"], 1_000.0);
        assert_eq!(report["within_connection_send_counter_pairs"], 2);
        assert_eq!(
            report["within_connection_send_counter_pairs_with_step_other_than_one"],
            0
        );
        let gaps = &report["long_receipt_gaps"];
        assert_eq!(gaps["count"], 2);
        assert_eq!(gaps["count_with_comparable_loop_tags"], 1);
        assert_eq!(
            gaps["records"][0]["source_byte_offsets"],
            json!([42_000, 462_000])
        );
        assert_eq!(gaps["records"][0]["reported_loop_tag_gap_ms"], 125.0);
        assert_eq!(
            gaps["records"][0]["host_gap_minus_reported_loop_tag_gap_ms"],
            295.0
        );
        assert!(gaps["records"][1]["reported_loop_tag_gap_ms"].is_null());
        assert_eq!(
            gaps["records"][1]["unavailable_reason"],
            "different_stream_connection"
        );
        assert!(StreamTiming::default().report(0, 1_500_000)["within_connection_p95_ms"].is_null());
    }

    #[test]
    fn device_tag_comparison_requires_adjacent_reads_and_monotonic_firmware_labels() {
        let before = StreamReceipt {
            connection: 1,
            source_byte_offset: 100,
            host_us: 1,
            counter: Some(10),
            device_loop_s: Some(4.0),
        };
        let adjacent = StreamReceipt {
            source_byte_offset: 200,
            host_us: 300_001,
            counter: Some(11),
            device_loop_s: Some(4.25),
            ..before
        };
        assert_eq!(
            compare_loop_tags(before, adjacent, false),
            Err("intervening_capture_read")
        );
        let missing_tag = StreamReceipt {
            device_loop_s: None,
            ..adjacent
        };
        assert_eq!(
            compare_loop_tags(before, missing_tag, true),
            Err("missing_send_counter_or_device_loop_tag")
        );
        let counter_jump = StreamReceipt {
            counter: Some(13),
            ..adjacent
        };
        assert_eq!(
            compare_loop_tags(before, counter_jump, true),
            Err("nonconsecutive_send_counter")
        );
        let earlier_tag = StreamReceipt {
            device_loop_s: Some(3.0),
            ..adjacent
        };
        assert_eq!(
            compare_loop_tags(before, earlier_tag, true),
            Err("device_loop_tag_decreased")
        );
    }
}
