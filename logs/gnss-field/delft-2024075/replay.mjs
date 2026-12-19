import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { open } from "node:fs/promises";
import { gunzipSync } from "node:zlib";
import { geodetic, geoidGrid } from "../../../viewer/web/reports/geoid.mjs";
import { calculateSimulationCore, receiverModuleSha256 } from "../../../viewer/web/reports/navigation-core.mjs";

const archive = "logs/gnss-field/delft-2024075/";
const weatherMode = process.argv[2] ?? "full";
assert(["full", "pressure-only"].includes(weatherMode));
const shared = "logs/gnss-field/brux-2024075/input/";
const rawObs = `${archive}input/DLF100NLD_R_20240750000_01D_30S_MO.crx.gz`;
const obs = "target/gnss-field-delft-2024075/observation.rnx";
const met = `${archive}input/NOAA-Rotterdam-2024.gz`;
const station = `${archive}input/DLF100NLD.log`;
const ssc = `${shared}EUR0EXPSNX_1996001_2024006_00U_SOL_IGS20.SSC`;
const crd = `${shared}EUR0EXPSNX_1996001_2024006_00U_SOL.CRD`;
const discontinuity = `${shared}EPN_discontinuities.snx`;
const nav = ["074", "075"].map(day => `${shared}BRDM00DLR_S_2024${day}0000_01D_MN.rnx.gz`);
const read = path => readFileSync(path, "utf8");
const save = (path, value) => writeFileSync(path, `${JSON.stringify(value, null, 2)}\n`);
const evidence = path => {
  const bytes = readFileSync(path);
  return { path, bytes: bytes.length, sha256: createHash("sha256").update(bytes).digest("hex") };
};

