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
cargo run --release -- \
  --ocm ../data/ephemerides/STARLINK-31848.txt \
  --lat -28.5486212158 --lon -176.6156663566 --alt 0
```

For a full constellation display, add a user-supplied TLE file:

```bash
cargo run --release -- \
  --ocm ../data/ephemerides/STARLINK-31848.txt \
  --tle /path/to/starlink.tle \
  --lat -28.5486212158 --lon -176.6156663566 --alt 0
```

TLE is display-only.  The selected `STARLINK-31848` point is skipped in the
TLE layer and drawn from OCM.  The UI labels the TLE layer `display_only` and
shows its propagation epoch and failure count.

On this 3.2 GiB machine, a full Bevy native link is not safe with default
parallelism.  `viewer/.cargo/config.toml` forces one Cargo job, and
`Cargo.toml` disables incremental builds and debuginfo.  Prefer
`cargo check -j 1`; run a full build only when the machine has enough memory
(16 GiB recommended).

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

## Keys

* `N` / `P`: next / previous OCM epoch
* `A` / `D`: yaw
* `W` / `S`: pitch
* `+` / `-`: zoom

## Status

The viewer source is complete enough to compile-check, but the Bevy build and
WASM packaging were **not** run on the 3.2 GiB development machine after it
froze during an earlier parallel Bevy compile.  Treat the first build as
unverified until `cargo check -j 1` (native) and `trunk build` (WASM) pass on a
machine with sufficient memory.
