// The environment and receiver have separate inputs and clocks.
import { mountedModel, apertureAtEpoch } from "./antenna-fem.mjs";
import { passiveRig } from "./usb-attitude.mjs";
import { scheduleFlightEpoch } from "./dynamic-selection.mjs?v=0.2.0";
import { flightOrbitRows } from "./archived-replay.mjs";
import { dynamicMission } from "./airframe.mjs";
import { mission, sample, scenario } from "./flight-model.mjs";
import { code5PortSettings, generateCode5Port } from "./code5-port.mjs?v=0.9.5";
import { mountAtDelay } from "./light-time.mjs";
import { calculateSimulationCore, buildOrbitTrack, setOrbitTrackInput, sampleOrbitStates,
  passiveAdcActivity, receiverModule } from "./navigation-core.mjs";
import { tangentFrame } from "./navigation.mjs";
import { flightSeconds, taiNanoseconds } from "./ocm-clock.mjs";

export const phaseSpeedBoundMps = 15;
export const passiveFlightWindows = 50;
const speedOfLight = 299792458;
const body = {
  hubKg: 1, hubSideM: 0.2, armKg: 0.08, armM: 0.36, motorKg: 0.06, maxThrustN: 9,
  yawMomentM: 0.025, positionRate: 1, attitudeRate: 7, gustStartS: 59,
  gustDurationS: 4, gustPeakN: 3,
};

export function passiveAircraft(stationary = false) {
  const aircraft = dynamicMission(mission(scenario), body);
  if (!stationary) return aircraft;
  const parked = sample(aircraft, 0);
  return {
    ...aircraft,
    stateAt: time => ({ ...parked, t: time, phase: "静止定点" }),
  };
}

