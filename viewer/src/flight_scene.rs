//! Flight reports in the same Earth-fixed frame as the existing Bevy globe.
use super::{OrbitCamera, SourceConfig, ecef_to_scene, parse_ocm};
use bevy::prelude::*;
use serde::Deserialize;
use serde_json::json;
use starlink_downlink::ephemeris::ocm::Epoch;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
struct Report {
    schema: String,
    epochs: Vec<Pose>,
    #[serde(default)]
    acquisitions: Vec<Acquisition>,
    #[serde(default)]
    orbit_coverage: Coverage,
    pose_source_kind: Option<String>,
}
#[derive(Deserialize)]
struct Acquisition {
    segments: Vec<Segment>,
}
#[derive(Deserialize)]
struct Segment {
    #[serde(default)]
    verified_code5_records: Vec<CaptureRecord>,
}
#[derive(Deserialize)]
struct CaptureRecord {
    fleet_number: u16,
    counter: u32,
    message_utc: Option<String>,
    satellite_position_ecef_m: Option<[f64; 3]>,
    ground_vector_ecef_m: Option<[f64; 3]>,
}
impl CaptureRecord {
    fn points(&self) -> (Option<Vec3>, Option<Vec3>) {
        (
            self.satellite_position_ecef_m.map(ecef_to_scene),
            self.ground_vector_ecef_m.map(ecef_to_scene),
        )
    }

