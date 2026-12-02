import { displayOrbitAnchors } from "./archived-replay.mjs";
import { flightSeconds, taiNanoseconds } from "./ocm-clock.mjs";
import { sampleOrbitPositions, setOrbitTrackInput } from "./navigation-core.mjs";

const maxArcSeconds = 60;
const unavailable = reason => ({ layer: null, reason });

export function continuousOrbits(readCatalogue, invalidate) {
  let worker, timeline, series, loaded, nextId = 0;
  const brackets = new Map();

  function getWorker() {
    if (worker) return worker;
    worker = new Worker(new URL("./orbit-display-worker.mjs", import.meta.url), { type: "module" });
    worker.onmessage = ({ data: { id, track, error } }) => {
      const arc = [...brackets.values()].find(arc => arc.id === id);
      if (!arc) return;
      arc.track = track;
      arc.error = error;
      invalidate();
    };
    worker.onerror = () => {
      worker.terminate();
      worker = null;
      for (const arc of brackets.values()) {
        if (!arc.track) arc.error = "轨道传播后台任务不可用";
      }
      invalidate();
    };
    return worker;
  }

  function request(index) {
    if (brackets.has(index)) return brackets.get(index);
    const left = timeline[index], right = timeline[index + 1];
    const span = right ? right.time - left.time : maxArcSeconds;
    const arc = { id: ++nextId, time: left.time, span };
    brackets.set(index, arc);
    if (span <= 0 || span > maxArcSeconds) {
      arc.error = "相邻 OCM 历元超过短弧范围";
      return arc;
    }
    (async () => {
      const anchors = await displayOrbitAnchors(await readCatalogue(), left.utc, right?.utc);
      if (brackets.get(index) !== arc) return;
      if (!anchors) throw Error("缺少经过校验的 OCM 位置与速度");
      const { states, names } = anchors;
      arc.names = names;
      arc.vertices = new Float32Array(names.length * 9);
      for (let i = 0; i < arc.vertices.length; i += 9)
        arc.vertices.set([0.30, 0.67, 0.85], i + 3);
      arc.firstUtc = left.utc;
      arc.lastUtc = right?.utc ?? null;
      getWorker().postMessage({ id: arc.id, states, span, anchoredEnd: !!right }, [states.buffer]);
    })().catch(error => {
      arc.error = error.message;
      invalidate();
    });
    return arc;
  }

  return (epochs, time, frame, includeEcef = false) => {
    if (!epochs?.length) return unavailable("缺少飞行历元");
    if (series !== epochs) {
      const origin = taiNanoseconds(epochs[0].utc);
      timeline = epochs.map(({ utc }) => ({ utc, time: flightSeconds(taiNanoseconds(utc) - origin) }));
      series = epochs;
      brackets.clear();
      loaded = null;
    }
    const i = timeline.findLastIndex(epoch => epoch.time <= time);
    if (i < 0) return unavailable("当前时刻早于首个 OCM 锚点");
    for (const index of brackets.keys()) if (Math.abs(index - i) > 1) brackets.delete(index);
    const arc = request(i);
    if (arc.error) return unavailable(arc.error);
    if (!arc.track) return unavailable("正在计算 HPOP 6×6 短弧");
    if (i + 1 < timeline.length) request(i + 1);
    if (loaded !== arc) {
      setOrbitTrackInput(arc.track);
      loaded = arc;
    }
    const positions = sampleOrbitPositions(arc.span, time - arc.time);
    if (!positions) return unavailable("当前时刻超出 HPOP 短弧");
    const [ox, oy, oz] = frame.origin;
    const axes = frame.axes;
    for (let row = 0; row < arc.names.length; row++) {
      const x = positions[row * 3] - ox, y = positions[row * 3 + 1] - oy, z = positions[row * 3 + 2] - oz;
      for (let axis = 0; axis < 3; axis++) {
        const [a, b, c] = axes[axis];
        arc.vertices[row * 9 + axis] = (a * x + b * y + c * z) * 1e-6;
      }
    }
    return {
      reason: null,
      layer: {
        time, vertices: arc.vertices, names: arc.names, firstUtc: arc.firstUtc, lastUtc: arc.lastUtc,
        ecef: includeEcef ? positions.slice() : null,
        provenance: "derived", diagnostic: true,
      },
    };
  };
}
