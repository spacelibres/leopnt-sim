# Changelog

## 本地版本

- [V1.0.8](docs/versions/V1.0.8.md) · 飞行页合成定位改为「强星优先」分级选星：先只用相关峰比值 ≥ 3.0 的强星求解，强星不足以构成解（< 4 颗）时回退纳入全部星（含弱星），保证「没有好星可用时质量差的星仍能参与定位」；抽出 `solve_selected`，每级尝试前清空 used／拒绝／残差标记避免跨层残留；`flight-lab.mjs` 混合定位历史透传逐星诊断。
- [V1.0.7](docs/versions/V1.0.7.md) · 飞行页合成定位接入整周载波相位还原与 Hatch 平滑，并把多普勒先验改为「跨窗上一历元定位」（消除 10 km 粗网格回退）；水平误差降至 ~0.05 m（中位数 0.038 m、P95 0.101 m）。本版为回溯补录：代码提交当时未同步版本号、变更记录与标签。
- [V1.0.6](docs/versions/V1.0.6.md) · 飞行页「接收端运动」拆分并命名「仿真航线」与「真实航线」：选中「真实航线」即显示实测地面航迹，无需勾选叠加、无需运行试验；修复姿态轮询前缀错误（机体不显示）并把试验启动失败的真实原因显性化，新增实测飞行整体重锚定与缺测诊断。
- [V1.0.5](docs/versions/V1.0.5.md) · 飞行页新增「实测飞行（真实位置驱动）」开关：以真实 GPS／北斗定位（零阶保持、相邻不同定位点有限差分速度）＋实测姿态驱动飞行器，替代仿真航线；定位解算与误差分析照常运行，误差参考改为实测 GNSS；同时覆盖 GPS／北斗混合试验与 Ku／Code5 联合试验（后者旁路飞控闭环）。
- [V1.0.4](docs/versions/V1.0.4.md) · 飞行页新增「叠加实测航迹」：把真实 GPS／北斗定位累积成一条有界实测地面航迹，与仿真航迹同屏比对；实测模式下飞行器位置由真实定位驱动，实测航迹与实时位置在局部 ENU 帧内重合。
- [V1.0.3](docs/versions/V1.0.3.md) · 姿态来源区分「姿态模块」与「飞行器」：新增第三路（姿态模块（串口 · 8772）／飞行器（串口 · 8775）／飞行器（WiFi · 8773)）；串口桥新增可选 `--http` 端口参数以同机跑两个实例（实测端口映射 COM4=姿态模块、COM5=飞行器、COM3=GNSS）。
- [V1.0.2](docs/versions/V1.0.2.md) · 姿态来源与 Ku／北斗试验区文案不再写死串口号（改为「姿态模块（串口 · 8772）」／「飞行器（WiFi · 8773）」等），因姿态串口由桥启动参数决定（本机姿态 COM5、GNSS COM3）。
- [V1.0.1](docs/versions/V1.0.1.md) · 飞行页「USB 实测输入」新增「姿态来源」下拉，用设备名区分「姿态模块（串口 COM3 · 8772）」与「飞行器（WiFi · 8773）」并在读数旁常驻来源标识，可在运行时切换；8773 桥新增 `/fly/capture` 镜像 8772 契约，使「录制实测姿态 / 被动飞行 / Ku＋实测姿态」在飞行器 WiFi 源下同样可用。
- [V1.0.0](docs/versions/V1.0.0.md) · 飞行页新增「飞行器遥控」面板：WiFi 桥升级为可写，经 8773 转发 `/fly/rc`、`/fly/button`、`/fly/heartbeat`、`/fly/console`；新增 USB 串口控制台桥（8774，`starlink-rc`）发送离散指令并回读控制台输出；解锁／上锁／急停与模式切换按 `hardware` 模式分别走 WiFi 或串口。
- [V0.9.9](docs/versions/V0.9.9.md) · 新增真实飞行器 WiFi 姿态桥（/fly/attitude、/fly/status、/fly/telemetry），飞行页接入真实姿态并在运行日志导出中附加飞机全量遥测快照，GPS／北斗 数据源与姿态源解耦，界面字号整体放大。
- [V0.9.8](docs/versions/V0.9.8.md) · 新增 GNSS 星历驱动的 Ku 联合收发试验、逐星故障排除和跨窗捕获，5 Hz 接收定时器独立于三维绘制。
- [V0.9.7](docs/versions/V0.9.7.md) · USB 桥接优先发布最新 GGA，保留独立的已确认历元，记录 GGA 和 ZDA 串口读取时标。
- [V0.9.6](docs/versions/V0.9.6.md) · 定位日期与时分秒分栏显示，GPS／北斗和 Ku 定位结果明确显示各自的定位历元。
- [V0.9.5](docs/versions/V0.9.5.md) · 用本机 HFSS 求解 Ku 双端口波导试件，将复数 S21 接入虚拟 IQ，并验证对解码到达时刻的影响。
- [V0.9.4](docs/versions/V0.9.4.md) · 定位试验启动时打开定位浮窗，模块缺少完整定位时间时显示电脑本地接收时间。
- [V0.9.3](docs/versions/V0.9.3.md) · 设备、定位与试验界面的定位时间按浏览器本地时区显示，带毫秒和时区偏移。
- [V0.9.2](docs/versions/V0.9.2.md) · 修复浏览器缓存旧时间模块时三维飞行界面无法启动的问题。
- [V0.9.1](docs/versions/V0.9.1.md) · 定位表增加仿真天线飞行高度列，显示的定位 UTC 统一为毫秒格式。
- [V0.9.0](docs/versions/V0.9.0.md) · Ku 和 GPS／北斗静止试验可选九种解法，定位浮窗增加机身参考点和相对起点高度。
- [V0.8.9](docs/versions/V0.8.9.md) · USB 数据缺测或超时时保持跟飞视角，星座全屏由视角按钮控制。
- [V0.8.8](docs/versions/V0.8.8.md) · Ku 仿真航线接入九种定位解法，复用 Rust 末端拟合并按 ADC 观测样点计算历元间隔。
- [V0.8.7](docs/versions/V0.8.7.md) · 将信号浮窗入口移至右上角，试验在浮窗内配置、启动与结束。
- [V0.8.6](docs/versions/V0.8.6.md) · 设备浮窗加入 IMU 实时曲线，真实输入默认启用两个模块，设备与定位浮窗同步显示模块经纬高和 UTC。
- [V0.8.5](docs/versions/V0.8.5.md) · 恢复真实输入模式右下角的 Starlink 归档星座小窗，可展开和返回跟飞。
- [V0.8.4](docs/versions/V0.8.4.md) · 按输入模式显示定位试验，将文件检视收进离线工具，并为主要分类和按钮添加悬停说明。
- [V0.8.3](docs/versions/V0.8.3.md) · 完全仿真增加八星 Ku 发射配置，三维场景默认显示当前定位点与误差线。
- [V0.8.2](docs/versions/V0.8.2.md) · 完全仿真默认用 Ku 解码伪距做五窗末端联合定位，保留单窗对照。
- [V0.8.1](docs/versions/V0.8.1.md) · 定位浮窗用表格优先展示解算位置、同历元仿真真值和误差，接收诊断可展开查看。
- [V0.8.0](docs/versions/V0.8.0.md) · 三维浮窗随内容和视口调整大小，长表按窗宽换行并随窗口滚动。
- [V0.7.9](docs/versions/V0.7.9.md) · 工具按钮可开关浮窗，浮窗避开场景按钮并允许相互重叠。
- [V0.7.8](docs/versions/V0.7.8.md) · 三维界面加入浮窗、独立 USB 输入开关、飞行器姿态预览和按历元回看日志。
- [V0.7.7](docs/versions/V0.7.7.md) · Ku 联合回放可隔离单星测距率并保留通过同历元核对的伪距，支持单星频率阶跃对照。
- [V0.7.6](docs/versions/V0.7.6.md) · Ku 移动端录波可按同次发射假设推导差分测距率，并在 5 Hz 回放中检查双站采样覆盖和截止时刻。
- [V0.7.5](docs/versions/V0.7.5.md) · Ku 回放分别处理伪距与测距率的交付时间，并核对迟到观测和发布时效。
- [V0.7.4](docs/versions/V0.7.4.md) · Ku 动点回放可对照同批伪距和模拟测距率，记录位置、速度和故障表现。
- [V0.7.3](docs/versions/V0.7.3.md) · 双固定站可在同发假设下检查频率推导的测距率差与解码星速几何。
- [V0.7.2](docs/versions/V0.7.2.md) · 固定站可导入接收链频率标定，并以独立校验音核验后比较双站接收 RF 频差。
- [V0.7.1](docs/versions/V0.7.1.md) · Ku 实录输出逐帧导频基带频偏，并在双测站报告中核对同符号区间的频差。
- [V0.7.0](docs/versions/V0.7.0.md) · 三维页可用独立 RTK 轨迹事后对照 Ku 定位，报告异步历元的条件误差区间及断解。
- [V0.6.9](docs/versions/V0.6.9.md) · 双测站定时对照增加逐星逐通路闭合统计及相邻报文变化。
- [V0.6.8](docs/versions/V0.6.8.md) · Ku 双站回放可用已发布的历史位置及速度检查新解的运动一致性。
- [V0.6.7](docs/versions/V0.6.7.md) · Ku 双站回放加入六星和八星对照、可重复的测距阶跃与单链路故障隔离。
- [V0.6.6](docs/versions/V0.6.6.md) · Ku 双站回放新增可重现的低仰角偏差、逐链路测距权重和同星相关误差对照。
- [V0.6.5](docs/versions/V0.6.5.md) · Ku 差分回放接入已核验的星座候选，加入视线几何选星和跟踪星保留对照。
- [V0.6.4](docs/versions/V0.6.4.md) · Ku 双站差分扩展到 600 秒连续轨道诊断，加入快速截止评估、末端运动模型对照及全周期日志。
- [V0.6.3](docs/versions/V0.6.3.md) · 已校准的 Ku 双站差分观测可用原生逐帧回放的软件用时进行 5 Hz 截止验证。
- [V0.6.2](docs/versions/V0.6.2.md) · Ku 定速回放可保留全部已校验报文，记录解码和发布队列两处时刻，三维页显示逐帧留存数。
- [V0.6.1](docs/versions/V0.6.1.md) · Ku 导频拟合只变换训练频点，并加快长区间重采样和子载波相位校正。
- [V0.6.0](docs/versions/V0.6.0.md) · Ku 跟踪先验证帧头，再解调控制分配所需的符号。
- [V0.5.9](docs/versions/V0.5.9.md) · Ku 多星跟踪在同一采样块内复用滤波支持范围一致的同步计算。
- [V0.5.8](docs/versions/V0.5.8.md) · Ku 多星跟踪在报文再次验证后延长导频估计复用，并核对频偏突变回退。
- [V0.5.7](docs/versions/V0.5.7.md) · Ku 定速回放并行执行后续采样块的粗搜索与当前块的解码。
- [V0.5.6](docs/versions/V0.5.6.md) · Ku 原生接收并行计算独立 OFDM 符号，并使用 AVX 成对计算 FFT 蝶形。
- [V0.5.5](docs/versions/V0.5.5.md) · Ku 粗搜索提前排除明显低相关的样点，保留同一归一化门限及同步峰复算。
- [V0.5.4](docs/versions/V0.5.4.md) · Ku 定速回放可跳过已过期的 IQ 块，并记录丢弃样点和重新捕获。
- [V0.5.3](docs/versions/V0.5.3.md) · 原生 Ku 定速回放分离读盘、文件校验与解码线程，三维日志显示各阶段耗时和队列满等待。
- [V0.5.2](docs/versions/V0.5.2.md) · 原生多星 Ku 跟踪加入 ADC 定速回放和独立 200 ms 截止计时，三维页可读入节拍日志。
- [V0.5.1](docs/versions/V0.5.1.md) · 单路 Ku IQ 增加多星独立帧跟踪对照，验证从混合波形分别捕获与恢复。
- [V0.5.0](docs/versions/V0.5.0.md) · Ku 接收增加 AVX 两样点重采样，并加快 OFDM 载波频偏校正。
- [V0.4.9](docs/versions/V0.4.9.md) · Ku PSS 精匹配先用 FFT 筛选候选，再沿用直接相关复算峰值及分数样点。
- [V0.4.8](docs/versions/V0.4.8.md) · 加快 Ku 接收机的分数样点 OFDM 插值，核对与原 16 抽头公式的数值一致性。
- [V0.4.7](docs/versions/V0.4.7.md) · 单星帧跟踪新增导频估计复用对照，验证频偏突变时的重估回退。
- [V0.4.6](docs/versions/V0.4.6.md) · Ku 实录新增单星帧跟踪对照，逐条比较盲搜报文和同步峰时标。
- [V0.4.5](docs/versions/V0.4.5.md) · 加快 Ku 实录的 Rust 与 WASM 重采样和 OFDM 插值，原始录波的解码报告对照一致。
- [V0.4.4](docs/versions/V0.4.4.md) · 差分定位增加 5 Hz 实时节拍回放，支持模拟两站交付延迟、关窗等待、迟到剔除和按历元导出发布日志。
- [V0.4.3](docs/versions/V0.4.3.md) · 三维页接入 Ku 移动端 IQ 和参考站核对报告，按 200 ms 周期回放无移动端真值输入的差分末端定位。
- [V0.4.2](docs/versions/V0.4.2.md) · 三维页新增 5 Hz Ku 双站差分动点仿真，比较不同末端窗口、运动模型与独立钟差先验。
- [V0.4.1](docs/versions/V0.4.1.md) · 接收机 IQ 支持双测站报告配对，核对同播发候选的到达时差及地球自转几何闭合差。
- [V0.4.0](docs/versions/V0.4.0.md) · 接收机 IQ 支持固定测站文件，逐帧比较几何传播与报文时标，保留相对和绝对闭合差。
- [V0.3.9](docs/versions/V0.3.9.md) · Ku IQ 面板用 PPS 同钟回环记录检验接收链路时延，并显示同步峰在所声明 RF 参考面上的时间。
- [V0.3.8](docs/versions/V0.3.8.md) · 接收机 IQ 面板导入绑定原始录波的硬件 PPS 日志，核对同步峰的 ADC 时间并导出校验结果。
- [V0.3.7](docs/versions/V0.3.7.md) · 连续载波相位可平滑伪距并重算当前历元位置。三维页对比相同参考历元，GPS 电离层估计也用于相位对齐。
- [V0.3.6](docs/versions/V0.3.6.md) · 观测检视加入原始载波相位与失锁标志。相邻连续历元可由载波相位差分估计位移和平均速度。
- [V0.3.5](docs/versions/V0.3.5.md) · RINEX 4 广播导航文件可用于 GPS LNAV 与北斗 D1/D2 定位和 5 Hz 仿真，校验消息类型及卫星标识。
- [V0.3.4](docs/versions/V0.3.4.md) · 实测伪距可选逐历元残差检查，保留单星剔除、未能隔离、无冗余及同批误差统计。
- [V0.3.3](docs/versions/V0.3.3.md) · 可按 GPS 广播电离层系数改正实测 L1 伪距，并对同一批参考历元比较改正前后的三维误差。
- [V0.3.2](docs/versions/V0.3.2.md) · 实测定位可导入 RTKLIB 固定解轨迹，按原始 GPST 历元计算对照误差和匹配覆盖率。
- [V0.3.1](docs/versions/V0.3.1.md) · RINEX 定位结果加入同历元 GPS／北斗多普勒速度、钟漂、逐星测距率残差及秩诊断。
- [V0.3.0](docs/versions/V0.3.0.md) · 三维飞行页可联合 RINEX 实测伪距与广播星历求解 GPS／北斗位置，并对照独立静止参考点。
- [V0.2.9](docs/versions/V0.2.9.md) · 三维飞行页可检视 RINEX 3／4 实测伪距、多普勒和载噪比文件。
- [V0.2.8](docs/versions/V0.2.8.md) · GPS／北斗 5 Hz 试验增加按模块载噪比生成的 ADC 热噪声，核验 1 ms 接收机在弱信号下的可用性。
- [V0.2.7](docs/versions/V0.2.7.md) · 5 Hz 飞行可在 1 秒解失效时使用最近 8 个周期恢复同历元定位，并可重放多种窗口和运动模型。
- [V0.2.6](docs/versions/V0.2.6.md) · GPS／北斗 5 Hz 日志可离线重算，飞行模式联合解回退时核验单窗位置不确定度。
- [V0.2.5](docs/versions/V0.2.5.md) · 飞行模式增加逐星质量加权鲁棒解，几何不足时回退到原鲁棒解。
- [V0.2.4](docs/versions/V0.2.4.md) · 1 秒动点解增加整窗筛选、时间降权和组合试验选项。
- [V0.2.3](docs/versions/V0.2.3.md) · 飞行定位提供 1 秒鲁棒末端解，运行日志增加逐星测距和几何诊断。
- [V0.2.2](docs/versions/V0.2.2.md) · GPS／北斗 5 Hz 试验自动保存分历元日志，可在三维界面导出。
- [V0.2.1](docs/versions/V0.2.1.md) · BKG 日归档失败时切换到同日实时归档，并在短时断网时保留已下载的同日星历。
- [V0.2.0](docs/versions/V0.2.0.md) · 飞行模式默认使用 1 秒动点末端解，并提供自适应 1–3 秒模式。

- [V0.1.9](docs/versions/V0.1.9.md) · 静止定点默认联合解算最近 3 秒的 IQ 伪距，并显示与单窗解的同历元精度对照。
- [V0.1.8](docs/versions/V0.1.8.md) · 标明 WGS84 椭球高，静止试验使用同一个 GGA 高度基准展示海拔对照。
- [V0.1.7](docs/versions/V0.1.7.md) · 在混合 ADC 信号中抵消同频卫星码干扰，并显示高度差和高度 RMSE。
- [V0.1.6](docs/versions/V0.1.6.md) · 在三维页加入 5 Hz 静止定点，显示 IQ 解算与 USB 定位模块的坐标差。
- [V0.1.5](docs/versions/V0.1.5.md) · 用 USB 模块追踪的 GPS／北斗卫星和实测 IMU 运行 5 Hz IQ 测距与定位试验。
- [V0.1.4](docs/versions/V0.1.4.md) · 使用实测 GNSS 起点和 GPS／北斗广播星历驱动模拟航线、虚拟 IQ 与二维实时 IMU 姿态。
- [V0.1.3](docs/versions/V0.1.3.md) · 接入无人机 USB 姿态和 GPS／北斗定位，并在三维飞行页加入卫星天空图。
- [V0.1.2](docs/versions/V0.1.2.md) · 修复浏览器混用缓存选星脚本时，600 秒回放按短弧周期丢失仿真 IQ 的问题。
- [V0.1.1](docs/versions/V0.1.1.md) · 在原三维界面加入 600 秒 5 Hz 试验，以连续 ADC 时钟跨越十个 OCM 短弧并统计定位覆盖率。
- [V0.1.0](docs/versions/V0.1.0.md) · 在三维时间轴独立显示接收模式与播发周期，并支持直接重跑 5 Hz 试验。
- [V0.0.9](docs/versions/V0.0.9.md) · 标明三维观测历元，在飞行时间轴提供 5 Hz 接收试验入口和播发周期。
- [V0.0.8](docs/versions/V0.0.8.md) · 三维画面跟随 5 Hz 接收时钟，并显示同历元误差和实际参与解算的卫星链路。
- [V0.0.7](docs/versions/V0.0.7.md) · 比较亚样点传播与测距，并验证 Ku 实录的相对时序模型。
- [V0.0.6](docs/versions/V0.0.6.md) · 将本机 Ansys HFSS 全波方向图接入三维飞行页的 Ku 波段 IQ 和定位试验。
- [V0.0.5](docs/versions/V0.0.5.md) · 用局部信号处理和并行解码实现亚秒级定位回放。
- [V0.0.4](docs/versions/V0.0.4.md) · 在同一三维界面验证 5 Hz 发射与被动纯卫星定位。
- [V0.0.3](docs/versions/V0.0.3.md) · 在三维飞行视图显示机体经纬高与同刻定位误差。
- [V0.0.2](docs/versions/V0.0.2.md) · 使用 HPOP 6×6 重力场连续显示三维星座。
- [V0.0.1](docs/versions/V0.0.1.md) · 三维飞行导航仿真的 Rust 基线。

## 上游版本记录

This file records the Rust unpacking implementation for the Starlink Ku-band
downlink. Version numbers are semantic and start at the smallest version,
`0.0.0`; `0.0.1` is the first patch increment. The entries record what changed,
what was actually verified, and what remains outside the implementation.

## [0.0.22] - 2026-11-30

This patch adds single-antenna Code 5 reception and dynamic satellite handover
to the three-dimensional flight simulation. In the ten-minute diagnostic case,
41 distinct OCM objects contributed to 11 verified joint fixes. With only
three decoded sources the receiver withheld the satellite position and the
flight controls continued inertial propagation. Receiver hardware accuracy
and actual spacecraft transmission schedules remain unverified. The free-scale
Doppler fit remains a nuisance parameter with no calibrated RF interpretation.

### Hand off airborne tracking channels across the OCM constellation

