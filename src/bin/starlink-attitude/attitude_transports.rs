//! Compare how a recorded attitude sequence reached UART and HTTP readers.
use super::codec::Decoder;
use serde_json::{json, Value};
use starlink_downlink::host_receipts::Capture;
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::Path,
};

const LONG_GAP_MS: f64 = 200.0;
type QuaternionFields = [String; 4];
type CandidatePair = (usize, usize);

struct SerialFrame {
    end_byte: u64,
    tick: u64,
    fields: QuaternionFields,
}

struct StreamFrame {
    start_byte: u64,
    tick: u64,
    connection: u64,
    read_index: usize,
    send_counter: Option<u64>,
    fields: Option<QuaternionFields>,
}

fn serial_frames(capture: &Capture) -> Vec<SerialFrame> {
    let mut frames = Vec::new();
    let mut decoder = Decoder::default();
    for read in capture.reads() {
        let bytes = &capture.bytes()[read.start_byte as usize..read.end_byte as usize];
        decoder.feed(bytes, |end_byte, quaternion| {
            frames.push(SerialFrame {
                end_byte,
                tick: read.tick,
                fields: quaternion.map(|value| format!("{value:.6}")),
            })
        });
    }
    frames
}

fn stream_fields(body: &Value) -> Option<QuaternionFields> {
    let quaternion = [
        body["qw"].as_f64()?,
        body["qx"].as_f64()?,
        body["qy"].as_f64()?,
        body["qz"].as_f64()?,
    ];
    let norm_squared = quaternion.iter().map(|value| value * value).sum::<f64>();
    if !(0.98..=1.02).contains(&norm_squared) {
        return None;
    }
    let fields = quaternion.map(|value| format!("{value:.6}"));
    // A stream carrying extra precision follows a different representation.
    fields
        .iter()
        .zip(quaternion)
        .all(|(field, value)| field.parse::<f64>() == Ok(value))
        .then_some(fields)
}

fn stream_frames(capture: &Capture) -> Vec<StreamFrame> {
    capture
        .reads()
        .iter()
        .enumerate()
        .filter_map(|(read_index, read)| {
            if !read.complete_http_stream_record {
                return None;
            }
            let connection = read.stream_connection.filter(|&id| id > 0)?;
            let bytes = &capture.bytes()[read.start_byte as usize..read.end_byte as usize];
            if !bytes.ends_with(b"\n") {
                return None;
            }
            let body = serde_json::from_slice::<Value>(bytes).ok()?;
            Some(StreamFrame {
                start_byte: read.start_byte,
                tick: read.tick,
                connection,
                read_index,
                send_counter: body["txf"].as_u64(),
                fields: stream_fields(&body),
            })
        })
        .collect()
}

fn unique_fields<'a>(
    frames: impl Iterator<Item = (usize, &'a QuaternionFields)>,
) -> BTreeMap<&'a QuaternionFields, Option<usize>> {
    let mut lookup = BTreeMap::new();
    for (index, fields) in frames {
        lookup
            .entry(fields)
            .and_modify(|prior| *prior = None)
            .or_insert(Some(index));
    }
    lookup
}

fn candidates_in_stream_order(
    serial: &[SerialFrame],
    stream: &[StreamFrame],
) -> Vec<CandidatePair> {
    let uart = unique_fields(
        serial
            .iter()
            .enumerate()
            .map(|(index, row)| (index, &row.fields)),
    );
    let http = unique_fields(
        stream
            .iter()
            .enumerate()
            .filter_map(|(index, row)| Some((index, row.fields.as_ref()?))),
    );
    let mut matches: Vec<_> = http
        .into_iter()
        .filter_map(|(fields, stream_index)| {
            Some((stream_index?, uart.get(fields).copied().flatten()?))
        })
        .collect();
    matches.sort_unstable();
    matches
}

fn gap_bracket(
    pairs: &[CandidatePair],
    stream: &[StreamFrame],
    before: usize,
) -> Result<(CandidatePair, CandidatePair), &'static str> {
    let cut = pairs.partition_point(|(index, _)| *index <= before);
    let left = *pairs
        .get(cut.checked_sub(1).ok_or("missing_candidate_before_gap")?)
        .ok_or("missing_candidate_before_gap")?;
    let right = *pairs.get(cut).ok_or("missing_candidate_after_gap")?;
    let records = &stream[left.0..=right.0];
    if records
        .iter()
        .any(|row| row.connection != stream[before].connection)
    {
        return Err("candidate_bracket_crosses_stream_connection");
    }
    if stream[right.0].read_index - stream[left.0].read_index != records.len() - 1 {
        return Err("candidate_bracket_contains_unverified_stream_reads");
    }
    Ok((left, right))
}

