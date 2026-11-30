// Keep a complete 50 ms capture on one plot. Retunes, counter gaps and
// independently decoded fixed dwells always start a new display interval.
export function waterfallWindows(dataset) {
  const groups = [];
  for (const [index, w] of dataset.windows.entries()) {
    const prev = groups.at(-1);
    const adjacent =
      prev &&
      BigInt(prev.sample_start) + BigInt(prev.sample_count) ===
        BigInt(w.sample_start);
    if (
      !adjacent ||
      w.capture_segment_sample_start !== prev.capture_segment_sample_start ||
      dataset.end.receiver_policy === "fixed_single_adc_dwells" ||
      prev.sample_count + w.sample_count > 12_500_000
    ) {
      groups.push({
        sample_start: w.sample_start,
        sample_count: 0,
        parts: [],
        firstIndex: index,
        capture_segment_sample_start: w.capture_segment_sample_start,
        metadata_at_segment_start_utc: w.metadata_at_segment_start_utc,
        metadata_center_frequency_hz: w.metadata_center_frequency_hz,
        missing_samples_before_segment: w.missing_samples_before_segment,
      });
    }
    const group = groups.at(-1);
    group.parts.push({
      sample_start: w.sample_start,
      sample_count: w.sample_count,
      window_sha256: w.window_sha256,
    });
    group.sample_count += w.sample_count;
  }
  return groups;
}

