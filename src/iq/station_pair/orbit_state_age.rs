//! Audit evidence for the age of a broadcast-associated orbital state.
use super::{
    emission::{Frame, FrameIdentity},
    emission_changes, emission_timing, orbit_geometry, Broadcast, Pair, Time, Value,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    schema: String,
    reference_report_sha256: String,
    second_report_sha256: String,
    orbit_epoch_source: String,
    emission_epoch_source: String,
    maximum_age_s: Option<f64>,
    emission_timing_changes: Option<Value>,
    frames: Vec<FrameTiming>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FrameTiming {
    broadcast: Frame,
    orbit_product_id: String,
    orbit_state_epoch: Value,
    physical_emission_epoch: Value,
    relative_epoch_error_bound_ns: f64,
    orbit_position: Option<Value>,
    emission_timing: Option<Value>,
}

pub(super) struct Evidence {
    digest: String,
    orbit_epoch_source: String,
    emission_epoch_source: String,
    pub(super) maximum_age_s: Option<f64>,
    pub(super) emission_change_settings: Result<emission_changes::Settings, &'static str>,
    frames: BTreeMap<FrameIdentity, FrameTiming>,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum LimitOutcome {
    WithinLimit,
    AboveLimit,
    Indeterminate,
}

#[derive(Clone, Copy, Serialize)]
pub(super) struct Age {
    age_s: f64,
    age_interval_s: [f64; 2],
    limit_outcome: Option<LimitOutcome>,
}

fn epoch(value: &Value) -> Option<Time> {
    value["gps_ns"].as_str()?;
    Time::from_json(value)
}

impl Evidence {
    pub(super) fn read(
        bytes: &[u8],
        reference_digest: Option<&str>,
        second_digest: Option<&str>,
    ) -> Result<Self, &'static str> {
        let payload = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
        let manifest: Manifest =
            serde_json::from_slice(payload).map_err(|_| "invalid_orbit_state_age_manifest")?;
        if manifest.schema != "leopnt.ku-orbit-state-age/v1"
            || manifest.orbit_epoch_source.trim().is_empty()
            || manifest.emission_epoch_source.trim().is_empty()
            || manifest.frames.is_empty()
            || manifest
                .maximum_age_s
                .is_some_and(|v| !v.is_finite() || v < 0.0)
        {
            return Err("invalid_orbit_state_age_manifest");
        }
        if !reference_digest.is_some_and(|digest| {
            manifest
                .reference_report_sha256
                .eq_ignore_ascii_case(digest)
        }) || !second_digest
            .is_some_and(|digest| manifest.second_report_sha256.eq_ignore_ascii_case(digest))
        {
            return Err("orbit_state_age_report_digest_mismatch");
        }
        let mut frames = BTreeMap::new();
        for frame in manifest.frames {
            let key = frame
                .broadcast
                .identity()
                .ok_or("invalid_orbit_state_age_broadcast")?;
            if frames.insert(key, frame).is_some() {
                return Err("duplicate_orbit_state_age_broadcast");
            }
        }
        let digest =
            crate::bits::sha256_hex(bytes).ok_or("orbit_state_age_manifest_digest_unavailable")?;
        Ok(Self {
            digest,
            orbit_epoch_source: manifest.orbit_epoch_source,
            emission_epoch_source: manifest.emission_epoch_source,
            maximum_age_s: manifest.maximum_age_s,
            emission_change_settings: emission_changes::Settings::read(
                manifest.emission_timing_changes,
            ),
            frames,
        })
    }

    pub(super) fn assess(
        &self,
        broadcast: Broadcast<'_>,
        corroborated: Option<bool>,
    ) -> Result<(Age, Value), &'static str> {
        if corroborated != Some(true) {
            return Err("orbit_state_age_requires_verified_common_emission");
        }
        let frame = self
            .frame(broadcast)
            .ok_or("no_independent_orbit_time_for_broadcast")?;
        let state =
            epoch(&frame.orbit_state_epoch).ok_or("independent_orbit_state_epoch_invalid")?;
        let emission = epoch(&frame.physical_emission_epoch)
            .ok_or("independent_physical_emission_epoch_invalid")?;
        let error = frame.relative_epoch_error_bound_ns;
        if frame.orbit_product_id.trim().is_empty() || !error.is_finite() || error < 0.0 {
            return Err("invalid_orbit_product_or_relative_epoch_bound");
        }
        let ns = emission.difference_ns(&state);
        let [lower, upper] = [ns - error, ns + error].map(|ns| ns * 1e-9);
        if upper < 0.0 {
            return Err("orbit_state_epoch_after_emission");
        }
        if lower < 0.0 {
            return Err("orbit_state_and_emission_order_uncertain");
        }
        let age = Age {
            age_s: ns * 1e-9,
            age_interval_s: [lower, upper],
            limit_outcome: self.maximum_age_s.map(|limit| {
                if upper <= limit {
                    LimitOutcome::WithinLimit
                } else if lower > limit {
                    LimitOutcome::AboveLimit
                } else {
                    LimitOutcome::Indeterminate
                }
            }),
        };
        let detail = json!({
            "status":"available","reason":null,"provenance":"derived",
            "orbit_product_id":frame.orbit_product_id,
            "orbit_state_epoch":state.as_json(),"physical_emission_epoch":emission.as_json(),
            "relative_epoch_error_bound_ns":error,
            "age_s":age.age_s,"age_interval_s":age.age_interval_s,"limit_outcome":age.limit_outcome,
        });
        Ok((age, detail))
    }

    fn frame(&self, broadcast: Broadcast<'_>) -> Option<&FrameTiming> {
        FrameIdentity::from_broadcast(broadcast).and_then(|key| self.frames.get(&key))
    }

    pub(super) fn compare_orbits(
        &self,
        broadcast: Broadcast<'_>,
        corroborated: Option<bool>,
        pair: &Pair,
        stations: [[f64; 3]; 2],
    ) -> Result<(orbit_geometry::Comparison, Value), &'static str> {
        if corroborated != Some(true) {
            return Err("orbit_geometry_requires_verified_common_emission");
        }
        let frame = self
            .frame(broadcast)
            .ok_or("no_independent_orbit_position_for_broadcast")?;
        let position = frame
            .orbit_position
            .as_ref()
            .ok_or("no_independent_orbit_position_for_broadcast")?;
        let emission = epoch(&frame.physical_emission_epoch)
            .ok_or("independent_physical_emission_epoch_invalid")?;
        orbit_geometry::compare(position, &emission, pair, stations)
    }

    pub(super) fn compare_emission_time(
        &self,
        broadcast: Broadcast<'_>,
        corroborated: Option<bool>,
        pair: &Pair,
        independent_orbit: Option<orbit_geometry::Comparison>,
    ) -> Result<(emission_timing::Sample, Value), &'static str> {
        if corroborated != Some(true) {
            return Err("emission_timing_requires_verified_common_emission");
        }
        let frame = self
            .frame(broadcast)
            .ok_or("no_independent_emission_timing_for_broadcast")?;
        let timing = frame
            .emission_timing
            .as_ref()
            .ok_or("no_independent_emission_timing_for_broadcast")?;
        let emission = epoch(&frame.physical_emission_epoch)
            .ok_or("independent_physical_emission_epoch_invalid")?;
        emission_timing::compare(
            timing,
            &emission,
            broadcast.message_gps_ns,
            pair,
            independent_orbit,
        )
    }

    pub(super) fn report(&self, profile: Profile) -> Value {
        let (status, reason) = if profile.corroborated == 0 {
            (
                "unavailable",
                Some("no_corroborated_timing_pair_for_orbit_state_age"),
            )
        } else if profile.nominal.is_empty() {
            (
                "unavailable",
                Some("no_corroborated_pair_with_valid_orbit_state_age"),
            )
        } else if profile.nominal.len() < profile.corroborated {
            (
                "partial",
                Some("some_corroborated_pairs_lack_valid_orbit_state_age"),
            )
        } else {
            ("available", None)
        };
        json!({
            "status":status,"reason":reason,"manifest_sha256":self.digest,
            "orbit_epoch_source":self.orbit_epoch_source,"emission_epoch_source":self.emission_epoch_source,
            "maximum_age_s":self.maximum_age_s,"provenance":"derived",
            "summary":profile.report(self.maximum_age_s),
        })
    }
}

