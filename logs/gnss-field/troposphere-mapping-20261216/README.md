# Delft 对流层干湿映射复核

比较 Black–Eisner 和 Chao 映射。两组均以相同的 Saastamoinen 天顶延迟、GNSS 观测、定位参考、星历筛查、广播电离层和 20 m 伪距残差门限解算。使用 Rotterdam Airport 已核对的官方地面气象，并沿用气象值至站点天线高度的换算。两种映射在每组中均出解 2,880/2,880，采纳的卫星、信号、广播参考时刻、发射星位及对流层分量覆盖逐历元一致。15° 全气象组关闭新选项时，现版和上一版 WASM 的位置、误差及观测支撑一致。 [既有气象与参考点](../delft-2024075/README.md) · [Chao 映射公式](https://ntrs.nasa.gov/api/citations/19950016436/downloads/19950016436.pdf#page=66)

| GPST 日期 | 最低仰角 | 对流层输入 | 同批三维 P95，Black–Eisner → Chao |
| --- | ---: | --- | ---: |
| 2024-03-15 | 10° | 仅站压 | 10.485 → 10.545 m |
| 2024-03-15 | 10° | 静力与湿项 | 9.998 → 10.039 m |
| 2024-03-15 | 15° | 仅站压 | 7.535 → 7.561 m |
| 2024-03-15 | 15° | 静力与湿项 | 7.175 → 7.203 m |
| 2024-05-11 | 10° | 仅站压 | 6.840 → 6.786 m |
| 2024-05-11 | 10° | 静力与湿项 | 7.436 → 7.394 m |
| 2024-05-11 | 15° | 仅站压 | 6.794 → 6.759 m |
| 2024-05-11 | 15° | 静力与湿项 | 7.239 → 7.215 m |

3 月各组误差略升，5 月各组略降。切换映射的跨日收益不稳定，默认继续使用 Black–Eisner。映射、斜延迟、位置误差和覆盖率为派生量，无新增拟合参数。现有对照只覆盖固定站。

同期还核对了 5 月两份原始 CNAV 的 683 条 GPS 记录，均将 L5 标为不健康。本批 L1／L5 实测精度保留为空。 [CNAV 健康位定义](https://files.igs.org/pub/data/format/rinex_4.02.pdf#page=80) · [原始摘要与逐项对照](comparison.json)

归档试验使用上一版的 `navigation-core.mjs` 和同目录中的 `browser-receiver.wasm` 复核默认结果。两个版本的模块摘要均保存在对照报告中。

```powershell
node --max-old-space-size=4096 logs/gnss-field/troposphere-mapping-20261216/replay.mjs target/troposphere-mapping-comparison.json target/before-troposphere-mapping/navigation-core.mjs
```
