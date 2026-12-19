//! Attach separately measured replay delivery times to calibrated range pairs.

use super::{counter, hex, pss_observation_id, Broadcast};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

const PERIOD_NS: u64 = 200_000_000;
const SAMPLE_NS: u64 = 4;

#[derive(Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
struct Identity {
    allocation_sha256: String,
    fleet: u64,
    frame_counter: u64,
    broadcast_gps_ns: String,
}

#[derive(Deserialize, Eq, PartialEq, Serialize)]
struct Address {
    segment_start: String,
    storage_sample: String,
}

#[derive(Deserialize, Serialize)]
pub(super) struct Binding {
    identity: Identity,
    reference: Address,
    rover: Address,
}

impl Binding {
    pub(super) fn from_pair(
        broadcast: Broadcast<'_>,
        reference: &Value,
        rover: (u64, u64, u64, &str),
    ) -> Option<Self> {
        if counter(&reference["channel_index"]) != Some(0) || rover.1 != 0 {
            return None;
        }
        Some(Self {
            identity: Identity {
                allocation_sha256: broadcast.allocation.to_ascii_lowercase(),
                fleet: broadcast.fleet,
                frame_counter: broadcast.counter,
                broadcast_gps_ns: broadcast.message_gps_ns.to_string(),
            },
            reference: Address {
                segment_start: counter(&reference["capture_segment_start"])?.to_string(),
                storage_sample: counter(&reference["storage_index"])?.to_string(),
            },
            rover: Address {
                segment_start: rover.0.to_string(),
                storage_sample: rover.2.to_string(),
            },
        })
    }
}

#[derive(Deserialize)]
struct Span {
    storage_start: u64,
    sample_count: u64,
    clock_start: u64,
}

struct Record {
    address: Address,
    delay_ms: f64,
}

type Records = BTreeMap<Identity, Option<Record>>;
type Error = &'static str;

fn packet(
    row: &Value,
    spans: &BTreeMap<u64, Span>,
    origin: u64,
    period: u64,
) -> Option<(Identity, Record)> {
    let decoded = &row["packet"];
    let stamp = counter(&decoded["gps_ns"])?;
    if row["broadcast_gps_ns"].as_str()?.parse::<u64>().ok() != Some(stamp) {
        return None;
    }
    let span = spans.get(&counter(&row["segment_storage_offset"])?)?;
    let local_sample = decoded["pss_sample_offset"].as_f64()?;
    if !(0.0..span.sample_count as f64).contains(&local_sample) {
        return None;
    }
    let received_ns = (span.clock_start as f64 + local_sample) * SAMPLE_NS as f64;
    let logged_rx = row["receive_offset_ns"].as_f64()?;
    let scheduled = counter(&row["input_scheduled_available_ns"])?;
    let ready = counter(&row["decode_ready_ns"])?;
    let observed = counter(&row["publisher_observed_ns"])?;
    if (received_ns - logged_rx).abs() > received_ns.max(1.0) * (4.0 * f64::EPSILON)
        || logged_rx.floor() as u64 / PERIOD_NS != period
        || scheduled < logged_rx.ceil() as u64
        || !(scheduled..=observed).contains(&ready)
    {
        return None;
    }
    let segment = origin.checked_add(span.storage_start)?;
    Some((
        Identity {
            allocation_sha256: hex(&decoded["allocation_sha256"], 64)?.to_ascii_lowercase(),
            fleet: counter(&decoded["fleet_number"])?,
            frame_counter: counter(&decoded["counter"])?,
            broadcast_gps_ns: stamp.to_string(),
        },
        Record {
            address: Address {
                segment_start: segment.to_string(),
                storage_sample: segment
                    .checked_add(local_sample.floor() as u64)?
                    .to_string(),
            },
            delay_ms: (observed as f64 - logged_rx) * 1e-6,
        },
    ))
}

