//! Join an independently calibrated RF clock to the antenna reference plane.

use super::pps::{counter, ClockSpan, Time};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;

mod timing;
pub(in crate::iq) use timing::Calibration as TimingCalibration;

pub(super) type PacketKey<'a> = (u64, u64, u64, &'a str);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct InputPath {
    segment_start: String,
    channel_index: u64,
    pub(super) rf_reference_plane: String,
    pub(super) phase_centre_to_rf_delay_ns: f64,
    pub(super) delay_bound_ns: f64,
    pub(super) source: String,
}

pub(super) type Corrections = BTreeMap<(u64, u64), InputPath>;

pub(super) fn corrections(paths: Vec<InputPath>) -> Option<Corrections> {
    let mut bound = BTreeMap::new();
    for path in paths {
        let segment = path.segment_start.parse::<u64>().ok()?;
        if path.rf_reference_plane.trim().is_empty()
            || path.source.trim().is_empty()
            || !path.phase_centre_to_rf_delay_ns.is_finite()
            || path.phase_centre_to_rf_delay_ns < 0.0
            || !path.delay_bound_ns.is_finite()
            || path.delay_bound_ns <= 0.0
            || bound.insert((segment, path.channel_index), path).is_some()
        {
            return None;
        }
    }
    Some(bound)
}

struct ClockEvidence {
    rate: f64,
    coverage: Option<[u64; 2]>,
    audit: Option<timing::Pps>,
}

pub(super) struct Arrivals<'a> {
    pub(super) bound: bool,
    clocks: BTreeMap<ClockSpan, Option<ClockEvidence>>,
    timestamps: BTreeMap<PacketKey<'a>, Option<&'a Value>>,
    rf_fits: BTreeMap<(ClockSpan, u64), Option<&'a Value>>,
}

impl<'a> Arrivals<'a> {
    pub(super) fn from_pps(dataset: &Value, pps: &'a Value) -> Self {
        let bound = !dataset["dataset_sha512"].is_null()
            && pps["dataset_sha512"] == dataset["dataset_sha512"]
            && !dataset["metadata_sha256"].is_null()
            && pps["metadata_sha256"] == dataset["metadata_sha256"];
        let mut data = Self {
            bound,
            clocks: BTreeMap::new(),
            timestamps: BTreeMap::new(),
            rf_fits: BTreeMap::new(),
        };
        if !bound {
            return data;
        }
        for row in pps["spans"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|r| r["reason"].is_null())
        {
            if let Some((segment, rate)) = counter(&row["segment_start"]).zip(
                row["clock_rate_hz"]
                    .as_f64()
                    .filter(|&r| r.is_finite() && r > 0.0),
            ) {
                let bracket = counter(&row["first_tick"]).zip(counter(&row["last_tick"]));
                let span_start = counter(&row["pps_span_start_tick"]);
                if span_start.is_some() && bracket.map(|(first, _)| first) != span_start {
                    continue;
                }
                data.clocks.entry((segment, span_start))
                    .and_modify(|entry| *entry = None)
                    .or_insert_with(|| Some(ClockEvidence {
                        rate,
                        coverage: bracket.map(|(first, last)| [first, last]),
                        audit: timing::Pps::from_report(pps, row),
                    }));
            }
        }
        for row in pps["packets"].as_array().into_iter().flatten() {
            if let (Some(segment), Some(lane), Some(sample), Some(allocation)) = (
                counter(&row["segment_start"]),
                counter(&row["channel_index"]),
                counter(&row["storage_index"]),
                row["allocation_sha256"].as_str(),
            ) {
                data.timestamps
                    .entry((segment, lane, sample, allocation))
                    .and_modify(|entry| *entry = None)
                    .or_insert(Some(row));
            }
        }
        for row in pps["rf_paths"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|r| r["reason"].is_null())
        {
            if let (Some(segment), Some(channel), Some(_)) = (
                counter(&row["segment_start"]),
                counter(&row["channel_index"]),
                row["fit"]["reference_plane"].as_str(),
            ) {
                data.rf_fits
                    .entry(((segment, counter(&row["pps_span_start_tick"])), channel))
                    .and_modify(|entry| *entry = None)
                    .or_insert(Some(&row["fit"]));
            }
        }
        data
    }

    fn timed_packet(&self, key: PacketKey<'_>) -> Option<&Value> {
        self.timestamps
            .get(&key)
            .copied()
            .flatten()
    }

