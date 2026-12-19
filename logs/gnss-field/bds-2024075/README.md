# 北斗 B1I 广播电离层固定站实测

两份 DLR/GSOC `BRD400DLR` 合并 RINEX 4.00 星历以原始 gzip 保存在 `input/`。2024 年积日 074 和 075 的原件来自武汉大学 IGS 数据中心 FTP `/pub/gps/data/daily/2024/brdc/`。每份星历包含 12 条北斗 `ION D1D2` 记录。逐条来源、原文件行号、卫星 PRN、BDT 时刻与转换后的 GPST 记入各站报告。 [DLR 产品定义及署名](https://igs.org/mgex/mgex-product-descriptions/) · [武汉大学 IGS 归档](https://www.igs.gnsswhu.cn/index.php/article/show/id/104/nid/83.html) · [RINEX 4.00 记录定义](https://files.igs.org/pub/data/format/rinex_4.00.pdf#page=104)

`broadcast` 仅切换北斗 B1I 广播电离层改正。`masked` 两路都使用 15° 最低仰角与 GPS 广播电离层。`weather` 增加 Delft 已核对的同期官方气象。开关两路读取同一 OBS、同一星历原件和同一固定参考。比较以两组都出解、北斗模型实际用于参解卫星、两组参与星、码和星历匹配的同一历元为分母。`bds_status_epochs` 及全时段出解数独立统计。只有归档播发时间与来源标识得到验证，用户接收时间缺少独立证据。

先按各站说明准备原始 OBS 和固定参考，然后从仓库根目录运行。 [BRUX](../brux-2024075/README.md) · [Delft](../delft-2024075/README.md) · [武汉九峰](../jfng-2024075/README.md)

```powershell
$script = 'logs/gnss-field/bds-2024075/replay.mjs'
foreach ($site in 'brux','delft','jfng') {
    node --max-old-space-size=4096 $script $site broadcast
    if ($LASTEXITCODE -ne 0) { throw "回放失败 $site" }
}
node --max-old-space-size=4096 $script brux masked
node --max-old-space-size=4096 $script delft weather
node --max-old-space-size=4096 $script jfng masked
```
