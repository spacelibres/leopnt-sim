import { localHorizon } from "./geoid.mjs";
import { sameUtc, taiNanoseconds } from "./ocm-clock.mjs";
import { arrivalGeometry, validMountAxes } from "./antenna-fem.mjs";
import {
  poseThresholdClassifier,
  sharedRotationBounds,
  validPositionSigma,
} from "./pose-reception.mjs";

function snapshotPoseBounds(
  count,
  missingOrbits,
  horizon,
  mount,
  model,
  angleDeg,
) {
  const missing = [];
  if (!count) missing.push("同刻 OCM 星位");
  if (!horizon) missing.push("相位中心和 WGS84 当地地平面");
  if (!validMountAxes(mount?.axes)) missing.push("天线姿态");
  if (
    !Array.isArray(mount?.leverENU) ||
    mount.leverENU.length !== 3 ||
    !mount.leverENU.every(Number.isFinite)
  )
    missing.push("机体至相位中心杆臂");
  if (!validPositionSigma(mount?.bodyPositionSigmaM))
    missing.push("机体位置 1σ 椭球");
  if (!Number.isFinite(angleDeg) || angleDeg < 0 || angleDeg > 180)
    missing.push("姿态误差角上限（0–180°）");
  if (
    !Number.isFinite(model?.params?.thresholdDb) ||
    typeof model?.port?.relativePower !== "function" ||
    typeof model?.port?.frontAmplitudeBounds !== "function"
  )
    missing.push("有限元端口幅度界与相对功率门限");
  return {
    diagnostic: true,
    status: missing.length ? "unavailable" : "available",
    provenance: missing.length ? "unavailable" : "derived",
    missing_inputs:
      missingOrbits && count
        ? [...missing, "部分清单对象的同刻 OCM 星位"]
        : missing,
    reason: missing.length
      ? "缺少" + missing.join("、")
      : "所有星共用一个机体姿态。上下界覆盖给定位置椭球和转角内的门限通过数。缺同刻轨道的对象只计入上界。",
    minimum_count: null,
    maximum_count: null,
  };
}

function sourceCoverage(name, source) {
  if (
    !/^[a-f0-9]{64}$/.test(source?.sha256 ?? "") ||
    !source.message_id?.startsWith(name + "_")
  )
    throw Error("OCM 消息身份或摘要无效");
  taiNanoseconds(source.creation_utc);
  const start = taiNanoseconds(source.start_utc),
    stop = taiNanoseconds(source.stop_utc);
  if (stop < start) throw Error("OCM 消息覆盖区间倒置");
  return { start, stop };
}

function compareRevision(name, selected, position, revision, utc) {
  const unavailable = (reason, source = null) => ({
    status: "unavailable", provenance: "unavailable", source, separation_m: null, reason,
  });
  if (!revision) return unavailable("当前索引只提供这颗星的一份 OCM");
  const other = revision.source;
  if (!other) return unavailable(revision.reason || "缺少另一版本的 OCM 原文");
  let coverage;
  try {
    coverage = sourceCoverage(name, other);
  } catch (e) {
    return unavailable(e.message);
  }
  if (selected.sha256 === other.sha256)
    return unavailable("两条记录对应同一份 OCM 原文");
  const tick = taiNanoseconds(utc);
  if (tick < coverage.start || tick > coverage.stop)
    return unavailable("当前 UTC 超出归档版本的覆盖区间", other);
  const hits = Object.entries(revision.positions_ecef_m ?? {}).filter(([tag]) => sameUtc(tag, utc));
  if (!Array.isArray(revision.exact_epochs) ||
      revision.exact_epochs.filter(tag => sameUtc(tag, utc)).length !== 1 ||
      hits.length !== 1 || !Array.isArray(hits[0][1]) || hits[0][1].length !== 3 ||
      !hits[0][1].every(Number.isFinite))
    return unavailable("归档版本缺少当前 UTC 的唯一 ITRF2000 原文星位", other);
  const distance = Math.hypot(...position.map((x, i) => hits[0][1][i] - x));
  if (!Number.isFinite(distance)) return unavailable("两版星位的距离超出数值范围", other);
  return {
    status: "available", provenance: "derived", source: other,
    separation_m: distance, reason: null,
  };
}

