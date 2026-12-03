import { calculateSimulationCore } from "./navigation-core.mjs";
import { passiveQueue } from "./passive-queue.mjs";

const periodMs = 200;

function replay(plan, selected, delivery, maxAgeMs) {
  const track = plan.tracks[selected];
  if (!track || (!track.samples.length && !track.period_count)) throw Error("所选采集段缺少已配对观测");
  const samples = track.samples.slice().sort((a, b) => a.rover_ms - b.rover_ms);
  const model = { ...plan.model, clock: track.clock };
  const total = track.period_count ?? Math.floor(samples.at(-1).rover_ms / periodMs) + 1;
  const admission = passiveQueue(maxAgeMs);
  const origin = performance.now();
  const rows = [];
  let next = 0, low = 0, high = 0, skipped = 0;
  const elapsed = () => performance.now() - origin;
  self.postMessage({ kind: "prepared", periodCount: total, source: plan.source });

  function finish() {
    const published = rows.filter((r) => r.publication === "published");
    const p95 = (values) => {
      values.sort((a, b) => a - b);
      return values.length ? values[Math.ceil(.95 * values.length) - 1] : null;
    };
    self.postMessage({ kind: "complete", report: {
      viewer_version: "0.6.3", diagnostic_delivery: true, observation_source: plan.source,
      observation_source_digest: plan.source_digest,
      delivery_audit: plan.delivery_audit ?? null, timed_samples: plan.delivery_audit ? samples.length : null,
      observation_diagnostic: plan.diagnostic, origin_gps_ns: track.origin_gps_ns,
      capture_segments: track.segments, delivery, window_ms: model.window_ms, max_position_age_ms: maxAgeMs,
      periods: total, scheduler_skipped: skipped, published: published.length,
      late_periods: rows.filter((r) => r.status === "current_pairs_late").length,
      dropped_late_fits: rows.filter((r) => r.publication === "expired").length,
      p95_publish_age_ms: p95(published.map((r) => r.publish_age_ms)),
      p95_published_solver_wall_ms: p95(published.map((r) => r.solver_wall_ms)),
      rows,
    }});
  }

  function schedule() {
    if (next >= total) return finish();
    setTimeout(release, Math.max(0, (next + 1) * periodMs + delivery.wait_ms - elapsed()));
  }

  function release() {
    try {
      const now = elapsed();
      const due = Math.floor((now - delivery.wait_ms) / periodMs) - 1;
      if (due < next) return schedule();
      // If the host stalls, do not process a FIFO of obsolete period jobs.
      if (due >= total) {
        skipped += total - next;
        next = total;
        return finish();
      }
      skipped += due - next;
      const cutoff = (due + 1) * periodMs;
      const begin = cutoff - periodMs - model.window_ms;
      while (low < samples.length && samples[low].rover_ms < begin) low++;
      while (high < samples.length && samples[high].rover_ms < cutoff) high++;
      const row = calculateSimulationCore("ku_paced_tick", {
        period: due, model, delivery, observations: samples.slice(low, high),
      });
      const complete = elapsed();
      const publication = row.estimated_ecef_m == null ? "no_fix"
        : admission.admit(row.observation_ms, row.observation_ms, complete);
      const record = { ...row, publication, solver_wall_ms: complete - now,
        release_started_ms: now, completed_ms: complete,
        publish_age_ms: publication === "published" ? complete - row.observation_ms : null };
      rows.push(record);
      self.postMessage({ kind: "period", record, skipped });
      next = due + 1;
      schedule();
    } catch (error) {
      self.postMessage({ kind: "error", error: error.message });
    }
  }

  schedule();
}

self.onmessage = async ({ data }) => {
  try {
    let plan = data.plan;
    if (data.referenceLog && data.roverLog) {
      const [reference_log, rover_log] = await Promise.all([data.referenceLog.text(), data.roverLog.text()]);
      plan = calculateSimulationCore("ku_paced_attach_delivery", { plan, reference_log, rover_log });
    }
    if (!plan) {
      if (!["overlap-flight", "navigation-case"].includes(data.caseName))
        throw Error("未知轨道算例");
      const response = await fetch(new URL(data.caseName + ".json", import.meta.url));
      if (!response.ok) throw Error("无法读取本地 OCM 算例");
      plan = calculateSimulationCore("ku_paced_case", {
        case_json: await response.text(), satellites: data.satellites,
      });
    }
    replay(plan, data.track, data.delivery, data.maxAgeMs);
  } catch (error) {
    self.postMessage({ kind: "error", error: error.message });
  }
};

self.postMessage({ kind: "ready" });
