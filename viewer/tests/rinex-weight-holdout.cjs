const assert = require("node:assert/strict");
const { createHash } = require("node:crypto");
const fs = require("node:fs/promises");
const { test } = require("node:test");
const { chromium } = require("playwright");

// Deterministic test orbits and injected range biases, no field measurements.
const lightSpeedMps = 299792458;
const orbitRadiusM = 26560000;
const earthRotationRadS = 7.2921151467e-5;
const nodeRateRadS = -8e-9;
const inclinationRad = 0.93;
const toe = 86400;
const week = 2295;
const referenceXM = 6378137 + 140;
const satellites = [
  [3, 0.20, 0.20],
  [7, -0.85, -0.25],
  [11, 0.70, -0.75],
  [13, 0.55, 0.55],
  [15, -0.65, 0.52],
];
const gpsId = prn => "G" + String(prn).padStart(2, "0");
const header = (prefix, label) => prefix.padEnd(60) + label + "\n";
const scientific = value => value.toExponential(12).padStart(19);
const navRow = (...values) => "    " + values.map(scientific).join("") + "\n";
const navRecords = (sampleSatellites, health = 0, transmission = toe - 600, orbitToe = toe) =>
  sampleSatellites.map(([prn, node, phase]) =>
    gpsId(prn) + " 2024 01 01 00 00 00" + [0, 0, 0].map(scientific).join("") + "\n" +
    navRow(0, 0, 0, phase) + navRow(0, 0, 0, Math.sqrt(orbitRadiusM)) +
    navRow(orbitToe, 0, node + earthRotationRadS * orbitToe, 0) + navRow(inclinationRad, 0, 0, nodeRateRadS) +
    navRow(0, 0, week, 0) + navRow(0, health, 0, 0) + navRow(transmission, 4, 0, 0),
  ).join("");
const navigation =
  header("     3.05           NAVIGATION DATA     G", "RINEX VERSION / TYPE") +
  header("", "END OF HEADER") + navRecords(satellites);
const validationSatellites = [...satellites, [18, 0.86, 0.45]];
const ionoRow = (kind, first) => header(kind + " " + [first, 0, 0, 0]
  .map(value => value.toExponential(4).padStart(12)).join(""), "IONOSPHERIC CORR");
const validationNavigation =
  header("     3.05           NAVIGATION DATA     G", "RINEX VERSION / TYPE") +
  header("synthetic".padEnd(40) + "20231231 230000 UTC", "PGM / RUN BY / DATE") +
  ionoRow("GPSA", 2e-8) + ionoRow("GPSB", 90000) +
  header("", "END OF HEADER") + navRecords(validationSatellites);

function referencePath(node, phase, elapsedS, receiverX = referenceXM) {
  let travelS = 0;
  let rangeM = 0;
  let up, east, north;
  for (let iteration = 0; iteration < 6; iteration++) {
    const transmitS = elapsedS - travelS;
    const argument = phase + Math.sqrt(3.986005e14 / orbitRadiusM ** 3) * transmitS;
    const longitude = node + (nodeRateRadS - earthRotationRadS) * transmitS -
      earthRotationRadS * travelS;
    const planarX = orbitRadiusM * Math.cos(argument);
    const planarY = orbitRadiusM * Math.sin(argument) * Math.cos(inclinationRad);
    const x = planarX * Math.cos(longitude) - planarY * Math.sin(longitude);
    const y = planarX * Math.sin(longitude) + planarY * Math.cos(longitude);
    const z = orbitRadiusM * Math.sin(argument) * Math.sin(inclinationRad);
    up = x - receiverX;
    east = y;
    north = z;
    rangeM = Math.hypot(up, east, north);
    travelS = rangeM / lightSpeedMps;
  }
  return {
    rangeM,
    elevationDeg: Math.atan2(up, Math.hypot(east, north)) * 180 / Math.PI,
    azimuthDeg: (Math.atan2(east, north) * 180 / Math.PI + 360) % 360,
  };
}

const referenceRangeM = (node, phase, elapsedS) => referencePath(node, phase, elapsedS).rangeM;

function observations(minute, comment = "") {
  return (
    header("     3.05           O: OBSERVATION DATA G", "RINEX VERSION / TYPE") +
    header("G    2 C1C S1C", "SYS / # / OBS TYPES") + header("DBHZ", "SIGNAL STRENGTH UNIT") +
    header("     1", "RCV CLOCK OFFS APPL") + header(comment, "COMMENT") +
    header("", "END OF HEADER") +
    Array.from({ length: 6 }, (_, second) => {
      const time = minute * 60 + second;
      const epoch = "> 2024 01 01 00 " + String(minute).padStart(2, "0") + " " +
        second.toFixed(7).padStart(10) + "  0  5\n";
      return epoch + satellites.map(([prn, node, phase], index) => {
        const weak = prn === 13;
        const injectedErrorM = weak
          ? 13 + second * 0.7 + minute * 0.4
          : (index - 2) * 0.55 + 0.11 * (second % 3);
        const codeM = referenceRangeM(node, phase, time) + 80 + injectedErrorM;
        const cn0DbHz = weak ? 25 : 45;
        return gpsId(prn) + codeM.toFixed(3).padStart(14) + "  " +
          cn0DbHz.toFixed(3).padStart(14) + "  \n";
      }).join("");
    }).join("")
  );
}

function validationObservations() {
  const field = value => value.toFixed(3).padStart(14) + "  ";
  return header("     3.05           O: OBSERVATION DATA G", "RINEX VERSION / TYPE")
    + header("G    2 C1C D1C", "SYS / # / OBS TYPES") + header("     1.000", "INTERVAL")
    + header("     1", "RCV CLOCK OFFS APPL") + header("", "END OF HEADER")
    + [0, 1, 2, 3, 4, 8, 9, 10, 11].map(second => {
      const hasCode = [0, 3, 9].includes(second);
      const epoch = "> 2024 01 01 00 00 " + second.toFixed(7).padStart(10) + "  0"
        + (hasCode ? "  6\n" : "  0\n");
      if (!hasCode) return epoch;
      return epoch + validationSatellites.map(([prn, node, phase], index) => {
        const code = referenceRangeM(node, phase, second) + 80 + (index - 2) * 0.3 + (prn === 18 ? 3 : 0);
        const rate = (referenceRangeM(node, phase, second + 0.05) -
          referenceRangeM(node, phase, second - 0.05)) / 0.1;
        return gpsId(prn) + field(code) + field(-rate * 1575420000 / lightSpeedMps) + "\n";
      }).join("");
    }).join("");
}

function codeFaultObservations(extraSatellites = []) {
  const cases = [
    [4, {}],
    [5, {}],
    [6, { 13: 100 }],
    [5, { 13: 100 }],
    [6 + extraSatellites.length, { 13: 100, 18: -125 }],
    [3, {}],
  ];
  return header("     3.05           O: OBSERVATION DATA G", "RINEX VERSION / TYPE")
    + header("G    1 C1C", "SYS / # / OBS TYPES") + header("     1.000", "INTERVAL")
    + header("     1", "RCV CLOCK OFFS APPL") + header("", "END OF HEADER")
    + cases.map(([count, faults], second) => {
      const epoch = "> 2024 01 01 00 00 " + second.toFixed(7).padStart(10) + "  0"
        + String(count).padStart(3) + "\n";
      return epoch + [...validationSatellites, ...extraSatellites].slice(0, count).map(([prn, node, phase]) => {
        const codeM = referenceRangeM(node, phase, second) + 80 + (faults[prn] ?? 0);
        return gpsId(prn) + codeM.toFixed(3).padStart(14) + "  \n";
      }).join("");
    }).join("");
}

const syntheticRadialSpeedMps = 60;
const syntheticVelocityX = seconds => referenceXM + seconds * syntheticRadialSpeedMps;

function dynamicDopplerObservations(atmosphericRate = true, withCadence = true, radialSpeed = syntheticRadialSpeedMps, impulse) {
  const positionAt = seconds => referenceXM + seconds * radialSpeed;
  const path = (node, phase, seconds) => referencePath(node, phase, seconds, positionAt(seconds));
  const delay = (node, phase, seconds) => {
    const ray = path(node, phase, seconds);
    const heightKm = (positionAt(seconds) - 6378137) / 1000;
    const dry = 0.0022768 * 980 / (1 - 0.00266 - 0.00028 * heightKm);
    const elevation = ray.elevationDeg * Math.PI / 180;
    return ray.elevationDeg > 5 ? dry * 1.001 / Math.sqrt(0.002001 + Math.sin(elevation) ** 2) : 0;
  };
  const field = value => value.toFixed(3).padStart(14) + "  ";
  return header("     3.05           O: OBSERVATION DATA G", "RINEX VERSION / TYPE")
    + header("G    2 C1C D1C", "SYS / # / OBS TYPES")
    + (withCadence ? header("     1.000", "INTERVAL") : "")
    + header("     1", "RCV CLOCK OFFS APPL") + header("", "END OF HEADER")
    + Array.from({ length: 6 }, (_, second) => {
      const epoch = "> 2024 01 01 00 00 " + second.toFixed(7).padStart(10) + "  0"
        + String(validationSatellites.length).padStart(3) + "\n";
      return epoch + validationSatellites.map(([prn, node, phase]) => {
        const neutral = delay(node, phase, second);
        const code = path(node, phase, second).rangeM + 80 + neutral;
        const vacuumRate = (path(node, phase, second + 0.05).rangeM - path(node, phase, second - 0.05).rangeM) / 0.1;
        const neutralRate = atmosphericRate ? neutral - delay(node, phase, second - 1) : 0;
        const injected = impulse?.second === second && impulse.satellite === prn ? impulse.rateMps : 0;
        return gpsId(prn) + field(code) + field(-(vacuumRate + neutralRate + injected) * 1575420000 / lightSpeedMps) + "\n";
      }).join("");
    }).join("");
}

function dispersiveObservations(secondaryCode, ionosphere = true) {
  const field = value => value.toFixed(3).padStart(14) + "  ";
  return header("     3.05           O: OBSERVATION DATA G", "RINEX VERSION / TYPE")
    + header("G    3 C1C C1W " + secondaryCode, "SYS / # / OBS TYPES")
    + header("     1", "RCV CLOCK OFFS APPL") + header("", "END OF HEADER")
    + Array.from({ length: 6 }, (_, second) => {
      const epoch = "> 2024 01 01 00 00 " + second.toFixed(7).padStart(10) + "  0  5\n";
      return epoch + satellites.map(([prn, node, phase], index) => {
        const commonM = referenceRangeM(node, phase, second) + 80;
        const firstDelayM = ionosphere ? [5, 11, 16, 24, 9][index] + second * 0.4 : 0;
        const secondaryErrorM = ionosphere ? 0 : [-2.5, 0.4, 1.8, -1.4, 0.7][index];
        const l1 = field(commonM + firstDelayM);
        const l2 = field(commonM + (77 / 60) ** 2 * firstDelayM + secondaryErrorM);
        return gpsId(prn) + l1 + l1 + l2 + "\n";
      }).join("");
    }).join("");
}

function weightedDualObservations(minute, {
  secondaryStrength = true, comment = "", weakError = true, phaseBreaks = false,
  hiddenSlip = false, missingDoppler = false, clockStepM = 0, phaseOnlyStepM = 0,
  smoothingNoise, grossCodeAt, distinctIonosphereRates = false,
  sampleSatellites = satellites, secondDopplerBiasHz = 0,
} = {}) {
  const field = value => value.toFixed(3).padStart(14) + "  ";
  const phaseField = (cycles, lli = " ") => cycles.toFixed(3).padStart(14) + lli + " ";
  return header("     3.05           O: OBSERVATION DATA G", "RINEX VERSION / TYPE")
    + header("G   11 C1C S1C C1W C2W S1W S2W L1W L2W D1W D2W D2X", "SYS / # / OBS TYPES")
    + header("DBHZ", "SIGNAL STRENGTH UNIT")
    + header("     1.000", "INTERVAL")
    + header("     1", "RCV CLOCK OFFS APPL") + header(comment, "COMMENT")
    + header("", "END OF HEADER")
    + Array.from({ length: 6 }, (_, second) => {
      const flag = phaseBreaks && second === 2 ? "1" : "0";
      const epoch = "> 2024 01 01 00 " + String(minute).padStart(2, "0") + " " +
        second.toFixed(7).padStart(10) + "  " + flag + String(sampleSatellites.length).padStart(3) + "\n";
      return epoch + sampleSatellites.map(([prn, node, phase], index) => {
        const time = minute * 60 + second;
        const rangeM = referenceRangeM(node, phase, time) + 80 + (second >= 2 ? clockStepM : 0);
        const rangeRateMps = (referenceRangeM(node, phase, time + 0.05) -
          referenceRangeM(node, phase, time - 0.05)) / 0.1;
        const gamma = (77 / 60) ** 2;
        const delayRateMps = (distinctIonosphereRates ? [0.2, -0.7, 1.3, 2.5, -2][index] : undefined) ?? 0.4;
        const delayM = ([5, 11, 16, 24, 9][index] ?? 12) + second * delayRateMps;
        const weak = prn === 13;
        let errorM = weak
          ? (weakError ? 12 + 0.7 * second + 0.3 * minute : 0)
          : (index - 2) * 0.44 + 0.13 * (second % 3);
        if (smoothingNoise === "alternating") errorM = weak ? (second % 2 === 0 ? 6 : -6) : 0;
        if (smoothingNoise === "initial") errorM = weak && second === 0 ? 6 : 0;
        if (smoothingNoise === "mid_arc") errorM = weak && second === 3 ? 6 : 0;
        if (smoothingNoise === "clean") errorM = 0;
        const grossCodeBiasM = weak && second === grossCodeAt ? 1200 : 0;
        const first = field(rangeM + delayM + grossCodeBiasM);
        const secondCode = field(rangeM + gamma * delayM + errorM + grossCodeBiasM);
        const strength = secondaryStrength || !weak ? field(weak ? 25 : 45) : " ".repeat(16);
        const phaseRangeM = rangeM + (second >= 2 ? phaseOnlyStepM : 0);
        const l1 = phaseField((phaseRangeM - delayM) * 1575420000 / lightSpeedMps + 2400);
        const slipCycles = hiddenSlip && weak && second >= 2 ? 3 : 0;
        const l2 = phaseBreaks && weak && second === 4 ? " ".repeat(16)
          : phaseField((phaseRangeM - gamma * delayM) * 1227600000 / lightSpeedMps + 8500 + slipCycles,
            phaseBreaks && weak && second === 3 ? "1" : " ");
        const d1 = field(-(rangeRateMps - delayRateMps) * 1575420000 / lightSpeedMps);
        const biasHz = weak && second === 3 ? secondDopplerBiasHz : 0;
        const d2 = missingDoppler && weak && second === 4 ? " ".repeat(16)
          : field(-(rangeRateMps - gamma * delayRateMps) * 1227600000 / lightSpeedMps + biasHz);
        return gpsId(prn) + first + field(20) + first + secondCode + field(46) + strength +
          l1 + l2 + d1 + d2 + field(-1550) + "\n";
      }).join("");
    }).join("");
}

function inertialFromRinex(rows, useSmoothed = () => true) {
  // The synthetic OBS epochs are GPST on 2024-01-01.
  const startSec = rows[0].gps_seconds;
  const gps = ms => ({gps_ns:String(BigInt(startSec) * 1000000000n + BigInt(ms) * 1000000n), fraction_ns:0});
  const utc = ms => new Date(Date.UTC(1980, 0, 6) + startSec * 1000 - 18000 + ms).toISOString();
  const mark = "synthetic common antenna and IMU";
  const point = [referenceXM, 0, 0];
  const clock = "synthetic shared clock";
  const imuTimes = Array.from({length:51}, (_, i) => i * 100);
  const gnss = rows.slice(1).map((row, index) => {
    const position = useSmoothed(index) ? row.ionosphere_free_smoothed_fix : row.ionosphere_free_fix;
    const ms = 1000 * (index + 1);
    const covariance = position.uncertainty.formal_position_covariance_ecef_m2;
    assert.equal(position.rank, 3);
    assert.equal(covariance?.length, 3);
    return {
      epoch_gps:gps(ms),available_gps:gps(ms + 2),spatial_rank:position.rank,
      position_ecef_m:position.position_ecef_m,covariance_ecef_m2:covariance,
      rinex_observations:position.rinex_observations,
    };
  });
  const track = (source, solutions) => ({source, solutions, reference_point:mark,
    relative_clock_bound_ms:0,time_sync_source:clock,uncertainty_source:"synthetic formal position covariance"});
  return {
    satellite_replay:{schedule:{source:"synthetic 5 Hz plan",first_epoch_gps:gps(0),
      period_ns:200000000,period_count:26,deadline_after_window_ms:30},
      reference_point:mark,coordinate_alignment_source:"synthetic common ECEF",max_difference_squared:25,
      gnss:track("synthetic RINEX export",gnss),ku:track("synthetic Ku timing control",[{
        epoch_gps:gps(1000),available_gps:gps(1003),spatial_rank:3,position_ecef_m:[referenceXM,0.05,0],
        covariance_ecef_m2:[[25,0,0],[0,25,0],[0,0,25]],observation_ids:["synthetic Ku at 1 s"],
      }]),
      reference:{reference_point:mark,alignment_source:clock,independent_of_solutions:true,
        limits:{max_skew_ms:0,max_speed_m_s:0,reference_position_bound_m:0,relative_clock_bound_ms:0}},
      inertial_comparison:{reference_independent_of_inertial_inputs:true},
    },
    independent_position:{source:"synthetic stationary truth",reference_point:mark,
      samples:imuTimes.map(ms => ({utc:utc(ms),position_ecef_m:point}))},
    raw_imu:{source:"synthetic stationary IMU",sensor_calibration_source:"synthetic FRD",time_sync_source:clock,
      reference_point:mark,body_frame:"FRD",max_sample_gap_ms:110,relative_clock_bound_ms:0,
      samples:imuTimes.map(ms => ({utc:utc(ms),available_utc:utc(ms+1),
        gyro_rad_s:[0,0,earthRotationRadS],specific_force_m_s2:[9.78,0,0]}))},
    inertial_replay:{initialization_source:"synthetic independent seed",reference_point:mark,max_arc_ms:5000,
      max_output_latency_ms:30,initial:{utc:utc(0),available_utc:utc(1),position_ecef_m:[referenceXM+0.1,0,0],
        velocity_ecef_m_s:[0,0,0],body_to_ecef_wxyz:[1,0,0,0]},
      position_aiding:{max_innovation_squared:1e7},error_state:{source:"synthetic inertial noise",
        gyro_bias_frd_rad_s:[0,0,0],accelerometer_bias_frd_m_s2:[0,0,0],
        initial_covariance:Array.from({length:15}, (_, i) => Array.from({length:15}, (_, j) => i === j ? 0.2 : 0)),
        gyro_white_psd_frd_rad2_per_s:[1e-5,1e-5,1e-5],accelerometer_white_psd_frd_m2_per_s3:[0.02,0.02,0.02],
        gyro_bias_walk_psd_frd_rad2_per_s3:[1e-7,1e-7,1e-7],accelerometer_bias_walk_psd_frd_m2_per_s5:[1e-5,1e-5,1e-5],
      }},
  };
}

