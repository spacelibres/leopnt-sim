# Rust unpacking implementation

This crate implements the documented unpacking layers of
`docs/Starlink_Downlink_Analysis_EN.md` in Rust. It starts at semantic version
`0.0.0` and has no external crate dependencies.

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
| CLI | `bin/starlink-unpack` | `validate`, `header`, `pn`, `map`, `code5`, `version` |

## What is deliberately not claimed

* **RF front end.** PSS/SSS timing, 250 → 240 MHz resampling, channel
  estimation, carrier/sampling-offset tracking, and pilot weighting are not
  published with enough detail in this repository. The `frame` module therefore
  accepts either hard coded bits or a closure returning an already equalized
  observation for a `Resource`.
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

## Version

The package version is `0.0.4` (`Cargo.toml` and
`starlink_downlink::VERSION`). The initial implementation was `0.0.0`; `0.0.1`
added the validated unpacking layers, `0.0.2` added Code 5 FEC/fields, `0.0.3`
added the full Code 5 byte-record parser, and `0.0.4` aligned the reverse-tag
variant naming. Full records are in the repository-level
[`CHANGELOG.md`](../CHANGELOG.md).