    pub(super) fn pps_span_start_tick(&self, key: PacketKey<'_>) -> Option<u64> {
        counter(&self.timed_packet(key)?["pps_span_start_tick"])
    }

    pub(super) fn calibrated_rate_between(
        &self,
        first: PacketKey<'_>,
        second: PacketKey<'_>,
    ) -> Option<f64> {
        let span = |key: PacketKey<'_>| {
            let packet = self.timed_packet(key)?;
            counter(&packet["adc_gps_ns"])?;
            Some((key.0, counter(&packet["pps_span_start_tick"])))
        };
        let span = span(first).filter(|&first| span(second) == Some(first))?;
        Some(self.clocks.get(&span)?.as_ref()?.rate)
    }

    pub(super) fn timing_calibration(&self, key: PacketKey<'_>, plane: &str, center_hz: Option<f64>, pick: Option<(u64, f64)>) -> TimingCalibration {
        let Some(pick) = pick else { return TimingCalibration::default() };
        let span = (key.0, self.pps_span_start_tick(key));
        let pps = self.clocks.get(&span).and_then(Option::as_ref)
            .and_then(|clock| clock.audit.as_ref())
            .filter(|pps| pps.covers(pick))
            .cloned();
        TimingCalibration {
            capture_segment_start: Some(key.0.to_string()),
            channel_index: Some(key.1),
            adc_pick: Some(timing::AdcPick::new(pick)),
            pps_span_start_tick: pps.as_ref().and(span.1).map(|tick| tick.to_string()),
            pps,
            rf: self.rf_fits.get(&(span, key.1)).copied().flatten()
                .and_then(timing::Rf::from_fit)
                .filter(|rf| rf.is_bound_to(Some(plane), center_hz) && rf.covers(pick)),
        }
    }

    /// Conservative acquisition support through the last ADC data needed by
    /// the pilot estimate, relative to the calibrated antenna arrival.
    pub(super) fn support_after_arrival_ms(
        &self,
        key: PacketKey<'_>,
        original_pss_tick: u64,
        support_end_sample: u64,
        arrival: &Time,
    ) -> Option<f64> {
        let clock = self.clocks.get(&(key.0, self.pps_span_start_tick(key)))?.as_ref()?;
        let [first, last] = clock.coverage?;
        let sample_count = support_end_sample.checked_sub(key.2)?;
        let last_needed = original_pss_tick.checked_add(sample_count)?;
        if original_pss_tick < first || last_needed > last {
            return None;
        }
        let packet = self.timestamps.get(&key).copied().flatten()?;
        let sampled_ns = counter(&packet["adc_gps_ns"])?;
        let difference_ns = -arrival.since_epoch_ns(sampled_ns);
        // Add one nanosecond to cover rounding in the integer ADC epoch.
        let support_ms = difference_ns * 1e-6 + sample_count as f64 * 1e3 / clock.rate + 1e-6;
        (support_ms.is_finite() && support_ms >= 0.0).then_some(support_ms)
    }

    pub(super) fn antenna_time<'b>(
        &self,
        key: PacketKey<'_>,
        paths: &'b Corrections,
    ) -> Result<(Time, &'b InputPath), &'static str> {
        let path_key = (key.0, key.1);
        let correction = paths
            .get(&path_key)
            .ok_or("fixed_site_phase_centre_path_missing")?;
        let packet = self.timed_packet(key);
        let span = (key.0, packet.and_then(|packet| counter(&packet["pps_span_start_tick"])));
        if span.1.is_some() && self.clocks.get(&span).and_then(Option::as_ref).is_none() {
            return Err("fixed_site_pps_span_binding_invalid");
        }
        let plane = self
            .rf_fits
            .get(&(span, key.1))
            .copied()
            .flatten()
            .and_then(|fit| fit["reference_plane"].as_str())
            .ok_or("fixed_site_rf_path_missing")?;
        if plane != correction.rf_reference_plane {
            return Err("fixed_site_rf_reference_plane_mismatch");
        }
        let packet = packet.ok_or("fixed_site_rf_timestamp_missing")?;
        let time = Time::from_json(&packet["rf_reference_arrival"])
            .and_then(|t| t.apply(-correction.phase_centre_to_rf_delay_ns))
            .ok_or("fixed_site_rf_timestamp_missing")?;
        Ok((time, correction))
    }
}