const settings = {
  source: "synthetic training fixture",
  minimum_samples: 3,
  minimum_epochs: 3,
  bins: [
    { system: "GPS", elevation_deg: [0, 90], cn0_db_hz: [20, 30] },
    { system: "GPS", elevation_deg: [0, 90], cn0_db_hz: [30, 60] },
  ],
};

test("virtual GNSS IQ propagation and receiver corrections have independent inputs", async t => {
  const path = require("node:path");
  const { pathToFileURL } = require("node:url");
  const core = pathToFileURL(path.join(__dirname, "../web/reports/navigation-core.mjs"));
  const newCore = async name => (await import(core.href + "?atmosphere-trial=" + name)).calculateSimulationCore;
  const origin = [referenceXM, 0, 0];
  const elapsed_s = 0.2;
  const supported = validationSatellites.map(([id, node, phase]) => {
    const direction = referencePath(node, phase, 0);
    return { system: "GPS", id, elevation_deg: direction.elevationDeg, azimuth_deg: direction.azimuthDeg, cn0_db_hz: 45 };
  });
  const prepare = (core, atmosphere = null, nav = validationNavigation) => core("prepare_gnss_broadcast", { input: {
    utc: "2023-12-31T23:59:42Z", origin_ecef_m: origin, duration_s: 1, observed: supported, rinex: [nav], atmosphere,
  } });
  const input = (plan, observed = supported, elapsed = elapsed_s) => ({ input: {
    plan, elapsed_s: elapsed, receiver_ecef_m: origin, receiver_velocity_ecef_m_s: [0, 0, 0],
    observed_ids: observed.map(sat => gpsId(sat.id)), record_observations: true,
  } });
  const injection = links => ({ schema: "leopnt.gnss-iq-atmosphere/v1", source: "analytical test fixture",
    valid_from_elapsed_s: 0, valid_until_elapsed_s: 0.5, links });
  const term = (delay_at_start_m, rate_m_s = 0) => ({ delay_at_start_m, rate_m_s });

  const calculate = await newCore("waveform");
  const vacuumPlan = prepare(calculate);
  assert.equal(vacuumPlan.tracks.length, supported.length);
  const exaggerated = injection({ G03: { ionosphere: term(92.31, 1.5), troposphere: term(42.67, 0.25) } });
  assert.throws(() => prepare(calculate, { inject: injection({ G03: { ionosphere: term(0, -1) } }) }), /配置无效/);
  const injectedPlan = prepare(calculate, { inject: exaggerated });
  const single = supported.slice(0, 1);
  const runBurst = (plan, at = elapsed_s) => calculate("gnss_broadcast_burst", input(plan, single, at));
  const vacuum = runBurst(vacuumPlan);
  const injected = runBurst(injectedPlan);
  const [baseLink] = vacuum.links;
  const [injectedLink] = injected.links;
  assert.equal(injected.diagnostic_atmosphere_source, exaggerated.source);
  assert.ok(Math.abs(injectedLink.modeled_code_range_m - baseLink.modeled_code_range_m - 135.33) < 1e-7);
  const frequency = injected.bands[0].center_hz;
  assert.ok(Math.abs(injectedLink.doppler_hz - baseLink.doppler_hz - 1.25 * frequency / lightSpeedMps) < 1e-8);
  const vacuumIq = vacuum.bands[0].iq, injectedIq = injected.bands[0].iq;
  for (const sample of [100, 1500, 3900]) {
    const [baseI, baseQ] = vacuumIq.slice(2 * sample, 2 * sample + 2);
    const [testI, testQ] = injectedIq.slice(2 * sample, 2 * sample + 2);
    const phase = Math.atan2(testQ * baseI - testI * baseQ, testI * baseI + testQ * baseQ);
    const time = elapsed_s + sample / vacuum.bands[0].sample_rate_hz;
    const expected = -2 * Math.PI * frequency / lightSpeedMps * ((42.67 + 0.25 * time) - (92.31 + 1.5 * time));
    // A code chip may also flip the sample sign, so compare carrier phase modulo pi.
    assert.ok(Math.abs(Math.sin(phase - expected)) < 0.0002, String(phase - expected));
  }
  const beyondSupport = runBurst(injectedPlan, 0.4995);
  assert.equal(beyondSupport.links[0].diagnostic_atmosphere_injection.delay, null);
  assert.deepEqual(beyondSupport.bands, runBurst(vacuumPlan, 0.4995).bands);

  const startGps = week * 604800 + toe;
  const weather = [{ source: "independent synthetic weather", pressure_hpa: 980, temperature_k: 287,
    vapor_pressure_hpa: 13, available_gps_s: startGps - 60, valid_from_gps_s: startGps - 60, valid_until_gps_s: startGps + 2 }];
  const physical = injection(Object.fromEntries(validationSatellites.map(([id, node, phase]) => {
    const el = referencePath(node, phase, elapsed_s).elevationDeg;
    const iono = lightSpeedMps * 5e-9 * (1 + 16 * (0.53 - el / 180) ** 3);
    const wet = 0.002277 * (1255 / 287 + 0.05) * 13;
    const dry = (0.0022768 * 980) / (1 - 0.00266 - 0.00028 * 0.14);
    const neutral = (dry + wet) * 1.001 / Math.sqrt(0.002001 + Math.sin(el * Math.PI / 180) ** 2);
    return [gpsId(id), { ionosphere: term(iono), ...(el > 5 ? { troposphere: term(neutral) } : {}) }];
  })));
  const receive = { gps_ionosphere: true, troposphere: weather };
  const trial = async (name, atmosphere, nav) => {
    const core = await newCore(name);
    return core("gnss_trial_epoch", input(prepare(core, atmosphere, nav)));
  };
  const ideal = await trial("ideal", null);
  const uncorrected = await trial("delayed", { inject: physical });
  const corrected = await trial("delayed-corrected", { inject: physical, correct: receive });
  const unmatched = await trial("vacuum-corrected", { correct: receive });
  for (const variant of [ideal, uncorrected, corrected, unmatched]) {
    assert.equal(variant.diagnostic, true);
    assert.ok(variant.error, JSON.stringify(variant.position));
  }
  assert.ok(corrected.error.spatial_m < uncorrected.error.spatial_m / 10);
  assert.ok(unmatched.error.spatial_m > ideal.error.spatial_m);
  assert.deepEqual(corrected.signal.bands, uncorrected.signal.bands);
  assert.deepEqual(unmatched.signal.bands, ideal.signal.bands);
  assert.equal(uncorrected.diagnostic_atmosphere_corrections, undefined);
  const calibrated = corrected.diagnostic_atmosphere_corrections.find(link => link.id === "G03");
  assert.equal(calibrated.weather_source, weather[0].source);
  assert.ok(calibrated.ionosphere_model);
  assert.ok(calibrated.tropospheric_delay.wet_m > 0);
  const firstRange = result => result.observation_replay.ranges.find(link => link.id === "G03");
  assert.equal(firstRange(corrected).raw_pseudorange_m, firstRange(uncorrected).raw_pseudorange_m);
  assert.ok(Math.abs(firstRange(uncorrected).pseudorange_m - firstRange(corrected).pseudorange_m
    - calibrated.delay.code_delay_m) < 1e-7);
  assert.ok(Math.abs(calibrated.delay.code_delay_m - physical.links.G03.ionosphere.delay_at_start_m
    - physical.links.G03.troposphere.delay_at_start_m) < 0.01);
  const missing = await trial("missing", { correct: { gps_ionosphere: true, troposphere: [] } }, navigation);
  assert.ok(missing.diagnostic_atmosphere_corrections.length > 0);
  assert.ok(missing.diagnostic_atmosphere_corrections.every(link => link.delay === null));
  const idealMissing = await trial("ideal-missing", null, navigation);
  assert.deepEqual(missing.observation_replay.ranges, idealMissing.observation_replay.ranges);

  const sequential = await newCore("continuity");
  const changingWeather = [
    { ...weather[0], valid_until_gps_s: startGps + 0.3 },
    { ...weather[0], source: "next synthetic weather", pressure_hpa: 990, valid_from_gps_s: startGps + 0.3 },
  ];
  const sequentialPlan = prepare(sequential, { correct: { troposphere: changingWeather } });
  sequential("gnss_trial_epoch", input(sequentialPlan, supported, 0.2));
  const switched = sequential("gnss_trial_epoch", input(sequentialPlan, supported, 0.4));
  assert.equal(sequential("gnss_trial_epoch", input(sequentialPlan, [], 0.6)).observation_replay.ranges.length, 0);
  const recovered = sequential("gnss_trial_epoch", input(sequentialPlan, supported, 0.8));
  for (const result of [switched, recovered]) {
    const correction = result.diagnostic_atmosphere_corrections.find(link => link.id === "G03");
    assert.equal(correction.weather_source, changingWeather[1].source);
    assert.ok(Math.abs(firstRange(result).raw_pseudorange_m - firstRange(result).pseudorange_m
      - correction.delay.code_delay_m) < 1e-7);
  }

  const bdsCore = await newCore("beidou");
  const bdsToe = toe - 14;
  const bdsNav = header("     4.02           NAVIGATION DATA     C", "RINEX VERSION / TYPE")
    + header("", "END OF HEADER") + "> ION C06 D1D2\n"
    + "    2023 12 31 23 59 00" + [2e-8, 0, 0].map(scientific).join("") + "\n"
    + navRow(0, 90000, 0, 0) + navRow(0)
    + "> EPH C06 D1\nC06 2023 12 31 23 59 46" + [0, 0, 0].map(scientific).join("") + "\n"
    + navRow(0, 0, 0, 0.20) + navRow(0, 0, 0, Math.sqrt(orbitRadiusM))
    + navRow(bdsToe, 0, 0.20 + earthRotationRadS * bdsToe, 0) + navRow(inclinationRad, 0, 0, nodeRateRadS)
    + navRow(0, 0, week - 1356, 0) + navRow(0, 0, 0, 0) + navRow(bdsToe - 600, 4, 0, 0);
  const bdsPlan = bdsCore("prepare_gnss_broadcast", { input: {
    utc: "2023-12-31T23:59:42Z", origin_ecef_m: origin, duration_s: 1,
    observed: [{ ...supported[0], system: "BDS", id: 6 }], rinex: [bdsNav],
    atmosphere: { inject: injection({ C06: { ionosphere: term(7, 0.5) } }), correct: { bds_ionosphere: true } },
  } });
  const bdsInput = input(bdsPlan);
  bdsInput.input.observed_ids = ["C06"];
  const bdsTrial = bdsCore("gnss_trial_epoch", bdsInput);
  const bdsInjection = bdsTrial.signal.links[0].diagnostic_atmosphere_injection;
  assert.equal(bdsTrial.signal.bands[0].center_hz, 1561098000);
  assert.equal(bdsInjection.delay.code_delay_m, 7.1);
  assert.equal(bdsInjection.delay.phase_delay_m, -7.1);
  assert.equal(bdsTrial.diagnostic_atmosphere_corrections[0].ionosphere_model.system, "BDS");
  assert.ok(bdsTrial.diagnostic_atmosphere_corrections[0].delay.ionospheric_delay_m > 0);
  assert.equal(bdsTrial.position.position_ecef_m, null);
  t.diagnostic("Metres 3D, ideal / injected / injected-corrected / correction without injection: "
    + [ideal, uncorrected, corrected, unmatched].map(variant => variant.error.spatial_m.toFixed(6)).join(" / "));
});

