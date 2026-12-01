//! Starlink public orbit ephemerides: manifest handling, retrieval, and CCSDS
//! OCM v3.0 parsing.
//!
//! This module is separate from the Ku-band downlink decoding modules.  It
//! consumes only the orbit messages explicitly published at
//! `starlink.com/public-files/ephemerides/`; it does not introduce TLEs, SPICE
//! kernels, or any other external catalogue.
//!
//! # Provenance
//!
//! * Manifest identifiers are `decoded` verbatim from `MANIFEST.txt`.
//! * OCM numbers are `decoded` verbatim from the published message.
//! * POSIX nanoseconds, ET seconds, and covariance matrices are `derived` by
//!   the rules documented on [`ocm::Epoch`] and [`ocm::CovarianceEpoch`].
//! * Nothing is interpolated.  A missing section is `None`, not zero.
//!
//! A parsed OCM is not by itself a receiver position or a decoded downlink
//! quantity.  Any geometry derived from it must state its frame, time scale,
//! and remaining uncertainties.

#[cfg(not(target_arch = "wasm32"))]
pub mod fetch;
pub mod manifest;
pub mod ocm;

#[cfg(not(target_arch = "wasm32"))]
pub use fetch::{
    download_default_manifest, download_manifest, fetch_entries, FetchFailure, FetchOptions,
    FetchReport, DEFAULT_JOBS,
};
pub use manifest::{
    duplicate_satellites, extract_satellite_id, parse_manifest, unique_entries, ManifestEntry,
    EPHEMERIS_BASE_URL, MANIFEST_URL, SATELLITE_PREFIX,
};
pub use ocm::{
    parse_ocm, Comment, Covariance, CovarianceEpoch, Epoch, Field, Maneuver, ManeuverRecord,
    ManeuverTime, Meta, Ocm, RawSection, StateVector, Trajectory,
};