* The standard flight re-evaluates each available exact OCM state using the moving phase centre and its antenna response at arrival. It assigns the five distinct diagnostic payload templates to eligible objects each epoch. Selection accounts for full-packet window coverage, predicted peak spacing, tracking history, relative power and viewing geometry. An object that remains selected retains its template. Only blind-decoded current-window packets and their calibrated ranges enter the H3-initialized joint solve.
* At the eleven exact epochs of the November 30 overlap pass, browser playback produced eleven unique rank-four solutions and used 41 different OCM objects. At 13:10:42 UTC, 336 objects passed the modeled gate, five decoded and five contributed ranges. STARLINK-33902 continued from the preceding window and four other objects entered the decoded set. Reversing the receiving antenna in a separate geometry test removed the original candidates. Removing the orbit index or delay uncertainty withheld the fix.
* The globe preserves the continuous inertial navigation track and marks each verified joint solution separately. The latest verified broadcast snapshot retains its epoch when shown between observations. Counts, OCM associations, prediction geometry, handovers and flight coordinates (m) are derived diagnostics. Fleet and broadcast states are decoded from the generated IQ, and synchronization peaks are measured in complex samples. Scheduling fits no nuisance parameter. Actual satellite schedules, unmodeled co-channel signals, hardware lock counts and real flight accuracy remain unavailable.
* With three eligible templates the receiver decoded three fleets and withheld the position. With the third epoch file removed from a four-window replay, the globe retained its two earlier fixes, coasted through the missing epoch and displayed a third fix from the next decoded window on the same canvas.
* The web build packages local archive OCM and display-only TLE files when supplied. The bundled diagnostic flight uses the verified epoch blocks. The recorded waterfall reports unavailable when its original IQ file is missing. Packaging adds no measurements or fitted parameters.

### Identify broadcast states on the receiver globe after ordinary IQ import

* Direct SigMF import matches each verified Code 5 packet against the downloaded orbit index and any supplied SpaceX OCM originals. The globe groups exact satellite states by broadcast epoch. Each packet keeps its own ADC channel and sample address. The search reads only the indexed epochs present in the packets.
* A bare diagnostic recording yielded five unique OCM revisions among 11,181 published states at one epoch. The raw position was null at rank zero. Tests also verified repeated occurrences on separate ADCs, a missing original stream index, an absent or corrupted archive, conflicting supplied revisions, and ten genuine 2025 packets without contemporaneous OCM. Archive failure preserved the decoded packets.
* Chromium selected all five satellites on the receiver globe. For each click the displayed OCM digest and IQ waveform start agreed with the selected record. The separate moving-flight replay still produced five ranges and a rank-four solution at that epoch under its diagnostic clock.
* Fleet and broadcast states are decoded, the synchronization peak is measured, and the orbit associations, sample addresses and search counts are derived. This check fits no nuisance parameter. The matching revision identifies the broadcast state within the searched sources. Independent receive times, simultaneous locks, corrected ranges and real aircraft accuracy require receiver evidence.

### Match airborne Code 5 recordings across the downloaded OCM archive

* The flight import searches exact message UTC, binary64 ECEF position and binary32 velocity across the archived constellation. Matching is performed after blind decoding. A uniquely associated object outside the flight source list can join the same moving receiver, antenna and joint navigation calculation. Each selected allocation retains its original OCM and IQ digests. Installed archive tables and epoch files are content-addressed and checked before use.
* The offline builder reread the 11,187 original messages, verified each byte digest and metadata, and retained 246,004 exact states across 22 epochs. All 246,004 positions and message revisions agreed with the existing flight globe indices after accounting for their pinned navigation versions. Five original OCMs were independently parsed with the Rust reader for a diagnostic waveform test.
* A bare 250 MS/s test recording encoded the published states of five objects outside the eleven configured navigation sources. Five allocations survived blind decoding while the raw positioning rank remained zero. Diagnostic rebroadcast on the moving antenna yielded five independent ranges and a unique rank-four solution. The reference aircraft's installed pattern, on-air payloads, real lock count and flight accuracy remain unavailable. UTC and identity come from source messages, file digests, SI conversion and search counts are derived. Orbit matching fits no nuisance parameter.
* Chromium replayed the imported sources at 13:10:42 UTC on 2026-11-30. The globe identified all five contributing OCM objects. The H3 starting point was 77.04 m and the joint solution 2.23 m from the simulated phase centre. These distances are derived diagnostic comparisons for one epoch. At most one source contributed voltage per sample in this test. The separate four-way overlap case uses its original allocations and arrival schedule.

### Compare rigid and bending antenna supports on the same moving aircraft

* The globe evaluates each exact OCM emission twice on the same flown rigid-body trajectory, using the installed port on a straight support and on the loaded finite-element beam. Each evaluation solves its own rotating-Earth light time and uses the horizon and port axes at its own arrival. Only the bending model feeds the active receiver. Green and red rings mark individual threshold crossings. Selecting a ring or its geometry-list entry shows both responses and the signed path change.
* At 2026-11-30 13:10:42 UTC the 11,181 exact states yielded 342 rigid-support candidates and 336 bending-support candidates. One entered and seven left the nominal threshold. Five independently decoded diagnostic Code 5 ranges produced the flight's joint navigation result. The threshold comparison adds no ranges. A separate voltage check on STARLINK-38128 at the preceding epoch used the same packet and body motion. Its recorded ADC energy increased with bending and the blind receiver decoded the same allocation from each waveform, including below the nominal relative threshold.
* Independent integration of both receive times checked every transition on an archived sky with two prescribed moving test poses. Tests also cover arbitrary mounting angles, malformed body axes, absent trajectories and epochs, and true zero changes for coincident trajectories. The path difference (m), linear relative powers and counts are derived diagnostic quantities. Missing paths withhold affected comparisons, and incomplete pairs withhold full-window comparison totals. This calculation fits no nuisance parameter. Actual airborne reception, material properties and installed-pattern calibration still require independent evidence.

### Link the orbit download audit to the active flight

* The model details on the flight globe link the current pass to its own orbit index, flight inputs and original verification receipt. The batch counts are derived from the frozen receipt and displayed only when the manifest hash, catalogue size, OCM version and accounting agree.
* A fresh read of all 11,187 archived headers matched object names, message IDs, creation and coverage epochs, UTC and originator against the downloaded inventory. The inventory hash and both manifest hashes match the verification receipt. The two manifest versions have no identical full listing filenames. Counts apply to the downloaded snapshot. Hardware observability and receiver calibration remain unavailable. The audit fits no nuisance parameter.

### Replay a local receiver capture through the moving airborne antenna

* The flight globe accepts a local 250 MS/s SigMF pair and optional original OCM files. The receiver retains the verified H1, corrected codewords and decoded ECEF velocity. Post-decode matching checks exact message UTC, binary64 position and velocity at the packet's binary32 precision. Each association identifies the source file digests, original ADC sample and OCM revision. Missing or ambiguous matches produce explicit exclusions.
* At the four-way overlap window, ordinary IQ metadata gave five complete allocations, no independent ranges, rank zero and a null receiver position. Same-epoch diagnostic replay reproduced all 2,989,800 complex samples. At the next exact OCM epoch, a fresh blind decode yielded five fleets and a unique rank-four fix. The real 50 ms recording yielded ten allocations from one fleet and no match to these flight epochs. Hardware reception counts, aircraft calibration and actual flight accuracy remain unavailable.
* Float parsing now preserves binary64 values when JSON crosses the modulator boundary. In one archived diagnostic template a coordinate differs from the OCM by one binary64 step. Its original bytes remain traceable. The moving simulation encodes the requested OCM position. Importing a capture with the old value reports an unmatched record.
* Message bytes and spacecraft PV are decoded. PSS peak position is measured. Sample-group index, UTC conversion, digests and orbital association are derived. Source matching fits no nuisance parameter. Diagnostic replay retains the modeled transmitter clock, tuning, moving antenna and RF propagation.

### Assess the entire OCM sky at each signal's modeled arrival

* The globe evaluates every exact emission position against the moving FEM phase centre at its own rotating-Earth vacuum light time. Selecting a satellite draws the receive-frame path. The catalogue records geometric candidates with and without configured Code 5 allocations. At the overlap flight's 120 s epoch, 336 of the 11,181 available OCM states passed the nominal relative threshold, including five configured sources.
* With a declared attitude bound, each nominal arrival uses its own position ellipsoid, lever arm, mount axes and horizon. Conservative catalogue bounds include missing orbit states only in the upper limit. Independent tests rotate and translate a virtual antenna across the printed sky, and exercise missing trajectories, pose uncertainties, exact orbits and inventories. All new times, geometry, port responses and counts are derived diagnostics. This assessment fits no nuisance parameter. Physical transmissions, lock counts and flight accuracy still require receiver evidence.
* Chromium replayed all eleven IQ windows of the overlap flight. The receiver produced unique fixes at 120, 180 and 240 seconds. At 240 seconds four configured emitters met the relative port threshold and five decoded. The modeled port voltage varies continuously with direction.

### Recover an overlapping Code 5 allocation from the same airborne ADC

* The receiver can retry a complete body that failed parity after a valid H1. It re-encodes only complete, known symbols from a different, independently verified allocation in the same ADC acquisition. Each complex projection coefficient is fitted to the original samples of that symbol. The retry retains the original PSS, H1 bytes, timing and raw spectral measurements, and requires all body codewords, directory CRC and allocation capacity to validate.
* At 2026-11-30 13:10:42 UTC the single-ADC flight now decodes all four sources present in the 211,048-sample overlap and the fifth source in the same window. At tick 1,701,218 fleet 1 had four failed words initially. Its recovered full allocation matches the independently decoded isolated transmission. The joint five-range solution has rank four and differs from the diagnostic phase centre by 2.531 m. When the same bytes end before sample 1,713,350, the later interferer lacks a verified body, the weak candidate again fails parity and supplies no range.
* The globe marks the recovered satellite, and the packet inspection shows the original failure count and the interfering allocation digest. Word counts and hashes are derived, PSS timing is measured, and the verified identity is decoded. The complex projection coefficients are fitted nuisance values. Independent hardware lock evidence, airborne calibration and flight accuracy are still missing. The published 50 ms recording retains its ten verified packets from one fleet and requires no cancellation.
* Replaying the identical virtual ADC with ordinary SigMF sample metadata reproduces all five packet digests and arrival ticks, including the recovery evidence. Without the diagnostic timing metadata it yields zero pseudoranges, navigation rank zero and a null receiver position.

### Compare exact OCM revisions and show Code 5 parity rejections on the flight globe

* Selecting a satellite with a separate downloaded revision shows both SpaceX messages, digests, coverage and their same-epoch ITRF2000 position separation. The two flights contain 242 object/epoch comparisons across 11 revision pairs. Independent reads of the original files checked both digests and both positions for all 242 comparisons. At 2026-11-30 13:10:42 UTC the two STARLINK-35223 predictions differ by 2,432.294 m. The simulation retains the OCM version used to encode each diagnostic packet.
* Before the cancellation pass was added, the continuous ADC found an anonymous PSS at rounded sample 1,701,218 with a valid H1 CRC and four failed Code 5 words. The source schedule matches that tick uniquely. With just the scheduled source enabled under the same flight conditions, the receiver decoded the expected allocation at the same tick. The initial pass supplied no fleet identity or pseudorange for that candidate.
* PSS timing is measured in complex samples. Word counts, rounded ticks and distances between predictions are derived. Missing orbit rows withhold the distance. A missing schedule, ambiguous tick or absent receiver evidence withholds the coincidence. These comparisons fit no nuisance parameter. Independent orbit truth, actual RF lock counts and airborne navigation accuracy remain unavailable.

### Replay four overlapping Starlink source waveforms on the flight globe

* A second diagnostic flight uses the same UAV dynamics, finite-element antenna, modulator and blind single-ADC receiver. Its 11 flight epochs come from the frozen SpaceX OCM archive. At each epoch 11,181 of 11,183 listed objects have a printed state. Two predictions end before takeoff. The independent Code 5 template epoch supplies the original state check and stays outside the flight timeline.
* In the 13:10:42 UTC window on 2026-11-30, 211,048 samples contain four nonzero source voltages before CI16 quantization. The first interval begins at sample 1,822,371 and ends before 2,033,419. The original pass matched three of these four sources to a decoded packet. A fourth decoded packet came from another source. Those four ranges alone had rank four and two positive-distance position branches.
* The globe marks the four sources at the overlap peak. The waterfall marks the corresponding time interval after rechecking the interleaved data. Sample bounds and counts are derived from the diagnostic mixer. Packet identities are decoded and the ADC spectrum is measured in counts squared per Hz. These overlap results fit no nuisance parameter. Physical simultaneous receiver locks and airborne accuracy still need independent flight observations.

### Use the airborne phase centre’s horizon for orbit selection and signal synthesis

* Selecting a catalogue satellite on the flight globe shows its same-epoch WGS84 azimuth, elevation, slant range, angle to the antenna boresight and modeled relative power. A dashed geometric sightline joins the phase centre and the selected object above its local horizon. IQ associations and the navigation solver keep their own timing evidence.
* The snapshot antenna, sample-major transmitter, gated waveform transmitter, 3D flight overlay and pose count bounds now use the local horizon at the receiver. A displaced equatorial test reverses both horizon decisions relative to the launch frame and verifies the actual interleaved channel bytes, gates and orbital geometry. Missing Earth coordinates withhold the affected waveforms and geometry. Zenith and polar azimuth are unavailable with a reason.
* An independent IQ decode recovered the diagnostic packet on the above-horizon path and found no packet on the below-horizon path. The browser check at 13:42:42 UTC on 2026-11-29 counted 476 objects above the horizon, 344 above the nominal relative-power threshold and five decoded fleets with ranges in the joint solution. It also followed a selected orbit back to its original IQ peak.
* All reported look angles, geometric distances and normalized port powers are derived diagnostic quantities. Unknown port orientation or response withholds those results while retaining supported orbit geometry. Physical receive power, on-air transmitter schedules and airborne lock counts still require measurements. No nuisance parameter is fitted by the horizon or sightline calculation.

### Show the active flight or imported ADC recording in the waterfall

* The globe’s waterfall opens on the displayed flight acquisition. The receiver view uses the imported SigMF file, the selected packet’s window and its ADC lane. The orbit preview retains the repository reference. Changing lanes or acquisition windows cancels the previous calculation and clears the previous image.
* Each plot checks the entire interleaved window against the digest produced during decoding, including unselected lanes and the short tail. Contiguous decoder blocks share a plot of up to 50 ms. Capture boundaries and independently acquired fixed dwells remain separate. The imported 50 ms reference reproduces every bin in the archived raster. Two-channel tests check zero input, a known DC level, a 64-bit file offset, missing samples between segments, an incomplete analysis window and a change outside the plotted samples.
* Opening the globe's 60 s flight epoch in Chromium displayed 2,989,800 diagnostic ADC samples over 11.9592 ms. The last 300 samples fell outside the last complete spectral window and were still hashed. Importing the 12,500,000-sample repository recording displayed one 50 ms plot. A corrupt import cleared the preceding spectrum.
* ADC power density is measured in counts squared per Hz. File intervals, relative baseband frequencies, time from the window start and hashes are derived. Missing segment UTC, physical RF calibration, receiver locks and airborne accuracy remain unavailable without their respective observations. The waterfall fits no nuisance parameters.

### Follow a constellation point to the Code 5 range used in flight

* The modulator records each generated allocation digest and its source OCM message, revision and exact ITRF2000 row. The blind receiver and joint solver read no transmitter names. After decoding, the viewer checks the IQ and metadata digests, epoch, orbit version, spacecraft state, allocation and PSS occurrence. A gold ring identifies a matched object whose range was used in the window's unique navigation solution. Selecting the point opens its evidence and the corresponding IQ waveform.
* The five-fleet diagnostic retained the same position after removal of the transmitter receipt. Orbit labels and navigation rings then had no associated packets. Missing or ambiguous source messages, mismatched file digests, missing state and rank-deficient solutions are covered separately. Older captures retain their decoded fleet and ranging evidence when their OCM identity is unavailable.
* Fleet identity is decoded, sub-sample PSS offset is measured, and the rounded tick, orbit association, metre conversion and diagnostic range are derived. The reference recording supplies no simultaneous airborne ranges. No nuisance parameter is fitted by this association.

### Bound the constellation seen by one moving antenna

* The flight globe tests every exact OCM position against the antenna phase centre’s changing WGS84 horizon and the finite-element port response. The position ellipsoid, rotation of the mounting lever and any-axis attitude limit all contribute. A joint rotation-space enclosure uses one attitude for the entire sky. Purple points have individually unresolved port responses. The globe expands from the flight view and returns to the aircraft at the same simulation time.
* At 13:42:42 UTC on 2026-11-29, the 5° diagnostic gave a conservative range of 248–404 catalogue objects passing the relative threshold. The nominal count was 344. The same window’s IQ yielded five decoded fleets contributing ranges. Tests checked individual classifications against displaced observers and rotated antennas, a WGS84 horizon crossing, zero uncertainty, missing data and the colours uploaded to WebGL.
* Count bounds are derived diagnostic object counts. Missing position uncertainty, attitude bound, port characterisation or a completely missing orbital epoch withhold both endpoints. A missing object in a partially covered epoch can only increase the upper endpoint. Neither endpoint gives a reception probability or a measured lock count. Airborne calibration and actual simultaneous locks remain unavailable. No nuisance parameter was fitted.

### Display SpaceX constellation snapshots in the flight globe

* The authorized SpaceX archive contains all 11,187 requested OCM 3.0 messages (56,185,989,606 bytes). All 11,183 objects in the frozen replacement catalogue have exact ITRF2000 records at every one of the 11 flight epochs on 2026-11-29, from 13:41:42 to 13:51:42 UTC. The four objects removed from that catalogue have coverage ending before takeoff. An independent Rust parser matched all 418 object/epoch comparisons for a sample of 38 objects. All 11 navigation-case objects have separate newly downloaded revisions, recorded alongside the digests used by the simulation.
* The globe batches exact ITRF2000 positions at each flight UTC into one WebGL point draw. Selecting a point shows its object identity, message version, coverage and SHA-256. The flight inset counts objects above the simulated antenna's local horizon, objects passing its nominal relative power threshold and fleets decoded from the window's single-antenna IQ.
* In the browser at 13:42:42 UTC, 476 catalogue objects were above the simulated horizon and 344 passed the antenna threshold. The window contained five diagnostic transmitters. All five supplied decoded Code 5 ranges for a joint rank-four position and clock solution. Its distance from the simulated antenna was 2.60 m. The H3 search centre was 20.01 m away. These distances were derived from the diagnostic reference.
* The offline index checks each message's identity, CCSDS version, frame, units, time system and coverage. Navigation case objects retain their digest-bound OCM versions. Missing messages and off-grid epochs supply no plotted position. Source UTC and identity are decoded OCM fields. Metre conversions and counts are derived. Real airborne signal availability and positioning accuracy remain unmeasured. No nuisance parameter is fitted.

### Keep the simulated flight moving during receiver processing

* The default flight runs at 1× and keeps integrating while its IQ worker is busy. A verified airborne fix enters guidance at the later of the acquisition close and the simulated time already flown. Ordered delayed observations update the diagnostic position and velocity estimator without changing the previously flown trajectory.
* Browser tests held the first decoder while the aircraft climbed, delivered a five-fleet fix after its acquisition window and checked that replay before its delivery still had the earlier controller state. An ordered pair of late fixes matched independent state and covariance calculations. Delivery times are derived simulation seconds. The browser supplies no hardware processing-latency measurement or fitted delay.

### Show measured antenna motion between a Code 5 arrival and its receiver latch

* The receiver pairs two telemetry samples from the same file, clock and antenna phase centre with the exact PSS-containing ADC counter and hardware latch. The raw packet's 3D inset shows the endpoints and their displacement in metres. Each latch retains its own endpoint when the same packet occurs in multiple snapshots.
* A diagnostic two-lane replay of recorded Code 5 bytes pairs a peak on ADC 2 with two test telemetry positions. The latch minus peak is [3, −4, 0] m in ITRF2000, a distance of 5 m after 50,000,000 ticks. The other lane's mismatched peak supplies no displacement. Native checks cover an exact zero, a counter near the unsigned 64-bit limit, a missing position, a different phase centre and conflicting UTC.
* Tick counts at the endpoints and telemetry positions are measured inputs. The difference, its length and the elapsed tick count are derived. The reference IQ has no recorded airborne endpoints. A trajectory between samples, displacement covariance and positioning accuracy remain unavailable. No nuisance parameter is fitted.

### Compare the H3 starting point and joint Code 5 solution on the flight globe

* At verified window close, the orbital inset displays both 3D distances to the same simulated antenna phase centre. It uses the existing digest- and epoch-matched reference and the unique joint solution. In the independent-height four-range fixture, the H3 centre was 20.01 m from the reference and the joint solution was 6.35 m away. Removing the height constraint leaves two admissible positions.
* The antenna pose envelope retains bounds from assessed emitters when another enabled emitter lacks an orbit or arrival pose. In the 60 s diagnostic, removing one of five OCM positions gives 4–5 nominal threshold passes and a conservative 3–5 over the declared 5° attitude range and position ellipsoids. The omitted source carries a reason. A missing transmitter inventory or wholly unassessed active set yields no count. The missing OCM does not produce a synthetic ADC observation or receiver fix.
* These distances and count bounds are derived diagnostic results. Neither comparison fits a nuisance parameter. The 250 MS/s reference recording provides one decoded fleet identity and no independent airborne reference for measuring positioning accuracy.

### Follow the selected airborne Code 5 arrival through IQ replay

* Reopening a flight capture independently decodes the original SigMF pair and selects the occurrence picked on Earth. The file and metadata digests, acquisition policy, decoded identity, packet digest, containing sample and rounded PSS tick must match uniquely. A replayed satellite label opens that occurrence's raw waveform on the same globe.
* The per-satellite range label uses the same packet and arrival tick as the waveform inspector. Tests cover repeated packet contents at a different peak, missing evidence, a changed metadata digest, and full-window versus fixed-dwell reception. The IQ-read failure case verifies the waveform is unavailable and a subsequent selection recovers.
* A separate browser check reopened the saved v12 single-antenna diagnostic IQ from the 60 s window. For fleet 4, the 128 complex samples plotted from file sample 1,014,941 reproduced all 256 signed int16 components in that file. The real 250 MS/s reference capture still replays its decoded broadcasts without a receiver fix.
* Fleet identity is decoded and fractional PSS offset is measured. Addresses and digests are derived. This replay check fits no nuisance parameter and adds no real airborne timing or positioning measurement.

### Validate reception epochs before combining Code 5 ranges

