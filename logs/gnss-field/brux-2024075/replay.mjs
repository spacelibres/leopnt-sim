import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import fs from "node:fs";
import { open } from "node:fs/promises";
import { gunzipSync } from "node:zlib";
import { geodetic, geoidGrid } from "../../../viewer/web/reports/geoid.mjs";
import { calculateSimulationCore, receiverModuleSha256 } from "../../../viewer/web/reports/navigation-core.mjs";

const archive = "logs/gnss-field/brux-2024075/";
const raw = archive + "input/";
const temp = "target/gnss-field-brux-2024075/";
const requested = process.argv[2];
assert(["baseline", "iono", "weather", "all", "dual"].includes(requested),
  "Usage: node --max-old-space-size=4096 logs/gnss-field/brux-2024075/replay.mjs MODE");
const date = Date.UTC(2024, 2, 15);
const julianYearMs = 365.25 * 86_400_000;
const deltaTimeYears = (date + 43_200_000 - Date.UTC(2015, 0, 1)) / julianYearMs;
const read = path => fs.readFileSync(path, "utf8");
const json = path => JSON.parse(read(path));
const save = (path, object) => fs.writeFileSync(path, JSON.stringify(object, null, 2) + "\n");
const evidence = path => {
  const bytes = fs.readFileSync(path);
  return {path, bytes: bytes.length, sha256: createHash("sha256").update(bytes).digest("hex")};
};

const sscPath = raw + "EUR0EXPSNX_1996001_2024006_00U_SOL_IGS20.SSC";
const crdPath = raw + "EUR0EXPSNX_1996001_2024006_00U_SOL.CRD";
const stationPath = raw + "BRUX00BEL.log";
const discontinuityPath = raw + "EPN_discontinuities.snx";
assert.match(read(discontinuityPath), /^ BRUX  A    4 P 21:110:30780 00:000:00000 P -\s*$/m);
const definitions = read(sscPath).split(/\r?\n/);
const markerRow = definitions.findIndex(line => /^13101M010 BRUX\s+GPS BRUX.*\s4 21:111:00000 24:006:86370 15:001:00000$/.test(line));
assert(markerRow > 0);
const markerAtReferenceEpoch = definitions[markerRow].trim().split(/\s+/).slice(4, 7).map(Number);
const velocityMPerYear = definitions[markerRow + 1].trim().split(/\s+/).slice(1, 4).map(Number);
const confirmedEpoch = read(crdPath);
assert.match(confirmedEpoch, /EPOCH: 2015-01-01/);
assert.deepEqual(confirmedEpoch.split(/\r?\n/).find(line => /BRUX 13101M010/.test(line))
  .trim().split(/\s+/).slice(3, 6).map(Number), markerAtReferenceEpoch);
const marker = markerAtReferenceEpoch.map((x, axis) => x + velocityMPerYear[axis] * deltaTimeYears);
const obsPath = temp + "observation.rnx";
const observation = read(obsPath);
const dayHeader = observation.slice(0, observation.indexOf("END OF HEADER") + 13);
assert.match(dayHeader, /TIME OF FIRST OBS/);
assert.match(dayHeader, /2024\s+3\s+15\s+0\s+0\s+0\.0000000\s+GPS\s+TIME OF FIRST OBS/);
assert.match(dayHeader, /^\s+30\.000\s+INTERVAL\s*$/m);
assert.doesNotMatch(dayHeader, /RCV CLOCK OFFS APPL/);
const recordedEpochs = observation.split(/\r?\n/).filter(line => line.startsWith(">"));
assert.equal(recordedEpochs.length, 2880);
assert(recordedEpochs.every(line => line.slice(41).trim() === ""),
  "Original OBS contains a per-epoch receiver clock field");
