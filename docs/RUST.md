# Rust unpacking implementation

This crate implements the documented unpacking layers of
`docs/Starlink_Downlink_Analysis_EN.md` in Rust. It starts at semantic version
`0.0.0`. The decoder itself is dependency-free; the only external crate is the
pure-Rust `h3o` implementation of Uber's official H3 grid, used solely to
convert a decoded ground point into H3 cell indexes.

## Scope

Implemented and tested against the repository's validated tables:

| Layer | Module | Contents |
| --- | --- | --- |
| Bit order | `bits` | MSB-first words, LSB-first header fields, hex parsing |
| Raw input | `iq` | little-endian interleaved int16 I/Q |
| Resource grid | `grid` | `(s, q, k)`, `a(k)`, pilots, DC nulls, inclusive ranges |
| PN reference | `pn` | PN15 period 32767, offsets 16327/16320, four phases |
| BPSK | `bpsk` | hard decisions after reference removal |
| Convolutional code | `conv` | rate-1/3, K=7, `(155,123,137)₈`, Viterbi, zero tail |
| Code 5 QC-LDPC | `code5` | frozen 8×16 base support, H/P, encoder, syndrome, min-sum |
| Code 5 records | `code5::record` | descrambling, directory/CRC24, state/GPS/counter/fleet, records, tail |
| CRC | `crc` | polynomial mask `0x4D`, init `0xFF`, MSB-first |
| PDU header | `header` | 16-bit prefix, `D × 20`-bit pairs, padding, CRC |
| Allocation | `allocation` | `ceil(Nc/bc)`, code-5 unit, F250 working map |
| Frame orchestration | `frame` | PN → BPSK → Viterbi → CRC → header → map; unique output-polarity search |
| Dataset | `dataset` | quote-aware readers for the two CSV tables |
| Validation | `validation` | dataset-wide consistency report |
| FFT | `fft` | reusable radix-2 forward/inverse transform |
| Resampling | `receiver::resample` | 48/25 polyphase, 6145-tap Kaiser low-pass |
| Sync | `receiver::{pss,acquisition}` | PSS template, repetition detection, five aliases |
| OFDM capture | `receiver::ofdm` | sinc interpolation, 2048-FFT, loaded carriers |
| SSS | `receiver::sss` | frozen 1024-symbol QPSK table with provenance |
| Equalization | `receiver::equalize` | SSS channel, pilot phase/gain, PN15 removal |
| Pilot phase | `receiver::pilot` | 16-pilot coherent common phase, clock-slope removal, frequency/rate, coherence |
| Doppler geometry | `doppler` | H3-initialised range-rate fit, nuisance elimination, observable rank and 1σ axes |
| Integrity | `AGENTS.md`, `data_status` | mandatory no-fabrication rules and per-field provenance categories |
| Soft headers | `receiver::header` | soft Viterbi, prefix/descriptors, admission |
| Capture pipeline | `receiver::capture` | IQ → frames → Code 5 → records → JSON/Markdown |
| Geodesy | `geodesy` | WGS84 ECEF → geodetic, ellipsoid residual, radius |
| NAIF geometry | `naif` | in-memory WGS84 PCK, Geocalc PLANETODETIC, analytic rates, cross-check |
| H3 grid | `h3grid` | Uber H3 cell matches, centre coordinates, resolutions, cell area and boundary radius |
| GPS time | `gps` | GPS → TAI → UTC/TT/ET with `stkcraft-time` and the NAIF LSK |
| CLI | `bin/starlink-unpack` | `validate`, `header`, `pn`, `map`, `code5`, `capture250`, `version` |

## What is deliberately not claimed

* **Application semantics.** Code 5 words, directories, records, ECEF state,
  GPS, counters, fleet number, selector, and tail slots are decoded bit for
  bit. The business meaning of reserved/version bits, second-record entries,
  and some later-record types is still unpublished and is not invented.
* **Absent transmissions.** The 250 MS/s file covers 50 ms (9 complete frames
  and 1 truncated candidate). Frames, optional record types, or payloads not
  transmitted in that window cannot be recovered from this file.
* **Code-5 FEC.** The 1024×2048 matrix `H` is reconstructed from Figure 12(a)
  of the paper: eight base rows × sixteen 128-bit blocks. Its rank, `Hp`
  invertibility, row weight six, and column weights 2/3/4 are validated in
  Rust. The crate derives `P`, encodes, checks syndromes, and runs normalized
  min-sum decoding. The circulant convention matches the reference
  implementation's `figure12_shifts.json`:
  `column = b·Z + (r + shift) mod Z`.
