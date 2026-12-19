//! Calibration audit records accompanying an antenna phase-centre arrival.
use super::counter;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(in crate::iq) struct Holdout {
    count: u64,
    pub(in crate::iq) maximum_absolute_residual_ns: f64,
    acceptance_limit_ns: f64,
}

impl Holdout {
    fn read(count: &Value, residual: &Value, limit: &Value, minimum: u64) -> Option<Self> {
        let holdout = Self {
            count: count.as_u64()?,
            maximum_absolute_residual_ns: residual.as_f64()?,
            acceptance_limit_ns: limit.as_f64()?,
        };
        holdout.valid(minimum).then_some(holdout)
    }

    fn valid(&self, minimum: u64) -> bool {
        self.count >= minimum
            && positive(self.acceptance_limit_ns)
            && (0.0..=self.acceptance_limit_ns).contains(&self.maximum_absolute_residual_ns)
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(in crate::iq) struct Pps {
    evidence_sha256: String,
    clock_id: String,
    source: String,
    adc_tick_bracket: [String; 2],
    rate_hz: f64,
    declared_latch_bound_ns: f64,
    pub(in crate::iq) holdout: Holdout,
}

impl Pps {
    pub(super) fn from_report(report: &Value, span: &Value) -> Option<Self> {
        let read = Self {
            evidence_sha256: report["evidence_sha256"].as_str()?.into(),
            clock_id: report["clock_id"].as_str()?.into(),
            source: report["pps_source"].as_str()?.into(),
            adc_tick_bracket: [
                counter(&span["first_tick"])?.to_string(),
                counter(&span["last_tick"])?.to_string(),
            ],
            rate_hz: span["clock_rate_hz"].as_f64()?,
            declared_latch_bound_ns: report["stated_latch_bound_ns"].as_f64()?,
            holdout: Holdout::read(
                &span["holdout_count"],
                &span["max_holdout_residual_ns"],
                &report["holdout_limit_ns"],
                1,
            )?,
        };
        read.valid().then_some(read)
    }

    fn valid(&self) -> bool {
        self.evidence_sha256.len() == 64
            && self
                .evidence_sha256
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit())
            && !self.clock_id.trim().is_empty()
            && !self.source.trim().is_empty()
            && positive(self.rate_hz)
            && positive(self.declared_latch_bound_ns)
            && self.holdout.valid(1)
            && tick_pair(&self.adc_tick_bracket).is_some_and(|(start, end)| start < end)
    }

    pub(super) fn covers(&self, (tick, fraction): (u64, f64)) -> bool {
        tick_pair(&self.adc_tick_bracket).is_some_and(|(start, end)| {
            (start, 0.0) <= (tick, fraction) && (tick, fraction) <= (end, 0.0)
        })
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(in crate::iq) struct Rf {
    source: String,
    reference_plane: String,
    nominal_center_frequency_hz: f64,
    adc_tick_bracket: [String; 2],
    fractional_tick_bracket: [f64; 2],
    declared_fixture_bound_ns: f64,
    pub(in crate::iq) holdout: Holdout,
}

impl Rf {
    pub(super) fn from_fit(fit: &Value) -> Option<Self> {
        let read = Self {
            source: fit["source"].as_str()?.into(),
            reference_plane: fit["reference_plane"].as_str()?.into(),
            nominal_center_frequency_hz: fit["center_frequency_hz"].as_f64()?,
            adc_tick_bracket: [
                counter(&fit["first_tick"])?.to_string(),
                counter(&fit["last_tick"])?.to_string(),
            ],
            fractional_tick_bracket: [
                fit["first_subsample"].as_f64()?,
                fit["last_subsample"].as_f64()?,
            ],
            declared_fixture_bound_ns: fit["fixture_bound_ns"].as_f64()?,
            holdout: Holdout::read(
                &fit["holdout_count"],
                &fit["max_holdout_residual_ns"],
                &fit["holdout_limit_ns"],
                2,
            )?,
        };
        read.valid().then_some(read)
    }

    fn valid(&self) -> bool {
        !self.source.trim().is_empty()
            && !self.reference_plane.trim().is_empty()
            && positive(self.nominal_center_frequency_hz)
            && positive(self.declared_fixture_bound_ns)
            && self.holdout.valid(2)
            && self
                .fractional_tick_bracket
                .iter()
                .all(|pick| (0.0..1.0).contains(pick))
            && tick_pair(&self.adc_tick_bracket).is_some_and(|(start, end)| {
                (start, self.fractional_tick_bracket[0]) < (end, self.fractional_tick_bracket[1])
            })
    }

    pub(super) fn is_bound_to(&self, plane: Option<&str>, center_hz: Option<f64>) -> bool {
        Some(self.reference_plane.as_str()) == plane
            && Some(self.nominal_center_frequency_hz) == center_hz
    }

    pub(super) fn covers(&self, pick: (u64, f64)) -> bool {
        tick_pair(&self.adc_tick_bracket).is_some_and(|(start, end)| {
            (start, self.fractional_tick_bracket[0]) <= pick
                && pick <= (end, self.fractional_tick_bracket[1])
        })
    }
}

fn tick_pair(ticks: &[String; 2]) -> Option<(u64, u64)> {
    Some((ticks[0].parse().ok()?, ticks[1].parse().ok()?))
}

fn positive(value: f64) -> bool {
    value > 0.0 && value.is_finite()
}

#[derive(Default, Deserialize, Serialize)]
pub(in crate::iq) struct Calibration {
    pub(in crate::iq) capture_segment_start: Option<String>,
    pub(in crate::iq) channel_index: Option<u64>,
    pub(in crate::iq) adc_pick: Option<AdcPick>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) pps_span_start_tick: Option<String>,
    pub(in crate::iq) pps: Option<Pps>,
    pub(in crate::iq) rf: Option<Rf>,
}

#[derive(Deserialize, Serialize)]
pub(in crate::iq) struct AdcPick {
    original_stream_index: String,
    fractional_sample: f64,
}

impl AdcPick {
    pub(super) fn new((tick, fraction): (u64, f64)) -> Self {
        Self {
            original_stream_index: tick.to_string(),
            fractional_sample: fraction,
        }
    }

    fn values(&self) -> Option<(u64, f64)> {
        let tick = self.original_stream_index.parse().ok()?;
        (0.0..1.0)
            .contains(&self.fractional_sample)
            .then_some((tick, self.fractional_sample))
    }
}

impl Calibration {
    pub(in crate::iq) fn span_start_tick(&self) -> Option<u64> {
        self.pps_span_start_tick.as_deref()?.parse().ok()
    }

    pub(in crate::iq) fn incompatible_with(&self, other: &Self) -> bool {
        self.pps
            .as_ref()
            .zip(other.pps.as_ref())
            .is_some_and(|(a, b)| a != b)
            || self
                .rf
                .as_ref()
                .zip(other.rf.as_ref())
                .is_some_and(|(a, b)| a != b)
    }

    pub(in crate::iq) fn from_station_packet(packet: &Value) -> Self {
        let absolute = &packet["absolute"];
        let audit = &absolute["receiver_timing_calibration"];
        let audit_path =
            counter(&audit["capture_segment_start"]).zip(counter(&audit["channel_index"]));
        let packet_path =
            counter(&packet["capture_segment_start"]).zip(counter(&packet["channel_index"]));
        let Some((segment, channel)) = audit_path.filter(|path| Some(*path) == packet_path) else {
            return Self::default();
        };
        let pick = AdcPick::deserialize(&audit["adc_pick"]).ok();
        let Some(tick) = pick.as_ref().and_then(AdcPick::values) else {
            return Self::default();
        };
        let pps = Pps::deserialize(&audit["pps"])
            .ok()
            .filter(|pps| pps.valid() && pps.covers(tick));
        let span_start = counter(&audit["pps_span_start_tick"]);
        let pps_span_start_tick = span_start
            .filter(|&start| pps.as_ref().is_some_and(|pps| {
                pps.adc_tick_bracket[0].parse().ok() == Some(start)
            }))
            .map(|tick| tick.to_string());
        // Parse the two components independently. Earlier reports may omit both.
        Self {
            capture_segment_start: Some(segment.to_string()),
            channel_index: Some(channel),
            adc_pick: pick,
            pps,
            pps_span_start_tick,
            rf: Rf::deserialize(&audit["rf"]).ok().filter(|rf| {
                rf.valid()
                    && rf.covers(tick)
                    && rf.is_bound_to(
                        absolute["reference_plane"].as_str(),
                        packet["nominal_center_frequency_hz"].as_f64(),
                    )
            }),
        }
    }
}