* The Earth solver requires a valid civil UTC label. Equal instants with different trailing zeros compare exactly, including during an inserted leap second. Matching invalid strings previously allowed a full-rank position. The OCM reader now propagates the bundled time library's rejection of impossible leap labels.
* A hardware log retains an invalid UTC verbatim in `rejected_utc`. Latches whose UTC order contradicts the order of the same uninterrupted counter retain their independently verified broadcasts and lock counts. Their ranges cannot supply a position. Tests check a one-nanosecond reversal at unsigned 64-bit counters, unaffected neighboring latches, a verified leap and the unavailable position on the globe.
* Each IQ-corroborated corrected range can now report its offset from the first such ranging peak. The first-to-last interval excludes channels that only decoded a packet. Two distinct fleets at one tick give a zero interval. Fewer than two corroborated ranged fleets leave it unavailable. These are derived counter differences. The reference recording has no calibrated airborne range observations, and this check supplies no fitted nuisance parameter or independent clock-rate calibration.

### Trace the Code 5 ranges in a joint fix to their antenna inputs

* The globe associates each broadcast with the in-band tracking channels that verified that packet at the hardware latch. The fix lists the distinct fleet identities whose ranges came from each documented input. Its range card identifies the supplying channel's port, routing source and reported correction reference.
* Two different recorded packets from fleet 31848 retained separate test antenna routes. In a diagnostic five-range fix, duplicating a packet on a monitor preserved the residual and port of the channel supplying its only accepted range. Removing that channel's routing source kept the fleet unattributed even with its monitor still locked. An ambiguous four-range solution produced no fix composition.
* The live airborne view also counts verified windows containing at least four decoded identities, alongside four-range and unique-fix windows. A decoded packet can still count when the range uncertainty is missing. An unavailable decoded inventory leaves the decoded window total null.
* Fleet identifiers are decoded. Grouping and per-port and per-window counts are derived. Wiring and correction references come from the input log. The recorded IQ has no independently established airborne antenna route or navigation accuracy. No nuisance parameter was fitted.

### Show horizontal and ellipsoidal-height uncertainty at the flying antenna fix

* The Earth view projects the joint position and clock solution's marginal position uncertainty onto the WGS84 tangent plane at the solved antenna. The horizontal ellipse and vertical segment share the metre scale of the 3D fix. Selecting a ranged satellite reports its linearized horizontal and height response to a positive one-sigma range perturbation.
* In the four-range diagnostic the horizontal semiaxes were 10.827 m and 1.020 m, and ellipsoidal-height sigma was 2.681 m. An independent inversion of the weighted range geometry reproduced all three values. Perturbing each pseudorange in both directions and re-solving reproduced the individual position responses. Removing a range, its uncertainty, or the independent height bound withheld the projection.
* These are derived local uncertainty estimates conditional on the selected solution and the producer's independent range variances. The input height interval screens branches. Real airborne accuracy, correlated hardware errors and geoid model uncertainty remain unavailable. No new nuisance parameter is fitted.

### Trace the packet behind each logged Code 5 pseudorange on Earth

* Selecting a ranged satellite displays the producer's corrected distance, reported one-sigma uncertainty, receiver latch and timing, correction and uncertainty sources. A match to the original ADC also provides the channel and PSS tick and opens the corresponding waveform.
* Four diagnostic ranges with matching packet addresses produced four distinct corroborated identities. Changing one latch, clock, state epoch, packet or channel, duplicating its observation, or removing its uncertainty kept the other three. The hardware-format four-range replay retains its joint solution without an IQ attachment. The two-lane waveform control uses recorded voltage and an explicitly diagnostic range input.
* The corrected range is derived by its producer. The one-sigma value is supplied by the log. Matching the packet supplies no separate range or fitted parameter. The reference recording still lacks calibrated pseudoranges and a four-satellite airborne accuracy measurement.

### Replay the recorded antenna pose at a hardware-correlated Code 5 arrival

* The receiver log can identify the physical antenna at a PSS sample and document its routing. A telemetry sample at that exact receiver counter can provide the phase-centre position, body and antenna attitude, and position covariance. Viewing the matching original ADC packet places those observations on Earth. The native flight report and the browser use the same counter and file checks.
* A diagnostic fixture duplicates recorded fleet 31848 voltage on two ADC lanes. Only ADC 2 at tick 125000 matches the selected packet and the test antenna telemetry. Controls cover a one-tick shift, a one-nanosecond UTC discrepancy, different hardware or phase-centre identifiers, missing source and missing uncertainty.
* The test pose and wiring are diagnostic inputs. The reference hardware recording has no paired airborne telemetry, calibrated transmit time, or four-star airborne fix. This comparison adds no fitted nuisance quantity.

### Retain known antenna paths when a Code 5 transmitter is missing an OCM state

* The flight view now computes bounds separately for sources above the local horizon, on the front of the mounted port, and passing its centre-frequency threshold at the nominal arrival pose. Each bound retains the determinate outcomes for the declared enabled transmitters. Missing inventory or a stage where every active source is unresolved leaves the corresponding bounds unavailable. An explicitly empty active inventory yields zero.
* Removing one of five transmitter positions from the 60 s diagnostic OCM epoch leaves four known threshold passes and one unresolved source. The Earth view can draw the four modeled paths while withholding the missing satellite, IQ reception count, and navigation fix. Additional controls exercise disabled sources, zero response, unknown orientation and missing threshold calibration.
* These counts and bounds are derived from the diagnostic antenna and orbit inputs. They add no fitted nuisance parameter. The repository's unpaired hardware recording cannot establish an airborne four-satellite tracking count or navigation accuracy.

### Screen four Code 5 pseudorange branches with a referenced antenna height difference

* A hardware latch can supply an independent antenna height difference to a uniquely identified surveyed reference in the same vertical datum. The receiver preserves both source intervals and derives the antenna interval with outward rounding. The Earth height profile projects the reference bounds onto the local vertical ruler. An unavailable geoid leaves the WGS84 portion of the profile usable.
* The four-range diagnostic exercises a surveyed EGM2008 interval of 28–30 m and a differential interval of 12–14 m. The resulting 40–44 m constraint selects one of the two positive-distance branches. Tests also cover missing or ambiguous references, incompatible datums, phase-centre or tick mismatches, and incomplete bounds.
* The recorded IQ has no paired airborne height measurement. The optional constraint screens branches and supplies no independent validation of the UAV’s navigation accuracy. No nuisance parameter was fitted.

### Show the first four distinct Code 5 arrivals on a fixed-dwell ADC

* The native fixed-dwell receiver and the 3D replay retain the first verified packet of each distinct fleet up through the fourth identity. The flight view labels the corresponding arrival rays in reception order. The IQ timeline marks the original packets on its stored-sample axis.
* The span uses the rounded first and fourth PSS sample indices within a capture segment, or the original stream indices across segments. Tests cover repeated identities, known loss, missing anchors and indices beyond JavaScript's safe integer range. The repository recording yielded ten packets from fleet 31848 and no four-fleet interval.
* The span describes acquisition at the nominal sample rate. Receiver retune latency, simultaneous tracking and in-flight accuracy require independent evidence. The scan adds no nuisance parameter. The pilot symbol-period fit retains its nuisance classification.

### Compare the observed flight window with the navigation position ellipsoid

* The live 3D flight displays the joint pseudorange fix's position ellipsoid at the sampled epoch, alongside the inertial estimator's separate position covariance. The Earth inset and IQ replay can mark the intersection of the navigation ellipsoid with the ray from the fix towards its matched reference antenna.
* In the four-range diagnostic the reference antenna was 6.347 m from the solution. The ellipsoid radius in that direction was 5.473 m, giving a normalized distance of 1.160. A solve using the full covariance matrix independently checked the principal-axis calculation. Coincident points have zero normalized distance and no radial direction.
* The airborne summary counts assessed windows through the playhead and how many matched references fell inside or on the navigation ellipsoid. An unpaired reference, ambiguous fix or missing usable principal axes supplies no containment result. This comparison uses the navigation covariance only. The recorded reference IQ supplies no independently validated airborne error or statistical coverage. No nuisance parameter was fitted.

### Attribute in-band receiver locks to individual aircraft antenna ports

* The receiver log accepts a sourced physical input on each channel at each hardware latch. The browser labels the corresponding Code 5 broadcasts on the same Earth and shows bounds for distinct in-band identities per port. An unassigned channel supplies no confirmed identity for a particular port. A switch at a later latch has no effect on an earlier one.
* A diagnostic five-fleet latch split three and two produced exact port counts of three and two. Removing one switch readback from a four-and-one arrangement left three to four on the first port. The tests also check duplicate signals, missing RF calibration, partial inventories and sequential polling.
* Combining independently corrected ranges from different or partly known inputs requires a common documented phase centre. The original IQ does not establish the physical wiring, a four-range position or flight accuracy. No nuisance parameter was fitted.

### Keep flight replay at the observation epoch and identify continuous four-satellite locks

* The live UAV view clears reception rays between acquisition windows. Its globe inset retains the last sampled epoch and can reopen those packets at the current playhead. The dedicated fix view uses the modeled path at each received PSS. The receiver waveform caption identifies the originating flight window.
* The hardware latch report derives an inclusive interval shared by at least four distinct verified fleets from the recorded starts of uninterrupted tracking. Blue-green rings mark participating broadcasts at their decoded positions on Earth. Coverage requires a documented common latch. Duplicate tracking channels for one fleet cannot supply another identity, and equal endpoints can establish a zero elapsed tick difference.
* This interval concerns receiver tracking only. The reference IQ supplies no matching hardware log, calibrated interval in seconds, continuous band assignment or in-flight navigation accuracy. No nuisance parameter was fitted.

### Inspect decoded Code 5 arrivals on the flying globe when ranging is unavailable

* Each verified packet in the active ADC reception policy can open its original waveform and spectrum, including arrivals without a usable range. The event is bound to the IQ and metadata digests, the verified allocation and the file sample containing the PSS. Repeated payloads at different samples retain separate events. Modeled rays require a matching message epoch and an unambiguous simulator orbit association.
* The existing flight settings can withhold the diagnostic delay uncertainty from the receiver while retaining the configured transmitter perturbations. On the same input trajectory the IQ bytes are identical. Checked the five-fleet diagnostic window with the uncertainty absent, no accepted ranges and no UAV fix. Receiver position, real-flight precision and hardware timing calibration remain unavailable for the reference capture. No new nuisance parameter is fitted.

### Pair decoded PSS arrivals with a recorded airborne receiver counter

* The hardware log accepts an optional one-tick-per-complex-sample calibration bounded by two counter/sample correspondences, bound to the exact IQ and SigMF file digests. A per-allocation PSS tick and ADC channel select the matching original stream sample, fleet and verified payload. The native flight command and the browser use the same matching function. The globe labels corroborated arrivals, and the matching link opens the corresponding ADC waveform.
* A diagnostic integration fixture copied the same recorded voltage to two ADC lanes. The exact lane and sample yielded one match for fleet 31848. Moving the logged peak by one tick, removing its sample origin, changing either file digest, or presenting the same addressed event twice withheld the match. Counter arithmetic covers the unsigned 64-bit range. A separate four-identity control covers coincident and distinct arrival ticks.
* The flight globe and replay show the first-to-last measured ranging-peak interval for the active single-ADC reception policy. The native burst report retains the exact tick difference and leaves it null for fewer than two ranged fleets.
* The reference IQ still has no receiver clock calibration, calibrated transmit time or independent UAV position. An arrival span is published in counter ticks only when at least two distinct fleets have corroborated events. This check alone supplies no pseudorange, simultaneous lock count or position. No new nuisance parameter is fitted.

### Check the consistency of the joint H3-initialized Code 5 solution

* The live flight, IQ replay and hardware latch reports use the signed post-fit pseudorange residual from the same propagation and receiver-clock model used to solve the position. Selecting a received ray on the globe exposes that satellite's residual. The receiver lists the sum of squared residuals weighted by the declared range variances and its degrees of freedom.
* A receiver may supply a documented upper bound for the current hardware tick and positive residual degrees of freedom. An exceeded or unusable bound withholds the fix and its covariance. An exact four-range fix has no redundant range check. Logs without a bound retain their previous position decision and explicitly show the missing check. There is no default acceptance threshold.
* In the diagnostic five-range hardware-format replay, adding 100 m to one input raised the weighted sum from 0.362 to 1099.863 with one degree of freedom. The test-only bound rejected the altered solution. The original single-fleet recording still lacks independent ranges and airborne ground truth. No new nuisance parameter is fitted.

### Evaluate each Code 5 ray against the airborne antenna's local horizon

* At each simulated PSS arrival the generator projects the rotated emission direction onto the WGS84 tangent plane at the receiving phase centre. The single-ADC waveform, nominal sky count, uncertain-pose count bounds and globe sightline use the same positive-elevation test. The pursuit view draws the selected ray's elevation angle and reports its clockwise bearing from geographic north. The ENU frame also supports elevated origins and either geographic pole.
* An equatorial diagnostic placed the phase centre 0.4° east of the launch meridian. The eastward source at +0.08° local elevation produced a decoded Code 5 packet and one range. For the westward source at −0.08° the ADC contained only zeros and yielded no packet. The antenna faced the source in both tests. The launch-plane test gave the opposite decision for each ray. Independent position-offset controls exercised both endpoints of an uncertain zero-to-one count.
* Imported telemetry and same-epoch OCM states now expose the derived local bearing alongside the existing elevation. A vertical sightline or receiver at a geographic pole has no usable bearing, while the elevation remains available. The reference hardware IQ still lacks an airborne phase centre to verify these angles. The simulation uses an angular horizon mask with no terrain or atmospheric refraction model. No new nuisance parameter is fitted.

### Align OCM, H3 and receiver time at nanosecond resolution

* The orbit-case builder and the browser now compute elapsed TAI nanoseconds from the archived UTC labels using the DELTA_AT transitions bundled with `stkcraft-time` 0.2.1. At 250 MS/s a 4 ns change moves the continuous virtual ADC latch by one sample. The flight view shows the derived interval and latch. An emission between samples has no exact continuous latch, so the gate, coordinate and rank are unavailable for that epoch. The next valid gate can still be received.
* A clock-only diagnostic moved a Code 5 broadcast by 1 ns. Five independently decoded packets from one generated ADC file retained the new GPS epoch and supplied five ranges to the H3-initialized position solve. A four-range receiver-log test accepted equivalent fractional UTC spellings and rejected a 1 ns mismatch. Tests crossed the December 2016 positive leap second, rejected a shifted gate on replay and compared every browser transition with the bundled Rust kernel. Regenerating the bundled OCM case and its reference voltage tape reproduced both files byte for byte.
* Equivalent UTC spellings use the same diagnostic ranging noise draw. The flight epoch field `ocm_elapsed_ns` is a derived TAI interval in nanoseconds, serialized as a decimal string. The continuous latch is a derived complex-sample index. The Code 5 burst format has its own declared clock origin. These changes introduce no fitted nuisance parameter. The reference hardware IQ still contains one distinct decoded fleet and lacks four calibrated ranges and an independent airborne position for validating accuracy.

### Use one antenna displacement for signals arriving together

* For each nominal receive event the FEM link count now evaluates all rays over a shared ENU position ellipsoid and a shared attitude-error domain. The separate whole-window comparison applies one displacement in metres and one rotation to all arrivals. The flight globe's geometry details report those conditional count bounds. Selecting a packet in pursuit view draws its fixed-attitude translation ellipsoid at the modeled receive phase centre and shows its three ENU semiaxes in metres.
* A diagnostic four-source test evaluates the FEM port directly at opposing and nominal displacements. Two sources always pass. For two simultaneous marginal rays the shared position allows at most one more. Moving one marginal arrival to a distinct time gives a conservative two-to-four range with unspecified cross-time errors, and two-to-three under the fixed-displacement and fixed-attitude condition. Removing a required position semiaxis leaves the count bounds unavailable.
* The bounds and ellipsoid axes are derived simulation outputs. They describe the model's centre-frequency power threshold at nominal arrival times. A physical tracking count, a flight-measured error correlation, and a real probability of decoding four satellites remain unavailable. No nuisance parameter was fitted.

### Initialize Code 5 navigation from a verified packet before selecting ranges

* The receiver can use the H3 beam centre of a decoded packet even when only the other four fleets supply ranges. The selected packet is bound to the same receiver clock, latch, UTC and decoded state time. The globe identifies its fleet and whether the packet also contributed a range. Decoded centres remain visible when the solve has no usable ranges.
* In the receiver-format diagnostic, withholding the first fleet's range left four independent ranges, rank four and two positive-distance solutions. Applying the fixture's independent ellipsoidal height interval selected one solution. Using the first fleet's centre left the position and covariance identical to using the first ranged fleet's centre. Withholding the delay uncertainty from a five-fleet diagnostic IQ file retained all five decoded H3 packets and yielded zero usable ranges and no receiver position.
* The H3 resolution, a physical antenna position for the reference recording, and real flight accuracy remain unavailable. No new nuisance parameter is fitted.

### Measure airborne Code 5 positioning over the flown observation windows

* The live 3D flight now counts verified airborne captures, windows with at least four distinct ranged fleets and unique rank-four fixes through the playback time. Pending windows, the ground start and future captures cannot count as airborne reception. At each scored window close the 3D view connects the H3 numerical start and the joint fix to the same modeled antenna at their actual separations in metres.
* At 60 s the flying antenna was 20.01 m from the H3 start and 2.60 m from its five-range solution. At 120 s the corresponding distances were 77.04 m and 5.11 m. The equal-window three-dimensional RMS over those two epochs was 56.28 m and 4.05 m respectively. Four calibrated ranges at 180 s and 240 s each retained two branches and supplied no point or RMS sample.
* Replaying all eleven default OCM epochs reproduced the prior IQ SHA-512 at every epoch. The initial window was on the ground. Of the ten airborne windows four yielded at least four independent ranges and two produced unique fixes. This is discrete capture coverage; the time between captures has no measured availability.
* Paired scores require the same IQ digest, original metadata digest, transmission epoch and simulated antenna coordinates as the reception being scored. A missing reference preserves a valid receiver solution but supplies no paired error. The reference recording lacks a four-range airborne fix or trajectory reference. Window counts and distances are derived diagnostic results. No additional nuisance parameter is fitted.

### Compare the H3 start and the joint navigation fix against one flight record

* On the same 3D Earth, a matched receiver and flight log can now display the H3 search start, the solved antenna position and the recorded phase centre in one metric inset. The two distances use the same reference, clock tick and documented terrestrial frame. They are derived in metres after the solve. A missing H3 start leaves its comparison empty. Missing frame or antenna identity prevents both comparisons.
* In the four-range diagnostic, the distances were 20.01 m for the H3 start and 6.35 m for the solution selected by the independent height interval. At the same modeled antenna, the horizontal separations were 8.40 m and 5.54 m, and the signed local-up differences were −18.16 m and −3.09 m. A control placing the test reference at the decoded H3 centre reversed the ordering of 3D distances without changing the solution. Four ranges without the height interval retained two branches. No physical flight accuracy, absolute H3 footprint or new fitted parameter was established.

### Distinguish simultaneous tracking, packet reception and voltage overlap

* Each documented hardware latch now reports verified distinct fleet identities, count bounds and whether the calibrated in-band evidence establishes four tracked fleets. Removing the fifth channel row from the complete five-slot diagnostic roster gave a bound of 4–5. Removing RF evidence for one of the remaining four widened the band result to 3–5. The exact count in both cases stayed null. Hardware time or inventory conflicts prevent unsupported bounds.
* The single-port diagnostic counts the nonzero complex voltages contributed by its individual modeled paths at each sample before ADC rounding. Across the eleven archived default flight windows the largest sample overlap was three sources. At 60 s five independently decoded packets yielded five ranges, while at most two paths overlapped and no sample contained four contributions. The globe shows the first maximum and identifies the contributing modeled paths. Individual waveforms and a separate sample-by-sample control checked the count.
* The reference hardware IQ has no per-source voltage history, synchronized four-range fix or hardware lock snapshot. The new count bounds and sample indices are derived. Physical RF calibration and flight accuracy remain unavailable. The existing pilot interval is fitted nuisance.

### Compare a received navigation fix with the same airborne antenna in 3D

* The receiver view compares a unique fix with a flight phase-centre sample joined by the receiver, clock and latch, with compatible UTC, the same declared antenna phase-centre identifier and a common terrestrial frame. A Code 5 log can cite the source establishing ITRF2000 for its decoded states. The comparison runs after the solve. The metric inset draws the two positions and both available 1σ ellipsoids. Telemetry with no associated orbit still displays its recorded UTC.
* The original four-range diagnostic reproduces a 6.35 m separation from the modeled antenna, including 5.54 m horizontally and −3.09 m along local up. The H3 search centre is 20.01 m from the modeled antenna. The three points now appear at the same local scale. These signed and unsigned distances and the diagnostic antenna coordinates are derived. The receiver and the trajectory supply their own uncertainties. No new nuisance parameters were fitted.
* Removing frame evidence, changing the clock or phase centre, losing the reference position, or retaining both four-range branches leaves the paired difference unavailable. The hardware recording still has one decoded fleet, no calibrated four-range fix, and no independent aircraft trajectory. Flight accuracy and the cross-covariance of real flight and navigation errors remain unverified.

### Show the aircraft and onboard navigation histories at their own times

* The live flight view draws the modeled body trajectory and the onboard estimate from its first airborne correction. At each receiver update the previous segment ends at the pre-update estimate and the next starts at the post-update estimate. Both histories stop at the current playback time. The globe now draws the aircraft at display time when a capture closes, while the packet inset retains its observation epoch. The body and estimator separation in metres is a derived diagnostic against the virtual aircraft.
* Changing only the antenna attitude uncertainty re-evaluates the gain threshold for each modeled arrival using the existing flight and verified IQ. The current clock, completed captures, navigation solutions and active acquisition are retained. Changes to flight dynamics or the ranging experiment still start a new run. Local and globe views draw the same available trajectory segments in their respective display units.
* In the default 250 MS/s flight, five decoded ranges at 60 s led to an onboard position correction of 0.503 m. During the 11.959 ms observation-to-close interval the modeled body moved 0.00673 m and its position was continuous at the update. At 120 s the corresponding correction was 1.277 m and the body moved 0.02191 m during acquisition. Missing ranges or ambiguous solutions leave the aircraft pseudorange fix empty. These are virtual flight results. The modeled flight path, dead-reckoning accuracy and size of corrections on a physical aircraft remain unverified. No new nuisance parameter is fitted.

