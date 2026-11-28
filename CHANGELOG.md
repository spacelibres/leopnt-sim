# Changelog

This file records the Rust unpacking implementation for the Starlink Ku-band
downlink. Version numbers are semantic and start at the smallest version,
`0.0.0`; `0.0.1` is the first patch increment. The entries record what changed,
what was actually verified, and what remains outside the implementation.

## [Unreleased]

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

### Validation

* `cargo test -j 1 --test geospatial`: 13 tests pass.  The new test checks the
  edge selection against h3o's published average edge lengths (r0 1281.3 km,
  r1 483.1 km, r2 182.5 km).
* **The viewer change is source-level only.**  The Bevy build and the
  `--shot` screenshot were interrupted before they finished, so the circle
  rendering, the new status text, and the removal of the zoom-based level have
  not been compiled on this machine.  Do not treat `viewer/screenshot.png` as
  evidence for this change; it still shows the 0.0.21 cell cover.

### Limitations

* The circle is the elevation-mask visibility footprint, not an antenna beam,
  gain pattern, or sensor field of regard.  Starlink per-beam data is still
  not published in OCM/MANIFEST and is not invented here.
* Terrain, refraction, and ellipsoid flattening are outside the spherical
  footprint model.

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
