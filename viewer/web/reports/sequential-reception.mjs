// Replay disjoint dwells on one stored ADC lane. The full-file peaks select
// dwells retrospectively. A fresh receiver must verify each target again.
import { solveEarthEpoch } from "./navigation.mjs";
import { iqH3Packets } from "./code5-h3.mjs";

const slotSamples = 1100; // 4.4 us at 250 MS/s
export const fixedDwellSamples = (1 + 302 + 1) * slotSamples; // pre-roll, slots 0..301, tail
const sourcePhasePeriod = 25; // 48/25 polyphase resampling
// Match the rounded peak, identity and contents within one verified dataset.
export function firstFourOrder(scan, fleet, digest, tick) {
  if (scan?.status !== "available" || tick == null) return null;
  const i = scan.arrivals.findIndex(
    (a) =>
      a.fleet_number === fleet &&
      a.allocation_sha256 === digest &&
      String(a.pss_nearest_sample.storage_index) === String(tick),
  );
  return i >= 0 ? i + 1 : null;
}
const hex = (b) =>
  Array.from(new Uint8Array(b), (x) => x.toString(16).padStart(2, "0")).join(
    "",
  );

export async function replaySequentialDwells(windows, end, read, blindDecode) {
  const report = {
    status: "unavailable",
    diagnostic: true,
    provenance: "unavailable",
    model: "retrospective_single_adc_disjoint_dwells",
    dataset_sha512: end.dataset_sha512,
    dwells: [],
    distinct_decoded_fleets: null,
    verified_arrival_span_samples: null,
    span_unavailable_reason: null,
    localization_unavailable_reason: null,
    localization: null,
    fixed_schedule: null,
    reason: null,
  };
  if (
    end.channel_count !== 1 ||
    end.sample_rate_hz !== 250000000 ||
    !windows.length
  ) {
    report.reason = "需要单路 250 MS/s 录波及已校验的采样窗";
    return report;
  }
  const origin = BigInt(windows[0].sample_start);
  const relative = (tick) => Number(BigInt(tick) - origin);
  const segments = new Map();
  for (const w of windows) {
    const segmentStart = w.capture_segment_sample_start;
    // Absence of a captures entry before a segment is distinct from that segment.
    const key = segmentStart == null ? null : String(segmentStart);
    let group = segments.get(key);
    const start = relative(w.sample_start);
    if (!group) {
      group = {
        start,
        end: start,
        packets: [],
        originalStart:
          w.metadata_at_segment_start_global_index == null
            ? null
            : BigInt(w.metadata_at_segment_start_global_index),
      };
      segments.set(key, group);
    }
    group.end = start + w.sample_count;
    for (const packet of w.verified_code5_records) {
      group.packets.push({
        tick: start + Math.round(packet.pss_sample_offset),
        packet,
      });
    }
  }
  let windowIndex = 0,
    verified = null;
  async function readGate(start, stop) {
    const gate = new Uint8Array((stop - start) * 4);
    for (let sample = start; sample < stop; ) {
      let w = windows[windowIndex];
      while (w && relative(w.sample_start) + w.sample_count <= sample) {
        w = windows[++windowIndex];
        verified = null;
      }
      if (!w || relative(w.sample_start) > sample)
        throw Error("录波区间缺少采样窗");
      if (!verified) {
        const bytes = read(relative(w.sample_start) * 4, w.sample_count * 4);
        if (
          !(bytes instanceof Uint8Array) ||
          bytes.length !== w.sample_count * 4 ||
          hex(await crypto.subtle.digest("SHA-256", bytes)) !== w.window_sha256
        )
          throw Error("重读采样窗的字节与首次解码摘要不符");
        verified = bytes;
      }
      const offset = sample - relative(w.sample_start);
      const count = Math.min(stop - sample, w.sample_count - offset);
      gate.set(
        verified.subarray(offset * 4, (offset + count) * 4),
        (sample - start) * 4,
      );
      sample += count;
    }
    return gate;
  }
  const rangeAt = (tick, packet) =>
    end.code5_bursts &&
    end.ranging?.observations?.find(
      (o) =>
        o.fleet_number === packet.fleet_number &&
        o.code5_allocation_sha256 === packet.allocation_sha256 &&
        BigInt(o.pss_receive_tick) === origin + BigInt(tick),
    );
  const reverifiedPackets = [];
  const locate = (observations) =>
    end.code5_bursts
      ? solveEarthEpoch(
          end.ranging.epoch_utc,
          observations,
          null,
          true,
          null,
          iqH3Packets(reverifiedPackets, end.code5_bursts),
        )
      : null;

  const rows = [],
    matchedObservations = [],
    fleets = new Set(),
    verifiedTicks = [];
  for (const group of segments.values()) {
    const ordered = group.packets.sort((a, b) => a.tick - b.tick);
    const startOf = (tick) =>
      group.start +
      sourcePhasePeriod *
        Math.max(
          0,
          Math.floor((tick - group.start - slotSamples) / sourcePhasePeriod),
        );
    for (const [i, { tick, packet }] of ordered.entries()) {
      const start = startOf(tick);
      const next = ordered[i + 1];
      const stop = Math.min(
        start + fixedDwellSamples,
        next ? startOf(next.tick) : group.end,
      );
      let decoded = [];
      if (stop > start) {
        try {
          decoded = blindDecode(await readGate(start, stop));
        } catch (error) {
          report.reason = error.message;
          return report;
        }
      }
      const match = decoded.filter(
        (p) =>
          p.fleet_number === packet.fleet_number &&
          p.allocation_sha256 != null &&
          p.allocation_sha256 === packet.allocation_sha256 &&
          start + p.pss_tick_in_gate === tick,
      );
      const ok = match.length === 1;
      rows.push({
        file_start_sample: start,
        file_stop_sample_exclusive: stop,
        file_pss_sample: tick,
        fleet_number: packet.fleet_number,
        allocation_sha256: packet.allocation_sha256,
        verified: ok,
      });
      if (!ok) continue;
      reverifiedPackets.push(packet);
      fleets.add(packet.fleet_number);
      verifiedTicks.push({ tick, group });
      const observation = rangeAt(tick, packet);
      if (observation) matchedObservations.push(observation);
    }
  }
  // File indices across a receiver drop do not determine elapsed hardware time.
  const first = verifiedTicks[0],
    last = verifiedTicks.at(-1);
  let span = null;
  if (first && first.group === last.group) span = last.tick - first.tick;
  else if (
    first?.group.originalStart != null &&
    last?.group.originalStart != null
  ) {
    const original = ({ group, tick }) =>
      group.originalStart + BigInt(tick - group.start);
    const a = original(first),
      b = original(last);
    if (b >= a && b <= 0xffffffffffffffffn) {
      const delta = b - a;
      span =
        delta <= BigInt(Number.MAX_SAFE_INTEGER)
          ? Number(delta)
          : String(delta);
    }
  }
  return {
    ...report,
    status: "available",
    provenance: "derived",
    dwells: rows,
    distinct_decoded_fleets: [...fleets].sort((a, b) => a - b),
    verified_arrival_span_samples: span,
    span_unavailable_reason:
      span !== null
        ? null
        : verifiedTicks.length
          ? "multiple_capture_segments"
          : "no_reverified_arrival",
    localization_unavailable_reason: end.code5_bursts
      ? null
      : "no_bound_emission_and_receiver_clock_model",
    localization: locate(matchedObservations),
    reason:
      "按整窗同步峰事后划分驻留区间，逐段重新盲解。每个样点最多使用一次。硬件换频、锁定用时与跨历元运动未测量。",
  };
}