    fn centre(&self) -> Option<Vec3> {
        match self.points() {
            (Some(s), Some(g)) => Some((s + g) * 0.5),
            (s, g) => s.or(g),
        }
    }
}
#[derive(Deserialize, Default)]
struct Coverage {
    first_common_utc: Option<String>,
}
#[derive(Deserialize)]
struct Pose {
    utc: String,
    antenna_position_ecef_m: Option<[f64; 3]>,
    position_covariance_ecef_m2: Option<[[f64; 3]; 3]>,
    #[serde(skip)]
    ellipsoid: Option<[[f64; 3]; 3]>,
    body_from_ecef_wxyz: Option<[f64; 4]>,
    antenna_from_body_wxyz: Option<[f64; 4]>,
    actual_in_band_simultaneously_received_count: Option<usize>,
    #[serde(default)]
    satellites: Vec<Link>,
}
#[derive(Deserialize)]
struct Link {
    object_name: String,
    ocm_utc: String,
    position_ecef_m: Option<[f64; 3]>,
    above_mask: Option<bool>,
    passes_nominal_link_model: Option<bool>,
}
struct Track {
    name: String,
    previous: BTreeMap<String, String>,
    samples: Vec<(String, Vec3)>,
}
impl Track {
    fn at(&self, utc: &str) -> Result<usize, usize> {
        self.samples.binary_search_by(|(s, _)| s.as_str().cmp(utc))
    }
}
#[derive(Resource, Default)]
pub(super) struct FlightScene {
    tracks: Vec<Track>,
    poses: BTreeMap<String, Pose>,
    epochs: Vec<String>,
    records: Vec<CaptureRecord>,
    capture: bool,
    other_index: usize,
    index: usize,
    loaded: bool,
    follow: bool,
    pose_source: Option<String>,
    message: String,
}
const PALETTE: [[u8; 3]; 4] = [
    [76, 233, 255],
    [255, 187, 83],
    [228, 138, 255],
    [112, 230, 147],
];
fn tint(i: usize) -> Color {
    let [r, g, b] = PALETTE[i % PALETTE.len()];
    Color::srgb_u8(r, g, b)
}
type Samples = BTreeMap<String, BTreeMap<String, [f64; 3]>>;
fn insert(tracks: &mut Samples, name: &str, utc: String, point: [f64; 3]) -> Result<(), String> {
    if name.trim().is_empty() || !point.into_iter().all(f64::is_finite) {
        return Err("缺少卫星名称或有效 ECEF 位置".into());
    }
    if tracks
        .entry(name.to_owned())
        .or_default()
        .insert(utc, point)
        .is_some_and(|old| old != point)
    {
        return Err(format!("{name} 同一 UTC 有冲突的坐标"));
    }
    Ok(())
}
fn time(s: &str) -> Result<String, String> {
    Epoch::parse_utc(s)
        .map(|e| e.canonical_utc)
        .map_err(|e| e.to_string())
}
impl FlightScene {
    fn read(raw: &str, orbits: &[String], prefer_capture: bool) -> Result<Self, String> {
        let r: Report = serde_json::from_str(raw).map_err(|e| e.to_string())?;
        if r.schema != "leopnt-flight-report/v1" {
            return Err("请选择飞行仿真报告".into());
        }
        let mut tracks = Samples::new();
        let mut edges: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
        let mut poses = BTreeMap::new();
        for text in orbits {
            let ocm = parse_ocm(text).map_err(|e| e.to_string())?;
            let name = ocm.object_name().ok_or("OCM 缺少卫星名")?;
            if ocm.time_system() != Some("UTC") {
                return Err("OCM 缺少 UTC 时标".into());
            }
            for t in &ocm.trajectories {
                if t.trajectory_type.as_deref() != Some("CARTPV")
                    || t.center_name.as_deref() != Some("EARTH")
                    || t.ref_frame.as_deref() != Some("ITRF2000")
                    || !starlink_downlink::scenario::trajectory_units_are_km(t.units.as_deref())
                {
                    continue;
                }
                // Draw guides only within a single trajectory and a run of equally
                // spaced printed states. No state is sampled along the guide.
                let previous = edges.entry(name.to_owned()).or_default();
                for triple in t.states.windows(3) {
                    let [a, b, c] = triple else { continue };
                    if triple
                        .iter()
                        .any(|s| s.position_km.is_none() || s.velocity_km_s.is_none())
                    {
                        continue;
                    }
                    if let (Some(x), Some(y), Some(z)) =
                        (a.epoch.unix_ns, b.epoch.unix_ns, c.epoch.unix_ns)
                    {
                        if y > x && y - x == z - y {
                            previous.insert(
                                b.epoch.canonical_utc.clone(),
                                a.epoch.canonical_utc.clone(),
                            );
                            previous.insert(
                                c.epoch.canonical_utc.clone(),
                                b.epoch.canonical_utc.clone(),
                            );
                        }
                    }
                }
                for state in &t.states {
                    if let (Some(p), Some(_)) = (state.position_km, state.velocity_km_s) {
                        insert(
                            &mut tracks,
                            name,
                            state.epoch.canonical_utc.clone(),
                            p.map(|v| v * 1000.0),
                        )?;
                    }
                }
            }
        }
        for mut p in r.epochs {
            p.ellipsoid = p
                .position_covariance_ecef_m2
                .map(starlink_downlink::simulation::flight::position_ellipsoid_basis)
                .transpose()
                .map_err(|e| e.to_string())?;

            let utc = time(&p.utc)?;
            for s in &p.satellites {
                if time(&s.ocm_utc)? != utc {
                    return Err("逐星链路与飞行历元 UTC 冲突".into());
                }
                if let Some(x) = s.position_ecef_m {
                    insert(&mut tracks, &s.object_name, utc.clone(), x)?;
                }
            }
            if poses.insert(utc, p).is_some() {
                return Err("飞行历元 UTC 重复".into());
            }
        }
        let mut times: BTreeSet<String> = poses.keys().cloned().collect();
        let tracks = tracks
            .into_iter()
            .map(|(name, states)| {
                times.extend(states.keys().cloned());
                Track {
                    previous: edges.remove(&name).unwrap_or_default(),
                    name,
                    samples: states
                        .into_iter()
                        .map(|(t, p)| (t, ecef_to_scene(p)))
                        .collect(),
                }
            })
            .collect();
        let epochs: Vec<_> = times.into_iter().collect();
        let start = poses
            .keys()
            .next()
            .cloned()
            .or(r.orbit_coverage.first_common_utc);
        let index = start
            .and_then(|s| epochs.binary_search(&s).ok())
            .unwrap_or(0);
        let records: Vec<_> = r
            .acquisitions
            .into_iter()
            .flat_map(|a| a.segments)
            .flat_map(|s| s.verified_code5_records)
            .collect();
        let capture = !records.is_empty() && (prefer_capture || epochs.is_empty());
        Ok(Self {
            tracks,
            poses,
            epochs,
            index: if capture { 0 } else { index },
            other_index: if capture { index } else { 0 },
            capture,
            records,
            loaded: true,
            pose_source: r.pose_source_kind,
            ..default()
        })
    }
    fn steps(&self) -> usize {
        if self.capture {
            self.records.len()
        } else {
            self.epochs.len()
        }
    }
    fn record(&self) -> Option<&CaptureRecord> {
        self.capture.then(|| self.records.get(self.index)).flatten()
    }
    fn pose(&self) -> Option<&Pose> {
        if self.capture {
            return None;
        }
        self.epochs.get(self.index).and_then(|t| self.poses.get(t))
    }
    fn aircraft(&self) -> Option<Vec3> {
        self.pose()?.antenna_position_ecef_m.map(ecef_to_scene)
    }
    fn focus(&mut self, cam: &mut OrbitCamera, subject: &str) {
        self.follow = subject == "aircraft" && self.aircraft().is_some();
        if let Some(r) = self.record() {
            let Some(centre) = r.centre() else { return };
            let Some(radial) = centre.try_normalize() else {
                return;
            };
            let n = if subject == "all" {
                radial
            } else {
                // An oblique viewing angle separates the decoded endpoints on screen.
                (radial * 0.37 + radial.any_orthonormal_vector()).normalize_or_zero()
            };
            cam.target = if subject == "all" { Vec3::ZERO } else { centre };
            let (sat, ground) = r.points();
            let span = sat.zip(ground).map(|(s, g)| s.distance(g));
            cam.distance = if subject == "all" {
                20.0
            } else {
                span.unwrap_or(0.0).mul_add(3.0, 0.45)
            };
            cam.yaw = n.z.atan2(n.x);
            cam.pitch = n.y.asin().clamp(-1.45, 1.45);
            return;
        }
        let Some(t) = self.epochs.get(self.index) else {
            return;
        };
        let at = self
            .tracks
            .iter()
            .filter(|tr| subject == "all" || tr.name == subject)
            .filter_map(|tr| tr.at(t).ok().map(|i| tr.samples[i].1.normalize_or_zero()))
            .fold(Vec3::ZERO, |a, b| a + b);
        let direction = if self.follow {
            self.aircraft().unwrap()
        } else if at.length_squared() > 0.0001 {
            at
        } else {
            self.aircraft().unwrap_or(Vec3::Z)
        };
        let n = direction.normalize_or_zero();
        cam.target = if self.follow {
            self.aircraft().unwrap()
        } else {
            Vec3::ZERO
        };
        cam.distance = if self.follow { 0.045 } else { 20.0 };
        cam.yaw = n.z.atan2(n.x);
        cam.pitch = n.y.asin().clamp(-1.45, 1.45);
    }
    fn status(&self) -> String {
        let record = self.record();
        let utc = if self.capture {
            record.and_then(|r| r.message_utc.as_ref())
        } else {
            self.epochs.get(self.index)
        };
        let visible: Vec<_> = self
            .tracks
            .iter()
            .filter(|_| !self.capture)
            .enumerate()
            .map(|(i, tr)| {
                let sample = utc.and_then(|t| tr.at(t).ok());
                json!({"name":tr.name,"color":PALETTE[i%PALETTE.len()],"at_epoch":sample.is_some()})
            })
            .collect();
        let pose = self.pose();
        json!({"utc":utc,"index":self.index,"epochs":self.steps(),"orbits":visible,"aircraft":self.aircraft().is_some(),
            "capture": self.capture, "has_capture": !self.records.is_empty(), "has_orbits_or_poses": !self.epochs.is_empty(),
            "record": record.map(|r| json!({"fleet":r.fleet_number,"counter":r.counter,"satellite":r.satellite_position_ecef_m.is_some(),"ground":r.ground_vector_ecef_m.is_some()})),
            "body":pose.and_then(|p|p.body_from_ecef_wxyz).is_some(),"pose_source":self.pose_source,"ellipsoid":pose.and_then(|p|p.ellipsoid).is_some(),
            "in_band":pose.and_then(|p|p.actual_in_band_simultaneously_received_count),"message":self.message}).to_string()
    }
}
#[cfg(target_arch = "wasm32")]
fn take(key: &str) -> Option<String> {
    let win = web_sys::window()?;
    let value = js_sys::Reflect::get(&win, &key.into()).ok()?.as_string()?;
    let _ = js_sys::Reflect::delete_property(&win, &key.into());
    Some(value)
}
#[derive(Deserialize)]
struct Input {
    report: String,
    orbits: Vec<String>,
    #[serde(default)]
    capture: bool,
}

