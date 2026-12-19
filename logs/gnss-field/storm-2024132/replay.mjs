import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { gunzipSync } from "node:zlib";
import { geodetic } from "../../../viewer/web/reports/geoid.mjs";
import { calculateSimulationCore, receiverModuleSha256 } from "../../../viewer/web/reports/navigation-core.mjs";

const [site, doy] = process.argv.slice(2);
const stations = { brux: "BRUX00BEL", delft: "DLF100NLD", jfng: "JFNG00CHN" };
const days = { "075": "2024-03-15", "132": "2024-05-11" };
assert(Object.hasOwn(stations, site) && Object.hasOwn(days, doy), "usage: replay.mjs brux|delft|jfng 075|132");
const day = days[doy];
const name = stations[site];
const root = "logs/gnss-field/";
const archive = root + "storm-2024132/";
const storm = doy === "132";
const decoded = storm ? `target/gnss-field-storm-2024132/${name}.rnx` :
  `target/gnss-field-${site}-2024075/observation.rnx`;
const marchDecoded = `target/gnss-field-${site}-2024075/observation.rnx`;
const inputName = `${name}_R_2024${doy}0000_01D_30S_MO.crx.gz`;
const obsInput = `${storm ? archive : root + site + "-2024075/"}input/${inputName}`;
const navDays = storm ? ["131", "132"] : ["074", "075"];
const navInputs = navDays.map(navDay =>
  `${storm ? archive : root + "bds-2024075/"}input/BRD400DLR_S_2024${navDay}0000_01D_MN.rnx.gz`);
const referenceInput = `${root}${site}-2024075/reference-and-weather.json`;
const discontinuityInput = site === "jfng" ? root + "jfng-2024075/input/soln_IGS20.snx" :
  root + "brux-2024075/input/EPN_discontinuities.snx";
const signature = path => ({
  path,
  sha256: createHash("sha256").update(readFileSync(path)).digest("hex"),
});

function headerFields(observation) {
  const header = observation.slice(0, observation.indexOf("END OF HEADER")).split(/\r?\n/);
  const read = label => {
    const row = header.find(line => line.slice(60).trim() === label);
    assert(row, `Missing observation header field ${label}`);
    return row.slice(0, 60).trim();
  };
  const [height, east, north] = read("ANTENNA: DELTA H/E/N").split(/\s+/).map(Number);
  assert([height, east, north].every(Number.isFinite));
  return {
    marker: read("MARKER NAME"),
    domes: read("MARKER NUMBER"),
    receiver: read("REC # / TYPE / VERS"),
    antenna: read("ANT # / TYPE"),
    eccentricity: [east, north, height],
    first_observation: read("TIME OF FIRST OBS"),
  };
}

const source = JSON.parse(readFileSync(referenceInput));
const { marker, first_observation, ...equipment } = headerFields(readFileSync(decoded, "utf8"));
const { marker: marchMarker, first_observation: marchFirst, ...marchEquipment } =
  headerFields(readFileSync(marchDecoded, "utf8"));
assert.deepEqual(equipment, marchEquipment);
assert([name, name.slice(0, 4)].includes(marker));
assert([name, name.slice(0, 4)].includes(marchMarker));
assert.match(marchFirst, /2024\s+3\s+15\b.*GPS$/);
assert.match(first_observation, /GPS$/);
assert.deepEqual(first_observation.split(/\s+/).slice(0, 3).map(Number), day.split("-").map(Number));
assert.deepEqual(equipment.eccentricity, source.marker_to_arp_enu_m ?? source.marker_to_arp_offset_m);
const coordinateSolution = site === "brux" ? 4 : site === "delft" ? 2 : 1;
const validity = readFileSync(discontinuityInput, "utf8").split(/\r?\n/)
  .map(line => /^\s*(\w{4})\s+A\s+(\d+)\s+P\s+(\d\d:\d{3}:\d{5})\s+(00:000:00000)\b/.exec(line))
  .find(match => match?.[1] === name.slice(0, 4) && Number(match[2]) === coordinateSolution);
assert(validity && (validity[3] === "00:000:00000" || validity[3].slice(0, 2) < "24"));

