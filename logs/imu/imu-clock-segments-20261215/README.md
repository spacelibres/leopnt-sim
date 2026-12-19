# IMU PPS 缺失边沿分段回放

用原有合成 60 s、100 Hz 惯性清单及 GNSS、Ku 轨迹，在本机 WASM 以 200 ms 计划窗回放。给模拟传感器提供计数及对应的合成 1 Hz PPS 硬件边沿。缺口组移除第 20 s 的一条边沿，恢复组另给第 21 s 的独立初值。三组的六轴记录和卫星输入相同。 [原合成节拍试验](../../gnss-5hz/fusion-paced-replay-20261215/experiment.json) · [既有恢复初值说明](../../gnss-5hz/fusion-imu-reinitialization-20261215/experiment.json)

| 合成试验 | 旧版可用窗 | 新版可用窗 | 新版最长连续空档 |
| --- | ---: | ---: | ---: |
| PPS 完整 | 300/300 | 300/300 | 0 s |
| 少一条 PPS | 0/300 | 95/300 | 41 s |
| 少一条 PPS，有独立初值 | 0/300 | 290/300 | 2 s |

缺少边沿时，合格的时标覆盖区间为回放起点后的 0–19 s 和 21–60 s。实际准入还检查样点可用时刻和计划窗截止。缺口内无融合输出。表中可用窗是离线因果准入计数，硬件实测发布为 `null`。 [逐窗计数、边沿分段和 WASM 摘要](comparison.json)

在仓库根目录运行以下命令。

```powershell
node logs/imu/imu-clock-segments-20261215/compare.cjs target/browser-receiver-rinex-shared-parse.wasm target/browser-receiver-imu-clock-segments.wasm target/imu-clock-segments-comparison.json
```
