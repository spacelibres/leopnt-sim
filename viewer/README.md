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

## Flight results in 3D

The homepage previews the WGS84 globe and actual OCM samples. Select
**开始飞行** to run a moving receiver, six-degree-of-freedom
flight, bracket/port FEM and a single simultaneous Earth-fixed position and
clock solve in that same canvas. At each archived OCM epoch, independently
encoded diagnostic Code 5 transmissions reach one simulated 250 MS/s antenna
port. The decoder supplies the satellite states and timed arrivals to the
solver. The globe shows the enabled transmitters, antenna threshold passes
and verified fleets. A specified attitude limit bounds threshold passes
over a common rotation of the aircraft and antenna. Earth and local detail share the solution. Coordinate
projections and camera changes do not refit observations. All model parameters
are applied together. The EGM2008 globe and vertical cross-section share the
same fix, with orthometric height derived from the bundled full 2.5′ grid. Direct launch link: `/?view=flight`. Flight starts at takeoff. The globe and its inset animate the catalogue at the playhead using the Rust 6×6 short-arc gravity model. Received-signal markers and rays use the last timestamped satellite observation. Add `&orbit=ocm` to show the OCM snapshots for the entire globe. Starlink position updates correct the onboard navigator and affect subsequent motor thrust. Open **飞行工具** for other cameras, model settings and receiver inputs. See the [V0.0.2 orbit model notes](../docs/versions/V0.0.2.md).

Use “从 IQ 重算” on a virtual epoch to replay its SigMF file pair through the receiver worker. “选择接收通道” offers the metadata and data downloads. The same Earth also accepts original flight, antenna, OCM and hardware lock files and resolves joins and counts in Rust. See the [input and replay guide](../docs/UAV.md).

At the 60 s window, the H3 beam centre initializes the ECEF search. The
decoded spacecraft positions and measured sample arrivals constrain the
antenna phase centre and receiver clock. “解算几何与协方差” reports the
distance from the H3 centre to the simulated antenna, the standalone range
solution and the onboard state. During flight the gold ellipsoid follows the
navigation estimate. After an ambiguous four-satellite window the aircraft
continues on its inertial estimate and the receiver position field stays empty.

Select a reception direction in the 3D view or a pseudorange in the channel
table to inspect that fleet's PSS in the original single-antenna voltage.
The highlighted ray, transmit epoch, receive tick, range uncertainty and
waveform belong to the same window. Imported captures also show the sample's
original stream index when its own segment declares one.

Use the “飞行工具” panel’s “接收机 IQ” button or `/?view=receiver` for local 250 MS/s ci16_le SigMF recordings with one or more ADC channels. Each stored sample group holds one complex sample per channel in channel order. Select both the metadata file and dataset. The worker decodes raw samples using the native Rust receiver compiled to WebAssembly. Each verified record identifies its ADC channel. Selecting a record shows its Earth-fixed vectors and the source I/Q traces for the same sample interval on every channel. A satellite identity decoded on several channels counts once. The paired reference files are packaged when present and can be opened with `/?view=receiver&recording=reference`. Builds require the Rust `wasm32-unknown-unknown` target. File input stays in the browser.

