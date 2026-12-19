//! Starlink Ku-band downlink unpacking.
//!
//! The crate follows the frame, PDU-header, CRC, and allocation conventions
//! documented in `docs/Starlink_Downlink_Analysis_EN.md` and in the research
//! paper shipped with the repository.  Modules are deliberately separated by
//! layer so that each documented step can be tested independently.

pub mod allocation;
pub mod bits;
pub mod bpsk;
pub mod code5;
pub mod complex;
pub mod conv;
pub mod crc;
pub mod dataset;
pub mod display;
pub mod doppler;
pub mod ephemeris;
pub mod error;
pub mod fft;
pub mod frame;
pub mod geodesy;
pub mod gnss_serial;
pub mod gps;
pub mod grid;
pub mod h3grid;
pub mod h3lod;
pub mod header;
#[cfg(not(target_arch = "wasm32"))]
pub mod host_receipts;
pub mod iq;
pub mod maplibre;
pub mod naif;
pub mod navigation;
pub mod pn;
pub mod receiver;
pub mod scenario;
// The serial port bindings use the Win32 communications API and the native
// filesystem, so the module is left out of the wasm32 build.
#[cfg(not(target_arch = "wasm32"))]
pub mod serial;
pub mod simulation;
pub mod validation;

pub use error::{Error, Result};

/// Crate version.  The project starts at the smallest semantic version.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