### Compare the four-range Code 5 fix with its flight model and accept EGM2008 height bounds

* The bundled four-range diagnostic compares both positions with the moving, modeled antenna at the lock epoch. The H3 beam centre was 20.01 m from that reference. With the scenario's independent ellipsoidal height bound, the selected four-range solution was 6.35 m from it. This comparison runs after localization and requires the exact diagnostic receiver file and orbit archive. It supplies no coordinates or ranges to the solve.
* Receiver-log snapshots may document an independent WGS84 ellipsoidal or EGM2008 orthometric antenna height interval. The browser evaluates the local geoid at every candidate and at the converged solution. The 3D height profile draws the submitted interval in its own datum for a unique fix. The two diagnostic roots had local geoid offsets of −27.026 m and −24.823 m, independently checked with PROJ. Tests selected each root and checked ambiguous, inconsistent, stale-clock and missing-grid cases.
* Four calibrated ranges still gave two positive-distance solutions without independent height evidence in this scenario. Input height bounds do not change the local range-only covariance. The hardware 250 MS/s file still yields ten verified records for one fleet and no calibrated pseudoranges or position. Independent hardware flight accuracy and local geoid model uncertainty remain unavailable. No new nuisance parameters were fitted. The existing IQ pilot interval is fitted nuisance.

### Bound the airborne receive count at each modeled arrival

* The Code 5 sky view now bounds the centre-frequency gate using the deformed FEM port and position uncertainty at each nominal PSS arrival. Equal-time paths share a pose. At different times the main result allows separate bounded errors. A second, explicitly conditional interval uses one east–north–up rotation error throughout the window. Missing event inputs leave aggregate counts null and identify affected paths.
* At 60 s, five enabled sources in the virtual flight passed the nominal gate. With a specified 5° error the eventwise enclosure was 3–5. Imposing a single rotation gave 4–5. Independent FEM evaluations exercised the five-source count and each lower endpoint in its stated event domain. Equal-range symmetric test rays and unequal-range controls separately checked the grouping rule. At 240 s, three paths passed the nominal centre-frequency threshold, while the IQ receiver decoded four independent ranges and the position remained ambiguous. The 3D port view selects the bracket and direction pattern at the inspected packet's arrival.
* The envelopes are pre-ADC sensitivity calculations at fixed nominal reception times. Cross-time attitude error rates, flight hardware calibration, lock probability and real airborne position accuracy remain unknown. The envelopes add no fitted parameters. The existing IQ pilot interval is fitted nuisance.

### Evaluate the virtual mounted antenna at the arrival of each Code 5 packet

* The v12 source evaluates the FEM port direction, front-face test and gain at each PSS arrival. The receive-time derivative of the rotating-Earth path drives both carrier frequency and envelope stretch. An independent inertial-coordinate finite difference checks the derivative. A prescribed rotating-aperture test checks whether a single transmitter crossing the face plane actually produces decodable IQ.
* At 60 s in the closed-loop test flight, 861,200 of 2,989,800 complex samples changed relative to v11. The five measured PSS indices agreed. Independent fixed dwells decoded four identities with two admissible position branches. Whole-window reception decoded five and gave a unique position 2.60 m from the simulated antenna. Each comparison uses one virtual capture and its declared clock and timing uncertainty.
* The pursuit scene draws the receive-event port normal and the inspector reports the incidence angle and range rate of the selected packet. The response and rate remain constant during that short burst. Real installation gain, clock and switch latency, airframe scattering and flight positioning accuracy remain unavailable. The fitted pilot interval is a nuisance parameter.

### Generate Code 5 PSS timing and carrier phase at the moving FEM antenna

* The v11 virtual ADC uses the individual light time to the simulated moving phase centre. At the default 60 s epoch, 1,532,014 of 2,989,800 complex samples differed from v10. All five decoded PSS indices agreed between the files, yielding the same 2.60 m diagnostic position error. Integer receiver-clock translation was checked directly on overlapping IQ bytes. The older formats retain their declared replay model.
* In a prescribed-trajectory timing-boundary test, the flight geometry and timing jitter were held constant while an explicit virtual clock put the compared arrivals on opposite sides of a sample boundary. The target PSS was decoded at tick 1,848,400 for the moving antenna and 1,848,401 for the fixed control. The measured change in initial carrier phase agreed with the geometric path change to within 0.001 radian. Five decoded fleets supplied individual ranges. Both capture policies withheld the common-epoch fix when the whole-window snapshot condition failed.
* The globe and packet inspector distinguish the modeled PSS path, the measured arrival and the per-packet diagnostic schedule difference. Missing trajectory coverage prevents an affected waveform. Reimport without the source's private timing reference leaves the per-packet comparison unknown. Burst gain and range rate remain epoch-sampled, atmospheric and physical aircraft calibration remain unavailable, and the fitted pilot interval is a nuisance parameter.

### Check four-range branches and compare received PSS distances with the moving antenna

* The four-range receiver now retries the sole height-admissible range solution when iteration from the decoded H3 centre reaches the excluded branch. The same four verified diagnostic Code 5 observations exercised the near and far mathematical solutions, both together, and neither. The 3D views show the positive-distance and height-admissible counts. Missing independent height evidence leaves the second count unknown.
* The pursuit view draws the signed difference along the selected ray at its actual length. The flight ray inspector subtracts the source's virtual clock from the measured PSS pseudorange and compares it with the independently integrated FEM phase-centre path. The scoring reference must match the IQ bytes, metadata bytes and epoch. Packet matches require both the allocation and the measured peak. At 60 s, fleet 1 gave a corrected PSS distance of 2,216,516.717 m and a moving-path residual of −0.489 m. These are simulation diagnostics. The waveform uses the fixed-endpoint timing model. Physical clock calibration, moving-aircraft hardware timing and positioning accuracy are still unavailable. The pilot interval fit remains a nuisance parameter.

### Account for Earth rotation in airborne Code 5 IQ and navigation

* The v10 single-antenna emitter derives PSS delays and the propagation phase from one-way vacuum flight time in a rotating WGS 84 frame. The receiver uses the decoded Code 5 emission positions, independently detected PSS times and the declared timing model. A joint position and clock fit uses the implicit range gradient. The four-range branch test retains the unknown clock. Earlier captures replay under their recorded model.
* At the 60 s dynamic epoch five fleets gave a 2.60 m error against the simulated phase centre. Disabling rotation only in the solver gave 5.85 m on the very same IQ. H3 seed separation was 20.01 m. Each four-fleet subset retained two branches. The two waveforms differed at 1,532,127 of 2,989,800 complex ADC samples. The previous v9 file independently replayed with its original 2.37 m error. File and stdin replay of the hardware reference retained one fleet, zero calibrated ranges and no position.
* The 3D inspector joins the selected emission to the independently integrated moving antenna for a vacuum flight-time comparison. The controller now applies each eligible observation after the complete window in flight time, including the virtual receive clock offset. Endpoints outside the trajectory are unavailable. The IQ timing model holds the phase centre fixed for the short window. Physical flight timing, antenna calibration, atmospheric delays and accuracy remain unverified. The fitted pilot interval is a nuisance parameter.

### Reacquire individual Code 5 packets in disjoint single-ADC dwells

* The 3D flight inspector and recording view compare a predetermined dwell
  schedule with retrospective peak-based gates. In fixed mode the native and
  Wasm receivers make one forward pass over the ADC bytes. Each dwell
  decodes its own Code 5 and supplies its own measured peak to the
  declared ranging model. Only the retrospective comparison reuses a
  full-window range after matching fleet, allocation digest and rounded tick. No gate crosses
  a SigMF capture segment. Unanchored segments provide no elapsed time across
  their boundary. The original 50 ms capture yielded the same ten packets
  from fleet 31848 across 38 predetermined dwells and ten peak-based
  dwells, with no calibrated receiver position.
* A fixed-dwell flight replay feeds only its independently decoded ranges
  into the normal H3-initialized flight solver. Missing or ambiguous
  observations leave the controller on inertial propagation. Reopening its
  saved acquisition on the same Earth reproduces that reception policy.
  The fixed-dwell run completed all eleven OCM epochs without a unique
  satellite fix. The local 3D positioning camera shows the H3 search seed
  and simulated phase centre even when the joint solve has two branches.
  A receiver regression shifts the virtual clock origin by one quarter dwell
  for all transmitters at 60 s. Five packets then provide a unique fix directly
  from that forward stream. The source clock shift is diagnostic and the
  default flight retains its original timing.
  Forward-only stdin, disk, and browser acquisition of the reference recording
  agreed on the dwell hashes and verified packets. Physical receiver timing
  and positioning accuracy remain unavailable.
* At 60 s fixed 334400-sample dwells recovered four distinct simulated
  fleets and two admissible positions. Peak-based dwells recovered all five
  and a unique position. The measured peak spacing corresponds to 5.618636 ms.
  The virtual phase centre moved 3.111 mm over this span. The display uses
  the integrated airframe and FEM mount and the explicit virtual clock bias.
  Physical retuning time, airborne tracking count, multi-epoch motion
  corrections and actual navigation accuracy remain unavailable. Pilot
  interval is fitted nuisance. Gate scheduling supplies no physical clock fit.

### Apply the moving antenna's FEM response across the Code 5 waveform

* Each simulated satellite's received harmonics now use the mounted TE₁₀
  aperture field at their individual Doppler-shifted RFs. This changes the
  generated ADC bytes across the PSS, SSS, data and pilot symbols. The
  3D ray inspector displays the modeled voltage curve together with the
  measured antenna-port spectrum. Earlier captures retain their original
  replay semantics. Cochannel spectra and pilot timing fits supply no
  independent measurement of the installed antenna pattern.
* Checked both velocity signs against the analytic ideal rectangular aperture,
  the boresight normalization, both mode cutoffs, the ADC frequency limits
  and the cyclic prefixes. The eleven OCM epochs were run with the new
  waveforms. At 60 s the v9 model changed 762,272 of 2,989,800 complex ADC
  samples compared with v8 at identical settings. Replaying the v8 bytes
  reproduced its original ranges and navigation. Five fleets yielded a
  2.37 m simulated position error. Removing the H3 search seed changed
  that solution by less than a micrometre. The Earth view checks all five
  four-fleet subsets of this window. Each retained two position branches.
  At 180 s and 240 s the four-fleet geometry retained two position branches.
  Pilot symbol interval remains fitted nuisance. The physical airborne
  receive count and positioning accuracy still lack flight measurements.

### Keep the airborne Code 5 channel inside the requested RF band

* New v8 diagnostic captures require their entire nominal 250 MHz window to
  fit within 10.7–12.7 GHz. The bundled simulation uses its midpoint,
  11.700 GHz, giving a derived interval of 11.575–11.825 GHz. Earlier v6
  and v7 files retain their original decoding and ranging. They supply no
  declared RF-axis convention. The reference sidecar reports a centre
  frequency, but calibrated physical tuning and transmitted occupied
  bandwidth remain unavailable.
* The 3D packet inspector and imported recording view show a two-sided power
  spectrum measured directly on the selected ADC. A partial window yields
  null. The original recording and four-lane test recording were checked
  against direct Fourier sums on the underlying ci16 file bytes. Native and
  WebAssembly playback of the original ten records agreed on all 10240
  density values. The reference
  recording's complete waterfall remained byte-identical. Pilot timing remains
  fitted nuisance. No spectral ordinate enters the navigation solver.
* The eleven OCM epochs were replayed at the new centre. At 60 s five
  independently decoded virtual fleets gave a 2.37 m error against the
  simulated phase centre. At 180 s four fleets supported two position
  branches. Physical airborne reception count and accuracy remain unavailable.

### Wideband motion in the airborne Code 5 capture

* The diagnostic transmitter applies the signed range rate between each
  archived OCM satellite and the simulated antenna to carrier phase and OFDM
  symbol duration before summing voltages at one 250 MS/s ADC. Version 7
  declares the envelope model. Version 6 captures retain their original
  replay semantics. Tests checked baseband tones at −117 MHz and +117 MHz and compared
  the blind pilot fits for an isolated approaching and receding emitter with
  their respective predicted symbol intervals to within 0.1 ppm.
* The flight displays the modeled symbol interval and the independent pilot
  fit on the selected 3D reception ray. The fitted interval offset in ppm is
  a nuisance parameter that includes timing and interference. Unavailable
  tracking yields null. The joint position solver receives the decoded states
  and measured arrivals. Its geometry details compare the H3 centre and joint
  solution with the same simulated phase centre and show the four-fleet check.
* Replayed all eleven archived model epochs. The five decoded fleets at
  60 s gave a 2.37 m 3D error against the simulated antenna, with the H3
  search centre 20.01 m away. At 0 s those distances were 2.21 m and 0.24 m
  respectively. Four decoded fleets at 180 s and 240 s supported multiple
  position branches and yielded no fix. The reference hardware recording
  still supplies one fleet and lacks calibrated multi-satellite arrival times.
  Neither physical positioning accuracy nor a flight-tested antenna pattern
  is available. The diagnostic propagation assumes a constant range rate
  within each packet.

### Trace each airborne range to the received samples

* Selecting a reception direction in the flying 3D scene or a measured range
  in the channel table displays the superposed single-ADC I/Q at that packet.
  The same scene marks the selected ray and retains the joint navigation fix.
  The file digest, allocation digest, fleet, decoded state epoch and detected
  PSS tick bind the measurement to its source. The flight distinguishes the
  containing file sample from the nearest virtual receive tick used for ranging.
  Selecting a packet pauses the current flight time. Seeking before the first
  closed window clears the old waveform, ranges, height and position.
* The Rust native and WebAssembly paths preserve the containing sample's
  storage index and, when the segment supplies an explicit SigMF global index,
  its original stream index. Checks cover four interleaved lanes, integer
  indices above 2⁵³, absent segment anchors, overflow and the original capture.
  The real recording supplies one distinct fleet and no original stream
  index, calibrated arrival UTC or independent pseudorange. The physical
  receive clock and RF accuracy remain unknown. Per-slot BPSK phase remains
  a fitted nuisance parameter.

### H3 initialization and uncertainty of the airborne navigator

* The flight receiver checks each H3 search vector against the same verified
  allocation as the satellite state and arrival. The 3D view distinguishes
  the beam centre, antenna pseudorange solution and onboard body estimate.
  At 60 s in the virtual flight the beam centre is 20.01 m from the simulated
  phase centre and the five-fleet pseudorange solution is 2.37 m away. An
  independent unseeded solve agrees within 1 µm. With four ranges the same
  epoch admits two roots. The original 250 MS/s recording has one decoded
  fleet and no independent four-satellite fix.
* The simulated navigator propagates the joint ENU position/velocity
  covariance and conditions it on the unique position and its full covariance
  after acquisition closes. A rotated-axis batch least-squares check covers
  position, velocity and all cross-covariances. At 60 s, the position update
  is 0.75 m with conditional one-sigma semiaxes of 1.60, 1.28 and 0.72 m.
  Four-range ambiguities and empty windows preserve inertial propagation.
  Missing initial uncertainty leaves the joint covariance unavailable.
  The ideal inertial inputs and independent ranging errors are diagnostic
  assumptions. Hardware accuracy, beam footprint and phase-centre calibration
  remain unavailable. The fitted receive-phase term is a nuisance parameter.

### Sky coverage of the airborne Code 5 transmitters

* The default flight uses a single transmitter inventory for the waveform,
  attitude bounds and 3D rays. At 60 s, five of eleven OCM objects have
  declared emitters. All five pass the nominal link threshold and decode.
  A four-level rotation-vector subdivision bounds simultaneous threshold
  passes under any 5-degree rotation and the configured position ellipsoid
  to four through five. Independent FEM evaluations attain both endpoints.
* The Earth view reports enabled, above-horizon, front-facing, threshold,
  decoded-fleet and ranging counts. Missing inventory, geometry or IQ leaves
  the affected quantities unknown. A verified window with no ranges has rank
  zero. Hardware lock counts, reception probabilities and calibrated accuracy
  remain unavailable. The per-slot fitted BPSK phase is a nuisance parameter.

### Independent Code 5 transmissions throughout the diagnostic flight

* At each archived OCM UTC, the simulated transmitter rewrites the decoded
  CARTPV and GPS fields and re-encodes the allocation. At the source epoch
  this reproduces the original allocation digest. Fleet, ground vector,
  counter and opaque template bytes retain their diagnostic meanings.
* The receiver processes each flight window in time order. Only the
  previously decoded ranges can update the flight state used to synthesize a
  later antenna response. The timeline reports verified windows, independent
  fleets and unique fixes, including valid recordings with zero decoded fleets.
  The default virtual run recovered 5, 5, 5, 4, 4, 2, 2, 1, 0, 0 and 0
  distinct fleets in chronological order. The two airborne five-fleet
  windows updated guidance. Each four-range epoch admitted two positions.
  Ambiguous epochs report the weighted local position/clock directions and
  their modeled one-sigma scales, with a null global position covariance.
* The eleven printed orbit epochs have no interpolated satellite states.
  Waveforms between windows, absolute RF, hardware lock counts, real flight
  performance and satellite beam footprints remain unavailable. The fitted
  BPSK phase has no physical clock interpretation.

### Single-antenna Code 5 observations drive flight guidance

* The main flying simulator steers from the moving antenna's decoded ECEF states
  and per-packet measured arrivals. The five independently checked allocations
  in the airborne diagnostic window yield a rank-four position and clock.
  Control applies the antenna lever arm and propagates the simulated onboard
  inertial displacement to the end of acquisition before correcting position.
  Changing receiver or flight inputs cancels the prior decode.
* Unknown emission epochs coast without a Starlink position or reception count.
  Each diagnostic transmission window assumes frozen geometry.
  Aircraft telemetry, calibrated flight accuracy, and hardware lock counts
  remain unavailable. The per-slot BPSK phase is fitted nuisance, including
  when used to recover a CRC-valid first header from non-pilot resources.
* The globe, timeline and replay use the same flight, packet states, H3
  search origin and hashed IQ. The explicitly channelized comparison keeps
  its original identification and timing assumptions.

### Five distinct Code 5 emissions at one simulated airborne ADC

* At the source allocation epoch the transmitter modulates the verified H1
  and codewords per object. PSS, SSS, PN15, edge pilots, cyclic prefix and
  reverse polyphase filtering generate the 250 MS/s waveform. The FEM antenna
  and frozen OCM paths act on the voltages before one ci16_le quantization.
* Native and browser receivers recover five distinct lab allocations in the
  common-transmit case. PSS arrival samples supply five pseudoranges, the
  decoded states supply ECEF geometry, and H3 initializes the rank-four solve.
  The viewer can open a generated recording, export its SigMF pair and
  replay it directly, including with the current flight's antenna response.
  The viewer scores the solved position and H3 beam centre against the
  simulator's phase centre after decoding. A four-transmitter subset on the
  same globe shows the two admissible branches in this case. Imported recordings without that
  separate reference have no score. The native geometry export defers the
  rank to the epoch solver when it contains range observations.
* The receiver checks adjacent PSS repetition lobes. A parity failure after
  a validated first header can trigger a second demodulation using a fitted
  per-slot BPSK phase. It must recover the identical header and pass the
  existing parity and directory checks. That phase is a nuisance parameter.
* The timing model freezes geometry within one diagnostic window. Payload
  resources after the first allocation are muted. Unprovided emitters,
  external interference, receiver noise, continuous simultaneous locks and
  real airborne accuracy remain unverified.

### Decoded satellite geometry and raw Code 5 evidence on the Earth view

* The globe retains every verified broadcast position at its message epoch,
  including satellites without an admitted pseudorange. Duplicate copies
  of the same allocation share a marker. The panel identifies the number
  of distinct decoded fleets and the number used for Code 5 ranging.
  Broadcast-state solutions identify their frame as ECEF. The particular
  terrestrial realization is unavailable in the decoded fields.
* The native and browser receivers fingerprint the retained H1 and full
  post-FEC codewords. With a log and a recording selected together, each
  matching occurrence opens its ADC waveform at the measured sync peak.
  Checks cover the reference allocations, missing and repeated content,
  diagnostic replay and sample indices larger than a JS safe integer.
* Equal bytes provide no clock alignment, pseudorange or additional
  independent observation. Real airborne accuracy and an improvement over
  OCM remain unmeasured. No new fitted nuisance term is introduced.
* The explicit `?view=receiver&case=four-code5` link sends the bundled
  diagnostic latch log through the normal receiver and solver. It contains
  five encoded model states, four virtual ranges and a scenario height bound.

### Continuous Code 5 decoding at the simulated airborne antenna

* During flight the waveform receiver processes the continuous 250 MS/s
  single-port history through the same resampler, synchronizer and decoder
  used for hardware files. The globe displays the verified record count.
  SigMF v5 exports can be independently decoded with Rust or the browser.
* Verified the short gate against the tail of the longer voltage sum, a
  single path against original tape bytes, and recovered message states
  against donor records. Muted paths, a missing possible contributor,
  invalid simulation metadata, wrong byte count and digest mismatch are covered.
* The epoch model freezes delay, antenna gain and frequency shift within
  the window. Shared donor messages cannot identify separate emitters.
  Simultaneous lock count, a port-based navigation fix and airborne accuracy
  remain unavailable. This transport introduces no fitted nuisance parameter.

### H3 beam references and four-range ambiguity on the flight globe

* A receiver latch can display verified H3 beam centres before any calibrated
  range is available. The globe groups identical decoded vectors by fleet
  and identifies the centre used by the solver.
