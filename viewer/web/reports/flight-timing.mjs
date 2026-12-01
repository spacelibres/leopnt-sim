// Simulated flight seconds and browser elapsed milliseconds are separate.
export function timingAt(epochs, time, windows) {
  const current = epochs.findLast(epoch => Number.isFinite(epoch.t) && epoch.t <= time);
  const correction = epochs.findLast(epoch =>
    epoch.corrected && Number.isFinite(epoch.appliedAt) && epoch.appliedAt <= time);
  const record = current ? windows.get(current.utc) : null;
  let state = "等待首个观测历元";
  if (current) {
    if (Number.isFinite(current.availableAt) && current.availableAt > time) {
      state = "接收窗尚未闭合";
    } else if (current.capture?.pending) {
      state = "等待本窗 IQ 处理";
    } else if (correction === current) {
      state = "本窗已校正飞控";
    } else if (current.solution?.position_enu_m) {
      state = "本窗有解 · 飞控尚未采用";
    } else {
      state = "本窗无可用星链解";
    }
  }
  return {
    current, record, state,
    age: correction ? time - correction.appliedAt : null,
    usingInertial: !!correction && correction !== current,
  };
}

export function timingSummary(windows) {
  const elapsed = [...windows.values()].filter(window =>
    window.completed && Number.isFinite(window.totalMs)).map(window => window.totalMs);
  elapsed.sort((a, b) => a - b);
  const last = elapsed.length - 1;
  return { count: elapsed.length, p95: last < 0 ? null : elapsed[Math.ceil(.95 * elapsed.length) - 1] };
}