function referenceAt(date) {
  const epoch = source.reference_epoch ?? source.coordinate_reference_epoch ?? source.input_coordinate_epoch;
  const years = (Date.parse(`${date}T12:00:00Z`) - Date.parse(epoch)) / (365.25 * 86400 * 1000);
  const marker = (source.markerAtReferenceEpoch ?? source.reference_xyz_at_2015_m).map(
    (axis, i) => axis + years * (source.velocityMPerYear ?? source.station_velocity_m_per_julian_year)[i],
  );
  const { lat, lon } = geodetic(marker);
  const latitude = lat * Math.PI / 180;
  const longitude = lon * Math.PI / 180;
  const [e, n, u] = equipment.eccentricity;
  const horizontal = u * Math.cos(latitude) - n * Math.sin(latitude);
  const corrections = [
    Math.cos(longitude) * horizontal - e * Math.sin(longitude),
    Math.sin(longitude) * horizontal + e * Math.cos(longitude),
    n * Math.cos(latitude) + u * Math.sin(latitude),
  ];
  const arp = marker.map((coordinate, i) => coordinate + corrections[i]);
  const converted = geodetic(arp);
  return {
    arp,
    location: { latitude_deg: converted.lat, longitude_deg: converted.lon, ellipsoid_height_m: converted.h },
  };
}

const march = referenceAt(days["075"]);
const marchArp = source.antennaEcefM ?? source.arp_xyz_at_prediction_epoch_m ?? source.arp_xyz_at_evaluation_epoch_m;
assert(Math.hypot(...march.arp.map((coordinate, i) => coordinate - marchArp[i])) < 0.00001);
const reference = referenceAt(day);
const gpsEpoch = Date.UTC(1980, 0, 6);
const start = (Date.parse(day) - gpsEpoch) / 1000;
const observation = readFileSync(decoded, "utf8");
const navigation = navInputs.map(path => gunzipSync(readFileSync(path)).toString("utf8"));
const ionSources = { G: new Set(), C: new Set() };
for (const nav of navigation) {
  const lines = nav.split(/\r?\n/);
  assert.match(lines[0], /^\s+4\.00\s+NAVIGATION DATA/);
  assert(nav.includes("https://doi.org/10.57677/BRD400DLR"));
  for (const [index, line] of lines.entries()) {
    const descriptor = /^> ION ([GC])(\d{2}) (LNAV|CNVX|D1D2)\s*$/.exec(line);
    if (!descriptor) continue;
    const [, constellation, prn, message] = descriptor;
    if (constellation === "G" ? message === "D1D2" : message !== "D1D2") continue;
    const [year, month, date, hour, minute, second] = lines[index + 1].slice(4, 23).trim().split(/\s+/).map(Number);
    const gps = (Date.UTC(year, month - 1, date, hour, minute, second) - gpsEpoch) / 1000 +
      (constellation === "C" ? 14 : 0);
    assert(Number.isFinite(gps));
    ionSources[constellation].add(`${Number(prn)}/${gps}`);
  }
}
assert(ionSources.G.size > 0 && ionSources.C.size > 0);
const runtimeHash = await receiverModuleSha256();
assert.match(runtimeHash, /^[a-f0-9]{64}$/);
const settings = { minimum_elevation_deg: 15, code_residual_limit_m: 20 };

function stats(values) {
  if (!values.length) return null;
  const sorted = values.slice().sort((a, b) => a - b);
  const n = sorted.length;
  return {
    n,
    p95: sorted[Math.ceil(0.95 * n) - 1],
    rmse: Math.sqrt(sorted.reduce((sum, value) => sum + value * value, 0) / n),
    max: sorted[n - 1],
  };
}

function accuracy(rows) {
  return {
    horizontal_m: stats(rows.map(row => row.error.horizontal_m)),
    vertical_absolute_m: stats(rows.map(row => Math.abs(row.error.up_m))),
    spatial_m: stats(rows.map(row => row.error.spatial_m)),
  };
}