* Removed the display origin from the pseudorange solve. Two four-lane
  epochs in the ideal-hemisphere case have two positive-distance branches
  with local rank four. ECEF, ENU and IQ replay withhold the position,
  clock correction and global uncertainty ellipsoid for ambiguous input.
  The flight controller accepts only a unique fix.
* The capture lacks an independent airborne reference trajectory and
  simultaneous calibrated ranges from four fleets. The change introduces
  no fitted nuisance parameters or measured accuracy claim.

### Code 5 broadcast-state geometry and H3 search reference

* The lock reader retains the satellite state from the verified allocation.
  A corrected pseudorange can bind to its exact H1/codeword digest, GPS
  message epoch and documented timing model. The shared Earth solver uses
  the decoded ECEF coordinates. A verified H3 beam centre can initialize
  iteration without contributing a range or selecting a quadratic branch.
  The viewer shows all matching H3 resolutions for a selected IQ record.
* The reference capture contains one fleet. Native and browser checks cover
  actual codewords, missing range calibration and rank loss. Diagnostic
  four- and five-range geometry checks exercise the initial iterate.
  Airborne accuracy and any improvement over OCM remain unmeasured.
  No RF frequency or additional nuisance scale is fitted.

### Single cochannel antenna port in the flying receiver

* Each virtual flight epoch sums the complex voltage contributions before
  quantizing one 250 MS/s ci16_le port. The viewer shows its I/Q trace and
  supports single-port SigMF export and replay on the same Earth. The
  navigation experiment identifies its separately channelized inputs.
* Sample-wise checks cover pre-quantization addition, isolated and mixed
  windows, muted paths, missing motion, reference mismatch and damaged
  recordings. The common tape cannot identify individual transmitters in
  that port. Its replay reports no range fix or simultaneous satellite count.
  Template gain and initial phase are nuisance parameters. Hardware receiver
  noise, actual carriers and airborne reception remain unverified.

### Synchronized subcarrier IQ in the reference waterfall

* The native receiver exposes its final FFT grid to an optional observer after
  Code 5 validation. The viewer reads 1004 complex pre-equalization symbols
  per observed slot and displays a selectable amplitude map and a per-carrier
  I/Q trace. Frame files and the reference recording have separate SHA-256 checks.
* Verified 2,745,940 symbols in nine complete frames and 35 slots of the
  truncated frame. An independent evaluation from the original samples agrees
  across all 1004 carriers in three checked slots within 0.00001 ADC count.
  Missing or corrupted data has no plotted symbols. The fitted pilot time
  scale is a nuisance parameter. Absolute receive time, absolute RF phase,
  calibrated power and simultaneous hardware lock counts remain unavailable.

### Waterfall of the 250 MS/s reference recording

* The Earth viewer opens a time-frequency plot of the full 50 ms recording.
  Its build step checks the raw file size, layout, sample rate and SHA-256.
  Every 0.1 ms row holds a two-sided Welch estimate in ADC count²/Hz.
  The cursor reads the measured cell and displays its relative time and baseband bin.
* Positive and negative test tones verify the frequency ordering and integrated
  power. An independent NumPy transform checks the original capture.
  A missing or damaged file yields an unavailable chart. Absolute RF power,
  calibrated tuning and first-sample UTC are unavailable. No nuisance
  parameters are fitted by the spectrum estimator.

### Rotating airborne antenna support

* The single-mode support responds to rotation at the deformed tip in
  prescribed turns and six-degree-of-freedom flight. Control updates split
  the load integration at their exact time. The 3D views show the mounted
  antenna and the signed effective load. Prescribed angular-rate jumps use
  an equivalent impulse and keep the inertial normal tip velocity continuous.
* Analytic rotating equilibrium, a damped rotating transient, finite
  differences of the prescribed lever and replay across an off-grid position
  correction were checked. These loads are derived virtual-case values.
  Airframe elastic feedback and installed hardware behaviour remain
  unverified. No additional nuisance parameters are fitted.

### Airborne receiver range observations on the shared Earth

* A receiver lock can carry a corrected pseudorange, one-sigma error model,
  hardware tick and documented association between a verified 15-bit identity
  and a recorded OCM object. Native and browser ingestion bind the exact OCM
  file digest, printed UTC, calibrated RF band and channel evidence. The
  browser uses the same Earth-fixed range and clock solver as the flying UAV.
* A diagnostic log generated from five virtual IQ channels reproduced the
  flight solver's position and clock to within 0.00001 m (implementation
  agreement). Four ranges in this case have two positive-distance branches.
  An independently declared diagnostic ellipsoid-height envelope resolves
  one of them. Three ranges expose observable joint directions and no point.
  The WebGL scene shows the fix, links and vertical datum, then clears the
  fix on loss of rank. Diagnostic counts remain separate from hardware counts.
* Real corrected airborne ranges, calibrated total uncertainties, time-aligned
  independent truth and flight accuracy remain unverified. No new nuisance
  parameters are fitted. Reported 1σ axes are conditional on the supplied
  independent range uncertainties.

### Continuous trail in the 3D flight view

* The trail now reaches the current physical model position on every rendered
  frame, including after a timeline seek. It previously advanced a whole line
  segment at a time. The end of the line uses the same simulated coordinates as
  the aircraft. Hardware motion and flight accuracy remain unverified. No
  measured position is filled and no nuisance parameters are fitted.

### Interleaved airborne receiver recordings

* The native and browser receivers decode every ADC lane of a sample-interleaved
  250 MS/s ci16_le SigMF file. Segment indices, missing samples and replay
  timing count groups. The dataset hash covers all stored bytes in order.
  A verified record carries its channel index. The Earth view can read the
  same sample interval on each lane from the original file.
* Verified with four distinct counters from different spans of the original
  single-channel recording interleaved as a transport test. Each lane yielded
  its expected record, and the recording yielded one distinct fleet. Tests
  cover truncated groups, file offsets beyond JS integer precision, gaps,
  exact replay bytes and unavailable positioning. Simultaneous airborne locks,
  corrected ranges and real flight accuracy remain unverified. This change
  introduces no fitted nuisance parameters.

### Motion in the airborne IQ receiver

* Preserved the three velocity components of each original ITRF2000 CARTPV
  row and verified them against the source orbits. The moving phase centre
  includes rotation and tip flexure. Its line-of-sight relative speed drives
  phase rotation in the diagnostic baseband ADC samples.
* The v3 receiver recovers a unique delay and signed frequency interval with
  unknown phase and gain. The flight colours approaching and receding links
  from the measured intervals. Tested both directions, zero shift, independent
  replay without predicted velocities, clipping, ambiguous matches and missing
  velocities. The amplitude is a dimensionless fitted nuisance. Multi-satellite
  airborne timing, oscillator drift, physical RF and flight accuracy remain
  unverified. Navigation continues to use the simultaneous code delays.
* The live readout shows the change in the controller's position estimate
  after each accepted fix. Verified a 2.37 m correction at 60 s in the named
  case with identical physical position, velocity and attitude at that instant.

### Shared transmitter clock in the flying receiver

* Virtual transmitters play a finite tape on one prescheduled clock. The
  channelized receiver measures a unique source-sample offset for each hit
  and sends its simultaneous ranges to the existing Earth-fixed solver.
  The v2 SigMF recording stores the common start and tape digest. Earlier
  v1 tagged recordings remain replayable.
* The tracking camera draws the detected signal directions from the phase
  centre at the last observation. Its time label and the globe inset refer
  to the same sample epoch as the navigation solution.
* Verified the tape against nine spans of the original 250 MS/s bytes,
  invariant transmit times under changes to flight position or receiver clock,
  IQ replay and loss of the point fix after erasing one of four received lanes.
  The scaled-template gain is a dimensionless fitted nuisance. On-air
  transmission timing, calibrated antenna gain, simultaneous hardware lock
  and flight positioning accuracy remain unavailable.

### Single-action Starlink flight

* The flight launches from takeoff and follows the moving aircraft. The Earth
  inset draws both endpoints of the last observation at its exact OCM epoch.
  The flight controller consumes the corrected navigation position and its own
  velocity propagated from the simulated accelerometer and ideal attitude.
  Rank loss preserves this propagation and leaves the current satellite fix
  and its orthometric height unavailable. The instruments remain uncalibrated.
* An optional diagnostic angular bound and the specified position ellipsoid
  enclose the number of analog model gates that can pass. Checked the nominal
  zero-width result, simultaneous perturbed poses, missing inputs, channel
  exclusion and absolute and relative link models. Actual four-satellite
  airborne lock and RF accuracy remain unverified. The bounds fit no parameters.
  The IQ receiver still fits a dimensionless template amplitude in scaled mode.

### Recorded receiver inputs and joint IQ replay

* The globe's meter-scale EGM2008 profile uses the ellipsoidal normal at the
  selected point for flight navigation, IQ replay and supplied antenna poses.
  Browser checks cover a five-channel replay, an imported phase center and
  a deficient observation with no height. The profile carries the source
  label from that epoch. Local model accuracy remains unknown.
* Flight epochs can export and re-import their 250 MS/s multi-lane SigMF IQ.
  The browser worker remeasures the gates and uses the original Earth-fixed
  solver. The files carry source and template hashes, timing and channel order.
  Receiver truth, clock bias, precomputed ranges and solved positions are omitted.
  Compared replay with the live result and checked that damaged IQ, missing
  timing, wrong ephemerides and rank-deficient geometry produce no false fix.
* The globe loads original hardware lock logs, pose samples, antenna inputs and
  OCM messages through the Rust evaluators. It shows exact-epoch geometry,
  receiver-clock matches, deduplicated band counts, supplied attitude axes and
  the position covariance ellipsoid. Tests cover a duplicate fleet on two
  channels, a genuine zero-lock snapshot in test instrumentation, nanosecond
  mismatch, incomplete RF evidence and 64-bit hardware counter preservation.
* A virtual pass models post-channelization IQ. Only the scaled model fits a
  dimensionless amplitude nuisance parameter. Field simultaneous reception,
  uplink scheduling, installed calibration and real aircraft accuracy
  remain unverified. Supplied poses and decoded satellite marks carry their
  own provenance independently of the navigation fix.

### Raw receiver input on the joint Earth

* At each virtual receiver latch, interleaved parallel ci16_le lanes share one
  sample-major buffer. The receiver matches those bytes and obtains satellite
  states from the separate same-epoch OCM input. The frontend shows all lane
  waveforms on common axes. Removing one of four pulses reduces the joint
  rank to three. Real RF channelization and simultaneous lock remain unverified.
* The shared globe decodes locally selected 250 MS/s ci16_le SigMF files with the
  same Rust receiver as the CLI. Verified allocations drive Earth-fixed marks,
  message times and raw I/Q plots. Switching back restores the flight epoch.
* The 50,000,000-byte reference produces ten records with fleet 31848. Browser
  and native results agree on all counters, GPS nanoseconds, UTC and ECEF
  components. Compared absolute PSS offsets within 0.001 sample across window
  boundaries and checked whole-file SHA-512, missing metadata, invalid file
  pairs and rejection of incomplete or damaged data.
* A raw Code 5 message provides no common receive latch or independently
  corrected range. The shared position/clock solver returns rank zero, empty
  uncertainty axes and null position on these recordings. True concurrent
  reception and aircraft height remain unavailable. RF tuning metadata and
  measured PSS timing retain separate provenance. No carrier or position was
  fitted to the recording.
* EGM2008 source blocks and the global draw mesh use a pinned manifest. If the
  draw mesh fails, verified source blocks still supply local geoid undulations
  and orthometric heights for a full-rank navigation fix.

### EGM2008 heights on the shared Earth

* Added the public-domain PROJ GeoTIFF of the global 2.5 arc-minute undulation
  grid, generated by GeographicLib from the NGA EGM2008 model. An exact-node decimation draws a true-scale
  geoid layer; globe picks and receiver heights query the full grid.
* Checked the original SHA-256 and seven reference points with PROJ 9.8.1,
  including negative undulations and near-polar coordinates. The 60 s
  five-channel example yields h = 15.80 m, N = −27.03 m and H = 42.82 m.
  Deficient position, corrupt grid and coordinate-wrap cases have tests.
* Heights are derived from the joint Earth-fixed solution and the specified
  tide-free model. Local geoid model uncertainty, surveyed ground elevation
  and airborne vertical accuracy remain unavailable. No geoid offset is fitted.

### One Earth-fixed flight and receiver simulation

* The homepage opens a WGS84 Earth and actual OCM samples. Explicitly starting
  a virtual flight connects the four-rotor rigid-body dynamics, support and
  port FEM, shared 250 MS/s receiver gates and a single weighted Earth-fixed
  position/clock solution. Full-rank airborne fixes correct the lever-arm-
  compensated onboard position. The next thrust command uses that position.
  Rank loss leaves ideal inertial propagation active. The globe, close-up and results share one time and
  one WebGL context. Changing a camera never invokes the solver.
* Checked mass and principal inertias, level hover, load response, integration
  step refinement, seeking and rotation orthogonality. Verified eleven common
  OCM epochs, ECEF/ENU covariance and suppression of deficient fixes.
* Mass, controller, loads, individually gated channels and trial RF frequency
  are virtual inputs. A free digital template scale is fitted as a nuisance.
  Actual simultaneous RF reception, timing corrections, flight accuracy,
  full-airframe flexibility and installed antenna calibration remain unverified.

### Coupled virtual antenna and synchronized receiver

* Added an opt-in transient support and TE10 port FEM to the 3D flight lab.
  Mount displacement and rotation feed per-channel delay and amplitude before
  int16 quantization. The receiver matches the gated IQ independently. An
  optional absolute link budget needs explicit EIRP, gain, loss, receiver
  sensitivity and template input power. The new close-up shows the support,
  port, normalized pattern and same-epoch accepted and rejected directions.
* Validated the beam against static and transient references, the cutoff
  against the rectangular guide solution, and free-space spreading at two
  ranges. Verified all eleven archived OCM sample times. The explicit
  12.7 GHz relative-threshold case gives five qualified channels at 60 s
  and two at 480 s. The epoch strip opens each result in a metric 3D view
  with covariance principal directions verified by reconstructing the full
  ENU matrix. Rank-deficient epochs have no receiver point or ellipsoid.
* The fitted digital template scale is a dimensionless nuisance parameter.
  Actual RF carrier, full-aircraft scattering, an independently measured
  airborne pattern and simultaneous hardware tracking remain unavailable.

### Multi-channel navigation in the 3D flight simulator

* Added an opt-in virtual multirotor flight with separate truth and navigation
  markers. Individual channels replay a real 250 MS/s ci16_le timing burst in
  a common simulated receive gate. The receiver obtains pseudoranges through
  correlation and independently solves local position and receiver clock bias.
  The Earth view uses the actual OCM positions and the modelled reception epoch.
* Checked all 11 source epochs of the selected SpaceX case, including exactly
  four and up to seven simultaneous simulated channels. Tests cover noise-free
  recovery, dropped and ambiguous pulses, partial rank and mismatched clocks.
  No receiver point is emitted for an underdetermined system.
* The virtual antenna hemisphere, time transfer, delay noise and motion inputs
  are diagnostic assumptions. Orbital states are instantaneous snapshots.
  The case supplies no independent RF calibration, spacecraft broadcast
  identification, same-flight navigation accuracy or installed antenna/airframe
  FEM validation. No free-scale nuisance parameter is fitted.

### Three-dimensional flight results

* Verified all ten spatial records from the 250 MS/s archive against the
  full decoder output. The IQ view steps through decoded satellite and
  ground ECEF vectors in metres at each message's LSK-derived UTC.
  OCM trajectories have their own timeline. The ground vector identifies
  no receiver. Aircraft attitude, position and simultaneous in-band locks
  remain unavailable for the archive. No display values are fitted.

* The Bevy Web scene shows separate OCM position samples on the WGS84
  globe, time stepping, and per-epoch phase centre, body and antenna axes
  and geometric or nominal model links where the report supplies evidence.
  The scene has no location marker for a rank-deficient navigation result.
* The local IQ report preserves validated Code 5 rows and their window
  origins. Its two OCMs supply track samples in 2026. The IQ has no
  receiver UTC, aircraft pose or simultaneous tracking observations.
  Orbit points and display glyph sizes establish no navigation accuracy.
  No nuisance parameters are fitted for display.

### Loss accounting across IQ capture segments

* Flight acquisition segments retain the declared centre frequency, original
  stream index and adjacent-segment loss count from the streaming decoder.
  Successive explicit original indices bound a loss interval even when
  capture segments between them omit their indices. Impossible indices are
  rejected before replay. No samples or clock ticks are filled in.
* Paced replay splits writes at known loss boundaries and accounts for their
  missing sample periods at the declared sample rate. Loss whose individual
  boundaries are unknown stays in the interval report. Neither mode changes
  the wire payload.
* Checked file and stream results against integer sample counts, including a
  nonzero file offset, gaps spanning retunes, zero loss and missing indices.
  The archive has no original indices, calibrated RF or receiver latch log.
  Individual gap locations, simultaneous reception and navigation accuracy
  remain unknown for it. No nuisance parameters are fitted.

### Structural FEM comparison with receiver telemetry

* The FEM driver forwards optional measured poses, receiver locks and SigMF
  recordings to the same flight evaluation. Acquisition reports identify the
  pose source used to pair their declared UTC. Pose comparisons need no OCM.
* Added model-minus-telemetry phase-centre position and velocity differences,
  distance and shortest body and antenna rotation differences. Only exact UTC
  and hardware ticks from the same receiver and clock session qualify. Each
  metric requires its own common physical frame. All differences are derived;
  there is no fitted time, position or boresight offset.
* Verified algebraic displacements, noncommuting rotations, sign-equivalent
  quaternions, small and half turns, partial frame metadata and missing ticks.
  These tests supply no airframe truth. Actual trajectory, gain, simultaneous
  reception and navigation accuracy remain unverified for the local IQ.

### Flight reports with missing telemetry

* Flight mode can decode a capture and report OCM coverage without an
  aircraft pose file. Missing pose source and kind are null. A supplied empty
  log retains its provenance. Hardware snapshots remain accessible at their
  own receiver ticks when there is no pose association.
* Verified the 250 MS/s archive through byte replay and independent decoding.
  The reference contains ten verified Code 5 allocations identifying fleet
  31848. No aircraft pose, concurrent lock count, operating carrier
  calibration or navigation accuracy is established. No nuisance parameters
  are inferred by omitting telemetry.

### Correlated position and attitude uncertainty

* Flight input accepts the ECEF-position / antenna-rotation cross covariance
  in m·rad. Computed the receiver contribution to unit-direction covariance,
  local azimuth/elevation covariance in rad² and whether its linearized unit
  ellipse fits in the nominal gain cell. Marginal contributions remain usable
  when the cross covariance is missing. A pole retains the Cartesian result.
* Checked the Jacobian against central differences of an off-axis, rotating
  test pose, and used signed cross covariance to verify opposite changes of
  pointing variance at an unchanged nominal direction. Unknown correlation,
  invalid joint covariance, missing cells and the azimuth seam have explicit
  handling. The derived contour supplies no lock probability or navigation
  accuracy. No nuisance parameters are fitted and no airframe measurements
  or calibrated pattern were added.

### Receiver hardware lock snapshots

* Added independent lock-log processing and exact receiver/clock/tick joins
  to flight epochs. Simultaneous counts require a single hardware latch, full
  channel inventory and a validated Code 5 identity for each tracking channel.
  Band-specific counts use measured RF bounds and a stated calibration source.
* Rechecked post-FEC words and retained PDU headers from all ten allocations
  in the archived IQ report. All decoded fleet 31848. Tests exercise repeated
  identities, loss, missing channels, clock mismatch and band-edge ambiguity.
  The latch histories in the tests are test fixtures. The local IQ carries no
  hardware snapshots, calibrated RF bounds or aircraft navigation truth.
  Actual simultaneous reception and navigation accuracy remain unverified
  for that recording. This path fits no nuisance parameters.

### Multi-satellite OCM coverage

* Corrected `common_epochs` to count the intersection. `any_object_epochs`
  retains the previous union statistic. Static maximum visibility is null if
  no full-set epoch exists. A verified zero at a full-set epoch is preserved.
* Matched exact UTC instants across fractional spellings, rejected conflicting
  same-object states and exposed orbit coverage without aircraft coordinates.
  A named object with no usable states makes full-set coverage unknown.
  A covariance block conflicting with another in the same OCM at the same
  instant and frame now raises an error in the receiver geometry calculation.
  In the two local OCMs, an independent count of CARTPV rows gives 10,086
  union and 10,076 intersection epochs. None overlaps the decoded 2025 IQ
  message times. These derived counts fit no nuisance parameters and cannot
  identify the aircraft, establish simultaneous reception or support a fix.

### Segmented 250 MS/s acquisition

* Native SigMF replay and reception preserve the raw I/Q layout for one
  channel. Capture segments bound the decoder state. Internal 50 ms windows
  use observed samples on either side of a boundary. The decoder reports each
  verified fleet record once, including records in a short final window.
* Verified paced byte replay against the published 50 MB reference. Moving a
  processing-window seam inside a recorded frame yielded the same 10 verified
  counters, in order. Stream and file paths independently resolved fleet 31848.
  Flight reports can decode the same recording and join explicit receiver
  UTC segment starts to equally tagged flight samples.
* Recording SHA-512 and per-window SHA-256 describe the bytes processed.
  Explicit capture indices support derived loss counts. The reference dataset
  carries a publisher-reported centre frequency without independent
  certification. Calibrated tuning, receiver UTC, clock uncertainty, actual
  simultaneous reception, UAV pose and navigation accuracy remain unavailable.
  Nominal playback pacing is a transport setting. No nuisance parameters are
  promoted to physical values by this mode.

### Moving receiver, passive replay and FEM cases

* The 250 MS/s replay command passes the original little-endian IQ bytes to
  the receiver. File and pipe decoding of the local 50 MB window yielded one
  distinct decoded fleet number, 31848. Simultaneous reception is unavailable.
