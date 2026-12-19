# 双频无电离层码权重跨日实测

复用 BRUX00BEL、DLF100NLD、JFNG00CHN 的 2024-03-15 与 2024-05-11 原始 OBS、DLR 广播 NAV 和独立固定天线坐标。训练在 3 月，5 月整日留出。两份配置分别只按仰角、按仰角及次频载噪比分箱。主频载噪比始终使用 0–80 dB-Hz。最低仰角 15°，残差剔星、对流层和载波平滑在各组关闭。 [输入原件和站点来源](../storm-2024132/README.md)

测距尺度由训练参考几何残差拟合，保存在 `training-*.json`。各站 `holdout-*.json` 记录实际应用历元、共同样本及全批参考误差。全批包括回到等权的历元。各出解率和误差分位数是派生量。固定站参考适用于本次静态检验。

原有的六份训练表和 18 组配对评分在两版一致。次频分箱的三组同站评分降低了全批三维 P95。武汉九峰仅仰角权重用于 Delft 或武汉九峰均使 P95 上升，另有四组跨站标定在 BRUX 无覆盖。未把任何权重设为默认。 [评分与 WASM 摘要](comparison.json) · [两版对照和三维 P95、RMSE](verified-outcomes.json) · [改进验收](../../../docs/定位改进验收记录.md#双频权重跨日留出实测)

从仓库根目录执行下列命令复算。OBS 转换文件路径与 SHA-256 随输入记录保存。

```powershell
node logs/gnss-field/dual-weight-holdout-20261215/replay.mjs target/dual-weight-holdout-repeat
```
