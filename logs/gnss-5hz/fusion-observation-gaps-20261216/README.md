# 融合 5 Hz 收件观测断档复核

融合收件清单可在 `delivery_trace.consumer_observation_gaps` 提供零个或多个已确认的日志观测空档。每段采用 GPST 的 `from` 和 `until`，左闭右开，须按先后顺序排列，处于原有 `consumer_observation` 范围内且互不重叠。完整收件时标界必须落入一段连续观测区间。完全处于观测空档的记录标为 `consumer_event_in_observation_gap`，跨到连续观测边缘的记录标为 `consumer_event_observation_boundary_uncertain`。历史清单省略此项时保持原有报告。

固定覆盖始终以全部计划窗为分母。滚动覆盖只纳入完全落在任一连续观测段内的窗口，再用所有合格窗口总数汇总。报告另给出计划内已观测时长的下界，保守舍去不足整纳秒的两端。最长确定空窗跨度分别在各连续段内计算。

复用原来 60 s 的 Windows 双进程收件记录，重新核对 300 组 QPC 秒数换算及载荷字节。只在诊断清单中声明相对计划起点 `[20.0, 21.0)` 和 `[40.0, 40.4)` s 为收件监控空档，对应 7 个计划窗。另做一组在观测有效区间内少存一条收件的反例。这两个空档和少存记录都是对照条件。 [原始跨进程记录](../fusion-pipe-20261216/README.md) · [五组记录与指标](comparison.json)

| 记录条件 | 固定按时窗 | 滚动覆盖下界 | 时延样本 |
| --- | ---: | ---: | ---: |
| 原始连续记录 | 300/300 | 99.96% | 300 |
| 省去空档内 7 条，仍声明连续监控 | 293/300 | 97.62% | 293 |
| 声明两段空档，保留原件中的行 | 293/300 | 99.96% | 293 |
| 声明两段空档，省去空档内 7 条 | 293/300 | 99.96% | 293 |
| 声明两段空档，观测期内再少存 1 条 | 292/300 | 99.61% | 292 |

有空档的对照覆盖 58.60/60.00 s，滚动统计分母为 58,000,000,003 个整纳秒窗起点。两组覆盖下界的区别来自监控范围。保留空档中的七行时，原件仍可回查且全部退出收件评分。边界错序、重叠或越界时拒绝清单。五组的原生 CLI 和 WASM 报告逐字段一致，Edge 页面显示观测空档及已观测时长。531 项 Rust 默认回归通过，4 项按默认配置跳过。

主机收件计数为测量量，窗口、时长、覆盖率和延迟为派生量，新增拟合量为空。定位精度和传输速度记为无优化。硬件融合发布仍缺同场传感器原件、采样时间和消费端日志。

从仓库根目录复算，需要保留改动前的加载模块和同目录 WASM。

```powershell
cargo build --locked --release --bin starlink-simulate
node logs/gnss-5hz/fusion-observation-gaps-20261216/replay.mjs logs/gnss-5hz/fusion-observation-gaps-20261216 target/before-fusion-observation-gaps/navigation-core.mjs target/release/starlink-simulate.exe
```