* The orbit-only planner reports physical geometry at the printed OCM anchor.
  Flight mode pairs source-labelled telemetry or structural FEM output with
  exact UTC OCM states. Receiver velocity, antenna rotations and ECEF position
  covariance feed the relative range rate, directional gain and conditional
  range uncertainty. Position and attitude covariance separately project into
  the antenna-frame direction. Counts cover only the named objects loaded at that epoch.
* Viewer geometry also requires declared OCM frames and units when the
  receiver position is missing. Invalid geometry clears the H3 overlay.
* The configured downlink spans 10.7–12.7 GHz. Physical tuning, EIRP, losses,
  gain bounds and sensitivity require input. A threshold-crossing power
  interval yields an unknown link decision. No nuisance parameters are fitted
  by the flight model.
* A local GetDP driver runs supplied structural and electromagnetic cases and
  records input/product hashes. An optional deformed mesh flows between stages.
  The solver command was exercised with GetDP 3.5.0's own magnetostatic
  example. File hand-off, failure paths, coordinate rotations, missing epochs
  and conditional link decisions were tested separately. Aircraft trajectory,
  installed antenna gain, simultaneous locks and navigation accuracy remain
  unverified pending aircraft models and synchronized receiver observations.

### Capture and localization integrity

* Capture reports now carry schema v2. The native file entry point hashes the
  input bytes it decodes. Sample-slice inputs have null file identity. Missing
  frames, ground vectors, clock tracking, and unperformed geometry comparisons
  yield null values. A zero count still denotes a completed count.
* Counter intervals use the nominal 750 Hz frame grid and decoded GPS time.
  Cross-frame frequency fits require a common fleet association.
* Code 5 record publication requires the declared allocation, converged LDPC
  checks, a matching directory capacity and CRC24. Observed word diagnostics
  remain available when the record cannot be published.
* Satellite fleet, counters, ECEF states and GPS fields are decoded. Pilot
  frequency and its uncertainty are measured. H3 candidates, GPS intervals and
  WGS84 geometry are derived. The H3 cell ID and resolution are unavailable.
  The pilot time series now contains absolute integer GPS nanoseconds.
* Doppler uses the weighted local north/east design matrix. Its dimensionless
  condition number and 1σ axes are derived under the specified model. Missing
  precision or singular free-scale fits produce an unavailable result. The
  free-scale factor and fitted offset are `fitted_nuisance`. A supplied
  carrier is diagnostic, and a rank-deficient geometry yields no point.
* Signal-plan JSON reports hypothetical pseudorange rank under
  `theoretical_geometry`. The plan has zero receiver observations. A negative
  OCM position variance yields unavailable component uncertainties.
* Verified the local IQ against `data/SHA256SUMS` and replayed 10 candidates,
  9 complete frames, 38 converged Code 5 words and 10 records. Both headers
  passed CRC in each candidate. The default effective position rank is zero.
  An explicit diagnostic carrier reproduced rank one. Independent central
  differences on the decoded states checked the diagnostic condition number
  and both uncertainty axes to within 1e-6 relative error.
* The receiver coordinates, physical RF carrier, absolute arrival time and
  receiver clock remain unavailable. The raw-capture test requires the IQ
  file when run explicitly. The default suite exercises missing-input paths.


### Purpose

Draw the selected satellite's footprint as a circle on the ground, with an H3
cover sized from the footprint instead of the camera zoom.  A fixed antenna
coverage region is a circle on a sphere; it only reads as an ellipse when it
is not centred under the camera.

### Changes

* Add `h3lod::select_resolution_for_edge(target_edge_m)`: the published H3
  level whose average edge is nearest in log space, with that edge length.
* The viewer sizes footprint cells from `footprint_radius / 2`, so the cover
  no longer changes while zooming.
* Draw the footprint boundary as a geodesic circle sampled on the WGS84
  ellipsoid at zero height (`footprint_circle`).
* Status text now reports the cell level, cell edge, elevation mask, and
  footprint radius.
* Make the viewer build for `wasm32-unknown-unknown`: gate the
  socket/thread-based `ephemeris::fetch` module and its `ureq` dependency to
  native targets, enable Bevy's `web` feature (for `web-time`), point the
  Trunk rust asset at `../Cargo.toml`, and copy the git-ignored OCM/TLE files
  into the Trunk distribution.
* Bind Bevy to the existing `#bevy` canvas with `WindowPlugin::canvas` and
  `fit_canvas_to_parent`.  The previous default let winit create a second,
  hidden canvas while the full-screen `#bevy` element sat on top and consumed
  every pointer and keyboard event.  The scene rendered but could not be
  operated.
* Watch `src/`, `web/`, `Cargo.toml`, and `Trunk.toml` in `Trunk.toml`.
  Trunk's default watch path is the target's parent (`web/`), so Rust edits
  did not trigger a rebuild.
* Add `viewer/src/globe.rs`: a MapLibre-compatible OpenStreetMap raster
  basemap draped on the WGS84 globe.  Tiles form a Web-Mercator atlas; the
  sphere UVs are remapped to Mercator, and the tile zoom follows the orbit
  camera distance (z0 at >45 units, z1 >30, z2 >20, z3 >11, z4 at <=11).
  At most eight tile requests are in flight, and completed textures are cached
  by zoom.  A missing tile stays a black hole and the status reports the
  failure; no tile is fabricated.
* Rotate the Bevy UV sphere by -90 deg about X so its local +Z pole aligns
  with ECEF +Z.  Without this, the basemap pole and the WGS84 flattening were
  90 deg from the OCM/TLE frame.
* Use an unlit Earth material for the basemap (a lit globe hides half the map
  in shadow) and use the same OpenStreetMap raster source in the MapLibre GL
  JS overlay.

### Validation

* `cargo test` (native): all suites pass.  The geospatial suite (13 tests)
  includes the edge selection against h3o's published average edge lengths
  (r0 1281.3 km, r1 483.1 km, r2 182.5 km).
* WASM: Trunk 0.21.14 built a 369 MB debug wasm bundle that loaded in
  headless Chrome 158 with SwiftShader WebGL2.  `STARLINK-38122` parsed
  10,081 printed OCM epochs and the 10,580-satellite TLE catalogue propagated
  with 0 failures.  The circle, the footprint-sized H3 cover, and the new
  status text are visible in that build.
* `capture250` on the downloaded 250 MS/s IQ reproduced the published
  `candidates=10 complete=9 h1_crc=10 h2_crc=10 code5_words=38 clean=38
  converged=38 changed_bits=0 records=10`.
* The native `--shot` path was not re-run on this machine; the wasm rendering
  is the evidence for this viewer change.
* WASM input check (headless Chrome 158): a mouse drag rotated the camera and
  `N` advanced `STARLINK-38122` from 22:48:42Z to 22:49:42Z.  The DOM has one
  Bevy canvas; the decoy `#bevy` plus hidden render canvas is gone.
* WASM basemap/LOD check: at the initial camera distance the status reported
  `z=3 2048x2048, 64/64 tiles`; zooming in reached `z=4 4096x4096, 256/256
  tiles`; zooming out reached `z=0 256x256, 1/1 tiles`.  The textured globe
  put Japan north of the Philippines and the `STARLINK-38122` sub-point
  (23.48 N, 134.94 E) at the footprint centre, so the pole/longitude alignment
  is verified against the OCM frame.

### Limitations

* The circle is the elevation-mask visibility footprint, not an antenna beam,
  gain pattern, or sensor field of regard.  Starlink per-beam data is still
  not published in OCM/MANIFEST and is not invented here.
* Terrain, refraction, and ellipsoid flattening are outside the spherical
  footprint model.
* The H3 r=0 cell outlines are partly hidden by the Earth mesh (depth-buffer
  z-fighting).  This is a display-only issue; no numeric value is affected.
* The wasm bundle is 369 MB in the debug profile.  The OCM/TLE files are
  runtime data, not committed, and the wasm build requires them under
  `viewer/web/`.
* The default basemap is OpenStreetMap raster tiles, a runtime external
  provider.  Its attribution is shown in the status line and in the MapLibre
  overlay.  The OSM tile usage policy applies; this is a development viewer,
  not a bulk tile client or a production map service.
* The LOD is a whole-world Mercator atlas rebuilt per zoom level, not
  per-frustum tile culling.  z4 downloads 256 tiles and takes noticeable time
  in the debug wasm; textures are cached after a successful load.
* Web Mercator cannot represent latitudes beyond +/-85.05 deg; the polar caps
  are clamped and stretched.  The basemap is `display_only` and is not used by
  any scenario, visibility, Doppler, rank, or localization result.
* The basemap texture is web-only.  The native viewer still shows the plain
  WGS84 ellipsoid and reports `map texture: unavailable`.

## [0.0.21] - 2026-11-28

### Purpose

Make the H3 overlay a satellite footprint instead of a camera-centred cover,
and state the geometry that produces its radius.  Add mouse control and draw
the constellation as points.

### Changes

* Add `h3lod::elevation_mask_radius_m(height_m, mask_deg)`: spherical ground
  radius `psi = acos(R cos(eps) / (R + h)) - eps`, `r = R psi`, using the WGS84
  mean radius.  `mask = 0` reproduces `horizon_radius_m`.
* The viewer's H3 overlay is centred on the selected satellite's sub-satellite
  point and uses `--mask` as the minimum elevation; the resolution depends only
  on the camera zoom, and the drawn radius shrinks to fit the 4000-cell budget
  instead of coarsening the level.
* The viewer frames the camera on the selected satellite's sub-point once per
  OCM load (`focus_pending`), and no longer refocuses when stepping epochs.
* TLE satellites are one merged triangle-list mesh of small octahedra (one draw
  call for ~10.5k objects) instead of ~21k gizmo line segments.  Only the
  selected OCM satellite draws a track, and only one ~90 min revolution.
* Mouse: left/right/middle drag orbits, wheel zooms.  Keyboard controls remain.
* `--shot PATH` waits on wall-clock time (5 s) instead of a frame count, because
  the first mesh pipelines compile asynchronously.

### Scientific record

* `derived`: for `STARLINK-38122` at its first printed epoch
  (`2026-11-27T15:03:42Z`, geodetic height 476.9 km) the geometric horizon
  radius is 2391.6 km, the radius above a 25 deg elevation mask is 836.3 km,
  and above 10 deg it is 1514.4 km.  Those are spherical geometry on the WGS84
  mean radius, not measurements.
* `unavailable`: Starlink's per-beam footprint.  OCM/MANIFEST contain no antenna
  pattern, beam list, field of regard, or gain; the published material only
  states that each satellite carries 3 user downlink antennas with 8 beams of
  250 MHz each.  No beam width is invented here.
* The H3 cells are Uber H3 cells on the H3 sphere, projected to zero ellipsoid
  height for display.  The 4000-cell cap is a rendering budget, not a coverage
  claim; the status line reports both the footprint radius and the radius
  actually drawn.
* TLE remains `display_only`; it does not enter the footprint, rank, Doppler,
  or localization code.

### Validation

* `cargo test -j 1 --test geospatial`: 12 tests pass, including the mask radius
  against an independent spherical computation (2391.6 km, 836.3 km, 869.8 km
  at 500 km / 25 deg) and its validation range.
* Native Bevy build with one codegen job and `ld.lld`; `--shot` produced
  `viewer/screenshot.png` at `--mask 25` (836.3 km footprint, r=3, 631 cells).
* `cargo fmt --check` passes.

### Limitations

* The footprint is geometry only: no terrain, refraction, antenna gain, or
  sensor field of regard.  It must not be described as RF service coverage.
* WASM packaging is still unverified.
* The OCM download is still running locally; the full manifest is not part of
  this change.

## [0.0.20] - 2026-11-27

### Purpose

Separate the full-constellation display from the scientific OCM path.  TLE/SGP4
is now an explicitly `display_only` layer; the selected satellite remains on
OCM at its printed epochs.

### Changes

* Add `src/display/tle.rs` with 2LE/3LE parsing, SGP4 constants, propagation,
  and a TEME-to-Earth-fixed display rotation.
* Add `sgp4 = 2.4.0` for the display layer only.
* Add `--tle PATH_OR_URL` / `?tle=URL` to the viewer; TLE points are drawn as
  radial ticks and the selected OCM object is removed from the TLE layer.
* Document that OCM full-constellation display would require interpolation or
  a very large common-time cache, and is therefore not the default.
* Add `tests/tle_display.rs`.

### Scientific record

* Every TLE position carries `provenance = display_only`.
* TLE/SGP4 is not called by `scenario`, `simulation`, `doppler`, rank, GDOP,
  or any localization code.
* The selected OCM satellite is drawn only from OCM printed epochs; TLE is
  skipped for that object name.
* TLE TEME is rotated to Earth-fixed with the AFSPC sidereal-time expression in
  `sgp4`; no EOP/UT1, polar motion, or precession/nutation correction is
  applied.
* No TLE catalogue is bundled; the source is supplied at runtime.

### Validation

* `cargo test -j 1 --test tle_display`: 4 tests pass, including 3LE parsing,
  propagation at epoch and +10 min, and the `display_only` label.
* `cargo fmt --check` and `cargo clippy -j 1 --all-targets -- -D warnings` pass
  for the main crate.

### Limitations

* TLE is not an OCM replacement and is not used for any scientific result.
* SGP4 uses TEME and the AFSPC sidereal-time approximation; it is not a precise
  orbit product.
* The Bevy viewer still needs its first compile/link on a machine with enough
  memory; the TLE integration is source-level only until then.

## [0.0.19] - 2026-11-27

### Purpose

Add the receiver/scenario geometry, the structural 250 MS/s signal plan, the
H3 level-of-detail helper, MapLibre tile arithmetic, and the Bevy 0.20 viewer
source without embedding any mission data in a binary.

### Changes

* Add `src/scenario/`: WGS84 receiver, exact-epoch OCM geometry, matched
  covariance diagonal, theoretical pseudorange rank/GDOP, and the
  `unavailable` centimetre assessment.
* Add `src/simulation/`: published 250 MS/s capture structure and a labelled
  first-order per-frame range plan from one OCM anchor.
* Add `src/h3lod.rs`: official `h3o` LOD selection from the camera ground
  sample distance and H3 average edge length, plus bounded `grid_disk` covers.
* Add `src/maplibre.rs`: XYZ/TMS tile URL validation, subdomains, required
  attribution, and Web Mercator tile arithmetic.
* Add `starlink-scenario` and `starlink-simulate` binaries.
* Add the separate `viewer/` Bevy 0.20 crate, web MapLibre overlay, and
  low-memory Cargo configuration.
* `starlink-ephemeris fetch` now fetches one satellite by default; the full
  manifest requires an explicit `--all`.
* Load OCM and map data only at runtime; no `include_str!`/`include_bytes!`
  embeds mission data.

### Scientific record

* The 250 MS/s capture is from `2025-01-22T02:09:21.258466222Z`; the live
  `STARLINK-31848` OCM covers 2026-11-27 to 2026-12-04.  The current OCM is not
  used to reconstruct the 2025 capture.
* The simulated range sequence is `simulation_model` extrapolation over 50 ms
  from one printed OCM epoch; no OCM state is interpolated.
* No raw IQ, modulator, payload encoder, channel model, or RF front end is
  added.  Receiver feasibility remains `unavailable`.
* Centimetre localization remains `unavailable` with `min_satellites = null`.
  The theoretical four-satellite pseudorange condition is not an accuracy
  claim.
* Earth is WGS84; the display frame is Earth-fixed OCM.  No EOP/UT1, polar
  motion, precession/nutation, solar ephemeris, or inertial Earth rotation is
  applied.

### Validation

* `cargo test -j 1`: 131 library tests + 14 ephemeris + 9 geospatial + 7
  scenario + 6 simulation + 5 validation tests pass; the ignored full-capture
  test was not run.
* `cargo fmt --check` and `cargo clippy -j 1 --all-targets -- -D warnings` pass
  for the main crate.
* Parsed live `STARLINK-31848` and `STARLINK-38122` OCM files; the
  `STARLINK-38122` file has 10,081 states and 10,081 LTM covariance records.
* `starlink-simulate` produced a 37-frame structural plan at the diagnostic
  sub-satellite point; the first range equals the WGS84 ellipsoid height at
  the zenith.

### Limitations

* The Bevy viewer and WASM/Trunk packaging were **not** built on the 3.2 GiB
  development machine after it froze during a parallel Bevy compile.  The
  source is present, but its first compile is unverified; use `cargo check
  -j 1` on a machine with sufficient memory (16 GiB recommended).
* The MapLibre web overlay is the only implemented tile display.  Native tile
  texturing and vector-tile (MVT) rendering are not implemented.
* No RF link budget, antenna pattern, channel plan, or demodulation of
  simulated IQ is available.

## [0.0.18] - 2026-11-27

### Purpose

Add a separate path for the public Starlink orbit ephemerides without mixing
orbit messages into the downlink decoder.  The new code parses CCSDS OCM v3.0
text and can retrieve the files named by the public manifest.

### Changes

* Add `src/ephemeris/` with `manifest`, `fetch`, and `ocm` modules.
* Add the `starlink-ephemeris` binary with `fetch-manifest`, `manifest`,
  `fetch`, and `parse` commands.
* Extract the `STARLINK-NNNNN` token from each manifest line; do not interpret
  the other filename fields.
* Download concurrently, write through `*.txt.part`, verify the
  `CCSDS_OCM_VERS` header, and rename atomically.
* Parse header, `META`, `TRAJ`, `COV`, `MAN`, and `USER` sections; reject
  malformed syntax, non-UTC time systems, and wrong `CARTPV` component counts.
* Document the limits in `docs/EPHEMERIS.md`.

### Scientific record

* OCM numeric fields are `decoded` verbatim.  POSIX nanoseconds, ET seconds,
  and the 6x6 covariance matrix are `derived` and documented as such.
* No interpolation, propagation, frame rotation, or clock correction is
  performed.  Missing sections remain `null`/empty.
* Only `CARTPV` records receive a typed position/velocity or covariance
  matrix.  Other trajectory types retain raw values and report the typed
  fields as `unavailable`.
* The ephemeris module does not change any decode, Doppler, or localization
  default, and no fetched value is used by the existing report pipeline.

### Validation

* `cargo test --test ephemeris`: 14 tests pass.
* Parsed the live `STARLINK-38122` OCM: version 3.0, `ITRF2000`/`CARTPV`,
  10,081 states and 10,081 LTM covariance records, 3 manoeuvre sections,
  no missing `META`/`TRAJ`/`COV`/`MAN`.
* The summary and full JSON outputs parse with Python's `json` module; the
  first position and first covariance element match the message text.
* Exercised the fetcher on the live manifest (11,188 unique entries) and on
  five OCM files; header verification and resume/skip paths behaved as
  documented.

### Limitations

* Only UTC epochs are converted.  TAI/TDB/GPS messages are rejected.
* Only `CARTPV` state and covariance records are typed.  Other types are kept
  as raw numbers with `unavailable` typed fields.
* No orbit quality, covariance validity, or physical plausibility is claimed.
* Fetching all 11,188 entries is about 56 GB of plaintext; the cache is
  git-ignored.  Tests do not access the network.

## [0.0.17] - 2026-11-27

### Purpose

Enforce the project's no-fabrication rule in the code and JSON schema, not just
in prose.  A missing measurement must be `null` with a reason; a fitted model
parameter must never be named as a physical quantity.

### Changes

* Add the mandatory project rules in `AGENTS.md` and link them from both
  READMEs.
* Add a top-level `data_status` block listing decoded, measured, derived,
  fitted-nuisance, and unavailable fields, with `no_fabrication: true`.
* Add `status`, `rank`, `uncertainty.axes`, `missing_inputs`, `reason`, and
  `provenance` to `localization` and `doppler_geometry`.
* Rename the Doppler fit fields to `fitted_offset_hz` and
  `fitted_scale_hz_per_mps`, with `offset_provenance` and `scale_provenance`;
  a free-scale fit is labelled `fitted_nuisance`, never the RF carrier.
* Add `carrier_source`, `diagnostic`, `resolution_is_encoded`, and
  `coarsest_cell_is_actual` so demo and ambiguous values cannot be mistaken
  for measurements.
* Extend the `field_guide` to 133 entries and update the tests to assert the
  underdetermined/unavailable path.

### Scientific record

* No measured or decoded number changed.  The default Doppler result remains
  `status = underdetermined`, `rank = 0`, `identifiable_2d = false`,
  `fitted_scale_hz_per_mps = -44.4748965140802` (fitted nuisance),
  `fitted_offset_hz = 14659.275486713314` (fitted nuisance), residual RMS
  **4.710255815772326 Hz**.
* The localization result remains `status = unavailable`, `rank = 0`; the H3
  resolution is not encoded, and the beam centre is not the receiver.
* `data_status.unavailable` lists receiver coordinates, RF carrier, absolute
  TOA, receiver clock, beam footprint, H3 resolution, and a second
  satellite/beam.
* Decode totals are unchanged: 10/10 H1 CRC, 10/10 H2 CRC, 38/38
  zero-disagreement words, 38/38 converged, 0 changed bits, 10/10 directory
  CRCs.

### Validation

* `cargo test`: 131 library tests and 5 integration tests pass; the ignored
  full-capture test passes when run explicitly.
* `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings` pass.
* Both regenerated JSON files parse; `data_status`, `localization`, and
  `doppler_geometry` carry the required status/rank/uncertainty/missing-input
  fields.

### Limitations

* This release adds provenance and rules only.  It does not add the missing
  receiver, RF carrier, absolute TOA, beam footprint, H3 resolution, or second
  satellite; those remain explicitly unavailable.

## [0.0.16] - 2026-11-27

### Purpose

Add the Doppler/geometry solve requested after the H3 analysis, using the H3
beam centre only as the initial point.  The question is not just a point fix;
it is whether this capture observes enough ground directions to determine one.

### Changes

* Add `src/doppler.rs`: ECEF range-rate model, weighted offset/scale fit,
  nuisance projection, 2x2 Gram eigen-decomposition, 1σ axes, and an optional
  fixed carrier scale.
* Add a top-level `doppler_geometry` block to both JSON files.
* Add `capture250 --carrier-hz` for a diagnostic fixed-scale solve; the default
  leaves the carrier unknown and does not assume any RF frequency.
