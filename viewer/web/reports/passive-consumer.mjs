import { decodePassiveFlight } from "./passive-receive.mjs?v=0.9.7";

self.onmessage = ({ data: { id, bytes, firstSample, clock } }) => {
  try {
    const started = performance.now();
    const report = decodePassiveFlight(bytes, firstSample, clock);
    self.postMessage({ kind: "decoded", id, report, startedAt: performance.timeOrigin + started });
  } catch (error) {
    self.postMessage({ kind: "error", id, reason: error.message || String(error) });
  }
};
self.postMessage({ kind: "ready" });
