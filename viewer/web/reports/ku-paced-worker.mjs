import { calculateSimulationCore } from "./navigation-core.mjs";
import { passiveQueue } from "./passive-queue.mjs";

const periodMs = 200;

function reportContext(plan, track, delivery, maxAgeMs) {
  const captures = plan.delivery_audit?.sources ?? plan.native_bindings;
  return {
    viewer_version: "0.9.7", diagnostic_delivery: true, observation_source: plan.source,
    observation_source_digest: plan.source_digest,
    recording_inputs: captures?.reference && captures?.rover ? {
      reference: captures.reference, rover: captures.rover,
      reference_log_sha256: plan.delivery_audit?.reference_log_sha256 ?? null,
      rover_log_sha256: plan.delivery_audit?.rover_log_sha256 ?? null,
    } : null,
    delivery_audit: plan.delivery_audit ?? null,
    timed_samples: plan.delivery_audit ? track.samples.length : null,
    observation_diagnostic: plan.diagnostic, origin_gps_ns: track.origin_gps_ns,
    recorded_rate_source: plan.model.use_range_rate ? plan.recorded_rate_source ?? null : null,
    archive_start_utc: track.archive_start_utc ?? null, satellite_names: track.satellite_names ?? null,
    common_satellites_by_period: track.common_satellites_by_period ?? null,
    simulated_link_budget: track.simulated_link_budget ?? null,
    selection: track.selection ?? null, selection_pdop_by_period: track.selection_pdop_by_period ?? null,
    diagnostic_measurement: track.diagnostic_measurement ?? null,
    diagnostic_faulted_fleets_by_period: track.diagnostic_faulted_fleets_by_period ?? null,
    diagnostic_rate_faulted_fleet_by_period: track.diagnostic_rate_faulted_fleet_by_period ?? null,
    selection_weighted_position_sigma_m_by_period: track.selection_weighted_position_sigma_m_by_period ?? null,
    selection_new_links_by_period: track.selection_new_links_by_period ?? null,
    selection_hold_pdop_ratio: track.selection_hold_pdop_ratio ?? null,
    archive_candidate_provenance: plan.archive_candidate_provenance ?? null,
    capture_segments: track.segments, delivery, window_ms: plan.model.window_ms, max_position_age_ms: maxAgeMs,
    motion_model: plan.model.acceleration ? "constant_acceleration" : "constant_velocity",
    exclude_one_link: plan.model.exclude_one_link === true,
    preserve_ranges_on_rate_fault: plan.model.preserve_ranges_on_rate_fault === true,
    use_range_rate: plan.model.use_range_rate === true,
    motion_limits: plan.model.motion_limits ?? null,
  };
}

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
  let motionReference = null;
  const elapsed = () => performance.now() - origin;
  self.postMessage({ kind: "prepared", periodCount: total, source: plan.source });

  function finish() {
    const published = rows.filter((r) => r.publication === "published");
    let gap = 0, longestGap = 0;
    for (const row of rows) {
      gap = row.publication === "published" ? 0 : gap + 1;
      longestGap = Math.max(longestGap, gap);
    }
    const p95 = (values) => {
      values.sort((a, b) => a - b);
      return values.length ? values[Math.ceil(.95 * values.length) - 1] : null;
    };
    self.postMessage({ kind: "complete", report: {
      ...reportContext(plan, track, delivery, maxAgeMs), mode: "wall_replay",
      timing_scope: "browser_wall_clock_replay", hardware_publication: null,
      periods: total, period_ms: periodMs, close_wait_ms: delivery.wait_ms,
      scheduler_skipped: skipped, published: published.length, published_fraction: published.length / total,
      longest_gap_without_publication_ms: longestGap * periodMs,
      late_periods: rows.filter((r) => r.status === "current_pairs_late").length,
      dropped_late_fits: rows.filter((r) => r.publication === "expired").length,
      p95_publish_age_ms: p95(published.map((r) => r.publish_age_ms)),
      p95_published_solver_wall_ms: p95(published.map((r) => r.solver_wall_ms)),
      p95_release_lag_ms: p95(rows.filter(r => r.release_started_ms != null)
        .map(r => r.release_started_ms - r.deadline_ms)),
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
      const through = Math.min(due, total);
      for (let period = next; period < through; period++) {
        rows.push({ period, deadline_ms:(period + 1) * periodMs + delivery.wait_ms,
          status:"scheduler_skipped", publication:"skipped", observation_ms:null,
          estimated_ecef_m:null, release_started_ms:null, completed_ms:null, publish_age_ms:null,
          used:[], used_rates:[], used_range_rates:0 });
      }
      skipped += through - next;
      if (due >= total) {
        next = total;
        return finish();
      }
      const cutoff = (due + 1) * periodMs;
      const begin = cutoff - periodMs - model.window_ms;
      while (low < samples.length && samples[low].rover_ms < begin) low++;
      while (high < samples.length && samples[high].rover_ms < cutoff) high++;
      const { motion_anchor_candidate: state, ...row } = calculateSimulationCore("ku_paced_tick", {
        period: due, model, delivery, observations: samples.slice(low, high),
        motion_reference: motionReference,
      });
      const complete = elapsed();
      const publication = row.estimated_ecef_m == null ? "no_fix"
        : admission.admit(row.observation_ms, row.observation_ms, complete);
      if (publication === "published" && state) motionReference = {state, available_ms:complete};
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
    if (data.satelliteReplay) {
      const manifest_json = await data.satelliteReplay.text();
      const report = calculateSimulationCore("satellite_position_replay", { manifest_json });
      self.postMessage({ kind: "satellite_position_replay", report });
      return;
    }
    if (data.referenceComparison) {
      const { replay, candidate, reference, limits } = data.referenceComparison;
      const [replay_text, candidate_replay_text, rtk_text] = await Promise.all([
        replay.text(), candidate?.text() ?? null, reference.text(),
      ]);
      const report = calculateSimulationCore("ku_paced_reference", {
        input:{ replay_text, candidate_replay_text, rtk_text, limits },
      });
      self.postMessage({ kind:"reference_comparison", report });
      return;
    }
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
      let caseJson = await response.text(), provenance = null;
      if (data.archive === "catalogue") {
        const { expandKuArchiveCase } = await import("./ku-archive-case.mjs");
        ({ caseJson, provenance } = await expandKuArchiveCase(caseJson));
      }
      plan = calculateSimulationCore("ku_paced_case", {
        case_json: caseJson, satellites: data.satellites, duration_s:data.durationS,
        selection: data.selection,
        measurement: data.measurement,
      });
      plan.archive_candidate_provenance = provenance;
    }
    const selectedTracks = (data.trackGroup ?? [data.track]).map(index => plan.tracks[index]);
    if (!selectedTracks.length || selectedTracks.some(track => !track))
      throw Error("所选采集段不存在");
    const recordingRateReady = plan.source === "qualified_recording_pairs" &&
      plan.recorded_rate_source === "calibrated_pilot_frequency_assuming_common_emission" &&
      selectedTracks.some(track => track.samples.some(sample => sample.rate && sample.rate_acquisition_ms));
    const useRangeRate = data.useRangeRate === true && plan.diagnostic === true &&
      (!data.plan || recordingRateReady);
    plan = { ...plan, model:{
      ...plan.model, ...data.motionModel, exclude_one_link:data.excludeOneLink === true,
      use_range_rate: useRangeRate,
      preserve_ranges_on_rate_fault: useRangeRate && data.excludeOneLink === true &&
        data.preserveRangesOnRateFault === true,
      motion_limits: data.motionLimits ?? null,
    } };
    if (data.trackGroup) {
      if (data.mode !== "deadline" || plan.source !== "qualified_recording_pairs")
        throw Error("整段评估需要同一对录波的离线截止计划");
      const context = reportContext(plan, selectedTracks[0], data.delivery, data.maxAgeMs);
      if (plan.delivery_audit) context.timed_samples = selectedTracks.reduce((n, track) => n + track.samples.length, 0);
      const schedule = plan.assessment_schedule;
      const sameCapture = schedule?.capture_segments?.length === 2 &&
        selectedTracks[0].segments.every((segment, axis) => segment === schedule.capture_segments[axis]);
      const before = performance.now();
      const result = calculateSimulationCore("ku_paced_evaluate_segments", {input:{
        tracks:selectedTracks, model:plan.model, delivery:data.delivery, max_age_ms:data.maxAgeMs,
        schedule:sameCapture ? schedule : null,
      }});
      self.postMessage({kind:"complete", report:{
        ...context, ...result, evaluation_wall_ms: performance.now() - before,
      }});
    } else if (data.mode === "deadline") {
      const track = plan.tracks[data.track];
      if (!track) throw Error("所选采集段不存在");
      const context = reportContext(plan, track, data.delivery, data.maxAgeMs);
      const before = performance.now();
      const result = calculateSimulationCore("ku_paced_evaluate", { input:{
        period_count:track.period_count, observations:track.samples,
        model:{ ...plan.model, clock:track.clock }, delivery:data.delivery,
        max_age_ms:data.maxAgeMs, scoring_truth:plan.diagnostic ? track.scoring_truth : null,
      }});
      self.postMessage({kind:"complete",report:{
        ...context, ...result, evaluation_wall_ms:performance.now() - before,
      }});
    } else {
      replay(plan, data.track, data.delivery, data.maxAgeMs);
    }
  } catch (error) {
    self.postMessage({ kind: "error", error: error.message });
  }
};

self.postMessage({ kind: "ready" });
