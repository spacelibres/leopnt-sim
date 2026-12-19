# 三个 IGS 固定站的 1 Hz 多普勒与相位差分实测

2024-05-11 GPST 使用 BKG IGS 档案的 BRUX、Delft、武汉九峰固定站 1 Hz OBS。各站提取 00:00 和 00:15 两个完整的 15 分钟原件，各含 900 个实录历元。BKG 将该日 15 分钟成员封装在逐站日归档内，文件头保留站点和接收机信息。BRUX 数据由站点流转换入档，另两站使用接收机版原件。三个站的 DOMES、接收机、天线与同日 30 秒档案相符。沿用固定天线参考点、RINEX 4.00 DLR 同日及前一日广播星历、GPS 与北斗广播电离层、15° 最低仰角及 20 m 米制码残差门限，5° 几何回退保持可用。 [BKG 归档目录](https://igs.bkg.bund.de/root_ftp/IGS/highrate/2024/132/) · [EPN 高速率档案规则](https://epncb.oma.be/_networkdata/data_access/highrate/) · [既有 30 秒实测原件](../storm-2024132/README.md)

固定天线的标称 ECEF 运动为零。下表的瞬时多普勒速度和相邻历元载波相位差分（TDCP）平均速度均与该标称参考比较。两种时间尺度在运动时对应不同物理量。速度统计和覆盖均为派生量，原始相位、多普勒和钟差字段来自 RINEX 原件，解算的星座钟差及钟漂为拟合量。没有实时星历收件、独立动态速度或动态天线时标证据。两个文件分别回放，各自首历元缺前一历元，每站可评分计划上限为 1,798 段。

| 站点 | 瞬时多普勒速度 P95，00:00／00:15 | TDCP 平均速度 P95，00:00／00:15 |
| --- | ---: | ---: |
| BRUX | 26.55 / 28.00 mm/s | 4.78 / 5.50 mm/s |
| Delft | 无多普勒观测 | 6.06 / 7.38 mm/s |
| 武汉九峰 | 101.33 / 110.06 mm/s | 5.56 / 5.42 mm/s |

30 秒采样的全天对照中，BRUX 与武汉九峰的瞬时多普勒速度 P95 分别为 27.86、104.19 mm/s，同日 Delft 缺多普勒。30 秒间隔超过 TDCP 和连续历元大气变化率改正的时距门限。 [BRUX 30 秒](brux-30s.json) · [Delft 30 秒](delft-30s.json) · [武汉九峰 30 秒](jfng-30s.json)

本次 1 Hz 档案的大气变化率实际应用同样为零。BRUX 和武汉九峰原件缺独立的接收机钟差字段，BRUX 也缺文件头标称间隔。Delft 有明确的逐历元钟差字段，原件缺多普勒。大气变化率的收益仍需具备两项观测的同期记录。

给 TDCP 增加 0.15 m 的相位与多普勒闭合复核后，BRUX 两段保持 897、899 个解且误差相同。武汉九峰两段保持各 899 个解，第一段速度 RMSE 略升，第二段略降，P95 变化不超过 0.03 mm/s，记录为未见稳定优化。Delft 停用此可选复核时有可评分的相位速度，强制启用时因缺少多普勒而无法出解。 [BRUX 1 Hz](brux-1hz.json) · [武汉九峰 1 Hz](jfng-1hz.json) · [Delft 1 Hz](delft-1hz.json)

## 多普勒大气变化率的实际应用

筛查 BKG 2024 年第 132 日目录中 41 个接收机版和 84 个站点流版日归档。每份读取首 65,536 字节，检查首个成员的 RINEX 文件头和首个紧凑历元的钟差行。接收机版有 35 份声明标称间隔、35 份声明 GPS L1 C/A 或北斗 B1I 多普勒码、3 份有接收机钟差依据。站点流版的对应数量为 1、71、0。125 份首个观测块的筛查均未同时满足三项条件。该筛查范围限于被抽取的首块及首历元，后续历元和其他档案日仍待核实。 [BKG 原始档案目录](https://igs.bkg.bund.de/root_ftp/IGS/highrate/2024/132/) · [RINEX 3.05 时标及接收机钟差字段](https://files.igs.org/pub/data/format/rinex305.pdf#page=28) · [逐档案字段、样本摘要与准入记录](atmosphere-rate-archive-screen.json)

实测 RINEX 页面与导出现在按历元显示大气变化率是否进入有效多普勒速度解，累计实际作用的速度历元和卫星历元。跳过使用第一项未满足的条件，涵盖缺观测、时钟、采样间隔、产品切换及连续性。能取得静止参考且前后使用同一批卫星时，报告同批速度误差。前三站实际 1 Hz 记录中，每个 900 历元时段均有首历元缺前项。其余 899 历元，BRUX 和武汉九峰均因缺接收机时标依据跳过，Delft 均因缺参解信号的原始多普勒跳过。六个时段改正实际应用为 0，三维速度 P95 改善留空。

### 三个归档日的逐历元复核

沿用此前 125 份日归档前缀，并增加 2024 年第 075 日和 2025 年第 079 日的接收机原始版本。每次保留前 65,536 字节，以 SHA-256 绑定。用 GSI Hatanaka 工具解码首成员，在前缀末端只能恢复部分数据时，只统计输出里记录数完整的观测历元。时标证据使用声明已应用接收机钟差的文件头或逐历元显式钟差。测速候选区间检查两端相同信号的有效码和当前多普勒。候选数是在检查广播星历与可观测秩之前得到的筛查结果。 [BKG 高速归档说明](https://igs.bkg.bund.de/holdings) · [Hatanaka 观测和钟差记录规范](https://www.gsi.go.jp/common/000045517.pdf#page=9)

| GPST 日期 | 档案前缀 | 完整观测历元 | 有双端时标依据的一秒区间 | 多普勒大气变化率测速候选 |
| --- | ---: | ---: | ---: | ---: |
| 2024-03-15 | 41 | 2,093 | 268 | 0 |
| 2024-05-11 | 125 | 10,559 | 298 | 0 |
| 2025-03-20 | 43 | 2,073 | 248 | 0 |

具备双端时标依据的区间来自 Delft、GOP7 和 GOPE。取得的这三个站的片段缺匹配多普勒。没有同期测速结果可用于评价改正收益。报告逐档保存归档地址、前缀长度、摘要和计数。复验文件可按报告下载同样的前缀，文件名在 `.tar.gz` 后加 `.prefix`。 [2024-03-15](atmosphere-rate-clock-pairs-2024075.json) · [2024-05-11](atmosphere-rate-clock-pairs-2024132.json) · [2025-03-20](atmosphere-rate-clock-pairs-2025079.json)

```powershell
uv run --no-project --offline --with hatanaka==2.8.1 python logs/gnss-field/velocity-2024132/scan_prefixes.py target/gnss-doppler-clock-probe target/atmosphere-rate-clock-pairs-2024132.json
```

将档案间隔接入瞬时多普勒的大气变化率和相位差分后，再次回放上述三站六段 OBS。BRUX 两段分别核对了 899 个一秒间隔，六段的原始速度、相位差分和变化率准入统计均与前一版逐项一致。三站大气变化率仍为零应用。用本轮 WASM 运行 `node logs/gnss-field/velocity-2024132/replay.mjs brux 1hz target/doppler-cadence-brux.json archive` 可复验 BRUX，再将 `brux` 改为 `delft` 或 `jfng`。 [六段复验及原件摘要](verified-archive-cadence-replay.json)

### Delft 的同期气象与相位差分

用已获授权且核对过的同期 KNMI 站压、温度和露点，比较含气象的完整位置与载波相位解算配置。相位差分使用同历元、同参与信号、同星历及相同时距的区间。三组均覆盖 00:00 时段的 897 段、00:15 时段的 899 段。速度误差这里以标称静止参考点计算，气象会同时改变码位置和载波传播改正。

| GPST 时段 | 不加气象三维 P95 | 仅站压的三维 P95 | 加静力与湿项的三维 P95 |
| --- | ---: | ---: | ---: |
| 00:00–00:15 | 6.059 mm/s | 6.015 mm/s | 6.009 mm/s |
| 00:15–00:30 | 7.376 mm/s | 6.906 mm/s | 6.971 mm/s |

第一段加入湿项后三维 RMSE 由 3.698 升至 3.723 mm/s，记为该时段 RMSE 无优化。对照差异在亚毫米每秒量级，独立动态速度及参考误差上界仍缺少。 [气象原件和站压折算](../storm-2024132/README.md#delft-同期对流层) · [两段相位测速和多普勒准入诊断](delft-1hz.json)

## 接收机钟差校正后的 1 秒边界

Delft 的三个原始历元间隔恰为 1 秒，应用 RINEX 逐历元钟差后各增加约 2 ns。旧模块按校正后的间隔严格截断而拒绝了三段。更新后的时间门限仅在两端都有可追溯时标、原始间隔至多 1 秒、校正增量至多 1 μs 时保留这种边界区段。测速和传播改正的分母继续使用真实校正后的间隔。相位连续性、采样间隔检查和残差门限继续参与原解算流程。

| Delft GPST 时段 | 修正前 → 修正后出解 | 三维速度 P95 | 新恢复区段的三维速度 |
| --- | ---: | ---: | ---: |
| 00:00–00:15 | 896 → 897 | 6.06 mm/s | 3.40 mm/s |
| 00:15–00:30 | 897 → 899 | 7.38 mm/s | 1.56、2.96 mm/s |

三段恢复区间的结束时标分别为 00:10:21、00:16:29 和 00:20:21 GPST。三组 30 秒档案仍无 TDCP 出解。BRUX、武汉九峰的 1 Hz 解算和 Delft 原有速度 P95 保持一致。固定站在 1 Hz 下验证了这次改动，5 Hz 实机融合的时间覆盖和延迟仍待验收。 [Delft 修正前](delft-1hz-before-clock-margin.json) · [Delft 修正后与逐段速度](delft-1hz.json)

## 复现

各站 `*-1hz-inputs.json` 记录源归档位置、从第 0 字节取得的字节数与 SHA-256、所取的完整原件成员和解码后的摘要。六份原始 Hatanaka 成员保存在 `input/`。本地归档前缀保存在 `target/gnss-velocity-1hz-2024132/`。可按各清单的字节数从对应源归档取前缀，或从完整归档中读取相同成员。由于源日档案使用单个 gzip 流，前缀只用于提取已有完整长度的成员，保留的成员和解码文件可分别校验。

```powershell
$velocityArchive = 'logs/gnss-field/velocity-2024132'
foreach ($site in 'brux','delft','jfng') {
    $manifest = Get-Content -Raw "$velocityArchive/$site-1hz-inputs.json" | ConvertFrom-Json
    uv run --no-project --offline --with hatanaka==2.8.1 python "$velocityArchive/prepare.py" $site $manifest.origin_acquired_prefix.path
    if ($LASTEXITCODE -ne 0) { throw "原件成员解码失败 $site" }
    foreach ($profile in '1hz','30s') {
        node --max-old-space-size=4096 "$velocityArchive/replay.mjs" $site $profile
        if ($LASTEXITCODE -ne 0) { throw "静态速度回放失败 $site $profile" }
    }
}
```
