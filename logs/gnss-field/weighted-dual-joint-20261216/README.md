# 双频原始码加权的联合留出

使用 5 月三站原始观测、独立固定站参考和 3 月各站经 20 m 训练残差筛查的仰角与次频载噪比标定表。实测 RINEX 的新输出使用与等权解相同的两项星历一致性门限、15° 最低仰角和 20 m 伪距残差门限。Delft 另对照既有官方气象的静力项与静力湿项合用。 [固定站与气象来源](../storm-2024132/README.md) · [权重训练、原件和留出设置](../code-weight-training-screen-20261215/README.md)

各组 JSON 包含输入摘要、模块摘要、实际加权与等权回退、独立配对误差和全批误差。全批误差包括有独立参考的回退历元。所有组出解 2,880/2,880，武汉九峰其中有 3 个等权回退历元。测距尺度为拟合量，出解率和误差为派生量。 [五组联合结果](comparison.json)

在仓库根目录复算，各输出可保存到同一目录。

```powershell
$replay = 'logs/gnss-field/weighted-dual-joint-20261216/replay.mjs'
$out = 'target/weighted-dual-joint-repeat'
node $replay brux none $out
node $replay delft none $out
node $replay jfng none $out
node $replay delft hydrostatic $out
node $replay delft full $out
node logs/gnss-field/weighted-dual-joint-20261216/summarize.mjs $out "$out/comparison.json"
```
