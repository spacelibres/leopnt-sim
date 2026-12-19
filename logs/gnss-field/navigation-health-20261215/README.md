# 广播星历健康状态固定站复验

复用 BRUX00BEL、DLF100NLD 和 JFNG00CHN 的 2024-03-15 与 2024-05-11 原始 OBS、各日与前一日 DLR 广播 NAV，以及已经核对的天线参考点。主对照为 15° 最低仰角和 20 m 码残差门限，同时启用 GPS 与北斗广播电离层。3 月三站另做 5° 最低仰角敏感性复验，其余参数相同。 [原件与参考点](../storm-2024132/README.md) · [15° 对照](comparison.json) · [5° 对照](low-elevation/comparison.json)

每个站日 JSON 保存 OBS 与压缩 NAV 的 SHA-256、两版 WASM 的 SHA-256、覆盖统计及同历元位置误差。 `screened_ranges` 是逐星观测的健康码标注总数。 `screened_with_previous_orbit` 是其中旧版曾匹配健康星历的条数， `screened_previously_used` 则要求该观测实际参与旧版最终位置。 `excluded_ranges_with_previous_orbit` 记录有旧星历的观测、旧版状态及广播健康码。 `baseline_affected_common` 和 `candidate_affected_common` 按曾采用该观测且两版都有参考评分的历元计算。

15° 下，共有 13 条北斗观测在旧版匹配到已被后续健康码覆盖的星历，最终都因仰角低于门限而未纳入位置。5° 下，旧版实际采用全部 13 条，新版均按健康码排除。报文健康码是原字段，报文播发时刻换算为 GPST，站日覆盖与误差是派生量。接收机钟差和星座间偏差是定位拟合量。实机报文到达时刻缺实录，文件可用时间为 `null`。 [逐星记录 BRUX](brux-2024075.json) · [Delft](delft-2024075.json) · [武汉九峰](jfng-2024075.json)

在仓库根目录运行以下命令，输入文件路径与原件摘要取自既有跨日验收目录。旧 WASM 缓存在本机 `target` 中，两个模块的完整摘要也保存在对照 JSON 中。脚本调用实装的 Rust/WASM RINEX 解算入口。

```powershell
$baselineWasm = 'target/browser-receiver-24d04953fd8d4fa0c8b0251530267dbae6bc9dfcfdca00bcd2c1d9ffcb311d37.wasm'
$candidateWasm = 'viewer/web/reports/browser-receiver.wasm'
$compareScript = 'logs/gnss-field/navigation-health-20261215/compare.cjs'
node $compareScript $baselineWasm $candidateWasm target/gnss-navigation-health-validation
node $compareScript $baselineWasm $candidateWasm target/gnss-navigation-health-low-elevation low-elevation
```