fn log(text: &str, source: &Value) -> Result<Records, Error> {
    let mut rows = text.lines().map(serde_json::from_str::<Value>);
    let start = rows
        .next()
        .and_then(Result::ok)
        .ok_or("定速日志缺少起始记录")?;
    if start["event"] != "ku_observation_replay_start"
        || start["schema"] != "leopnt-ku-paced-iq/v1"
        || start["source"] != "recorded_ci16_paced_from_storage_clock"
        || start["audit_packets"] != true
        || counter(&start["period_ns"]) != Some(PERIOD_NS)
    {
        return Err("需要带逐帧审计的原生 250 MS/s 定速日志");
    }
    let duration = counter(&start["nominal_duration_ns"]).ok_or("定速日志缺少采样时长")?;
    let total = duration.div_ceil(PERIOD_NS);
    let wait = counter(&start["wait_ns"]).ok_or("定速日志缺少关窗等待")?;
    let origin = counter(&start["sample_index_origin"]).ok_or("定速日志缺少 SigMF 样点起始编号")?;
    let same = |actual: &Value, expected: &Value, size| {
        hex(actual, size)
            .zip(hex(expected, size))
            .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
    };
    if !same(&start["metadata_sha256"], &source["metadata_sha256"], 64) {
        return Err("定速日志的元数据摘要与已校准录波不一致");
    }
    let spans: Vec<Span> =
        serde_json::from_value(start["spans"].clone()).map_err(|_| "定速日志采样段无效")?;
    let mut by_span = BTreeMap::new();
    for s in spans {
        if s.sample_count == 0
            || s.clock_start
                .checked_add(s.sample_count)
                .and_then(|n| n.checked_mul(SAMPLE_NS))
                .is_none_or(|end| end > duration)
            || by_span.insert(s.storage_start, s).is_some()
        {
            return Err("定速日志采样段无效");
        }
    }
    let mut records = Records::new();
    let (mut periods, mut on_time, mut late) = (0, 0, 0);
    let mut add_packet = |value: &Value, period, deadline, timely| {
        let (identity, record) =
            packet(value, &by_span, origin, period).ok_or("定速报文样点或时间顺序无效")?;
        if timely && counter(&value["decode_ready_ns"]).is_none_or(|n| n > deadline) {
            return Err("按时报文的解码时间晚于该窗关窗");
        }
        records
            .entry(identity)
            .and_modify(|record| *record = None)
            .or_insert(Some(record));
        Ok(())
    };
    while let Some(row) = rows.next() {
        let row = row.map_err(|_| "无法解析逐帧定速日志")?;
        let period = counter(&row["period"]);
        let deadline = |index: u64| {
            index
                .checked_add(1)
                .and_then(|index| index.checked_mul(PERIOD_NS))
                .and_then(|n| n.checked_add(wait))
        };
        match row["event"].as_str() {
            Some("ku_observation_period") if period == Some(periods) && periods < total => {
                let chosen = row["selected"].as_array().ok_or("定速日志缺少入选报文")?;
                let others = row["other_on_time"]
                    .as_array()
                    .ok_or("定速日志缺少其余按时报文")?;
                let count = (chosen.len() + others.len()) as u64;
                let limit = deadline(periods).ok_or("定速日志关窗溢出")?;
                if counter(&row["verified_on_time_count"]) != Some(count)
                    || counter(&row["deadline_ns"]) != Some(limit)
                {
                    return Err("逐帧日志与按时报文计数或关窗时刻不一致");
                }
                for p in chosen.iter().chain(others) {
                    add_packet(p, periods, limit, true)?;
                }
                periods += 1;
                on_time += count;
            }
            Some("late_ku_observation") => {
                let index = period.filter(|&i| i < total).ok_or("迟到报文的周期无效")?;
                let limit = deadline(index).ok_or("定速日志关窗溢出")?;
                if counter(&row["deadline_ns"]) != Some(limit) {
                    return Err("迟到报文的关窗时刻不一致");
                }
                add_packet(&row["observation"], index, limit, false)?;
                late += 1;
            }
            Some("expired_ku_samples") => (),
            Some("ku_observation_replay_end") => {
                if periods != total
                    || counter(&row["period_count"]) != Some(periods)
                    || counter(&row["on_time_packet_count"]) != Some(on_time)
                    || counter(&row["late_packet_count"]) != Some(late)
                    || rows.next().is_some()
                {
                    return Err("定速日志结束计数不完整或不一致");
                }
                if !same(&row["dataset_sha512"], &source["dataset_sha512"], 128) {
                    return Err("定速日志的 IQ 摘要与已校准录波不一致");
                }
                return Ok(records);
            }
            _ => return Err("定速日志事件或关窗顺序无效"),
        }
    }
    Err("定速日志缺少 IQ 验证结束记录")
}

fn attached_delay(rows: &Records, key: &Identity, address: &Address) -> Result<f64, Error> {
    match rows.get(key) {
        Some(Some(record)) if &record.address == address => Ok(record.delay_ms),
        Some(Some(_)) => Err("sample_address_mismatch"),
        Some(None) => Err("ambiguous_broadcast"),
        None => Err("packet_absent"),
    }
}

