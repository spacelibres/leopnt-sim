//! Display-only layers.
//!
//! Nothing in this module is used by `scenario`, `simulation`, `doppler`, or
//! any localization path.  A TLE/SGP4 position here is a rendering aid, not a
//! measurement and not an OCM replacement.

pub mod tle;

pub use tle::{TleCatalog, TlePosition, TlePropagation, TleSatellite, TleSkip};
