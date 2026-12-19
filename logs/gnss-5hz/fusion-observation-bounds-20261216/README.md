# 融合 5 Hz 收件观测区间边界复核

沿用两份 60 s 诊断回放的 Windows 跨进程归档。两份清单分别记录 300 条、295 条收件。复算从原始主机计数和收件日志逐条核对 GPST 诊断标尺上的求解、收件时刻及载荷字节。输入观测为归档的诊断场景。 [同批计数器原件](../fusion-pipe-20261216/README.md) · [五组对照和摘要](comparison.json)

收件观测范围由清单声明为左闭右开。只有收件时钟误差界完整落在该范围内，才进一步核对按时、新解和时延。可能跨越边界的收件记为 `consumer_event_observation_boundary_uncertain`。其误差范围完全在区间外时记为 `consumer_event_outside_observation_interval`。缺有效时延的逐窗结果留空。三维页显示边界不确定的窗数。

对正常录制做三组区间边界对照。保持原有 **101 ns** 消费者时钟上界、原始收件和载荷，只改变声明的观测区间端点。名义收件距两个边界各 50 ns 的组，在两端均跨越误差界。另两组分别把收件完全纳入和完全排除。

| 观测区间 | 旧版按时窗 | 新版按时窗 | 新版有效时延样本 |
| --- | ---: | ---: | ---: |
| 原正常记录 | 300/300 | 300/300 | 300 |
| 原 IMU 迟到记录 | 295/300 | 295/300 | 295 |
| 首末收件时标界完整落入区间 | 300/300 | 300/300 | 300 |
| 首末收件时标界跨越区间 | 300/300 | 298/300 | 298 |
| 首末收件时标界完整位于区间外 | 298/300 | 298/300 | 298 |

边界跨越组有两条不确定记录，最长连续未确认段为 200 ms。中间 298 条的逐窗结果与旧版相同。原生 CLI 和 WASM 在五组日志上的结果逐字段一致。Edge 三维页验证了边界提示和报告导出。529 项 Rust 默认回归通过，4 项按默认配置跳过。

原始收件计数为主机测量量。其在诊断 GPST 标尺上的表示、边界分类、覆盖和延迟为派生量，新增拟合量为空。观测范围窄化是诊断条件。本次修正统计准入，定位精度和收件延迟记为无优化。现场三路传感器对时及实际融合发布仍缺同期原件。

从仓库根目录执行复算，需保留修改前的导航模块和同目录的 WASM。

```powershell
cargo build --locked --release --bin starlink-simulate
node logs/gnss-5hz/fusion-observation-bounds-20261216/replay.mjs logs/gnss-5hz/fusion-observation-bounds-20261216 target/before-fusion-observation-bounds/navigation-core.mjs target/release/starlink-simulate.exe
```
