// A diagnostic frame from the parallel outputs of one virtual channelizer.
// At each ADC tick, one ci16_le pair per lane is stored in channel order.
// Orbit coordinates are looked up by the receiver at the declared OCM epoch.
import { receiveEpoch } from "./navigation.mjs";

export function multiplexFrame(packet) {
  const { channels, ...header } = packet;
  const stride = 4 * channels.length;
  const bytes = new Uint8Array(packet.samples * stride);
  const lanes = channels.map(({ name, gate }, lane) => {
    if (
      gate.start_tick !== header.start_tick ||
      gate.bytes.byteLength !== packet.samples * 4
    )
      throw Error("接收通道采样窗口不一致");
    for (let tick = 0; tick < packet.samples; tick++) {
      bytes.set(
        gate.bytes.subarray(4 * tick, 4 * tick + 4),
        tick * stride + 4 * lane,
      );
    }
    return { name, tx_tick: gate.tx_tick };
  });
  return { ...header, lanes, bytes };
}

export function receiveFrame(frame, reference, epoch, toENU) {
  if (
    !frame ||
    !epoch?.utc ||
    !epoch.positions_ecef_m ||
    frame.utc !== epoch.utc ||
    frame.sample_rate_hz !== 250000000 ||
    !Array.isArray(frame.lanes) ||
    frame.lanes.some((lane) => !lane?.name) ||
    !Number.isSafeInteger(frame.samples) ||
    frame.samples < 1 ||
    !(frame.bytes instanceof Uint8Array) ||
    frame.bytes.length !== 4 * frame.samples * frame.lanes.length ||
    new Set(frame.lanes.map((l) => l.name)).size !== frame.lanes.length
  )
    return [];
  const stride = frame.lanes.length * 4;
  const channels = frame.lanes.flatMap(({ name, tx_tick }, lane) => {
    const xyz = epoch.positions_ecef_m[name];
    if (!Array.isArray(xyz) || xyz.length !== 3 || !xyz.every(Number.isFinite))
      return [];
    const bytes = new Uint8Array(frame.samples * 4);
    for (let tick = 0; tick < frame.samples; tick++) {
      const start = tick * stride + 4 * lane;
      bytes.set(frame.bytes.subarray(start, start + 4), 4 * tick);
    }
    return [
      {
        name,
        satellite_ecef_m: xyz.slice(),
        satellite_enu_m: toENU(xyz),
        gate: { start_tick: frame.start_tick, tx_tick, bytes },
      },
    ];
  });
  return receiveEpoch({ ...frame, channels }, reference);
}