// A potential emission from each exact row, at its own light time. There is
// no catalogue-wide transmit power, allocation, beam schedule or lock log.
function catalogueArrivals(rows, names, frame, model, angleDeg, reception, vertices) {
  const { mountAt: receiveMountAt, rigidMountAt, emitters } = reception;
  const threshold = model.params?.thresholdDb;
  const powerLimit = Number.isFinite(threshold) ? 10 ** (threshold / 10) : null;
  const hasAngle = Number.isFinite(angleDeg) && angleDeg >= 0 && angleDeg <= 180;
  const classify = hasAngle && powerLimit !== null && typeof model.port.frontAmplitudeBounds === "function"
    ? poseThresholdClassifier(model, null) : null;
  const hasInventory = emitters instanceof Set;
  const evaluate = (xyz, mountAt, assessPose) => {
    let geometry;
    try {
      geometry = arrivalGeometry(xyz, frame, mountAt);
    } catch (error) {
      // A local structural trajectory may exceed its range of validity at
      // this particular light time. Other emission paths remain independent.
      if (!(error instanceof RangeError)) throw error;
      return {
        diagnostic: true, provenance: "unavailable", transit_s: null,
        look: null, above: null, passes: null, relative_power: null, pose_threshold_state: null,
        receiver_ecef_m: null, emission_in_receive_frame_ecef_m: null, reason: error.message,
      };
    }
    const { path, mount, sky } = geometry;
    const above = sky ? sky.elevation_rad > 0 : null;
    let local = null, power = null, displacement = null;
    if (sky && validMountAxes(mount?.axes)) {
      displacement = frame.vectorToENU(path.emission_in_receive_frame_ecef_m.map(
        (v, j) => v - path.receiver_at_arrival_ecef_m[j]));
      const ray = displacement.map(v => v / path.range_m);
      local = mount.axes.map(axis => axis.reduce((sum, x, j) => sum + x * ray[j], 0));
      const p = model.port.relativePower(local);
      if (Number.isFinite(p) && p >= 0) power = p;
    }
    let passes = null;
    if (above === false || (local && local[2] <= 0)) passes = false;
    else if (above && power !== null && powerLimit !== null) passes = power >= powerLimit;
    let state = null;
    if (assessPose && classify && displacement && power !== null && validPositionSigma(mount.bodyPositionSigmaM) &&
        Array.isArray(mount.leverENU) && mount.leverENU.length === 3 && mount.leverENU.every(Number.isFinite)) {
      if (angleDeg === 0 && mount.bodyPositionSigmaM.every(s => s === 0))
        state = passes ? "passes" : "excluded";
      else
        state = classify({
          position: displacement, centre: [0, 0, 0], axes: mount.axes, lever: mount.leverENU,
          sigma: mount.bodyPositionSigmaM, sky,
        }, null, angleDeg * Math.PI / 180);
    }
    return {
      diagnostic: true, provenance: sky ? "derived" : "unavailable",
      transit_s: path.transit_s, look: sky, above, passes, relative_power: power,
      pose_threshold_state: state,
      receiver_ecef_m: path.receiver_at_arrival_ecef_m,
      emission_in_receive_frame_ecef_m: path.emission_in_receive_frame_ecef_m,
      reason: path.reason ?? (
        !sky ? "缺少抵达时的当地地平面或有效视线"
        : !local ? "缺少抵达时的有效天线三轴"
        : power === null ? "缺少抵达方向的有限元端口响应"
        : powerLimit === null ? "缺少相对功率门限" : null),
    };
  };
  const at = (i) => {
    const xyz = rows[i].slice(1);
    const flex = evaluate(xyz, receiveMountAt, true);
    const rigid = typeof rigidMountAt === "function" ? evaluate(xyz, rigidMountAt, false) : null;
    const paired = typeof flex.passes === "boolean" && typeof rigid?.passes === "boolean";
    return {...flex, rigid_support: rigid,
      support_comparison_reason: paired ? null : !rigid ? "缺少同机体的刚性支架对照轨迹"
        : flex.reason ?? rigid.reason ?? "缺少两条光路的门限判定",
      threshold_change: !paired ? null : flex.passes === rigid.passes ? "unchanged" : flex.passes ? "gained" : "lost",
      path_change_m: flex.look && rigid?.look ? flex.look.range_m - rigid.look.range_m : null};
  };
  let cursor = 0, above = 0, passing = 0, configured = 0, unknownSky = 0, unknownGate = 0;
  let assessedPoses = 0, certain = 0, excluded = 0;
  let paired = 0, rigidPasses = 0, gained = 0, lost = 0;
  const changed = [], changedRows = new Map();
  const colors = vertices.slice();
  return {
    at, summary: null, vertices: null, flexureMarkers: null, changedRows: null,
    // Yield to flight animation and reception between batches. Publish only
    // once all exact states of this epoch have been visited.
    advance(maxMillis) {
      if (this.summary) return;
      const deadline = performance.now() + maxMillis;
      while (cursor < rows.length) {
        const i = cursor++;
        const result = at(i);
        if (result.threshold_change !== null) {
          paired++;
          if (result.rigid_support.passes) rigidPasses++;
          if (result.threshold_change !== "unchanged") {
            const gain = result.threshold_change === "gained";
            if (gain) gained++;
            else lost++;
            changedRows.set(i, result.threshold_change);
            changed.push(...vertices.subarray(i * 9, i * 9 + 3),
              ...(gain ? [0.5, 1, 0.32] : [1, 0.37, 0.35]), 0, 0, 0);
          }
        }
        if (result.pose_threshold_state) assessedPoses++;
        if (result.pose_threshold_state === "passes") certain++;
        if (result.pose_threshold_state === "excluded") excluded++;
        if (result.above === null) unknownSky++;
        else if (result.above) above++;
        if (result.passes === null) unknownGate++;
        const hasAllocation = hasInventory && emitters.has(names[rows[i][0]]);
        if (result.passes) {
          passing++;
          if (hasAllocation) configured++;
        }
        const color = result.passes === null ? [0.65, 0.65, 0.65]
          : result.passes && hasInventory && !hasAllocation ? [1, 0.54, 0.26]
          : result.passes ? [1, 0.8, 0.26]
          : result.above ? [0.24, 1, 0.71] : [0.46, 0.7, 0.91];
        colors.set(color, i * 9 + 3);
        if (performance.now() >= deadline) break;
      }
      if (cursor < rows.length) return;
      const complete = rows.length > 0 && unknownGate === 0;
      const haveInventory = complete && hasInventory;
      const allPaired = rows.length > 0 && paired === rows.length;
      this.summary = {
        diagnostic: true, provenance: rows.length ? "derived" : "unavailable",
        above: rows.length && !unknownSky ? above : null,
        passes: complete ? passing : null,
        passing_with_allocation: haveInventory ? configured : null,
        passing_without_allocation: haveInventory ? passing - configured : null,
        pose_count_bounds: assessedPoses ? {minimum_count: certain, maximum_count: names.length - excluded} : null,
        pose_bounds_reason: !hasAngle ? "缺少有效的姿态转角上限"
          : !classify ? "缺少有限元端口幅度界或相对门限"
          : !assessedPoses ? "缺少抵达时的有效光路、姿态、杆臂或位置 1σ 椭球"
          : assessedPoses < names.length ? "缺同刻轨道或抵达姿态依据的对象只计入上界" : null,
        unassessed_count: unknownGate,
        support_comparison: {
          status: allPaired ? "available" : "unavailable",
          paired_count: paired,
          rigid_pass_count: allPaired ? rigidPasses : null,
          gained_count: allPaired ? gained : null, lost_count: allPaired ? lost : null,
          reason: allPaired ? null : !rows.length ? "缺少同刻 OCM 原文星位"
            : typeof rigidMountAt !== "function" ? "缺少同机体的刚性支架对照轨迹"
            : "部分星缺少可比较的抵达光路、端口方向或门限",
        },
        reason: !rows.length ? "缺少同刻 OCM 原文星位"
          : unknownGate ? "部分星缺少抵达时的运动天线光路或端口响应"
          : !haveInventory ? "缺少本架次的 Code 5 播发配置清单" : null,
      };
      this.vertices = colors;
      this.flexureMarkers = new Float32Array(changed);
      this.changedRows = changedRows;
    },
  };
}

