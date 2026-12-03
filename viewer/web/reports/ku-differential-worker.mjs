import { calculateSimulationCore } from "./navigation-core.mjs";

self.onmessage = async ({ data }) => {
  try {
    if (!["overlap-flight", "navigation-case"].includes(data.caseName))
      throw Error("未知轨道算例");
    const response = await fetch(new URL(data.caseName + ".json", import.meta.url));
    if (!response.ok) throw Error("无法读取本地 OCM 算例");
    const caseJson = await response.text();
    const started = performance.now();
    const result = calculateSimulationCore("ku_differential_trial", { case_json: caseJson });
    self.postMessage({ result, caseName: data.caseName, durationMs: performance.now() - started });
  } catch (error) {
    self.postMessage({ error: error.message });
  }
};

self.postMessage({ ready: true });
