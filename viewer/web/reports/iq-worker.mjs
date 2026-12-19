let receiverModule;

self.onmessage = async ({ data }) => {
  const performanceStages = {};
  try {
    const {
      assessFlightFiles, checkRecordingClock, decodeRecording,
      inspectAdcPps, inspectKuSite, inspectKuRover,
    } = await import("./iq-receiver.mjs?v=0.9.7");
    let metadata,
      meta,
      iq,
      modelReference,
      modelEmitters,
      portResponses,
      files = data.files ?? [];
    if (data.code5Example) {
      const name = "four-code5-diagnostic.json";
      const response = await fetch(new URL("./" + name, import.meta.url));
      if (!response.ok) throw Error("无法读取四星 Code 5 诊断输入");
      files = [new File([await response.blob()], name)];
    }
    if (new Set(files.map((f) => f.name)).size !== files.length)
      throw Error("所选文件包含重复的文件名");
    const metas = files.filter((f) => f.name.endsWith(".sigmf-meta"));
    if (metas.length > 1) throw Error("每次选择一份 SigMF 录波及其飞行日志");
    if (metas.length) {
      meta = metas[0];
      metadata = JSON.parse(await meta.text());
      const name =
        metadata.global?.["core:dataset"] ??
        meta.name.replace(/\.sigmf-meta$/, ".sigmf-data");
      iq = files.find((f) => f.name === name);
      if (!iq || iq === meta) throw Error("缺少元数据指定的数据文件 " + name);
      files = files.filter((f) => f !== meta && f !== iq);
    }
    if (files.some((f) => /\.(bin|sigmf-data)$/i.test(f.name)))
      throw Error("IQ 数据文件缺少对应的 .sigmf-meta");
    if (data.reference) {
      const name = "Starlink_Downlink_IQ_250MSps";
      const pair = await Promise.all(
        [".sigmf-meta", ".bin"].map(async (ext) => {
          const filename = name + ext,
            res = await fetch(
              new URL("../captures/" + filename, import.meta.url),
            );
          if (!res.ok)
            throw Error("构建目录中缺少参考录波，可选择本地 SigMF 文件");
          return new File([await res.blob()], filename);
        }),
      );
      [meta, iq] = pair;
    }
    const wasmStarted = performance.now();
    const reusedModule = receiverModule !== undefined;
    if (!receiverModule) {
      const res = await fetch(new URL("./browser-receiver.wasm?v=0.9.7", import.meta.url));
      if (!res.ok) throw Error("无法加载 250 MS/s 解码器");
      receiverModule = await WebAssembly.compile(await res.arrayBuffer());
    }
    const module = receiverModule;
    performanceStages.wasmMs = reusedModule ? null : performance.now() - wasmStarted;
    performanceStages.reusedModule = reusedModule;
    if (data.codedPort) {
      const synthesisStarted = performance.now();
      postMessage({ kind: "modulating" });
      const { generateCode5Port, code5PortSettings } = await import(
        "./code5-port.mjs?v=0.9.7"
      );
      const [source, orbits] = data.transmission
        ? [data.transmission, data.orbits]
        : await Promise.all(
            ["four-code5-diagnostic.json", "navigation-case.json"].map(
              async (name) => {
                const r = await fetch(new URL("./" + name, import.meta.url));
                if (!r.ok) throw Error("缺少单天线诊断输入 " + name);
                return r.json();
              },
            ),
          );
      const pair = await generateCode5Port(
        module,
        source,
        orbits,
        { ...code5PortSettings, ...data.settings },
        data.epoch,
      );
      ({ meta, iq } = pair);
      modelReference = pair.reference;
      modelEmitters = pair.modelEmitters;
      portResponses = pair.portResponses;
      performanceStages.synthesisMs = performance.now() - synthesisStarted;
    }
    const ppsLogs = files.filter((f) => f.name.endsWith(".adc-pps.json"));
    if (ppsLogs.length > 1) throw Error("每次只选择一份硬件 PPS 日志");
    const pps = ppsLogs[0];
    const siteFiles = files.filter((f) => f.name.endsWith(".ku-site.json"));
    if (siteFiles.length > 1) throw Error("每次只选择一份固定测站文件");
    const site = siteFiles[0];
    const roverFiles = files.filter((f) => f.name.endsWith(".ku-rover.json"));
    const references = files.filter((f) => f.name.endsWith(".ku-site-report.json"));
    if (roverFiles.length > 1 || references.length > 1)
      throw Error("请各选择一份移动端配置和参考站报告");
    const rover = roverFiles[0], reference = references[0];
    if (Boolean(rover) !== Boolean(reference))
      throw Error("移动端差分需要同时选择 .ku-rover.json 配置与 .ku-site-report.json 参考站报告");
    const emissionArtifacts = files.filter((f) => f.name.endsWith(".ku-emission-evidence"));
    if (emissionArtifacts.length > 1 || (emissionArtifacts.length && !rover))
      throw Error("移动端同发核验需要一份随 .ku-rover.json 导入的原始佐证文件");
    const emissionArtifact = emissionArtifacts[0];
    if ((pps || site || rover) && (!iq || data.replayArchive))
      throw Error("硬件 PPS 或固定测站文件须随对应的实机 SigMF 录波导入");
    files = files.filter((f) => f !== pps && f !== site && f !== rover &&
      f !== reference && f !== emissionArtifact);
    let flight = null;
    if (files.length && !data.replayArchive) {
      postMessage({ kind: "reading_flight" });
      flight = await assessFlightFiles(
        module,
        files,
        metadata?.global?.["leopnt:gate"]?.utc,
      );
      if (data.code5Example && flight.receiver_log?.diagnostic !== true)
        throw Error("四星算例缺少诊断标记");
      if (data.code5Example) {
        const { compareFourCode5Example } = await import("./code5-port.mjs?v=0.9.7");
        const archive = await fetch(
          new URL("./navigation-case.json", import.meta.url),
        )
          .then((res) => (res.ok ? res.arrayBuffer() : null))
          .catch(() => null);
        flight.four_code5_comparison = await compareFourCode5Example(
          flight,
          archive,
        );
      }
    }
    if (data.replayArchive && !iq) throw Error("请选择接收机的 SigMF 元数据和对应 IQ，可同时选择 OCM 原文");
    if (!iq) {
      if (!flight) throw Error("请选择飞行、锁定日志或 SigMF 录波");
      postMessage({ kind: "complete", result: null, flight });
      return;
    }
    const isPort =
      metadata?.global && Object.hasOwn(metadata.global, "leopnt:antenna_port");
    if (!data.replayArchive && (
      isPort ||
      (metadata?.global && Object.hasOwn(metadata.global, "leopnt:gate"))
    )) {
      if (pps || site || rover) throw Error("PPS 与固定测站核对需要实机录波");
      const res = await fetch(
        new URL("./navigation-case.json", import.meta.url),
      );
      if (!res.ok) throw Error("无法读取虚拟接收参考模板与 OCM");
      const { replayAntennaPort, replayGate } = await import("./gate-recording.mjs");
      const replay = isPort ? replayAntennaPort : replayGate;
      const gate = await replay(
        metadata,
        new Uint8Array(await iq.arrayBuffer()),
        await res.json(),
        flight,
      );
      gate.filename = iq.name;
      postMessage({ kind: "complete", result: null, flight, gate }, [
        gate.frame.bytes.buffer,
      ]);
      return;
    }
    const reader = new FileReaderSync();
    let cache = new Uint8Array(),
      base = 0;
    const decodeStarted = performance.now();
    const result = await decodeRecording({
      module,
      compareTracking: data.compareTracking === true,
      onTracking: (mode) => postMessage({kind: "tracking", mode}),
      compareDwells: !data.epoch?.templateAssignments,
      fixedDwells: data.fixedDwells === true,
      metadataFilename: meta.name,
      metadataBytes: await meta.arrayBuffer(),
      filename: iq.name,
      size: iq.size,
      read(start, count) {
        if (data.fixedDwells)
          return new Uint8Array(
            reader.readAsArrayBuffer(iq.slice(start, start + count)),
          );
        if (start < base || start + count > base + cache.length) {
          base = start;
          cache = new Uint8Array(
            reader.readAsArrayBuffer(
              iq.slice(base, base + Math.max(count, 1024 * 1024)),
            ),
          );
        }
        return cache.subarray(start - base, start - base + count);
      },
      onProgress: (bytes, total, windows) =>
        postMessage({ kind: "progress", bytes, total, windows }),
    });
    performanceStages.decodeMs = performance.now() - decodeStarted;
    if (data.replayArchive) {
      const {readReplayOrbits, recordingSources} = await import("./recording-sources.mjs");
      const {archivedReplayOrbits} = await import("./archived-replay.mjs");
      const times = new Set(data.replayArchive.epochs.map(e => e.utc));
      for (const w of result.windows) for (const r of w.verified_code5_records)
        if (r.message_utc) times.add(r.message_utc);
      const extra = await readReplayOrbits(module, files, [...times]);
      postMessage({kind: "matching_orbits"});
      const archived = await archivedReplayOrbits(result, data.replayArchive, extra);
      const plan = recordingSources(result, data.replayArchive, [...archived.orbits, ...extra]);
      plan.report.orbit_search = archived.audit;
      postMessage({kind: "replay_sources", plan});
      return;
    }
    const validationStarted = performance.now();
    if (pps) result.adc_pps_timing = await inspectAdcPps(module, result, await pps.arrayBuffer());
    if (site) result.ku_fixed_site = await inspectKuSite(module, result, await site.arrayBuffer());
    if (rover) {
      const [referenceBytes, roverBytes, evidenceBytes] = await Promise.all([
        reference.arrayBuffer(), rover.arrayBuffer(), emissionArtifact?.arrayBuffer(),
      ]);
      result.ku_rover = await inspectKuRover(module, result, referenceBytes, roverBytes, evidenceBytes);
    }
    const clockCheck = await checkRecordingClock(module, flight, result);
    if (clockCheck) result.iq_clock_check = clockCheck;
    if (!result.end.diagnostic && result.windows.some(w => w.verified_code5_records.length)) {
      postMessage({kind: "matching_orbits"});
      const {checkRecordingOrbits} = await import("./archived-replay.mjs");
      const inputs = new Set(flight?.input_files.filter(f => f.role === "ocm").map(f => f.path));
      await checkRecordingOrbits(module, result, files.filter(f => inputs.has(f.name)));
    }
    if (result.end.code5_bursts) {
      const { compareCode5Simulation } = await import("./code5-port.mjs?v=0.9.7");
      result.simulation_check = compareCode5Simulation(result, modelReference);
    }
    performanceStages.validationMs = performance.now() - validationStarted;
    postMessage({
      kind: "complete",
      ...(data.codedPort && { performanceStages }),
      result,
      flight,
      iqFile: iq,
      ...(modelEmitters && { modelEmitters }),
      ...(portResponses &&
        modelReference?.dataset_sha512 === result.end.dataset_sha512 &&
        modelReference.metadata_sha256 === result.end.metadata_sha256 &&
        modelReference.utc === result.end.code5_bursts?.utc &&
        result.end.reference_hash_status === "verified" && {
          portResponses,
        }),
      ...(result.end.code5_bursts && { metaFile: meta }),
    });
  } catch (e) {
    postMessage({ kind: "error", reason: e.message || String(e),
      ...(data.codedPort && { performanceStages }) });
  }
};
