# GPS 民用 L1 C/A／L2C 固定站实测

复用已授权的 BRUX 和武汉九峰 2024-05-11 首段 1 Hz 原始 OBS，以及同日和前一日 DLR 广播 NAV。每份原件保留全部记录历元和 GPS 观测字段，只移除其他星座的卫星行，用同一批 GPS 星比较民用单频和双频。两组共同采用 15° 最低仰角、20 m 伪距残差门限以及已核对的固定天线参考点。两份完整多星座输入按默认配置分别用新旧 WASM 复算，共 1,800 个历元的主解与双频报告逐条相同。 [既有高频原件及坐标](../velocity-2024132/README.md) · [本次输入摘要和报告](fixed-site-comparison.json)

| 固定站 | 信号码 | 共同历元 | 水平 P95，单频 → 双频 | 三维 P95，单频 → 双频 |
| --- | --- | ---: | ---: | ---: |
| BRUX | `C1C/C2L` | 900/900 | 1.45 → 2.51 m | 17.60 → 14.20 m |
| 武汉九峰 | `C1C/C2X` | 900/900 | 5.16 → 3.22 m | 13.99 → 9.06 m |

BRUX 的水平 P95 上升，记为无优化。两站分别有 6,938、6,135 个双频卫星历元核对到广播修正，涉及 17 和 14 条不同 CNAV 记录。逐条按 PRN、轨道参考历元和星上播发时标回查原始 NAV 的健康位、TGD 和两项 ISC，另按接口规范复算合成群时延。RINEX 字段属于解码量，合成群时延和位置误差属于派生量。接收机钟差属于拟合量。未记录接收机实际获得星历的时刻，动态位置误差留空。 [RINEX CNAV 字段](https://files.igs.org/pub/data/format/rinex_4.00.pdf#page=74) · [GPS IS-GPS-200N 码偏差改正](https://www.gps.gov/sites/default/files/2025-07/IS-GPS-200N.pdf#page=194)

Edge 三维页用 BRUX 原件的前 60 个历元核对接入。默认组导出 660 个 `C1W/C2W` GPS 卫星历元，选择民用组合后导出 480 个 `C1C/C2L` GPS 卫星历元，全部带 CNAV 改正依据。 [Edge 导出复核](edge-verification.json)

从仓库根目录复算。

```powershell
node logs/gnss-field/gps-cnav-l2c-20261216/replay.mjs target/gps-cnav-l2c-comparison.json
```

可追加旧版 `navigation-core.mjs` 路径，脚本会用同目录的旧版 WASM 对照默认配置。输入 OBS 沿用[高频回放](../velocity-2024132/README.md)列出的已解码路径，脚本同时核对解压件、存档原件和星历摘要。