// Fixed acquisition is independently decoded by the streaming receiver. The
// optional comparison annotates the display; it never supplies a range.
export function fixedScheduleSummary(fixed, comparisonWindows) {
  const origin = BigInt(fixed.windows[0].sample_start);
  const markers =
    comparisonWindows &&
    new Set(
      comparisonWindows.flatMap((w) =>
        w.verified_code5_records.map((r) =>
          [
            BigInt(w.sample_start) + BigInt(Math.round(r.pss_sample_offset)),
            r.fleet_number,
            r.allocation_sha256,
          ].join("|"),
        ),
      ),
    );
  return {
    diagnostic: true,
    provenance: "derived",
    dwell_samples: fixed.end.dwell_samples,
    first_four_fleet_scan: fixed.end.first_four_fleet_scan ?? null,
    distinct_decoded_fleets: fixed.end.decoded_fleet_numbers,
    localization: fixed.end.code5_bursts ? fixed.navigation : null,
    dwells: fixed.windows.map((w) => {
      const p = w.verified_code5_records[0];
      const start = Number(BigInt(w.sample_start) - origin);
      const tick = p
        ? BigInt(w.sample_start) + BigInt(Math.round(p.pss_sample_offset))
        : null;
      return {
        file_start_sample: start,
        file_stop_sample_exclusive: start + w.sample_count,
        file_pss_sample: p ? Number(tick - origin) : null,
        fleet_number: p?.fleet_number ?? null,
        allocation_sha256: p?.allocation_sha256 ?? null,
        crosschecked: markers
          ? !!p &&
            markers.has([tick, p.fleet_number, p.allocation_sha256].join("|"))
          : null,
        reason: w.dwell_status === "verified" ? null : w.dwell_status,
      };
    }),
  };
}