pub(super) fn audit(serial_path: &Path, stream_path: &Path) -> io::Result<Value> {
    let serial = Capture::open_local_elapsed(serial_path)?;
    let http = Capture::open_local_elapsed(stream_path)?;
    if !serial.is_serial() || http.is_serial() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected UART then firmware HTTP capture",
        ));
    }
    let uart_rows = serial_frames(&serial);
    let http_rows = stream_frames(&http);
    let pairs = candidates_in_stream_order(&uart_rows, &http_rows);
    let order_conflicts = pairs
        .windows(2)
        .filter(|pair| pair[0].1 >= pair[1].1)
        .count();
    let evidence = |(wifi_index, uart_index): (usize, usize)| {
        let wifi = &http_rows[wifi_index];
        let uart = &uart_rows[uart_index];
        json!({"http_source_byte_start":wifi.start_byte,"uart_source_byte_end":uart.end_byte,
            "http_read_bridge_elapsed_us":wifi.tick.to_string(),"uart_read_elapsed_ns":uart.tick.to_string(),
            "http_reported_send_counter":wifi.send_counter,"quaternion_fields_wxyz":uart.fields})
    };
    let mut gaps = Vec::new();
    let mut bracket_indices = BTreeSet::new();
    let mut bracketed = 0;
    for (index, window) in http_rows.windows(2).enumerate() {
        let [before, after] = [&window[0], &window[1]];
        let http_gap_ms = http.ticks_to_ms(after.tick - before.tick);
        if http_gap_ms <= LONG_GAP_MS {
            continue;
        }
        let bracket = if order_conflicts == 0 {
            gap_bracket(&pairs, &http_rows, index)
        } else {
            Err("attitude_candidate_order_conflict")
        };
        let durations = bracket.ok().map(|(left, right)| {
            bracketed += 1;
            bracket_indices.insert((left.0, right.0));
            let uart = &uart_rows[left.1..=right.1];
            let uart_span_ms = serial.ticks_to_ms(uart[uart.len() - 1].tick - uart[0].tick);
            let http_span_ms = http.ticks_to_ms(http_rows[right.0].tick - http_rows[left.0].tick);
            let max_uart_gap = uart.windows(2).map(|pair| pair[1].tick - pair[0].tick).max();
            json!({"first_candidate":evidence(left),"last_candidate":evidence(right),
                "http_receipt_span_ms":http_span_ms,"uart_receipt_span_ms":uart_span_ms,
                "http_minus_uart_receipt_span_ms":http_span_ms-uart_span_ms,"uart_frames_inclusive":uart.len(),
                "max_uart_receipt_gap_ms":max_uart_gap.map(|ticks| serial.ticks_to_ms(ticks))})
        });
        gaps.push(json!({"http_source_byte_starts":[before.start_byte,after.start_byte],
            "http_connections":[before.connection,after.connection],"http_reported_send_counters":[before.send_counter,after.send_counter],
            "http_receipt_gap_ms":http_gap_ms,"candidate_bracket":durations,"unavailable_reason":bracket.err()}));
    }
    Ok(
        json!({"schema":"leopnt.attitude_transport_audit/v1","provenance":"decoded_and_derived",
        "diagnostic":true,"timing_scope":"durations_from_each_recorders_monotonic_clock",
        "status":if bracketed > 0 {"available"} else {"unavailable"},
        "unavailable_reason":(bracketed == 0).then_some("no_long_http_gap_with_an_ordered_same_connection_candidate_bracket"),
        "matching_scope":"unique_six_decimal_quaternion_payloads_in_both_captures",
        "uart":serial.evidence(),"http":http.evidence(),"uart_attitude_frames":uart_rows.len(),
        "complete_http_records":http_rows.len(),"http_records_with_quaternion_fields":http_rows.iter().filter(|row| row.fields.is_some()).count(),
        "candidate_pairs":pairs.len(),"candidate_order_conflicts":order_conflicts,
        "matches":pairs.into_iter().map(evidence).collect::<Vec<_>>(),
        "strict_gap_threshold_ms":LONG_GAP_MS,"long_http_receipt_gaps":gaps,"bracketed_long_gap_count":bracketed,
        "distinct_brackets":bracket_indices.len(),"sensor_clock_alignment":null,"absolute_one_way_latency_ms":null,
        "absolute_timing_unavailable_reason":"The two transports do not carry a shared sample ID and acquisition clock."}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn excludes_duplicate_attitudes_and_gaps_without_continuous_same_connection_brackets() {
        let serial = |label: &str| SerialFrame {
            end_byte: 0,
            tick: 0,
            fields: [
                label.to_owned(),
                String::new(),
                String::new(),
                String::new(),
            ],
        };
        let mut stream: Vec<_> = ["first", "repeat", "repeat", "last"]
            .into_iter()
            .enumerate()
            .map(|(index, label)| StreamFrame {
                start_byte: 0,
                tick: 0,
                connection: 1,
                read_index: index,
                send_counter: None,
                fields: Some(serial(label).fields),
            })
            .collect();
        let uart = [serial("first"), serial("repeat"), serial("last")];
        let pairs = candidates_in_stream_order(&uart, &stream);
        assert_eq!(pairs, [(0, 0), (3, 2)]);
        assert_eq!(gap_bracket(&pairs, &stream, 1), Ok(((0, 0), (3, 2))));
        assert_eq!(
            gap_bracket(&pairs[..1], &stream, 1),
            Err("missing_candidate_after_gap")
        );
        stream[3].connection = 2;
        assert_eq!(
            gap_bracket(&pairs, &stream, 1),
            Err("candidate_bracket_crosses_stream_connection")
        );
        stream[3].connection = 1;
        stream[3].read_index = 4;
        assert_eq!(
            gap_bracket(&pairs, &stream, 1),
            Err("candidate_bracket_contains_unverified_stream_reads")
        );
    }
}