* Document the method and rank result in `docs/250MSPS.md` section 13 and
  extend the `field_guide` to 125 entries.

### Scientific record

* Model: `f_i = offset + scale * range_rate_i(receiver)`, with
  `scale = -carrier/c` and the receiver fixed on the WGS84 ellipsoid at height
  0.  The Earth-rotation term is orthogonal to the line of sight and cancels in
  the ECEF range rate.
* Ten range rates from the real states span **4191.5840683345-
  4194.433037777125 m/s**.
* Default free scale: `scale = -44.4748965140802 Hz/(m/s)`,
  `offset = 14659.275486713314 Hz`, weighted residual RMS
  **4.710255815772326 Hz**, `rank = 0`, `fix_dimension = 0`,
  `identifiable_2d = false`.  The scale and position are degenerate; the
  range-rate curve over 50 ms is too linear to separate them.
* Diagnostic fixed carrier 11.325 GHz: `rank = 1`,
  `fix_dimension = 1`; axis 1 is **28952.814964964135 m 1σ at bearing
  47.88351353972815 deg**, axis 2 is **703978645.2613446 m 1σ at bearing
  145.65365957269512 deg**; `refinement_trusted = false`.  One ground direction
  is observed, the orthogonal one is not.
* Synthetic unit tests: a long-arc fixed-carrier case reaches rank 2; the free
  scale remains rank 0; a short noisy arc stays at rank 1 or 0.
* Decode totals are unchanged: 10/10 H1 CRC, 10/10 H2 CRC, 38/38
  zero-disagreement words, 38/38 converged, 0 changed bits, 10/10 directory
  CRCs.

### Validation

* `cargo test`: 131 library tests and 5 integration tests pass; the ignored
  full-capture test passes when run explicitly.
* `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings` pass.
* Both regenerated JSON files parse; the default `doppler_geometry` reports
  rank 0, and the real-data integration test also checks the fixed-carrier
  rank-1 case directly.

### Limitations

* H3 is the initial point, but it is not enough to replace the missing
  orthogonal observation.  A 2-D Doppler fix needs a second satellite/beam, a
  longer arc, or receiver-side absolute TOA/clock data.  None is present in
  this 50 ms single-satellite capture, so the project reports the rank and
  uncertainty instead of inventing a point.

## [0.0.15] - 2026-11-27

### Purpose

Quantify what the capture can and cannot say about the recording machine's
position.  The decoded ground vector is the beam centre, not the receiver, so
the answer needs explicit cell scales and missing-observation limits.

### Changes

* Add `area_km2`, `boundary_radius_m`, and `boundary_vertices` to every H3
  match.
* Add a top-level `localization` block with the beam centre, the coarsest and
  matching H3 cell scales, the satellite geometry, and
  `exact_receiver_position_recoverable = false` with the reasons.
* Document the localization limit in `docs/250MSPS.md` section 12 and extend
  the `field_guide` to 119 entries.

### Scientific record

* Beam centre: **30.281491407582017 deg N, -97.62399308353095 deg W**, WGS84
  ellipsoid height **0 m**.  It is the same for all 10 frames.
* Beam centre to sub-satellite point: **318445.4440718675 m**; slant range
  **554269.983223581-554476.8348001915 m**; elevation
  **52.039583135513226-52.06996747308929 deg**.
* H3 scales: r=6 **41.21434151004942 km2**, boundary radius
  **4001.4485912450286 m**; r=9 **0.12015845713932684 km2**, radius
  **216.50416084137538 m**; r=10 **0.017165493886948373 km2**, radius
  **81.65677427470015 m**; r=15 **1.0213300341638282e-06 km2**, radius
  **0.631207032178013 m**.  The resolution is not encoded; r=6..15 share the
  same centre.
* The beam centre is not the receiver.  The capture has no receiver
  coordinates, absolute TOA, receiver clock state, beam footprint, or second
  satellite/beam, so an exact receiver fix is not recoverable.  If the system
  uses an H3 cell as the footprint, the best statement is that cell scale, not
  a point.
* Decode totals are unchanged: 10/10 H1 CRC, 10/10 H2 CRC, 38/38
  zero-disagreement words, 38/38 converged, 0 changed bits, 10/10 directory
  CRCs.

### Validation

* `cargo test`: 127 library tests and 5 integration tests pass; the ignored
  full-capture test passes when run explicitly.
* `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings` pass.
* Both regenerated JSON files parse; `localization` and the H3 cell scales are
  populated.

### Limitations

* `exact_receiver_position_recoverable` is false by construction: the required
  receiver-side observations are absent from the capture.  The project does not
  infer them from TLEs, external RF plans, or the 480 MS/s recording.

## [0.0.14] - 2026-11-27

### Purpose

Move time calibration and Earth geometry to the STKCraft libraries:
`stkcraft-time` 0.2.1 for NAIF/SPICE time scales and `stkcraft-geocalc` 0.2.2
for NAIF-aligned geometry.  The project no longer implements its own leap
second table or geometry solver.

### Changes

* Add `stkcraft-time = "=0.2.1"` and `stkcraft-geocalc = "=0.2.2"`; raise the
  minimum Rust version to 1.75 (both crates require it).
* Rewrite `src/gps.rs`: GPS → TAI exactly, then UTC, TT and TDB/ET through the
  NAIF LSK.  No leap-second value is hard-coded.
* Add `src/naif.rs`: an in-memory `BODY399_RADII` PCK built from the project's
  WGS84 `a` and `b`, and the Geocalc `PLANETODETIC` state representation with
  analytic coordinate rates.
* Add `frames[].naif_time`, `frames[].naif_geometry`,
  `frames[].naif_ground_geometry`, `frames[].naif_checks`, top-level
  `time_calibration` and `naif_summary`.
* Extend `field_guide` and document the method in `docs/250MSPS.md` section
  10.3 and `docs/RUST.md`.

### Scientific record

* Time library: **stkcraft-time 0.2.1**, LSK **naif0012.tls** snapshot,
  coverage **1972-01-01 .. 2017-01-01**, `TAI - GPS = 19 s`.
* First frame: UTC **2025-01-22T02:09:21.258466222Z**, TAI
  **790826998 s + 258466222 ns**, TT **790783830.4424663 s**, ET
  **790783830.4429954 s**, `TDB - TT = 0.000529170036315918 s`,
  `TAI - UTC = 37 s`, `GPS - UTC = 18 s`.
* Geometry library: **stkcraft-geocalc 0.2.2**, NAIF body 399, in-memory WGS84
  PCK.  Maximum absolute difference against the project's own WGS84 conversion
  over 10 frames: latitude **7.105427357601002e-15 deg**, longitude **0 deg**,
  altitude **1.3387762010097504e-9 m**, geocentric radius
  **9.313225746154785e-10 m**, speed **1.8189894035458565e-12 m/s**,
  sub-satellite point **1.870812694540736e-9 m**, H3 ground altitude **0 m**.
* No discrepancy requiring a report to either STKCraft repository was found;
  the independent solvers agree to f64 rounding noise.
* Decode totals are unchanged: 10/10 H1 CRC, 10/10 H2 CRC, 38/38
  zero-disagreement words, 38/38 converged, 0 changed bits, 10/10 directory
  CRCs.

### Validation

* `cargo test`: 127 library tests and 5 integration tests pass; the ignored
  full-capture test passes when run explicitly.
* `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings` pass.
* New unit tests check the NAIF ET reference epoch, a leap-second epoch, the
  LSK coverage, the WGS84 PCK radii, and the Geocalc/project geometry delta.
* Both regenerated JSON files parse; `naif_checks` is populated for all 10
  frames.

### Limitations

* The bundled LSK snapshot ends at the 2017-01-01 leap second.  The 2025 epoch
  is after the last entry, so NAIF's TableDriven policy holds `TAI - UTC` at
  37 s.  This is documented behaviour, not an inferred future leap second.
* The PCK is built in memory from WGS84 constants; no external kernel file,
  TLE, satellite catalogue, or 480 MS/s data is introduced.

## [0.0.13] - 2026-11-27

### Purpose

Add the cleanest carrier-phase observable in the capture: the common phase of
the 16 known edge pilots.  These pilots carry no data modulation, so their
phase is the least noisy place to measure the baseband carrier offset and its
rate.

### Changes

* Add `receiver::pilot`: two edge-group sums, unwrapped group-slope removal,
  coherent 16-pilot common phase per slot, phase unwrap, least-squares
  frequency, residual RMS, circular coherence, and `sqrt(-2 ln C)` phase noise.
* Add `frames[].pilot_phase` to both JSON files with the residual frequency,
  measured frequency, 1-sigma uncertainty, phase residual RMS, coherence,
  group coherence, per-pilot phases, and (full JSON only) the 300-point
  per-slot phase and residual series.
* Add top-level `pilot_doppler` with the cross-frame frequency series and a
  `1/sigma^2` weighted fit; the slope is the measured Doppler rate.
* Add the pilot fields to the 105-entry `field_guide` and document the method
  in `docs/250MSPS.md` section 10.2 and `docs/RUST.md`.

### Scientific record

* Per-frame phase residual RMS is about **0.05 rad**, coherence about
  **0.9988**, and the formal frequency uncertainty is about **1.2 Hz** for the
  complete 300-slot frames.  The truncated 35-slot frame has about 26.6 Hz.
* First complete frame: residual frequency **-7.871299851039082 Hz**, measured
  frequency **-171762.71632389474 Hz**, uncertainty
  **1.1790548871558595 Hz**, coherence **0.9988133748314854**.
* Cross-frame weighted fit: first-frame frequency
  **-171761.00364495415 Hz**, Doppler rate
  **-2568.6404548560085 Hz/s**, rate uncertainty
  **116.05686091473092 Hz/s**, weighted residual RMS
  **4.710759723278477 Hz**, chi-square per degree of freedom
  **16.551778943442887**, 10 points.
* Decode totals are unchanged: 10/10 H1 CRC, 10/10 H2 CRC, 38/38
  zero-disagreement words, 38/38 converged, 0 changed bits, 10/10 directory
  CRCs.

### Validation

* `cargo test`: 120 library tests and 5 integration tests pass; the ignored
  full-capture test passes when run explicitly.
* `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings` pass.
* Unit tests cover a synthetic phase ramp, a clock slope that grows across the
  frame, noise-driven coherence loss, the weighted series fit, and outlier
  down-weighting.
* Both regenerated JSON files parse; the focused summary carries the scalar
  metrics and the full JSON carries the 300-point phase series.

### Limitations

* The pilot phase measures the baseband carrier offset, which contains both
  satellite Doppler and receiver local-oscillator offset.  Without external
  RF tuning data the two cannot be separated.  The report gives the measured
  frequency, its uncertainty, and the measured rate; it does not claim an
  absolute RF Doppler.
* No external frequency-hopping table, TLE, orbit catalogue, or 480 MS/s data
  is used.

## [0.0.12] - 2026-11-27

### Purpose

Remove every fixed-precision formatting step from the output.  All floating
point results must be printed as the exact `f64` value that round-trips to the
same bits, not as a six-decimal approximation.

### Changes

* `json_number` now uses `format!("{value}")` (shortest round-trip form)
  instead of `format!("{value:.6}")`; non-finite values remain `null`.
* Remove all `{:.N}` float formatting from the CLI (`code5 fields`, `code5
  record`, `pn`, `map`) and from the Markdown report.
* Interpolate the actual `WGS84_MEAN_RADIUS_M` into the JSON `definition`
  string instead of a rounded literal.
* Regenerate both JSON files and update the documentation tables to the full
  values.

### Scientific record

* WGS84 ellipsoid height: first **445702.2358280681 m**, last
  **445702.5500489827 m**, change **0.3142209146171808 m**.
* Height above the WGS84 mean radius: first **446927.65611192025 m**, last
  **446927.4280851772 m**.
* Geocentric radius: first **6817936.42752698 m**, last
  **6817936.199500237 m**.
* First-frame ECEF position: **(-484515.443773689, -5784560.493807004,
  3576081.9073437643) m**; velocity: **(6297.9775390625, 1537.315673828125,
  3331.332275390625) m/s**.
* H3 ground vector: **(-731363.0865742076, -5463857.085782833,
  3197359.344471972) m**, WGS84 **30.281491407582017 deg,
  -97.62399308353095 deg, 0 m**.
* Mean counter rate: **750.0109207671233 Hz**.
* Decode totals are unchanged: 10/10 H1 CRC, 10/10 H2 CRC, 38/38
  zero-disagreement words, 38/38 converged, 0 changed bits, 10/10 directory
  CRCs.

### Validation

* `cargo test`: 115 library tests and 5 integration tests pass; the ignored
  full-capture test passes when run explicitly.
* `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings` pass.
* Both regenerated JSON files parse, and the printed values match the `f64`
  values stored in the decoded records.

### Limitations

* Full `f64` output carries the exact value of the implemented computation; it
  is not additional measurement precision beyond what the decoded binary64
  fields and the WGS84 conversion can represent.
* Six-decimal numbers in earlier entries are historical display values from
  those releases.  The authoritative values are the full `f64` output of
  0.0.12 and later.

## [0.0.11] - 2026-11-27

### Purpose

Correct the second height definition.  The previous release reported
`|r| - 6371000 m`, which used an ad hoc, rounded spherical radius.  The project
must use only WGS84 defining constants; the sphere radius is not a free choice.

### Changes

* Add `WGS84_B = a (1 - f)` and `WGS84_MEAN_RADIUS_M = (2a + b) / 3` to
  `src/geodesy.rs`, plus `height_above_mean_radius()`.
* Replace every use of the `6_371_000.0` literal with the derived WGS84 mean
  radius.
* Rename the JSON fields to
  `geocentric_altitude_above_wgs84_mean_radius_m` and publish
  `wgs84_mean_radius_m = 6371008.771415` (6 decimal places) in both JSON files,
  so the constant is auditable from `a` and `f`.  From 0.0.12 onward the full
  `f64` value `6371008.771415059` is printed.
* Update `docs/250MSPS.md` and `docs/CODE5.md` with the derivation.

### Scientific record

* WGS84 defining constants: `a = 6378137.0 m`, `f = 1/298.257223563`.
* Derived: `b = 6356752.314245179 m`, `R_mean = (2a + b)/3 =
  6371008.771415059 m` (IUGG mean radius).
* Corrected satellite heights above the mean radius:
  **446927.65611192025–446927.4280851772 m** (first to last frame).  The old
  values **446936.427527–446936.199500 m** were exactly 8.771415059 m too high,
  which is the difference between 6371000 m and the derived mean radius.
* WGS84 ellipsoid heights are unchanged:
  **445702.235828–445702.550049 m**.
* Geocentric radii are unchanged:
  **6817936.427527–6817936.199500 m**.
* Decode totals are unchanged: 10/10 H1 CRC, 10/10 H2 CRC, 38/38
  zero-disagreement words, 38/38 converged, 0 changed bits, 10/10 directory
  CRCs.

### Validation

* `cargo test`: 115 library tests and 5 integration tests pass; the ignored
  full-capture test passes when run explicitly.
* `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings` pass.
* New unit tests assert `b`, `R_mean`, the geocentric radius, and the corrected
  mean-radius height; the end-to-end test asserts the new JSON keys and the
  published constant.

### Limitations

* The mean-radius height is a spherical reference height, not orthometric/MSL
  height.  A geoid model is deliberately not used.

## [0.0.10] - 2026-11-27

### Purpose

Restore the frame/hop counter to the focused JSON and document its 4/5
stepping, which is one of the most important real-data observations in the
250 MS/s capture.

### Changes

* Add `frames[].counter` with the 32-bit value, the 14-bit value, the delta
  from the previous record, the GPS time delta in nanoseconds, the count rate,
  and the corresponding number of 1.33335275 ms frame periods.
* Add top-level `counter_analysis`: full sequence, deltas, GPS time deltas, PSS
  time deltas, frame-period counts, delta histogram, first/last/span, and mean
  count rate.
* Document the counter in `docs/250MSPS.md` and `docs/CODE5.md`.

### Scientific record

* Counter sequence: **6942, 6947, 6951, 6955, 6959, 6963, 6967, 6971, 6975,
  6979**.
* Deltas: **5, 4, 4, 4, 4, 4, 4, 4, 4**; histogram `{"4": 8, "5": 1}`.
* A delta of 5 corresponds to 6,666,577 ns and a delta of 4 to about
  5,333,2xx ns; the frame-period counts are 4.99986 and 3.9998x, and the mean
  count rate is **750.010921 Hz**.
* This capture's 32-bit counter is below 16384, so the 14-bit reading equals
  the full reading.
* If the counter selects a frequency hop, adjacent records differ by 4 or 5
  hop indexes.  The report proves the stepping from the decoded counter and
  GPS time; it does not introduce an external hopping table.
* Decode totals are unchanged: 10/10 H1 CRC, 10/10 H2 CRC, 38/38
  zero-disagreement words, 38/38 converged, 0 changed bits, 10/10 directory
  CRCs.

### Validation

* `cargo test`: 113 library tests and 5 integration tests pass; the ignored
  full-capture test passes when run explicitly.
* `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings` pass.
* The end-to-end test asserts the delta sequence `5,4,4,4,4,4,4,4,4`, the
  histogram `{"4": 8, "5": 1}`, and the 750 Hz mean rate.

### Limitations

* No external frequency-hopping table is used, so the report does not map a
  counter value to a specific RF frequency.  The counter, its step, and its
  750 Hz timing are fully decoded.

## [0.0.9] - 2026-11-27

### Purpose

Provide a compact JSON with exactly the five requested real-data items:
satellite identity, ECEF position/velocity, GPS time to nanoseconds, two
height definitions, and the Uber H3 beam centre.

### Changes

* Add `gps` with the GPS epoch, the 18 s leap-second offset, and an ISO-8601
  UTC formatter (Howard Hinnant civil-date conversion).
* Add `CaptureReport::to_summary_json` and the `capture250 --summary-json FILE`
  option.
* Add `docs/250msps_code5_summary.json`, with `satellite.message_id`,
  `frames[].gps_time`, `ecef_position_m`, `ecef_velocity_m_s`, `heights`, and
  `h3_beam_center`.
* Document the two height definitions and the focused reading order.

### Scientific record

* `satellite.message_id = STARLINK-31848`, from the directly decoded fleet
  number 31848.  No NORAD number or external catalogue is added.
* GPS first frame: `1421546979 s + 258466222 ns` = `2025-01-22T02:09:21.258466222Z`.
  Last frame: `1421546979 s + 307798837 ns` = `2025-01-22T02:09:21.307798837Z`.
* Two heights: WGS84 ellipsoid **445702.235828–445702.550049 m**, and
  geocentric altitude above an ad hoc 6371 km sphere
  **446936.427527–446936.199500 m**.  No geoid/MSL model is used.
  *Superseded by 0.0.11:* the 6371 km sphere was not a WGS84 constant; the
  standard mean radius is 6371008.771415 m, giving
  **446927.656112–446927.428085 m**.
* H3 beam centre: r=6 `86489e227ffffff`, with the r=6–15 centre-sharing list.
* Decode totals are unchanged: 10/10 H1 CRC, 10/10 H2 CRC, 38/38
  zero-disagreement words, 38/38 converged, 0 changed bits, 10/10 directory
  CRCs.

### Validation

* `cargo test`: 113 library tests and 5 integration tests pass; the ignored
  full-capture test passes when run explicitly.
* `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings` pass.
* `docs/250msps_code5_summary.json` parses as valid JSON and contains 10 frames.

### Limitations

* The second height is a spherical geocentric altitude, not orthometric/MSL
  height.  A geoid model is deliberately not used.
* H3 resolutions 6–15 share the decoded centre; the vector alone cannot choose
  a unique operational resolution.

## [0.0.8] - 2026-11-27

### Purpose

Resolve the decoded 192-bit ground vector as an **Uber H3** cell centre and
report the H3 cell indexes at every matching resolution.

### Changes

* Add the pure-Rust `h3o` implementation of the official H3 algorithm.
* Add `h3grid` with `matches`, `matching_resolutions`, and `coarsest_match`.
* Emit `h3_grid` per frame in the capture JSON: system, coarsest resolution and
  cell, all matching resolutions, centre coordinates/ECEF, and centre distance.
* Add H3 cell and resolution to `positioning_summary` and the field guide.
* Update `docs/250MSPS.md` and `docs/CODE5.md` to state that H3 is the Uber H3
  hexagonal grid, not a third PDU header.

### Scientific record

* The decoded ground vector is exactly the H3 cell centre for resolutions
  **6 through 15**:
  r6 `86489e227ffffff`,
  r7 `87489e220ffffff`,
  r8 `88489e2201fffff`,
  r9 `89489e22003ffff`,
  r10 `8a489e220007fff`,
  r11 `8b489e220000fff`,
  r12 `8c489e2200001ff`,
  r13 `8d489e22000003f`,
  r14 `8e489e220000007`,
  r15 `8f489e220000000`.
* All 10 frames decode the same cell centre and the same cell indexes;
  the centre distance is zero within the JSON's six-decimal display.
* Resolutions 6–15 share the same centre, so the 192-bit vector alone cannot
  distinguish the resolution.  The report lists the coarsest match (r=6)
  first.
* No other decode result changes: 10/10 H1 CRC, 10/10 H2 CRC, 38/38
  zero-disagreement words, 38/38 converged, 0 changed bits, 10/10 directory
  CRCs.

### Validation

* `cargo test`: 111 library tests and 5 integration tests pass; the ignored
  full-capture test passes when run explicitly.
* `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings` pass.
* The end-to-end test asserts r=6 `86489e227ffffff`, ten matching resolutions,
  and a sub-millimetre centre distance.
* `docs/250msps_code5_full.json` contains the H3 grid for all 10 frames.

### Limitations

* The vector alone cannot choose between H3 resolutions 6–15 because they
  share the same centre.  A specific operational resolution would need
  context that is not in this capture.
