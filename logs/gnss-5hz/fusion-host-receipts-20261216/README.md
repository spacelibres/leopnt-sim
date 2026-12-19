# 融合发布回放的主机计数器复核

Windows 的 `fusion-timing --consumer-process` 在求解端和独立消费进程记录原始 QPC 计数及各自载荷的 SHA-256。新导出的 `delivery_trace_input` 包含 `host_receipts`，并启用 `require_host_receipt_binding`。重新导入时核对两个进程、共同计数器会话、频率、记录顺序、观测范围和时标界限。每个事件通过整数算术由原始计数重新换算成回放 GPST，并逐端核对载荷摘要。与原件不符的历元退出覆盖与延迟评分。审计还会单列原始主机记录有该窗而导出文件省略该行的数量。 [Windows QPC 的跨线程时标与精度说明](https://learn.microsoft.com/en-us/windows/win32/sysinfo/acquiring-high-resolution-time-stamps)

使用既有的静止诊断输入重新运行 60 秒，共 300 个 200 ms 计划窗。两进程实测的原件全部通过。三组对照保留同一次实录的原始主机计数与摘要，只修改导入文件。

| 导入条件 | 旧版按时窗 | 新版按时窗 | 新版时延样本 |
| --- | ---: | ---: | ---: |
| 原件 | 300/300 | 300/300 | 300 |
| 将一条消费端导出时间移动 100 ns | 300/300 | 299/300 | 299 |
| 两端载荷均添加尾随空格，保留数值及回放输入摘要 | 300/300 | 0/300 | 0 |
| 省略一条导出行，保留原始主机证据 | 299/300 | 299/300 | 299 |

原件的本机求解完成至收件 P95 为 **0.097698–0.098102 ms**。新版在省略行的对照中明确报告一个有主机原件但缺导出行的窗。必需的主机记录缺失，或提交的时标误差上界小于 QPC 换算所需界限时，拒绝整份验收。旧格式清单可按原有口径审计。 [两端原件及捕获结果](capture.json) · [两版核验与发布统计](comparison.json)

主机计数与载荷取自本机两个进程，摘要、回放时间换算、覆盖和延迟为派生量，拟合量为空。该试验的源 GNSS、Ku 和 IMU 输入属于诊断回放，现场采样时间、飞行精度及实机融合发布时刻仍待取得独立证据。

541 项 Rust 测试通过，4 项按默认配置跳过。四组对照的原生 CLI 与 WASM 结果逐字段一致。Edge 加载实际的 60 秒回放清单，显示 300 窗主机原件核验通过，导出的发布审计与原生实录一致。

运行完整对照时，改动前的 `navigation-core.mjs` 与对应 `browser-receiver.wasm` 放在 `target/fusion-host-receipts-20261216/before/`。追加 `--reuse-capture` 可复核本目录的实录，无需重新计时。

```powershell
cargo build --locked --release --bin starlink-simulate
node --max-old-space-size=3072 logs/gnss-5hz/fusion-host-receipts-20261216/replay.mjs
```
