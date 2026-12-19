# 权重训练的参考残差筛查实测

用与上一轮相同的三站 3 月 OBS 和独立固定点拟合权重，训练时排除绝对参考残差大于 20 m 的样本。5 月仍用原来的留出数据和 15° 最低仰角。此次不在留出定位中开启码残差剔星。载波平滑和对流层设置沿用原对照。 [不筛查训练的对照](../dual-weight-holdout-20261215/README.md)

武汉九峰两种分箱各有 7 条训练样本超限，BRUX 各 1 条，Delft 为 0。审计逐一核验每个受影响分箱的最大残差对应的 GPST 观测行和卫星行。残差由 OBS、广播模型、独立固定点和拟合的留一星座钟差共同得到。测距尺度是拟合量，计数、位置误差与分位数是派生量。 [输入摘要及逐组结果](comparison.json) · [原始观测行和 A/B 评分复核](verified-outcomes.json)

在仓库根目录复算和核验。

```powershell
node logs/gnss-field/dual-weight-holdout-20261215/replay.mjs target/code-weight-training-screen-repeat 20
node logs/gnss-field/code-weight-training-screen-20261215/compare.mjs logs/gnss-field/dual-weight-holdout-20261215 target/code-weight-training-screen-repeat
```