* H3 indexing uses the official H3 algorithm; no TLE, satellite catalogue, or
  external measurement data is used.

## [0.0.7] - 2026-11-27

### Purpose

Emit one complete, self-describing JSON for all 38 decoded Code 5 words, with
every field path explained in Chinese and with derived positioning checks, so
the real-data positioning can be inspected directly.

### Changes

* Add `codeword_hex` (2048 bits) and `systematic_hex` (1024 bits) to every
  Code 5 word report, plus `system_bytes_hex` for each frame's concatenated
  128-byte system blocks.
* Add a top-level `field_guide` with 83 paths: meaning, unit, and relation to
  the satellite.
* Add per-frame `satellite_state` (ECEF position/velocity, WGS84 geodetic,
  geocentric radius, sub-satellite point, two-body derived orbit),
  `h3_ground_vector` (ECEF, WGS84, ellipsoid residual, slant range, elevation,
  horizontal distance from the sub-satellite point), and
  `positioning_checks`.
* Add a top-level `positioning_summary` with the altitude, inertial speed,
  semi-major axis, eccentricity, period, H3 slant-range and elevation ranges.
* Add `docs/250msps_code5_full.json` (96 KB) and document its reading order.
* Add WGS84/ENU/two-body helpers and tests.

### Scientific record

* The JSON contains 10 frames, 38 Code 5 words, 512-hex-character codewords,
  256-hex-character system blocks, and 1024-hex-character concatenated system
  bytes per frame.
* Positioning summary from the decoded states only: altitude
  **445702.235828–445702.550049 m**, inertial speed 7649.141468–7649.141909 m/s,
  semi-major axis 6823288.923–6823289.780 m, eccentricity 0.000985, period
  5609.209–5609.210 s (93.487 min).
* H3 ground vector is identical in all 10 frames and on the WGS84 ellipsoid
  (residual 0). Slant range 554269.983–554476.835 m, elevation
  52.039583–52.069967°.
* The decode itself is unchanged: 10/10 H1 CRC, 10/10 H2 CRC, 38/38
  zero-disagreement words, 38/38 converged, 0 changed bits, 10/10 directory
  CRCs.

### Validation

* `cargo test`: 109 library tests and 5 integration tests pass; the ignored
  full-capture test passes when run explicitly.
* `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings` pass.
* `docs/250msps_code5_full.json` parses as valid JSON; it has 10 frames, 38
  words, 83 guide entries, and per-frame positioning checks all true.

### Limitations

* The field guide explains the protocol fields documented in this project;
  unpublished business semantics remain marked as such.
* H3 cell index/resolution is still not derived; the 192-bit vector itself is
  fully decoded.
* No TLE, external catalogue, 480 MS/s data, or Qin archive is used.

## [0.0.6] - 2026-11-27

### Purpose

Decode the two real-data geometric fields that were still missing from the
250 MS/s result: the satellite's WGS84 ellipsoid height from its decoded ECEF
state, and the 192-bit H3 ground vector in the Code 5 first-record tail.  No
TLE, external catalogue, or capture-external correction is used.

### Changes

* Add `geodesy` with the WGS84 constants (`a = 6378137.0 m`,
  `f = 1/298.257223563`), an ECEF-to-geodetic conversion, the ellipsoid
  residual, and the geocentric radius.
* Parse the H3 ground vector from the 69-byte first-record tail at offset 9
  (24 bytes, three little-endian binary64 components).  Reject non-finite or
  off-ellipsoid extractions.
* Add `Code5Record::satellite_geodetic`, `ground_geodetic`, and
  `satellite_geocentric_radius_m`.
* Print the satellite height and H3 ground vector in `code5 record` and the
  `capture250` JSON/Markdown reports.
* Add WGS84, H3 tail, and end-to-end assertions.
* Document the H3 field in `docs/CODE5.md` and the derived heights in
  `docs/250MSPS.md`.

### Scientific record

* The 10 records yield satellite WGS84 heights from **445702.236 m** to
  **445702.550 m** (change 0.314 m) and geocentric radii from
  6817936.428 m to 6817936.200 m, using only the decoded ECEF positions.
* The H3 ground vector is identical in all 10 frames:
  `(-731363.086574, -5463857.085783, 3197359.344472) m` ECEF, or
  `lat 30.281491407582 deg, lon -97.623993083531 deg, h 0.000000000 m` WGS84.
  Its normalised ellipsoid residual is zero to double precision.
* `H3` here denotes the 192-bit ground vector in the reference project, not a
  third PDU header.  The capture's validated headers remain the two-level
  H1/H2 model; no third PDU header is claimed.
* The earlier Code 5 totals are unchanged: 10/10 H1 CRC, 10/10 H2 CRC,
  38/38 zero-disagreement words, 38/38 converged, 0 changed bits, 10/10
  directory CRCs.

### Validation

* `cargo test`: 107 library tests and 5 integration tests pass; the full
  `capture250` test is ignored by default and passes when run explicitly.
* `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings` pass.
* The end-to-end test asserts the frame-250 satellite height, the H3 ground
  vector, its WGS84 coordinates, and the zero ellipsoid residual.

### Limitations

* The H3 **cell index and resolution** are not derived.  The 192-bit vector is
  fully decoded; mapping it to an H3 grid identifier needs the grid definition,
  which is not present in the capture.
* No TLE or external catalogue is used, so there is no independent absolute
  orbit check beyond the decoded state's internal consistency and the WGS84
  geometry.
* Some non-geometric field semantics remain unpublished, as in 0.0.5.

## [0.0.5] - 2026-11-27

### Purpose

Add the missing RF receiver and decode the complete published 250 MS/s
capture, so that the Code 5 words already present in the recording are parsed
from raw IQ rather than taken from derived hard bits.

### Changes

* Add `fft` with a precomputed radix-2 transform plan.
* Add `receiver::resample`: direct polyphase 48/25 resampling with the frozen
  6145-tap Kaiser low-pass (`beta = 8.6`).
* Add `receiver::pss` and `receiver::acquisition`: the frozen PSS template,
  256-sample repetition detection, peak selection, and five PSS frequency
aliases.
* Add `receiver::ofdm`: 16-tap windowed-sinc fractional-delay interpolation,
  2048-point FFT, and loaded-carrier extraction on the 480 MS/s grid.
* Add `receiver::sss`: the frozen 1024-symbol QPSK SSS table from the
  published `sssVec.mat`, packed as 512 bytes with provenance hashes.
* Add `receiver::equalize`: raw and smoothed SSS channel estimates, edge-pilot
  phase/gain correction, PN15 removal, and held-out pilot diagnostics.
* Add `receiver::header`: soft-metric Viterbi, prefix fields, 19/20-bit
descriptor layouts, and the two-header admission rules.
* Add `receiver::capture`: end-to-end acquisition, tracking, header, Code 5,
  record parsing, JSON and Markdown reports.
* Add the `capture250` CLI command with `--iq`, `--json`, `--report`,
  `--max-candidates`, `--pss-threshold`, `--quiet`, and the diagnostic
  `--no-tracking`.
* Add `tests/capture250.rs`, an ignored end-to-end test on the real capture.
* Add `docs/250MSPS.md` with the 250 MS/s-only results and limits.

### Scientific record

* The 250 MS/s capture yields 10 repetition/PSS candidates: 9 complete frames
  (slots 2..301) and 1 truncated frame (last slot 36).
* All 10 H1 headers pass CRC-8; all 10 H2 headers pass CRC-8.
* 38 Code 5 words are extracted: 9 complete frames x 4 plus 3 from the
  truncated frame. All 38 have zero initial parity disagreements, all 38
  converge, and min-sum changes zero bits.
* All 10 allocations parse a record whose directory CRC24 passes.
* The 9 complete frames' H1/H2 words match `data/pdu_headers_9.csv` exactly,
  including frame labels 250, 251, 252, 1013, 253, 254, 255, 1029, and 256.
* Frame 250's first Code 5 system block starts with the frozen test vector
  `18 00 01 f0 0f 36 0a 10 00 ff 60 15 00 01 f0 0f 26 0f 80 3e f0 3d 69 c6`.
* Fleet number 31848, counters 6942..6979, GPS second 1421546979, the
  directory lengths, first-record IDs, second-record entries, later type-01
  counters, timing words, selector byte, bit 963, and tail slots are decoded
  for all 10 records.
* The clock estimate converges to about 14.2-14.9 ppm for the complete frames,
  consistent with the reference frame-period offset; the truncated frame keeps
  the PSS estimate because it does not reach the tracking window.
* These results are for the 250 MS/s file only. No 480 MS/s number is merged.

### Validation

* `cargo test`: 104 library tests and 5 integration tests pass; the end-to-end
  `capture250` test is present but ignored by default.
* `cargo test --release --test capture250 -- --ignored --nocapture` passes and
  asserts the 10/9/10/10/38/38/38/0/10 totals and the frame-250 fields.
* `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings` pass.
* The generated report reproduces `validation_9frames.json` for the 9 complete
  frames (35 words, zero parity disagreements, zero changed bits).

### Limitations

* Only the 50 ms in the file can be decoded. Frames and optional record types
  not transmitted in this window cannot be recovered.
* Some field semantics remain unpublished (directory version/reserved bits,
  second-record meaning, some later-record types). The bits are decoded; the
  business meaning is not invented.
* The 480 MS/s recording, the Qin 1009-frame archive, and external TLE data are
  not used and are not merged into these counts.
* The receiver does not measure true channel BER; it establishes codeword
  consistency, CRC validity, and zero min-sum corrections.

## [0.0.4] - 2026-11-27

### Purpose

Align the first-record variant naming and matching rule with the reference
implementation (`E078`).

### Changes

* Rename `FirstStructure::optional_variant` to `reverse_tag_variant`.
* Match the reference rule exactly: the reverse-tag variant requires the
  standard `HEADER`, anchor, alternate tags, paired IDs, XOR-one low bit, and
  ordinals; the optional `76 08` header is handled separately by
  `predicted_next_record`.
* Update the CLI label and `docs/CODE5.md` wording.

### Scientific record

* No field offsets or decoded values change. Standard and optional first-record
  vectors still produce the same directory, CRC, state, GPS, counter, and tail
  results.

### Validation

* `cargo test`: 78 library tests and 5 integration tests pass.
* `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings` pass.

### Limitations

* This is a naming/semantics alignment; no new capture evidence is added.

## [0.0.3] - 2026-11-27

### Purpose

Complete Code 5 parsing from the reference implementation at
[`spacelibres/StarlinkDownlinkAnalysis`](https://github.com/spacelibres/StarlinkDownlinkAnalysis):
convert decoded system bits into descrambled bytes, directories, records, and
fields instead of stopping at the codeword boundary.

### Changes

* Add `code5::record` with PN15 descrambling (phase 21465, byte reversal),
  directory tag parsing, padding descriptors, affine CRC24, first-record
  structure and optional variant, second and later records, ECEF state, GPS,
  frame counter, fleet number, selector, optional IDs, and the 69-byte tail.
* Add `Code5Record::from_system_bytes` and `from_codewords`.
* Add CLI commands `code5 record`, `code5 descramble`, and an exact `code5 crc`.
* Update `docs/CODE5.md` with the reference bit map and cite E018/E029/E078/
  E091/E094/E095/E096/E100/E101/E137.

### Scientific record

* The circulant convention is confirmed against the reference
  `figure12_shifts.json`: `b·Z + (r + shift) mod Z`.
* PN15 descrambling uses `pn[r] = P[(21465 + (r XOR 7)) mod 32767]` and
  LSB-first packing.
* The directory CRC24 uses polynomial `0x11F21C5`, seed `0xF4CAD4`, residue
  `0x530AC1`; the Rust implementation reproduces `3d69c6` for the reference
  prefix.
* Directory parsing reproduces the reference vectors: `(135, 21)` with
  starts `(20, 155)`, padding 80, total 256; and `(135, 21, 146)` with
  padding 58, total 384.
* State offsets are confirmed as record-relative bits 60, 124, 188 (binary64
  position) and 252, 284, 316 (binary32 velocity); GPS is 32 s at bit 348 and
  30 ns at bit 380.
* A complete 256-byte synthetic allocation parses its directory, CRC, state,
  GPS, counter, fleet, second record, timing word, selector, optional IDs, bit
  963, and padding.
* No new on-air Code 5 word is decoded: the repository still lacks the 250 MS/s
  Code 5 hard bits.

### Validation

* `cargo test`: 78 library tests and 5 integration tests pass.
* `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings` pass.
* `code5 crc --hex 180001f00f360a1000ff60150001f00f260f803ef0` prints
  `3d69c6`.
* `code5 record` was exercised from both `--systematic-hex` and descrambled
  `--hex` paths on the same synthetic allocation and produced identical fields.

### Limitations

* The reference capture's 38 Code 5 words are not re-decoded because only the
  250 MS/s IQ and the derived tables are present, not the equalized hard bits.
* E138–E142 future-slot bitmap, preview-record lane transform, and blind extent
  search are not ported; their input fields are parsed.
* Fleet number overlaps fixed anchor bits, and the business meaning of the
  optional ID, selector, record types, and tail slots remains unresolved.
* No claim is made that the parser reconstructs application payload semantics.

## [0.0.2] - 2026-11-27

### Purpose

Implement the Code 5 QC-LDPC relation and the documented system fields by
combining the paper's Figure 12(a) base support with the Code 5 findings in
`docs/CHANGELOG.md`.

### Changes

* Add `code5::fec`: reconstruct the 1024×2048 `H` from the eight Figure 12(a)
  seed rows at `Z = 128`, derive `P = (Hp⁻¹ Hu)ᵀ`, encode systematic bits,
  check syndromes, and run normalized min-sum with `η = 0.8` and 45 sweeps.
* Add `code5::fields`: parse the 1024-bit system block's ECEF position/velocity
  at bits 60–347, the 62-bit GPS field at bits 348–409, and provide a reflected
  CRC24 primitive for polynomial `0x11F21C5`.
* Add `code5::gf2`: fixed-width 2048-bit rows, rank, extraction, and GF(2)
  Gauss–Jordan support.
* Add CLI commands `code5 structure`, `encode`, `syndrome`, `decode`, `fields`,
  and `crc`.
* Add `docs/CODE5.md` with the full Code 5 extraction from the changelog,
  including the FEC parameters, record/field findings, and missing inputs.

### Scientific record

* The reconstructed matrix has the documented structure: `rank(H) = 1024`,
  `rank(Hp) = 1024`, row weight six, and column weights
  `2×512, 3×1024, 4×512`.
* The derived generator satisfies `G Hᵀ = 0` for all 1,024 systematic basis
  vectors; encoding a systematic block produces a zero syndrome.
* Min-sum recovers the transmitted codeword for noiseless inputs, single-bit
  flips, and single erasures in the tested positions.
* The changelog's Code 5 evidence is recorded, not re-decoded: 14 training
  words → 1,792 equations and rank 1,024 (v0.0.10–0.0.11); 93/93 words with
  78,848 parity bits and zero disagreement (v0.0.11); 38 new-capture words
  with 38,912 parity bits and zero disagreement (v0.0.12); 10 CRC24
  directories in the 250 MS/s capture (v0.0.146).
* The system fields follow the changelog's exact ranges: ECEF state bits
  60–347 (v0.0.92, v0.0.177) and GPS bits 348–409 (v0.0.93). The 32 s + 30 ns
  split is an explicit working assumption, because the changelog names the two
  components but does not print their widths.
* No new on-air Code 5 word, directory, optional ID, or application field is
  claimed. The repository does not contain the Code 5 hard bits required to
  re-run the 38-word check.

### Validation

* `cargo test`: 68 library tests and 5 integration tests pass.
* `cargo fmt --all -- --check` and
  `cargo clippy --all-targets -- -D warnings` pass.
* `cargo run -- code5 structure` reports rank 1024, Hp rank 1024, and the
  documented column-weight histogram.
* CLI smoke tests encode a 128-byte system block, validate the 256-byte
  codeword, decode it noiselessly and after one flip, parse a synthetic
  state/GPS block in both byte orders, and evaluate CRC24.

### Limitations

* Figure 12(a) prints shift magnitudes but not the circulant orientation.
  Both orientations satisfy the structural checks, so the current
  `(j + shift) mod Z` convention is not confirmed against a real Code 5 word.
* Code 5 descrambling is not published in enough detail; `SystemBlock` starts
  after descrambling.
* The full directory/record bit map, the optional 13-bit ID offset, the CRC24
  initialization/xor-out, and the H2 empty-directory layout remain outside the
  implementation.
* The 62-bit GPS split and the field business semantics remain working models.
* No part of this release is a new capture result; it is an implementation and
  structural validation of the frozen Code 5 relation.

## [0.0.1] - 2026-11-27

### Purpose

Make the documented unpacking layers available as a tested Rust crate, bump the
patch version from `0.0.0` to `0.0.1`, and state precisely which parts of the
pipeline are reproducible from the repository.

### Changes

* Bump the Cargo package version from `0.0.0` to `0.0.1`; `starlink-unpack
  version` now reports `0.0.1`.
* Add the complete library layout:
  `bits`, `iq`, `grid`, `pn`, `bpsk`, `conv`, `crc`, `header`, `allocation`,
  `frame`, `dataset`, and `validation`.
* Implement the documented bit orders: MSB-first 32-bit words and CRC input,
  versus LSB-first (increasing-weight) 20-bit MCS fields.
* Implement the OFDM resource plan: 1020 loaded carriers, 16 edge pilots, four
  DC nulls, 1004 non-pilot resources per slot, inclusive `(s, q, k)` ranges.
* Implement the frozen PN15 reference from
  `p(n) = p(n-14) XOR p(n-15)`, seed `000000100000010`, period 32767, offsets
  16327/16320, and four-phase derotation.
* Implement the rate-1/3, K=7 convolutional code with generators
  `(155,123,137)₈`, interleaved output serialization, six zero tail bits, a
  hard-decision Viterbi decoder, exact re-encoding checks, and a unique
  output-polarity search.
* Implement the frozen CRC-8: polynomial `x^8+x^6+x^3+x^2+1`, mask `0x4D`,
  initial register `0xFF`, final XOR zero, MSB-first, no reflection.
* Implement PDU header parsing: 16-bit prefix, `D × 20`-bit MCS pairs, zero
  padding, and the final eight CRC bits.
* Implement the allocation rule `ceil(Nc/bc)` and the F250 working map,
  including the 1,912-symbol binary suffix.
* Add a dependency-free quote-aware CSV reader for `pdu_headers_9.csv` and
  `frames_9.csv`.
* Add the CLI commands `validate`, `header`, `pn`, `map`, and `version`.
* Add `docs/RUST.md` describing scope, usage, and explicit non-claims.
* Keep the downloaded 50 MB IQ file and 39 MB UT Austin archive out of git via
  `.gitignore`.

### Scientific record

* All 18 published PDU headers decode from their published 32-bit words, pass
  the frozen CRC-8, and match the published MCS labels.
* The dataset totals are reproduced: 52 MCS index–length pairs, 55 coding
  blocks, and 35 code-5 words across 9 frames.
* `validate` rebuilds complete allocation maps for 6 of 9 frames. F251, F252,
  and F253 remain conditional because they contain MCS indices 92, 78, or 88
  for which the repository provides no working unit.
* F250 reproduces the published nine regions exactly, including
  `(10, 844) → (12, 883)` for MCS 57, `(211, 973) → (300, 95)` for MCS 85, the
  1,912-symbol binary suffix, and the 301,200-symbol total.
* The header CRC and field parsing are validated against all published decoded
  words. The PN, BPSK, and Viterbi layers are validated with deterministic
  synthetic vectors and round trips, because the repository publishes decoded
  words rather than equalized symbol dumps for the nine frames.
* No new on-air payload, frame counter, or application-data claim is made. The
  terminal binary region is mapped, not interpreted.

### Validation

* `cargo test`: 54 library tests and 5 integration tests pass.
* `cargo fmt --all -- --check` passes.
* `cargo clippy --all-targets -- -D warnings` passes.
* `cargo run -- validate data` reports:

  ```text
  headers:        18
  frames:         9
  MCS pairs:      52
  coding blocks:  55
  code5 words:    35
  complete maps:  6
  conditional-only frames: F251, F252, F253
  validation: OK
  ```

* `cargo run -- map --data-dir data --frame F250` prints the nine published
  regions and the 301,200-symbol total.

### Limitations

* The RF front end is not implemented: PSS/SSS timing, 250 → 240 MHz
  resampling, channel estimation, carrier/sampling-offset tracking, and pilot
  weighting are not published in enough detail by the repository. The `frame`
  layer accepts hard bits or a closure returning equalized observations.
* The code-5 sparse parity-check matrix `H` is not distributed with the
  repository. The crate splits the 8,192 BPSK symbols into four 2,048-bit
  codewords but does not claim an LDPC syndrome check.
* Units for later MCS indices 57, 66, 70, 71, and 85 are the project's
  conditional working model; they reproduce the F250 map but are not verified
  encoders. MCS 92, 88, and 78 remain unsupported.
* The binary terminal suffix is mapped but its generation and purpose are not
  established.
* This patch release changes the Rust implementation and its documentation. It
  does not add a new scientific result beyond the repository's published
  nine-frame analysis.

## [0.0.0] - 2026-11-27

### Purpose

Initialize the Rust crate at the smallest semantic version and establish a
reproducible project baseline.

### Changes

* Add `Cargo.toml` with package version `0.0.0`, no external dependencies, and
  overflow checks in release builds.
* Add the crate root, error type, and `starlink-unpack` binary skeleton.
* Initialize git and commit the existing documentation, paper, and validated
  CSV/JSON tables as the baseline.
* Ignore downloaded dataset binaries and Rust build artifacts.

### Scientific record

* No decoding layer was implemented at this version; the baseline contains the
  project's published records and data.

### Validation

* The crate compiled and the empty test suite passed.
* Later layers were added and validated incrementally in the commits leading to
  `0.0.1`.

### Limitations

* No unpacking functionality, CLI commands, or changelog entry existed at
  `0.0.0`.
