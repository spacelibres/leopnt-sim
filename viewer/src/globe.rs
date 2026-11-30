//! MapLibre-compatible raster basemap draped on the WGS84 globe.
//!
//! The texture is a Web-Mercator tile atlas built from a public raster XYZ
//! source.  The sphere's UVs are remapped to Mercator so a standard PBR
//! material samples the atlas without a custom shader.  LOD is selected from
//! the orbit camera distance: z0..z4 load 1, 4, 16, 64 or 256 tiles.
//!
//! This is display-only data.  Map tiles are never used by `scenario`,
//! visibility, Doppler, rank, or localization code, and a tile gap is shown as
//! a hole rather than filled with a plausible colour.

#[cfg(target_arch = "wasm32")]
use bevy::asset::RenderAssetUsages;
#[cfg(target_arch = "wasm32")]
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;
#[cfg(target_arch = "wasm32")]
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use starlink_downlink::maplibre::{TileScheme, TileSource};

#[cfg(target_arch = "wasm32")]
use std::cell::RefCell;
#[cfg(target_arch = "wasm32")]
use std::collections::VecDeque;
#[cfg(target_arch = "wasm32")]
use std::rc::Rc;

/// Raster tile edge in pixels.  The current provider returns 256 px PNGs.
#[cfg(target_arch = "wasm32")]
pub const TILE_SIZE: u32 = 256;

/// Highest zoom level requested from the provider.  z4 is a 4096 x 4096 atlas
/// (256 tiles); z5 would exceed the WebGL2 minimum texture limit and is not
/// requested.
pub const MAX_ZOOM: u8 = 4;

/// Required attribution for the default raster source.
pub const ATTRIBUTION: &str = "(c) OpenStreetMap contributors";

/// Default MapLibre-compatible raster source.  It is a runtime URL, not data
/// embedded in the binary.
pub const DEFAULT_TILES: &str = "https://tile.openstreetmap.org/{z}/{x}/{y}.png";

/// Select a tile zoom from the orbit camera distance (scene units, 1000 km).
///
/// The thresholds are a display choice: they keep roughly one texel per
/// screen pixel over the globe as the camera moves from 60 to 7 units.  They
/// do not carry a measurement claim.
pub fn desired_zoom(distance: f32) -> u8 {
    if distance > 45.0 {
        0
    } else if distance > 30.0 {
        1
    } else if distance > 20.0 {
        2
    } else if distance > 11.0 {
        3
    } else {
        4
    }
}

/// Rewrite the Bevy UV sphere's equirectangular UVs to Web Mercator.
///
/// Bevy's UV sphere has `u = 0` at longitude 0 and `v = 0` at the north pole.
/// A Web-Mercator atlas has `u = 0` at -180 deg, so `u` is shifted by half a
/// turn.  `v` is the Mercator ordinate, clamped at the poles.  Sampling uses
/// `Repeat` in u and `ClampToEdge` in v, so the antimeridian and poles do not
/// introduce a visible gap.
pub fn remap_sphere_uvs(mesh: &mut Mesh) {
    let positions = mesh
        .attribute(Mesh::ATTRIBUTE_POSITION)
        .and_then(|attribute| attribute.as_float3())
        .map(<[[f32; 3]]>::to_vec);
    let uvs = match mesh.attribute(Mesh::ATTRIBUTE_UV_0) {
        Some(bevy::mesh::VertexAttributeValues::Float32x2(values)) => Some(values.clone()),
        _ => None,
    };
    let (Some(positions), Some(uvs)) = (positions, uvs) else {
        return;
    };
    let mapped: Vec<[f32; 2]> = positions
        .iter()
        .zip(uvs.iter())
        .map(|(position, uv)| {
            let u_mercator = if uv[0] < 0.5 {
                uv[0] + 0.5
            } else {
                uv[0] - 0.5
            };
            let latitude = f64::from(position[2]).clamp(-1.0, 1.0).asin();
            let mercator = (std::f64::consts::FRAC_PI_4 + latitude / 2.0).tan().ln();
            let v_mercator = 0.5 - mercator / (2.0 * std::f64::consts::PI);
            [u_mercator, v_mercator.clamp(0.0, 1.0) as f32]
        })
        .collect();
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, mapped);
}

/// Runtime state for the globe basemap texture.
#[derive(Resource)]
pub struct GlobeTiles {
    #[cfg(target_arch = "wasm32")]
    material: Handle<StandardMaterial>,
    #[cfg(target_arch = "wasm32")]
    source: Option<TileSource>,
    #[cfg(target_arch = "wasm32")]
    current_zoom: Option<u8>,
    #[cfg(target_arch = "wasm32")]
    cache: std::collections::HashMap<u8, Handle<Image>>,
    status: String,
    #[cfg(target_arch = "wasm32")]
    pending: Option<Pending>,
}