export async function preparePassiveFlight(base, catalogue, source, windows, {
  anchorIndex = 1, useHfss = false, timing = "integer", reselectWindows = null, recording = null, stationary = false,
  satellites = null, useHfssThrough = false,
} = {}) {
  if (!["integer", "receive", "fractional"].includes(timing)) throw Error("未知的 ADC 测距方式");
  if (satellites !== null && (!Number.isInteger(satellites) || satellites < 5 || satellites > 8))
    throw Error("仿真发射容量须为 5 至 8");
  const anchor = base.epochs[anchorIndex];
  if (!catalogue || !anchor || !source?.snapshots?.[0]?.channels?.length)
    throw Error("缺少经过验证的 OCM 锚点或诊断 Code 5 波形模板");
  const channels = source.snapshots[0].channels;
  const capacity = satellites ?? channels.length;
  const donors = channels.slice(0, capacity);
  const expandedCount = donors.length === 5 ? capacity - donors.length : 0;
  const extraSlots = Array.from({ length: expandedCount }, (_, index) => ({
    channel_id: "laboratory-slot-" + (5 + index),
    donorId: donors[index].channel_id,
    laboratorySlot: 5 + index,
  }));
  const slotById = new Map(extraSlots.map(slot => [slot.channel_id, slot]));
  const elapsed = flightSeconds(taiNanoseconds(anchor.utc) - taiNanoseconds(base.epochs[0].utc));
  const frame = tangentFrame(base.anchor_ecef_m);
  const aircraft = passiveAircraft(stationary);
  const antenna = mountedModel(code5PortSettings.antenna);
  const { mount: at } = passiveRig(aircraft, antenna, recording, reselectWindows === null ? elapsed : 0);
  const cadence = calculateSimulationCore("passive_cadence", { anchor_utc: anchor.utc, windows });
  const last = cadence.emissions.at(-1)?.offset_s;
  if (elapsed < 0 || elapsed + last + 0.2 > aircraft.duration)
    throw Error("5 Hz 短弧超出当前仿真航线覆盖");
  const schedule = (utc, time, modeledRows = null) => scheduleFlightEpoch({
    catalogue, base, raw: { ...anchor, utc }, frame, mount: at(time), model: antenna,
    mountAt: mountAtDelay(at, time, aircraft.duration), templates: [...donors, ...extraSlots],
    yieldToPage: false, modeledRows,
  });
  let selection = reselectWindows === null ? await schedule(anchor.utc, elapsed) : null;
  let tracked = selection?.selected;
  if (reselectWindows !== null) {
    const pinned = new Map(base.sources.map(s => [s.object, s]));
    tracked = (await flightOrbitRows(catalogue, anchor.utc)).map(row => {
      const source = pinned.get(row.source.object);
      return source ? {
        source, position: anchor.positions_ecef_m[source.object],
        velocity: anchor.velocities_ecef_m_s?.[source.object],
      } : row;
    }).filter(row => row.position?.length === 3 && row.velocity?.length === 3);
  }
  if (!tracked.length) throw Error("锚点处缺少可播发的诊断卫星");
  const rowIndex = new Map(tracked.map(({source}, i) => [source.object, i]));
  const seeds = Float64Array.from(tracked.flatMap(s => [...s.position, ...s.velocity]));
  const span = Math.max(0.2, last);
  const track = buildOrbitTrack(seeds, span, false);
  if (!track) throw Error("HPOP 6×6 向前传播不可用");
  const archiveFor = ({selected}) => ({
    ...base, sources: [...base.sources, ...selected.map(s => s.source)
      .filter(s => !base.sources.some(p => p.object === s.object))],
  });
  let archive = selection && archiveFor(selection);
  let selectedFrom = null;
  function statesAt(offset) {
    setOrbitTrackInput(track);
    const states = sampleOrbitStates(span, offset);
    if (!states || states.length !== seeds.length) throw Error("HPOP 未返回本播发时刻的卫星状态");
    return states;
  }
  async function selectFor(index) {
    if (reselectWindows === null) return;
    const first = index - index % reselectWindows;
    if (first === selectedFrom) return;
    const {utc, offset_s} = cadence.emissions[first];
    const states = statesAt(offset_s);
    const modeled = tracked.map(({source}, i) => ({
      source,
      position: Array.from(states.subarray(i * 6, i * 6 + 3)),
      velocity: Array.from(states.subarray(i * 6 + 3, i * 6 + 6)),
    }));
    selection = await schedule(utc, elapsed + offset_s, modeled);
    archive = archiveFor(selection);
    selectedFrom = first;
  }
  const clock = {
    gps_origin_ns: cadence.adc_gps_origin_ns,
    sample_rate_hz: cadence.sample_rate_hz,
    delay_sigma_m: code5PortSettings.sigma,
    phase_speed_bound_m_s: phaseSpeedBoundMps,
    fractional_timing: timing !== "integer",
  };
  const hfss = useHfss ? calculateSimulationCore("hfss_info", {}) : null;
  const adcSupportSamples = clock.sample_rate_hz / 50;
  const firstTransmitTick = cadence.emissions[0].transmit_sample;
  const timeOfSample = sample => elapsed + (sample - firstTransmitTick) / clock.sample_rate_hz;
  const antennaTruth = sample => frame.toECEF(at(timeOfSample(sample) - code5PortSettings.bias / speedOfLight).position);
  const firstSample = 0, endSample = firstTransmitTick + windows * cadence.period_samples;
  return {
    clock, anchorUtc: anchor.utc, firstSample, firstTransmitTick, endSample,
    periodSamples: cadence.period_samples, timeOfSample, antennaTruth,
    emitters: selection?.assignments, hfss,
    async transmit(index) {
      const emission = cadence.emissions[index];
      if (!emission) return null;
      const { utc, offset_s, transmit_sample } = emission;
      await selectFor(index);
      if (!selection.selected.length) return {
        first_sample: null, bytes: null, timing_links: [], simulated_emitters: 0,
        through_sample: transmit_sample + cadence.period_samples,
        activity_ready_sample: transmit_sample + cadence.period_samples,
      };
      const states = statesAt(offset_s);
      const positions_ecef_m = {}, velocities_ecef_m_s = {};
      selection.selected.forEach(({ source: { object } }) => {
        const i = rowIndex.get(object);
        positions_ecef_m[object] = Array.from(states.subarray(i * 6, i * 6 + 3));
        velocities_ecef_m_s[object] = Array.from(states.subarray(i * 6 + 3, i * 6 + 6));
      });
      const modeled = {
        utc, positions_ecef_m, velocities_ecef_m_s, anchor_utc: anchor.utc, provenance: "hpop_6x6_forward",
      };
      const transmitTime = elapsed + offset_s;
      const receive = mountAtDelay(at, transmitTime, aircraft.duration);
      for (const delay of [0, adcSupportSamples / clock.sample_rate_hz]) {
        const speed = Math.hypot(...receive(delay).velocity);
        if (!Number.isFinite(speed) || speed > phaseSpeedBoundMps)
          throw Error("试验超出声明的天线相位中心速度范围");
      }
      const aperture = apertureAtEpoch(modeled, frame, at(transmitTime), antenna, receive);
      const templateAssignments = selection.assignments.map(assignment => ({
        ...assignment, ...slotById.get(assignment.template),
      }));
      const { bytes, hfssLinks, timingLinks } = await generateCode5Port(receiverModule, source, archive, code5PortSettings, {
        utc, aperture, templateAssignments, simulatedEmission: modeled, adcSupportSamples, useHfss,
        fractionalPropagation: timing === "fractional", useHfssThrough,
      });
      const bounds = passiveAdcActivity(bytes);
      return {
        // A sparse IQ transport represents all skipped ADC samples as exact
        // zeros. Cropping is driven by IQ activity, not by a receive schedule.
        first_sample: bounds ? transmit_sample + bounds[0] : null,
        bytes: bounds ? bytes.slice(4 * bounds[0], 4 * bounds[1]) : null,
        through_sample: transmit_sample + cadence.period_samples,
        activity_ready_sample: bounds ? transmit_sample + bounds[1] : transmit_sample + cadence.period_samples,
        simulated_emitters: timingLinks.length,
        timing_links: timingLinks.map(link => ({
          allocation_sha256: link.allocation_sha256,
          continuous_arrival_sample: transmit_sample + link.continuous_arrival_ticks,
        })),
        ...(useHfss && { hfss_links: hfssLinks }),
      };
    },
  };
}

export function scorePassiveGroup(group, antennaTruth, bodyEcef = null) {
  return (group.position_ecef_m || bodyEcef) && group.reference_sample != null
    ? calculateSimulationCore("flight_position", {
        truth_ecef_m: antennaTruth(group.reference_sample),
        estimate_ecef_m: group.position_ecef_m,
        body_ecef_m: bodyEcef,
      })
    : null;
}