pub(super) fn unavailable(reason: &str) -> Value {
    json!({"status":"unavailable","reason":reason,"age_s":null,"summary":null})
}

#[derive(Default)]
pub(super) struct Profile {
    corroborated: usize,
    nominal: Vec<f64>,
    maximum_upper: Option<f64>,
    within_limit: usize,
    above_limit: usize,
    indeterminate: usize,
}

impl Profile {
    pub(super) fn observe(&mut self, corroborated: Option<bool>, age: Option<Age>) {
        self.corroborated += usize::from(corroborated == Some(true));
        if let Some(age) = age {
            self.nominal.push(age.age_s);
            let upper = age.age_interval_s[1];
            self.maximum_upper = Some(self.maximum_upper.map_or(upper, |value| value.max(upper)));
            match age.limit_outcome {
                Some(LimitOutcome::WithinLimit) => self.within_limit += 1,
                Some(LimitOutcome::AboveLimit) => self.above_limit += 1,
                Some(LimitOutcome::Indeterminate) => self.indeterminate += 1,
                None => {}
            }
        }
    }

    pub(super) fn report(mut self, maximum_age_s: Option<f64>) -> Value {
        self.nominal.sort_by(f64::total_cmp);
        let count = self.nominal.len();
        let p95 = (count > 0).then(|| self.nominal[(95 * count).div_ceil(100) - 1]);
        json!({
            "corroborated_pairs":self.corroborated,"scored_pairs":count,
            "p95_age_s":p95,"maximum_upper_age_s":self.maximum_upper,
            "age_limit_counts":maximum_age_s.map(|_| json!({
                "within_limit":self.within_limit,"above_limit":self.above_limit,"indeterminate":self.indeterminate,
            })),
        })
    }
}
