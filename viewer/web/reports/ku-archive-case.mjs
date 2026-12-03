import { loadOrbitIndex, flightOrbitRows } from "./archived-replay.mjs";
import { calculateSimulationCore } from "./navigation-core.mjs";
import { taiNanoseconds } from "./ocm-clock.mjs";

export async function expandKuArchiveCase(caseJson, read) {
  const original = JSON.parse(caseJson);
  const catalogue = await loadOrbitIndex(read);
  if (!catalogue) throw Error("缺少已核验的全量 OCM 档案");

  const candidates = new Set();
  const snapshots = [];
  const epochs = [];
  for (const { utc } of original.epochs) {
    const rows = await flightOrbitRows(catalogue, utc);
    const visible = calculateSimulationCore("ku_archive_horizon", {
      anchor_ecef_m: original.anchor_ecef_m, satellites_ecef_m: rows.map(row => row.position),
    });
    for (const index of visible) candidates.add(rows[index].source.object);
    snapshots.push(rows);
    epochs.push({ utc, sha256: catalogue.epochs.get(taiNanoseconds(utc).toString()).sha256 });
  }
  const provenance = {
    index_sha256: catalogue.manifest.index_sha256,
    inventory_sha256: catalogue.manifest.inventory_sha256,
    archived_objects: catalogue.index.sources.length,
    candidate_objects: candidates.size, epochs,
    screening: "common_horizon_at_any_verified_anchor",
  };
  const expanded = {
    diagnostic: original.diagnostic, frame: original.frame, anchor_ecef_m: original.anchor_ecef_m,
    archive_candidate_provenance: provenance,
    epochs: epochs.map(({ utc }, i) => {
      const positions_ecef_m = {}, velocities_ecef_m_s = {};
      for (const row of snapshots[i]) {
        const object = row.source.object;
        if (candidates.has(object)) {
          positions_ecef_m[object] = row.position;
          velocities_ecef_m_s[object] = row.velocity;
        }
      }
      return { utc, positions_ecef_m, velocities_ecef_m_s };
    }),
  };
  return { caseJson: JSON.stringify(expanded), provenance };
}
