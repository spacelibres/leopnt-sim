# Starlink OCM viewer (Bevy 0.20)

This is a separate crate.  It renders OCM-derived satellite geometry on a
WGS84 ellipsoid, overlays Uber H3 cells at a camera-dependent LOD, and (on the
web build) exposes a MapLibre GL JS map that fetches its style and tiles at
runtime.

## Data policy

The viewer loads **one OCM satellite for calculation** at a time.  For the
full constellation display, supply a TLE file/URL; TLE/SGP4 positions are
rendered as points and are never used by the scenario, visibility, Doppler,
rank, or localization code.  The selected OCM satellite is removed from the
TLE point layer and drawn from its exact printed OCM epochs instead.

Do not preload the full OCM manifest into the calculation path.  Full OCM
display is not the default because the per-satellite 60 s grids are not
aligned; comparing them at a common time would require interpolation, which
this project forbids.

Nothing mission-specific is compiled into the binary:

* OCM text is read from `--ocm PATH_OR_URL` (native) or `?ocm=URL` (web);
* TLE text is read from `--tle PATH_OR_URL` (native) or `?tle=URL` (web);
* MapLibre style/tiles are fetched by the JavaScript overlay;
* no OCM, TLE, tile, IQ, or SPICE kernel is embedded with
  `include_str!`/`include_bytes!`.

If no OCM source is supplied, the viewer shows `unavailable` and still renders
the Earth/H3 frame.  It never falls back to a built-in orbit.

## Native

```bash
cd viewer
# 3.2 GiB machine: one codegen job, lld, no debuginfo.  All three are required.
export PATH="$HOME/.cargo/bin:$HOME/.rustup/toolchains/stable-x86_64-unknown-linux-gnu/lib/rustlib/x86_64-unknown-linux-gnu/bin/gcc-ld:$PATH"
CARGO_BUILD_JOBS=1 RUSTFLAGS=-Clink-arg=-fuse-ld=lld cargo build
./target/debug/starlink-viewer --ocm ../data/ephemerides/STARLINK-38122.txt
```

The receiver is optional.  Without `--lat/--lon/--alt` the viewer draws the
printed OCM epochs and reports elevation, range, and visibility as
`unavailable (no receiver coordinate supplied)`; it never substitutes a
position.  With all three the viewer runs `evaluate()` and reports the
geometric visibility, observable rank, and the `unavailable` centimetre
verdict.

```bash
./target/debug/starlink-viewer \
  --ocm ../data/ephemerides/STARLINK-38122.txt \
  --lat <receiver_lat> --lon <receiver_lon> --alt <ellipsoid_height_m>
```

For a full constellation display, add a user-supplied TLE file:

```bash
./target/debug/starlink-viewer \
  --ocm ../data/ephemerides/STARLINK-31848.txt \
  --tle /path/to/starlink.tle \
  --lat <receiver_lat> --lon <receiver_lon> --alt 0
```

`--shot PATH` is a native-only self-check: it writes the primary window to
`PATH` after 120 frames and exits after 240.  `screenshot.png` in this
directory was produced with it from `STARLINK-38122` (2026-11-27, no receiver).
The flag does not alter any computed value.

## Web / WASM

```bash
rustup target add wasm32-unknown-unknown
cargo install trunk --locked
cd viewer
trunk serve
```

Then open, for example:

```text
http://127.0.0.1:8080/?ocm=./ephemerides/STARLINK-31848.txt&lat=-28.5486&lon=-176.6157&alt=0
```

Add `&tle=./starlink.tle` for the display-only constellation layer.  The OCM
and TLE URLs must be same-origin or CORS-enabled.  The MapLibre overlay uses
`https://demotiles.maplibre.org/style.json` in `web/index.html`; that is a
runtime external provider and its attribution must remain visible.  To use a
different provider, edit the style URL in `web/index.html`.

## Earth and time

* Earth is a WGS84 ellipsoid built from the published `a` and `f` constants.
* OCM states are displayed in their declared Earth-fixed frame (ITRF2000 in
  the current files).
* UTC/TAI/ET conversion uses `stkcraft-time` and the bundled NAIF LSK.
* No EOP, UT1, polar motion, precession/nutation, solar ephemeris, or Earth
  rotation to an inertial frame is applied.  The display light is a lamp, not
  the Sun.  The UI says so.
