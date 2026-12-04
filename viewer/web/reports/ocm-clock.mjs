import kernel from "./naif0012-delta-at.json" with { type: "json" };

const NS = 1_000_000_000n;
const DAY_MS = 86_400_000;
const transitions = kernel.entries.map(([date, offset]) => ({
  midnight: Date.UTC(+date.slice(0, 4), +date.slice(5, 7) - 1, +date.slice(8)),
  offset,
}));

// A minimum of six places preserves the original diagnostic OCM noise seeds.
// Matching observations needs only significant digits. Neither form rounds.
export function canonicalUtc(value, minimumDigits = 0) {
  const parts = civilUtc(value);
  if (!parts) return null;
  const fraction = parts.fraction.replace(/0+$/, "").padEnd(minimumDigits, "0");
  return value.slice(0, 19) + (fraction ? "." + fraction : "") + "Z";
}

export function sameUtc(a, b) {
  const key = canonicalUtc(a);
  return key !== null && key === canonicalUtc(b);
}

// Display in the browser's time zone. Keep the UTC input for epoch matching.
export function localTimeFields(value) {
  const parts = civilUtc(value);
  if (!parts) return null;
  const { midnight, secondsOfDay, fraction } = parts;
  const leapSecond = secondsOfDay === 86400;
  // Date cannot represent :60. Use the preceding second's local minute and offset.
  const local = new Date(midnight + (leapSecond ? 86399 : secondsOfDay) * 1000);
  const pad = value => String(value).padStart(2, "0");
  const offset = -local.getTimezoneOffset();
  const minutes = Math.abs(offset);
  const zone = (offset < 0 ? "-" : "+") + pad(Math.floor(minutes / 60)) + ":" + pad(minutes % 60);
  const date = [String(local.getFullYear()).padStart(4, "0"), pad(local.getMonth() + 1), pad(local.getDate())].join("-");
  const time = [pad(local.getHours()), pad(local.getMinutes()), leapSecond ? "60" : pad(local.getSeconds())].join(":");
  return { date, time: time + "." + fraction.padEnd(3, "0").slice(0, 3) + " " + zone };
}

export function formatLocalMilliseconds(value) {
  const fields = localTimeFields(value);
  return fields ? fields.date + " " + fields.time : null;
}

function civilUtc(utc) {
  const m =
    typeof utc === "string" &&
    /^(\d{4}-\d{2}-\d{2})T(\d{2}):(\d{2}):(\d{2})(?:\.(\d{1,9}))?Z$/.exec(utc);
  if (!m || m[0] !== utc) return null;
  const [, date, hh, mm, ss, fraction = ""] = m;
  const midnight = Date.parse(date + "T00:00:00Z");
  if (
    !Number.isFinite(midnight) ||
    new Date(midnight).toISOString().slice(0, 10) !== date ||
    +hh > 23 ||
    +mm > 59
  )
    return null;
  const i = transitions.findLastIndex((x) => x.midnight <= midnight);
  const offset = transitions[i]?.offset,
    next = transitions[i + 1];
  const step =
    offset != null &&
    +hh === 23 &&
    +mm === 59 &&
    next?.midnight === midnight + DAY_MS
      ? next.offset - offset
      : 0;
  if (+ss >= 60 + step) return null;
  return {
    midnight,
    secondsOfDay: +hh * 3600 + +mm * 60 + +ss,
    offset,
    fraction,
  };
}

// Continuous TAI nanoseconds, using 1970-01-01 TAI as the arithmetic origin.
// Only integral civil midnights enter Date. Fractions never pass through it.
export function taiNanoseconds(utc) {
  const parts = civilUtc(utc);
  if (!parts) throw Error("无效的 OCM UTC 日期、秒标签或纳秒精度");
  const { midnight, secondsOfDay, offset, fraction } = parts;
  if (offset == null) throw Error("OCM 历元早于随附 NAIF 闰秒表的覆盖起点");
  return (
    BigInt(midnight / 1000 + secondsOfDay + offset) * NS +
    BigInt(fraction.padEnd(9, "0"))
  );
}

export function flightSeconds(elapsedNs) {
  return Number(elapsedNs / NS) + Number(elapsedNs % NS) / 1e9;
}

// The continuous diagnostic capture declares a latch ON a sample, with its
// clock origin at the first orbit epoch. Off-grid epochs have no such tick.
export function sampleTick(elapsedNs, rate) {
  if (
    typeof elapsedNs !== "bigint" ||
    !Number.isSafeInteger(rate) ||
    rate <= 0 ||
    elapsedNs < 0n
  )
    return null;
  const scaled = elapsedNs * BigInt(rate);
  if (scaled % NS) return null;
  const tick = Number(scaled / NS);
  return Number.isSafeInteger(tick) ? tick : null;
}
