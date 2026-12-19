import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { open } from "node:fs/promises";
import { gunzipSync } from "node:zlib";
import { geoidGrid } from "../../../viewer/web/reports/geoid.mjs";
import { calculateSimulationCore, receiverModuleSha256 } from "../../../viewer/web/reports/navigation-core.mjs";

const folder = "logs/gnss-field/storm-2024132/";
const broadcastFile = folder + "delft-2024132.json";
const metFile = "logs/gnss-field/delft-2024075/input/NOAA-Rotterdam-2024.gz";
const priorFile = "logs/gnss-field/delft-2024075/reference-and-weather.json";
const gridDir = "viewer/web/reports/egm2008/";
const read = path => readFileSync(path, "utf8");
const hash = path => createHash("sha256").update(readFileSync(path)).digest("hex");
const reference = JSON.parse(read(broadcastFile));
const archivePrior = JSON.parse(read(priorFile));
const { station, observation_day_gpst: day, reference: coordinates } = reference;
assert.equal(station, "DLF100NLD");
assert.equal(day, "2024-05-11");
const runtimeHash = await receiverModuleSha256();
assert.equal(runtimeHash, reference.runtime_wasm_sha256);
for (const { path, sha256 } of reference.inputs) assert.equal(hash(path), sha256);
const { latitude_deg: lat, longitude_deg: lon, ellipsoid_height_m: height } = coordinates;
const file = await open(gridDir + "us_nga_egm08_25.tif", "r");
const grid = geoidGrid(JSON.parse(read(gridDir + "index.json")), async (offset, length) => {
  const bytes = Buffer.alloc(length);
  assert.equal((await file.read(bytes, 0, length, offset)).bytesRead, length);
  return bytes;
});
assert(await grid.prefetch(lat, lon));
const geoidM = grid.query(lat, lon).value;
await file.close();
const weatherStation = archivePrior.weather_station;
assert.equal(weatherStation.isd, "063440-99999");
const heightDifference = height - geoidM - weatherStation.published_elevation_m;
const radians = Math.PI / 180;
const horizontalSeparation = 6371008.8 * radians * Math.hypot(lat - weatherStation.latitude_deg,
  (lon - weatherStation.longitude_deg) * Math.cos(lat * radians));

const gpsOrigin = Date.UTC(1980, 0, 6);
const weather = [];
for (const row of gunzipSync(readFileSync(metFile)).toString("utf8").split(/\r?\n/)) {
  const label = row.slice(15, 27);
  if (label < "202405102300" || label > "202405120000" || row.slice(41, 46) !== "FM-12") continue;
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
  const utc = `${label.slice(0, 4)}-${label.slice(4, 6)}-${label.slice(6, 8)}T${label.slice(8, 10)}:${label.slice(10, 12)}:00Z`;
  const gps = (Date.parse(utc) - gpsOrigin) / 1000 + 18;
  weather.push({
    decoded: { utc, station_pressure_hpa: pressureHpa, dry_bulb_c: temperatureC, dew_point_c: dewPointC },
    model_input: {
      source: `KNMI Rotterdam Airport 06344 SYNOP FM-12 via NOAA ISD ${utc}`,
      available_gps_s: gps, valid_from_gps_s: gps, valid_until_gps_s: gps + 3600,
      pressure_hpa: pressureHpa * factor, temperature_k: temperatureK, vapor_pressure_hpa: vaporPressureHpa * factor,
    },
  });
}
assert.equal(weather.length, 26);
assert(weather.slice(1).every((item, index) =>
  item.model_input.valid_from_gps_s === weather[index].model_input.valid_until_gps_s));

const observationPath = reference.inputs.find(row => row.path.endsWith(".rnx")).path;
const navigationPaths = reference.inputs.filter(row => row.path.endsWith("_MN.rnx.gz")).map(row => row.path);
assert.equal(navigationPaths.length, 2);
const { minimum_elevation_deg, code_residual_limit_m } = reference.settings;
const input = {
  observation: read(observationPath),
  navigation: navigationPaths.map(path => gunzipSync(readFileSync(path)).toString("utf8")),
  static_reference: { latitude_deg: lat, longitude_deg: lon, ellipsoid_height_m: height },
  minimum_elevation_deg, code_residual_limit_m, gps_ionosphere: true, bds_ionosphere: true,
  compare_atmosphere: true,
};
function compare(troposphere) {
  const result = calculateSimulationCore("solve_gnss_rinex_observations", {
    input: { ...input, troposphere },
    runtime_wasm_sha256: runtimeHash,
  });
  assert.equal(result.epochs.length, 2880);
  assert(result.epochs.every(row => row.reference_epoch?.source === "rinex_epoch_receiver_clock_offset"));
  assert(result.atmosphere_comparison.common_corrected_reference_epochs > 0);
  const report = result.atmosphere_comparison;
  assert.equal(report.runs[1].available_epochs, reference.modes.both.coverage.position_fixes);
  return {
    navigation_availability: result.navigation_availability,
    troposphere: result.troposphere,
    atmosphere_comparison: report,
  };
}
const full = compare(weather.map(row => row.model_input));
const pressureOnly = compare(weather.map(({ model_input: { temperature_k, vapor_pressure_hpa, ...pressure } }) => pressure));
assert(full.troposphere.wet_epochs > 0 && full.troposphere.wet_epochs === full.troposphere.hydrostatic_epochs);
assert.equal(pressureOnly.troposphere.wet_epochs, 0);
assert.equal(pressureOnly.troposphere.hydrostatic_epochs, full.troposphere.hydrostatic_epochs);
const output = {
  station, observation_day_gpst: day, provenance: "derived", runtime_wasm_sha256: runtimeHash,
  input_files: [broadcastFile, metFile, priorFile, gridDir + "index.json", ...navigationPaths, observationPath]
    .map(path => ({ path, sha256: hash(path) })),
  cutoffs: { minimum_elevation_deg, code_residual_limit_m },
  reference: coordinates,
  decoded_obs_epochs_with_receiver_clock_offset: 2880,
  weather_station: weatherStation,
  gnss_arp_above_weather_station_m_approximate: heightDifference,
  weather_horizontal_separation_m_approximate: horizontalSeparation,
  archive_weather_scope: "SYNOP measurement times with +18 s UTC-to-GPST and a forward one-hour hold. Independent weather publication and receiver ingestion times are unavailable.",
  weather,
  full,
  pressure_only: pressureOnly,
};
writeFileSync(folder + "delft-2024132-weather.json", JSON.stringify(output, null, 2) + "\n");
for (const [caseName, report] of Object.entries({ full, pressureOnly })) {
  console.log(caseName, report.atmosphere_comparison.common_corrected_reference_epochs,
    report.atmosphere_comparison.runs.map(run => [run.mode, run.available_epochs, run.common_position_errors.p95_m]));
}
