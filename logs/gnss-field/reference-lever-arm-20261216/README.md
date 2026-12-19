# 独立参考杆臂与动态数据接入核验

独立 GNSS/INS 的原始输出点可能在 IMU 导航中心，也可能由设备配置平移至别处。验收前须核对设备设置和参考源输出点。杆臂由原始输出点指向待测天线相位中心，以 FRD 表达。逐历元的旋转将它换算到 ECEF；对速度，再对机体相对于 ECEF 的角速度与杆臂做叉乘，旋转后加到原速度。位置或速度只使用该参考记录同历元携带的姿态与角速度。 [NovAtel 位置和速度输出点](https://docs.novatel.com/OEM7/Content/SPAN_Operation/SPAN_Translations_Rotations.htm) · [RINEX 参考输入字段](../../../docs/定位改进验收记录.md#独立动态位置参考)

Edge 合成对照中，90° 转弯的两条独立速度记录在杆臂换算后与已对齐参考一致。4 条缺姿态或角速度的记录退出速度评分。已知杆臂的独立位置转至正确天线点，另一条缺姿态记录退出位置评分。位置与速度解算仍使用同一份 OBS/NAV。Rust 的转弯测试另检查旋转方向、叉乘符号，以及缺角速度时位置仍可用。Rust 全套通过 538 项，4 项按默认配置跳过，两个 Edge 用例通过。 [合成验收入口](../../../viewer/tests/rinex-weight-holdout.cjs)

用已授权的 Delft 2024-05-11 00:00–00:15 GPST 的 900 个 RINEX 实测历元核验缺姿态条件。沿用既有 EPN 固定天线点时，15 个精确匹配的历元可评分。负对照声明一条非零杆臂，所有参考记录均不附姿态，900 条参考记录被排除，评分从 15 降至 0，主位置数组逐历元一致。诊断杆臂属于合成输入，旋转后的参考坐标、速度及排除计数为派生量。本项未新增拟合量。 [原件摘要、模块摘要与对照结果](comparison.json)

## 公开动态候选

香港理工大学 UrbanNav 文档提供车载双频 RINEX、独立 SPAN-CPT 后处理参考、对时方法与机架外参。中度遮挡组有一个 F9P 文件的已知掉线区段，试验需把档案缺测和现场遮挡分别记录。候选原件尚待授权和核验，特别是 GNSS 接收机钟差字段、参考解质量、实际输出参考点及姿态可用性。 [UrbanNav 数据说明](https://github.com/IPNL-POLYU/UrbanNavDataset) · [参考与对时论文](https://ira.lib.polyu.edu.hk/bitstream/10397/109598/1/navi.602.full.pdf#page=11) · [机架外参](https://github.com/IPNL-POLYU/UrbanNavDataset/blob/master/UrbanNav-HK-Medium-Urban-1/extrinsic.yaml) · [已知缺测区段](https://github.com/IPNL-POLYU/UrbanNavDataset/issues/11)

```powershell
node --max-old-space-size=3072 logs/gnss-field/reference-lever-arm-20261216/replay.mjs
```
