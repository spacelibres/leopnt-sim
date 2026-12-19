# 双频载波平滑与米制残差检验实测

使用 BRUX、武汉九峰的原始双频码、载波、多普勒和固定参考，采用与北斗 B1I 对照相同的 DLR 广播星历。统一使用 15° 最低仰角，固定三组 30 秒录波回放参数。平滑前后在参与星及星历相同且同时有参考的历元上比较。日内原始观测缺失、周跳标志、多普勒闭合超限及平滑覆盖分别保留。 [B1I 星历原件与回放说明](../bds-2024075/README.md)

`jfng-c05-source.json` 保留 C05 的公开 NAV 原件片段、原文件行号、广播时标及对应 RINEX OBS 中的两频原始码。武汉九峰的米制残差门限复验另用 20 m，运行摘要保留实际剔除卫星、残差检验结果、位置误差与载波平滑观测的来源。 [实测边界与效果](../../../docs/定位改进验收记录.md#双频载波平滑与残差检验实测)

从根目录准备好两站 OBS 后运行：

```powershell
$script = 'logs/gnss-field/carrier-2024075/replay.mjs'
foreach ($site in 'brux','jfng') {
    foreach ($case in '120s-05m','120s-2m','300s-2m') {
        node --max-old-space-size=4096 $script $site $case
        if ($LASTEXITCODE -ne 0) { throw "回放失败 $site $case" }
    }
}
node --max-old-space-size=4096 $script jfng 300s-2m 20
```
