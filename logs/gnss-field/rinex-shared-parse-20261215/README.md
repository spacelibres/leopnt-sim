# RINEX 四组传播对照回放耗时

本机 Node 调用三维页使用的 Rust/WASM 解算入口，传入同一批 Delft 原始 OBS、DLR 广播 NAV、已核对的固定站参考和 KNMI 气象。全天采用 30 s 原始观测共 2,880 个历元。短段取 1 Hz 原件的前 60 个记录历元。两个版本均用 15° 主仰角、5° 回退及 20 m 伪距残差门限。 [Delft 参考与气象](../storm-2024132/README.md) · [1 Hz 原件](../velocity-2024132/README.md)

计时从向 WASM 写入结构化请求前开始，到解析 JSON 报告后结束。每组先分别预热一次，随后运行五个配对试次，交替使用新旧版本的执行顺序。计时使用主机单调时钟，P50 与 P95 为最近秩。三个对照的导出摘要各自与对应基线完全相同。完整原件摘要、各次耗时、软件运行环境及报告摘要见记录。 [原始计时](benchmark.json)

在仓库根目录运行。基线是实施共用解析前的 WASM，候选与本轮安装到查看器的 WASM 相同。复算脚本在各次调用后核对报告摘要。

```powershell
$baselineWasm = 'target/browser-receiver-a8aee002354285f158ccba42cd04578087d3400d590b5a9751d0c08ce97b70d9.wasm'
$candidateWasm = 'target/browser-receiver-rinex-shared-parse.wasm'
node logs/gnss-field/rinex-shared-parse-20261215/compare.cjs $baselineWasm $candidateWasm target/rinex-shared-parse-benchmark.json
```
