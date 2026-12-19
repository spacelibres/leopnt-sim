# 同主机收件计数器台架

2026-12-16 北京时间在同一台 Windows 主机并行录制 COM3 GNSS 和 COM5 USB 姿态。两路均按原波特率被动收件。HTTP 采集路径使用本机回放服务，逐字节重放已归档的飞控六轴报文。HTTP 计数器记录本次回放的收件。计数器频率为 10 MHz，比较程序按 Windows 跨线程一个计数周期的不确定性求共同区间。`read_batches_strictly_inside` 是共同区间内主机读批次数。设备采样时刻、相对硬件时标和融合发布仍缺证据。 [计数器说明](https://learn.microsoft.com/en-us/windows/desktop/SysInfo/acquiring-high-resolution-time-stamps) · [本次报告和原件摘要](host-receipts-2026-12-15T171114723Z.json)

| 配对链路 | 共同主机收件区间 | 区间内读批次 |
| --- | ---: | ---: |
| COM3／COM5 两路实机 | 14.982 s | 842／1,269 |
| COM3 实机／本机 HTTP 回放 | 14.935 s | 840／478 |
| COM5 实机／本机 HTTP 回放 | 14.957 s | 1,266／479 |

COM3 全段解码出 15 条 GGA，缺原始测距帧。COM5 全段有 612 帧有效四元数。本机 HTTP 回放有 479 条完整六轴记录，均与源归档逐字节对应。计数器读数属于测量，串口帧和六轴报文字段属于解码，比较区间、摘要和计数属于派生结果。此处无拟合参数。

复验已有录波时可执行下列命令。若需将复验报告写到同名路径之外，可直接用 `--audit-host-receipts` 对原始场景的任一配对复算。该命令只读取本地原件和旁边的收件日志。

```powershell
$bench = 'logs/imu/host-receipts-bench-20261216/host-receipts-2026-12-15T171114723Z'
target/release/starlink-attitude.exe --audit-host-receipts "$bench-COM3.bin" "$bench-COM5.bin"
target/release/starlink-attitude.exe --audit-host-receipts "$bench-COM3.bin" "$bench-replayed-http.bin"
```

要重新采集，构建 `starlink-attitude` 和 `starlink-fly`，在仓库根目录执行 `node logs/imu/host-receipts-bench-20261216/capture.cjs target/host-receipts-recheck`。脚本仅适用于同一台 Windows 主机，默认端口为 COM3 和 COM5，启动时生成新的会话标识。COM3 使用 9600 bit/s，COM5 使用 115200 bit/s。

## 帧收齐与定位证据到齐

以同一批原件复验。15 条实际 GGA 中有 14 条具备生产桥所需的历元日期和三维高度，14 条均由当期 RMC 补齐日期。GGA 收齐到定位证据到齐的 P50 为 700.01 ms，P95 为 700.04 ms。每条均能核对确定先收到的 USB 姿态帧和本机 HTTP 六轴重放记录。它们的收件只能作为主机阶段检查，同批 GNSS、姿态和六轴的物理采样关系未测。 [完整帧审计](host-receipts-2026-12-15T171114723Z.host-frames.json)

```powershell
$bench = 'logs/imu/host-receipts-bench-20261216/host-receipts-2026-12-15T171114723Z'
target/release/starlink-attitude.exe --audit-host-frames nmea "$bench-COM3.bin" "$bench-COM5.bin" "$bench-replayed-http.bin"
```

## 5 Hz 文本／NAV-SOL／文本实机对照

COM3 同一台接收机使用 9600 bit/s 和 200 ms 导航周期，按文本、二进制、同一文本配置各采 25 s。COM5 全程只读录制姿态，每段和 COM3 共用一组主机计数器会话。文本位置需要 GGA、RMC／ZDA 的日期依据和 GSA 的三维确认。NAV-SOL 同帧提供合格位置和历元，因此位置帧收齐后无需等待日期报文。三组固定窗和滚动覆盖均在核对后的主机共同区间内评分。[三组根数据和指标](nav-sol-aba/20261215T172652678282Z/comparison.json)

原始串口响应、阶段录波和收件清单保存在本次会话目录。`session.json` 记录变更请求和回读；`restore-recheck` 保存重新打开串口后独立读取的 38 项报文频率和 1000 ms 周期。收件计时使用主机时标，可核对帧何时齐备。接收机内部解算和外场融合发布时间没有记录。[切换及恢复状态](nav-sol-aba/20261215T172652678282Z/session.json)

复算已有录波使用下面的命令。需要重新采集时，同目录的 `nav_sol_aba.py` 会使用当前主机的 COM3 与 COM5，临时调整 COM3 后恢复并回读原始参数，所需的本地 Python 串口库为 PySerial 3.5。

```powershell
python -B logs/imu/host-receipts-bench-20261216/nav_sol_aba_summary.py logs/imu/host-receipts-bench-20261216/nav-sol-aba/20261215T172652678282Z
```

## NAV-SOL 原始帧至消费端

生产桥通过 `--record-gnss-live` 录制实时解码所用的 COM3 字节。桥与原生消费者共享实测 Windows 计数器会话。原生端的 150 个新解均匹配同批录波的帧尾、GPS 历元和 ECEF。Edge 与原生端的 149 个共同新历元具有相同的事件编号及位置载荷。原生串口读完至 SSE 收件的 P95 为 0.2470–0.2472 ms。Edge 回调以浏览器本地时间域记录。接收机内部解算和融合发布未取得时标。 [逐帧审计](live-nav-sol-publication/20261215T174512524734Z/publication-audit.json) · [Edge 记录](live-nav-sol-publication/20261215T174512524734Z/page-consumer.json) · [独立回读](live-nav-sol-publication/20261215T174512524734Z/restore-recheck/20261215T174731518443Z/baseline-restore.json)

实际串口记录时长 65 s，消费端各 30 s，来自串口收件清单和各自的消费记录。该批次 `session.json` 的 25 s 和 COM5 字段来自前一项 A/B/A 试验的模板。正式批次只采集 COM3，并记录原生与 Edge 消费端。当前启动脚本分别写入两项采集时长。 [串口收件原件](live-nav-sol-publication/20261215T174512524734Z/live-COM3.bin.receipts.jsonl) · [原生节拍](live-nav-sol-publication/20261215T174512524734Z/native-result.json)

```powershell
$liveNav = 'logs/imu/host-receipts-bench-20261216/live-nav-sol-publication/20261215T174512524734Z'
target/release/starlink-attitude.exe --audit-nav-sol-publication "$liveNav/live-COM3.bin" "$liveNav/native-consumer.jsonl"
```
