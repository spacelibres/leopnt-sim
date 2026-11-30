// Unknown phase and gain cancel in the ordering of consecutive magnitudes.
// Sixteen order bits shortlist candidate offsets in the independent recording.
export function magnitudeIndex(words) {
  const n = words.length / 2,
    heads = new Int32Array(65536).fill(-1);
  const next = new Int32Array(Math.max(0, n - 16));
  let previous = 0,
    key = 0;
  for (let j = 0; j < n; j++) {
    const power = words[2 * j] ** 2 + words[2 * j + 1] ** 2;
    key = ((key << 1) | Number(power > previous)) & 65535;
    previous = power;
    if (j >= 16) {
      next[j - 16] = heads[key];
      heads[key] = j - 16;
    }
  }
  return { heads, next };
}

const adcRadius = Math.SQRT1_2;
const turn = 2 * Math.PI;

function measureCandidate(iq, magnitudes, words, start) {
  let lo = 0,
    hi = Infinity;
  for (let j = 0; j < magnitudes.length; j++) {
    const k = 2 * (start + j),
      x = Math.hypot(words[k], words[k + 1]);
    if (x === 0) return null;
    lo = Math.max(lo, (magnitudes[j] - adcRadius) / x);
    hi = Math.min(hi, (magnitudes[j] + adcRadius) / x);
    if (lo > hi) return null;
  }
  // y is within sqrt(1/2) counts of the unquantized complex phasor.
  // Every phase must lie in an interval around arg(y * conj(x)). Search
  // the declared unaliased half-band about DC, with one free initial phase.
  let lowSlope = -Math.PI / 2,
    highSlope = Math.PI / 2;
  const lower = [],
    upper = [];
  let previous = 0;
  for (let j = 0; j < magnitudes.length; j++) {
    const k = 2 * (start + j),
      x = words[k],
      y = words[k + 1],
      i = iq[2 * j],
      q = iq[2 * j + 1];
    const principal = Math.atan2(q * x - i * y, i * x + q * y);
    const angle = j
      ? principal + turn * Math.round((previous - principal) / turn)
      : principal;
    const error = Math.asin(adcRadius / magnitudes[j]);
    lower.push(angle - error);
    upper.push(angle + error);
    for (let u = 0; u < j; u++) {
      lowSlope = Math.max(lowSlope, (lower[j] - upper[u]) / (j - u));
      highSlope = Math.min(highSlope, (upper[j] - lower[u]) / (j - u));
      if (lowSlope > highSlope) return null;
    }
    previous = angle;
  }
  return { start, lo, hi, slope: [lowSlope, highSlope] };
}

export function matchDopplerWindow(iq, ref, threshold, rate) {
  const magnitudes = new Float64Array(iq.length / 2);
  let key = 0,
    run = 0,
    offset = -1;
  for (let j = 0; j < magnitudes.length; j++) {
    const i = iq[2 * j],
      q = iq[2 * j + 1],
      a = (magnitudes[j] = Math.hypot(i, q));
    // This bounds each phase error strictly below pi/4 for adjacent unwrapping.
    if (i === 32767 || i === -32768 || q === 32767 || q === -32768 || a <= 1)
      return null;
    if (!j || offset >= 0) continue;
    const difference = a - magnitudes[j - 1];
    run = Math.abs(difference) > 2 * adcRadius ? run + 1 : 0;
    key = ((key << 1) | Number(difference > 0)) & 65535;
    if (run === 16) offset = j - 16;
  }
  if (offset < 0) return null;
  let found = null;
  for (
    let j = ref.motionIndex.heads[key];
    j !== -1;
    j = ref.motionIndex.next[j]
  ) {
    const start = j - offset;
    if (start < 0 || start + magnitudes.length > ref.n) continue;
    const match = measureCandidate(iq, magnitudes, ref.words, start);
    if (!match) continue;
    if (found) return null;
    found = match;
  }
  if (!found || found.lo < threshold) return null;
  return {
    start: found.start,
    lo: found.lo,
    hi: found.hi,
    frequencyBounds: found.slope.map((s) => (s * rate) / turn),
  };
}
