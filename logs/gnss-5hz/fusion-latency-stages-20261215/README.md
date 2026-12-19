# 融合收件时延分解复核

复用两轮已有的 60 s 原生本机录制。记录的求解完成时标和消费者收件时标为主机测量量。两轮的惯性及卫星定位输入为诊断数据。窗口计数、时延上下界和 P95 为派生量。新版保留既有报告字段，现场融合发布仍缺同期原件。

| 诊断录制 | 按时窗 | 定位历元到收件 P95 | 输入到齐到完成 P95 | 完成到收件 P95 |
| --- | ---: | ---: | ---: | ---: |
| 正常 | 300/300 | 2.6039 ms | 0.5545 ms | 0.0576 ms |
| 一条 IMU 样点迟到 | 295/300 | 2.5924 ms | 0.5379 ms | 0.0669 ms |

在仓库根目录用保存的两版 WASM 和已归档清单复算。脚本按清单原件独立检查逐窗的历元至收件时延，以及该项和传输时延的 P95，同时逐字段核对既有报告。 [摘要及哈希](comparison.json) · [两轮录制](../fusion-paced-replay-20261215/)

```powershell
node logs/gnss-5hz/fusion-latency-stages-20261215/compare.cjs target/browser-receiver-before-fusion-stages.wasm viewer/web/reports/browser-receiver.wasm logs/gnss-5hz/fusion-paced-replay-20261215 target/fusion-latency-stage-comparison.json
```