pub(super) fn control(
    config: Res<SourceConfig>,
    mut scene: ResMut<FlightScene>,
    mut camera: ResMut<OrbitCamera>,
    keys: Res<ButtonInput<KeyCode>>,
) {
    let Some(_source) = &config.report else {
        return;
    };
    let mut changed = false;
    #[cfg(target_arch = "wasm32")]
    let input: Option<Result<Input, String>> =
        take("leopntSceneInput").map(|s| serde_json::from_str(&s).map_err(|e| e.to_string()));
    #[cfg(not(target_arch = "wasm32"))]
    let input = (!scene.loaded).then(|| {
        let report = std::fs::read_to_string(_source).map_err(|e| e.to_string())?;
        let orbits = config
            .ocm
            .iter()
            .map(|p| super::read_source_text(p))
            .collect::<Result<_, _>>()?;
        Ok::<_, String>(Input {
            report,
            orbits,
            capture: false,
        })
    });
    if let Some(input) = input {
        *scene = match input.and_then(|v| FlightScene::read(&v.report, &v.orbits, v.capture)) {
            Ok(s) => s,
            Err(message) => FlightScene {
                loaded: true,
                message,
                ..default()
            },
        };
        let subject = if scene.capture { "record" } else { "all" };
        scene.focus(&mut camera, subject);
        changed = true;
    }
    #[cfg(target_arch = "wasm32")]
    if let Some(layer) = take("leopntLayer") {
        let capture = layer == "capture";
        if capture != scene.capture
            && (if capture {
                !scene.records.is_empty()
            } else {
                !scene.epochs.is_empty()
            })
        {
            (scene.index, scene.other_index) = (scene.other_index, scene.index);
            scene.capture = capture;
            scene.focus(&mut camera, if capture { "record" } else { "all" });
            changed = true;
        }
    }
    let previous = scene.index;
    if scene.steps() != 0 {
        if keys.just_pressed(KeyCode::KeyN) {
            scene.index = (scene.index + 1).min(scene.steps() - 1);
        }
        if keys.just_pressed(KeyCode::KeyP) {
            scene.index = scene.index.saturating_sub(1);
        }
    }
    #[cfg(target_arch = "wasm32")]
    {
        if let Some(i) = take("leopntEpoch")
            .and_then(|s| s.parse::<usize>().ok())
            .filter(|&i| i < scene.steps())
        {
            scene.index = i;
        }
        if let Some(focus) = take("leopntFocus") {
            scene.focus(&mut camera, &focus);
            changed = true;
        }
    }
    if scene.index != previous && scene.capture && camera.target != Vec3::ZERO {
        if let Some(centre) = scene.record().and_then(CaptureRecord::centre) {
            camera.target = centre;
        }
    }
    if scene.index != previous && scene.follow {
        if let Some(p) = scene.aircraft() {
            camera.target = p;
        } else {
            scene.focus(&mut camera, "all");
        }
    }
    if changed || scene.index != previous {
        #[cfg(target_arch = "wasm32")]
        if let Some(win) = web_sys::window() {
            let _ = js_sys::Reflect::set(&win, &"leopntSceneStatus".into(), &scene.status().into());
        }
        #[cfg(not(target_arch = "wasm32"))]
        info!("{}", scene.status());
    }
}
fn rotation([w, x, y, z]: [f64; 4]) -> Option<Quat> {
    let q = Quat::from_xyzw(x as f32, y as f32, z as f32, w as f32);
    (q.is_finite() && (q.length() - 1.0).abs() < 0.00001).then(|| q.normalize())
}
fn scene_direction(v: Vec3) -> Vec3 {
    Vec3::new(v.x, v.z, -v.y)
}
pub(super) fn draw(
    scene: Res<FlightScene>,
    camera: Res<OrbitCamera>,
    mut gizmos: Gizmos,
    mut grid: Local<Option<Vec<Vec<Vec3>>>>,
) {
    if scene.steps() == 0 {
        return;
    }
    let grid = grid.get_or_insert_with(|| {
        // Display graticule on the WGS84 ellipsoid, including offline mode.
        let surface = |lat: f64, lon: f64| {
            let (sl, cl) = lat.to_radians().sin_cos();
            let (sn, cn) = lon.to_radians().sin_cos();
            let a = super::WGS84_A;
            let b = super::WGS84_B;
            let n = a / (1.0 - (1.0 - b * b / (a * a)) * sl * sl).sqrt();
            ecef_to_scene([n * cl * cn, n * cl * sn, n * b * b / (a * a) * sl])
        };
        let mut grid = Vec::new();
        for lat in (-60..=60).step_by(30) {
            grid.push(
                (-180..=180)
                    .step_by(3)
                    .map(|lon| surface(lat as f64, lon as f64))
                    .collect(),
            );
        }
        for lon in (-180..180).step_by(30) {
            grid.push(
                (-90..=90)
                    .step_by(3)
                    .map(|lat| surface(lat as f64, lon as f64))
                    .collect(),
            );
        }
        grid
    });
    for line in grid {
        gizmos.linestrip(line.iter().copied(), Color::srgba(0.40, 0.71, 0.74, 0.35));
    }
    let radius = (camera.distance * 0.0035).min(0.07);
    if let Some(record) = scene.record() {
        let (sat, ground) = record.points();
        let cyan = tint(0);
        let amber = tint(1);
        if let Some(s) = sat {
            gizmos.sphere(s, radius * 1.7, cyan);
            gizmos.cross(s, radius * 2.7, cyan);
        }
        if let Some(g) = ground {
            if let Ok(normal) = Dir3::new(g) {
                gizmos.circle(
                    Isometry3d::new(g, Quat::from_rotation_arc(Vec3::Z, *normal)),
                    radius * 1.8,
                    amber,
                );
            }
            gizmos.cross(g, radius, amber);
        }
        if let (Some(s), Some(g)) = (sat, ground) {
            gizmos.line(s, g, amber);
        }
        return;
    }
    let Some(t) = scene.epochs.get(scene.index) else {
        return;
    };
    for (i, tr) in scene.tracks.iter().enumerate() {
        let sample = tr.at(t);
        let centre = match sample {
            Ok(i) | Err(i) => i,
        };
        let lo = centre
            .saturating_sub(48)
            .min(tr.samples.len().saturating_sub(97));
        let hi = (lo + 97).min(tr.samples.len());
        for pair in tr.samples[lo..hi].windows(2) {
            if tr.previous.get(&pair[1].0) == Some(&pair[0].0) {
                gizmos.line(pair[0].1, pair[1].1, tint(i));
            }
        }
        for (_, p) in &tr.samples[lo..hi] {
            gizmos.cross(*p, 0.022, tint(i));
        }
        if let Ok(j) = sample {
            let p = tr.samples[j].1;
            gizmos.sphere(p, radius, tint(i));
            gizmos.cross(p, radius * 1.5, tint(i));
        }
    }
    let Some(p) = scene.pose() else { return };
    let Some(rx) = scene.aircraft() else { return };
    let green = Color::srgb_u8(124, 255, 155);
    gizmos.sphere(rx, radius, green);
    if let (Some(origin), Some(b)) = (p.antenna_position_ecef_m, p.ellipsoid) {
        for (a, c) in [(0, 1), (1, 2), (2, 0)] {
            let contour = (0..=64).map(|i| {
                let (sin, cos) = (std::f64::consts::TAU * f64::from(i) / 64.0).sin_cos();
                ecef_to_scene(std::array::from_fn(|j| {
                    origin[j] + b[j][a] * cos + b[j][c] * sin
                }))
            });
            gizmos.linestrip(contour, Color::srgb_u8(255, 133, 219));
        }
    }
    // Discrete trajectory samples only. Their spacing is never filled in.
    let mut footprints = scene.poses.range(..=t.clone()).rev().take(64);
    for (_, s) in &mut footprints {
        if let Some(v) = s.antenna_position_ecef_m {
            gizmos.cross(ecef_to_scene(v), radius * 0.2, green);
        }
    }
    if let Some(body) = p.body_from_ecef_wxyz.and_then(rotation) {
        for (axis, c) in [
            (Vec3::X, Color::srgb(1.0, 0.3, 0.3)),
            (Vec3::Y, green),
            (Vec3::Z, Color::srgb(0.3, 0.6, 1.0)),
        ] {
            gizmos.arrow(
                rx,
                rx + scene_direction(body.inverse() * axis) * radius * 5.0,
                c,
            );
        }
        if let Some(mount) = p.antenna_from_body_wxyz.and_then(rotation) {
            for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
                gizmos.arrow(
                    rx,
                    rx + scene_direction((mount * body).inverse() * axis) * radius * 3.0,
                    Color::WHITE,
                );
            }
        }
    }
    for s in &p.satellites {
        if s.above_mask != Some(true) {
            continue;
        }
        if let Some(end) = scene
            .tracks
            .iter()
            .find(|v| v.name == s.object_name)
            .and_then(|v| v.at(t).ok().map(|i| v.samples[i].1))
        {
            let color = if s.passes_nominal_link_model == Some(true) {
                green
            } else {
                Color::srgb_u8(155, 161, 185)
            };
            gizmos.line(rx, end, color);
        }
    }
}

