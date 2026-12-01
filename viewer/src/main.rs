//! Bevy 0.20 viewer for OCM-derived geometry.
//!
//! All mission data is external at runtime:
//!
//! * native: `--ocm PATH_OR_URL` and/or `--tle PATH_OR_URL` are read/fetched;
//! * web: `?ocm=URL` and/or `?tle=URL` are fetched with `gloo-net`;
//! * MapLibre tiles are supplied by the MapLibre GL JS overlay in
//!   `web/index.html` or by a provider URL chosen by the user.
//!
//! `--shot PATH` is a native-only verification aid: it captures the primary
//! window to `PATH` after 120 frames and then exits, so the rendered scene can
//! be inspected without a human at the keyboard.
//!
//! TLE/SGP4 positions are **display-only** and never enter the OCM scenario,
//! visibility, Doppler, rank, or localization calculations.  A selected OCM
//! satellite is skipped in the TLE point layer and drawn from OCM instead.
//!
//! No OCM text, tile, or IQ capture is compiled into this binary.  The Earth is
//! a WGS84 ellipsoid built from the published defining constants, rendered in
//! the Earth-fixed ITRF2000 display frame.  The display light is not the Sun;
//! no solar ephemeris or EOP/UT1 model is present.

use std::fmt::Write as _;

use bevy::asset::RenderAssetUsages;
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::gizmos::config::{DefaultGizmoConfigGroup, GizmoConfigStore};
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseScrollUnit};
use bevy::mesh::PrimitiveTopology;
use bevy::prelude::*;
use bevy::render::view::DebandDither;
#[cfg(not(target_arch = "wasm32"))]
use bevy::render::view::screenshot::{Screenshot, save_to_disk};
use starlink_downlink::display::tle::{TleCatalog, chrono};
use starlink_downlink::ephemeris::ocm::{Ocm, parse_ocm};
use starlink_downlink::geodesy::{self, Geodetic, WGS84_A, WGS84_B, WGS84_MEAN_RADIUS_M};
use starlink_downlink::h3lod::{cells_around, elevation_mask_radius_m, select_resolution_for_edge};
use starlink_downlink::scenario::{OcmInput, Receiver, ScenarioOptions, ScenarioReport, evaluate};

mod flight_scene;
mod globe;

/// One scene unit is 1000 km (1e6 m), keeping f32 coordinates compact.
const METERS_PER_SCENE_UNIT: f64 = 1_000_000.0;
/// Half-diameter of the octahedron drawn per TLE satellite, scene units
/// (0.014 x 1000 km = 14 km).  This is a display glyph, not a physical size.
const TLE_POINT_RADIUS: f32 = 0.014;
/// Half-width of the drawn OCM arc, in OCM samples (60 s each).  45 samples on
/// each side is one ~90 min revolution of the selected satellite.
const TRACK_HALF_SAMPLES: usize = 45;
/// Upper bound on H3 cells drawn for the selected satellite's footprint.
const H3_MAX_CELLS: usize = 4000;
/// Footprint cells per footprint radius.  Two puts roughly three rings of cells
/// across the footprint; it is a display choice, not a service-cell size.
const FOOTPRINT_CELLS_PER_RADIUS: f64 = 2.0;

fn main() {
    let config = source_config();
    let mut app = App::new();
    if config.report.is_some() {
        app.insert_resource(ClearColor(Color::srgb_u8(6, 16, 26)));
    }
    app.add_plugins(DefaultPlugins.set(bevy::window::WindowPlugin {
        primary_window: Some(bevy::window::Window {
            // Use the full-screen canvas provided by `web/index.html`.  With
            // the default `None`, winit creates its own canvas while the
            // provided `#bevy` canvas sits on top of it and receives (and
            // discards) every pointer and keyboard event.
            canvas: Some("#bevy".to_string()),
            fit_canvas_to_parent: true,
            ..default()
        }),
        ..default()
    }))
    .insert_resource(config)
    .init_resource::<ViewerData>()
    .init_resource::<OrbitCamera>()
    .init_resource::<H3Overlay>()
    .init_resource::<TleDisplay>()
    .init_resource::<flight_scene::FlightScene>()
    .add_systems(Update, (flight_scene::control, flight_scene::draw).chain())
    .add_systems(Startup, (setup_scene, configure_gizmos, start_load))
    .add_systems(
        Update,
        (
            poll_load,
            focus_on_load,
            update_epoch,
            update_camera,
            update_h3,
            update_tle,
            update_globe,
            update_status,
            draw_scene,
        ),
    );
    #[cfg(target_arch = "wasm32")]
    app.add_systems(
        PostUpdate,
        flight_scene::labels.after(TransformSystems::Propagate),
    );
    #[cfg(not(target_arch = "wasm32"))]
    app.add_systems(Update, capture_shot);
    app.run();
}

/// Native-only verification aid: `--shot PATH` writes the primary window to
/// `PATH` after the scene has settled and exits a couple of seconds later.
/// Waiting on wall-clock time rather than a frame count matters: the first
/// mesh pipelines compile asynchronously, and a fast headless-ish run can pass
/// a few hundred frames before the Earth is ever drawn.
#[cfg(not(target_arch = "wasm32"))]
fn capture_shot(
    mut commands: Commands,
    config: Res<SourceConfig>,
    time: Res<Time>,
    mut frame: Local<u32>,
    mut captured: Local<bool>,
    mut exit: MessageWriter<AppExit>,
) {
    let Some(path) = config.shot.clone() else {
        return;
    };
    *frame += 1;
    let elapsed = time.elapsed_secs();
    if !*captured && *frame >= 60 && elapsed >= 5.0 {
        *captured = true;
        commands
            .spawn(Screenshot::primary_window())
            .observe(save_to_disk(path));
    } else if *captured && elapsed >= 8.0 {
        exit.write(AppExit::Success);
    }
}

