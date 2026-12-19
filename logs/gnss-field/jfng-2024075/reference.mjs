import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { geodetic } from "../../../viewer/web/reports/geoid.mjs";

const dir = "logs/gnss-field/jfng-2024075/";
const input = `${dir}input/`;
const ssc = `${input}IGS20.ssc`;
const solutions = `${input}soln_IGS20.snx`;
const deformation = `${input}psd_IGS20.snx`;
const log = `${input}JFNG00CHN.log`;
const rawObservation = `${input}JFNG00CHN_R_20240750000_01D_30S_MO.crx.gz`;
const observation = "target/gnss-field-jfng-2024075/observation.rnx";
const read = path => readFileSync(path, "utf8");
const lines = read(ssc).split(/\r?\n/);
assert(lines[0].includes("21:001:00000"));
assert(lines.some(line => /^ JFNG  A 21602M006 P /.test(line)));
assert.match(read(solutions), /^ JFNG  A    1 P 00:000:00000 00:000:00000 P -\s*$/m);
assert.doesNotMatch(read(deformation), /\bJFNG\b/);
const estimates = new Map(lines.flatMap(line => {
  const found = /^\s+\d+ (STA[XYZ]|VEL[XYZ])\s+JFNG  A    1 15:001:00000 (?:m\/y|m)\s+2\s+(\S+)/.exec(line);
  return found ? [[found[1], Number(found[2])]] : [];
}));
assert.equal(estimates.size, 6);
const atReferenceEpoch = ["X", "Y", "Z"].map(axis => estimates.get(`STA${axis}`));
const velocity = ["X", "Y", "Z"].map(axis => estimates.get(`VEL${axis}`));
const elapsedYears = (Date.UTC(2024, 2, 15, 12) - Date.UTC(2015, 0, 1)) / (365.25 * 86_400_000);
const antennaPoint = atReferenceEpoch.map((coordinate, i) => coordinate + velocity[i] * elapsedYears);
const location = geodetic(antennaPoint);

const siteLog = read(log);
assert.match(siteLog, /IERS DOMES Number\s+: 21602M006/);
const antenna = siteLog.match(/4\.1\s+Antenna Type[\s\S]*?(?=\r?\n4\.x)/)?.[0];
assert.match(antenna, /TRM59800\.00\s+NONE/);
assert.match(antenna, /Serial Number\s+: 5116354160/);
for (const axis of ["Up", "North", "East"]) {
  assert.match(antenna, new RegExp(`Marker->ARP ${axis} Ecc\\.?\\s*\\(m\\)\\s+:\\s+0\\.0000`));
}
assert.match(antenna, /Date Installed\s+: 2012-10-10/);
const raw = read(observation);
const header = raw.slice(0, raw.indexOf("END OF HEADER"));
assert.match(header, /21602M006\s+MARKER NUMBER/);
assert.match(header, /5116354160\s+TRM59800\.00\s+NONE\s+ANT # \/ TYPE/);
assert.match(header, /0\.0000\s+0\.0000\s+0\.0000\s+ANTENNA: DELTA H\/E\/N/);
assert.match(header, /2024\s+3\s+15\s+0\s+0\s+0\.0000000\s+GPS\s+TIME OF FIRST OBS/);
const epochs = raw.split(/\r?\n/).filter(line => line.startsWith(">"));
assert.equal(epochs.length, 2880);
const evidence = [ssc, solutions, deformation, log, rawObservation, observation].map(path => {
  const bytes = readFileSync(path);
  return { path, bytes: bytes.length, sha256: createHash("sha256").update(bytes).digest("hex") };
});

const result = {
  station: "JFNG00CHN", coordinate_frame: "IGS20", solution: 1, provenance: "derived",
  input_coordinate_epoch: "2015-01-01", nominal_evaluation_epoch_gpst: "2024-03-15T12:00:00",
  reference_xyz_at_2015_m: atReferenceEpoch, station_velocity_m_per_julian_year: velocity,
  arp_xyz_at_evaluation_epoch_m: antennaPoint,
  reference_arp: { latitude_deg: location.lat, longitude_deg: location.lon, ellipsoid_height_m: location.h },
  recorded_epochs: epochs.length, recorded_epochs_with_receiver_clock_offset: epochs.filter(line => line.slice(41).trim()).length,
  marker_to_arp_offset_m: [0, 0, 0], files: evidence,
};
writeFileSync(`${dir}reference-and-weather.json`, JSON.stringify(result, null, 2) + "\n");