An imported receiver lock log with documented corrected ranges and matching OCM files can also locate the airborne phase centre on this Earth. The selected latch shows the participating satellites, the receiver clock, residuals and conditional 1σ ellipsoid. See the [range adapter contract](../docs/UAV.md#从接收机校正伪距解算导航位置).

The historical report is at `/?view=capture`. “IQ 录波回放” shows the verified Code 5 satellite position and optional ground vector from each allocation on the globe. The line joins the two decoded points. Each step is a separate message, with its own GPS-derived UTC when available. “轨道与无人机” returns to the independent OCM/flight timeline.

The **轨道档案** link (`/?view=archive`) opens the Bevy archive scene. It reads the reference flight report and compares its two OCM hashes with the runtime files in `web/ephemerides/`. Select an object to frame its marker, drag to orbit and use the epoch slider or playback to visit supplied UTC states. “载入飞行报告” accepts a local flight/FEM JSON and optional matching OCM files. A same-origin `?report=path/to/flight.json` opens another report with embedded flight and satellite coordinates. “数据明细” opens the secondary report inspector. The previous single-OCM and optional TLE layers remain accessible with their existing query parameters. See [flight input conventions](../docs/UAV.md).

### Receiver timing view

The Code 5 flight view runs six-degree-of-freedom aircraft dynamics, its FEM
antenna response, light time and Doppler, and coherent I/Q mixing and ADC
quantization in Rust through `browser-receiver.wasm`. The same WASM runs I/Q
decoding, the corrected-pseudorange solver and onboard position/velocity
covariance updates. The web layer schedules observations, validates matching
clocks and independent height constraints, and draws the scene. The Trunk build
prepares the WASM. For a direct `viewer/web` server or Node tests, build and copy
the module from the repository root.

```sh
cargo build --locked --release --target wasm32-unknown-unknown --example browser-receiver
cp target/wasm32-unknown-unknown/release/examples/browser_receiver.wasm viewer/web/reports/browser-receiver.wasm
```

Open `/?view=flight&pass=overlap&timing=1`, or select **定位时序** in the
three-dimensional flight page. The panel reports simulated observation,
window close, and actual correction times in seconds from takeoff. Browser
processing durations use a separate monotonic clock. Per-window measurements
include satellite selection, receiver WASM initialization, IQ synthesis,
decoding, verification, waveform excerpts and the navigation refresh.
The displayed P95 uses the completed receiver jobs from the current run.

Add `&worker=reuse` or follow the panel's comparison link to keep one Worker
and its compiled WASM for a flight. The baseline creates a Worker per
window. Windows run in order in both modes so a new observation can depend
on the prior flight correction. The timing view uses archived simulated
input. These browser timings do not establish receiver hardware latency
or introduce additional measurement epochs.

Run `node tools/benchmark-rust-flight.mjs` from the repository root to reproduce
the diagnostic flight experiment. It uses the bundled, hash-checked OCM epochs
and runs virtual Code 5 I/Q through the flight receiver. The
[recorded run](../docs/RUST_FLIGHT_BENCHMARK.json) includes per-stage host times,
per-epoch three-dimensional antenna error against simulated truth, and observable
rank and uncertainty for 1–5 ranging satellites. Each subset uses ranges verified
from the same I/Q capture. The 1, 3 and 5 s windows each contain one supplied
epoch because the archive cadence is 60 s. The host timings start after module
compilation and orbit index loading, and apply to the diagnostic run.

### 5 Hz passive flight trial

Open **5 Hz 纯卫星定位试验** in the Code 5 flight page. The 10-second trial uses the
standard diagnostic flight at the second OCM epoch. Choose full offline
evaluation or a paced replay that discards positions more than one second old.
The paced trial prepares the virtual ADC samples, then delivers them to three
independent decoder workers on the 5 Hz clock. The UI reports capture progress,
queue, drops, expired solutions, and the processing times for the selected
observation. **查看最新定位** moves the playhead to the latest published
antenna fix. See the [V0.0.5 notes](../docs/versions/V0.0.5.md).

Choose **Ansys HFSS 全波仿真** in **天线方向响应** to use the locally solved
open-waveguide pattern for the same trial. Rust applies the pattern to each
Doppler-shifted subcarrier at the mounted antenna's arrival angle before ADC
quantization. This option uses four receiver workers. Model geometry, sweep
coverage and comparison results are in the [V0.0.6 notes](../docs/versions/V0.0.6.md).

Under **到达时刻**, the **亚样点传播与测距** option samples the delayed
waveform with a fractional arrival offset and retains the fractional
synchronization peak when deriving the range. The comparison and the
limitations of absolute timing are in the [V0.0.7 notes](../docs/versions/V0.0.7.md).

The real-time replay drives the three-dimensional playhead at 1× from the
virtual ADC clock after preparation. **暂停画面** freezes the view for
inspection while reception proceeds. **跟随实时** returns to the current
replay time. Use **回看接收窗** to inspect a specific window, its fit or
withholding reason, and the estimated-versus-true antenna position at the
observation epoch. See the [V0.0.8 notes](../docs/versions/V0.0.8.md).

Use **运行 5 Hz 试验** beside the 3D timeline to enter the trial. Add
`receive=5hz` to a `view=flight` URL to start it directly. The optional
`antenna=hfss&timing=fractional` selects the HFSS response and fractional
arrival model. The timeline header reports the simulated transmission period
from the virtual ADC configuration and the fixed 1× speed for paced replay.
When the run finishes, the timeline's **再运行** button starts a fresh trial
of the same duration. Archive replay satellite labels report elapsed flight time of the
observation epoch.

Select **600 秒** in the trial panel, or add `duration=600` to a
`receive=5hz` link, for the fixed-route ten-minute trial. It uses eleven
consecutive 60 s OCM epochs for ten HPOP arcs and schedules 3,000 periods on a
single virtual ADC clock. IQ synthesis runs ahead in a bounded buffer while
receivers continue handling successive windows at 1×. Coverage counts the
eligible published positions against the completed periods, including gaps.
See the [V0.1.1 notes](../docs/versions/V0.1.1.md).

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

The HTML lives in `web/`, so the Trunk rust asset names the crate manifest
explicitly (`href="../Cargo.toml"`). A fresh checkout includes the verified
orbit epochs and diagnostic waveforms used by the dynamic flight. For the
measured waterfall, download the original capture and verify its SHA-256
using the [data instructions](../data/README.md) before building.
For the archive viewer, the build copies `web/ephemerides/` and
`web/starlink.tle` into `dist` when present. To include local downloads,
run these commands from the repository root:

```bash
mkdir -p viewer/web/ephemerides
cp data/ephemerides/STARLINK-31848.txt viewer/web/ephemerides/
cp data/tle/starlink.tle viewer/web/starlink.tle
```

If `NO_COLOR=1` is exported, Trunk 0.21.14 treats its value as a flag argument
and exits with `invalid value '1' for '--no-color'`.  Run `env -u NO_COLOR
trunk serve` in that environment.

Trunk watches `src/`, `web/`, `Cargo.toml`, and `Trunk.toml` (see
`[watch]`).  If a rebuild ever leaves a stale page, hard-refresh; the debug
wasm is large.  If the scene renders but ignores the mouse and keyboard,
verify that `WindowPlugin` still sets `canvas: Some("#bevy")`; otherwise
winit creates a second canvas and the provided one swallows the events.

Then open, for example:

```text
http://127.0.0.1:8080/?ocm=./ephemerides/STARLINK-38122.txt&tle=./starlink.tle&lat=23.4801&lon=134.9445&alt=0
```

That receiver is the printed OCM sub-satellite point at the first epoch; the
status line reports 90 deg elevation and 478.1 km range, and still labels the
result `underdetermined (geometric visibility only)`.  Add `&tle=./starlink.tle`
to any URL for the display-only constellation layer.  The OCM
and TLE URLs must be same-origin or CORS-enabled.  The MapLibre overlay uses
`https://demotiles.maplibre.org/style.json` in `web/index.html`; that is a
runtime external provider and its attribution must remain visible.  To use a
different provider, edit the style URL in `web/index.html`.

## Basemap and LOD

On wasm, the Earth is textured with a MapLibre-compatible raster basemap from
OpenStreetMap (`https://tile.openstreetmap.org/{z}/{x}/{y}.png`).  The same
raster source is used by the MapLibre GL JS overlay, and its attribution is
shown in both the overlay and the status line.

The tiles are composed into a Web-Mercator atlas and the sphere UVs are
remapped to Mercator, so the texture follows the WGS84 geometry without a
custom shader.  Tile zoom is a camera-distance LOD:

| camera distance (scene units) | tile zoom | atlas | tiles |
| ---: | ---: | ---: | ---: |
| > 45 | 0 | 256 x 256 | 1 |
| 30..45 | 1 | 512 x 512 | 4 |
| 20..30 | 2 | 1024 x 1024 | 16 |
| 11..20 | 3 | 2048 x 2048 | 64 |
| <= 11 | 4 | 4096 x 4096 | 256 |

The thresholds are a display choice based on the ~1000 km scene unit; they
carry no measurement claim.  At most eight tile requests are in flight, and a
completed zoom level is cached.  A failed tile remains a black hole and the
status line reports the count and first error; no tile is invented.

The basemap is `display_only`: it is not used by scenario, visibility, Doppler,
rank, or localization code.  The default OpenStreetMap tile service is a
runtime external provider; its usage policy applies, and this is a development
viewer rather than a bulk tile client.  For production or heavy use, point the
build at a provider with its own terms and key.  Web Mercator ends at about
+/-85.05 deg latitude, so the polar caps are clamped and stretched.

The native viewer has no MapLibre GL JS and shows the plain WGS84 ellipsoid;
its status says `map texture: unavailable`.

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
* WASM packaging is verified: Trunk 0.21.14 built a 369 MB debug wasm bundle
  that loaded in headless Chrome 158 with SwiftShader WebGL2.  With
  `STARLINK-38122` (10,081 printed OCM epochs) and the 10,580-satellite TLE
  catalogue, the status line reported 10,580 TLE satellites propagated with
  0 failures.  The selected epoch is a displayed OCM state, not a fix.
* The H3 r=0 cell outlines are partly hidden by the Earth mesh (depth-buffer
  z-fighting).  It is a display-only rendering issue; no numeric value is
  affected, and it is left visible for debugging.
