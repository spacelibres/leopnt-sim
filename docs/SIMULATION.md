# Simulation, receiver feasibility, H3 LOD, and MapLibre data

This document covers the `scenario`, `simulation`, `h3lod`, and `maplibre`
modules and the `starlink-scenario` / `starlink-simulate` binaries.  None of
them changes a default decode, Doppler, or localization result.

## 1. What the 250 MS/s capture is

The published capture is 12,500,000 complex samples at 250 MS/s (50 ms),
interleaved little-endian `i16` I/Q.  The nominal 240 MHz grid uses a 1024-point FFT and a 32-sample cyclic prefix.
The receiver resamples the input to 480 MS/s and uses FFT 2048 and CP 64. The nominal layout has 750 frames/s, 302 occupied
slots, 1020 loaded carriers (16 edge pilots, 1004 non-pilot resources), and
301,200 non-pilot resources across slots 2–301.

`CaptureStructure::published()` in `src/simulation/` repeats those constants
from `src/iq.rs` and `src/grid.rs` and validates their arithmetic relations.

The capture decodes `STARLINK-31848` from the Code 5 fleet field and reports
GPS time; it does **not** contain a receiver coordinate, receiver clock state,
absolute receiver TOA, or a second satellite/beam.

## 2. OCM time mismatch

Use one `--ocm` per supplied file. The static and moving receiver reports
both include `orbit_coverage`. It can also be evaluated without a receiver:

```sh
target/release/starlink-scenario --ocm data/ephemerides/STARLINK-31848.txt \
  --ocm data/ephemerides/STARLINK-38122.txt --json
```

For the local 2026-11-28 snapshot the printed CARTPV rows yield:

| Object | First UTC | Last UTC | Distinct state epochs |
| --- | --- | --- | ---: |
| STARLINK-31848 | 2026-11-27T22:43:42Z | 2026-12-04T22:43:42Z | 10,081 |
| STARLINK-38122 | 2026-11-27T22:48:42Z | 2026-12-04T22:48:42Z | 10,081 |

There are 10,086 instants in the union, of which 10,076 contain both named
objects. The shared interval starts at 2026-11-27T22:48:42Z and ends at
2026-12-04T22:43:42Z. Classification: object names and source epochs are
decoded from local OCM metadata and rows. Counts are derived by comparing UTC
instants at nanosecond precision. UTC strings with equivalent fractional
padding match. Downloads can change these figures; rerun on the files in use.

The reference IQ's first decoded message converts to 2025-01-22T02:09:21.258466222Z
and its last to 2025-01-22T02:09:21.307798837Z. These message epochs precede the
local orbit coverage. The first-sample receiver UTC, UAV pose, uncertainty and
concurrent channel observations are unavailable. Orbit coverage alone yields
no ground fix or simultaneous reception count. Capture-time ECEF states are
available in [the Code 5 report](250msps_code5_summary.json).

## 3. Full constellation display: TLE is display-only

An OCM file covers the named object and printed epochs it contains. For a
shared sky view a loaded object needs a state at the selected instant. The
viewer also supports an optional separate display layer:

* TLE/SGP4 is used only to draw the full constellation;
* TLE positions carry `provenance = display_only` and are never passed to
  `scenario`, `simulation`, `doppler`, rank, or localization code;
* the selected satellite is removed from the TLE point layer and displayed
  from its exact OCM epochs;
* TLE input is external (`--tle PATH_OR_URL` or `?tle=URL`); no catalogue is
  bundled;
* SGP4 returns TEME and the display layer rotates it with the AFSPC
  sidereal-time expression in `sgp4`.  It is not an OCM replacement and does
  not include EOP/UT1 or polar-motion corrections.

## 4. Signal planning and passive receiver replay

The static plan computes range, geometric delay, elevation and range rate at
one printed OCM state. The remaining frame offsets are a nominal schedule.
Their physical geometry and Doppler are null because there is no matching
state at those instants. A supplied carrier in the configured 10.7–12.7 GHz
band enables a diagnostic anchor Doppler. The capture metadata reports an uncertified centre frequency. Independent tuning calibration is unavailable. The plan cannot synthesize a new transmission from an orbit.

For an actual receiver run, replay an existing 50 ms IQ window directly:

```sh
set -o pipefail
target/release/starlink-simulate replay --iq data/Starlink_Downlink_IQ_250MSps.bin |
  target/release/starlink-unpack capture250 --iq - --quiet --summary-json reception.json
```

