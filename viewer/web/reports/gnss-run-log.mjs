const FLUSH_MS = 1000;
const RETRY_MS = 3000;
const BATCH_SIZE = 16;
const MAX_BODY_BYTES = 48 * 1024; // Keep within the local USB bridge's request limit.
const encoder = new TextEncoder();

export function gnssRunLog(bridge, onStatus, onEntry = () => {}) {
  const id = crypto.randomUUID();
  const name = "gnss-5hz-" + id + ".jsonl";
  const entries = [];
  let saved = 0, sending = false, timer, finished = false, failures = 0;

  function schedule(delay) {
    if (timer === undefined)
      timer = setTimeout(flush, delay);
  }

  async function flush() {
    clearTimeout(timer);
    timer = undefined;
    if (sending || saved === entries.length) return;
    let count = Math.min(entries.length - saved, BATCH_SIZE);
    let body = JSON.stringify(entries.slice(saved, saved + count));
    while (count > 1 && encoder.encode(body).length > MAX_BODY_BYTES) {
      count = Math.floor(count / 2);
      body = JSON.stringify(entries.slice(saved, saved + count));
    }
    sending = true;
    try {
      const response = await fetch(bridge + "/gnss-run-log/" + id, {
        method: "POST", headers: { "Content-Type": "text/plain;charset=UTF-8" },
        body, keepalive: true, signal: AbortSignal.timeout(5000),
      });
      if (!response.ok) throw Error("HTTP " + response.status);
      saved += count;
      failures = 0;
    } catch {
      failures++;
    } finally {
      sending = false;
      onStatus({ name, saved, pending: entries.length - saved, failed: failures > 0 });
      if (saved < entries.length && (!finished || failures < 3))
        schedule(failures ? RETRY_MS : 0);
    }
  }

  function add(event, details) {
    if (finished) return;
    const entry = { seq: entries.length, utc: new Date().toISOString(), event, details };
    entries.push(entry);
    onEntry(entry);
    schedule(FLUSH_MS);
  }

  return {
    add,
    flush,
    finish(details) {
      add("end", details);
      finished = true;
      void flush();
    },
    download() {
      const file = new Blob(entries.map(entry => JSON.stringify(entry) + "\n"),
        { type: "application/x-ndjson" });
      const url = URL.createObjectURL(file);
      const link = document.createElement("a");
      link.href = url;
      link.download = name;
      link.click();
      setTimeout(() => URL.revokeObjectURL(url), 500);
    },
  };
}