pub(crate) fn prepare(mut plan: Value, reference: &str, rover: &str) -> Result<Value, Error> {
    if plan["source"] != "qualified_recording_pairs" {
        return Err("需要已通过到达时间和几何核验的双站差分录波");
    }
    let bindings = plan["native_bindings"].take();
    let a = log(reference, &bindings["reference"])?;
    let b = log(rover, &bindings["rover"])?;
    let digest = |station: &str| {
        hex(&bindings[station]["dataset_sha512"], 128).ok_or("缺少已校准的 IQ 摘要")
    };
    let reference_digest = digest("reference")?;
    let rover_digest = digest("rover")?;
    if reference_digest.eq_ignore_ascii_case(rover_digest) {
        return Err("需要两份不同来源的独立 IQ");
    }
    let keys = bindings["tracks"]
        .as_array()
        .ok_or("缺少已校准的逐帧地址")?;
    let tracks = plan["tracks"]
        .as_array_mut()
        .ok_or("缺少已校准的差分采集段")?;
    if tracks.len() != keys.len() {
        return Err("采集段数量与绑定表不一致");
    }
    let mut counts = BTreeMap::new();
    let mut bound = 0usize;
    for (track, keys) in tracks.iter_mut().zip(keys) {
        let keys = keys.as_array().ok_or("采集段缺少逐帧地址")?;
        let samples = track["samples"]
            .as_array_mut()
            .ok_or("采集段缺少差分观测")?;
        if keys.len() != samples.len() {
            return Err("差分观测数量与逐帧地址不一致");
        }
        let last = samples
            .iter()
            .filter_map(|p| p["rover_ms"].as_f64())
            .reduce(f64::max)
            .filter(|x| (0.0..f64::from(u32::MAX) * 200.0).contains(x))
            .ok_or("采集段缺少可用的接收历元")?;
        let periods = (last / 200.0).floor() as u32 + 1;
        let mut kept = Vec::new();
        for (mut sample, key) in std::mem::take(samples).into_iter().zip(keys) {
            let result = (|| {
                let key: Binding = serde_json::from_value(key.clone())
                    .map_err(|_| "missing_single_lane_address")?;
                if counter(&sample["fleet"]) != Some(key.identity.fleet) {
                    return Err("fleet_mismatch");
                }
                let delays = [
                    attached_delay(&a, &key.identity, &key.reference)?,
                    attached_delay(&b, &key.identity, &key.rover)?,
                ];
                let identity = |digest, address: &Address| -> Result<String, Error> {
                    let sample = address
                        .storage_sample
                        .parse()
                        .map_err(|_| "sample_address_mismatch")?;
                    Ok(pss_observation_id(digest, 0, sample))
                };
                let ids = [
                    identity(reference_digest, &key.reference)?,
                    identity(rover_digest, &key.rover)?,
                ];
                Ok((delays, ids))
            })();
            match result {
                Ok((delays, ids)) => {
                    if let Some(fields) = sample.as_object_mut() {
                        fields.remove("rate");
                        fields.remove("rate_acquisition_ms");
                        fields.remove("rate_auxiliary_ready_after_rover_ms");
                    }
                    sample["replay_delay_ms"] = json!(delays);
                    sample["observation_ids"] = json!(ids);
                    kept.push(sample);
                    bound += 1;
                }
                Err(reason) => *counts.entry(reason).or_insert(0) += 1,
            }
        }
        *samples = kept;
        track["period_count"] = json!(periods);
    }
    plan.as_object_mut().unwrap().remove("native_bindings");
    plan.as_object_mut().unwrap().remove("recorded_rate_source");
    plan["model"]["use_range_rate"] = json!(false);
    plan["source"] = json!("qualified_recording_pairs_with_measured_replay_delays");
    plan["delivery_audit"] = json!({
        "method":"independent_wall_replays_aligned_at_calibrated_packet_epochs",
        "confirmed_pair_count":bound,"rejection_counts":counts,
        "reference_log_sha256":crate::bits::sha256_hex(reference.as_bytes()),
        "rover_log_sha256":crate::bits::sha256_hex(rover.as_bytes()),
        "sources":{"reference":bindings["reference"], "rover":bindings["rover"]},
        "actual_live_delivery":null,
        "unavailable_reason":"the two software replay clocks are independent and reference transport was not observed"
    });
    Ok(plan)
}
