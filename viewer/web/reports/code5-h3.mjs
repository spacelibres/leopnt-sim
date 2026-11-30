// Inputs come from the receiver's CRC/FEC-checked packets and its native H3
// centre check. A packet may still supply a search reference without a range.
import { canonicalUtc } from "./ocm-clock.mjs";
export { canonicalUtc };

export function validH3Packet(p) {
  return (
    Number.isInteger(p?.fleet_number) &&
    p.fleet_number >= 0 &&
    p.fleet_number <= 32767 &&
    typeof p.allocation_sha256 === "string" &&
    /^[a-f0-9]{64}$/.test(p.allocation_sha256) &&
    typeof p.state_gps_ns === "string" &&
    /^(0|[1-9]\d*)$/.test(p.state_gps_ns) &&
    Array.isArray(p.center_ecef_m) &&
    p.center_ecef_m.length === 3 &&
    p.center_ecef_m.every(Number.isFinite)
  );
}

function packet(fleet, digest, gps, center, h3, scope) {
  if (
    h3?.status !== "available" ||
    !Array.isArray(h3.matching_cells) ||
    !h3.matching_cells.length ||
    !(Number.isSafeInteger(gps) || typeof gps === "string")
  )
    return null;
  const p = {
    fleet_number: fleet,
    allocation_sha256: digest,
    state_gps_ns: String(gps),
    center_ecef_m: center,
    ...scope,
  };
  return validH3Packet(p) ? p : null;
}

export function iqH3Packets(records, burst) {
  const epochKey = canonicalUtc(burst?.utc);
  if (
    !epochKey ||
    !burst.clock_id ||
    !Number.isSafeInteger(burst.end_tick_exclusive) ||
    burst.end_tick_exclusive < 1
  )
    return [];
  const scope = {
    epoch_utc: burst.utc,
    clock_id: burst.clock_id,
    latch_tick: burst.end_tick_exclusive - 1,
  };
  return records
    .filter(
      (r) =>
        r.channel_index === 0 &&
        canonicalUtc(r.message_utc) === epochKey,
    )
    .map((r) =>
      packet(
        r.fleet_number,
        r.allocation_sha256,
        r.decoded_gps_ns,
        r.ground_vector_ecef_m,
        r.h3_reference,
        scope,
      ),
    )
    .filter(Boolean);
}

export function latchH3Packets(log, snapshot) {
  if (
    !canonicalUtc(snapshot.utc) ||
    snapshot.tick == null ||
    !log.source?.trim() ||
    !log.receiver_id?.trim() ||
    !log.clock_id?.trim() ||
    log.snapshot_mode !== "single_hardware_latch"
  )
    return [];
  return snapshot.channels
    .filter(
      (c) =>
        c.tracking === true &&
        c.in_configured_band === true &&
        (log.channel_inventory_complete !== true ||
          log.channel_ids?.includes(c.channel_id)) &&
        c.code5_state,
    )
    .map((c) => {
      const s = c.code5_state;
      return packet(
        c.fleet_number,
        s.allocation_sha256,
        s.gps_ns,
        s.ground_vector_ecef_m,
        s.h3_reference,
        {
          epoch_utc: snapshot.utc,
          clock_id: log.clock_id,
          latch_tick: snapshot.tick,
        },
      );
    })
    .filter(Boolean);
}

export function h3SeedSource(seed) {
  return (
    "fleet " +
    seed.fleet_number +
    (seed.supplied_pseudorange ? " · 同包参与测距" : " · 本包仅提供搜索起点")
  );
}

// One marker per distinct physical ground vector. Distinct beams can share
// an H3 centre across resolutions. No cell size or receiver footprint follows.
export function h3GroundMarkers(packets, seed, distanceM) {
  const centers = new Map(
    packets.map((p) => [p.center_ecef_m.join(","), p.center_ecef_m]),
  );
  const selected = seed?.center_ecef_m.join(",");
  if (selected) centers.set(selected, seed.center_ecef_m);
  return [...centers].map(([key, ecef]) => ({
    ecef,
    role:
      key === selected
        ? "numerical_initialization_only"
        : "broadcast_beam_center",
    label:
      key === selected
        ? "H3 波束中心 · 搜索起点" +
          (distanceM != null
            ? " · 距模拟天线 " + distanceM.toFixed(2) + " m"
            : "")
        : "H3 波束中心 · 已解码",
  }));
}
