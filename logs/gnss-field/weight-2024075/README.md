# BRUX 与 Delft 测距加权和仰角筛选实测

试验复用两站 2024-03-15 GPST 的 RINEX 原件、同日 DLR 广播星历和 EPN 固定参考。`plan.json` 在留出评分前写定。上午训练，下午评分，两站各 1,440 个计划历元。脚本记录训练和留出 OBS 的 SHA-256、参考与星历摘要、实际加载的 WASM 摘要、时间窗及评分口径。两站设备不同，使用同一日的卫星和星历产品。 [BRUX 原始数据与解压](../brux-2024075/README.md) · [Delft 原始数据与解压](../delft-2024075/README.md)

`training-*.json` 保留实际拟合区间及未达到样本要求的分箱。`holdout-*.json` 同时记录两种权重方案的全时段出解、实际加权覆盖、共同位置评分和低仰角残差。载噪比不分箱的方案仍要求有效载噪比字段。`screen-*.json` 是按初解视线裁剪 OBS 的离线诊断，`mask-*.json` 验证成品 RINEX 解算入口用相同 OBS 的内部筛选。`mask-weather-delft-15.json` 保留实际应用 GPS 电离层和同期气象时的筛选效果。 [效果及限制](../../../docs/定位改进验收记录.md#测距加权与卫星最低仰角实测)

从仓库根目录运行。两份原始 OBS 应先按各自 README 解压到 `target/`，浏览器模块应已构建到 `viewer/web/reports/browser-receiver.wasm`。

```powershell
$script = 'logs/gnss-field/weight-2024075/replay.mjs'
foreach ($site in 'brux','delft') {
    node --max-old-space-size=3072 $script baseline $site
    foreach ($profile in 'elevation','elevation-and-strength') {
        node --max-old-space-size=3072 $script train $site $profile
    }
    foreach ($cutoff in '5','15') {
        node --max-old-space-size=3072 $script mask $site $cutoff
    }
}
foreach ($trainSite in 'brux','delft') {
    foreach ($testSite in 'brux','delft') {
        foreach ($profile in 'elevation','elevation-and-strength') {
            node --max-old-space-size=3072 $script holdout $trainSite $profile $testSite
        }
    }
}
node --max-old-space-size=3072 $script mask-weather delft 15
```
