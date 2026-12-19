//! Receiver uncertainty fields and their consistency on the same serial recording.

use super::NavigationSolution;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;

type Uptime = (usize, u32);

#[derive(Default)]
pub(super) struct Evidence {
    solutions: Vec<Solution>,
    nav_pv: Vec<NavPv>,
    gst: Vec<Gst>,
    last_uptime_ms: Option<u32>,
    segment: usize,
    malformed_nav_pv: usize,
    malformed_gst: usize,
}

struct Solution {
    offset: usize,
    uptime: Uptime,
    utc_ms: Option<u32>,
    utc: Option<String>,
    variance_m2: Option<f64>,
}

#[derive(Serialize)]
struct NavPv {
    byte_offset: usize,
    uptime_segment: usize,
    receiver_uptime_ms: u32,
    position_mode: u8,
    reported_horizontal_variance_m2: Option<f64>,
    reported_vertical_variance_m2: Option<f64>,
}

#[derive(Serialize)]
struct Gst {
    byte_offset: usize,
    #[serde(flatten)]
    fields: ReceiverGst,
}

/// Position quality reported by a checksum-valid NMEA GST sentence.
#[derive(Clone, Serialize)]
pub struct ReceiverGst {
    pub message: String,
    pub utc_hhmmss: String,
    #[serde(skip)]
    utc_ms: u32,
    pub reported_pseudorange_rms_m: Option<f64>,
    pub reported_sigma_enu_m: [Option<f64>; 3],
}

impl ReceiverGst {
    pub(super) fn parse(message: &str, payload: &str) -> Option<Self> {
        let fields = <[&str; 8]>::try_from(payload.split(',').collect::<Vec<_>>()).ok()?;
        let utc_ms = gst_millis(fields[0])?;
        let value = |i: usize| {
            fields[i]
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite() && *v >= 0.0)
        };
        Some(Self {
            message: message.to_owned(),
            utc_hhmmss: fields[0].to_owned(),
            utc_ms,
            reported_pseudorange_rms_m: value(1),
            reported_sigma_enu_m: [6, 5, 7].map(value),
        })
    }

    /// Match the millisecond label to a colocated solution's dated UTC epoch.
    pub fn matches_solution_utc(&self, utc: &str) -> bool {
        solution_millis(utc) == Some(self.utc_ms)
    }
}

impl Evidence {
    fn uptime(&mut self, value: u32) -> Uptime {
        if self.last_uptime_ms.is_some_and(|previous| value < previous) {
            self.segment += 1;
        }
        self.last_uptime_ms = Some(value);
        (self.segment, value)
    }

    pub(super) fn record_solution(&mut self, fix: &NavigationSolution, offset: usize) {
        let uptime = self.uptime(fix.receiver_uptime_ms);
        let utc = fix.gps_time.as_ref().map(|(_, utc)| utc.clone());
        self.solutions.push(Solution {
            offset,
            uptime,
            utc_ms: utc.as_deref().and_then(solution_millis),
            utc,
            variance_m2: fix.position_variance_m2.map(f64::from),
        });
    }

    pub(super) fn record_nav_pv(&mut self, payload: &[u8], offset: usize) {
        if payload.len() != 80 {
            self.malformed_nav_pv += 1;
            return;
        }
        let uptime = u32::from_le_bytes(payload[..4].try_into().unwrap());
        let (uptime_segment, receiver_uptime_ms) = self.uptime(uptime);
        let read = |i| {
            let value = f64::from(f32::from_le_bytes(payload[i..i + 4].try_into().unwrap()));
            (payload[4] == 7 && value.is_finite() && value >= 0.0).then_some(value)
        };
        self.nav_pv.push(NavPv {
            byte_offset: offset,
            uptime_segment,
            receiver_uptime_ms,
            position_mode: payload[4],
            reported_horizontal_variance_m2: read(40),
            reported_vertical_variance_m2: read(44),
        });
    }

    pub(super) fn record_gst(&mut self, message: &str, payload: &str, offset: usize) {
        let Some(fields) = ReceiverGst::parse(message, payload) else {
            self.malformed_gst += 1;
            return;
        };
        self.gst.push(Gst {
            byte_offset: offset,
            fields,
        });
    }

