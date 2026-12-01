import { buildOrbitTrack } from "./navigation-core.mjs";

self.onmessage = ({ data: { id, states, span, anchoredEnd } }) => {
  try {
    const track = buildOrbitTrack(states, span, anchoredEnd);
    if (!track) throw Error("短弧初始状态或跨度无效");
    self.postMessage({ id, track }, [track.buffer]);
  } catch (error) {
    self.postMessage({ id, error: error.message });
  }
};
