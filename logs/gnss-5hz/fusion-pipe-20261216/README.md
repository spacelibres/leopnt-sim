# 同机跨进程融合解收件

用原生 `starlink-simulate gnss-ku fusion-timing` 执行 5 Hz 回放。加入 `--consumer-process` 后，求解器通过标准输入管道发布，另一个 `starlink-simulate` 进程在读完每条记录时独立取时并回传收到的原始定位载荷。生产者核对消费进程标识、共享时钟会话、计数频率、定序和完整结束记录。缺少完整记录、会话不匹配或重复计划窗时拒绝出具该份跨进程报告。

跨进程模式使用 Windows 性能计数器。`host_receipts` 保留回放起始计数、消费者起止和每个计划窗的完成及收件计数原值。计数器读数为主机测量量。映射后的回放 GPST、顺序、延迟和覆盖为派生量。每端相对回放标尺的误差上界取一个计数周期加 1 ns 的换算余量。融合输入取自归档的诊断清单，没有新增拟合参数。现场硬件采样、设备对时、飞行定位精度和无线发布未在本项测得。 [Windows 计数器说明](https://learn.microsoft.com/en-us/windows/desktop/SysInfo/acquiring-high-resolution-time-stamps) · [原有两份回放清单](../fusion-paced-replay-20261215/experiment.json)

正常清单按同进程队列、独立进程管道、同进程队列顺序执行。另一份清单复用原有的一条 IMU 迟到输入。每段计划 300 个 200 ms 窗。脚本用原始计数独立复算两个跨进程报告的求解与收件时标，并把日志放回原清单，用 `fusion-audit` 复核逐窗结果。

| 60 s 回放 | 按时窗 | 200 ms 滚动覆盖下界 | 最长连续未确认段 | 求解完成至收件 P95 |
| --- | ---: | ---: | ---: | ---: |
| 首轮同进程队列 | 300/300 | 99.953% | 0 ms | 0.0492 ms |
| 独立进程管道 | 300/300 | 99.958% | 0 ms | 0.0781–0.0785 ms |
| 次轮同进程队列 | 300/300 | 99.957% | 0 ms | 0.0509 ms |
| IMU 迟到的独立进程管道 | 295/300 | 98.114% | 1000 ms | 0.0726–0.0730 ms |

正常三轮的逐窗求解载荷一致。跨进程路径的 P95 高于两轮队列对照，按延迟记为无优化。迟到组缺第 100–104 号窗，按从 0 起算的计划窗编号。 [四轮汇总](comparison.json) · [正常跨进程原件](process-regular.json) · [IMU 迟到原件](process-late-imu.json)

两份跨进程清单从三维页「定位 → 卫星定位回放对照」导入，导出的逐窗收件结果与原生报告逐字段一致。 [正常清单](process-regular.3d-replay.json) · [迟到清单](process-late-imu.3d-replay.json) · [Edge 核验](edge-verification.json)

在仓库根目录构建原生命令后可用以下命令复算，输出目录由运行者选择。

```powershell
node logs/gnss-5hz/fusion-pipe-20261216/replay.mjs target/fusion-pipe-recheck
```

仅复核原有收件记录可追加 `target/release/starlink-simulate.exe --verify-recorded`。单份日志可用 `starlink-simulate gnss-ku fusion-audit INPUTS.json` 核验，命令只导出融合收件和缺项结果。