The sender checks the entire window before writing its original bytes. The
receiver validates the size, hashes the bytes it reads, then runs its normal
demodulator. Single-window pacing follows the pipe consumer. The SigMF stream entry point supports bounded continuous processing, optional nominal replay pacing, and source-declared segment time tags.
The flight command evaluates moving receiver poses and both FEM interfaces.
See [无人机接收与有限元接口](UAV.md).

## 5. Receiver geometry and the centimetre question

`starlink-scenario` places a caller-supplied WGS84 receiver, evaluates OCM
`CARTPV` states only at printed epochs, and reports:

* elevation, azimuth, range, and geometric range rate;
* exact epoch-matched covariance diagonal, when the OCM declares kilometre
  `COV_UNITS` and a recognised ordering;
* the theoretical rank and GDOP of a pseudorange `[x, y, z, clock]` design
  matrix for the loaded satellites;
* the loaded-set visible count at exactly shared epochs.

The signal planner exports the dimensionless derived design rank under
`theoretical_geometry.best_design_rank`. With zero receiver observations,
`localization.rank` is zero and `localization.position` is null. A rank-four pseudorange geometry is a
theoretical condition, not a fix.  The centimetre block is always
`status = unavailable`, `min_satellites = null`; missing inputs include carrier
phase, integer ambiguities, receiver clock/TOA, precise satellite clocks,
precise orbits, atmospheric corrections, and simultaneous multi-satellite
measurements.

The textbook minimum of four satellites applies to a standalone 3D position
plus receiver clock with pseudoranges.  It does not establish centimetre
accuracy.  The OCM covariance in the fetched `STARLINK-38122` file has about
1 m one-sigma position components at the first epoch, before any receiver
error, atmosphere, clock, or carrier-phase term.

## 6. Earth, time, and frames

* WGS84 defining constants only (`a`, `f`, derived `b`, mean radius).
* OCM frames are used as declared (ITRF2000 in the current files).
* `stkcraft-time` and the bundled NAIF LSK provide UTC → TAI → ET.
* No EOP, UT1, polar motion, precession/nutation, solar ephemeris, or inertial
  Earth rotation is available.  The viewer therefore renders the Earth-fixed
  frame and labels the display light as a lamp, not the Sun.
* H3 boundaries are computed with the official `h3o` implementation and
  converted to WGS84 surface points for display; H3 itself is defined on its
  spherical model.

## 7. H3 LOD

`src/h3lod.rs` chooses an H3 resolution from the pinhole-camera ground sample
distance `2 h tan(fov/2) / viewport_px`, multiplied by a requested pixels per
cell, and the published H3 average edge length.  The selected level is the one
whose edge length is closest in log space.

Cells are a `grid_disk` cover around the receiver (or camera nadir), bounded by
`max_cells`.  H3 grid distance is not a metric distance; the cover is a display
cover, not an exact geodesic disk.

## 8. MapLibre data

`src/maplibre.rs` validates MapLibre-compatible XYZ/TMS raster tile templates,
subdomains, zoom ranges, and required attribution.  It performs Web Mercator
tile arithmetic but bundles no provider or style.

The web viewer includes a MapLibre GL JS overlay in `viewer/web/index.html`
and textures the Bevy globe with the same MapLibre-compatible OpenStreetMap
raster tiles.  The globe uses a Web-Mercator atlas, with tile zoom selected
from the orbit camera distance (z0-z4); completed levels are cached.  Its
style and tiles are fetched at runtime; no map data is compiled into the
viewer.  Keep the provider's attribution visible and follow its terms.  The
basemap is `display_only`; a failed tile is a reported hole, never a filled
value, and no map value enters a scenario or localization result.

## 9. Data loading

All mission data is external at runtime:

* `starlink-ephemeris fetch` writes OCM files under `data/ephemerides/`
  (git-ignored);
* `starlink-scenario` / `starlink-simulate` take `--ocm` paths;
* the viewer takes `--ocm` / `?ocm=` for the selected satellite and
  `--tle` / `?tle=` for the display-only full constellation;
* MapLibre fetches its style/tiles;
* the 250 MS/s IQ file remains `data/Starlink_Downlink_IQ_250MSps.bin`.

No `include_str!` or `include_bytes!` embeds any of these in production code.
