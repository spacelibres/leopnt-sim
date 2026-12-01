use super::present;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct HeightReference {
    id: Option<String>,
    datum: Option<String>,
    bounds_m: Option<[f64; 2]>,
    source: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RelativeHeight {
    reference_id: Option<String>,
    phase_centre_id: Option<String>,
    bounds_m: Option<[f64; 2]>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct HeightConstraint {
    tick: Option<u64>,
    datum: Option<String>,
    bounds_m: Option<[f64; 2]>,
    source: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    relative_height: Option<RelativeHeight>,
}

fn valid_bounds(pair: Option<[f64; 2]>) -> Option<[f64; 2]> {
    pair.filter(|[lo, hi]| lo.is_finite() && hi.is_finite() && lo <= hi)
}

// FastTwoSum recovers the signed rounding error for finite binary64 inputs.
// Widen just an inward-rounded endpoint, keeping exact sums (including zero).
fn endpoint(a: f64, b: f64, upper: bool) -> Option<f64> {
    let (large, small) = if a.abs() >= b.abs() { (a, b) } else { (b, a) };
    let sum = large + small;
    if !sum.is_finite() {
        return None;
    }
    let remainder = small - (sum - large);
    let value = if (upper && remainder > 0.) || (!upper && remainder < 0.) {
        let bits = sum.to_bits();
        f64::from_bits(if sum.is_sign_negative() == upper {
            bits - 1
        } else {
            bits + 1
        })
    } else {
        sum
    };
    value.is_finite().then_some(value)
}

impl HeightConstraint {
    pub(super) fn reference_check(
        &self,
        refs: &[HeightReference],
        phase_centre: &Option<String>,
        latch: Option<u64>,
        common_clock: bool,
    ) -> Option<Value> {
        let delta = self.relative_height.as_ref()?;
        let mut matches = refs
            .iter()
            .filter(|r| present(&delta.reference_id) && r.id == delta.reference_id);
        let first = matches.next();
        let unique = first.filter(|_| matches.next().is_none());
        let resolved = (|| {
            if self.bounds_m.is_some() {
                return Err("conflicting_absolute_and_relative_height");
            }
            if !common_clock || latch.is_none() || self.tick != latch {
                return Err("relative_height_requires_same_receiver_latch");
            }
            if !present(phase_centre) || delta.phase_centre_id != *phase_centre {
                return Err("relative_height_phase_centre_mismatch");
            }
            let reference = unique.ok_or("missing_or_ambiguous_height_reference")?;
            if !matches!(
                self.datum.as_deref(),
                Some("EGM2008_orthometric" | "WGS84_ellipsoid")
            ) || self.datum != reference.datum
            {
                return Err("height_reference_datum_mismatch");
            }
            if !present(&reference.source) || !present(&self.source) {
                return Err("missing_height_measurement_source");
            }
            let [low, high] =
                valid_bounds(reference.bounds_m).ok_or("invalid_reference_height_interval")?;
            let [rise_low, rise_high] =
                valid_bounds(delta.bounds_m).ok_or("invalid_relative_height_interval")?;
            Ok([
                endpoint(low, rise_low, false).ok_or("height_interval_overflow")?,
                endpoint(high, rise_high, true).ok_or("height_interval_overflow")?,
            ])
        })();
        Some(json!({
            "status":if resolved.is_ok() {"available"} else {"unavailable"},
            "provenance":if resolved.is_ok() {"derived"} else {"unavailable"},
            "reference": unique,
            "phase_centre_id": phase_centre,
            "absolute_bounds_m": resolved.as_ref().ok(),
            "reason": resolved.err()
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::endpoint;

    #[test]
    fn interval_endpoints_enclose_the_unrounded_sum() {
        let big = 9_007_199_254_740_992.;
        for (a, b, lo, hi) in [
            (big, 1., big, big + 2.),
            (-big, -1., -big - 2., -big),
            (1., big, big, big + 2.),
            (-big, big, 0., 0.),
            (0., 0., 0., 0.),
        ] {
            assert_eq!(endpoint(a, b, false), Some(lo));
            assert_eq!(endpoint(a, b, true), Some(hi));
        }
        assert_eq!(endpoint(f64::MAX, f64::MAX, true), None);
        assert_eq!(endpoint(-f64::MAX, -1., false), None);
    }
}