* Satellite positions from OCM are shown only at printed OCM epochs.  TLE
  points are propagated for display at the selected OCM epoch (or current UTC
  if no OCM is loaded) and are labelled `display_only`.
* TLE/SGP4 uses TEME with the AFSPC sidereal-time rotation; it is not an OCM
  replacement and does not receive EOP/UT1 or polar-motion corrections.

## Footprint size (geometry, not beams)

The H3 overlay is the selected satellite's *geometric* footprint for a minimum
elevation `--mask` (default `0` = the horizon):

```text
psi = acos(R cos(eps) / (R + h)) - eps      r = R psi
```

with the WGS84 mean radius `R`.  For `STARLINK-38122` at its first printed
epoch (`2026-11-27T15:03:42Z`, geodetic height 476.9 km):

| elevation mask | ground radius | diameter |
| --- | --- | --- |
| 0 deg (horizon) | 2391.6 km | 4783 km |
| 10 deg | 1514.4 km | 3029 km |
| 15 deg | 1225.1 km | 2450 km |
| 25 deg | 836.3 km | 1673 km |
| 40 deg | 505.4 km | 1011 km |

The 0 deg value is large but correct: a satellite at 477 km has a 2392 km
spherical horizon radius.  It is not an antenna footprint.

Starlink user downlinks are narrow Ku-band spot beams (each satellite carries
3 user downlink antennas with 8 beams of 250 MHz each).  The public OCM and
MANIFEST contain no antenna pattern, beam list, gain, or field of regard, so
this project does not draw or claim a per-beam footprint.  The H3 cover is a
geometric region and the UI says so.

## Keys and mouse

* Drag with the left, right, or middle mouse button: orbit the camera
* Mouse wheel: zoom (7-60 scene units, i.e. ~630 km to ~54,000 km altitude)
* `N` / `P`: next / previous OCM epoch
* `A` / `D`: yaw
* `W` / `S`: pitch
* `+` / `-`: zoom

## What is drawn

* TLE satellites: one small octahedron each, merged into a single
  triangle-list mesh, so the ~10,000 display-only satellites cost one draw
  call.  The glyph radius is 0.018 scene units (18 km) and is a display size,
  not a physical claim.
* OCM: only the selected satellite, and only its current orbit (45 samples =
  45 min on each side of the selected epoch, i.e. one ~90 min revolution).
  The full week is not drawn; it reads as hundreds of orbits.
* H3: a circular cover of the footprint, at a cell size derived from the
  footprint radius (not the zoom).  The circle is the footprint boundary.
* TLE/SGP4 uses TEME with the AFSPC sidereal-time rotation; it is not an OCM
  replacement and does not receive EOP/UT1 or polar-motion corrections.
* The H3 overlay is a cover of the selected satellite's geometric footprint.
  Its resolution comes from the footprint radius (two cells per radius), not
  from the camera, so the cells stay put while you zoom.  The footprint itself
  is drawn as a geodesic circle at zero ellipsoid height, which reads as an
  ellipse whenever it is not centred under the camera.
* TLE propagation is skipped when the display epoch and the catalog are
  unchanged, so the ~10k-satellite SGP4 pass does not cost a frame every
  second.

## Status

The native build is verified on the 3.2 GiB development machine:

* `CARGO_BUILD_JOBS=1 RUSTFLAGS=-Clink-arg=-fuse-ld=lld cargo build` finished
  in 13m52s for the dependency graph and 2-5 min for later `starlink-viewer`
  edits; peak swap stayed under 2.8 GiB used, no OOM.
* `--shot` produced `screenshot.png` with the Vulkan backend on a GeForce
  MX110: the Earth, the H3 r=2 overlay, the 10,582 TLE points, and the
  `STARLINK-38122` 90-minute orbit arc render.
* One `starlink-viewer` relink took 9m42s while a 8-job OCM download was
  saturating the same disk; without the download the same relink is 2-5 min.
  The 3.2 GiB machine swaps heavily during the link.
* Remaining warning: Bevy's `Camera` on-add hook fires before the required
  `CameraRenderGraph` is inserted, so a spurious "no render graph" warning is
  logged once at startup.  Rendering is unaffected.
* WASM packaging (`trunk build`) is still **unverified** on this machine.