* **Code-5 records.** The crate implements the reference bit-level layout:
  PN15 descrambling (phase 21465, byte reversal), directory tags and padding,
  affine CRC24 (`0x11F21C5`, seed `0xF4CAD4`, residue `0x530AC1`), the 7-byte
  first-record structure and optional variant, second and later records, ECEF
  state, GPS 32 s + 30 ns, frame counter, fleet number, selector, optional IDs,
  and the 69-byte tail. See [`CODE5.md`](CODE5.md).
* **Pilot phase and Doppler.** `receiver::pilot` divides the 16 edge pilots by
  the raw SSS channel and their PN15 reference, removes the clock-induced phase
  slope across the two edge groups, coherently sums the pilots per slot, unwraps
  the common phase, and fits a line. This gives the cleanest baseband carrier
  frequency and its uncertainty. The cross-frame Doppler rate is a `1/σ²`
  weighted fit of the measured frequency against GPS time. The pilot phase is
  not the third PDU header; it is the dedicated pilot subcarrier phase.
* **Time calibration and geometry.** Time uses `stkcraft-time` 0.2.1:
  GPS is converted to TAI exactly (`GPS = TAI - 19 s`), then to UTC, TT and
  TDB/ET with the bundled NAIF `naif0012.tls` LSK.  Geometry uses
  `stkcraft-geocalc` 0.2.2: an in-memory PCK built from the project's WGS84
  `a` and `b`, NAIF body 399, and the `PLANETODETIC` state representation with
  analytic coordinate rates.  No TLE, external PCK, or 480 MS/s data is read.
  `naif_checks` publishes the difference between Geocalc and the project's own
  WGS84 conversion.
* **Absolute RF Doppler.** The pilot phase measures the baseband carrier offset,
  which contains both satellite Doppler and receiver local-oscillator offset.
  Without external RF tuning data the two cannot be separated; the project
  reports the measured frequency and rate, not an absolute RF Doppler.
* **No fabricated data.** The mandatory rules are in [`AGENTS.md`](../AGENTS.md).
  Every JSON now carries `data_status`, which lists decoded, measured, derived,
  fitted-nuisance, and unavailable fields.  A missing measurement is `null`
  with a reason; a fitted Doppler scale is `fitted_nuisance`, not the RF
  carrier.  The tests assert the underdetermined/unavailable path.
* **Doppler geometry.** `doppler` starts at the decoded H3 beam centre,
  models `f = offset + scale * range_rate`, eliminates the unknown offset and
  (when the carrier is not supplied) the scale, and reports the observable
  ground directions with their 1σ.  For this 50 ms single-satellite capture the
  free-scale rank is 0; with a fixed carrier it is 1.  A two-dimensional
  Doppler fix is not claimed because the data do not observe it.
* **Capture JSON v2.** File-backed reports hash the IQ bytes used for decoding.
  In-memory reports have null file identity. Actual H3 IDs and resolutions
  are null, and `matching_cells` lists the derived candidates. The pilot
  `gps_time_series_ns` array now contains exact integer nanoseconds from the
  GPS epoch. The previous array contained floating-point offsets from the
  first paired frame. Per-frame decoded seconds and nanoseconds remain available.
  The library exposes `Option` for `FrameReport::sampling_scale`,
  `FrameReport::last_observed_slot` and the result of `doppler::range_rate`.
* **Receiver localization.** The capture gives the satellite state and the beam
  centre, not the receiver.  Without receiver coordinates, absolute TOA, a
  receiver clock, the beam footprint, or a second satellite, an exact receiver
  fix is not claimed.  `localization` publishes the beam centre and the H3 cell
  scales (area and boundary radius) and states
  `exact_receiver_position_recoverable = false`.
* **Code-5 upper experiments.** The future-slot bitmap, preview-record lane
  transform, and blind extent search from E138–E142 are not ported; their input
  fields are parsed.
* **Later MCS encoders.** Units for indices 57, 66, 70, 71, and 85 reproduce the
  F250 working map, but the project explicitly labels them conditional. MCS 92,
  88, and 78 appear in F251–F253 and are intentionally unsupported.
* **Binary suffix semantics.** The terminal BPSK region is mapped but its
  generation and purpose are not interpreted.

## Usage

```sh
cargo test
cargo run -- validate data
cargo run -- header --blocks 2 --words '0x3048A020;0x000000AD'
cargo run -- pn --slot 17 --carrier -512
cargo run -- map --data-dir data --frame F250
cargo run --release -- capture250 --iq data/Starlink_Downlink_IQ_250MSps.bin
cargo run -- version
```

`validate` expects `pdu_headers_9.csv` and `frames_9.csv` in the given
directory. The default is `data`.

Code 5 has its own commands:

