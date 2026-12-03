const FLUSH_MS = 1000;
const RETRY_MS = 3000;
const BATCH_SIZE = 16;

export function gnssRunLog(bridge, onStatus) {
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
    const batch = entries.slice(saved, saved + BATCH_SIZE);
    sending = true;
    try {
      const response = await fetch(bridge + "/gnss-run-log/" + id, {
        method: "POST", headers: { "Content-Type": "text/plain;charset=UTF-8" },
        body: JSON.stringify(batch), keepalive: true, signal: AbortSignal.timeout(5000),
      });
      if (!response.ok) throw Error("HTTP " + response.status);
      saved += batch.length;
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
    entries.push({ seq: entries.length, utc: new Date().toISOString(), event, details });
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
