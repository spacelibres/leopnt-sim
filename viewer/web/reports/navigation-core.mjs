// Reuse the receiver build and its request/output ABI. One instance owns
// the synchronous numerical calls in each realm and never reads IQ samples.
const url = new URL("./browser-receiver.wasm", import.meta.url);
const bytes = url.protocol === "file:" && typeof process !== "undefined" && process.versions?.node
  ? await (await import("node:fs/promises")).readFile(url)
  : await fetch(url, { cache: "no-cache" }).then(response => {
      if (!response.ok) throw Error("无法载入 Rust 导航模块");
      return response.arrayBuffer();
    });
const encoder = new TextEncoder();
const decoder = new TextDecoder();
let event;
const module = await WebAssembly.compile(bytes);
const instance = await WebAssembly.instantiate(module, {
  receiver: {
    read_iq: () => -1,
    output_line(ptr, len) {
      event = JSON.parse(decoder.decode(new Uint8Array(api.memory.buffer, ptr, len)));
    },
  },
});
export const receiverModule = module;
let moduleDigest;
export function receiverModuleSha256() {
  moduleDigest ??= (async () => {
    try {
      const digest = await globalThis.crypto?.subtle?.digest("SHA-256", bytes);
      return digest ? [...new Uint8Array(digest)].map(byte => byte.toString(16).padStart(2, "0")).join("") : null;
    } catch {
      return null;
    }
  })();
  return moduleDigest;
}
const api = instance.exports;
if (typeof api.calculate_navigation !== "function" || typeof api.physics_input !== "function")
  throw Error("接收机 WASM 缺少当前 Rust 导航和仿真接口，需要重新构建");

function calculate(entry, kind, operation, input) {
  const request = encoder.encode(JSON.stringify({ ...input, operation }));
  const ptr = api.reserve_request(request.length);
  new Uint8Array(api.memory.buffer, ptr, request.length).set(request);
  event = null;
  const result = api[entry]();
  if (result !== 0 || event?.event !== kind)
    throw Error(event?.reason ?? "Rust 导航模块未返回计算结果");
  return event.value;
}

export function calculateNavigationCore(operation, input) {
  return calculate("calculate_navigation", "navigation", operation, input);
}

export function calculateSimulationCore(operation, input) {
  return calculate("calculate_simulation", "simulation", operation, input);
}

function resultVector(ptr, count) {
  return ptr ? Array.from(new Float64Array(api.memory.buffer, ptr, count)) : null;
}

export const lightTimeStep = (satellite, receiver, transit) =>
  resultVector(api.light_time_step(...satellite, ...receiver, transit), 4);

export const lightTimeRate = (emitted, receiver, range, transit, sourceVelocity, antennaVelocity) =>
  api.light_time_rate(...emitted, ...receiver, range, transit, ...sourceVelocity, ...antennaVelocity);

export const beamStep = (bend, velocity, prior, next, dt, omega, damping) =>
  resultVector(api.antenna_beam_step(
    bend, velocity, prior.base, prior.spin, next.base, next.spin, dt, omega, damping,
  ), 2);

const physicsInput = api.physics_input();
function physicsVector(operation, values, size) {
  new Float64Array(api.memory.buffer, physicsInput, values.length).set(values);
  return resultVector(api[operation](), size);
}

export const fastAirframeStep = values => physicsVector("fast_airframe_step", values, 24);
export const fastAirframeLoads = values => physicsVector("fast_airframe_loads", values, 14);
export const fastAntennaLoad = values => physicsVector("fast_antenna_load", values, 4);

export function setOrbitTrackInput(values) {
  const ptr = api.reserve_orbit_input(values.length);
  new Float64Array(api.memory.buffer, ptr, values.length).set(values);
}

function orbitOutput(ptr) {
  if (!ptr) return null;
  return new Float64Array(api.memory.buffer, ptr, api.orbit_output_len());
}

export function buildOrbitTrack(states, span, anchoredEnd) {
  setOrbitTrackInput(states);
  return orbitOutput(api.build_orbit_track(span, anchoredEnd ? 1 : 0))?.slice() ?? null;
}

export function sampleOrbitPositions(span, elapsed) {
  return orbitOutput(api.sample_orbit_positions(span, elapsed));
}

export function sampleOrbitStates(span, elapsed) {
  return orbitOutput(api.sample_orbit_states(span, elapsed));
}

function writeRequestBytes(bytes) {
  const ptr = api.reserve_request(bytes.byteLength);
  new Uint8Array(api.memory.buffer, ptr, bytes.byteLength).set(bytes);
}

export function inspectGnssSerial(bytes) {
  if (typeof api.inspect_gnss_serial !== "function") throw Error("请刷新页面以载入串口预检模块");
  writeRequestBytes(bytes);
  event = null;
  if (api.inspect_gnss_serial() !== 0 || event?.event !== "gnss_serial")
    throw Error(event?.reason ?? "串口预检模块未返回结果");
  return event.value;
}

export function passiveAdcActivity(bytes) {
  writeRequestBytes(bytes);
  const span = api.passive_active_adc();
  return span === 0n ? null : [Number(span & 0xffffffffn), Number(span >> 32n)];
}

function kuCall(entry, kind, ...args) {
  if (typeof api[entry] !== "function") throw Error("请刷新页面以载入 Ku 试验模块");
  event = null;
  if (api[entry](...args) !== 0 || event?.event !== kind)
    throw Error(event?.reason ?? "Ku 试验模块未返回结果");
  return event;
}

export function prepareGnssKuTransmitter(input) {
  writeRequestBytes(encoder.encode(JSON.stringify(input)));
  return kuCall("prepare_gnss_ku_transmitter", "ku_transmitter").value;
}

export function generateGnssKuWindow(period) {
  const {value, ptr, length} = kuCall("generate_gnss_ku_window", "ku_window", period);
  const iq = new Uint8Array(api.memory.buffer, ptr, length).slice().buffer;
  return {...value, iq};
}

export function receiveGnssKuWindow(iq, first, clock) {
  writeRequestBytes(new Uint8Array(iq));
  return kuCall("receive_gnss_ku_window", "ku_receive", BigInt(first), BigInt(clock)).value;
}

export function receivePassiveAdc(bytes, firstSample, clock, sigma, motionBound, fractional = false) {
  writeRequestBytes(bytes);
  event = null;
  const status = api.receive_passive_adc(BigInt(firstSample), BigInt(clock), sigma ?? NaN, motionBound ?? NaN, Number(fractional));
  if (status !== 0 || event?.event !== "passive_adc")
    throw Error(event?.reason ?? "被动接收未获得完整的 ADC 结果");
  return event;
}
