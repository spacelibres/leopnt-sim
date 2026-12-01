// Temporal admission for complete ADC spans. Capture can advance while a
// decoder is busy. Jobs carry receive time from the ADC clock.
export function passiveQueue(maxAgeMs = null, capacity = 50) {
  const waiting = [];
  let latest = -Infinity;
  const stale = (time, now) => maxAgeMs !== null && now - time > maxAgeMs;
  return {
    get size() { return waiting.length; },
    add(job, now) {
      if (stale(job.readyAt, now)) return { accepted: false, dropped: [job] };
      waiting.push(job);
      const overflow = Math.max(0, waiting.length - capacity);
      return { accepted: true, dropped: waiting.splice(0, overflow) };
    },
    take(now) {
      const expired = [];
      while (waiting.length && stale(waiting[0].readyAt, now)) expired.push(waiting.shift());
      return { job: waiting.shift(), expired };
    },
    admit(sample, observedAt, now) {
      if (stale(observedAt, now)) return "expired";
      if (sample <= latest) return "older";
      latest = sample;
      return "published";
    },
  };
}