export function archiveVerification(report, data) {
  if (!report || !data || !/^[a-f0-9]{64}$/.test(data.manifest_sha256 ?? "") ||
      report.official_manifest_sha256 !== data.manifest_sha256 ||
      report.ccsds_ocm_version !== data.ccsds_ocm_version || !Array.isArray(data.objects) ||
      report.listed_in_frozen_official_manifest !== data.objects.length)
    return null;
  const counts = [report.requested_objects, report.downloaded_objects,
    report.verified_message_metadata_count, report.bytes_in_complete_ocm_files];
  if (counts.some(n => !Number.isSafeInteger(n) || n < 0) ||
      !Array.isArray(report.missing_downloads) ||
      report.downloaded_objects + report.missing_downloads.length !== report.requested_objects ||
      report.verified_message_metadata_count > report.downloaded_objects)
    return null;
  return "原清单 " + report.requested_objects.toLocaleString("en-US") + " 星 · 已下载 " +
    report.downloaded_objects.toLocaleString("en-US") + " 份 OCM · " +
    report.bytes_in_complete_ocm_files.toLocaleString("en-US") + " 字节。已核对 " +
    report.verified_message_metadata_count.toLocaleString("en-US") + " 份 OCM " +
    report.ccsds_ocm_version + " 的消息标识与覆盖历元。本次官方清单 " +
    data.objects.length.toLocaleString("en-US") + " 星。";
}