// The receiver has already verified the layout. Re-read the selected window and
// compare its interleaved byte digest before publishing any per-lane power.
export async function captureWaterfall(
  module,
  { file, firstSample, window, channels, lane, spec, rate },
) {
  if (
    !file ||
    !Number.isSafeInteger(channels) ||
    channels < 1 ||
    !Number.isSafeInteger(lane) ||
    lane < 0 ||
    lane >= channels ||
    rate !== 250000000 ||
    spec?.window !== "periodic_hann" ||
    spec.window_samples !== 1000 ||
    spec.fft_bins !== 1024 ||
    spec.frequency_order !== "ascending_from_negative_nyquist" ||
    spec.unit !== "ADC_count^2/Hz" ||
    !window
  )
    throw Error("缺少已核对的采样窗、通道或频谱参数");
  const count = window.sample_count,
    stride = 4 * channels;
  const exactIndex = (value) =>
    Number.isSafeInteger(value)
      ? value >= 0
      : typeof value === "string" && /^(0|[1-9]\d*)$/.test(value);
  if (!exactIndex(firstSample) || !exactIndex(window.sample_start))
    throw Error("缺少可无损读取的文件样点编号");
  const parts = window.parts ?? [window];
  let next = BigInt(window.sample_start);
  for (const part of parts) {
    if (
      !exactIndex(part.sample_start) ||
      next !== BigInt(part.sample_start) ||
      !Number.isSafeInteger(part.sample_count) ||
      part.sample_count < 1 ||
      !/^[a-f0-9]{64}$/.test(part.window_sha256)
    )
      throw Error("缺少连续且已校验的采样窗");
    next += BigInt(part.sample_count);
  }
  const startByte =
    Number(BigInt(window.sample_start) - BigInt(firstSample)) * stride;
  const endByte = startByte + count * stride;
  if (
    !Number.isSafeInteger(count) ||
    count < 1 ||
    !Number.isSafeInteger(startByte) ||
    startByte < 0 ||
    !Number.isSafeInteger(endByte) ||
    endByte > file.size ||
    !parts.length ||
    next !== BigInt(window.sample_start) + BigInt(count)
  )
    throw Error("采样窗超出当前 IQ 文件");
  const length = spec.window_samples,
    hop = length / 2,
    bins = spec.fft_bins;
  const rowSamples = Math.max(length, Math.ceil(count / 500 / hop) * hop);
  const power = new Float32Array(Math.ceil(count / rowSamples) * bins);
  const { exports: api } = await WebAssembly.instantiate(module, {
    receiver: {
      read_iq() {
        return -1;
      },
      output_line() {},
    },
  });
  let rows = 0,
    covered = 0,
    min = Infinity,
    max = 0;
  let partIndex = 0,
    partOffset = 0,
    partBytes;
  async function fillRow(input, size) {
    let copied = 0;
    while (copied < size) {
      if (!partBytes) {
        const part = parts[partIndex];
        const offset =
          Number(BigInt(part.sample_start) - BigInt(firstSample)) * stride;
        const length = part.sample_count * stride;
        partBytes = new Uint8Array(
          await file.slice(offset, offset + length).arrayBuffer(),
        );
        if (partBytes.length !== length) throw Error("采样窗读取不完整");
        if (parts.length > 1) {
          const digest = new Uint8Array(
            await crypto.subtle.digest("SHA-256", partBytes),
          );
          const hex = Array.from(digest, (b) =>
            b.toString(16).padStart(2, "0"),
          ).join("");
          if (hex !== part.window_sha256)
            throw Error("当前采样窗的 SHA-256 与解码时不符");
        }
      }
      const sizeHere = Math.min(size - copied, partBytes.length - partOffset);
      new Uint8Array(api.memory.buffer, input + copied, sizeHere).set(
        partBytes.subarray(partOffset, partOffset + sizeHere),
      );
      copied += sizeHere;
      partOffset += sizeHere;
      if (partOffset === partBytes.length) {
        partIndex++;
        partOffset = 0;
        partBytes = null;
      }
    }
  }
  for (let i = 0; i < count; ) {
    const remaining = count - i;
    // A short tail can extend the last row by a complete overlapping Hann window.
    const samples = remaining < rowSamples + length ? remaining : rowSamples;
    const size = samples * stride;
    const input = api.reserve_request(size);
    await fillRow(input, size);
    const ptr = api.waterfall_row(channels, lane);
    if (samples < length && !ptr) break;
    if (!ptr || samples < length) throw Error("接收机未返回完整的频谱行");
    const row = new Float32Array(api.memory.buffer, ptr, bins);
    for (const value of row) {
      if (!Number.isFinite(value) || value < 0) throw Error("频谱值无效");
      if (value > 0) min = Math.min(min, value);
      max = Math.max(max, value);
    }
    power.set(row, rows++ * bins);
    covered = i + length + Math.floor((samples - length) / hop) * hop;
    i += samples;
  }
  const digest = api.waterfall_window_digest();
  const hash = Array.from(
    new Uint8Array(api.memory.buffer, digest, 32),
    (byte) => byte.toString(16).padStart(2, "0"),
  ).join("");
  if (parts.length === 1 && hash !== parts[0].window_sha256)
    throw Error("当前采样窗的 SHA-256 与解码时不符");
  if (!rows)
    throw Error(
      "本窗只有 " + count + " 个连续复样点，Hann 窗需要 " + length + " 个",
    );
  return {
    meta: {
      source: file.name,
      sample_count: count,
      sample_rate_hz: rate,
      row_samples: rowSamples,
      fft_bins: bins,
      hop_samples: hop,
      window_samples: length,
      storage_sample_start: String(window.sample_start),
      window_sha256: hash,
      covered_samples: covered,
      adc_channel_index: lane,
    },
    rows,
    power: power.subarray(0, rows * bins),
    minDb: max ? 10 * Math.log10(min) : null,
    maxDb: max ? 10 * Math.log10(max) : null,
  };
}

if (
  typeof DedicatedWorkerGlobalScope !== "undefined" &&
  self instanceof DedicatedWorkerGlobalScope
) {
  self.onmessage = async ({ data }) => {
    try {
      const response = await fetch(
        new URL("./browser-receiver.wasm", import.meta.url),
      );
      if (!response.ok) throw Error("无法加载接收机频谱计算模块");
      const module = await WebAssembly.compile(await response.arrayBuffer());
      const result = await captureWaterfall(module, data);
      self.postMessage({ result }, [result.power.buffer]);
    } catch (error) {
      self.postMessage({ reason: error.message });
    }
  };
}
