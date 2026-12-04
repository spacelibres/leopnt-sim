// Display time is tied to the producer's monotonic replay clock. Drain the
// receiver through the freshness deadline of the observation interval.
export function passivePlaybackTime(anchor, end, wallAnchor, now, finishedAt, maxAgeMs) {
  if (wallAnchor == null) return { time: anchor, atEnd: false };
  const limit = end + maxAgeMs / 1000;
  const sceneTime = stamp => anchor + (stamp - wallAnchor) / 1000;
  const stop = finishedAt == null ? limit : Math.min(limit, Math.max(end, sceneTime(finishedAt)));
  return {
    time: Math.max(anchor, Math.min(stop, sceneTime(now))),
    atEnd: finishedAt != null && sceneTime(now) >= stop,
  };
}

// A normal playhead replays actual result availability. Explicitly opening a
// window instead inspects that historical receipt at its observation epoch.
export function passiveTimelineFrame(windows, time, selected, maxAgeSeconds, showTrail = true) {
  const historical = selected != null;
  const visible = windows.filter((window, index) => window &&
    (historical ? index <= selected : window.availableAt <= time));
  const current = historical ? windows[selected] : visible.at(-1);
  const candidate = current?.fix ?? null;
  const age = candidate ? Math.max(0, time - candidate.time) : null;
  const expired = !historical && maxAgeSeconds != null && age > maxAgeSeconds;
  const fix = expired ? null : candidate;
  if (!showTrail) return { current, fix, age, expired, historical, segments: [] };
  const trail = [];
  for (const window of visible) {
    if (window.fix) trail.push({ id: window.id, position: window.fix.position });
  }
  const segments = [];
  for (let i = 1; i < trail.length; i++) {
    if (trail[i - 1].id + 1 === trail[i].id)
      segments.push([trail[i - 1].position, trail[i].position]);
  }
  return { current, fix, age, expired, historical, segments };
}
