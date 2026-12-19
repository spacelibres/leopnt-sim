# 武汉九峰固定站 JFNG00CHN

本次采用武汉九峰 IGS 站 2024-03-15 GPST 的 2,880 个 30 秒历元。原始 OBS 声明 GPS 时标。它给出接收机未应用钟差的标志，逐历元没有钟差字段，故只用于固定点和码、相位回放。天线型号、序列号与偏心由 OBS 和 IGS 站点日志交叉核对。 [JFNG00CHN 站点及设备记录](https://network.igs.org/JFNG00CHN)

| 原件 | 来源 |
| --- | --- |
| `JFNG00CHN_R_20240750000_01D_30S_MO.crx.gz` | 武汉大学 IGS 数据中心，FTP 的 `/pub/gps/data/daily/2024/075/24d/` 目录，CNES REGINA 转换。 [武汉大学 IGS 数据中心](https://www.igs.gnsswhu.cn/index.php/article/show/id/104/nid/83.html) |
| `JFNG00CHN.log` | [IGS 日志](https://network.igs.org/api/public/download/JFNG00CHN.log?lower_case=1) |
| `IGS20.ssc`、`soln_IGS20.snx`、`psd_IGS20.snx` | [IGS20 官方参考框架资料](https://files.igs.org/pub/station/coord/IGS20/) |

参考使用 IGS20 的 JFNG 第 1 段，按官方三维站速将 2015-01-01 的位置推算到试验日中午。该接收点在所用 IGS20 资料里没有附加震后形变项，天线偏心为零。由官方原始坐标计算固定点并留存来源摘要。位置分位数未包含参考框架、天线相位中心及观测时间误差上界。 [IGS20 的发布说明](https://lists.igs.org/pipermail/igsmail/2022/008234.html)

```powershell
New-Item -ItemType Directory -Force -Path 'target/gnss-field-jfng-2024075' | Out-Null
uv run --no-project --with hatanaka==2.8.1 python -c "from pathlib import Path; import hatanaka; Path('target/gnss-field-jfng-2024075/observation.rnx').write_bytes(hatanaka.decompress(Path('logs/gnss-field/jfng-2024075/input/JFNG00CHN_R_20240750000_01D_30S_MO.crx.gz')))"
if ($LASTEXITCODE -ne 0) { throw 'OBS 解压失败' }
node logs/gnss-field/jfng-2024075/reference.mjs
```