// Each row is one exact ITRF2000 state from the archive. A missing state
// contributes neither a point nor a horizon classification.
export function constellationIndex(data) {
  if (
    data.schema !== "leopnt-constellation/v1" ||
    data.ccsds_ocm_version !== "3.0" ||
    data.frame !== "ITRF2000" ||
    data.time_system !== "UTC" ||
    data.units !== "m" ||
    !Array.isArray(data.objects) ||
    !data.objects.length ||
    new Set(data.objects).size !== data.objects.length ||
    !data.objects.every((s) => /^STARLINK-[0-9]+$/.test(s))
  )
    throw Error("OCM 星座索引的版本、坐标系、单位或身份清单无效");
  const coverage = data.objects.map((id) => {
    const source = data.sources?.[id];
    return source ? sourceCoverage(id, source) : null;
  });
  const epochs = new Map();
  for (const [tag, rows] of Object.entries(data.epochs)) {
    const tick = taiNanoseconds(tag);
    const names = new Set();
    if (epochs.has(tick) || !Array.isArray(rows))
      throw Error("OCM 星座历元重复或无效");
    for (const row of rows) {
      if (
        !Array.isArray(row) ||
        row.length !== 4 ||
        !Number.isSafeInteger(row[0]) ||
        !coverage[row[0]] ||
        tick < coverage[row[0]].start ||
        tick > coverage[row[0]].stop ||
        names.has(row[0]) ||
        !row.slice(1).every(Number.isFinite)
      )
        throw Error("OCM 星座样本缺少唯一身份、原文来源或有效位置");
      names.add(row[0]);
    }
    const inCoverage = coverage.filter(
      (c) => c && c.start <= tick && tick <= c.stop,
    ).length;
    epochs.set(tick, { rows, inCoverage });
  }
  const validated = coverage.filter(Boolean).length;
  return {
    listed: data.objects.length,
    at(utc, frame, antennaECEF, mount, model, angleDeg, navigationOrbits, reception) {
      const epoch = epochs.get(taiNanoseconds(utc));
      if (!epoch) return null;
      const { rows, inCoverage } = epoch;
      const horizon = localHorizon(antennaECEF);
      const up = horizon?.axes[2];
      let above = up && rows.length ? 0 : null;
      const threshold = model?.params?.thresholdDb;
      const oriented = validMountAxes(mount?.axes);
      const intoPort = (ray) => {
        const length = Math.hypot(...ray);
        return mount.axes.map(
          (axis) => axis.reduce((sum, v, j) => sum + v * ray[j], 0) / length,
        );
      };
      const abovePortThreshold = (local, power) =>
        local[2] > 0 && power >= 10 ** (threshold / 10);
      const assess =
        above !== null &&
        oriented &&
        typeof model?.port?.relativePower === "function" &&
        Number.isFinite(threshold);
      let passes = assess ? 0 : null;
      const missingOrbits = data.objects.length - rows.length;
      const bounds = snapshotPoseBounds(
        rows.length,
        missingOrbits,
        horizon,
        mount,
        model,
        angleDeg,
      );
      // Full-catalogue predictions have no transmitter EIRP or beam schedule.
      const classify =
        bounds.status === "available"
          ? poseThresholdClassifier(model, null)
          : null;
      const states = classify ? new Array(rows.length) : null;
      const uncertain = [];
      let certain = 0,
        undefinedDirections = 0,
        undefinedResponses = 0;
      const angle = classify ? (angleDeg * Math.PI) / 180 : null;
      const fixedPose =
        classify &&
        angle === 0 &&
        mount.bodyPositionSigmaM.every((s) => s === 0);
      const pose = classify && {
        centre: [0, 0, 0],
        axes: mount.axes,
        lever: mount.leverENU,
        sigma: mount.bodyPositionSigmaM,
        sky: { upENU: frame.vectorToENU(up), heightM: horizon.heightM },
      };
      const vertices = new Float32Array(rows.length * 9);
      const navigationRows = [];
      rows.forEach(([index, x, y, z], i) => {
        const position = [x, y, z];
        const name = data.objects[index],
          used = navigationOrbits?.get(name);
        if (
          used?.name === name &&
          sameUtc(used.utc, utc) &&
          used.source?.sha256 === data.sources[name].sha256 &&
          used.source.message_id === data.sources[name].message_id &&
          used.position?.length === 3 &&
          position.every((v, j) => v === used.position[j])
        )
          navigationRows.push(i);
        const visible =
          up &&
          position.reduce(
            (sum, v, j) => sum + (v - antennaECEF[j]) * up[j],
            0,
          ) > 0;
        if (visible) above++;
        const coincident = up && position.every((v, j) => v === antennaECEF[j]);
        if (coincident) undefinedDirections++;
        let pass = coincident ? null : false;
        const ray =
          (visible && assess) || classify
            ? frame.vectorToENU(position.map((v, j) => v - antennaECEF[j]))
            : null;
        if (visible && assess) {
          const local = intoPort(ray);
          const power = model.port.relativePower(local);
          pass =
            Number.isFinite(power) && power >= 0
              ? abovePortThreshold(local, power)
              : null;
          if (pass === null) undefinedResponses++;
          if (pass) passes++;
        }
        if (classify) {
          // Local vectors are relative to the nominal phase centre. The same
          // position ellipsoid and rotation bound apply to every catalogue row.
          const source = { ...pose, position: ray };
          // At a single pose use the same inclusive power comparison, even
          // when a power-to-dB round trip would move a threshold equality.
          states[i] =
            pass === null
              ? "unresolved"
              : fixedPose
                ? pass
                  ? "passes"
                  : "excluded"
                : classify(source, null, angle);
          if (states[i] === "passes") certain++;
          if (states[i] === "unresolved" && pass !== null)
            uncertain.push(source);
        }
        vertices.set(
          frame(position).map((v) => v / 1e6),
          i * 9,
        );
        vertices.set(
          states?.[i] === "unresolved"
            ? [0.93, 0.51, 1]
            : pass
              ? [1, 0.8, 0.26]
              : visible
                ? [0.24, 1, 0.71]
                : [0.46, 0.7, 0.91],
          i * 9 + 3,
        );
      });
      const unknown = undefinedDirections + undefinedResponses;
      const nominalReason = undefinedDirections
        ? "星位与相位中心重合，视线方向不可用"
        : undefinedResponses
          ? "部分星的有限元端口方向响应不可用"
          : null;
      if (classify && unknown === rows.length) {
        Object.assign(bounds, {
          status: "unavailable",
          provenance: "unavailable",
          reason: nominalReason,
        });
        bounds.missing_inputs.push(nominalReason);
      } else if (classify) {
        // Two bisections per rotation-vector coordinate bound the 3D globe
        // update cost. Individual purple points can require opposing tilts.
        const [lo, hi] = sharedRotationBounds(
          uncertain,
          certain,
          angle,
          classify,
          2,
        );
        bounds.minimum_count = lo;
        bounds.maximum_count = hi + missingOrbits + unknown;
      }
      return {
        vertices,
        arrivals: reception && typeof reception.mountAt === "function" &&
          typeof model?.port?.relativePower === "function"
          ? catalogueArrivals(rows, data.objects, frame, model, angleDeg, reception, vertices)
          : null,
        navigationRows,
        count: rows.length,
        rowOf(name) { return rows.findIndex(([index]) => data.objects[index] === name); },
        above: undefinedDirections ? null : above,
        passes: unknown ? null : passes,
        nominalReason,
        poseThresholdBounds: bounds,
        sightAt(i) {
          const position = rows[i].slice(1);
          const look = horizon?.lookAt(position);
          if (!look)
            return {
              diagnostic: true,
              provenance: "unavailable",
              look: null,
              off_boresight_rad: null,
              relative_power: null,
              passes_threshold: null,
              reason: horizon
                ? "星位与相位中心没有可定义的视线"
                : "缺少同刻天线相位中心的 WGS84 当地地平面",
            };
          const ray = frame.vectorToENU(
            position.map((p, j) => p - antennaECEF[j]),
          );
          const local = oriented ? intoPort(ray) : null;
          const power =
            local && typeof model?.port?.relativePower === "function"
              ? model.port.relativePower(local)
              : null;
          const havePower = Number.isFinite(power) && power >= 0;
          return {
            diagnostic: true,
            provenance: "derived",
            look,
            off_boresight_rad: local
              ? Math.atan2(Math.hypot(local[0], local[1]), local[2])
              : null,
            relative_power: havePower ? power : null,
            passes_threshold:
              look.elevation_rad <= 0
                ? false
                : havePower && assess
                  ? abovePortThreshold(local, power)
                  : null,
            reason: !local
              ? "缺少同刻天线姿态"
              : !havePower
                ? "缺少有限元端口方向响应"
                : !Number.isFinite(threshold)
                  ? "缺少相对功率门限"
                  : null,
          };
        },
        record(i) {
          const [index, ...position] = rows[i];
          const name = data.objects[index];
          return {
            name,
            position,
            source: data.sources[name],
            archiveComparison: compareRevision(name, data.sources[name], position,
              data.archive_revisions?.[name], utc),
            utc,
            poseThresholdState: states?.[i] ?? null,
          };
        },
        missing: missingOrbits,
        missingFiles: data.objects.length - validated,
        outsideCoverage: validated - inCoverage,
        betweenSamples: inCoverage - rows.length,
        utc,
      };
    },
  };
}
