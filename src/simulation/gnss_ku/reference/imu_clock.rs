//! Align a recorded sensor clock to GPST using independently latched edges.

use crate::iq::pps::Transfer;
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Input {
    clock_id: String,
    latch_scope: String,
    pps_evidence_source: String,
    interpolation_bound_source: String,
    nominal_tick_rate_hz: u64,
    rate_limit_ppm: f64,
    holdout_limit_ns: f64,
    edge_uncertainty_ns: f64,
    interpolation_error_bound_ns: f64,
    #[serde(default)]
    diagnostic: bool,
    edges: Vec<Edge>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Edge {
    tick: String,
    gps_ns: String,
}

struct Segment {
    index: usize,
    last_tick: u64,
    transfer: Transfer,
}

pub(super) struct ClockTransfer(Vec<Segment>);

impl ClockTransfer {
    pub(super) fn gps_at(&self, tick: u64) -> Option<(u64, usize)> {
        let index = self.0.partition_point(|segment| segment.last_tick < tick);
        let segment = self.0.get(index)?;
        segment
            .transfer
            .gps_at(tick)
            .map(|gps| (gps, segment.index))
    }
}

impl Input {
    pub(super) fn check(&self) -> (Option<(ClockTransfer, f64)>, Value) {
        let mut report = json!({
            "status":"unavailable", "reason":null,
            "clock_id":self.clock_id, "latch_scope":self.latch_scope,
            "pps_evidence_source":self.pps_evidence_source,
            "interpolation_bound_source":self.interpolation_bound_source,
            "diagnostic":self.diagnostic, "absolute_scale":"GPST",
            "provenance":"supplied_common_edge_pairs",
            "edge_count":self.edges.len(), "rank":0, "condition_number":null,
            "covariance":null, "covariance_reason":"evidence_supplies_bounds_and_no_stochastic_error_model",
            "fit":null, "transfer_bound_ns":null,
        });
        match self.fit_supported_segments(&mut report) {
            Ok((transfer, bound)) => {
                report["status"] = json!("available");
                report["transfer_bound_ns"] = json!(bound);
                (Some((transfer, bound)), report)
            }
            Err(reason) => {
                report["reason"] = json!(reason);
                (None, report)
            }
        }
    }

    fn fit_supported_segments(
        &self,
        report: &mut Value,
    ) -> Result<(ClockTransfer, f64), &'static str> {
        if self.latch_scope != "hardware_common_edge" {
            return Err("imu_clock_requires_hardware_common_edge_latches");
        }
        if [
            &self.clock_id,
            &self.pps_evidence_source,
            &self.interpolation_bound_source,
        ]
        .iter()
        .any(|value| value.trim().is_empty())
            || self.nominal_tick_rate_hz == 0
            || [
                self.rate_limit_ppm,
                self.holdout_limit_ns,
                self.edge_uncertainty_ns,
                self.interpolation_error_bound_ns,
            ]
            .iter()
            .any(|bound| !bound.is_finite() || *bound < 0.0)
        {
            return Err("invalid_imu_clock_source_or_bounds");
        }
        let edges: Vec<(u64, u64)> = self
            .edges
            .iter()
            .map(|edge| Some((edge.tick.parse().ok()?, edge.gps_ns.parse().ok()?)))
            .collect::<Option<_>>()
            .ok_or("invalid_pps_edge")?;
        const SECOND_NS: u64 = 1_000_000_000;
        if edges.iter().any(|&(_, ns)| ns % SECOND_NS != 0) {
            return Err("invalid_pps_edge");
        }
        if edges
            .windows(2)
            .any(|pair| pair[0].0 >= pair[1].0 || pair[0].1 >= pair[1].1)
        {
            // A reset can make a tick ambiguous even if each segment fits.
            return Err("pps_edges_not_consecutive_and_monotonic");
        }
        let starts: Vec<_> = std::iter::once(0)
            .chain(edges.windows(2).enumerate().filter_map(|(index, pair)| {
                (pair[1].1 - pair[0].1 > SECOND_NS).then_some(index + 1)
            }))
            .chain(std::iter::once(edges.len()))
            .collect();
        if starts.len() == 2 {
            let (transfer, bound) = self.fit(&edges, report)?;
            let segment = Segment {
                index: 0,
                last_tick: edges[edges.len() - 1].0,
                transfer,
            };
            return Ok((ClockTransfer(vec![segment]), bound));
        }

        let mut segments = Vec::new();
        let mut segment_reports = Vec::new();
        let mut maximum_bound: f64 = 0.0;
        for (index, range) in starts.windows(2).enumerate() {
            let span = &edges[range[0]..range[1]];
            let first_tick = span[0].0;
            let last_tick = span[span.len() - 1].0;
            let mut segment = json!({
                "segment":index, "edge_count":span.len(), "status":"unavailable", "reason":null,
                "first_tick":first_tick.to_string(), "last_tick":last_tick.to_string(),
                "first_gps_ns":span[0].1.to_string(), "last_gps_ns":span[span.len() - 1].1.to_string(),
                "fit":null, "transfer_bound_ns":null, "rank":0, "condition_number":null,
            });
            match self.fit(span, &mut segment) {
                Ok((transfer, bound)) => {
                    maximum_bound = maximum_bound.max(bound);
                    segment["status"] = json!("available");
                    segment["transfer_bound_ns"] = json!(bound);
                    segments.push(Segment {
                        index,
                        last_tick,
                        transfer,
                    });
                }
                Err(reason) => segment["reason"] = json!(reason),
            }
            segment_reports.push(segment);
        }
        report["segments"] = json!(segment_reports);
        report["supported_segments"] = json!(segments.len());
        report["rank"] = json!(2 * segments.len());
        if segments.is_empty() {
            return Err("no_supported_pps_segment");
        }
        Ok((ClockTransfer(segments), maximum_bound))
    }

    fn fit(&self, edges: &[(u64, u64)], report: &mut Value) -> Result<(Transfer, f64), &'static str> {
        report["rank"] = json!(edges.len().min(2));
        if edges.len() >= 2 {
            // The two fit rows have centered, normalized tick coordinates -1 and 1.
            report["condition_number"] = json!(1.0);
        }
        let transfer = Transfer::fit_edges(
            edges,
            self.nominal_tick_rate_hz as f64,
            self.rate_limit_ppm,
        )?;
        let first = edges[0];
        let last = edges[edges.len() - 1];
        report["fit"] = json!({
            "provenance":"fitted_nuisance",
            "first_tick":first.0.to_string(), "last_tick":last.0.to_string(),
            "first_gps_ns":first.1.to_string(), "last_gps_ns":last.1.to_string(),
            "clock_rate_hz":transfer.clock_rate_hz,
            "holdout_count":transfer.holdout_count,
            "maximum_absolute_holdout_residual_ns":transfer.max_holdout_ns,
            "holdout_limit_ns":self.holdout_limit_ns,
            "edge_uncertainty_ns":self.edge_uncertainty_ns,
            "interpolation_error_bound_ns":self.interpolation_error_bound_ns,
        });
        if transfer.max_holdout_ns > self.holdout_limit_ns {
            return Err("pps_holdout_failed");
        }
        // Include uncertainty at the fitting and check edges, plus GPST rounding.
        let bound = transfer.max_holdout_ns
            + 2.0 * self.edge_uncertainty_ns
            + self.interpolation_error_bound_ns
            + 0.5;
        if !bound.is_finite() {
            return Err("invalid_imu_clock_transfer_bound");
        }
        Ok((transfer, bound))
    }
}