    pub(super) fn report(&self) -> Value {
        let sol_utc = unique_index(
            self.solutions
                .iter()
                .filter_map(|sol| Some((sol.utc_ms?, sol))),
        );
        let sol_uptime = unique_index(self.solutions.iter().map(|sol| (sol.uptime, sol)));
        let gst = unique_index(self.gst.iter().map(|gst| (gst.fields.utc_ms, gst)));
        let pv = unique_index(
            self.nav_pv
                .iter()
                .map(|pv| ((pv.uptime_segment, pv.receiver_uptime_ms), pv)),
        );
        let mut components = Vec::new();
        let mut paired_pv = 0;
        let mut paired_gst = 0;
        let mut differences = [Vec::new(), Vec::new(), Vec::new()];
        let mut binary_differences = Vec::new();
        for (index, sol) in self.solutions.iter().enumerate() {
            let pv = sol_uptime
                .get(&sol.uptime)
                .and_then(|unique| *unique)
                .and_then(|_| pv.get(&sol.uptime))
                .and_then(|unique| *unique);
            paired_pv += usize::from(pv.is_some());
            let gst = sol.utc_ms.and_then(|utc| {
                sol_utc.get(&utc).copied().flatten()?;
                let gst = gst.get(&utc).copied().flatten()?;
                // Require the quality sentence to occur
                // within the two neighboring fixes in the same serial capture.
                let after_previous =
                    index == 0 || self.solutions[index - 1].offset < gst.byte_offset;
                let before_next = self
                    .solutions
                    .get(index + 1)
                    .is_none_or(|next| gst.byte_offset < next.offset);
                (after_previous && before_next).then_some(gst)
            });
            if pv.is_none() && gst.is_none() {
                continue;
            }
            paired_gst += usize::from(gst.is_some());
            let variances = gst.and_then(|gst| {
                let [east, north, up] = gst.fields.reported_sigma_enu_m;
                let [east, north, up] = [east?, north?, up?].map(|sigma| sigma * sigma);
                let horizontal = east + north;
                (horizontal + up)
                    .is_finite()
                    .then_some([horizontal + up, horizontal, up])
            });
            let deltas = variances
                .map(|[total, horizontal, vertical]| {
                    [
                        sol.variance_m2.map(|value| value - total),
                        pv.and_then(|pv| pv.reported_horizontal_variance_m2)
                            .map(|value| value - horizontal),
                        pv.and_then(|pv| pv.reported_vertical_variance_m2)
                            .map(|value| value - vertical),
                    ]
                })
                .unwrap_or([None; 3]);
            for (bucket, value) in differences.iter_mut().zip(deltas) {
                bucket.extend(value.map(f64::abs));
            }
            let binary_delta = pv.and_then(|pv| {
                Some(
                    sol.variance_m2?
                        - (pv.reported_horizontal_variance_m2?
                            + pv.reported_vertical_variance_m2?),
                )
            });
            binary_differences.extend(binary_delta.map(f64::abs));
            components.push(json!({
                "nav_sol_byte_offset":sol.offset,"receiver_utc":sol.utc,
                "nav_pv_byte_offset":pv.map(|row| row.byte_offset),
                "gst_byte_offset":gst.map(|row| row.byte_offset),
                "reported_variance_difference_m2":{"nav_sol_total_minus_nav_pv_total":binary_delta,"nav_sol_total_minus_gst":deltas[0],
                    "nav_pv_horizontal_minus_gst":deltas[1],"nav_pv_vertical_minus_gst":deltas[2]},
            }));
        }
        let [total, horizontal, vertical] = differences.map(p95);
        json!({
            "schema":"leopnt.gnss-receiver-position-quality/v1",
            "receiver_reports_provenance":"decoded","matching_and_comparison_provenance":"derived",
            "gst":self.gst,"nav_pv":self.nav_pv,"invalid_gst":self.malformed_gst,"invalid_nav_pv":self.malformed_nav_pv,
            "nav_sol_gst_pairs":paired_gst,"nav_sol_nav_pv_pairs":paired_pv,"pairs":components,
            "unpaired_gst":self.gst.len()-paired_gst,"unpaired_nav_pv":self.nav_pv.len()-paired_pv,
            "p95_abs_reported_variance_difference_m2":{"nav_sol_total_minus_nav_pv_total":p95(binary_differences),"nav_sol_total_minus_gst":total,
                "nav_pv_horizontal_minus_gst":horizontal,"nav_pv_vertical_minus_gst":vertical},
            "fusion_covariance_ecef_m2":null,
            "fusion_covariance_reason":"receiver_marginal_variances_do_not_establish_calibrated_covariance",
            "independent_accuracy":null,"independent_accuracy_reason":"independent_reference_not_part_of_serial_capture",
        })
    }
}

fn unique_index<K: Ord, T>(rows: impl IntoIterator<Item = (K, T)>) -> BTreeMap<K, Option<T>> {
    let mut index = BTreeMap::new();
    for (key, value) in rows {
        index
            .entry(key)
            .and_modify(|value| *value = None)
            .or_insert(Some(value));
    }
    index
}

fn seconds(hhmmss: &str) -> Option<u32> {
    if hhmmss.len() != 6 || !hhmmss.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let hour: u32 = hhmmss[..2].parse().ok()?;
    let min: u32 = hhmmss[2..4].parse().ok()?;
    let sec: u32 = hhmmss[4..].parse().ok()?;
    (hour < 24 && min < 60 && sec < 60).then_some(hour * 3600 + min * 60 + sec)
}

fn gst_millis(tag: &str) -> Option<u32> {
    let (clock, millis) = tag.split_once('.')?;
    if millis.len() != 3 || !millis.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    Some(seconds(clock)? * 1000 + millis.parse::<u32>().ok()?)
}

fn solution_millis(utc: &str) -> Option<u32> {
    let time = utc.split_once('T')?.1.strip_suffix('Z')?;
    let (clock, nanos) = time.split_once('.')?;
    if nanos.len() != 9 || !nanos.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let clock = clock.replace(':', "");
    let nanos = nanos.parse::<u32>().ok()?;
    let ms = seconds(&clock)? * 1000 + (nanos + 500_000) / 1_000_000;
    (ms < 86_400_000).then_some(ms)
}

fn p95(mut values: Vec<f64>) -> Option<f64> {
    let index = (95 * values.len()).div_ceil(100).checked_sub(1)?;
    Some(*values.select_nth_unstable_by(index, f64::total_cmp).1)
}