test("RINEX holdout, reference budget and acceptance plan use matched evidence", async t => {
  const browser = await chromium.launch({ executablePath: process.env.CHROME_BIN });
  try {
    const page = await browser.newPage({ acceptDownloads: true });
    const errors = [];
    page.on("pageerror", error => errors.push(String(error)));
    const url = new URL("?view=flight&render=software", process.env.VIEWER_URL ?? "http://127.0.0.1:8769/");
    await page.route("**/*", route => new URL(route.request().url()).origin === url.origin
      ? route.continue() : route.abort());
    await page.goto(url.href, { waitUntil: "domcontentloaded" });
    await page.waitForFunction(() =>
      typeof document.querySelector("#usb-hybrid-observation-file")?.onchange === "function");

    const field = name => page.locator("#usb-hybrid-observation-" + name);
    const file = (name, contents) => ({ name, mimeType: "text/plain", buffer: Buffer.from(contents) });
    const load = async (name, contents, epochs = 6) => {
      await field("file").setInputFiles(file(name, contents));
      await page.waitForFunction(count =>
        document.querySelector("#usb-hybrid-observation-status").textContent.includes(count + " 个历元"), epochs);
    };
    const downloadJson = async name => {
      const downloaded = page.waitForEvent("download");
      await field(name).evaluate(button => button.click());
      return JSON.parse(await fs.readFile(await (await downloaded).path(), "utf8"));
    };
    const solve = async () => {
      await field("solve").evaluate(button => button.click());
      await page.waitForFunction(() => !document.querySelector("#usb-hybrid-observation-report").hidden);
      return downloadJson("export");
    };

    await load("train.obs", observations(0));
    await field("navigation").setInputFiles(file("synthetic.nav", navigation));
    for (const [axis, value] of [["longitude", 0], ["latitude", 0], ["height", 140]]) {
      await page.locator("#usb-hybrid-reference-" + axis).evaluate((element, value) => {
        element.value = value;
        element.dispatchEvent(new Event("change"));
      }, value);
    }
    await field("weight-training").setInputFiles(file("training.json", JSON.stringify(settings)));
    const { code_weight_training: training, field_validation: noCadence } = await solve();
    assert.equal(training?.status, "available", JSON.stringify(training));
    const calibration = await downloadJson("export-weights");
    assert.equal(calibration.bins.length, 2);
    assert.equal(noCadence.availability.recorded_gap_count, null);
    const covariance = noCadence.static_covariance_audit;
    assert.equal(covariance.reference_scope, "nominal_surveyed_static_point_reference_covariance_unavailable");
    assert.equal(covariance.scored_epochs, 6);
    assert.equal(covariance.nominal_95_percent_threshold, 7.815);
    assert.equal(covariance.nominal_95_percent_coverage,
      covariance.inside_nominal_95_percent_ellipsoid / covariance.scored_epochs);
    assert.match(await field("validation-reference").textContent(), /静止参考的形式协方差 95% 椭球覆盖/);

    const minimumElevation = value => field("minimum-elevation").evaluate((input, value) => {
      input.value = value;
      input.dispatchEvent(new Event("change"));
    }, value);
    await minimumElevation("90");
    const screened = await solve();
    assert.equal(screened.available_epochs, 0);
    assert.equal(screened.field_validation.static_covariance_audit.nominal_95_percent_coverage, null);
    assert.equal(screened.epochs[0].position_ecef_m, null);
    assert.equal(screened.epochs[0].rank, 0);
    assert(screened.epochs[0].ranges.every(row =>
      !row.used && row.elevation_at_screen_deg < 90 && row.reason === "低于设定的最低卫星仰角"));
    await minimumElevation("");

    await load("holdout.obs", observations(5));
    await field("weight-training").setInputFiles([]);
    await field("weight-calibration").setInputFiles(file("gnss-code-weights.json", JSON.stringify(calibration)));
    await field("compare-weights").evaluate(box => {
      box.checked = true;
      box.dispatchEvent(new Event("change"));
    });
    const { code_weight_holdout: held } = await solve();
    assert.equal(held?.status, "available", JSON.stringify(held));
    assert.equal(held.common_epochs, 6);
    assert.equal(held.equal_weight_fixes, 6);
    assert.equal(held.calibrated_fixes, 6);
    assert.ok(held.calibrated_p95_m[2] < held.equal_weight_p95_m[2], JSON.stringify(held));

    await load("same.obs", observations(0));
    const { code_weight_holdout: same } = await solve();
    assert.equal(same.training_observation_sha256, same.evaluation_observation_sha256);
    assert.equal(same.status, "unavailable");
    assert.equal(same.calibrated_p95_m, null);

    await load("overlapping.obs", observations(0, "changes the file digest"));
    const { code_weight_holdout: overlapping } = await solve();
    assert.notEqual(overlapping.training_observation_sha256, overlapping.evaluation_observation_sha256);
    assert.equal(overlapping.status, "unavailable");
    assert.equal(overlapping.calibrated_p95_m, null);

    await field("compare-weights").evaluate(box => {
      box.checked = false;
      box.dispatchEvent(new Event("change"));
    });
    await field("weight-calibration").setInputFiles([]);
    for (const axis of ["longitude", "latitude", "height"]) {
      await page.locator("#usb-hybrid-reference-" + axis).evaluate(element => {
        element.value = "";
        element.dispatchEvent(new Event("change"));
      });
    }
    await field("navigation").setInputFiles(file("validation.nav", validationNavigation));
    const rtk = "% GPST x-ecef(m) y-ecef(m) z-ecef(m) Q ns\n"
      + [[0, 1], [1, 1], [3, 2], [9, 1]].map(([second, quality]) =>
        "2024/01/01 00:00:" + String(second).padStart(2, "0") + ".000 " + referenceXM + " 0 0 " + quality + " 12\n",
      ).join("");
    await field("rtk").setInputFiles(file("reference.pos", rtk));
    const startGpsS = week * 604800 + toe;
    const dryWeather = {
      source: "synthetic weather fixture", pressure_hpa: 980,
      available_gps_s: startGpsS - 60, valid_from_gps_s: startGpsS - 60, valid_until_gps_s: startGpsS + 20,
    };
    const setWeather = weather => field("weather").setInputFiles(file("weather.json", JSON.stringify([weather])));
    const fullWeather = { ...dryWeather, temperature_k: 287, vapor_pressure_hpa: 13 };
    await setWeather(fullWeather);
    await field("compare-atmosphere").evaluate(box => {
      box.checked = true;
      box.dispatchEvent(new Event("change"));
    });
    await load("coverage.obs", validationObservations(), 9);
    const coverage = await solve();
    const fieldReport = coverage.field_validation;
    assert.equal(fieldReport.availability.recorded_epochs, 9);
    assert.equal(fieldReport.availability.position_fixes, 3);
    assert.equal(fieldReport.availability.longest_failed_run_epochs, 2);
    assert.equal(fieldReport.availability.recorded_gap_count, 1);
    assert.equal(fieldReport.availability.longest_recorded_gap_s, 4);
    assert.equal(fieldReport.availability.longest_closed_no_fix_gap_s, 3);
    assert.equal(fieldReport.availability.unclosed_failed_runs, 3);
    assert.equal(fieldReport.matched_reference_epochs, 3);
    assert.equal(fieldReport.position_errors.epochs, 2);
    assert.equal(fieldReport.position_errors.p50_m.length, 3);
    assert.equal(fieldReport.position_errors.p95_m[2], coverage.reference_p95_3d_m);
    assert.equal(fieldReport.postfit_code_residual_bands[0].satellite_epochs, 3);
    assert.ok(coverage.velocity_epochs > 0);
    assert.equal(fieldReport.doppler_static_reference_speed_p95_m_s, null);
    assert.match(await field("validation-coverage").textContent(), /参考匹配 3 · 可评分 2.*闭合断解 3\.00 s/);
    const atmospheric = coverage.atmosphere_comparison;
    assert.equal(atmospheric.common_corrected_reference_epochs, 2, JSON.stringify(atmospheric));
    const both = atmospheric.runs.find(run => run.mode === "both");
    assert.equal(both.ionosphere_applied_satellite_epochs, 18);
    assert.equal(both.troposphere_applied_satellite_epochs, 18);
    assert.equal(both.wet_applied_satellite_epochs, 18);
    assert.equal(both.common_postfit_code_residual_bands[0].satellite_epochs, 2);
    assert.equal(both.common_position_errors.epochs, 2);
    assert.match(await field("atmosphere-runs").locator("tr", { hasText: "两项都开" }).textContent(), /3 \/ 18/);

    const navDigest = createHash("sha256").update(validationNavigation).digest("hex");
    const setNavReceipts = (sha256, available_gps_s) => field("navigation-receipts").setInputFiles(file("nav-receipts.json",
      JSON.stringify({ schema: "leopnt.rinex-navigation-receipts/v1", time_source: "diagnostic test schedule",
        diagnostic: true, files: [{ sha256, available_gps_s }] })));
    await setNavReceipts(navDigest, startGpsS - 120);
    const timedNav = await solve();
    assert.equal(timedNav.available_epochs, coverage.available_epochs);
    assert(timedNav.epochs[0].ranges.filter(range => range.used)
      .every(range => range.ephemeris_file_available_gps_s === startGpsS - 120));
    await setNavReceipts(navDigest, null);
    const unknownNav = await solve();
    assert.equal(unknownNav.navigation_receipts.excluded_files_without_receipt, 1);
    assert.equal(unknownNav.available_epochs, 0);
    assert.match(await field("solve-status").textContent(), /缺星历收件时刻 1 份/);
    await setNavReceipts("0".repeat(64), startGpsS - 120);
    await field("solve").evaluate(button => button.click());
    await page.waitForFunction(() => document.querySelector("#usb-hybrid-observation-solve-status").textContent
      .includes("SHA-256 与星历收件清单不一致"));
    await field("navigation-receipts").setInputFiles([]);

    await setWeather({ ...fullWeather, available_gps_s: fullWeather.valid_until_gps_s });
    const expiredWeather = await solve();
    assert.equal(expiredWeather.available_epochs, coverage.available_epochs);
    assert.equal(expiredWeather.troposphere.records_expired_at_arrival, 1);
    assert.equal(expiredWeather.troposphere.hydrostatic_epochs, 0);
    assert.equal(expiredWeather.troposphere.weather_selection_rejections["覆盖本历元的气象记录尚未到达"], 9);
    assert.match(await field("solve-status").textContent(), /气象未采用 9 个历元/);
    assert.match(await field("troposphere-status").textContent(), /气象记录尚未到达/);

    await setWeather(dryWeather);
    const dry = await solve();
    assert.equal(dry.troposphere.hydrostatic_epochs, 3);
    assert.equal(dry.troposphere.wet_epochs, 0);
    assert.equal(dry.troposphere.remaining_wet_bounded_epochs, 0);
    assert.match(dry.epochs[0].troposphere.remaining_wet_reason, /缺少湿天顶延迟/);
    await setWeather({ ...dryWeather, wet_zenith_delay_budget: {
      source: "synthetic independent wet bound", zenith_delay_m: [0.10, 0.20],
    } });
    const boundedWet = await solve();
    assert.equal(boundedWet.troposphere.hydrostatic_epochs, 3);
    assert.equal(boundedWet.troposphere.wet_epochs, 0);
    assert.equal(boundedWet.troposphere.remaining_wet_bounded_epochs, 3);
    assert.equal(boundedWet.epochs[0].troposphere.remaining_wet_bounded_satellites, 6);
    assert.equal(boundedWet.epochs[0].troposphere.remaining_wet_reason, null);
    const wetRange = boundedWet.epochs[0].ranges[0].tropospheric_delay;
    assert.equal(wetRange.wet_m, null);
    assert.ok(wetRange.hydrostatic_m > 0);
    assert.ok(wetRange.remaining_wet_delay_m[0] > 0.10);
    assert.equal(wetRange.remaining_wet_delay_m[1], 2 * wetRange.remaining_wet_delay_m[0]);
    assert.deepEqual(boundedWet.epochs.map(epoch => epoch.position_ecef_m), dry.epochs.map(epoch => epoch.position_ecef_m));
    assert.match(await field("troposphere-status").textContent(), /湿项 0 星 · 剩余湿延迟有界 6 星/);
    await setWeather(fullWeather);
    const setMapping = value => field("troposphere-mapping").evaluate((select, value) => {
      select.value = value;
      select.dispatchEvent(new Event("change"));
    }, value);
    await setMapping("chao");
    const chao = await solve();
    assert.equal(chao.troposphere.model, "saastamoinen_chao");
    assert.equal(chao.troposphere.hydrostatic_epochs, coverage.troposphere.hydrostatic_epochs);
    assert.equal(chao.troposphere.wet_epochs, coverage.troposphere.wet_epochs);
    assert.equal(chao.epochs[0].troposphere.mapping, "chao");
    assert.match(await field("troposphere-status").textContent(), /Chao 干湿映射/);
    const mapped = chao.epochs[0].ranges[0].tropospheric_delay;
    const baselineDelay = coverage.epochs[0].ranges[0].tropospheric_delay;
    assert.ok(mapped.hydrostatic_m > 0 && mapped.wet_m > 0);
    assert.notEqual(mapped.hydrostatic_m, baselineDelay.hydrostatic_m);
    assert.notEqual(mapped.wet_m, baselineDelay.wet_m);
    assert.deepEqual(chao.atmosphere_comparison.runs[0], atmospheric.runs[0]);
    await setMapping("");

    const rtkSha256 = createHash("sha256").update(rtk).digest("hex");
    assert.equal(fieldReport.reference_binding.sha256, rtkSha256);
    assert.match(await field("validation-reference-digest").textContent(), new RegExp(rtkSha256));
    const budget = {
      schema: "leopnt.gnss-reference-budget/v1",
      source: "synthetic independent reference budget fixture",
      coordinate_frame: "aligned test ECEF",
      antenna_reference_point: "same test phase center",
      reference: { kind: "rtk_fixed_gpst_ecef", sha256: rtkSha256 },
      position: { source: "test survey", horizontal_m: 0.3, up_m: 0.4 },
      frame_alignment: { source: "test frame tie", horizontal_m: 0.03, up_m: 0.04 },
      antenna_alignment: { source: "same synthetic point", horizontal_m: 0, up_m: 0 },
      clock_alignment: {
        source: "test time alignment", relative_clock_bound_ms: 25,
        reference_speed_bound_m_s: 4, speed_bound_source: "bounded synthetic trajectory",
      },
      shared_inputs: { raw_observations: false, reference_station: false, time_source: true },
    };
    await field("reference-budget").setInputFiles(file("reference-budget.json", JSON.stringify(budget)));
    const withBudget = await solve();
    const budgetReport = withBudget.field_validation.reference_budget;
    assert.equal(budgetReport.status, "available", JSON.stringify(budgetReport));
    assert.equal(budgetReport.reference_binding_matches, true);
    assert.equal(budgetReport.dependence, "declared_shared");
    for (const [index, expected] of [0.43, 0.54, 0.65].entries()) {
      assert.ok(Math.abs(budgetReport.combined_position_upper_bounds_m[index] - expected) < 1e-12);
    }
    assert.ok(Math.abs(budgetReport.position_error_intervals.p95_m.upper_m[2]
      - withBudget.reference_p95_3d_m - 0.65) < 1e-12);
    const [boundedBase, , , boundedBoth] = withBudget.atmosphere_comparison.runs;
    assert.ok(Math.abs(boundedBoth.p95_gain_vs_baseline.lower_m[2]
      - (boundedBase.common_position_intervals.p95_m.lower_m[2]
        - boundedBoth.common_position_intervals.p95_m.upper_m[2])) < 1e-12);
    assert.match(await field("validation-reference-budget").textContent(), /声明有共享来源.*P50.*P95/);
    assert.equal(await field("atmosphere-gain-header").evaluate(element => element.hidden), false);

    const snapshot = await downloadJson("acceptance-inputs");
    const sha256 = value => createHash("sha256").update(value).digest("hex");
    const wasm = await fs.readFile(require("node:path").join(__dirname, "../web/reports/browser-receiver.wasm"));
    assert.equal(snapshot.identity.runtime_wasm_sha256, sha256(wasm));
    assert.equal(snapshot.identity.observation_sha256, sha256(validationObservations()));
    assert.equal(snapshot.settings.observation, undefined);
    const plan = {
      schema: "leopnt.gnss-acceptance-plan/v1",
      scenario: "合成覆盖回归",
      inputs: snapshot.identity,
      limits: {
        minimum_fix_fraction: 0.3,
        minimum_scored_reference_fraction: 0.2,
        minimum_scored_epochs: 2,
        maximum_position_p95_m: [100, 100, 100],
      },
    };
    const recordPlan = async (agreement, recorded = JSON.stringify(agreement)) => {
      await field("acceptance-plan").setInputFiles(file("acceptance.json", JSON.stringify(agreement)));
      await field("acceptance-digest").evaluate((input, value) => { input.value = value; }, sha256(recorded));
      await field("acceptance-source").evaluate(input => { input.value = "synthetic prior record"; });
    };
    await recordPlan(plan);
    const accepted = (await solve()).acceptance;
    assert.equal(accepted.status, "criteria_met", JSON.stringify(accepted));
    assert.equal(accepted.plan_digest_matches, true);
    assert.equal(accepted.record_timestamp_verified, false);
    assert.equal(accepted.coverage_basis, "recorded_epochs");
    assert.equal(accepted.criteria.length, 6);
    assert.equal(accepted.criteria.find(item => item.metric === "spatial_p95_m").upper,
      budgetReport.position_error_intervals.p95_m.upper_m[2]);
    assert.match(await field("acceptance-status").textContent(), /满足指标门槛.*合成覆盖回归/);

    const withLimits = limits => ({ ...plan, limits: { ...plan.limits, ...limits } });
    await recordPlan(withLimits({ minimum_scored_epochs: 3 }), JSON.stringify(plan));
    const edited = (await solve()).acceptance;
    assert.equal(edited.status, "unavailable");
    assert.equal(edited.plan_digest_matches, false);
    await recordPlan(withLimits({ minimum_scored_epochs: 3 }));
    assert.equal((await solve()).acceptance.status, "insufficient_coverage");

    await recordPlan(withLimits({ maximum_position_p95_m: [100, 100, withBudget.reference_p95_3d_m] }));
    const overlappingError = (await solve()).acceptance;
    assert.equal(overlappingError.status, "indeterminate");
    assert.equal(overlappingError.criteria.find(item => item.metric === "spatial_p95_m").status, "undetermined");

    await recordPlan(withLimits({ maximum_no_fix_gap_s: 10 }));
    const incompleteGap = (await solve()).acceptance;
    assert.equal(incompleteGap.status, "indeterminate", JSON.stringify(incompleteGap));
    assert.deepEqual(incompleteGap.criteria.at(-1), {
      metric: "longest_no_fix_gap_s", comparison: "at_most", limit: 10,
      lower: 3, upper: null, status: "undetermined",
    });
    await recordPlan(withLimits({ maximum_no_fix_gap_s: 2 }));
    assert.equal((await solve()).acceptance.status, "criteria_not_met");

    await recordPlan(plan);
    const flipIonosphere = () => field("ionosphere").evaluate(input => {
      input.checked = !input.checked;
      input.dispatchEvent(new Event("change"));
    });
    await flipIonosphere();
    const alteredRun = (await solve()).acceptance;
    assert.equal(alteredRun.status, "unavailable");
    assert.deepEqual(alteredRun.differing_inputs, ["settings_sha256"]);
    assert.deepEqual(alteredRun.criteria, []);
    assert.match(await field("acceptance-status").textContent(), /差异项为解算设置/);
    await flipIonosphere();

    const scheduledPlan = {
      ...plan,
      schema: "leopnt.gnss-acceptance-plan/v2",
      schedule: {
        first_gps_seconds: startGpsS - 2, first_gps_picoseconds: 0,
        interval_picoseconds: 1e12, epoch_count: 16, tolerance_picoseconds: 0,
      },
    };
    await recordPlan(scheduledPlan);
    const scheduled = (await solve()).acceptance;
    assert.equal(scheduled.status, "insufficient_coverage", JSON.stringify(scheduled));
    assert.equal(scheduled.coverage_basis, "scheduled_epochs");
    assert.equal(scheduled.scheduled_coverage.unique_observation_slots, 9);
    assert.equal(scheduled.scheduled_coverage.empty_observation_slots, 7);
    assert.equal(scheduled.scheduled_coverage.fix_fraction, 3 / 16);
    assert.equal(scheduled.scheduled_coverage.scored_reference_fraction, 2 / 16);
    assert.equal(scheduled.scheduled_coverage.longest_unserved_run_epochs, 5);
    assert.match(await field("acceptance-coverage").textContent(), /计划 16 历元.*无匹配记录 7/);

    const scheduledLimits = {
      ...plan.limits, minimum_fix_fraction: 0.18, minimum_scored_reference_fraction: 0.125,
      maximum_no_fix_gap_s: 4,
    };
    await recordPlan({ ...scheduledPlan, limits: scheduledLimits });
    const scheduledGap = (await solve()).acceptance;
    assert.equal(scheduledGap.status, "criteria_not_met");
    assert.deepEqual(scheduledGap.criteria.at(-1), {
      metric: "longest_unserved_schedule_s", comparison: "at_most", limit: 4,
      lower: 5, upper: 5, status: "not_met",
    });

    await recordPlan({
      ...scheduledPlan, schedule: { ...scheduledPlan.schedule, first_gps_seconds: startGpsS, epoch_count: 3 },
      limits: { ...scheduledLimits, minimum_scored_epochs: 1 },
    });
    const plannedSubset = (await solve()).acceptance;
    assert.equal(plannedSubset.status, "criteria_met", JSON.stringify(plannedSubset));
    assert.equal(plannedSubset.scheduled_coverage.observations_outside_schedule, 6);
    assert.equal(plannedSubset.scheduled_coverage.position_errors.epochs, 1);
    assert.equal(plannedSubset.scheduled_coverage.position_errors.p95_m[2], withBudget.epochs[0].reference_error.spatial_m);
    await field("acceptance-plan").setInputFiles([]);

    const broadBudget = { ...budget, position: { ...budget.position, horizontal_m: 50, up_m: 50 } };
    await field("reference-budget").setInputFiles(file("broad-budget.json", JSON.stringify(broadBudget)));
    const wideComparison = (await solve()).atmosphere_comparison;
    const wideGain = wideComparison.runs.find(run => run.mode === "both").p95_gain_vs_baseline;
    assert.equal(wideGain.conclusion[2], "unresolved_within_bound");
    assert.ok(wideGain.lower_m[2] < 0 && wideGain.upper_m[2] > 0);
    assert.match(await field("atmosphere-runs").locator("tr", { hasText: "两项都开" }).textContent(),
      /预算内无法判定/);
    t.diagnostic("Combined reference bounds (m) " + budgetReport.combined_position_upper_bounds_m
      .map(value => value.toFixed(3)).join(", ") + ".");
    t.diagnostic("Broad-budget, paired 3D P95 gain (m) " + wideGain.lower_m[2].toFixed(3)
      + " to " + wideGain.upper_m[2].toFixed(3) + "; " + wideGain.conclusion[2] + ".");

    await field("compare-atmosphere").evaluate(box => {
      box.checked = false;
      box.dispatchEvent(new Event("change"));
    });
    await field("rtk").setInputFiles([]);
    for (const [axis, value] of [["longitude", 0], ["latitude", 0], ["height", 140]]) {
      await page.locator("#usb-hybrid-reference-" + axis).evaluate((element, value) => {
        element.value = value;
        element.dispatchEvent(new Event("change"));
      }, value);
    }
    const fixedSite = (await solve()).field_validation;
    assert.equal(fixedSite.reference_source, "surveyed_static");
    assert.equal(fixedSite.doppler_static_reference_epochs, 3);
    assert.ok(Number.isFinite(fixedSite.doppler_static_reference_speed_p95_m_s));
    assert.equal(fixedSite.reference_budget.reference_binding_matches, false);
    assert.equal(fixedSite.reference_budget.position_error_intervals, null);
    assert.match(await field("validation-velocity").textContent(), /静止参考多普勒速度 P95/);

    for (const axis of ["longitude", "latitude", "height"]) {
      await page.locator("#usb-hybrid-reference-" + axis).evaluate(element => {
        element.value = "";
        element.dispatchEvent(new Event("change"));
      });
    }
    for (const [name, checked] of [["ionosphere", false], ["bds-ionosphere", false], ["doppler-atmosphere", true]]) {
      await field(name).evaluate((box, checked) => {
        box.checked = checked;
        box.dispatchEvent(new Event("change"));
      }, checked);
    }
    await field("reference-budget").setInputFiles([]);
    const weatherForVelocity = { source: "synthetic station weather", pressure_hpa: 980,
      available_gps_s: startGpsS - 60, valid_from_gps_s: startGpsS - 60, valid_until_gps_s: startGpsS + 20 };
    await field("weather").setInputFiles(file("doppler-weather.json", JSON.stringify([weatherForVelocity])));
    const velocityReference = {
      metadata: {
        schema: "leopnt.gnss-velocity-reference/v1", source: "synthetic radial trajectory",
        coordinate_frame: "WGS84_ECEF", reference_point: "rinex_antenna_phase_centre",
        reference_point_alignment_source: "synthetic common antenna point", time_alignment_source: "synthetic GPST",
        shares_raw_observations: false,
        error_bound: { source: "analytical reference fixture", spatial_upper_m_s: 0.00001 },
      },
      epochs: Array.from({ length: 6 }, (_, second) => ({
        gps_seconds: startGpsS + second, gps_picoseconds: second === 5 ? 1 : 0,
        position_ecef_m: [syntheticVelocityX(second), 0, 0], velocity_ecef_m_s: [syntheticRadialSpeedMps, 0, 0],
      })),
    };
    const velocityText = JSON.stringify(velocityReference);
    await field("velocity-reference").setInputFiles(file("velocity.json", velocityText));
    await load("dynamic-doppler.obs", dynamicDopplerObservations());
    const dynamic = await solve();
    const assessment = dynamic.field_validation.doppler_dynamic_reference;
    assert.equal(assessment.status, "available", JSON.stringify(assessment));
    assert.equal(assessment.coverage.matched_reference_epochs, 5);
    assert.equal(assessment.coverage.scored_velocity_epochs, 5);
    assert.equal(dynamic.epochs[5].doppler_reference, undefined);
    const velocitySnapshot = await downloadJson("acceptance-inputs");
    assert.equal(velocitySnapshot.identity.velocity_reference_sha256, sha256(velocityText));
    assert.equal(velocitySnapshot.settings.velocity_reference, undefined);
    const paired = assessment.atmosphere_comparison;
    assert.equal(paired.paired_epochs, 4);
    assert.equal(dynamic.doppler_atmosphere.assessed_epochs, 6);
    assert.equal(dynamic.doppler_atmosphere.epoch_status_counts.no_previous_epoch, 1);
    assert.equal(dynamic.doppler_atmosphere.applied_velocity_epochs, 5);
    assert.equal(dynamic.doppler_atmosphere.static_reference, undefined);
    assert.ok(paired.epochs_with_all_used_rates_corrected > 0);
    assert.equal(paired.spatial_p95_gain_interval.status, "improvement_exceeds_reference_bound", JSON.stringify(paired));
    assert.match(await field("validation-velocity").textContent(), /独立速度评分 5.*大气变化率同批 4/);

    const leverVelocity = structuredClone(velocityReference);
    const turnRate = Math.PI / 2;
    leverVelocity.metadata.antenna_lever_arm = {
      source: "synthetic attachment survey",
      source_reference_point: "synthetic IMU centre",
      source_to_antenna_frd_m: [1, 0, 0],
    };
    const [beforeTurn, afterTurn, missingTurnRate] = leverVelocity.epochs;
    beforeTurn.position_ecef_m[0] -= 1;
    beforeTurn.velocity_ecef_m_s[1] -= turnRate;
    beforeTurn.body_state = { frd_to_ecef_quaternion_wxyz: [1, 0, 0, 0],
      angular_velocity_relative_to_ecef_frd_rad_s: [0, 0, turnRate] };
    afterTurn.position_ecef_m[1] -= 1;
    afterTurn.velocity_ecef_m_s[0] += turnRate;
    afterTurn.body_state = { frd_to_ecef_quaternion_wxyz: [Math.SQRT1_2, 0, 0, Math.SQRT1_2],
      angular_velocity_relative_to_ecef_frd_rad_s: [0, 0, turnRate] };
    missingTurnRate.body_state = { frd_to_ecef_quaternion_wxyz: [0, 0, 0, 1] };
    await field("velocity-reference").setInputFiles(file("rigid-velocity.json", JSON.stringify(leverVelocity)));
    const rigidVelocity = await solve();
    assert.equal(rigidVelocity.field_validation.doppler_dynamic_reference.coverage.scored_velocity_epochs, 2);
    assert.equal(rigidVelocity.field_validation.doppler_dynamic_reference.coverage.reference_samples_without_antenna_alignment, 4);
    for (const [index, row] of rigidVelocity.epochs.slice(0, 2).entries()) {
      const reference = row.doppler_reference;
      assert(Math.hypot(...reference.reference_velocity_ecef_m_s.map((value, axis) =>
        value - velocityReference.epochs[index].velocity_ecef_m_s[axis])) < 1e-12);
      assert(Math.hypot(...reference.reference_position_ecef_m.map((value, axis) =>
        value - velocityReference.epochs[index].position_ecef_m[axis])) < 1e-9);
    }
    assert.equal(rigidVelocity.epochs[2].doppler_reference, undefined);
    assert.deepEqual(rigidVelocity.epochs.map(epoch => epoch.velocity), dynamic.epochs.map(epoch => epoch.velocity));
    assert((await field("validation-velocity").textContent()).includes("速度参考杆臂对齐缺失 4 个"));

    const boundedVelocity = structuredClone(velocityReference);
    const separation = 20_000_000_000;
    boundedVelocity.epochs[5].gps_picoseconds = separation;
    boundedVelocity.epochs[5].position_ecef_m[0] = syntheticVelocityX(5.02);
    boundedVelocity.metadata.timing_budget = {
      pairing_tolerance_picoseconds: separation,
      relative_clock_bound_picoseconds: 5_000_000_000,
      relative_clock_bound_source: "synthetic GPST synchronization",
      reference_acceleration_bound_m_s2: 1,
      acceleration_bound_source: "synthetic reference acceleration bound",
    };
    await field("velocity-reference").setInputFiles(file("bounded-velocity.json", JSON.stringify(boundedVelocity)));
    const bounded = await solve();
    const boundedScore = bounded.field_validation.doppler_dynamic_reference;
    assert.equal(boundedScore.coverage.scored_velocity_epochs, 6);
    assert.equal(boundedScore.atmosphere_comparison.paired_epochs, 5);
    assert.equal(boundedScore.trajectory_pairing.nonexact_matches, 1);
    assert.equal(bounded.epochs[5].doppler_reference.reference_sample_epoch.absolute_separation_picoseconds, separation);
    const timing = boundedScore.applied_timing_budget;
    assert(Math.abs(timing.added_speed_bound_m_s - 0.025) < 1e-12);
    assert(Math.abs(timing.combined_spatial_speed_bound_m_s - 0.02501) < 1e-12);
    assert.equal(boundedScore.atmosphere_comparison.spatial_p95_gain_interval.status, "unresolved_within_reference_bound");
    assert.deepEqual(bounded.epochs.map(epoch => [epoch.position_ecef_m, epoch.velocity]),
      dynamic.epochs.map(epoch => [epoch.position_ecef_m, epoch.velocity]));
    assert.match(await field("validation-velocity").textContent(), /速度参考容差配对 1 个.*三维速度 P95 范围/);

    const competing = { ...boundedVelocity, epochs: [...boundedVelocity.epochs, {
      ...boundedVelocity.epochs[5], gps_picoseconds: 10_000_000_000,
      position_ecef_m: [syntheticVelocityX(5.01), 0, 0],
    }] };
    await field("velocity-reference").setInputFiles(file("ambiguous-velocity.json", JSON.stringify(competing)));
    const ambiguous = await solve();
    const ambiguousScore = ambiguous.field_validation.doppler_dynamic_reference;
    assert.equal(ambiguousScore.trajectory_pairing.ambiguous_observation_epochs, 1);
    assert.equal(ambiguousScore.coverage.scored_velocity_epochs, 5);
    assert.equal(ambiguous.epochs[5].doppler_reference, undefined);
    await field("velocity-reference").setInputFiles(file("velocity.json", velocityText));

    const productChange = [
      { ...weatherForVelocity, valid_until_gps_s: startGpsS + 3 },
      { ...weatherForVelocity, valid_from_gps_s: startGpsS + 3 },
    ];
    await field("weather").setInputFiles(file("switch-weather.json", JSON.stringify(productChange)));
    const switched = await solve();
    assert.equal(switched.field_validation.doppler_dynamic_reference.atmosphere_comparison.paired_epochs, 3);
    assert.equal(switched.epochs[3].doppler_reference.corrected_rate_satellites, null);
    assert.ok(switched.epochs[3].ranges.every(range => range.atmospheric_range_rate_m_s === null));
    assert.equal(switched.epochs[3].doppler_atmosphere.status, "weather_product_change");

    await field("weather").setInputFiles(file("doppler-weather.json", JSON.stringify([weatherForVelocity])));
    await load("cadence-unavailable.obs", dynamicDopplerObservations(true, false));
    const noCadenceReport = await solve();
    const noDopplerCadence = noCadenceReport.field_validation.doppler_dynamic_reference;
    assert.equal(noDopplerCadence.coverage.scored_velocity_epochs, 5);
    assert.equal(noDopplerCadence.atmosphere_comparison.paired_epochs, 0);
    assert.equal(noDopplerCadence.atmosphere_comparison.spatial_p95_gain_m_s, null);
    assert.equal(noCadenceReport.doppler_atmosphere.epoch_status_counts.missing_nominal_interval, 5);
    assert.equal(noCadenceReport.doppler_atmosphere.applied_velocity_epochs, 0);
    assert.match(await field("validation-velocity").textContent(), /大气变化率实际应用 0 \/ 6.*缺 RINEX 标称采样间隔 5/);

    const archiveName = "ABCD00USA_S_20240010000_15M_01S_GO.rnx";
    const archiveDoppler = dynamicDopplerObservations(true, false).replace(
      header("", "END OF HEADER"), header("ABCD00USA", "MARKER NAME") + header("", "END OF HEADER"));
    await load(archiveName, archiveDoppler);
    const archiveReport = await solve();
    assert.equal(archiveReport.rinex_archive_cadence.matching_single_intervals, 5);
    assert.deepEqual(archiveReport.doppler_atmosphere, dynamic.doppler_atmosphere);
    assert.deepEqual(archiveReport.field_validation.doppler_dynamic_reference, assessment);
    assert.match(await field("solve-status").textContent(), /档案采样间隔核实 1 s/);

    await load(archiveName, archiveDoppler.replace(header("     1", "RCV CLOCK OFFS APPL"), ""));
    const missingClock = await solve();
    assert.equal(missingClock.rinex_archive_cadence.interval_s, 1);
    assert.equal(missingClock.doppler_atmosphere.epoch_status_counts.missing_receiver_clock, 5);
    assert.equal(missingClock.doppler_atmosphere.applied_velocity_epochs, 0);

    await load("doppler-without-neutral-rate.obs", dynamicDopplerObservations(false));
    const noBenefit = (await solve()).field_validation.doppler_dynamic_reference.atmosphere_comparison;
    assert.equal(noBenefit.spatial_p95_gain_interval.status, "degradation_exceeds_reference_bound", JSON.stringify(noBenefit));
    t.diagnostic("Dynamic Doppler common-epoch 3D P95 with injected neutral rate, before and after in m/s "
      + paired.before.p95_m_s[2] + " / " + paired.after.p95_m_s[2] + ".");
    t.diagnostic("Dynamic Doppler common-epoch 3D P95 without injected neutral rate, before and after in m/s "
      + noBenefit.before.p95_m_s[2] + " / " + noBenefit.after.p95_m_s[2] + ".");

    await field("velocity-reference").setInputFiles(file("shared-velocity.json", JSON.stringify({ ...velocityReference,
      metadata: { ...velocityReference.metadata, shares_raw_observations: true },
    })));
    const shared = await solve();
    assert.ok(shared.velocity_epochs > 0);
    assert.equal(shared.field_validation.doppler_dynamic_reference.status, "unavailable");
    assert.equal(shared.field_validation.doppler_dynamic_reference.errors, null);
    assert.equal(shared.epochs[0].doppler_reference, undefined);

    await field("velocity-reference").setInputFiles([]);
    for (const [axis, value] of [["longitude", 0], ["latitude", 0], ["height", 140]]) {
      await page.locator("#usb-hybrid-reference-" + axis).evaluate((element, value) => {
        element.value = value;
        element.dispatchEvent(new Event("change"));
      }, value);
    }
    await load("static-doppler-with-neutral-rate.obs", dynamicDopplerObservations(true, true, 0));
    const staticDoppler = await solve();
    assert.equal(staticDoppler.doppler_atmosphere.static_reference.paired_epochs, 5);
    assert.ok(Number.isFinite(staticDoppler.doppler_atmosphere.static_reference.speed_p95_after_m_s));
    assert.match(await field("validation-velocity").textContent(), /静止参考同批 5 历元/);

    await load("one-biased-doppler.obs", dynamicDopplerObservations(true, true, 0,
      { second: 3, satellite: 13, rateMps: 12 }));
    const contaminated = await solve();
    assert(contaminated.epochs[3].velocity.speed_m_s > 1);
    await field("doppler-limit").evaluate(input => {
      input.value = "0.03";
      input.dispatchEvent(new Event("change"));
    });
    const screenedRates = await solve();
    assert.equal(screenedRates.doppler_residual_screen.epoch_status_counts.excluded, 1);
    assert.equal(screenedRates.epochs[3].velocity.residual_check.excluded_satellite, "G13");
    assert(screenedRates.epochs[3].velocity.speed_m_s < 0.02);
    assert.equal(screenedRates.epochs[3].ranges.find(range => range.id === "G13").doppler_used, false);
    assert.deepEqual(screenedRates.epochs.map(row => row.position_ecef_m),
      contaminated.epochs.map(row => row.position_ecef_m));
    assert((await field("validation-velocity").textContent()).includes("隔离 1 历元"));
    await field("doppler-limit").evaluate(input => {
      input.value = "";
      input.dispatchEvent(new Event("change"));
    });
    const cn0Toggle = checked => field("compare-doppler-cn0").evaluate((input, value) => {
      input.checked = value;
      input.dispatchEvent(new Event("change"));
    }, checked);
    await cn0Toggle(true);
    const noCn0 = await solve();
    assert.equal(noCn0.doppler_cn0_comparison.epoch_status_counts.missing_declared_cn0, 6);
    assert.equal(noCn0.doppler_cn0_comparison.scored_epochs, 0);
    const withCn0 = dynamicDopplerObservations(true, true, 0, { second: 3, satellite: 13, rateMps: 12 })
      .replace(header("G    2 C1C D1C", "SYS / # / OBS TYPES"),
        header("G    3 C1C D1C S1C", "SYS / # / OBS TYPES") + header("DBHZ", "SIGNAL STRENGTH UNIT"))
      .split("\n").map(line => /^G\d\d/.test(line)
        ? line + (line.startsWith("G13") ? "30.000" : line.startsWith("G18") ? "38.000" : "45.000").padStart(14) + "  "
        : line).join("\n");
    await load("cn0-weighted-doppler.obs", withCn0);
    const cn0 = await solve();
    assert.equal(cn0.doppler_cn0_comparison.scored_epochs, 6);
    const impulseEpoch = cn0.epochs[3];
    const weighted = impulseEpoch.doppler_cn0;
    assert.equal(weighted.status, "available");
    assert.deepEqual(weighted.weighted.used_counts, impulseEpoch.velocity.used_counts);
    assert(weighted.weighted.speed_m_s < 0.75 * impulseEpoch.velocity.speed_m_s);
    const weights = Object.fromEntries(weighted.satellites.map(row => [row.satellite, row.relative_weight]));
    assert(Math.abs(weights.G03 / weights.G13 - 10) < 1e-12);
    assert.match(await field("validation-velocity").textContent(), /载噪比加权出解 6 历元/);
    await cn0Toggle(false);
    const equalCn0 = await solve();
    assert.deepEqual(cn0.epochs.map(row => [row.position_ecef_m, row.velocity]),
      equalCn0.epochs.map(row => [row.position_ecef_m, row.velocity]));
    const applyCn0 = checked => field("apply-doppler-cn0").evaluate((input, value) => {
      input.checked = value;
      input.dispatchEvent(new Event("change"));
    }, checked);
    const setRateLimit = value => field("doppler-limit").evaluate((input, value) => {
      input.value = value;
      input.dispatchEvent(new Event("change"));
    }, value);
    await applyCn0(true);
    const published = await solve();
    assert.equal(published.doppler_cn0_comparison.primary_selection_counts.applied, 6);
    assert.deepEqual(published.doppler_cn0_comparison.p95_3d_m_s, cn0.doppler_cn0_comparison.p95_3d_m_s);
    assert.deepEqual(published.epochs[3].velocity.ecef_m_s, weighted.weighted.ecef_m_s);
    assert.equal(published.epochs[3].velocity.uses_cn0_weights, true);
    assert.match(await field("validation-velocity").textContent(), /主测速采用载噪比权重 6 历元/);

    const rawSigma = fit => fit.range_rate_residual_rms_m_s
      * Math.sqrt(fit.used_counts.reduce((a, b) => a + b, 0) / fit.residual_degrees_of_freedom);
    const midpoint = (rawSigma(impulseEpoch.velocity) + rawSigma(weighted.weighted)) / 2;
    await setRateLimit(String(midpoint));
    const retained = await solve();
    assert.equal(retained.epochs[3].doppler_cn0.primary_selection.status, "weighted_residual_exceeds_limit");
    assert.deepEqual(retained.epochs[3].velocity.ecef_m_s, impulseEpoch.velocity.ecef_m_s);
    assert.equal(retained.epochs[3].velocity.residual_check.status, "consistent");
    assert.equal(retained.epochs[3].velocity.uses_cn0_weights, undefined);

    await setRateLimit("0.03");
    const isolatedAndWeighted = (await solve()).epochs[3];
    assert.equal(isolatedAndWeighted.velocity.uses_cn0_weights, true);
    assert.equal(isolatedAndWeighted.velocity.residual_check.excluded_satellite, "G13");
    assert(Math.abs(isolatedAndWeighted.velocity.residual_check.excluded_prediction_error_m_s) > 0.03);
    assert.equal(isolatedAndWeighted.ranges.find(range => range.id === "G13").doppler_used, false);
    await setRateLimit("");
    await load("doppler-without-strength.obs", dynamicDopplerObservations(true, true, 0,
      { second: 3, satellite: 13, rateMps: 12 }));
    const noWeight = await solve();
    assert.equal(noWeight.doppler_cn0_comparison.primary_selection_counts.missing_declared_cn0, 6);
    assert.deepEqual(noWeight.epochs.map(row => row.velocity), contaminated.epochs.map(row => row.velocity));
    await applyCn0(false);

    const iqFixture = {
      schema: "leopnt.gnss-iq-atmosphere/v1", source: "synthetic browser IQ",
      valid_from_elapsed_s: 0, valid_until_elapsed_s: 1,
      links: { G03: { ionosphere: { delay_at_start_m: 4, rate_m_s: 0 } } },
    };
    await page.locator("#usb-hybrid-file").setInputFiles(file("iq-test.nav", validationNavigation));
    await page.locator("#usb-hybrid-iq-atmosphere-inject").setInputFiles(file("iq-atmosphere.json", JSON.stringify(iqFixture)));
    await page.locator("#usb-hybrid-iq-atmosphere-gps").evaluate(input => { input.checked = true; });
    const sky = satellites.map(([id, node, phase]) => {
      const point = referencePath(node, phase, 0);
      return { system: "GPS", id, elevation_deg: point.elevationDeg, azimuth_deg: point.azimuthDeg, cn0_db_hz: 45 };
    });
    await page.evaluate(async ({ sky, referenceXM }) => {
      const view = await import("/reports/gnss-broadcast-view.mjs?atmosphere=1&weights=1&dual-code=7&rinex-validation=5&iq-atmosphere=1");
      window.gnssIqTestLog = [];
      window.gnssIqTest = view.gnssBroadcastView(async () => ({
        fix: { utc: "2023-12-31T23:59:42Z", longitude_deg: 0, latitude_deg: 0, ellipsoid_m: 140 },
        satellites: sky, ecef: [referenceXM, 0, 0],
      }), () => null, () => {}, entry => window.gnssIqTestLog.push(entry));
      await window.gnssIqTest.start(2, { position: [0, 0, 0] }, true, 0, {});
      window.gnssIqTest.update(0, () => ({ position: [0, 0, 0] }),
        () => ({ mount: {}, ageMs: 0 }), () => sky.map(sat => "G" + String(sat.id).padStart(2, "0")), performance.now());
    }, { sky, referenceXM });
    await page.waitForFunction(() => window.gnssIqTestLog.some(entry => entry.event === "epoch"));
    const iqLog = await page.evaluate(() => window.gnssIqTestLog.find(entry => entry.event === "epoch").details);
    assert.equal(iqLog.diagnostic_atmosphere_injection.source, iqFixture.source);
    assert.equal(iqLog.diagnostic_atmosphere_injection.links.find(link => link.id === "G03").delay.code_delay_m, 4);
    assert.ok(iqLog.diagnostic_atmosphere_corrections.some(row => row.delay?.ionospheric_delay_m > 0));
    await page.evaluate(() => window.gnssIqTest.stop());
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});

test("RINEX distinguishes a position fix, detection, and unique satellite exclusion", async t => {
  const browser = await chromium.launch({ executablePath: process.env.CHROME_BIN });
  try {
    const page = await browser.newPage({ acceptDownloads: true });
    const url = new URL("?view=flight&render=software", process.env.VIEWER_URL ?? "http://127.0.0.1:8769/");
    await page.route("**/*", route => new URL(route.request().url()).origin === url.origin
      ? route.continue() : route.abort());
    await page.goto(url.href, { waitUntil: "domcontentloaded" });
    await page.waitForFunction(() =>
      typeof document.querySelector("#usb-hybrid-observation-file")?.onchange === "function");
    const field = name => page.locator("#usb-hybrid-observation-" + name);
    const file = (name, contents) => ({ name, mimeType: "text/plain", buffer: Buffer.from(contents) });
    await field("navigation").setInputFiles(file("synthetic.nav", validationNavigation));
    await field("file").setInputFiles(file("synthetic-code-faults.obs", codeFaultObservations()));
    await page.waitForFunction(() =>
      document.querySelector("#usb-hybrid-observation-status").textContent.includes("6 个历元"));
    for (const [axis, value] of [["longitude", 0], ["latitude", 0], ["height", 140]]) {
      await page.locator("#usb-hybrid-reference-" + axis).evaluate((element, value) => {
        element.value = value;
        element.dispatchEvent(new Event("change"));
      }, value);
    }
    const solve = async () => {
      await field("solve").evaluate(button => button.click());
      await page.waitForFunction(() => !document.querySelector("#usb-hybrid-observation-report").hidden);
      const downloaded = page.waitForEvent("download");
      await field("export").evaluate(button => button.click());
      return JSON.parse(await fs.readFile(await (await downloaded).path(), "utf8"));
    };
    const baseline = await solve();
    assert.equal(baseline.code_quality, null);
    assert.equal(baseline.available_epochs, 5);
    await field("code-limit").evaluate(input => {
      input.value = "2";
      input.dispatchEvent(new Event("input"));
      input.dispatchEvent(new Event("change"));
    });
    const report = await solve();
    const { code_quality: quality, epochs } = report;
    assert.deepEqual(epochs.map(epoch => epoch.code_quality.status),
      ["unchecked", "consistent", "excluded", "withheld", "withheld", "no_position"], JSON.stringify(quality));
    assert.equal(quality.available_position_epochs, 3);
    assert.equal(quality.available_position_epochs, report.available_epochs);
    assert.equal(quality.no_baseline_position_epochs, 1);
    assert.equal(quality.unchecked_epochs, 1);
    assert.equal(quality.tested_epochs, 4);
    assert.equal(quality.detected_anomaly_epochs, 3);
    assert.equal(quality.excluded_epochs, 1);
    assert.deepEqual(quality.isolation_failures,
      { insufficient_redundancy: 1, ambiguous_candidates: 0, no_passing_candidate: 1 });
    assert.equal(epochs[0].code_quality.residual_test, null);
    assert.ok(epochs[0].position_ecef_m);
    assert.equal(epochs[1].code_quality.residual_test.anomaly_detected, false);
    assert.equal(epochs[2].code_quality.residual_test.limit, 2);
    assert.equal(epochs[2].code_quality.residual_test.scale, "meters");
    assert.ok(epochs[2].code_quality.residual_test.sigma > 2);
    assert.equal(epochs[2].code_quality.excluded_satellite, "G13");
    assert.equal(epochs[2].code_quality.isolation_failure, null);
    assert.equal(epochs[3].code_quality.isolation_failure, "insufficient_redundancy");
    assert.equal(epochs[4].code_quality.isolation_failure, "no_passing_candidate");
    assert.equal(epochs[3].position_ecef_m, null);
    assert.equal(epochs[4].position_ecef_m, null);
    assert.equal(epochs[5].code_quality.residual_test, null);
    assert.equal(quality.paired_reference_epochs, 3);
    assert.ok(quality.filtered_p95_3d_m < quality.baseline_p95_3d_m);
    assert.match(await field("solve-status").textContent(), /伪距检验 4 \/ 6 · 超限 3 · 唯一单星剔除 1/);
    await field("epoch").evaluate(input => {
      input.value = "4";
      input.dispatchEvent(new Event("input"));
    });
    assert.match(await field("code-quality").textContent(), /一条冗余观测.*自由度 1.*门限/);
    const setDoubleExclusion = checked => field("code-double-exclusion").evaluate((input, checked) => {
      input.checked = checked;
      input.dispatchEvent(new Event("change"));
    }, checked);
    await setDoubleExclusion(true);
    const tooFew = await solve();
    assert.equal(tooFew.epochs[4].position_ecef_m, null);
    assert.equal(tooFew.epochs[4].code_quality.isolation_failure, "insufficient_redundancy_for_pair");
    const extraSatellites = [[21, -0.60, -0.72], [23, 0.08, 0.96], [24, 0.42, -0.15]];
    await field("navigation").setInputFiles(file("synthetic-pair-faults.nav", validationNavigation + navRecords(extraSatellites)));
    await field("file").setInputFiles(file("synthetic-pair-faults.obs", codeFaultObservations(extraSatellites)));
    await page.waitForFunction(() =>
      document.querySelector("#usb-hybrid-observation-status").textContent.includes("6 个历元"));
    const doubleEnabled = await solve();
    const pairedEpoch = doubleEnabled.epochs[4];
    assert.equal(doubleEnabled.code_quality.double_excluded_epochs, 1);
    assert.equal(doubleEnabled.available_epochs, 4);
    assert.deepEqual(pairedEpoch.code_quality.excluded_satellites, ["G13", "G18"]);
    assert.equal(pairedEpoch.code_quality.excluded_satellite, null);
    assert.ok(pairedEpoch.residual_degrees_of_freedom > 0);
    assert.ok(pairedEpoch.reference_error.spatial_m < 0.01);
    assert.ok(pairedEpoch.ranges.filter(row => ["G13", "G18"].includes(row.id)).every(row => !row.used));
    assert.deepEqual(Object.keys(pairedEpoch.rinex_observations.epochs_by_satellite),
      ["G03","G07","G11","G15","G21","G23","G24"]);
    assert.match(await field("solve-status").textContent(), /唯一单星剔除 1 · 唯一双星剔除 1/);
    await setDoubleExclusion(false);
    const singleOnly = await solve();
    assert.equal(singleOnly.available_epochs, 3);
    assert.equal(singleOnly.epochs[4].position_ecef_m, null);
    await field("navigation").setInputFiles(file("synthetic.nav", validationNavigation));
    await field("file").setInputFiles(file("synthetic-code-faults.obs", codeFaultObservations()));
    await page.waitForFunction(() =>
      document.querySelector("#usb-hybrid-observation-status").textContent.includes("6 个历元"));
    for (const [name, value] of [["minimum-elevation", "90"], ["fallback-elevation", "0"]]) {
      await field(name).evaluate((input, value) => {
        input.value = value;
        input.dispatchEvent(new Event("change"));
      }, value);
    }
    const recovered = await solve();
    assert.equal(recovered.epochs[0].position_ecef_m, null);
    assert.equal(recovered.epochs[0].elevation_fallback.recovered, false);
    for (const epoch of recovered.epochs.slice(1, 3)) {
      assert.equal(epoch.elevation_fallback.minimum_elevation_deg, 0);
      assert.equal(epoch.elevation_fallback.recovered, true);
      assert(epoch.position_ecef_m && epoch.residual_degrees_of_freedom > 0);
    }
    assert.match(await field("solve-status").textContent(), /仰角回退恢复 2 \/ 5 个历元/);
    const unhealthySatellite = validationSatellites.filter(([prn]) => prn === 13);
    const withHealthNotice = validationNavigation + navRecords(unhealthySatellite, 63, toe - 60);
    await field("navigation").setInputFiles(file("synthetic-health-notice.nav", withHealthNotice));
    const withHealthExclusion = await solve();
    const [firstEpoch] = withHealthExclusion.epochs;
    const unhealthyRange = firstEpoch.ranges.find(range => range.id === "G13");
    assert.equal(firstEpoch.position_ecef_m, null);
    assert.equal(unhealthyRange.used, false);
    assert.equal(unhealthyRange.corrected_pseudorange_m, null);
    assert.deepEqual(unhealthyRange.broadcast_health_exclusion, {
      health_code: 63,
      transmission_gps_s: week * 604800 + toe - 60,
      file_available_gps_s: null,
    });
    await field("epoch").evaluate(input => {
      input.value = "1";
      input.dispatchEvent(new Event("input"));
    });
    assert.match(await field("ranges").locator("tr").filter({ hasText: "G13" }).textContent(),
      /广播报告该星不健康.*健康码 63/);
    const disagreeing = unhealthySatellite.map(([prn, node, phase]) => [prn, node + 0.1, phase]);
    const twoOrbits = validationNavigation + navRecords(disagreeing, 0, toe - 60);
    await field("navigation").setInputFiles(file("synthetic-same-toe.nav", twoOrbits));
    await field("same-toe-orbit-limit").evaluate(input => {
      input.value = "1000";
      input.dispatchEvent(new Event("change"));
    });
    const orbitChecked = await solve();
    const byTime = orbitChecked.epochs[0].ranges.find(range => range.id === "G13");
    assert.equal(byTime.used, false);
    assert.equal(byTime.corrected_pseudorange_m, null);
    assert.equal(byTime.broadcast_orbit_exclusion.limit_m, 1000);
    assert.ok(byTime.broadcast_orbit_exclusion.separation_m > 1e6);
    assert.match(await field("solve-status").textContent(), /同参考时刻星历超限 [1-6] 条/);
    await field("epoch").evaluate(input => {
      input.value = "1";
      input.dispatchEvent(new Event("input"));
    });
    assert.match(await field("ranges").locator("tr").filter({ hasText: "G13" }).textContent(),
      /两次广播星位超限.*星位差/);
    const early = validationNavigation + navRecords(unhealthySatellite, 0, toe - 60, toe - 60)
      + navRecords(disagreeing, 0, toe - 20, toe + 30);
    await field("navigation").setInputFiles(file("synthetic-preview-orbit.nav", early));
    await field("pre-toe-orbit-limit").evaluate(input => {
      input.value = "1000";
      input.dispatchEvent(new Event("change"));
    });
    const earlyChecked = await solve();
    const byTransition = earlyChecked.epochs[0].ranges.find(range => range.id === "G13");
    assert.equal(byTransition.used, false);
    assert.equal(byTransition.broadcast_orbit_exclusion.earlier_toe_gps_s, week * 604800 + toe - 60);
    assert.ok(byTransition.broadcast_orbit_exclusion.emission_gps_s < byTransition.broadcast_orbit_exclusion.toe_gps_s);
    assert.match(await field("solve-status").textContent(), /提前切换星历超限 [1-6] 条/);
    t.diagnostic(`Paired synthetic 3D P95: ${quality.baseline_p95_3d_m} → ${quality.filtered_p95_3d_m} m`);
  } finally {
    await browser.close();
  }
});

test("RINEX uses only independent and usable position reference epochs", async () => {
  const browser = await chromium.launch({ executablePath: process.env.CHROME_BIN });
  try {
    const page = await browser.newPage({ acceptDownloads: true });
    const url = new URL("?view=flight&render=software", process.env.VIEWER_URL ?? "http://127.0.0.1:8769/");
    await page.route("**/*", route => new URL(route.request().url()).origin === url.origin
      ? route.continue() : route.abort());
    await page.goto(url.href, { waitUntil: "domcontentloaded" });
    await page.waitForFunction(() =>
      typeof document.querySelector("#usb-hybrid-observation-file")?.onchange === "function");
    const field = name => page.locator("#usb-hybrid-observation-" + name);
    const file = (name, contents) => ({ name, mimeType: "text/plain", buffer: Buffer.from(contents) });
    await field("navigation").setInputFiles(file("synthetic.nav", validationNavigation));
    await field("file").setInputFiles(file("synthetic-code-faults.obs", codeFaultObservations()));
    await page.waitForFunction(() =>
      document.querySelector("#usb-hybrid-observation-status").textContent.includes("6 个历元"));

    const firstGps = week * 604800 + toe;
    const fixture = {
      metadata: {
        schema: "leopnt.gnss-position-reference/v1",
        source: "synthetic independent GNSS/INS",
        coordinate_frame: "WGS84_ECEF",
        reference_point: "rinex_antenna_phase_centre",
        reference_point_alignment_source: "synthetic common antenna point",
        time_alignment_source: "synthetic GPST",
        shares_raw_observations: false,
      },
      epochs: [
        { gps_seconds: firstGps, gps_picoseconds: 0, position_ecef_m: [referenceXM + 1, 0, 0], usable: true, quality: "accepted" },
        { gps_seconds: firstGps + 1, gps_picoseconds: 0, position_ecef_m: null, usable: false, quality: "outage" },
        { gps_seconds: firstGps + 2, gps_picoseconds: 1, position_ecef_m: [referenceXM, 0, 0], usable: true, quality: "accepted" },
      ],
    };
    const solve = async (name = "reference.json", contents = JSON.stringify(fixture)) => {
      await field("rtk").setInputFiles(file(name, contents));
      await field("solve").evaluate(button => button.click());
      await page.waitForFunction(() => !document.querySelector("#usb-hybrid-observation-report").hidden);
      const download = page.waitForEvent("download");
      await field("export").evaluate(button => button.click());
      return JSON.parse(await fs.readFile(await (await download).path(), "utf8"));
    };

    const independent = await solve();
    assert.equal(independent.rtk_coverage, null);
    assert.equal(independent.field_validation.reference_source, "independent_trajectory_gpst_ecef");
    assert.equal(independent.compared_epochs, 1);
    assert.deepEqual(independent.position_reference_coverage.quality_counts, {accepted: 2, outage: 1});
    assert.deepEqual(independent.epochs.slice(0, 3).map(epoch => epoch.reference_epoch_matched),
      [true, false, false]);
    assert.deepEqual(independent.epochs[0].reference_error.reference_ecef_m, [referenceXM + 1, 0, 0]);
    assert.match(await field("solve-status").textContent(), /位置参考同历元匹配 1 个/);

    const rigidPosition = structuredClone(fixture);
    rigidPosition.metadata.antenna_lever_arm = {
      source: "synthetic attachment survey",
      source_reference_point: "synthetic IMU centre",
      source_to_antenna_frd_m: [1, 0, 0],
    };
    rigidPosition.epochs[0].body_state = {
      frd_to_ecef_quaternion_wxyz: [Math.SQRT1_2, 0, 0, Math.SQRT1_2],
    };
    rigidPosition.epochs[2].gps_picoseconds = 0;
    const registered = await solve("rigid-position.json", JSON.stringify(rigidPosition));
    assert.equal(registered.compared_epochs, 1);
    assert.equal(registered.position_reference_coverage.epochs_without_antenna_alignment, 1);
    const correctedReference = registered.epochs[0].reference_error.reference_ecef_m;
    assert(Math.abs(correctedReference[1] - 1) < 1e-12);
    assert.equal(correctedReference[0], referenceXM + 1);
    assert.equal(registered.epochs[2].reference_epoch_matched, false);
    assert.deepEqual(registered.epochs.map(epoch => epoch.position_ecef_m),
      independent.epochs.map(epoch => epoch.position_ecef_m));
    assert((await field("solve-status").textContent()).includes("参考杆臂对齐缺失 1 个"));

    fixture.metadata.shares_raw_observations = true;
    const shared = await solve();
    assert.equal(shared.position_reference_coverage.status, "shared_raw_observations");
    assert.equal(shared.compared_epochs, 0);
    assert.equal(shared.reference_p95_3d_m, null);
    assert.deepEqual(shared.epochs.map(epoch => epoch.position_ecef_m),
      independent.epochs.map(epoch => epoch.position_ecef_m));

    const separation = 10_000_000_000;
    fixture.metadata.shares_raw_observations = false;
    fixture.epochs[2].gps_picoseconds = separation;
    const positionReference = JSON.stringify(fixture);
    const budget = {
      schema: "leopnt.gnss-reference-budget/v1",
      source: "synthetic bound",
      coordinate_frame: "WGS84_ECEF",
      antenna_reference_point: "synthetic common point",
      position: { source: "synthetic ground truth", horizontal_m: 0, up_m: 0 },
      frame_alignment: { source: "synthetic common axes", horizontal_m: 0, up_m: 0 },
      antenna_alignment: { source: "synthetic common point", horizontal_m: 0, up_m: 0 },
      clock_alignment: {
        source: "synthetic relative synchronization bound",
        relative_clock_bound_ms: 5,
        speed_bound_source: "synthetic declared speed",
        reference_speed_bound_m_s: 4,
        reference_pairing_tolerance_picoseconds: separation,
      },
      shared_inputs: { raw_observations: false, reference_station: false, time_source: true },
    };
    async function bounded(name, contents, kind) {
      budget.reference = { kind, sha256: createHash("sha256").update(contents).digest("hex") };
      await field("reference-budget").setInputFiles(file("reference-budget.json", JSON.stringify(budget)));
      const report = await solve(name, contents);
      assert.deepEqual(report.epochs.map(epoch => epoch.position_ecef_m),
        independent.epochs.map(epoch => epoch.position_ecef_m));
      assert.equal(report.compared_epochs, 2);
      assert.equal(report.reference_trajectory_pairing.exact_matches, 1);
      assert.equal(report.reference_trajectory_pairing.nonexact_matches, 1);
      assert.equal(report.reference_trajectory_pairing.unusable_reference_in_window_epochs, 1);
      assert.equal(report.reference_trajectory_pairing.maximum_separation_picoseconds, separation);
      assert.equal(report.epochs[1].reference_epoch_matched, false);
      assert.equal(report.epochs[2].reference_position_epoch.absolute_separation_picoseconds, separation);
      for (const bound of report.field_validation.reference_budget.combined_position_upper_bounds_m) {
        assert(Math.abs(bound - 0.06) < 1e-12);
      }
      assert.match(await field("solve-status").textContent(), /容差配对 1 个 · 多候选排除 0 个/);
    }
    await bounded("reference.json", positionReference, "independent_trajectory_gpst_ecef");
    const pos = [
      "% GPST x-ecef(m) y-ecef(m) z-ecef(m) Q ns",
      `${week} ${toe} ${referenceXM + 1} 0 0 1 10`,
      `${week} ${toe + 1} ${referenceXM} 0 0 2 10`,
      `${week} ${toe + 2}.010 ${referenceXM} 0 0 1 10`,
    ].join("\n");
    await bounded("reference.pos", pos, "rtk_fixed_gpst_ecef");

    const rejected = structuredClone(fixture);
    rejected.epochs.push({
      gps_seconds: fixture.epochs[2].gps_seconds,
      gps_picoseconds: 0,
      position_ecef_m: null, usable: false, quality: "reference outage",
    });
    const rejectedPos = pos + "\n" + [
      `${week} ${toe} 0 0 0 2 10`,
      `${week} ${toe + 2} 0 0 0 2 10`,
    ].join("\n");
    for (const [name, contents, kind, expected] of [
      ["outage.json", JSON.stringify(rejected), "independent_trajectory_gpst_ecef", 1],
      ["outage.pos", rejectedPos, "rtk_fixed_gpst_ecef", 0],
    ]) {
      budget.reference = { kind, sha256: createHash("sha256").update(contents).digest("hex") };
      await field("reference-budget").setInputFiles(file("reference-budget.json", JSON.stringify(budget)));
      const report = await solve(name, contents);
      assert.equal(report.compared_epochs, expected);
      assert.equal(report.reference_trajectory_pairing.ambiguous_observation_epochs, 1);
      assert.equal(report.reference_trajectory_pairing.nonexact_matches, 0);
      assert.equal(report.epochs[2].reference_position_epoch, undefined);
      if (kind === "rtk_fixed_gpst_ecef") assert.equal(report.rtk_coverage.conflicting_quality_epochs, 1);
      assert.deepEqual(report.epochs.map(epoch => epoch.position_ecef_m),
        independent.epochs.map(epoch => epoch.position_ecef_m));
    }
  } finally {
    await browser.close();
  }
});

test("RINEX dual-frequency comparison and weight holdout use actual supported signal pairs", async t => {
  const browser = await chromium.launch({ executablePath: process.env.CHROME_BIN });
  try {
    const page = await browser.newPage({ acceptDownloads: true });
    const errors = [];
    page.on("pageerror", error => errors.push(String(error)));
    const url = new URL("?view=flight&render=software", process.env.VIEWER_URL ?? "http://127.0.0.1:8769/");
    await page.route("**/*", route => new URL(route.request().url()).origin === url.origin
      ? route.continue() : route.abort());
    await page.goto(url.href, { waitUntil: "domcontentloaded" });
    await page.waitForFunction(() =>
      typeof document.querySelector("#usb-hybrid-observation-file")?.onchange === "function");
    const field = name => page.locator("#usb-hybrid-observation-" + name);
    const file = (name, contents) => ({ name, mimeType: "text/plain", buffer: Buffer.from(contents) });
    await field("navigation").setInputFiles(file("synthetic.nav", navigation));
    for (const [axis, value] of [["longitude", 0], ["latitude", 0], ["height", 140]]) {
      await page.locator("#usb-hybrid-reference-" + axis).evaluate((element, value) => {
        element.value = value;
        element.dispatchEvent(new Event("change"));
      }, value);
    }
    const compareDual = checked => field("compare-dual-frequency").evaluate((box, checked) => {
      box.checked = checked;
      box.dispatchEvent(new Event("change"));
    }, checked);
    await compareDual(true);
    const solveFixture = async (contents, filename = "synthetic.obs") => {
      await field("file").setInputFiles(file(filename, contents));
      await page.waitForFunction(() => document.querySelector("#usb-hybrid-observation-status")
        .textContent.includes("6 个历元"));
      await field("solve").evaluate(button => button.click());
      await page.waitForFunction(() => !document.querySelector("#usb-hybrid-observation-report").hidden);
      return downloadJson("export");
    };
    const downloadJson = async button => {
      const downloaded = page.waitForEvent("download");
      await field(button).evaluate(node => node.click());
      return JSON.parse(await fs.readFile(await (await downloaded).path(), "utf8"));
    };
    const solve = (code, ionosphere) => solveFixture(dispersiveObservations(code, ionosphere));

    const result = await solve("C2W");
    const matched = result.dual_frequency_comparison;
    assert.equal(matched.status, "available", JSON.stringify(matched));
    assert.equal(matched.paired_code_epochs, 6);
    assert.equal(matched.common_reference_epochs, 6);
    assert.ok(matched.mono_reference_p95_m[2] > 1);
    assert.ok(matched.ionosphere_free_reference_p95_m[2] < 0.02, JSON.stringify(matched));
    assert.deepEqual(matched.rows[0].pairs[0].codes, ["C1W", "C2W"]);
    assert.equal(matched.code_multipath.status, "unavailable");
    assert.equal(matched.code_multipath.satellites[0].rms_change_m, null);
    assert.match(await field("dual-frequency-result").textContent(), /共同参考 6/);
    assert.equal(result.epochs[0].ranges[0].code, "C1C");

    const compareDualDoppler = checked => field("compare-dual-doppler").evaluate((box, checked) => {
      box.checked = checked;
      box.dispatchEvent(new Event("change"));
    }, checked);
    const dispersiveRates = weightedDualObservations(0, { distinctIonosphereRates: true, weakError: false });
    const originalRates = await solveFixture(dispersiveRates);
    assert.match(await field("status").textContent(), /C1W\/C2W 6／6/);
    await compareDualDoppler(true);
    const comparedRates = await solveFixture(dispersiveRates);
    const velocityComparison = comparedRates.dual_doppler_comparison;
    assert.equal(velocityComparison.paired_velocity_fixes, 6);
    assert.equal(velocityComparison.scores.epochs, 6);
    assert(velocityComparison.scores.p95_3d_m_s[0] > 1);
    assert(velocityComparison.scores.p95_3d_m_s[1] < 0.01, JSON.stringify(velocityComparison));
    assert.deepEqual(comparedRates.epochs.map(row => [row.position_ecef_m, row.velocity]),
      originalRates.epochs.map(row => [row.position_ecef_m, row.velocity]));
    assert.equal(comparedRates.epochs[0].dual_doppler.paired_satellites.length, 5);
    assert((await field("validation-velocity").textContent()).includes("双频测速共同出解 6 / 6"));
    const absentRates = await solve("C2W");
    assert.equal(absentRates.dual_doppler_comparison.paired_velocity_fixes, 0);
    assert.equal(absentRates.dual_doppler_comparison.scores, null);
    assert.equal(absentRates.epochs[0].dual_doppler.ionosphere_free.ecef_m_s, null);

    const redundantSky = [...validationSatellites, [21, -0.60, -0.72], [23, 0.08, 0.96], [24, 0.42, -0.15]];
    await field("navigation").setInputFiles(file("synthetic-redundant.nav",
      navigation + navRecords(redundantSky.slice(satellites.length))));
    const secondaryFault = { weakError: false, secondDopplerBiasHz: 40 };
    const redundantFault = weightedDualObservations(0, { ...secondaryFault, sampleSatellites: redundantSky });
    const unscreenedFault = await solveFixture(redundantFault);
    const setRateLimit = value => field("doppler-limit").evaluate((input, value) => {
      input.value = value;
      input.dispatchEvent(new Event("change"));
    }, value);
    await setRateLimit("0.03");
    const screenedFault = await solveFixture(redundantFault);
    const paired = screenedFault.epochs[3].dual_doppler;
    assert.equal(paired.residual_check.status, "excluded", JSON.stringify(paired.residual_check));
    assert.equal(paired.residual_check.excluded_satellite, "G13");
    assert.equal(paired.primary.used_counts[0], paired.paired_satellites.length - 1);
    assert.equal(paired.ionosphere_free.used_counts[0], paired.primary.used_counts[0]);
    assert(paired.residual_check.baseline_sigma_m_s[0] <= 0.03);
    assert(paired.residual_check.baseline_sigma_m_s[1] > 0.03);
    assert(unscreenedFault.epochs[3].dual_doppler.ionosphere_free.speed_m_s > 1);
    assert(paired.ionosphere_free.speed_m_s < 0.01);
    assert.deepEqual(screenedFault.epochs.map(row => row.position_ecef_m),
      unscreenedFault.epochs.map(row => row.position_ecef_m));
    assert.equal(screenedFault.dual_doppler_comparison.paired_velocity_fixes, 6);
    assert.match(await field("validation-velocity").textContent(), /双路同步隔离 1 历元/);

    const thinFault = await solveFixture(weightedDualObservations(0, secondaryFault));
    const withheldPair = thinFault.epochs[3].dual_doppler;
    assert.equal(withheldPair.residual_check.status, "insufficient_redundancy_to_isolate");
    assert.equal(withheldPair.primary.ecef_m_s, null);
    assert.equal(withheldPair.ionosphere_free.ecef_m_s, null);
    assert.equal(thinFault.dual_doppler_comparison.paired_velocity_fixes, 5);
    await setRateLimit("");
    await field("navigation").setInputFiles(file("synthetic.nav", navigation));
    await compareDualDoppler(false);
    t.diagnostic("Isolated dual-frequency Doppler P95 (m/s): " + velocityComparison.scores.p95_3d_m_s.join(" → "));

    const noiseCase = (await solve("C2W", false)).dual_frequency_comparison;
    assert.equal(noiseCase.common_reference_epochs, 6);
    assert.ok(noiseCase.mono_reference_p95_m[2] < 0.02, JSON.stringify(noiseCase));
    assert.ok(noiseCase.ionosphere_free_reference_p95_m[2] > 1, JSON.stringify(noiseCase));

    await field("gps-dual-civil").evaluate(control => {
      control.checked = true;
      control.dispatchEvent(new Event("change"));
    });
    const noCnav = await solve("C2X");
    assert.equal(noCnav.available_epochs, 6);
    assert.equal(noCnav.dual_frequency_comparison.paired_code_epochs, 6);
    assert.equal(noCnav.dual_frequency_comparison.ionosphere_free_available_epochs, 0);
    assert.equal(noCnav.dual_frequency_comparison.ionosphere_free_reference_p95_m, null);
    assert.match(noCnav.dual_frequency_comparison.rows[0].pairs[0].ionosphere_free_reason, /CNAV/);
    await field("gps-dual-civil").evaluate(control => {
      control.checked = false;
      control.dispatchEvent(new Event("change"));
    });

    const dualTraining = {
      ...settings,
      bins: settings.bins.map(({ cn0_db_hz: secondary_cn0_db_hz, ...bin }) => ({
        ...bin, cn0_db_hz: [30, 60], ionosphere_free_pair: "C1W/C2W", secondary_cn0_db_hz,
      })),
    };
    await compareDual(false);
    await field("weight-training").setInputFiles(file("dual-training.json", JSON.stringify(dualTraining)));
    const trained = await solveFixture(weightedDualObservations(0));
    assert.equal(trained.code_weight_training.status, "available", JSON.stringify(trained.code_weight_training));
    const calibration = await downloadJson("export-weights");
    assert.deepEqual(calibration.bins.map(bin => bin.ionosphere_free_pair), ["C1W/C2W", "C1W/C2W"]);
    assert.ok(calibration.bins[0].sigma_m > calibration.bins[1].sigma_m * 5);
    assert.equal(trained.dual_frequency_comparison, undefined);
    await field("weight-training").setInputFiles(file("dual-training-screened.json",
      JSON.stringify({...dualTraining, max_abs_reference_residual_m:100})));
    const screenedTraining = (await solveFixture(weightedDualObservations(0, {grossCodeAt:2}))).code_weight_training;
    assert.equal(screenedTraining.rejected_samples, 1);
    assert.equal(screenedTraining.bins[0].epochs, 5);
    assert.equal(screenedTraining.bins[0].largest_rejected_residual.satellite, "G13");
    assert.equal((await downloadJson("export-weights")).max_abs_reference_residual_m, 100);
    assert.match(await field("weight-result").textContent(), /训练残差门限 100\.00 m · 超限剔除 1 条/);
    await field("weight-training").setInputFiles([]);
    await field("weight-calibration").setInputFiles(file("dual-calibration.json", JSON.stringify(calibration)));
    await compareDual(true);
    await field("compare-weights").evaluate(box => {
      box.checked = true;
      box.dispatchEvent(new Event("change"));
    });
    const evaluated = await solveFixture(weightedDualObservations(5));
    assert.equal(evaluated.code_weight_holdout.status, "unavailable");
    assert.ok(evaluated.epochs.every(epoch => epoch.ranges.every(row => row.code_sigma_m === null)));
    assert.deepEqual(evaluated.dual_frequency_comparison.rows[0].pairs[0].observed_cn0_db_hz, [46, 45]);
    const held = evaluated.dual_frequency_comparison.ionosphere_free_weight_holdout;
    assert.equal(held.status, "available", JSON.stringify(held));
    assert.equal(held.common_epochs, 6);
    assert.equal(held.equal_weight_fixes, 6);
    assert.equal(held.calibrated_fixes, 6);
    assert.equal(held.calibrated_weight_epochs, 6);
    assert.ok(held.calibrated_p95_m[2] < held.equal_weight_p95_m[2], JSON.stringify(held));
    assert.equal(held.all_reference_errors.equal_weight.epochs, 6);
    assert.equal(held.all_reference_errors.calibrated.epochs, 6);
    assert.deepEqual(held.all_reference_errors.calibrated.p95_m, held.calibrated_p95_m);
    assert.match(await field("dual-frequency-result").textContent(), /双频权重留出.*权重覆盖 6/);
    assert.match(await field("dual-frequency-result").textContent(), /全批有参考的出解 等权 6／加权 6.*三维 RMSE/);
    const applyDualWeights = checked => field("apply-dual-code-weights").evaluate((box, checked) => {
      box.checked = checked;
      box.dispatchEvent(new Event("change"));
    }, checked);
    await applyDualWeights(true);
    const applied = (await solveFixture(weightedDualObservations(5))).dual_frequency_comparison;
    assert.deepEqual(applied.ionosphere_free_weight_holdout, held);
    assert.equal(applied.ionosphere_free_applied_weights.weighted_epochs, 6);
    assert.equal(applied.ionosphere_free_applied_weights.equal_weight_fallback_epochs, 0);
    assert.deepEqual(applied.ionosphere_free_applied_weights.independent_comparison, held);
    assert.deepEqual(applied.rows[0].ionosphere_free_fix, evaluated.dual_frequency_comparison.rows[0].ionosphere_free_fix);
    assert.ok(applied.rows[0].ionosphere_free_calibrated_fix.position.rinex_observations);
    assert.ok(applied.rows[0].ionosphere_free_calibrated_fix.weights_applied);
    assert.match(await field("dual-frequency-result").textContent(), /加权双频位置 · 出解 6 \/ 6 · 实际加权 6/);
    assert.match(await field("code-multipath-status").textContent(), /有效差分 25 \/ 30/);
    assert.equal(await field("code-multipath-rows").locator("tr", { hasText: "G13" })
      .locator("td").last().textContent(), "0.700");
    const origin = weightedDualObservations(5);
    const [originHeader, ...originRows] = origin.split(/(?=^>)/m);
    const subset = [originHeader,...originRows.slice(1,4)].join("");
    await field("original").setInputFiles(file("original.obs", origin));
    await field("file").setInputFiles(file("subset.obs", subset));
    await page.waitForFunction(() => document.querySelector("#usb-hybrid-observation-status")
      .textContent.includes("3 个历元"));
    await field("solve").evaluate(button => button.click());
    await page.waitForFunction(() => !document.querySelector("#usb-hybrid-observation-report").hidden);
    const mapped = await downloadJson("export");
    assert.equal(mapped.rinex_observation_lineage.verified_epochs, 3);
    assert.equal(mapped.rinex_observation_lineage.first_original_epoch, 1);
    assert.notEqual(mapped.rinex_observation_lineage.original_observation_sha256,
      mapped.rinex_observation_lineage.solved_observation_sha256);
    const sourceFix = applied.rows[1].ionosphere_free_calibrated_fix.position;
    const subsetFix = mapped.dual_frequency_comparison.rows[0].ionosphere_free_calibrated_fix.position;
    assert.deepEqual(subsetFix.rinex_observations, sourceFix.rinex_observations);
    assert.match(await field("solve-status").textContent(), /已核对原始 OBS 3 个历元/);
    await field("original").setInputFiles(file("wrong-origin.obs", weightedDualObservations(5, {weakError:false})));
    await field("solve").evaluate(button => button.click());
    await page.waitForFunction(() => document.querySelector("#usb-hybrid-observation-solve-status")
      .textContent.includes("同历元观测字段不一致"));
    await field("original").setInputFiles([]);
    const changes = evaluated.dual_frequency_comparison.code_multipath;
    const weakChanges = changes.satellites.find(row => row.satellite === "G13");
    assert.equal(changes.continuous_changes, 25);
    assert.equal(weakChanges.changes, 5);
    assert.ok(weakChanges.rms_change_m[0] < 0.002);
    assert.ok(Math.abs(weakChanges.rms_change_m[1] - 0.7) < 0.002, JSON.stringify(weakChanges));
    t.diagnostic("Equal-weight IF P95 " + held.equal_weight_p95_m.join(", ") +
      " m. Matched weighted IF P95 " + held.calibrated_p95_m.join(", ") + " m.");

    const setCodeLimit = value => field("code-limit").evaluate((input, value) => {
      input.value = value;
      input.dispatchEvent(new Event("change"));
    }, value);
    await setCodeLimit("0.01");
    const guardedHoldout = (await solveFixture(weightedDualObservations(5))).dual_frequency_comparison;
    assert.deepEqual(guardedHoldout.ionosphere_free_weight_holdout, held);
    assert(guardedHoldout.rows.some(row => row.ionosphere_free_fix.code_quality?.status === "withheld"));
    assert.ok(guardedHoldout.ionosphere_free_applied_weights.available_epochs < 6);
    assert.ok(guardedHoldout.rows.some(row =>
      row.ionosphere_free_calibrated_fix.position.code_quality?.status === "withheld"));
    await setCodeLimit("");
    await applyDualWeights(false);

    const different = (await solveFixture(weightedDualObservations(7, { weakError: false })))
      .dual_frequency_comparison;
    const differentErrors = different.ionosphere_free_weight_holdout;
    assert.equal(differentErrors.status, "available");
    assert.equal(differentErrors.common_epochs, 6);
    assert.ok(differentErrors.calibrated_p95_m[2] > differentErrors.equal_weight_p95_m[2],
      JSON.stringify(differentErrors));
    const quietChanges = different.code_multipath.satellites.find(row => row.satellite === "G13");
    assert.ok(quietChanges.rms_change_m.every(value => value < 0.002), JSON.stringify(quietChanges));
    assert.equal(await field("code-multipath-rows").locator("tr", { hasText: "G13" })
      .locator("td").last().textContent(), "0.001");
    t.diagnostic("Changed-error IF 3D P95 " + differentErrors.equal_weight_p95_m[2] +
      " m equal weight, " + differentErrors.calibrated_p95_m[2] + " m calibrated.");
    t.diagnostic("G13 second-code change RMS " + weakChanges.rms_change_m[1] +
      " m with varying error, " + quietChanges.rms_change_m[1] + " m with quiet code.");

    const same = (await solveFixture(weightedDualObservations(0)))
      .dual_frequency_comparison.ionosphere_free_weight_holdout;
    assert.equal(same.training_observation_sha256, same.evaluation_observation_sha256);
    assert.equal(same.status, "unavailable");
    assert.equal(same.calibrated_p95_m, null);
    assert.equal(same.all_reference_errors, null);
    const overlap = (await solveFixture(weightedDualObservations(0, { comment: "different digest" })))
      .dual_frequency_comparison.ionosphere_free_weight_holdout;
    assert.notEqual(overlap.training_observation_sha256, overlap.evaluation_observation_sha256);
    assert.equal(overlap.status, "unavailable");
    assert.equal(overlap.calibrated_p95_m, null);

    await applyDualWeights(true);
    const noCn0 = (await solveFixture(weightedDualObservations(6, { secondaryStrength: false })))
      .dual_frequency_comparison;
    const weakPair = noCn0.rows[0].pairs.find(pair => pair.satellite === "G13");
    assert.deepEqual(weakPair.observed_cn0_db_hz, [46, null]);
    const missing = noCn0.ionosphere_free_weight_holdout;
    assert.equal(missing.status, "unavailable");
    assert.equal(missing.equal_weight_fixes, 6);
    assert.equal(missing.calibrated_fixes, 6);
    assert.equal(missing.calibrated_weight_epochs, 0);
    assert.equal(missing.calibrated_p95_m, null);
    assert.equal(missing.all_reference_errors.equal_weight.epochs, 6);
    assert.deepEqual(missing.all_reference_errors.calibrated, missing.all_reference_errors.equal_weight);
    assert.equal(noCn0.ionosphere_free_applied_weights.weighted_epochs, 0);
    assert.equal(noCn0.ionosphere_free_applied_weights.equal_weight_fallback_epochs, 6);
    assert.deepEqual(noCn0.rows[0].ionosphere_free_calibrated_fix.position, noCn0.rows[0].ionosphere_free_fix);
    await applyDualWeights(false);

    await field("compare-weights").evaluate(box => {
      box.checked = false;
      box.dispatchEvent(new Event("change"));
    });
    for (const axis of ["longitude", "latitude", "height"]) {
      await page.locator("#usb-hybrid-reference-" + axis).evaluate(element => {
        element.value = "";
        element.dispatchEvent(new Event("change"));
      });
    }
    const interrupted = (await solveFixture(weightedDualObservations(8, { phaseBreaks: true })))
      .dual_frequency_comparison;
    assert.equal(interrupted.common_reference_epochs, 0);
    assert.equal(interrupted.code_multipath.status, "available");
    assert.equal(interrupted.code_multipath.continuous_changes, 17);
    const weakChangeAt = index => interrupted.rows[index].pairs
      .find(row => row.satellite === "G13").code_multipath_change;
    assert.match(weakChangeAt(2).reason, /中断/);
    assert.match(weakChangeAt(3).reason, /失锁/);
    assert.match(weakChangeAt(4).reason, /缺少.*相位/);
    assert.equal(weakChangeAt(5).delta_mp_m, null);

    const slipFixture = weightedDualObservations(9, { hiddenSlip: true });
    const uncheckedSlip = (await solveFixture(slipFixture)).dual_frequency_comparison;
    const rmsForWeak = report => report.code_multipath.satellites.find(row => row.satellite === "G13")
      .rms_change_m[1];
    assert.equal(uncheckedSlip.code_multipath.continuous_changes, 25);
    assert.equal(uncheckedSlip.code_multipath.doppler_screening, undefined);
    assert.ok(rmsForWeak(uncheckedSlip) > 1);
    await field("dual-phase-doppler-limit").evaluate(input => {
      input.value = "0.15";
      input.dispatchEvent(new Event("change"));
    });
    const screened = (await solveFixture(slipFixture)).dual_frequency_comparison;
    assert.deepEqual(screened.code_multipath.doppler_screening, {
      limit_m: 0.15, passed: 24, over_limit: 1, missing_doppler: 0,
    });
    assert.equal(screened.ionosphere_free_available_epochs, uncheckedSlip.ionosphere_free_available_epochs);
    const rejected = screened.rows[2].pairs.find(row => row.satellite === "G13");
    assert.equal(rejected.observed_phase[1].loss_of_lock_indicator, null);
    assert.equal(rejected.code_multipath_change.doppler_screening, "over_limit");
    assert.equal(rejected.code_multipath_change.delta_mp_m, null);
    assert.ok(Math.abs(rejected.code_multipath_change.phase_doppler_difference_m[0]) < 0.002);
    assert.ok(Math.abs(rejected.code_multipath_change.phase_doppler_difference_m[1]
      - 3 * lightSpeedMps / 1227600000) < 0.002);
    assert.ok(Math.abs(rmsForWeak(screened) - 0.7) < 0.002);
    assert.match(await field("code-multipath-status").textContent(), /复核通过 24 · 超限 1 · 缺多普勒 0/);
    t.diagnostic("G13 MP2 RMS before and after Doppler screening " + rmsForWeak(uncheckedSlip) +
      " m and " + rmsForWeak(screened) + " m.");

    const missingDoppler = (await solveFixture(weightedDualObservations(9, { missingDoppler: true })))
      .dual_frequency_comparison;
    assert.equal(missingDoppler.code_multipath.doppler_screening.missing_doppler, 2);
    const unavailable = missingDoppler.rows[4].pairs.find(row => row.satellite === "G13");
    assert.equal(unavailable.observed_doppler_hz[1], null);
    assert.equal(unavailable.code_multipath_change.phase_doppler_difference_m[1], null);
    assert.equal(unavailable.code_multipath_change.delta_mp_m, null);

    const clockFixture = weightedDualObservations(9, { clockStepM: 0.7 });
    const commonClockStep = (await solveFixture(clockFixture)).dual_frequency_comparison;
    assert.equal(commonClockStep.code_multipath.doppler_screening.over_limit, 5);
    assert.ok(commonClockStep.rows[2].pairs.every(row =>
      row.code_multipath_change.phase_doppler_difference_m.every(value => Math.abs(value - 0.7) < 0.002)));

    await field("dual-phase-doppler-common-mode").evaluate(box => {
      box.checked = true;
      box.dispatchEvent(new Event("change"));
    });
    const clockReviewed = (await solveFixture(clockFixture)).dual_frequency_comparison;
    assert.equal(clockReviewed.code_multipath.continuous_changes, 25);
    assert.equal(clockReviewed.code_multipath.doppler_screening.over_limit, 0);
    assert.deepEqual(clockReviewed.code_multipath.doppler_screening.common_mode, {
      passed_after_centering: 5, over_limit_after_centering: 0, code_continuity_unconfirmed: 0,
    });
    assert.match(await field("code-multipath-status").textContent(), /扣除共模后通过 5/);
    for (const { code_multipath_change: change } of clockReviewed.rows[2].pairs) {
      assert.equal(change.phase_doppler_common_mode.provenance, "fitted_nuisance");
      assert.equal(change.phase_doppler_common_mode.eligible_satellites, 4);
      assert.ok(Math.abs(change.phase_doppler_common_mode.offset_m - 0.7) < 0.002);
      assert.ok(change.phase_doppler_centered_m.every(value => Math.abs(value) < 0.002));
      assert.ok(change.phase_doppler_difference_m.every(value => Math.abs(value - 0.7) < 0.002));
    }
    assert.ok(Math.abs(rmsForWeak(clockReviewed) - 0.7) < 0.002);

    const clockWithSlip = (await solveFixture(weightedDualObservations(9, { clockStepM: 0.7, hiddenSlip: true })))
      .dual_frequency_comparison;
    assert.equal(clockWithSlip.code_multipath.continuous_changes, 24);
    assert.deepEqual(clockWithSlip.code_multipath.doppler_screening.common_mode, {
      passed_after_centering: 4, over_limit_after_centering: 1, code_continuity_unconfirmed: 0,
    });
    const weakClockSlip = clockWithSlip.rows[2].pairs.find(row => row.satellite === "G13").code_multipath_change;
    assert.equal(weakClockSlip.phase_doppler_common_mode.phase_witnesses, 4);
    assert.equal(weakClockSlip.doppler_screening, "over_limit");
    assert.equal(weakClockSlip.delta_mp_m, null);

    const phaseOnly = (await solveFixture(weightedDualObservations(9, { phaseOnlyStepM: 0.7 })))
      .dual_frequency_comparison;
    assert.equal(phaseOnly.code_multipath.continuous_changes, 20);
    assert.equal(phaseOnly.code_multipath.doppler_screening.common_mode.code_continuity_unconfirmed, 5);
    for (const { code_multipath_change: change } of phaseOnly.rows[2].pairs) {
      assert.equal(change.doppler_screening, "common_mode_code_unconfirmed");
      assert.equal(change.delta_mp_m, null);
      assert.equal(change.phase_doppler_centered_m, undefined);
    }
    t.diagnostic("Usable common-clock changes " + commonClockStep.code_multipath.continuous_changes
      + " before and " + clockReviewed.code_multipath.continuous_changes + " after screening.");

    await field("dual-phase-doppler-common-mode").evaluate(box => {
      box.checked = false;
      box.dispatchEvent(new Event("change"));
    });
    await field("dual-smoothing-window").evaluate(input => {
      input.value = "5";
      input.dispatchEvent(new Event("change"));
    });
    const alternatingNoise = weightedDualObservations(10, { smoothingNoise: "alternating" });
    const noReference = (await solveFixture(alternatingNoise)).dual_frequency_comparison;
    assert.equal(noReference.ionosphere_free_carrier_smoothing.common_reference_epochs, 0);
    assert.equal(noReference.ionosphere_free_carrier_smoothing.available_epochs, 5);
    assert.equal(noReference.ionosphere_free_carrier_smoothing.smoothed_p95_m, null);
    assert.equal(noReference.rows[0].ionosphere_free_smoothed_fix.position_ecef_m, null);
    assert.equal(noReference.rows[0].ionosphere_free_smoothed_fix.rinex_observations, null);
    assert.equal(noReference.rows[1].ionosphere_free_smoothed_fix.rank, 3);
    const captureDigest = createHash("sha256").update(alternatingNoise).digest("hex");
    const support = (row, key) => row[key].rinex_observations;
    assert.equal(support(noReference.rows[1], "ionosphere_free_smoothed_fix").observation_sha256, captureDigest);
    assert.deepEqual(support(noReference.rows[1], "ionosphere_free_fix").epochs_by_satellite.G13, [[1, 1]]);
    assert.deepEqual(support(noReference.rows[1], "ionosphere_free_smoothed_fix").epochs_by_satellite.G13, [[0, 1]]);

    for (const [axis, value] of [["longitude", 0], ["latitude", 0], ["height", 140]]) {
      await page.locator("#usb-hybrid-reference-" + axis).evaluate((element, value) => {
        element.value = value;
        element.dispatchEvent(new Event("change"));
      }, value);
    }
    const alternating = (await solveFixture(alternatingNoise)).dual_frequency_comparison;
    const reduced = alternating.ionosphere_free_carrier_smoothing;
    assert.equal(reduced.status, "available");
    assert.equal(reduced.common_reference_epochs, 5);
    assert.equal(reduced.same_geometry_epochs, 5);
    assert.ok(reduced.smoothed_p95_m[2] < 0.5 * reduced.raw_p95_m[2], JSON.stringify(reduced));
    assert.match(await field("dual-smoothing-result").textContent(), /双频载波平滑.*共同参考 5/);
    const archivedObs = alternatingNoise.replace(header("     1.000", "INTERVAL"), header("ABCD00USA", "MARKER NAME"));
    const matchedArchive = await solveFixture(archivedObs, "ABCD00USA_S_20240010010_15M_01S_GO.rnx");
    assert.equal(matchedArchive.rinex_archive_cadence.matching_single_intervals, 5);
    assert.deepEqual(matchedArchive.dual_frequency_comparison.ionosphere_free_carrier_smoothing, reduced);
    assert.match(await field("code-multipath-status").textContent(), /档案采样间隔核实 1 s/);
    const mismatch = await solveFixture(archivedObs, "ABCD00USA_S_20240010010_15M_02S_GO.rnx");
    assert.equal(mismatch.rinex_archive_cadence, undefined);
    assert.equal(mismatch.dual_frequency_comparison.ionosphere_free_carrier_smoothing.available_epochs, 0);
    await setCodeLimit("5");
    const grossFault = (await solveFixture(weightedDualObservations(10, {
      weakError: false,
      grossCodeAt: 3,
    }))).dual_frequency_comparison.rows[3];
    assert.equal(grossFault.ionosphere_free_fix.position_ecef_m, null);
    assert.equal(grossFault.ionosphere_free_fix.code_quality.status, "withheld");
    assert.equal(grossFault.ionosphere_free_fix.code_quality.isolation_failure, "insufficient_redundancy");
    assert.equal(grossFault.ionosphere_free_smoothed_fix.position_ecef_m, null);
    const setDualDopplerLimit = value => field("dual-phase-doppler-limit").evaluate((input, value) => {
      input.value = value;
      input.dispatchEvent(new Event("change"));
    }, value);
    const savedDualDopplerLimit = await field("dual-phase-doppler-limit").inputValue();
    await setDualDopplerLimit("2");
    await setCodeLimit("0.05");
    const slipUnderDopplerLimit = (await solveFixture(weightedDualObservations(10, {
      smoothingNoise: "clean",
      hiddenSlip: true,
    }))).dual_frequency_comparison.rows[2];
    assert.equal(slipUnderDopplerLimit.ionosphere_free_fix.code_quality.status, "consistent");
    assert.equal(slipUnderDopplerLimit.ionosphere_free_smoothed_fix.code_quality.status, "withheld");
    assert.equal(slipUnderDopplerLimit.ionosphere_free_smoothed_fix.position_ecef_m, null);
    await setDualDopplerLimit(savedDualDopplerLimit);
    await setCodeLimit("");
    const initialError = (await solveFixture(weightedDualObservations(10, { smoothingNoise: "initial" })))
      .dual_frequency_comparison.ionosphere_free_carrier_smoothing;
    assert.equal(initialError.common_reference_epochs, 5);
    assert.ok(initialError.raw_p95_m[2] < 0.02 && initialError.smoothed_p95_m[2] > 1,
      JSON.stringify(initialError));
    t.diagnostic("Raw and smoothed IF 3D P95 with alternating code error " +
      reduced.raw_p95_m[2] + " m and " + reduced.smoothed_p95_m[2] + " m.");
    t.diagnostic("Raw and smoothed IF 3D P95 after an initial code outlier " +
      initialError.raw_p95_m[2] + " m and " + initialError.smoothed_p95_m[2] + " m.");

    const smoothingSlip = (await solveFixture(weightedDualObservations(10, { hiddenSlip: true })))
      .dual_frequency_comparison;
    const smoothedFor = (epoch, satellite) => smoothingSlip.rows[epoch].pairs
      .find(row => row.satellite === satellite).smoothed_ionosphere_free;
    assert.equal(smoothedFor(1, "G13").sample_count, 2);
    assert.equal(smoothedFor(2, "G13"), undefined);
    assert.equal(smoothingSlip.rows[2].ionosphere_free_smoothed_fix.smoothed_satellites, 4);
    assert.equal(smoothedFor(3, "G13").sample_count, 2);
    assert.equal(smoothedFor(3, "G03").sample_count, 4);
    assert.deepEqual(support(smoothingSlip.rows[2], "ionosphere_free_smoothed_fix").epochs_by_satellite.G13, [[2, 2]]);
    assert.deepEqual(support(smoothingSlip.rows[3], "ionosphere_free_smoothed_fix").epochs_by_satellite.G13, [[2, 3]]);
    assert.deepEqual(support(smoothingSlip.rows[3], "ionosphere_free_smoothed_fix").epochs_by_satellite.G03, [[0, 3]]);

    const smoothingBreak = (await solveFixture(weightedDualObservations(10, { phaseBreaks: true })))
      .dual_frequency_comparison;
    const restarted = smoothingBreak.rows[2].ionosphere_free_smoothed_fix;
    assert.equal(restarted.status, "unavailable");
    assert.equal(restarted.position_ecef_m, null);
    assert.equal(restarted.rinex_observations, null);
    assert.equal(restarted.smoothed_satellites, 0);

    await field("dual-smoothing-startup-limit").evaluate(input => {
      input.value = "2";
      input.dispatchEvent(new Event("change"));
    });
    const guardedInitial = (await solveFixture(weightedDualObservations(10, { smoothingNoise: "initial" })))
      .dual_frequency_comparison;
    const guarded = guardedInitial.ionosphere_free_carrier_smoothing;
    assert.equal(guarded.common_reference_epochs, 5);
    assert.ok(guarded.smoothed_p95_m[2] < 0.02, JSON.stringify(guarded));
    assert.deepEqual(guarded.startup_check, {
      limit_m: 2, awaiting_third_sample: 1, excluded_initial_samples: 1, expired_initial_samples: 0,
    });
    const guardedWeak = index => guardedInitial.rows[index].pairs.find(row => row.satellite === "G13");
    assert.equal(guardedWeak(1).smoothing_startup_check, "awaiting_third_sample");
    assert.equal(guardedWeak(1).smoothed_ionosphere_free, undefined);
    assert.equal(guardedInitial.rows[1].ionosphere_free_smoothed_fix.smoothed_satellites, 4);
    assert.equal(guardedWeak(2).smoothing_startup_check, "excluded_initial_sample");
    assert.equal(guardedWeak(2).smoothed_ionosphere_free.sample_count, 2);
    assert.deepEqual(support(guardedInitial.rows[2], "ionosphere_free_smoothed_fix").epochs_by_satellite.G13, [[1, 2]]);
    assert.match(await field("dual-smoothing-result").textContent(), /等待第三样本 1 · 排除首样本 1/);

    const guardedAlternating = (await solveFixture(alternatingNoise)).dual_frequency_comparison
      .ionosphere_free_carrier_smoothing;
    assert.equal(guardedAlternating.common_reference_epochs, 5);
    assert.equal(guardedAlternating.startup_check.excluded_initial_samples, 0);
    assert.ok(guardedAlternating.smoothed_3d_rmse_m < guardedAlternating.raw_3d_rmse_m,
      JSON.stringify(guardedAlternating));
    assert.ok(guardedAlternating.smoothed_p95_m[2] > 0.95 * guardedAlternating.raw_p95_m[2]);
    t.diagnostic("Startup guard IF 3D P95 in the initial-outlier case " + initialError.smoothed_p95_m[2] +
      " m before and " + guarded.smoothed_p95_m[2] + " m after guarding.");
    t.diagnostic("Startup guard alternating-error IF raw and smoothed 3D P95 " +
      guardedAlternating.raw_p95_m[2] + " m and " + guardedAlternating.smoothed_p95_m[2] +
      " m, corresponding RMSE " + guardedAlternating.raw_3d_rmse_m + " m and " +
      guardedAlternating.smoothed_3d_rmse_m + " m.");

    const codeImpulse = weightedDualObservations(10, {smoothingNoise: "mid_arc"});
    const codeBaseline = (await solveFixture(codeImpulse)).dual_frequency_comparison;
    await field("dual-smoothing-code-limit").evaluate(input => {
      input.value = "2";
      input.dispatchEvent(new Event("change"));
    });
    const codeScreened = (await solveFixture(codeImpulse)).dual_frequency_comparison;
    const codeSummary = codeScreened.ionosphere_free_carrier_smoothing;
    assert.deepEqual(codeSummary.code_screen,
      {limit_m:2, held_code_samples:1, persistent_shift_restarts:0});
    assert.equal(codeSummary.common_reference_epochs, 5);
    const screenedCode = codeScreened.rows[3].pairs.find(row => row.satellite === "G13");
    assert.equal(screenedCode.smoothing_code_screen, "current_code_held");
    assert.equal(screenedCode.smoothed_ionosphere_free.sample_count, 3);
    assert.deepEqual(support(codeScreened.rows[3], "ionosphere_free_smoothed_fix").epochs_by_satellite.G13, [[0, 3]]);
    assert.deepEqual(support(codeScreened.rows[4], "ionosphere_free_smoothed_fix").epochs_by_satellite.G13, [[0, 2], [4, 4]]);
    assert.deepEqual(codeBaseline.rows.map(row => row.ionosphere_free_fix),
      codeScreened.rows.map(row => row.ionosphere_free_fix));
    assert.ok(codeSummary.smoothed_p95_m[2] < 0.02);
    assert.ok(codeBaseline.ionosphere_free_carrier_smoothing.smoothed_p95_m[2] > 1);
    assert.match(await field("dual-smoothing-result").textContent(), /暂缓码样本 1 · 持续偏移后重启 0/);
    t.diagnostic(`Mid-arc code impulse IF 3D P95 ${codeBaseline.ionosphere_free_carrier_smoothing.smoothed_p95_m[2]} → ${codeSummary.smoothed_p95_m[2]} m`);

    // A one-second window allows a fresh update after each overlap.
    for (const [name, value] of [["dual-smoothing-startup-limit", ""], ["dual-smoothing-code-limit", ""], ["dual-smoothing-window", "1"]]) {
      await field(name).evaluate((input, value) => {
        input.value = value;
        input.dispatchEvent(new Event("change"));
      }, value);
    }
    const shortWindow = await solveFixture(alternatingNoise);
    const shortRows = shortWindow.dual_frequency_comparison.rows;
    assert.deepEqual(shortWindow.epochs[0].rinex_observations.epochs_by_satellite.G03, [[0, 0]]);
    assert.deepEqual(support(shortRows[3], "ionosphere_free_smoothed_fix").epochs_by_satellite.G13, [[2, 3]]);
    const manifest = inertialFromRinex(shortRows);
    const replay = input => page.evaluate(async input => {
      const { calculateSimulationCore } = await import("/reports/navigation-core.mjs");
      return calculateSimulationCore("satellite_position_replay", {manifest_json:JSON.stringify(input)});
    }, input);
    const tracked = (await replay(manifest)).inertial_comparison;
    assert.deepEqual(tracked.inertial_observation_reuse.gnss,
      {applied_with_ids:3, applied_without_ids:0, overlapping_fixes_rejected:2});
    for (const fix of manifest.satellite_replay.gnss.solutions) delete fix.rinex_observations;
    const untracked = (await replay(manifest)).inertial_comparison;
    assert.equal(untracked.inertial_observation_reuse.gnss.applied_without_ids, 5);
    // Each later smoothed fix would also contain a record from the prior epoch.
    // Using its raw dual-code position supplies a disjoint record at that epoch.
    const fresh = (await replay(inertialFromRinex(shortRows, index => index === 0))).inertial_comparison;
    assert.deepEqual(fresh.inertial_observation_reuse.gnss,
      {applied_with_ids:5, applied_without_ids:0, overlapping_fixes_rejected:0});
    for (const report of [untracked, tracked, fresh]) {
      assert.equal(report.overview.inertial_aided.admitted_fixes, 21);
      assert.equal(report.overview.inertial_aided.scored_fixes, 21);
    }
    const p95 = report => report.overview.inertial_aided.position_error_bands.p95_position_error_bands_m[2][0];
    const lastSigmaY = report => report.overview.inertial_continuity.last.modeled_sigma_ecef_m[1];
    t.diagnostic("RINEX→ESKF synthetic 3D P95, untracked / screened / fresh raw fallbacks " +
      [untracked, tracked, fresh].map(report => p95(report).toFixed(6)).join(" / ") + " m. Final Y sigma " +
      [untracked, tracked, fresh].map(report => lastSigmaY(report).toFixed(6)).join(" / ") + " m. Available windows " +
      tracked.overview.inertial_aided.admitted_fixes + "/26.");

    await compareDual(false);
    for (const [name, value] of [["tdcp-limit", "5"], ["tdcp-doppler-limit", "0.2"], ["smoothing-window", "1"]]) {
      await field(name).evaluate((input, value) => {
        input.value = value;
        input.dispatchEvent(new Event("change"));
      }, value);
    }
    const singleObs = alternatingNoise.replace("L1W L2W D1W D2W", "L1C L2W D1C D2W");
    const single = await solveFixture(singleObs);
    const oneFrequency = single.epochs[2].carrier_smoothing;
    assert.equal(oneFrequency.rank, 3);
    assert.equal(oneFrequency.uncertainty.formal_position_covariance_ecef_m2.length, 3);
    assert.deepEqual(oneFrequency.rinex_observations.epochs_by_satellite.G03, [[1, 2]]);
    assert.equal(oneFrequency.rinex_observations.observation_sha256,
      createHash("sha256").update(singleObs).digest("hex"));
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});
