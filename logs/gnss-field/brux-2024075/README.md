# BRUX00BEL 公开固定站回放

本轮使用 BRUX 2024-03-15 GPST 的原始 GPS／北斗双频观测测试定位链路。误差统计使用既有生产 WASM。`static-comparison.json` 保留 GPS、双频和气象的结论、原件 SHA-256 及运行模块摘要。参考坐标换算与气象高度折算保存在 `reference-and-weather.json`。 [统计说明和试验边界](../../../docs/定位改进验收记录.md#brux-固定站静态实测)

| 文件 | 来源 |
| --- | --- |
| `BRUX00BEL_R_20240750000_01D_30S_MO.crx.gz` | [比利时皇家天文台原始观测](https://epncb.oma.be/pub/RINEX/2024/075/BRUX00BEL_R_20240750000_01D_30S_MO.crx.gz) · [署名及许可](https://doi.org/10.24414/ROB-GNSS-BRUX00BEL) |
| `BRDM00DLR_S_20240740000_01D_MN.rnx.gz`、`BRDM00DLR_S_20240750000_01D_MN.rnx.gz` | [DLR 合并星历的公开归档镜像](https://data.bdsmart.cn/pub/data/igs/lnav/2024/) · [IGS 产品目录](https://igs.org/mgex/mgex-product-descriptions/) |
| `EUR0EXPSNX_1996001_2024006_00U_SOL_IGS20.SSC`、`EUR0EXPSNX_1996001_2024006_00U_SOL.CRD`、`EPN_discontinuities.snx` | [EPN C2295 归档](https://epncb.oma.be/pub/product/referenceframe/archive/C2295_hybrid/) · [EPN 参考框架](https://epncb.oma.be/_productsservices/coordinates/) |
| `BRUX00BEL.log` | [IGS 站点日志下载](https://gnss-metadata.eu/v1/sitelog/exportlog?id=BRUX00BEL) |
| `RMI-Uccle-10min.geojson`、`RMI-stations.geojson`、`RMI-10min-schema.xml` | [RMI AWS 10 分钟资料](https://publish.geo.be/geonetwork/srv/api/records/RMI_DATASET_AWS_10MIN) · [站点与字段定义](https://opendata.meteo.be/documentation/?dataset=aws) |

从仓库根目录使用下列 PowerShell 命令复跑。`input/` 内的原件、已构建的浏览器 WASM 和仓库原有 EGM2008 数据需在本地可读。每个模式在 `target/` 下保留逐历元核验轨迹，随后由审计脚本评分。WASM 重新构建后，摘要按实际加载的文件重新生成。

```powershell
$out = 'target/gnss-field-brux-2024075'
New-Item -ItemType Directory -Force -Path $out | Out-Null
uv run --no-project --with hatanaka==2.8.1 python -c "from pathlib import Path; import hatanaka; Path('target/gnss-field-brux-2024075/observation.rnx').write_bytes(hatanaka.decompress(Path('logs/gnss-field/brux-2024075/input/BRUX00BEL_R_20240750000_01D_30S_MO.crx.gz')))"
if ($LASTEXITCODE -ne 0) { throw 'OBS 解压失败' }
foreach ($mode in 'baseline','iono','dual','weather','all') {
    node --max-old-space-size=4096 logs/gnss-field/brux-2024075/replay.mjs $mode
    if ($LASTEXITCODE -ne 0) { throw "回放失败 $mode" }
}
node logs/gnss-field/brux-2024075/audit.mjs
```
