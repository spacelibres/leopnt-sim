import { encodeAntennaPort } from "./gate-recording.mjs";

// Queue epoch references during accelerated flight. Only the active epoch is
// synthesized and decoded. A seek can supersede the queue and running worker.
export function flightPortReceiver(
  refresh,
  openWorker = () =>
    new Worker(new URL("./iq-worker.mjs", import.meta.url), { type: "module" }),
) {
  let active = null,
    cached = null;
  const queue = new Set();
  function stop() {
    active?.controller.abort();
    active?.worker?.terminate();
    active = null;
    cached = null;
    queue.clear();
  }
  function filesFor(epoch) {
    if (active?.epoch === epoch) return active.files;
    if (cached?.epoch === epoch) return cached.files;
    return encodeAntennaPort(epoch.iq, epoch.samplePortHistory);
  }
  async function next() {
    if (active || !queue.size) return;
    const [epoch] = queue;
    queue.delete(epoch);
    cached = null;
    const controller = new AbortController();
    const files = encodeAntennaPort(epoch.iq, () =>
      epoch.samplePortHistory(controller.signal),
    );
    const job = (active = { epoch, files, controller, worker: null });
    function finish(error) {
      if (job !== active) return;
      job.worker?.terminate();
      if (error) epoch.portDecodeError = error;
      else cached = { epoch, files };
      active = null;
      next();
      refresh();
    }
    try {
      const pair = await files;
      if (job !== active) return;
      const worker = openWorker();
      job.worker = worker;
      worker.onerror = (e) => finish(e.message || "接收机异常退出");
      worker.onmessage = ({ data }) => {
        if (job !== active) return;
        if (data.kind === "error") return finish(data.reason);
        if (data.kind !== "complete") return;
        const r = data.result;
        if (
          !r?.end.diagnostic ||
          r.end.simulation_port?.latch_tick !== epoch.iq.latch_tick ||
          r.end.simulation_port.utc !== epoch.utc ||
          r.end.reference_hash_status !== "verified"
        )
          return finish("连续端口录波的历元或来源校验失败");
        epoch.decodedPort = {
          count: r.windows.reduce(
            (n, w) => n + w.verified_code5_records.length,
            0,
          ),
          fleets: r.end.decoded_fleet_numbers,
        };
        finish();
      };
      worker.postMessage({ files: [pair.meta, pair.iq] });
    } catch (error) {
      finish(error.message);
    }
  }
  function follow(epoch, prioritize = false) {
    if (prioritize && active && active.epoch !== epoch) stop();
    if (
      !epoch?.iq?.antenna_port?.bytes ||
      epoch.decodedPort ||
      epoch.portDecodeError ||
      active?.epoch === epoch
    )
      return;
    queue.add(epoch);
    next();
  }
  return {
    follow,
    filesFor,
    stop,
    isReading: (epoch) => active?.epoch === epoch,
  };
}