```sh
cargo run -- code5 structure
cargo run -- code5 encode --hex <256 hex chars>
cargo run -- code5 syndrome --hex <512 hex chars>
cargo run -- code5 decode --bits '0101...'
cargo run -- code5 record --hex <N×512 hex>
cargo run -- code5 record --systematic-hex <N×256 hex>
cargo run -- code5 descramble --hex <512 hex>
cargo run -- code5 fields --hex <record payload, 256 hex> [--order big|little]
cargo run -- code5 crc --hex <directory prefix>
```

The 250 MS/s receiver has its own command:

```sh
cargo run --release -- capture250 \
  --iq data/Starlink_Downlink_IQ_250MSps.bin \
  --json out/250msps.json --report out/250msps.md
```

See [`250MSPS.md`](250MSPS.md) for the decoded 250 MS/s results and the
explicit list of information that is not present in that file.

## Validation summary

`cargo run -- validate data` reports:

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

`map --frame F250` reproduces the nine rows and the 301,200-symbol total of the
published working map, including the 1,912-symbol binary suffix.

`capture250` on the published 250 MS/s file reports:

```text
candidates=10 complete=9 h1_crc=10 h2_crc=10 code5_words=38 \
clean=38 converged=38 changed_bits=0 records=10
```

All 38 Code 5 words have zero initial parity disagreements and min-sum changes
zero bits; all 10 directory CRC24 checks pass. See [`250MSPS.md`](250MSPS.md).

The same records give the satellite WGS84 ellipsoid height (445702.2358280681 m
to 445702.5500489827 m) and the 192-bit H3 ground vector
`(-731363.0865742076, -5463857.085782833, 3197359.344471972) m`, which lies on
the WGS84 ellipsoid at
`30.281491407582017 deg, -97.62399308353095 deg, 0 m`.  These are conversions
of decoded Code 5 bytes using only WGS84 constants; no TLE or external
catalogue is read.  Every emitted float is the full shortest round-trip form
of the underlying `f64`; no value is rounded for display.

The same ground vector is an **Uber H3 cell centre**.  Official H3 indexing gives
r=6 `86489e227ffffff` (coarsest match); resolutions 6–15 share the same centre
(`87489e220ffffff` … `8f489e220000000`), so the vector alone cannot choose the
resolution.

The complete per-word JSON is [`250msps_code5_full.json`](250msps_code5_full.json):
10 frames, 38 Code 5 words, full 2048-bit codewords, 1024-bit systematic blocks,
per-frame satellite/H3 geometry, H3 cells, positioning checks, and a 91-entry
Chinese `field_guide`.  The focused five-item JSON is
[`250msps_code5_summary.json`](250msps_code5_summary.json): `STARLINK-31848`,
GPS seconds/nanoseconds/UTC, ECEF position/velocity, two heights, and the Uber
H3 beam centre.

## Version

The local project's package version is `0.0.6` (`Cargo.toml` and
`starlink_downlink::VERSION`). See the [local V0.0.6 release](versions/V0.0.6.md).

The upstream unpacker history starts at `0.0.0`. Its `0.0.1`
added the validated unpacking layers, `0.0.2` added Code 5 FEC/fields, `0.0.3`
added the full Code 5 byte-record parser, `0.0.4` aligned the reverse-tag
variant naming, `0.0.5` added the 250 MS/s RF receiver and full-capture decode,
`0.0.6` added WGS84 satellite height and the H3 ground vector, `0.0.7` added
the complete explained JSON, `0.0.8` added Uber H3 cell indexing, `0.0.9`
added the focused five-item summary JSON, `0.0.10` restored the counter and
its 4/5 hop stepping, `0.0.11` replaced the ad hoc 6371 km sphere with the
WGS84 mean radius `(2a + b)/3`, and `0.0.12` removed all fixed-precision
formatting so every emitted float is the exact round-trip `f64`; `0.0.13` added
the clean 16-pilot common-phase frequency and cross-frame Doppler rate, and
`0.0.14` moved time calibration to `stkcraft-time` (NAIF LSK) and geometry to
`stkcraft-geocalc` (NAIF PCK/PLANETODETIC), `0.0.15` quantified the
localization limit from the beam centre and H3 cell scales, and `0.0.16` added
the Doppler/geometry observability solve with H3 as the initial point; `0.0.17`
added the mandatory no-fabrication rules and `data_status` provenance.
Upstream version `0.0.22` adds dynamic satellite handover and joint Code 5 positioning
from the simulated airborne receiver. Run `cargo run --locked --bin starlink-unpack -- version`
to check the compiled package version. The full history is in the
[repository changelog](../CHANGELOG.md).