#[derive(Resource, Clone, Debug, Default)]
struct SourceConfig {
    report: Option<String>,
    ocm: Option<String>,
    tle: Option<String>,
    latitude_deg: Option<f64>,
    longitude_deg: Option<f64>,
    ellipsoid_height_m: Option<f64>,
    elevation_mask_deg: Option<f64>,
    #[cfg(not(target_arch = "wasm32"))]
    shot: Option<String>,
}

#[derive(Clone, Debug)]
struct TrackSample {
    epoch_raw: String,
    scene: Vec3,
    /// Printed OCM position in Earth-fixed metres.  Kept in f64 so the H3
    /// footprint centre is not quantised by the f32 scene coordinates.
    ecef_m: [f64; 3],
    /// `None` when no receiver coordinate is known; visibility is then unknown.
    visible: Option<bool>,
    /// `None` when no receiver coordinate is known; never a fabricated zero.
    elevation_deg: Option<f64>,
    /// `None` when no receiver coordinate is known; never a fabricated zero.
    range_m: Option<f64>,
}

#[derive(Resource, Default)]
struct ViewerData {
    status: String,
    source: String,
    satellite: Option<String>,
    samples: Vec<TrackSample>,
    current: usize,
    receiver: Option<Receiver>,
    scenario: Option<ScenarioReport>,
    tle: Option<TleCatalog>,
    tle_source: String,
    tle_status: String,
    /// Bumped whenever the TLE catalog changes, so the point mesh is rebuilt
    /// even if the display epoch happens to be unchanged.
    tle_revision: u64,
    /// Set when a new OCM file is loaded, so the camera is framed on the
    /// selected satellite's footprint once.  Stepping epochs does not refocus.
    focus_pending: bool,
}

#[derive(Resource, Default)]
struct TleDisplay {
    points: Vec<TleScenePoint>,
    epoch_raw: Option<String>,
    propagated: usize,
    failures: usize,
    last_update_s: f32,
    last_revision: u64,
}

#[derive(Clone, Debug)]
struct TleScenePoint {
    scene: Vec3,
}

/// A single merged triangle-list mesh holding every TLE satellite as a small
/// octahedron.  One draw call instead of thousands of gizmo primitives.
#[derive(Resource)]
struct TlePointsMesh {
    mesh: Handle<Mesh>,
}

#[derive(Resource)]
struct OrbitCamera {
    target: Vec3,
    yaw: f32,
    pitch: f32,
    distance: f32,
}

impl Default for OrbitCamera {
    fn default() -> Self {
        Self {
            target: Vec3::ZERO,
            yaw: 0.7,
            pitch: 0.35,
            distance: 15.0,
        }
    }
}

#[derive(Resource, Default)]
struct H3Overlay {
    cells: Vec<Vec<Vec3>>,
    center_latitude_deg: f64,
    center_longitude_deg: f64,
    /// Geometric footprint radius of the selected satellite, metres.
    footprint_radius_m: f64,
    /// Elevation mask used for the footprint, degrees.
    elevation_mask_deg: f64,
    /// H3 level used for the footprint cells and its average edge length.
    cell_resolution: u8,
    cell_edge_m: f64,
    /// Closed geodesic footprint boundary, scene coordinates.
    circle: Vec<Vec3>,
    /// Satellite name plus selected OCM epoch, so a new satellite/epoch rebuilds.
    key: Option<String>,
}

#[derive(Component)]
struct StatusText;

/// H3 cell boundaries are converted to WGS84 surface points and therefore sit
/// on the opaque Earth mesh, where they z-fight.  A small negative gizmo depth
/// bias keeps the lines visible without moving any geometry.
fn configure_gizmos(mut store: ResMut<GizmoConfigStore>) {
    let (config, _) = store.config_mut::<DefaultGizmoConfigGroup>();
    config.depth_bias = -0.0005;
}