const [up, east, north] = dayHeader.split(/\r?\n/).find(row => row.includes("ANTENNA: DELTA H/E/N")).slice(0, 60).trim().split(/\s+/).map(Number);
assert.deepEqual([up, east, north], [0.4689, 0, 0.001]);
const siteLog = read(stationPath);
const activeAntenna = siteLog.match(/4\.10 Antenna Type[\s\S]*?(?=\n4\.x)/)?.[0];
assert.match(activeAntenna, /JAVRINGANT_DM\s+SCIS/);
assert.match(activeAntenna, /Up Ecc\. \(m\)\s+: 0\.4689/);
assert.match(activeAntenna, /North Ecc\(m\)\s+: 0\.0010/);
assert.match(activeAntenna, /East Ecc\(m\)\s+: 0\.0000/);
const markerGeo = geodetic(marker);
const lat = markerGeo.lat * Math.PI / 180;
const lon = markerGeo.lon * Math.PI / 180;
const enuBasis = [
  [-Math.sin(lon), Math.cos(lon), 0],
  [-Math.sin(lat) * Math.cos(lon), -Math.sin(lat) * Math.sin(lon), Math.cos(lat)],
  [Math.cos(lat) * Math.cos(lon), Math.cos(lat) * Math.sin(lon), Math.sin(lat)],
];
const antennaEcefM = marker.map((x, axis) => x + enuBasis[0][axis] * east
  + enuBasis[1][axis] * north + enuBasis[2][axis] * up);
const arp = geodetic(antennaEcefM);
const reference = {latitude_deg: arp.lat, longitude_deg: arp.lon, ellipsoid_height_m: arp.h};

const gridDir = "viewer/web/reports/egm2008/";
const file = await open(gridDir + "us_nga_egm08_25.tif", "r");
const grid = geoidGrid(json(gridDir + "index.json"), async (offset, length) => {
  const bytes = Buffer.alloc(length);
  const result = await file.read(bytes, 0, length, offset);
  assert.equal(result.bytesRead, length);
  return bytes;
});
assert(await grid.prefetch(arp.lat, arp.lon));
const undulation = grid.query(arp.lat, arp.lon).value;
await file.close();
const weatherStationsPath = raw + "RMI-stations.geojson";
const weatherStation = json(weatherStationsPath).features.find(row => row.properties.code === 6447);
assert.equal(weatherStation.properties.name, "UCCLE");
const metAltitude = weatherStation.properties.altitude;
const approximateArpOrthometricM = arp.h - undulation;
const antennaMinusStationHeightM = approximateArpOrthometricM - metAltitude;
assert(Math.abs(antennaMinusStationHeightM) < 30);
const weatherDistM = Math.hypot(
  (arp.lon - weatherStation.geometry.coordinates[0]) * Math.cos(lat),
  arp.lat - weatherStation.geometry.coordinates[1],
) * (Math.PI / 180) * 6371008.8;
assert(weatherDistM < 300);

const weatherFile = raw + "RMI-Uccle-10min.geojson";
const weatherFeatures = json(weatherFile).features.map(feature => feature.properties);
const gpsOriginUtcMs = Date.UTC(1980, 0, 6);
const utcToGps = iso => (Date.parse(iso) - gpsOriginUtcMs) / 1000 + 18;
const pressureQc = ["TEMP_DRY_SHELTER_AVG", "HUMIDITY_REL_SHELTER_AVG", "PRESSURE"];
const weather = weatherFeatures.map(row => {
  assert.equal(row.code, 6447);
  assert(pressureQc.every(field => JSON.parse(row.qc_flags).validated[field] === true));
  assert(Number.isFinite(row.temp_dry_shelter_avg) && Number.isFinite(row.pressure)
    && row.humidity_rel_shelter_avg >= 0 && row.humidity_rel_shelter_avg <= 100);
  const tC = row.temp_dry_shelter_avg;
  const tK = tC + 273.15;
  const eHpa = 6.112 * Math.exp(17.67 * tC / (tC + 243.5)) * row.humidity_rel_shelter_avg / 100;
  const tVirtualK = tK / (1 - (1 - 0.622) * eHpa / row.pressure);
  const pressureFactor = Math.exp(-9.80665 * antennaMinusStationHeightM / (287.05 * tVirtualK));
  const gps = utcToGps(row.timestamp);
  return {
    source: "RMI UCCLE 6447 AWS checked 10-min observations " + row.timestamp,
    available_gps_s: gps,
    valid_from_gps_s: gps,
    valid_until_gps_s: gps + 600,
    pressure_hpa: row.pressure * pressureFactor,
    temperature_k: tK,
    vapor_pressure_hpa: eHpa * pressureFactor,
  };
});
assert.equal(weather.length, 148);
assert(weather.every((row, index) => index === 0 || row.valid_from_gps_s === weather[index - 1].valid_until_gps_s));
save(archive + "reference-and-weather.json", {
  station: "BRUX00BEL",
  status: "available", provenance: "derived",
  reference_solution: "EPN C2295 hybrid IGS20, station solution 4, based on observations through 2024-01-06",
  reference_epoch: "2015-01-01", prediction_epoch_gpst: "2024-03-15T12:00:00",
  reference_arp: reference, markerAtReferenceEpoch, velocityMPerYear, marker,
  antennaEcefM, marker_to_arp_enu_m: [east,north,up], observation_header_antenna_offset_matches_site_log: true,
  weather_station: weatherStation.properties, horizontal_separation_m_approximate: weatherDistM,
  antenna_egm2008_undulation_m: undulation,
  antenna_egm2008_orthometric_height_m_approximate: approximateArpOrthometricM,
  antenna_height_minus_weather_station_elevation_m_approximate: antennaMinusStationHeightM,
  weather_use_scope: "offline 10-minute hold from measurement label; no proven publication availability; approximate reduction to ARP height",
  weather,
});

