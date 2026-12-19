# 三站 1 Hz 双频载波平滑实测

使用 2024-05-11 GPST 的六份 BKG IGS 15 分钟成员、当日及前一日 DLR 广播星历、各固定站当天的独立天线参考点、3 月训练的各站权重。Delft 另用同期 KNMI 站压、温湿参数。复算脚本校验 OBS、原始 CRX、星历和气象文件摘要，窗口和检验设置保存在导出中。标称档案间隔从 IGS 文件名解码，经实际历元复核为派生量；观测值和星历来自原件；形式不确定度、误差分位数、差分和覆盖是派生量；接收机钟差和权重模型为拟合量。动态误差及现场发布时刻缺测。 [观测源与 1 Hz 格式](../velocity-2024132/README.md) · [IGS 数据频率字段](https://files.igs.org/pub/data/format/rinex_4.02.pdf#page=57)

BRUX 的 300 s 配置两段各恢复 899 个平滑解。与同历元同参解星和星历的原始等权双频解相比，三维 P95 分别由 10.358 降到 9.334 m、由 10.014 降到 8.997 m。武汉九峰第一段全片段的原始加权 P95 为 9.212 m，平滑为 10.147 m，保留此项无收益结果。Delft 两段均未观测到成对的双频多普勒，平滑出解为零。120 s 窗口的 2 m 启动筛选未排除首样本，评分与关闭筛选时相同。 [验收口径与结果](../../../docs/定位改进验收记录.md#固定站-1-hz-载波平滑与档案采样间隔)

从项目根目录使用本轮编译的浏览器 WASM。`header-only` 和 `archive` 使用相同原件和同一模块，前者省略文件名输入。Delft、武汉九峰使用文件头间隔。

```powershell
$replay = 'logs/gnss-field/carrier-1hz-20261216/replay.mjs'
node $replay brux target/brux-header-only.json header-only
node $replay brux target/brux-archive.json archive
node $replay delft target/delft-archive.json archive
node $replay jfng target/jfng-archive.json archive
```