fn setup_scene(
    config: Res<SourceConfig>,
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    commands.spawn((
        Camera3d::default(),
        Projection::Perspective(PerspectiveProjection {
            near: 0.00001,
            ..default()
        }),
        // The LUT-based tonemappers need the `tonemapping_luts` feature; the
        // viewer shows measured geometry, not a photographic image.
        Tonemapping::None,
        DebandDither::Disabled,
        Transform::from_xyz(13.0, 5.0, 6.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    commands.spawn((
        DirectionalLight {
            illuminance: 3500.0,
            shadow_maps_enabled: false,
            ..default()
        },
        Transform::from_xyz(12.0, 8.0, 5.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    commands.spawn(AmbientLight {
        brightness: 120.0,
        ..default()
    });

    let radius_a = (WGS84_A / METERS_PER_SCENE_UNIT) as f32;
    let radius_b = (WGS84_B / METERS_PER_SCENE_UNIT) as f32;
    let mut earth_mesh = Sphere::new(1.0).mesh().uv(256, 128);
    globe::remap_sphere_uvs(&mut earth_mesh);
    let earth = meshes.add(earth_mesh);
    let material = materials.add(StandardMaterial {
        base_color: Color::srgb(0.05, 0.16, 0.32),
        // The basemap is an unlit cartographic display layer: a lamp-lit globe
        // would put half the map in shadow, which is not useful for reading
        // tiles.  This is a display choice, not a radiometric claim.
        unlit: config.report.is_none(),
        perceptual_roughness: 0.95,
        metallic: 0.0,
        ..default()
    });
    commands.insert_resource(globe::GlobeTiles::new(material.clone()));
    // Bevy's UV sphere uses local +Z as its pole.  Rotate it so local
    // (x, y, z) aligns with ECEF (x, y, z) before applying the WGS84 scale;
    // otherwise the basemap's north pole is 90 degrees away from the OCM/TLE
    // positions and the ellipsoid flattening is applied to an equatorial axis.
    commands.spawn((
        Mesh3d(earth),
        MeshMaterial3d(material),
        Transform::from_rotation(Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2))
            .with_scale(Vec3::new(radius_a, radius_b, radius_a)),
    ));

    // TLE satellites: one merged mesh of tiny octahedra, unlit so the points
    // stay readable on the night side.  Starts as a single degenerate glyph at
    // the origin (inside the opaque Earth) until the first propagation.
    let tle_mesh = meshes.add(build_point_mesh(&[Vec3::ZERO], 0.0));
    let tle_material = materials.add(StandardMaterial {
        base_color: Color::srgb(0.42, 0.52, 0.66),
        unlit: true,
        ..default()
    });
    commands.spawn((Mesh3d(tle_mesh.clone()), MeshMaterial3d(tle_material)));
    commands.insert_resource(TlePointsMesh { mesh: tle_mesh });

    commands.spawn((
        Text::new("loading"),
        TextFont::from_font_size(15.0),
        TextColor(Color::WHITE),
        Node {
            position_type: PositionType::Absolute,
            top: Val::Px(12.0),
            left: Val::Px(12.0),
            ..default()
        },
        StatusText,
    ));
}

#[cfg(not(target_arch = "wasm32"))]
fn read_source_text(source: &str) -> std::result::Result<String, String> {
    if source.starts_with("http://") || source.starts_with("https://") {
        ureq::get(source)
            .call()
            .map_err(|error| error.to_string())
            .and_then(|response| response.into_string().map_err(|error| error.to_string()))
            .map_err(|error| format!("{source}: {error}"))
    } else {
        std::fs::read_to_string(source).map_err(|error| format!("{source}: {error}"))
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn start_load(config: Res<SourceConfig>, mut data: ResMut<ViewerData>) {
    if config.report.is_some() {
        return;
    }
    let mut has_ocm = false;
    if let Some(source) = config.ocm.clone() {
        has_ocm = true;
        match read_source_text(&source) {
            Ok(text) => apply_text(&mut data, &config, &source, &text),
            Err(error) => data.status = format!("unavailable: {error}"),
        }
    }
    if let Some(source) = config.tle.clone() {
        match read_source_text(&source) {
            Ok(text) => apply_tle(&mut data, &source, &text),
            Err(error) => {
                data.tle_source = source;
                data.tle_status = format!("unavailable: {error}");
            }
        }
    }
    if !has_ocm && data.tle.is_none() {
        data.status =
            "unavailable: supply --ocm or --tle; no mission data is compiled in".to_string();
    } else if !has_ocm {
        data.status = "TLE display only; no OCM selected".to_string();
    }
}

#[cfg(target_arch = "wasm32")]
fn start_load(mut commands: Commands, config: Res<SourceConfig>, mut data: ResMut<ViewerData>) {
    if config.report.is_some() {
        return;
    }
    let mut requested = false;
    if let Some(url) = config.ocm.clone() {
        requested = true;
        commands.insert_resource(OcmChannel(spawn_text_fetch(url)));
    }
    if let Some(url) = config.tle.clone() {
        requested = true;
        commands.insert_resource(TleChannel(spawn_text_fetch(url)));
    }
    if !requested {
        data.status =
            "unavailable: supply ?ocm= or ?tle=; no mission data is compiled in".to_string();
    }
}

#[cfg(target_arch = "wasm32")]
fn spawn_text_fetch(
    url: String,
) -> std::sync::Mutex<std::sync::mpsc::Receiver<Result<String, String>>> {
    let (sender, receiver) = std::sync::mpsc::channel();
    wasm_bindgen_futures::spawn_local(async move {
        let result = async {
            let response = gloo_net::http::Request::get(&url)
                .send()
                .await
                .map_err(|error| error.to_string())?;
            response.text().await.map_err(|error| error.to_string())
        }
        .await;
        let _ = sender.send(result);
    });
    std::sync::Mutex::new(receiver)
}

#[cfg(target_arch = "wasm32")]
#[derive(Resource)]
struct OcmChannel(std::sync::Mutex<std::sync::mpsc::Receiver<Result<String, String>>>);

#[cfg(target_arch = "wasm32")]
#[derive(Resource)]
struct TleChannel(std::sync::Mutex<std::sync::mpsc::Receiver<Result<String, String>>>);

#[cfg(target_arch = "wasm32")]
fn poll_load(
    ocm: Option<Res<OcmChannel>>,
    tle: Option<Res<TleChannel>>,
    config: Res<SourceConfig>,
    mut data: ResMut<ViewerData>,
) {
    if let Some(channel) = ocm {
        if let Some(message) = try_channel(&channel.0) {
            match message {
                Ok(text) => {
                    let source = config.ocm.clone().unwrap_or_default();
                    apply_text(&mut data, &config, &source, &text);
                }
                Err(error) => data.status = format!("unavailable: {error}"),
            }
        }
    }
    if let Some(channel) = tle {
        if let Some(message) = try_channel(&channel.0) {
            match message {
                Ok(text) => apply_tle(&mut data, &config.tle.clone().unwrap_or_default(), &text),
                Err(error) => data.tle_status = format!("unavailable: {error}"),
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn try_channel(
    channel: &std::sync::Mutex<std::sync::mpsc::Receiver<Result<String, String>>>,
) -> Option<Result<String, String>> {
    match channel.lock() {
        Ok(guard) => guard.try_recv().ok(),
        Err(_) => None,
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn poll_load() {}

fn apply_text(data: &mut ViewerData, config: &SourceConfig, source: &str, text: &str) {
    match parse_into(data, config, source, text) {
        Ok(()) => {}
        Err(error) => {
            data.status = format!("unavailable: {error}");
            data.source = source.to_string();
            data.samples.clear();
            data.receiver = None;
            data.scenario = None;
        }
    }
}

fn apply_tle(data: &mut ViewerData, source: &str, text: &str) {
    match TleCatalog::parse(text) {
        Ok(catalog) => {
            data.tle_status = format!(
                "display_only: {} satellites ({} skipped)",
                catalog.satellites.len(),
                catalog.skipped.len()
            );
            data.tle = Some(catalog);
            data.tle_source = source.to_string();
        }
        Err(error) => {
            data.tle = None;
            data.tle_source = source.to_string();
            data.tle_status = format!("unavailable: {error}");
        }
    }
    data.tle_revision = data.tle_revision.wrapping_add(1);
}

fn update_epoch(keys: Res<ButtonInput<KeyCode>>, mut data: ResMut<ViewerData>) {
    if data.samples.is_empty() {
        return;
    }
    if keys.just_pressed(KeyCode::KeyN) {
        data.current = (data.current + 1) % data.samples.len();
    }
    if keys.just_pressed(KeyCode::KeyP) {
        data.current = data.current.saturating_sub(1);
    }
}

fn update_camera(
    keys: Res<ButtonInput<KeyCode>>,
    buttons: Res<ButtonInput<MouseButton>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    time: Res<Time>,
    mut orbit: ResMut<OrbitCamera>,
    mut view: Single<(&mut Transform, &mut Projection), With<Camera3d>>,
) {
    let dt = time.delta_secs();
    let minimum = if orbit.target == Vec3::ZERO {
        7.0
    } else {
        0.002
    };
    // Mouse: left/right/middle drag rotates the orbit.
    if buttons.any_pressed([MouseButton::Left, MouseButton::Right, MouseButton::Middle]) {
        orbit.yaw -= motion.delta.x * 0.006;
        orbit.pitch = (orbit.pitch - motion.delta.y * 0.006).clamp(-1.45, 1.45);
    }
    // Mouse wheel: zoom.  One notch is `Line`; high-resolution wheels report
    // `Pixel` deltas of roughly 50 per notch.
    let notches = match scroll.unit {
        MouseScrollUnit::Line => scroll.delta.y,
        MouseScrollUnit::Pixel => scroll.delta.y / 50.0,
    };
    if notches != 0.0 {
        orbit.distance = (orbit.distance * (1.0 - notches * 0.1)).clamp(minimum, 60.0);
    }
    if keys.pressed(KeyCode::KeyA) {
        orbit.yaw -= dt * 0.8;
    }
    if keys.pressed(KeyCode::KeyD) {
        orbit.yaw += dt * 0.8;
    }
    if keys.pressed(KeyCode::KeyW) {
        orbit.pitch = (orbit.pitch + dt * 0.6).min(1.45);
    }
    if keys.pressed(KeyCode::KeyS) {
        orbit.pitch = (orbit.pitch - dt * 0.6).max(-1.45);
    }
    if keys.pressed(KeyCode::Equal) {
        orbit.distance = (orbit.distance * (1.0 - dt)).max(minimum);
    }
    if keys.pressed(KeyCode::Minus) {
        orbit.distance = (orbit.distance * (1.0 + dt)).min(60.0);
    }
    let (camera, projection) = &mut *view;
    if let Projection::Perspective(p) = &mut **projection {
        p.near = (orbit.distance * 0.005).min(0.1);
    }
    let horizontal = orbit.distance * orbit.pitch.cos();
    camera.translation = orbit.target
        + Vec3::new(
            horizontal * orbit.yaw.cos(),
            orbit.distance * orbit.pitch.sin(),
            horizontal * orbit.yaw.sin(),
        );
    camera.look_at(orbit.target, Vec3::Y);
}

fn update_h3(config: Res<SourceConfig>, data: Res<ViewerData>, mut overlay: ResMut<H3Overlay>) {
    let Some(sample) = data.samples.get(data.current) else {
        if overlay.key.take().is_some() {
            overlay.cells.clear();
            overlay.circle.clear();
        }
        return;
    };
    let Some(mask_deg) = config.elevation_mask_deg else {
        *overlay = H3Overlay::default();
        return;
    };
    // The overlay is the selected satellite's footprint, so it follows the
    // selected OCM epoch.  The cells size themselves from the footprint, not
    // from the camera zoom: they are a footprint cover, not screen tiles.
    let key = format!(
        "{}|{}|{}",
        data.satellite.as_deref().unwrap_or(""),
        sample.epoch_raw,
        mask_deg
    );
    if overlay.key.as_deref() == Some(key.as_str()) {
        return;
    }
    *overlay = H3Overlay::default();
    let geodetic = geodesy::ecef_to_geodetic(sample.ecef_m);
    // Geometric footprint of the printed OCM altitude for the configured
    // minimum elevation.  0 deg is the spherical horizon (an upper bound);
    // 25 deg is a typical user-terminal mask.  Neither is an RF beam pattern:
    // this project has no published Starlink per-beam data.
    let Ok(footprint_radius_m) = elevation_mask_radius_m(geodetic.height_m, mask_deg) else {
        return;
    };
    let target_edge_m = footprint_radius_m / FOOTPRINT_CELLS_PER_RADIUS;
    let Ok((cell_resolution, cell_edge_m)) = select_resolution_for_edge(target_edge_m) else {
        return;
    };
    if let Ok(cells) = cells_around(
        geodetic.latitude_deg,
        geodetic.longitude_deg,
        footprint_radius_m,
        cell_resolution,
        H3_MAX_CELLS,
    ) {
        overlay.cells = cells
            .into_iter()
            .map(|cell| {
                cell.boundary_ecef_m
                    .into_iter()
                    .map(ecef_to_scene)
                    .collect()
            })
            .collect();
        overlay.circle = footprint_circle(
            geodetic.latitude_deg,
            geodetic.longitude_deg,
            footprint_radius_m,
        );
        overlay.cell_resolution = cell_resolution;
        overlay.cell_edge_m = cell_edge_m;
        overlay.center_latitude_deg = geodetic.latitude_deg;
        overlay.center_longitude_deg = geodetic.longitude_deg;
        overlay.footprint_radius_m = footprint_radius_m;
        overlay.elevation_mask_deg = mask_deg;
        overlay.key = Some(key);
    }
}

/// Geodesic circle of `radius_m` around a geodetic centre, sampled on the WGS84
/// ellipsoid at zero height and returned as scene coordinates.  The angular
/// radius is `radius / R_mean` (spherical footprint model), so the circle
/// appears as an ellipse whenever it is not centred under the camera.
fn footprint_circle(center_lat_deg: f64, center_lon_deg: f64, radius_m: f64) -> Vec<Vec3> {
    const SEGMENTS: usize = 180;
    if !(radius_m > 0.0) || !radius_m.is_finite() {
        return Vec::new();
    }
    let phi = center_lat_deg.to_radians();
    let lambda = center_lon_deg.to_radians();
    let u = Vec3::new(
        (phi.cos() * lambda.cos()) as f32,
        (phi.cos() * lambda.sin()) as f32,
        phi.sin() as f32,
    );
    let reference = if u.z.abs() < 0.9 { Vec3::Z } else { Vec3::X };
    let n1 = u.cross(reference).normalize_or_zero();
    let n2 = u.cross(n1).normalize_or_zero();
    let psi = (radius_m / WGS84_MEAN_RADIUS_M) as f32;
    (0..=SEGMENTS)
        .map(|index| {
            let theta = std::f32::consts::TAU * index as f32 / SEGMENTS as f32;
            let v = u * psi.cos() + n1 * (psi.sin() * theta.cos()) + n2 * (psi.sin() * theta.sin());
            // Spherical point -> geodetic latitude/longitude -> ellipsoid surface.
            let sphere_ecef = [
                f64::from(v.x) * WGS84_MEAN_RADIUS_M,
                f64::from(v.y) * WGS84_MEAN_RADIUS_M,
                f64::from(v.z) * WGS84_MEAN_RADIUS_M,
            ];
            let surface = geodesy::ecef_to_geodetic(sphere_ecef);
            ecef_to_scene(geodesy::geodetic_to_ecef(Geodetic {
                latitude_deg: surface.latitude_deg,
                longitude_deg: surface.longitude_deg,
                height_m: 0.0,
            }))
        })
        .collect()
}

fn update_tle(
    time: Res<Time>,
    data: Res<ViewerData>,
    mut display: ResMut<TleDisplay>,
    mut meshes: ResMut<Assets<Mesh>>,
    points: Res<TlePointsMesh>,
) {
    display.last_update_s += time.delta_secs();
    if display.last_update_s < 1.0 {
        return;
    }
    display.last_update_s = 0.0;
    let Some(catalog) = &data.tle else {
        display.points.clear();
        display.epoch_raw = None;
        display.propagated = 0;
        display.failures = 0;
        display.last_revision = data.tle_revision;
        write_point_mesh(&mut meshes, &points.mesh, &[]);
        return;
    };
    let Some(epoch) = selected_display_datetime(&data) else {
        return;
    };
    let label = epoch.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string();
    // Propagation over ~10k TLEs costs tens of milliseconds.  Only redo it when
    // the display epoch or the catalog actually changed.
    if display.last_revision == data.tle_revision
        && display.epoch_raw.as_deref() == Some(label.as_str())
    {
        return;
    }
    let propagation = catalog.propagate_ecef_km(epoch);
    let selected = data.satellite.as_deref();
    let propagated = propagation.positions.len();
    display.failures = propagation.failures.len();
    display.points = propagation
        .positions
        .into_iter()
        .filter(|position| {
            selected.map_or(true, |name| position.object_name.as_deref() != Some(name))
        })
        .map(|position| TleScenePoint {
            scene: ecef_to_scene([
                position.position_ecef_km[0] * 1000.0,
                position.position_ecef_km[1] * 1000.0,
                position.position_ecef_km[2] * 1000.0,
            ]),
        })
        .collect();
    display.propagated = propagated;
    display.last_revision = data.tle_revision;
    write_point_mesh(&mut meshes, &points.mesh, &display.points);
    display.epoch_raw = Some(label);
}

fn write_point_mesh(meshes: &mut Assets<Mesh>, handle: &Handle<Mesh>, points: &[TleScenePoint]) {
    if let Some(mut mesh) = meshes.get_mut(handle) {
        let centers: Vec<Vec3> = points.iter().map(|point| point.scene).collect();
        *mesh = build_point_mesh(&centers, TLE_POINT_RADIUS);
    }
}

/// Builds one triangle-list mesh with a small octahedron per centre.
///
/// A single 8-face glyph per satellite keeps ~10k satellites in one draw call
/// and one vertex buffer, instead of thousands of gizmo primitives.
fn build_point_mesh(centers: &[Vec3], radius: f32) -> Mesh {
    const FACES: [[usize; 3]; 8] = [
        [0, 2, 4],
        [0, 4, 3],
        [0, 3, 5],
        [0, 5, 2],
        [1, 4, 2],
        [1, 3, 4],
        [1, 5, 3],
        [1, 2, 5],
    ];
    let mut positions: Vec<[f32; 3]> = Vec::with_capacity(centers.len() * 24);
    let mut normals: Vec<[f32; 3]> = Vec::with_capacity(centers.len() * 24);
    for &center in centers {
        let axes = [
            center + Vec3::X * radius,
            center - Vec3::X * radius,
            center + Vec3::Y * radius,
            center - Vec3::Y * radius,
            center + Vec3::Z * radius,
            center - Vec3::Z * radius,
        ];
        for face in FACES {
            let a = axes[face[0]];
            let b = axes[face[1]];
            let c = axes[face[2]];
            let normal = (b - a).cross(c - a).normalize_or_zero();
            for vertex in [a, b, c] {
                positions.push(vertex.to_array());
                normals.push(normal.to_array());
            }
        }
    }
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    mesh
}

fn selected_display_datetime(data: &ViewerData) -> Option<chrono::NaiveDateTime> {
    if let Some(sample) = data.samples.get(data.current) {
        chrono::DateTime::parse_from_rfc3339(&sample.epoch_raw)
            .ok()
            .map(|datetime| datetime.naive_utc())
    } else {
        now_utc()
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn now_utc() -> Option<chrono::NaiveDateTime> {
    let elapsed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    chrono::DateTime::from_timestamp(elapsed.as_secs() as i64, elapsed.subsec_nanos())
        .map(|datetime| datetime.naive_utc())
}

#[cfg(target_arch = "wasm32")]
fn now_utc() -> Option<chrono::NaiveDateTime> {
    let milliseconds = js_sys::Date::now();
    let seconds = (milliseconds / 1000.0).floor() as i64;
    let nanos = ((milliseconds - seconds as f64 * 1000.0) * 1_000_000.0) as u32;
    chrono::DateTime::from_timestamp(seconds, nanos).map(|datetime| datetime.naive_utc())
}

fn update_globe(
    orbit: Res<OrbitCamera>,
    globe: Option<ResMut<globe::GlobeTiles>>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let Some(mut globe) = globe else {
        return;
    };
    globe.update(
        globe::desired_zoom(orbit.distance),
        &mut images,
        &mut materials,
    );
}

fn update_status(
    config: Res<SourceConfig>,
    data: Res<ViewerData>,
    overlay: Res<H3Overlay>,
    tle: Res<TleDisplay>,
    globe: Option<Res<globe::GlobeTiles>>,
    mut text: Single<&mut Text, With<StatusText>>,
) {
    if config.report.is_some() {
        text.0.clear();
        return;
    }
    let mut out = String::new();
    writeln!(
        out,
        "Starlink OCM viewer (Bevy 0.20 / WGS84 / ITRF2000 display)"
    )
    .ok();
    writeln!(
        out,
        "source: {}",
        if data.source.is_empty() {
            "unavailable"
        } else {
            &data.source
        }
    )
    .ok();
    writeln!(
        out,
        "status: {}",
        if data.status.is_empty() {
            "loading"
        } else {
            &data.status
        }
    )
    .ok();
    if let Some(satellite) = &data.satellite {
        writeln!(out, "satellite: {satellite}").ok();
    }
    if let Some(sample) = data.samples.get(data.current) {
        writeln!(out, "OCM epoch: {}", sample.epoch_raw).ok();
        match (sample.elevation_deg, sample.range_m, sample.visible) {
            (Some(elevation), Some(range), Some(visible)) => {
                writeln!(
                    out,
                    "elevation: {elevation:.3} deg, range: {:.1} km, visible: {visible}",
                    range / 1000.0
                )
                .ok();
            }
            _ => {
                writeln!(
                    out,
                    "elevation/range/visible: unavailable (no receiver coordinate supplied)"
                )
                .ok();
            }
        }
    }
    if let Some(scenario) = &data.scenario {
        writeln!(
            out,
            "loaded sats: {}, max visible: {}, best rank: {}",
            scenario.theoretical.loaded_satellites,
            scenario
                .theoretical
                .max_visible_loaded_set
                .map_or_else(|| "unavailable".into(), |n| n.to_string()),
            scenario.theoretical.best_design_rank
        )
        .ok();
        writeln!(
            out,
            "centimetre: {} (min satellites: null)",
            scenario.centimeter.status
        )
        .ok();
        writeln!(
            out,
            "orbit 1sigma max: {} m",
            optional_f64(scenario.theoretical.orbit_sigma_max_m)
        )
        .ok();
    }
    writeln!(
        out,
        "TLE display: {} ({} propagated, {} failures)",
        if data.tle_status.is_empty() {
            "unavailable"
        } else {
            &data.tle_status
        },
        tle.propagated,
        tle.failures
    )
    .ok();
    if !data.tle_source.is_empty() {
        writeln!(out, "TLE source: {}", data.tle_source).ok();
    }
    if let Some(globe) = &globe {
        writeln!(out, "{}", globe.status()).ok();
        writeln!(out, "map attribution: {}", globe.attribution()).ok();
    }
    if let Some(epoch) = &tle.epoch_raw {
        writeln!(out, "TLE display epoch: {epoch} (display_only)").ok();
    }
    if overlay.key.is_some() {
        writeln!(
            out,
            "H3 cells: r={} ({} cells, edge {:.1} km, display choice)",
            overlay.cell_resolution,
            overlay.cells.len(),
            overlay.cell_edge_m / 1000.0
        )
        .ok();
        writeln!(
            out,
            "footprint: elevation >= {:.1} deg, radius {:.1} km, centre {:.6}, {:.6}",
            overlay.elevation_mask_deg,
            overlay.footprint_radius_m / 1000.0,
            overlay.center_latitude_deg,
            overlay.center_longitude_deg
        )
        .ok();
    } else {
        writeln!(
            out,
            "H3: unavailable (requires a usable OCM state and elevation-mask cover)"
        )
        .ok();
    }
    writeln!(out, "keys: N/P epoch, A/D yaw, W/S pitch, +/- zoom").ok();
    writeln!(
        out,
        "mouse: drag (left/right/middle) to orbit, wheel to zoom"
    )
    .ok();
    writeln!(
        out,
        "note: H3 footprint is geometric (elevation mask), not RF/sensor coverage"
    )
    .ok();
    writeln!(
        out,
        "note: display light is not the Sun; no EOP/UT1/polar motion is applied"
    )
    .ok();
    text.0 = out;
}

fn draw_scene(mut gizmos: Gizmos, data: Res<ViewerData>, overlay: Res<H3Overlay>) {
    for cell in &overlay.cells {
        gizmos.linestrip(cell.iter().copied(), Color::srgba(0.2, 1.0, 0.4, 0.55));
    }
    // Footprint boundary: a geodesic circle, which reads as an ellipse unless
    // it is centred under the camera.
    if overlay.circle.len() > 2 {
        gizmos.linestrip(overlay.circle.iter().copied(), Color::srgb(1.0, 0.82, 0.25));
    }
    // TLE satellites are drawn by the merged point mesh, not here: only the
    // selected OCM satellite gets a track.
    if data.samples.len() > 1 {
        let low = data.current.saturating_sub(TRACK_HALF_SAMPLES);
        let high = (data.current + TRACK_HALF_SAMPLES).min(data.samples.len() - 1);
        let orbit: Vec<Vec3> = data.samples[low..=high]
            .iter()
            .map(|sample| sample.scene)
            .collect();
        if orbit.len() > 1 {
            gizmos.linestrip(orbit, Color::srgb(1.0, 0.62, 0.2));
        }
    }
    if let Some(sample) = data.samples.get(data.current) {
        gizmos.sphere(sample.scene, 0.05, Color::srgb(1.0, 1.0, 0.2));
    }
    if let Some(receiver) = data.receiver {
        let scene = ecef_to_scene(receiver.ecef_m());
        gizmos.sphere(scene, 0.04, Color::srgb(0.2, 1.0, 0.4));
        if let Some(sample) = data.samples.get(data.current) {
            gizmos.line(scene, sample.scene, Color::srgba(0.2, 1.0, 0.4, 0.5));
        }
    }
}

fn ecef_to_scene(ecef_m: [f64; 3]) -> Vec3 {
    Vec3::new(
        (ecef_m[0] / METERS_PER_SCENE_UNIT) as f32,
        (ecef_m[2] / METERS_PER_SCENE_UNIT) as f32,
        (-ecef_m[1] / METERS_PER_SCENE_UNIT) as f32,
    )
}

fn optional_f64(value: Option<f64>) -> String {
    value.map_or("null".to_string(), |value| format!("{value:.3}"))
}

#[cfg(not(target_arch = "wasm32"))]
fn source_config() -> SourceConfig {
    let args: Vec<String> = std::env::args().skip(1).collect();
    SourceConfig {
        report: optional(&args, "--report").map(str::to_string),
        ocm: optional(&args, "--ocm").map(str::to_string),
        tle: optional(&args, "--tle").map(str::to_string),
        latitude_deg: optional(&args, "--lat").and_then(|text| text.parse().ok()),
        longitude_deg: optional(&args, "--lon").and_then(|text| text.parse().ok()),
        ellipsoid_height_m: optional(&args, "--alt").and_then(|text| text.parse().ok()),
        elevation_mask_deg: if args.iter().any(|s| s == "--mask") {
            optional(&args, "--mask").and_then(parse_mask)
        } else {
            Some(0.0)
        },
        shot: optional(&args, "--shot").map(str::to_string),
    }
}

#[cfg(target_arch = "wasm32")]
fn source_config() -> SourceConfig {
    let search = web_sys::window()
        .and_then(|window| window.location().search().ok())
        .unwrap_or_default();
    let mut config = SourceConfig {
        elevation_mask_deg: Some(0.0),
        ..Default::default()
    };
    if !search
        .trim_start_matches('?')
        .split('&')
        .any(|p| p.starts_with("ocm=") || p.starts_with("tle=") || p == "view=orbit")
    {
        config.report = Some("browser".into());
    }
    for pair in search.trim_start_matches('?').split('&') {
        let Some((key, value)) = pair.split_once('=') else {
            continue;
        };
        match key {
            "ocm" => config.ocm = Some(value.to_string()),
            "tle" => config.tle = Some(value.to_string()),
            "lat" => config.latitude_deg = value.parse().ok(),
            "lon" => config.longitude_deg = value.parse().ok(),
            "alt" => config.ellipsoid_height_m = value.parse().ok(),
            "mask" => config.elevation_mask_deg = parse_mask(value),
            _ => {}
        }
    }
    config
}

#[cfg(not(target_arch = "wasm32"))]
fn optional<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter()
        .position(|argument| argument == name)
        .and_then(|index| args.get(index + 1))
        .map(String::as_str)
}

fn parse_mask(text: &str) -> Option<f64> {
    text.parse().ok().filter(|v| (0.0..=90.0).contains(v))
}

fn parse_into(
    data: &mut ViewerData,
    config: &SourceConfig,
    source: &str,
    text: &str,
) -> std::result::Result<(), String> {
    let mask = config
        .elevation_mask_deg
        .ok_or("invalid elevation mask in source configuration")?;
    let ocm = parse_ocm(text).map_err(|error| error.to_string())?;
    let receiver = receiver_from_config(config)?;
    let satellite = ocm.object_name().map(str::to_string);
    let mut samples = Vec::new();
    let mut scenario = None;
    if let Some(receiver) = receiver {
        let report = evaluate(
            &[OcmInput {
                source: source.to_string(),
                ocm: ocm.clone(),
            }],
            receiver,
            ScenarioOptions {
                elevation_mask_deg: mask,
            },
        )
        .map_err(|error| error.to_string())?;
        if let Some(track) = report.tracks.first() {
            for epoch in &track.epochs {
                samples.push(TrackSample {
                    epoch_raw: epoch.epoch_raw.clone(),
                    scene: ecef_to_scene(epoch.position_ecef_m),
                    ecef_m: epoch.position_ecef_m,
                    visible: Some(epoch.visible),
                    elevation_deg: Some(epoch.elevation_deg),
                    range_m: Some(epoch.range_m),
                });
            }
        }
        scenario = Some(report);
    } else if let Some(trajectory) = first_cartpv(&ocm) {
        for state in &trajectory.states {
            let (Some(position), Some(_velocity)) = (state.position_km, state.velocity_km_s) else {
                continue;
            };
            let ecef_m = [
                position[0] * 1000.0,
                position[1] * 1000.0,
                position[2] * 1000.0,
            ];
            samples.push(TrackSample {
                epoch_raw: state.epoch.raw.clone(),
                scene: ecef_to_scene(ecef_m),
                ecef_m,
                visible: None,
                elevation_deg: None,
                range_m: None,
            });
        }
    }
    if samples.is_empty() {
        return Err("no usable EARTH/ITRF2000 CARTPV states with UTC, position, velocity and declared km/km/s units".to_string());
    }
    data.source = source.to_string();
    data.satellite = satellite;
    data.samples = samples;
    data.current = 0;
    data.receiver = receiver;
    data.scenario = scenario;
    data.status = if data.receiver.is_some() {
        "underdetermined (geometric visibility only)".to_string()
    } else {
        "no receiver coordinate; orbit displayed without geometry".to_string()
    };
    data.focus_pending = true;
    Ok(())
}

/// Frames the orbit camera on the selected satellite's sub-point once per OCM
/// load.  This is a view choice derived from the printed OCM position; it
/// changes no measured or fitted value.
fn focus_on_load(mut data: ResMut<ViewerData>, mut orbit: ResMut<OrbitCamera>) {
    if !data.focus_pending {
        return;
    }
    let Some(sample) = data.samples.get(data.current) else {
        return;
    };
    let geodetic = geodesy::ecef_to_geodetic(sample.ecef_m);
    orbit.yaw = -geodetic.longitude_deg.to_radians() as f32;
    orbit.pitch = (geodetic.latitude_deg.to_radians() as f32).clamp(-1.45, 1.45);
    data.focus_pending = false;
}

fn receiver_from_config(config: &SourceConfig) -> std::result::Result<Option<Receiver>, String> {
    match (
        config.latitude_deg,
        config.longitude_deg,
        config.ellipsoid_height_m,
    ) {
        (Some(latitude), Some(longitude), Some(height)) => {
            Receiver::new(latitude, longitude, height)
                .map(Some)
                .map_err(|error| error.to_string())
        }
        (None, None, None) => Ok(None),
        _ => Err("receiver needs all of --lat/--lon/--alt (or ?lat=&lon=&alt=)".to_string()),
    }
}

fn first_cartpv(ocm: &Ocm) -> Option<&starlink_downlink::ephemeris::ocm::Trajectory> {
    if ocm.time_system() != Some("UTC") {
        return None;
    }
    ocm.trajectories.iter().find(|t| {
        t.trajectory_type.as_deref() == Some("CARTPV")
            && t.center_name.as_deref() == Some("EARTH")
            && t.ref_frame.as_deref() == Some("ITRF2000")
            && starlink_downlink::scenario::trajectory_units_are_km(t.units.as_deref())
    })
}
