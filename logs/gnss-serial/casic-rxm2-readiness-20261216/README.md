# CASIC RXM2 原始观测交接

北京时间 2026-12-16 04:28 在现有接线的 COM3（9,600 bit/s）向接收机只读查询固件、信号信息、输出清单和导航周期。实际回复原件、请求字节和 SHA-256 均已归档。试验前后导航周期均为 1,000 ms，38 项输出频率逐项一致。固件文本为 `URANUS5,V5.3.0.0`。旧 `03/10` 的回读输出频率为 0，新 `13/00` 未列入清单。信号查询时段中收到常规 NMEA 和天线状态，缺少单独的信号能力回复。6 份录波逐份核对 SHA-256 和原始帧，原始测量帧均为 0。CLI 导出返回无原始观测，目标 OBS 未创建。 [查询录波和时标记录](20261215T202842616838Z/session.json) · [CLI 核验](20261215T202842616838Z/cli-verification.json) · [只读复现脚本](query.py)

## 帧和 RINEX 回归

原始帧中的 GPS 周、整毫秒、有符号小数毫秒、星座、卫星号、信号号、原码伪距、米制相位与相位变化率、锁定时间、载噪比及跟踪位属于解码字段。观测列名称、100 ns 格式化历元、周制相位、Hz 制多普勒、相位跟踪标记与审计计数为派生量。接收机独立钟差、接收机与其他传感器的对时、天线校准及参考位置均缺少独立证据。试验无新增拟合量。 [CASBIN 信号标识](https://apiyes.com/static/file/20241114151416275.pdf#page=9) · [CASIC RXM2-MEASX](https://apiyes.com/static/file/20241114151416275.pdf#page=81) · [RINEX 3.05 §4.3–4.4](https://files.igs.org/pub/data/format/rinex305.pdf#page=19)

RINEX 映射覆盖 GPS L1 C/A（`C1C`）与北斗 B1I／B3I／B2I（`C2I`／`C6I`／`C7I`）及各自的相位、多普勒和载噪比列。GPS L2／L5 的厂商标识未细分 RINEX 所需跟踪码，转换时跳过。时标按接收机本地 GPS 周和周内秒保留，`RCV CLOCK OFFS APPL` 写为 0。没有时标有效且整毫秒模糊度已解除的可用伪距时，CLI 不创建 OBS。UBX RAWX 与 CASIC RXM2 的原始历元混录时，CLI 报告时钟域原因，OBS 缺省。

合成协议回归验证了字段、无效路径、Edge 串口预检，以及现有 OBS 读取器对北斗双频的读取。原生 CLI 从含两条不同频率北斗伪距的合成帧导出一个历元。OBS 摘要与输出文件一致，目标文件存在时拒绝覆盖。Rust 全套通过 534 项，4 项按默认配置跳过。扩展 Node 回归通过 36 项，2 项跳过，11 项计为失败，其中 10 项读取原始 OCM 时遇到文件缺失，另 1 项为包含失败子项的父测试。报错涉及 `STARLINK-31548.txt`、`STARLINK-38128.txt`、`STARLINK-31848.txt`。当前 COM3 实录未取得 RXM2 原始观测，现场动态位置和精度收益仍待联合实测。

```powershell
cargo test --locked --lib gnss_serial::tests
starlink-attitude --probe-gnss capture.bin
starlink-attitude --export-gnss-obs capture.bin capture.obs
```