const navArchives = [
  raw + "BRDM00DLR_S_20240740000_01D_MN.rnx.gz",
  raw + "BRDM00DLR_S_20240750000_01D_MN.rnx.gz",
];
const spectra = [temp + "navigation-074.rnx", temp + "navigation.rnx"];
navArchives.forEach((file, index) => fs.writeFileSync(spectra[index], gunzipSync(fs.readFileSync(file))));
const navigation = spectra.map(read);
const commonInput = { observation, navigation, static_reference: reference };
const isFour = requested === "all";
const hasWeather = requested === "all" || requested === "weather";
const hasIono = requested === "all" || requested === "iono";
const input = {
  ...commonInput, gps_ionosphere: hasIono, bds_ionosphere: hasIono,
  troposphere: hasWeather ? weather : null,
  compare_atmosphere: isFour, compare_dual_frequency: requested !== "baseline",
};
const wasmHash = await receiverModuleSha256();
assert.match(wasmHash, /^[a-f0-9]{64}$/);
console.error("solving", requested, "on whole BRUX day");
const computed = calculateSimulationCore("solve_gnss_rinex_observations", {input, runtime_wasm_sha256: wasmHash});
const withoutDetails = (value, keys) => value && Object.fromEntries(Object.entries(value).filter(([key]) => !keys.includes(key)));
const summary = {
  mode: requested, runtime_wasm_sha256: wasmHash, navigation_inputs: spectra.map(evidence),
  observation_file: evidence(obsPath), reference_arp: reference,
  available_epochs: computed.available_epochs, compared_epochs: computed.compared_epochs,
  reference_p95_3d_m: computed.reference_p95_3d_m,
  navigation_availability: computed.navigation_availability,
  field_validation: computed.field_validation,
  gps_ionosphere: computed.gps_ionosphere, bds_ionosphere: computed.bds_ionosphere,
  troposphere: computed.troposphere, atmosphere_comparison: computed.atmosphere_comparison,
  dual_frequency_comparison: withoutDetails(computed.dual_frequency_comparison, ["rows", "code_multipath"]),
};
const traceRows = rows => rows.map(row => ({
  gps_seconds: row.gps_seconds, gps_picoseconds: row.gps_picoseconds, reference_error: row.reference_error,
  geometry: row.ranges.filter(range => range.used).map(range => [range.id, range.ephemeris_toe_gps_s, range.code]),
  iono_coverage: row.ranges.filter(range => range.used && range.ionospheric_delay_m != null).length,
  tropo_coverage: row.ranges.filter(range => range.used && range.tropospheric_delay != null).length,
  weather_reason: row.troposphere?.reason ?? null,
}));
const epochTrace = temp + requested + "-epochs.json";
save(epochTrace, traceRows(computed.epochs));
summary.epoch_trace = evidence(epochTrace);
save(archive + requested + "-summary.json", summary);
console.log(JSON.stringify({
  mode: requested, available: summary.available_epochs, scored: summary.compared_epochs,
  p95: summary.reference_p95_3d_m, arp: reference,
  weatherDistM, metAltitude, antennaMinusStationHeightM,
  dual_keys: Object.keys(summary.dual_frequency_comparison ?? {}),
}));
