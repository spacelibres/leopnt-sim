# 瞬时速度辅助惯性回放

本试验采用合成静止 IMU、已知静止参考和 2 m/s 的初始 ECEF Y 向速度偏差。观测、到达时刻、标定协方差和初始误差均为明确设置的诊断输入。位置差、速度差、接收和拒绝计数为派生量。15 状态分支的回放偏置仍是诊断估计量。试验未评定现场速度精度、协方差覆盖或发布节拍。

## 合成结果

CLI 回归在同一个 200 ms 端点读取 ECEF Y 向绝对误差。两组用了同一批位置输入。加入速度后，滤波器也会按原始观测标识屏蔽后续复用该观测的位置输入。

| 协方差模型 | Y 向位置绝对误差 | Y 向速度绝对误差 |
| --- | ---: | ---: |
| 6 状态 | 0.19608 → 0.00210 m | 1.96074 → 0.00969 m/s |
| 15 状态 | 0.19604 → 0.00311 m | 1.95998 → 0.00610 m/s |

两种模型的联合分支各采用 3 条 GNSS 和 1 条 Ku 瞬时速度。回归核对了迟到、缺交付时刻、时标跨 IMU 边界、位置与速度双向复用、RINEX 原始区间复用、秩不足、协方差缺失、创新超限、参考点不匹配、未知初始化依赖和仅有速度的清单。TDCP 区间平均速度配置会被拒绝。

另一个 200 ms 窗对照通过 CLI 与网页使用的 Rust/WASM 分别计算。联合分支采用 GNSS 和 Ku 各 1 条，跳过 GNSS 缺协方差和超过共享截止时刻各 1 条。两端核对联合速度统计、输入时标和位置端点。原生节拍回放等到 Ku 的预定收件上界之后才发布，求解与消费载荷相同。 [机器可读对照](comparison.json)

另做约 15 s 真机串口只读预检。COM3 解码 15 条 GGA，CASIC 与 UBX 的原始观测各 0 帧。COM5 解码 606 帧姿态和 0 帧可用原始六轴。飞控 WLAN 处于断开状态。仍缺合格的现场融合输入。 [台架预检与原件摘要](bench-preflight.json)

## 回放输入

- 在 `inertial_replay.position_aiding.velocity_aiding` 下填写正数 `max_innovation_squared` 以及 `gnss`／`ku` 轨迹中的至少一路。已有位置源配置可以省略。每路需提供 `source`、`time_sync_source`、`uncertainty_source`、`independence_source`、`reference_point`、有限的 `relative_clock_bound_ms`、`coordinate_frame: "WGS84_ECEF"` 以及 `measurement_kind: "instantaneous_doppler"` 或 `"instantaneous_velocity"`。
- `solutions` 按观测历元严格递增。每条记录提供 `utc` 或 `epoch_gps`，实际交付时刻用 `available_utc` 或 `available_gps`。合格记录提供 `spatial_rank: 3`、`velocity_ecef_m_s`、独立标定的全秩正定 `calibrated_covariance_ecef_m2_s2` 及完整的 `observation_ids` 或 `rinex_observations`。
- 标定需包含从天线换算到 IMU 参考点的不确定度，以及时标误差对速度的影响。来源应记录速度创新相对先前辅助和 IMU 的独立性依据。共同原件需使用可比的原始 ID 或 RINEX 摘要、卫星及历元区间。若轨迹来源对同一原件使用多种标识方式，清单应提供对应的共同标识。RINEX 导出的形式协方差需要独立校核后才可用于填充标定协方差。
- 初始化和重启必须提供可核对的原始观测依赖，或有证据时写明 `independent_of_velocity_observations: true`。同历元先处理位置，再尝试速度。已经采用速度的分支会拒绝随后缺少观测依赖的位置。若先采用缺依赖的位置，速度辅助从该时刻起暂停，直至用已知依赖的独立初值重新开始。
- 详细 CLI 输出保留三个分支的逐条事件及汇总。三维页「定位 → 卫星定位回放对照」使用同一 Rust 核心，展示联合惯性分支的速度采用与跳过计数。下载回放报告可核对拒绝原因。

在仓库根目录运行回归和联调。联调脚本把两份可直接导入三维页的清单写入 `target/velocity-aiding-20261216/`。

```powershell
cargo test --locked --test simulation calibrated_instantaneous_velocity_aids_replay_without_reusing_raw_observations -- --nocapture
node logs/imu/velocity-aiding-20261216/replay.mjs
```
