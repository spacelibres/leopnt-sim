# DLF100NLD 公开固定站回放

沿用 BRUX 试验日期和广播星历，用带逐历元接收机钟差的 Delft IGS 观测完成大气四组对照。气象来自约 5 km 外的 KNMI Rotterdam Airport SYNOP 自动站。NOAA ISD 将站压、气温与露点保存在同一时次。脚本要求三项的质量码均为 1，使用露点导出水汽分压，再把站压及水汽分压近似折算至天线高度。留存的 `reference-and-weather.json` 同时记录解码气象与模型输入。气象样本按小时前向使用于离线回放，没有当时产品发布或收件时间证据。

| 文件 | 来源 |
| --- | --- |
| `input/DLF100NLD_R_20240750000_01D_30S_MO.crx.gz` | [EPN 历史中心原始 OBS](https://epncb.oma.be/pub/RINEX/2024/075/DLF100NLD_R_20240750000_01D_30S_MO.crx.gz) · [站点和署名](https://epncb.oma.be/PID/DLF100NLD) |
| `input/DLF100NLD.log` | [站点日志](https://gnss-metadata.eu/v1/sitelog/exportlog?id=DLF100NLD) |
| `input/NOAA-Rotterdam-2024.gz` | [NOAA 原始 ISD 站年档案](https://www.ncei.noaa.gov/pub/data/noaa/2024/063440-99999-2024.gz) · [MA1 站压与质控规范](https://noaaisd.blob.core.windows.net/noaa-isd/pub/data/noaa/isd-format-document.pdf#page=96) · [KNMI 站标高](https://cdn.knmi.nl/system/data_center_publications/files/000/072/304/original/TR25-01.pdf#page=44) · [KNMI 站坐标](https://cdn.knmi.nl/knmi/pdf/bibliotheek/knmipubTR/TR357.pdf#page=40) |
| EPN 坐标、站点不连续记录及 DLR 广播星历 | [与 BRUX 共用的原件](../brux-2024075/README.md) |

在仓库根目录用 PowerShell 解压原件并运行。输出的 `static-comparison.json` 包含实际应用覆盖、四组共同评分、原件和运行模块的 SHA-256。`pressure-only-comparison.json` 用相同站压输入复核湿项的影响。

```powershell
$out = 'target/gnss-field-delft-2024075'
New-Item -ItemType Directory -Force -Path $out | Out-Null
uv run --no-project --with hatanaka==2.8.1 python -c "from pathlib import Path; import hatanaka; Path('target/gnss-field-delft-2024075/observation.rnx').write_bytes(hatanaka.decompress(Path('logs/gnss-field/delft-2024075/input/DLF100NLD_R_20240750000_01D_30S_MO.crx.gz')))"
if ($LASTEXITCODE -ne 0) { throw 'OBS 解压失败' }
node --max-old-space-size=4096 logs/gnss-field/delft-2024075/replay.mjs
if ($LASTEXITCODE -ne 0) { throw '四组回放失败' }
node --max-old-space-size=4096 logs/gnss-field/delft-2024075/replay.mjs pressure-only
```
