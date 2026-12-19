# 相同轨道参考时刻的广播星历复验

复用 BRUX、Delft、武汉九峰在 2024-03-15 和 2024-05-11 的 OBS、DLR NAV 和独立固定天线参考。两版使用同一批输入和 15° 最低仰角。候选版额外试用 1,000 m 的同参考时刻星位差门限。武汉九峰另复验同时使用 20 m 伪距残差门限的两日期。两个门限在管线中的位置不同，前者核对广播星历相互一致性，后者核对位置解算中的测距残差。 [输入及原件摘要](../storm-2024132/README.md)

两份广播星历均在同一发射时刻计算 ECEF 位置。报告保留参考时刻、播发时刻、文件实际可用时刻及模型位置差。位置差与评分属于派生量，所用钟差和训练区间尺度属于拟合量。回放缺少实际到达时刻与独立卫星轨道真值。 [逐星结果和两版 WASM 摘要](comparison.json)

武汉九峰 3 月无伪距残差门限的双频解在两版均出解 2,880 次，全天三维 RMSE 从 4,001.52 m 降至 7.65 m。5 月仍有公里级粗差。独立抽取武汉九峰四历元复核 C05，并对照已归档的 DLR 原件行。单独运行同站 3 月全日权重训练，在未启用训练残差门限时复核出同样的拟合尺度变化。 [四历元复核](focused-c05.json) · [原 NAV 行](../carrier-2024075/jfng-c05-source.json) · [训练复核](training.json)

在仓库根目录运行。

```powershell
node logs/gnss-field/same-toe-orbit-screen-20261216/compare.cjs target/browser-receiver-before-same-toe-orbit-screen.wasm viewer/web/reports/browser-receiver.wasm target/same-toe-orbit-screen-repeat
```