impl GlobeTiles {
    /// Build the resource and validate the default source.  A validation
    /// failure is reported as `unavailable`, not silently replaced.
    pub fn new(material: Handle<StandardMaterial>) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        drop(material);
        let source = TileSource::new(
            DEFAULT_TILES,
            ATTRIBUTION,
            Vec::new(),
            0,
            MAX_ZOOM,
            TileScheme::Xyz,
        )
        .ok();
        let status = if cfg!(target_arch = "wasm32") && source.is_some() {
            "map texture: loading".to_string()
        } else if source.is_some() {
            "map texture: unavailable (MapLibre raster tiles are a web-only display layer)"
                .to_string()
        } else {
            "map texture: unavailable (invalid raster tile source)".to_string()
        };
        Self {
            #[cfg(target_arch = "wasm32")]
            material,
            #[cfg(target_arch = "wasm32")]
            source,
            #[cfg(target_arch = "wasm32")]
            current_zoom: None,
            #[cfg(target_arch = "wasm32")]
            cache: std::collections::HashMap::new(),
            status,
            #[cfg(target_arch = "wasm32")]
            pending: None,
        }
    }

    /// Current status line, including tile count and any failures.
    pub fn status(&self) -> &str {
        &self.status
    }

    /// Attribution required by the default provider.
    pub fn attribution(&self) -> &'static str {
        ATTRIBUTION
    }

    /// Drive tile loading and LOD.  A pending level finishes before a new one
    /// starts, so fast wheel movement cannot flood the network.
    pub fn update(
        &mut self,
        desired_zoom: u8,
        images: &mut Assets<Image>,
        materials: &mut Assets<StandardMaterial>,
    ) {
        #[cfg(target_arch = "wasm32")]
        self.update_wasm(desired_zoom, images, materials);
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = (desired_zoom, images, materials);
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn update_wasm(
        &mut self,
        desired_zoom: u8,
        images: &mut Assets<Image>,
        materials: &mut Assets<StandardMaterial>,
    ) {
        if let Some(pending) = self.pending.as_mut() {
            let mut finished = false;
            let mut processed = 0;
            while processed < 16 {
                let message = match pending.receiver.lock() {
                    Ok(receiver) => receiver.try_recv(),
                    Err(_) => break,
                };
                match message {
                    Ok(TileMessage::Tile(index, bytes)) => {
                        match decode_tile(&bytes) {
                            Some(pixels) => pending.tiles[index] = Some(pixels),
                            None => {
                                pending.failed += 1;
                                if pending.first_error.is_none() {
                                    pending.first_error = Some("PNG decode failed".to_string());
                                }
                            }
                        }
                        pending.received += 1;
                    }
                    Ok(TileMessage::Failed(index, error)) => {
                        pending.failed += 1;
                        if pending.first_error.is_none() {
                            pending.first_error = Some(error);
                        }
                        pending.received += 1;
                        let _ = index;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        let missing = pending.tiles.iter().filter(|tile| tile.is_none()).count();
                        pending.failed = missing;
                        pending.received = pending.tiles.len();
                        break;
                    }
                }
                processed += 1;
            }
            if pending.received >= pending.tiles.len() {
                finished = true;
            }
            if finished {
                let pending = self.pending.take().expect("pending atlas");
                self.finish(pending, images, materials);
            }
            return;
        }
        let desired_zoom = desired_zoom.min(MAX_ZOOM);
        if self.current_zoom != Some(desired_zoom) {
            if let Some(handle) = self.cache.get(&desired_zoom).cloned() {
                if let Some(mut material) = materials.get_mut(&self.material) {
                    material.base_color_texture = Some(handle);
                    material.base_color = Color::WHITE;
                    material.unlit = true;
                }
                self.current_zoom = Some(desired_zoom);
                self.status = format!("map texture: z={desired_zoom} (cached)");
                return;
            }
            self.start(desired_zoom);
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn start(&mut self, zoom: u8) {
        let Some(source) = self.source.as_ref() else {
            self.status = "map texture: unavailable (invalid raster tile source)".to_string();
            self.current_zoom = Some(zoom);
            return;
        };
        let zoom = zoom.min(MAX_ZOOM);
        let count = 1usize << zoom;
        let size = TILE_SIZE * count as u32;
        let (sender, receiver) = std::sync::mpsc::channel();
        let mut jobs = VecDeque::new();
        for y in 0..count {
            for x in 0..count {
                let Ok(url) = source.tile_url(zoom, x as u32, y as u32) else {
                    continue;
                };
                jobs.push_back((y * count + x, url));
            }
        }
        let requested = jobs.len();
        // At most eight in-flight requests.  Spawning one task per tile floods
        // the provider and the browser connection pool at z4 (256 tiles).
        let queue = Rc::new(RefCell::new(jobs));
        for _ in 0..8 {
            let queue = Rc::clone(&queue);
            let sender = sender.clone();
            wasm_bindgen_futures::spawn_local(async move {
                loop {
                    let job = queue.borrow_mut().pop_front();
                    let Some((index, url)) = job else {
                        break;
                    };
                    let result = async {
                        let response = gloo_net::http::Request::get(&url)
                            .send()
                            .await
                            .map_err(|error| error.to_string())?;
                        if !response.ok() {
                            return Err(format!("HTTP {}", response.status()));
                        }
                        response.binary().await.map_err(|error| error.to_string())
                    }
                    .await;
                    let message = match result {
                        Ok(bytes) => TileMessage::Tile(index, bytes),
                        Err(error) => TileMessage::Failed(index, error),
                    };
                    if sender.send(message).is_err() {
                        break;
                    }
                }
            });
        }
        self.status = format!("map texture: loading z={zoom} (0/{requested} tiles)");
        self.pending = Some(Pending {
            zoom,
            size,
            tiles: vec![None; requested],
            received: 0,
            failed: 0,
            first_error: None,
            receiver: std::sync::Mutex::new(receiver),
        });
    }

    #[cfg(target_arch = "wasm32")]
    fn finish(
        &mut self,
        pending: Pending,
        images: &mut Assets<Image>,
        materials: &mut Assets<StandardMaterial>,
    ) {
        let count = 1usize << pending.zoom;
        let loaded = pending.tiles.iter().filter(|tile| tile.is_some()).count();
        let failures = pending.tiles.len().saturating_sub(loaded);
        if loaded == 0 {
            self.current_zoom = Some(pending.zoom);
            self.status = format!(
                "map texture: unavailable (0/{} tiles loaded; first error: {})",
                pending.tiles.len(),
                pending
                    .first_error
                    .as_deref()
                    .unwrap_or("provider or CORS failure")
            );
            return;
        }
        let mut atlas = vec![0u8; (pending.size * pending.size * 4) as usize];
        for (index, tile) in pending.tiles.iter().enumerate() {
            let Some(pixels) = tile else {
                continue;
            };
            let x = index % count;
            let y = index / count;
            for row in 0..TILE_SIZE as usize {
                let source =
                    &pixels[row * TILE_SIZE as usize * 4..(row + 1) * TILE_SIZE as usize * 4];
                let destination = ((y * TILE_SIZE as usize + row) * pending.size as usize
                    + x * TILE_SIZE as usize)
                    * 4;
                atlas[destination..destination + TILE_SIZE as usize * 4].copy_from_slice(source);
            }
        }
        let mut image = Image::new(
            Extent3d {
                width: pending.size,
                height: pending.size,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            atlas,
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::RENDER_WORLD,
        );
        image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
            address_mode_u: ImageAddressMode::Repeat,
            address_mode_v: ImageAddressMode::ClampToEdge,
            address_mode_w: ImageAddressMode::ClampToEdge,
            mag_filter: ImageFilterMode::Linear,
            min_filter: ImageFilterMode::Linear,
            mipmap_filter: ImageFilterMode::Linear,
            ..default()
        });
        let handle = images.add(image);
        if let Some(mut material) = materials.get_mut(&self.material) {
            material.base_color_texture = Some(handle.clone());
            material.base_color = Color::WHITE;
            material.unlit = true;
        }
        if failures == 0 {
            self.cache.insert(pending.zoom, handle);
        }
        self.current_zoom = Some(pending.zoom);
        self.status = format!(
            "map texture: z={} {}x{}, {}/{} tiles{}",
            pending.zoom,
            pending.size,
            pending.size,
            loaded,
            pending.tiles.len(),
            if failures > 0 {
                format!(
                    " ({failures} failed; first: {})",
                    pending.first_error.as_deref().unwrap_or("unknown error")
                )
            } else {
                String::new()
            }
        );
    }
}

#[cfg(target_arch = "wasm32")]
struct Pending {
    zoom: u8,
    size: u32,
    tiles: Vec<Option<Vec<u8>>>,
    received: usize,
    failed: usize,
    first_error: Option<String>,
    receiver: std::sync::Mutex<std::sync::mpsc::Receiver<TileMessage>>,
}

#[cfg(target_arch = "wasm32")]
enum TileMessage {
    Tile(usize, Vec<u8>),
    Failed(usize, String),
}

#[cfg(target_arch = "wasm32")]
fn decode_tile(bytes: &[u8]) -> Option<Vec<u8>> {
    let image = image::load_from_memory(bytes).ok()?.to_rgba8();
    if image.dimensions() != (TILE_SIZE, TILE_SIZE) {
        return None;
    }
    Some(image.into_raw())
}
