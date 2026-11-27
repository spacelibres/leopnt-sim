# Simulation, receiver feasibility, H3 LOD, and MapLibre data

This document covers the `scenario`, `simulation`, `h3lod`, and `maplibre`
modules and the `starlink-scenario` / `starlink-simulate` binaries.  None of
them changes a default decode, Doppler, or localization result.

## 1. What the 250 MS/s capture is

The published capture is 12,500,000 complex samples at 250 MS/s (50 ms),
interleaved little-endian `i16` I/Q.  The receiver processes a 240 MHz grid
with a 1024-point FFT and a 32-sample cyclic prefix, 750 frames/s, 302 occupied
slots, 1020 loaded carriers (16 edge pilots, 1004 non-pilot resources), and
301,200 non-pilot resources across slots 2–301.

`CaptureStructure::published()` in `src/simulation/` repeats those constants
from `src/iq.rs` and `src/grid.rs` and validates their arithmetic relations.

The capture decodes `STARLINK-31848` from the Code 5 fleet field and reports
GPS time; it does **not** contain a receiver coordinate, receiver clock state,
absolute receiver TOA, or a second satellite/beam.

## 2. OCM time mismatch

Start with one satellite.  `starlink-scenario` and `starlink-simulate` accept
one `--ocm`; the viewer accepts one `--ocm`/`?ocm=`.  Multiple `--ocm` files
are supported only for an explicit multi-satellite study, and the report then
uses only exact shared epoch strings.

The live OCM for `STARLINK-31848` covers:

```text
2026-11-27T15:39:42Z .. 2026-12-04T15:39:42Z
```

The 250 MS/s capture is from:

```text
2025-01-22T02:09:21.258466222Z
```

There is no historical OCM at that capture epoch in the fetched public files.
The current OCM therefore **cannot** be used to reconstruct the 2025 capture.
`starlink-simulate` builds a current-epoch structural plan; it does not claim
to reproduce the 2025 recording.  The decoded Code 5 ECEF states in
`docs/250msps_code5_summary.json` are the correct capture-time source and are
handled by the existing `capture250` receiver path.

## 3. Full constellation display: TLE is display-only

The per-satellite OCM files use different 60 s start epochs.  Showing the whole
constellation at one common time from OCM would require interpolation or
propagation between printed epochs, which this project forbids for scientific
values.  The viewer therefore supports a separate TLE display layer:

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

This is the recommended split for the full view.  Optimising OCM for all
11,188 satellites would still require either a very large per-satellite cache or
interpolation on a common time grid; TLE is the compact display-only source.

## 4. Structural signal plan

`starlink-simulate` emits:

* the capture structure constants;
* per-frame time offset, range, geometric delay, and OCM range rate;
* Doppler only when the caller supplies `--carrier-hz` (diagnostic input);
* a receiver-feasibility block.

The range sequence is a first-order model:

```text
range(t) = range_at_OCM_epoch + range_rate_at_OCM_epoch * t,  0 <= t < 50 ms
```

It is labelled `simulation_model`.  It is an extrapolation from one printed
OCM state, not a measurement, and no OCM state is interpolated between epochs.

No raw IQ is generated.  The repository has no OFDM modulator, payload
encoder, PSS/SSS time-domain generator, channel model, or RF front end for
transmission synthesis.  `receiver_feasibility.raw_iq_available` is `false`,
`status` is `unavailable`, and the missing components are listed.  A
demodulation loopback would otherwise be a fabricated result.

If the anchor state is below the elevation mask, the plan is marked
`visible_at_anchor = false` and is not a receivable pass.

## 5. Receiver geometry and the centimetre question

`starlink-scenario` places a caller-supplied WGS84 receiver, evaluates OCM
`CARTPV` states only at printed epochs, and reports:

* elevation, azimuth, range, and geometric range rate;
* exact epoch-matched covariance diagonal, when the OCM declares kilometre
  `COV_UNITS` and a recognised ordering;
* the theoretical rank and GDOP of a pseudorange `[x, y, z, clock]` design
  matrix for the loaded satellites;
* the loaded-set visible count at exactly shared epochs.

It does not create measurements.  A rank-four pseudorange geometry is a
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

The web viewer includes a MapLibre GL JS overlay in `viewer/web/index.html`.
Its style and tiles are fetched at runtime; no map data is compiled into the
viewer.  Keep the provider's attribution visible and follow its terms.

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
