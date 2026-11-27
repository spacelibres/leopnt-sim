# Changelog

This file records the Rust unpacking implementation for the Starlink Ku-band
downlink. Version numbers are semantic and start at the smallest version,
`0.0.0`; `0.0.1` is the first patch increment. The entries record what changed,
what was actually verified, and what remains outside the implementation.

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