#[cfg(target_arch = "wasm32")]
pub(super) fn labels(
    scene: Res<FlightScene>,
    camera: Single<(&Camera, &GlobalTransform), With<Camera3d>>,
    mut previous: Local<String>,
) {
    if !scene.loaded {
        return;
    }
    let (cam, transform) = *camera;
    let eye = transform.translation();
    let radii = Vec3::new(
        super::WGS84_A as f32,
        super::WGS84_B as f32,
        super::WGS84_A as f32,
    ) / super::METERS_PER_SCENE_UNIT as f32;
    let mut items = Vec::new();
    let mut add = |name: &str, p: Vec3| {
        // Test the full camera-to-marker segment against the opaque ellipsoid.
        let origin = eye / radii;
        let delta = (p - eye) / radii;
        let nearest = (-origin.dot(delta) / delta.length_squared()).clamp(0.0, 1.0);
        if (origin + nearest * delta).length_squared() < 1.0 - 1e-6 {
            return;
        }
        if let Ok(pos) = cam.world_to_viewport(transform, p) {
            items.push((name.to_owned(), pos.x.round() as i32, pos.y.round() as i32));
        }
    };
    if let Some(record) = scene.record() {
        let (sat, ground) = record.points();
        if let Some(s) = sat {
            add(&format!("卫星 · fleet {}", record.fleet_number), s);
        }
        if let Some(g) = ground {
            add("Code 5 地面向量", g);
        }
    } else if let Some(t) = scene.epochs.get(scene.index) {
        for tr in &scene.tracks {
            if let Ok(i) = tr.at(t) {
                add(&tr.name, tr.samples[i].1);
            }
        }
        if let Some(p) = scene.aircraft() {
            add("无人机 · 相位中心", p);
        }
    }
    let text = serde_json::to_string(&items).unwrap_or_default();
    if *previous != text {
        if let Some(w) = web_sys::window() {
            let _ = js_sys::Reflect::set(&w, &"leopntSceneLabels".into(), &text.clone().into());
        }
        *previous = text;
    }
}
