# 提前切换广播星历的实测核验

使用既有的 BRUX、Delft 和武汉九峰在 2024-03-15 与 2024-05-11 的 RINEX 和 DLR NAV。两边都使用 15° 仰角和 1,000 m 同参考时刻星历位置差门限。候选新增 1,000 m 的提前切换星历位置差门限。武汉九峰 5 月另核对同时启用 20 m 伪距残差门限的配置。 [原件和固定参考](../storm-2024132/README.md) · [上一轮整日基线](../same-toe-orbit-screen-20261216/comparison.json)

十二历元独立复核保留裁剪后 OBS 的 SHA-256。另在诊断中仅移除 DLR 2024 年积日 132 NAV 的两个 C05 记录，复核 07:00 与 23:00 GPST 的误差是否随星历记录变化。生产回放保留原始 NAV。星位差和误差为派生量，实际接收机收件时刻及独立轨道真值缺测。 [早切换证据](focus.json) · [省略两条档案记录的诊断](broadcast-record-probe.json)

整日复算中，武汉九峰 5 月原始双频三维 RMSE 从 288.61 m 降至 8.57 m，出解由 2,878 增至 2,880。最大误差从 14,860.62 m 降至 86.53 m。启用原有 20 m 残差门限时，最大误差两版同为 24.22 m，候选仍恢复 2 个历元。 [整日对照](comparison.json) · [武汉九峰逐星结果](jfng-132.json)

从仓库根目录执行。整日复验按文件名对应测站与日期，标准试验可选 `brux-075`、`brux-132`、`delft-075`、`delft-132`、`jfng-075`、`jfng-132`。附加 20 m 残差门限用 `jfng-132-metric`。

```powershell
node logs/gnss-field/pre-toe-orbit-screen-20261216/compare.cjs jfng-132 viewer/web/reports/browser-receiver.wasm target/pre-toe-repeat
node logs/gnss-field/pre-toe-orbit-screen-20261216/compare.cjs focus viewer/web/reports/browser-receiver.wasm target/pre-toe-repeat target/browser-receiver-before-pre-toe-screen.wasm
```
