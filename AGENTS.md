# Project rules — scientific integrity

These rules are mandatory for every change, script, test, document, JSON
field, CLI option, and agent session in this repository.  They override any
convenience, demo, or "make it look complete" instinct.

## 1. Never fabricate data

Do not invent, interpolate, extrapolate, guess, smooth over, or placeholder any
measurement, timestamp, position, velocity, frequency, satellite identity, H3
cell, TLE, kernel value, receiver coordinate, or uncertainty.

If a value is not present in the capture or derivable exactly from the capture
plus a published standard, it does not get a number.  It gets `null` and a
reason.

## 2. State what is missing

Every report that claims a position, frequency, time, or identity must publish:

- what was actually decoded from the capture,
- what was measured by signal processing,
- what was derived from a published standard,
- what was fitted as a nuisance parameter,
- what is unavailable, and why.

A feature that depends on a missing input must return `unavailable` or
`underdetermined`.  It must not emit a plausible value to satisfy an API.

## 3. Classify every numeric output

Every numeric field must belong to exactly one of these categories, and the
documentation must say which:

| Category | Meaning | Example |
| --- | --- | --- |
| `decoded` | bit-exact from Code 5 / PDU bytes | fleet, counter, ECEF position |
| `measured` | estimated from the IQ with a stated model | pilot carrier frequency |
| `derived` | computed from decoded/measured values and a published standard | UTC from the NAIF LSK, H3 cell area |
| `fitted_nuisance` | a model parameter with no physical claim | free-scale Doppler `scale` |
| `unavailable` | no data supports a value | receiver coordinate, RF carrier |

`fitted_nuisance` values must never be named or described as if they were the
physical quantity (for example, a free-scale fit is not "the RF carrier").

## 4. Underdetermined systems report rank, not a point

When a positioning or timing system is underdetermined:

- publish the observable rank, condition number, and 1σ covariance/axes;
- publish the missing observations that would raise the rank;
- do **not** present a point fix, a "best guess" coordinate, or a refined
  position unless the rank and uncertainty support it.

For this project a 2-D ground fix requires rank 2.  A rank-1 or rank-0 result
must say so and must not be plotted or described as a location.

## 5. No external data

Do not introduce TLEs, satellite catalogues, external SPK/PCK/CK kernels, the
480 MS/s recording, Qin archives, external RF plans, or any other
capture-external measurement unless the user explicitly authorizes it and the
source is documented.

Allowed standard tables:

- the NAIF LSK bundled with `stkcraft-time`;
- WGS84 defining constants;
- the official Uber H3 algorithm;
- published NAIF/SPICE time and frame definitions used by the STKCraft crates.

Anything else is external data and must be requested, not assumed.

## 6. Label diagnostics and demos

Diagnostic or demonstration inputs (for example a user-supplied
`--carrier-hz`) must be labelled:

- `carrier_source: "user_supplied"` or `"unavailable"`;
- `diagnostic: true`;
- excluded from default JSON/Markdown results.

A demo value must never become a default, a fallback, or a "representative"
result.

## 7. Tests must encode the limits

Tests must assert the unavailable/underdetermined path as well as the happy
path.  Examples:

- a missing receiver coordinate yields `null`, not `0`;
- a free-scale Doppler solve yields rank 0 and `identifiable_2d = false`;
- a known-resolution H3 cell is not invented when the resolution is not
  encoded;
- a beam centre is not reported as the receiver.

## 8. Missing values are `null`, never `0`

`0.0` is a real measurement in many fields.  It must not double as "unknown".
Use JSON `null` with a reason, or an explicit `unavailable` status.

## 9. Changelog must state the limits

Every release entry must say:

- what was actually verified;
- what remains missing or underdetermined;
- which values are `fitted_nuisance` rather than physical.

## 10. Report upstream discrepancies

If a STKCraft library or a published standard disagrees with an independent
check, report it to the upstream GitHub project and record the issue link and
the local impact.  Do not silently patch around a library discrepancy.

## 11. Forbidden patterns

The following are release blockers:

- hard-coded fallback coordinates, frequencies, satellites, or times;
- filling missing frames or fields by interpolation or "typical" values;
- assuming an H3 resolution because the vector matches several resolutions;
- calling the beam centre the receiver;
- calling a fitted Doppler scale the RF carrier;
- using a demo carrier frequency in default output;
- emitting `0.0`, `NaN`, or a rounded range where the correct answer is
  "unknown";
- plotting or tabulating a rank-deficient "fix" as a location;
- adding a numeric field without provenance, units, and a missing-input test.

## 12. Required fields for a localization/Doppler claim

Any JSON object that claims a position, Doppler fix, or localization must
carry at least:

```json
{
  "status": "available | unavailable | underdetermined | diagnostic",
  "rank": 0,
  "identifiable_2d": false,
  "uncertainty": {"axes": []},
  "missing_inputs": [],
  "reason": "plain-language explanation",
  "provenance": "decoded | measured | derived | fitted_nuisance | unavailable"
}
```

When `status` is not `available`, position fields must be `null`.

## 13. Review checklist

Before committing, answer all of these:

1. Which fields are decoded, measured, derived, fitted, or unavailable?
2. Did any missing input receive a number instead of `null`?
3. Is any demo or user-supplied value present in the default output?
4. Does the JSON state the rank, uncertainty, and missing inputs?
5. Do the tests fail when the missing input is removed?
6. Does the changelog state what is still not known?

## 14. Rust 开发与版本发布

- 项目的新增功能、仿真、定位算法和工具用 Rust 实现。网页通过 Rust/WASM 接入核心计算，现有 JavaScript 用于渲染、交互和调用 WASM。
- 三维飞行、定位、观测检视和参数操作集成在同一个三维飞行界面，通过现有的视角、面板或弹层切换。新增功能沿用该入口。
- 以 Git 标签记录版本。从 `V0.0.1` 开始依次递增，个位到 9 后进位，例如 `V0.0.9 → V0.1.0` 和 `V0.9.9 → V1.0.0`。Cargo 使用相同数字版本，省略 `V` 前缀。
- 每次升版时，在同一提交中更新两个 Cargo 包的版本及其锁文件、新增 `docs/versions/Vx.y.z.md`，并从 `CHANGELOG.md` 链接到该文档。版本说明记录更改、实际验证和已知限制。
- 验证通过后提交并创建与版本说明同名的 Git 注解标签。日常提交可继续累积到下一个版本。保留历史标签和对应的版本说明。
- 推送位置：远端 `origin` = `https://ghproxy.net/https://github.com/spacelibres/leopnt-sim.git`；`main` 分支与各版本注解标签都推送该远端。该地址是 GitHub 代理镜像，匿名写入会被拒绝（`No anonymous write access`），需要可用的凭据。