const effects = { neither: [], gps: ["G"], bds: ["C"], both: ["G", "C"] };
const models = { G: "gps_ionosphere", C: "bds_ionosphere" };
function solve(mode) {
  const result = calculateSimulationCore("solve_gnss_rinex_observations", {
    runtime_wasm_sha256: runtimeHash,
    input: {
      observation, navigation, static_reference: reference.location, ...settings,
      gps_ionosphere: effects[mode].includes("G"), bds_ionosphere: effects[mode].includes("C"),
    },
  });
  const applied = { G: 0, C: 0 };
  const age = { G: [], C: [] };
  const sourceMissing = { G: 0, C: 0 };
  const usedModels = { G: {}, C: {} };
  const reasons = { G: {}, C: {} };
  const rows = result.epochs.map(fix => {
    const used = fix.ranges.filter(range => range.used);
    const valid = {};
    for (const sys of effects[mode]) {
      const model = fix[models[sys]];
      assert(model);
      reasons[sys][model.reason] = (reasons[sys][model.reason] ?? 0) + 1;
      const corrected = used.filter(range => range.id.startsWith(sys) && range.ionospheric_delay_m != null);
      valid[sys] = corrected.length > 0;
      if (!valid[sys]) continue;
      applied[sys] += corrected.length;
      if (model.source_prn == null || model.transmitted_gps_s == null) {
        sourceMissing[sys]++;
        continue;
      }
      const sourceKey = `${model.source_prn}/${model.transmitted_gps_s}`;
      assert(ionSources[sys].has(sourceKey), `Model absent in loaded RINEX 4 files: ${sys}/${sourceKey}`);
      const gps = fix.reference_epoch?.gps_seconds ?? fix.gps_seconds;
      const seconds = gps - model.transmitted_gps_s;
      assert(seconds >= 0 && seconds <= 86400);
      usedModels[sys][sourceKey] = (usedModels[sys][sourceKey] ?? 0) + 1;
      age[sys].push(seconds);
    }
    return {
      epoch: [fix.gps_seconds, fix.gps_picoseconds],
      error: fix.reference_error,
      geometry: JSON.stringify(used.map(range =>
        [range.id, range.code, range.ephemeris_toe_gps_s, range.emission_gps_s, range.satellite_ecef_at_emission_m])),
      valid,
    };
  });
  assert(rows.every(({ epoch: [gps] }) => gps >= start && gps < start + 86400));
  const scored = rows.filter(row => row.error != null);
  const coverage = result.field_validation.availability;
  assert.equal(scored.length, result.compared_epochs);
  return {
    rows,
    summary: {
      coverage,
      accuracy: accuracy(scored),
      model_use: Object.fromEntries(effects[mode].map(sys => [sys, {
        applied_epochs: rows.filter(row => row.valid[sys]).length,
        applied_used_satellite_epochs: applied[sys],
        source_record_epoch_counts_by_prn_and_gps_second: usedModels[sys],
        source_record_unavailable_epochs: sourceMissing[sys],
        age_s: stats(age[sys]),
        reasons: reasons[sys],
      }])),
    },
  };
}

const runs = Object.fromEntries(Object.keys(effects).map(mode => [mode, solve(mode)]));
const comparisons = {};
for (const [baseline, revised] of [["neither", "gps"], ["neither", "bds"], ["neither", "both"],
  ["gps", "both"], ["bds", "both"]]) {
  const added = effects[revised].filter(sys => !effects[baseline].includes(sys));
  const [before, after] = [runs[baseline].rows, runs[revised].rows];
  assert.equal(before.length, after.length);
  const pair = [[], []];
  let changedGeometry = 0;
  let missingFix = 0;
  let correctionsMissing = 0;
  for (const [index, next] of after.entries()) {
    const original = before[index];
    assert.deepEqual(next.epoch, original.epoch);
    if (!original.error || !next.error) {
      missingFix++;
    } else if (!added.every(sys => next.valid[sys])) {
      correctionsMissing++;
    } else if (original.geometry !== next.geometry) {
      changedGeometry++;
    } else {
      pair[0].push(original);
      pair[1].push(next);
    }
  }
  comparisons[`${baseline}_to_${revised}`] = {
    paired_epochs: pair[0].length,
    changed_geometry_epochs: changedGeometry,
    missing_scored_fix_epochs: missingFix,
    missing_added_correction_epochs: correctionsMissing,
    before: accuracy(pair[0]),
    after: accuracy(pair[1]),
  };
}

const summary = {
  station: name,
  observation_day_gpst: day,
  provenance: "derived",
  runtime_wasm_sha256: runtimeHash,
  inputs: [obsInput, decoded, ...navInputs, referenceInput, discontinuityInput].map(signature),
  observation_header: { marker, first_observation, ...equipment },
  reference: {
    frame: "IGS20",
    point: "antenna reference point",
    coordinate_solution: coordinateSolution,
    prediction_epoch_gpst: day + "T12:00:00",
    arp_ecef_m: reference.arp,
    ...reference.location,
  },
  settings: { ...settings, troposphere: null, navigation_received_at: null },
  unavailable: {
    troposphere: "station weather omitted on both days to isolate the broadcast ionospheric models",
    navigation_received_at: "files document archive records and transmission labels, no receiver ingestion timestamps",
    dynamic_reference: "fixed geodetic stations",
  },
  modes: Object.fromEntries(Object.entries(runs).map(([mode, run]) => [mode, run.summary])),
  comparisons,
};
writeFileSync(`${archive}${site}-2024${doy}.json`, JSON.stringify(summary, null, 2) + "\n");
console.log(name, day, JSON.stringify(Object.fromEntries(Object.entries(summary.modes)
  .map(([mode, row]) => [mode, row.accuracy.spatial_m]))));