const observation = read(obs);
const header = observation.slice(0, observation.indexOf("END OF HEADER"));
assert.match(header, /DLF100NLD\s+MARKER NAME/);
assert.match(header, /10030006\s+LEIAR25\.R3\s+LEIT\s+ANT # \/ TYPE/);
assert.match(header, /0\.0000\s+0\.0000\s+0\.0000\s+ANTENNA: DELTA H\/E\/N/);
assert.match(header, /^\s+30\.000\s+INTERVAL\s*$/m);
assert.match(header, /2024\s+3\s+15\s+0\s+0\s+0\.0000000\s+GPS\s+TIME OF FIRST OBS/);
assert.doesNotMatch(header, /RCV CLOCK OFFS APPL/);
const originalEpochs = observation.split(/\r?\n/).filter(line => line.startsWith(">"));
assert.equal(originalEpochs.length, 2880);
assert(originalEpochs.every(line => /^[-+]?\d*\.\d{12}$/.test(line.slice(41).trim())));

const antenna = read(station).match(/4\.1\s+Antenna Type[\s\S]*?(?=\r?\n4\.x)/)?.[0];
assert.match(antenna, /LEIAR25\.R3\s+LEIT/);
assert.match(antenna, /Serial Number\s+: 10030006/);
for (const direction of ["Up", "North", "East"]) {
  assert.match(antenna, new RegExp(`Marker->ARP ${direction} Ecc\\.?\\s*\\(m\\)\\s+:\\s+0\\.0000`));
}
assert.match(antenna, /Date Installed\s+: 2011-04-15/);
assert.match(read(discontinuity), /^ DLF1  A    2 P 22:331:00000 00:000:00000 P -\s*$/m);
const sscLines = read(ssc).split(/\r?\n/);
const coordinateLine = sscLines.findIndex(line => /^13502M009 DLF1\s+GPS DLF1.*\s2 22:331:00000 24:007:00000 15:001:00000$/.test(line));
assert(coordinateLine >= 0);
const referenceEcef = sscLines[coordinateLine].trim().split(/\s+/).slice(4, 7).map(Number);
const velocity = sscLines[coordinateLine + 1].trim().split(/\s+/).slice(1, 4).map(Number);
const crdText = read(crd);
assert.match(crdText, /EPOCH: 2015-01-01/);
assert.deepEqual(crdText.split(/\r?\n/).find(line => /DLF1 13502M009/.test(line))
  .trim().split(/\s+/).slice(3, 6).map(Number), referenceEcef);
const elapsedYears = (Date.UTC(2024, 2, 15, 12) - Date.UTC(2015, 0, 1)) / (365.25 * 86_400_000);
const arpEcef = referenceEcef.map((axis, index) => axis + velocity[index] * elapsedYears);
const arp = geodetic(arpEcef);
const staticReference = { latitude_deg: arp.lat, longitude_deg: arp.lon, ellipsoid_height_m: arp.h };

const gridDir = "viewer/web/reports/egm2008/";
const geoidFile = await open(`${gridDir}us_nga_egm08_25.tif`, "r");
const grid = geoidGrid(JSON.parse(read(`${gridDir}index.json`)), async (offset, length) => {
  const bytes = Buffer.alloc(length);
  assert.equal((await geoidFile.read(bytes, 0, length, offset)).bytesRead, length);
  return bytes;
});
assert(await grid.prefetch(arp.lat, arp.lon));
const arpHeight = arp.h - grid.query(arp.lat, arp.lon).value;
await geoidFile.close();

// KNMI TR25-01 Appendix C gives the station elevation. TR357 Table B.1 gives location.
const weatherStation = { name: "KNMI Rotterdam Airport", wmo: "06344", isd: "063440-99999",
  latitude_deg: 51.96066736, longitude_deg: 4.44690051, published_elevation_m: -4.30 };
const heightDifference = arpHeight - weatherStation.published_elevation_m;
const radians = Math.PI / 180;
const horizontalSeparation = 6371008.8 * radians * Math.hypot(arp.lat - weatherStation.latitude_deg,
  (arp.lon - weatherStation.longitude_deg) * Math.cos(arp.lat * radians));
const gpsOrigin = Date.UTC(1980, 0, 6);
const weather = [];
for (const row of gunzipSync(readFileSync(met)).toString("utf8").split(/\r?\n/)) {
  const label = row.slice(15, 27);
  if (label < "202403142300" || label > "202403160000" || row.slice(41, 46) !== "FM-12") continue;
  assert.equal(row.slice(4, 15), "06344099999");
  assert.equal(Number(row.slice(0, 4)) + 105, row.length);
  const pressure = row.slice(108).match(/MA1\d{6}(\d{5})1/);
  assert(pressure && Number(pressure[1]) < 99999 && row[92] === "1" && row[98] === "1");
  const pressureHpa = Number(pressure[1]) / 10;
  const temperatureC = Number(row.slice(87, 92)) / 10;
  const dewPointC = Number(row.slice(93, 98)) / 10;
  assert(temperatureC >= dewPointC && temperatureC < 50 && dewPointC > -50);
  const temperatureK = temperatureC + 273.15;
  const vaporPressureHpa = 6.112 * Math.exp(17.67 * dewPointC / (dewPointC + 243.5));
  const virtualTemperatureK = temperatureK / (1 - (1 - 0.622) * vaporPressureHpa / pressureHpa);
  const factor = Math.exp(-9.80665 * heightDifference / (287.05 * virtualTemperatureK));
  const stamp = `${label.slice(0, 4)}-${label.slice(4, 6)}-${label.slice(6, 8)}T${label.slice(8, 10)}:${label.slice(10, 12)}:00Z`;
  const gps = (Date.parse(stamp) - gpsOrigin) / 1000 + 18;
  weather.push({
    decoded: { utc: stamp, station_pressure_hpa: pressureHpa, dry_bulb_c: temperatureC, dew_point_c: dewPointC },
    model_input: { source: `KNMI Rotterdam Airport 06344 SYNOP FM-12 via NOAA ISD ${stamp}`,
      available_gps_s: gps, valid_from_gps_s: gps, valid_until_gps_s: gps + 3600,
      pressure_hpa: pressureHpa * factor, temperature_k: temperatureK, vapor_pressure_hpa: vaporPressureHpa * factor },
  });
}
assert.equal(weather.length, 26);
assert(weather.slice(1).every((item, index) => item.model_input.valid_from_gps_s === weather[index].model_input.valid_until_gps_s));
save(`${archive}reference-and-weather.json`, {
  station: "DLF100NLD", reference_source: "EPN C2295 hybrid IGS20 solution 2, observed through 2024-01-06",
  coordinate_reference_epoch: "2015-01-01", prediction_epoch_gpst: "2024-03-15T12:00:00",
  reference_arp: staticReference, reference_xyz_at_2015_m: referenceEcef, station_velocity_m_per_julian_year: velocity,
  arp_xyz_at_prediction_epoch_m: arpEcef, marker_to_arp_enu_m: [0, 0, 0],
  arp_egm2008_height_m_approximate: arpHeight, weather_station: weatherStation,
  weather_horizontal_separation_m_approximate: horizontalSeparation, arp_above_weather_station_m_approximate: heightDifference,
  weather_scope: "station-level SYNOP pressure, dry bulb and dew point pass ISD QC 1; past-value hourly hold for archive comparison; approximate atmospheric transfer across the measured baseline",
  weather,
});

const wasmHash = await receiverModuleSha256();
const weatherInput = weather.map(({ model_input }) => weatherMode === "full" ? model_input : {
  source: model_input.source,
  available_gps_s: model_input.available_gps_s,
  valid_from_gps_s: model_input.valid_from_gps_s,
  valid_until_gps_s: model_input.valid_until_gps_s,
  pressure_hpa: model_input.pressure_hpa,
});
const result = calculateSimulationCore("solve_gnss_rinex_observations", {
  runtime_wasm_sha256: wasmHash,
  input: { observation, navigation: nav.map(path => gunzipSync(readFileSync(path)).toString("utf8")),
    static_reference: staticReference, gps_ionosphere: true, bds_ionosphere: true,
    troposphere: weatherInput, compare_atmosphere: true },
});
assert.equal(result.epochs.length, originalEpochs.length);
const timeSource = result.epochs.filter(row => row.reference_epoch?.source === "rinex_epoch_receiver_clock_offset").length;
assert.equal(timeSource, originalEpochs.length);
const comparison = result.atmosphere_comparison;
assert(comparison.common_corrected_reference_epochs > 0);
assert(result.troposphere.hydrostatic_epochs > 0);
assert.equal(result.troposphere.wet_epochs, weatherMode === "full" ? result.troposphere.hydrostatic_epochs : 0);
const resultFile = weatherMode === "full" ? "static-comparison.json" : "pressure-only-comparison.json";
save(`${archive}${resultFile}`, {
  station: "DLF100NLD", observation_day_gpst: "2024-03-15", provenance: "derived",
  weather_mode: weatherMode,
  runtime_wasm_sha256: wasmHash, input_files: [rawObs, obs, station, ssc, crd, discontinuity, met, ...nav].map(evidence),
  navigation_availability: result.navigation_availability,
  epochs_with_rinex_receiver_clock_offset: timeSource,
  gps_ionosphere: result.gps_ionosphere, bds_ionosphere: result.bds_ionosphere,
  troposphere: result.troposphere, atmosphere_comparison: comparison,
});
console.log(comparison.common_corrected_reference_epochs, comparison.runs.map(run =>
  [run.mode, run.available_epochs, run.common_position_errors.p95_m]));
