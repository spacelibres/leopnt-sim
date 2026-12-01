# Code 5 解析说明

本文把 `docs/CHANGELOG.md`、论文 Figure 12(a)，以及参考实现
[`spacelibres/StarlinkDownlinkAnalysis`](https://github.com/spacelibres/StarlinkDownlinkAnalysis)
中的 Code 5 位级参数整理成一条可执行解析链。Rust 实现已经覆盖到“系统字节 →
目录 → 记录 → 字段”，不再只做码字分割。

## 1. 已实现的解析链

```text
2048 个 BPSK 观测
      ↓ 硬判决
2048-bit Code 5 码字
      ↓ H 校验 / 归一化 min-sum 译码
前 1024 bit 系统位 + 后 1024 bit 校验位
      ↓ PN15 去扰（E029/E073）
128 字节系统块
      ↓ 目录与 CRC24（E091/E100）
目录 + 首记录 + 第二记录 + 后续记录 + 填充
      ↓ 字段解析（E094/E095/E096/E101/E137）
ECEF 状态、GPS 时间、帧计数、fleet number、可选 ID、倒计时
```

| 层 | 状态 | Rust 位置 |
| --- | --- | --- |
| QC-LDPC H/P | 已实现并结构验证 | `src/code5/fec.rs` |
| 编码 / syndrome / min-sum | 已实现 | `src/code5/fec.rs` |
| PN15 去扰 | 已实现 | `src/code5/record.rs` |
| 目录与 CRC24 | 已实现 | `src/code5/record.rs` |
| 首记录结构 | 已实现 | `src/code5/record.rs` |
| 第二/后续记录 | 已实现 | `src/code5/record.rs` |
| ECEF 状态、GPS、计数器、fleet | 已实现 | `src/code5/record.rs` |
| 尾部倒计时/可选 ID/tail slots | 已实现 | `src/code5/record.rs` |
| 未来时隙 bitmap / preview 变换 | 未实现 | 见 §8 |

## 2. 码参数与 QC 矩阵

| 参数 | 值 |
| --- | --- |
| `N` | 2048 |
| `K` | 1024 |
| `N − K` | 1024 |
| 码率 | 1/2 |
| 提升因子 `Z` | 128 |
| QC 基矩阵 | 8 行 × 16 个 Z-bit 块列 |
| 系统/校验分界 | 块列 0–7 系统，8–15 校验 |
| 基行重量 | 6 个非零块 |
| 列重量 | 2、3、4 |
| `rank(H)` | 1024 |
| `rank(Hp)` | 1024（可逆） |

### 2.1 基矩阵

`—` 为零块，`0` 为单位循环，其他数字为移位量。

| 行 | c0 | c1 | c2 | c3 | c4 | c5 | c6 | c7 | c8 | c9 | c10 | c11 | c12 | c13 | c14 | c15 |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 0 | 13 | — | — | — | — | — | 63 | 42 | 0 | 43 | — | — | 13 | — | — | — |
| 1 | — | — | — | 34 | — | 98 | 127 | — | 0 | — | — | 5 | — | — | — | 34 |
| 2 | — | 69 | — | — | 69 | — | — | 116 | — | 0 | 43 | — | — | 69 | — | — |
| 3 | — | — | 127 | — | 30 | 121 | — | — | — | — | 0 | 68 | — | — | 127 | — |
| 4 | 0 | — | — | — | 0 | — | — | — | 0 | — | — | — | 103 | 105 | 0 | — |
| 5 | — | 0 | — | — | — | 0 | — | — | — | 0 | — | — | — | 53 | 74 | 45 |
| 6 | — | — | 0 | — | — | — | 0 | — | — | — | 0 | — | 89 | — | 8 | 119 |
| 7 | — | — | — | 0 | — | — | — | 0 | — | — | — | 0 | 97 | 112 | — | 35 |

循环约定与参考实现 `experiments/E018/figure12_shifts.json` 完全一致：

```text
行 r、块列 b、移位 d：列号 = b·Z + (r + d) mod Z
```

### 2.2 生成矩阵

```text
H = [Hu | Hp]
Hp pᵀ = Hu uᵀ
pᵀ = M uᵀ,  M = Hp⁻¹ Hu
P = Mᵀ,  G = [I | P]
```

Rust 实现对 `[Hu | Hp]` 做 GF(2) Gauss–Jordan，把 `Hp` 化为单位阵，再转置得到
`P`；全部 1024 个系统基向量都验证 `G Hᵀ = 0`。

## 3. PN15 去扰

参考实现 E029/E073 的冻结模型为：相位 `21465`、正向递推、字节内反序、无极性翻转。
对 1024 个系统位 `r`：

```text
pn[r] = P[(21465 + (r XOR 7)) mod 32767]
byte[r/8] bit (r mod 8) = hard_bit[r] XOR pn[r]
```

也就是先按字节内倒序取 PN15，再按 LSB-first 打包成 128 字节。Rust 的
`descramble_hard_bits` / `descramble_codeword` 实现这一步。

## 4. 目录与 CRC24

### 4.1 目录

系统字节布局：

```text
[0]           目录长度 L（18..128）
[1]           0
[2..L-3)      以交替标签编码的记录长度
[L-3..L)      3 字节 CRC
[L..]         首记录、第二记录、后续记录、填充
```

交替标签：

```text
TAG_A = 01 f0 0f    后随 2 字节小端值，低半字节必须为 6，值右移 4
TAG_B = 10 00 ff 60 后随 2 字节小端值，不右移
```

条目数必须至少 2。奇/偶条目分别使用三字节/两字节填充描述，填充描述之后的字节
必须是 `ff` 直到目录 CRC。每个记录起点：

```text
start[0] = L
start[i+1] = start[i] + length[i]
total = L + sum(lengths) + padding
```

### 4.2 CRC24

参考实现 E091/E100 给出：

```text
poly      = 0x11F21C5  （含最高项）
seed      = 0xF4CAD4
residue   = 0x530AC1
bit order = 每字节 LSB-first
trailer   = 3 字节，big-endian 后逐字节反射
```

预测公式：

```text
view(prefix) = 每字节反射后按 big-endian 组成的整数
coded_zero   = view(prefix) << 24
value        = remainder(coded_zero XOR (seed << 8·(L)), poly) XOR residue
trailer      = value.to_bytes(3, "big") 后再逐字节反射
```

其中 `L = len(prefix)+3`。Rust 用显式 GF(2) 多项式长除法实现
`record::directory_crc24`，测试向量：

```text
prefix  = 18 00 01 f0 0f 36 0a 10 00 ff 60 15 00 01 f0 0f 26 0f 80 3e f0
trailer = 3d 69 c6
```

## 5. 记录字段

### 5.1 首记录

首记录从目录长度 `L` 开始。以下偏移均相对**记录起点**（不是系统块起点）。

| 位/字节 | 内容 | 说明 |
| --- | --- | --- |
| 0..6 | `00 46 ?? ?? 00 30 70` | 首记录 anchor |
| 11..25 | fleet number（15 bit） | 与 anchor 部分重叠 |
| 60..347 | 3 × binary64 位置 + 3 × binary32 速度 | 小端 IEEE 754 |
| 348..379 | GPS 秒（32 bit） | |
| 380..409 | GPS 纳秒（30 bit） | 必须 < 1e9 |
| 421..452 | 帧计数器（32 bit） | 低 14 bit 为 E137 读数 |
| byte 65 | selector | |
| bit 963 | 布局相关位 | `record[120] >> 3 & 1` |
| 66..span-69 | 7 字节可选记录 | 每项 `id = entry[2:4] LE` |
| 末 69 字节 | 尾部 | 见 §5.2 |

250 MS/s 的 10 帧计数器为 **6942 → 6979**，增量为 **5, 4, 4, 4, 4, 4, 4, 4, 4**。
增量 5 对应 6.667 ms，增量 4 对应 5.333 ms，分别接近标称 750 Hz 网格的 5 或 4 个周期；
平均计数率 **750.010921 Hz**。本录波计数小于 16384，所以 32 位读数与 14 位读数相同。
如果该计数器用于选频/跳频，则相邻记录的跳频索引相差 **4 或 5**；本文只从空口计数
和 GPS 时间证明这个步进，不引入外部跳频表。

状态偏移：

```text
position: 60, 124, 188   (binary64, little)
velocity: 252, 284, 316  (binary32, little)
```

首记录的 7 字节子结构：

```text
base = L + 66
4 条记录，每条 7 字节：
  tag[0:2] ∈ {403f, 40bf} 交替
  id       = bytes[2:4] LE
  ordinal  = byte[4]
标准布局：tags = [403f, 40bf, 403f, 40bf]，
          id[0]=id[1], id[2]=id[3], id[0] XOR id[2] = 1，
          ordinals = [0, 32, 64, 96]
reverse-tag 变体：tags 反序，id[0]=id[3], id[1]=id[2]；
          下一记录从 base+28 开始。

可选 header：下一记录从 base 开始。

```text
OPTIONAL_HEADER = 00 01 f0 0f 76 08 10 00 ff 60
AFTER_RECORDS    = 01 4a d6 9e 59 00 00 0a 80 5d
```

### 5.2 尾部

```text
tail = record[span-69 : span]
tail[9..33]  = H3 地面向量（3 × binary64，小端，WGS84 ECEF，单位 m）
tail[34..36] = 16-bit timing word, little
  countdown = (word >> 1) & 0x3f
  groups    = (word >> 9) & 7
  other     = word & ~0x0e7e
tail[36..44] = 8 个 future-slot 字节
tail[44..]   = 应全零
```

H3 向量的 24 字节从尾部偏移 9 开始，因此与 10 字节 `AFTER_RECORDS` 标记的最后一个字节
重叠；在 250 MS/s 录波中该重叠字节恒为 `5d`，而三组 binary64 仍能解析出落在 WGS84
椭球面上的点。三个分量：

```text
x = f64_le(tail[9..17])
y = f64_le(tail[17..25])
z = f64_le(tail[25..33])
```

250 MS/s 的 10 帧给出同一个 H3 点：

```text
ECEF = (-731363.086574, -5463857.085783, 3197359.344472) m
WGS84 = (lat 30.281491407582 deg, lon -97.623993083531 deg, h 0.000000000 m)
椭球残差 = 0.0
```

该点是 **Uber H3 蜂窝网格的 cell center**。用官方 H3 算法反算：

```text
r=6  -> 86489e227ffffff   (coarsest match)
r=7  -> 87489e220ffffff
r=8  -> 88489e2201fffff
r=9  -> 89489e22003ffff
r=10 -> 8a489e220007fff
r=11 -> 8b489e220000fff
r=12 -> 8c489e2200001ff
r=13 -> 8d489e22000003f
r=14 -> 8e489e220000007
r=15 -> 8f489e220000000
```

分辨率 6–15 共用同一个中心，所以单凭这 192 bit **不能区分分辨率**；报告把最粗的
r=6 放在第一位。H3 索引使用官方 H3 算法，不引入 TLE、卫星目录或外部测量数据。

卫星高度由首记录位 60..347 的三个 binary64 位置直接换算，不使用 TLE：

```text
WGS84 a = 6378137.0 m, f = 1/298.257223563
WGS84 b = a (1 - f) = 6356752.314245179 m
WGS84 mean radius = (2a + b)/3 = 6371008.771415059 m
250 MS/s 首帧：h = 445702.2358280681 m，末帧：h = 445702.5500489827 m
相对平均半径高度：446927.65611192025–446927.4280851772 m
```

### 5.3 第二记录

```text
marker = 08 5d
[2:4]  = 小端内长 size（8 或 16）
[4:4+size] = size/8 个 8 字节条目
最后 1 字节 = 0
```

### 5.4 后续记录

从目录 `start[2]` 开始。常见类型：

```text
type 01 / 03: counter = u32_le(payload[1:5]) >> 11
type 02:      field   = u32_le(payload[1:5])
```

### 5.5 倒计时

参考 E137：

```text
countdown(counter, period, phase, reload) =
  如果 counter mod period == reload: period
  否则: (phase - counter - 1) mod period + 1
```

## 6. Rust 用法

```sh
# 结构自检
cargo run -- code5 structure

# 1024 系统位 -> 2048 码字
cargo run -- code5 encode --hex <256 hex>

# 校验码字
cargo run -- code5 syndrome --hex <512 hex>

# 硬判决/擦除译码
cargo run -- code5 decode --bits '0101...?' --iterations 45 --eta 0.8

# 解析完整 Code 5 分配（N 个 2048-bit 码字，每个 512 hex）
cargo run -- code5 record --hex <N×512 hex>

# 已去扰的系统字节（128 字节的倍数）
cargo run -- code5 record --systematic-hex <N×256 hex>

# 只做去扰
cargo run -- code5 descramble --hex <512 hex>

# 目录 CRC24
cargo run -- code5 crc --hex <directory prefix>

# 裸记录 payload 的状态/GPS（偏移相对记录起点）
cargo run -- code5 fields --hex <256 hex> [--order big|little]
```

`code5 record` 输出目录、CRC、容量、首记录结构、ECEF 状态、GPS、计数器、
fleet number、第二/后续记录、倒计时、可选 ID、selector 和 tail slots。

## 7. 验证

当前 `cargo test`：

- H 结构：秩 1024、Hp 秩 1024、行重量 6、列重量 `2×512, 3×1024, 4×512`。
- 生成矩阵：全部 1024 个基向量满足 `G Hᵀ = 0`。
- 编码/译码：无噪声、单 bit 翻转、单擦除均可恢复。
- 去扰：全零硬判 → 参考 PN15 字节 `03f60834...`。
- CRC24：参考向量 → `3d69c6`。
- 目录：两种终止形式、长度/起点/填充、损坏控制。
- 首记录结构：标准布局、reverse-tag 变体、可选 header、anchor/ordinal/id 规则。
- 第二/后续记录：`08 5d` 包装、8 字节条目、type 01/03 计数器。
- 倒计时与 tail resource 映射。
- 完整 256 字节合成分配：目录、CRC、状态、GPS、计数器、fleet、第二记录、
  timing、selector、bit 963、padding 全部解析。

这些测试验证的是实现与参考位级规范，不是对新的空口捕获重新解码。仓库仍没有
250 MS/s 捕获的 Code 5 硬比特，因此没有重新跑 38 个 UT 码字。

## 8. 仍未实现的上层实验

参考实现还有更上层的 E138–E142：未来时隙 bitmap、preview 记录的 lane 变换、
记录内部长度/终止标记的盲搜索、窄带投影等。这些依赖更多实验产物和拟合参数；
本仓库实现了它们的输入字段（倒计时、tail slots、record_bit_963、可选 ID），
但没有把 lane 变换和盲搜索硬编码。

## 9. 参考位置

- 论文 Figure 12(a)：Code 5 的 8×16 QC 基矩阵。
- `spacelibres/StarlinkDownlinkAnalysis/experiments/E018/figure12_shifts.json`：循环约定。
- `E029`/`E073`：PN15 相位 21465、字节内反序。
- `E091`：目录 CRC24 参数 `0x11F21C5 / 0xF4CAD4 / 0x530AC1`。
- `E094`/`E095`：状态位段与 GPS 32+30 拆分。
- `E100`：目录标签、记录长度、填充。
- `E101`：第二记录与 type 01/03/02。
- `E137`：倒计时、selector、可选 ID、tail slots。
- `E078`：首记录 anchor/4×7 子结构、reverse-tag 变体与可选 header。
- `E096`：fleet number 位段。
