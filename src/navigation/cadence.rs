//! Phase-independent delivery coverage from bounded consumer receipt timestamps.

use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Serialize)]
pub struct Coverage {
    pub observation_interval_ns: [u64; 2],
    pub rolling_window_ns: u64,
    pub complete_window_start_count: u64,
    pub guaranteed_covered_fraction: f64,
    pub possible_covered_fraction: f64,
    pub guaranteed_exactly_one_fraction: f64,
    pub every_complete_window_has_receipt: bool,
    pub every_complete_window_has_exactly_one_receipt: bool,
    pub longest_certain_empty_start_span_ns: u64,
}

#[derive(Serialize)]
pub struct DeliveryComparison {
    pub observation_interval_ns: [u64; 2],
    pub rolling_window_ns: u64,
    pub complete_window_start_count: u64,
    pub both_covered_start_count: u64,
    pub upstream_only_start_count: u64,
    pub downstream_only_start_count: u64,
    pub both_empty_start_count: u64,
    pub indeterminate_start_count: u64,
}

/// Classify the same complete rolling windows at two measured stages.
pub fn compare_delivery(
    interval @ [from, _]: [u64; 2],
    window: u64,
    upstream: impl IntoIterator<Item = [u64; 2]>,
    downstream: impl IntoIterator<Item = [u64; 2]>,
) -> Option<DeliveryComparison> {
    let last = last_window_start(interval, window)?;
    let end = last + 1;
    let mut changes = BTreeMap::<u64, [i64; 4]>::new();
    changes.insert(end, [0; 4]);
    let stage_receipts = upstream
        .into_iter()
        .map(|receipt| (0, receipt))
        .chain(downstream.into_iter().map(|receipt| (1, receipt)));
    for (stage, receipt) in stage_receipts {
        let bounds = receipt_start_ranges([from, last], window, receipt)?;
        for (kind, [low, high]) in bounds.into_iter().enumerate() {
            if low <= high {
                changes.entry(low).or_default()[stage * 2 + kind] += 1;
                changes.entry(high + 1).or_default()[stage * 2 + kind] -= 1;
            }
        }
    }
    let mut comparison = DeliveryComparison {
        observation_interval_ns: interval,
        rolling_window_ns: window,
        complete_window_start_count: end - from,
        both_covered_start_count: 0,
        upstream_only_start_count: 0,
        downstream_only_start_count: 0,
        both_empty_start_count: 0,
        indeterminate_start_count: 0,
    };
    let mut previous = from;
    let mut active = [0; 4];
    let definite_coverage = |guaranteed, possible| {
        if guaranteed > 0 {
            Some(true)
        } else if possible == 0 {
            Some(false)
        } else {
            None
        }
    };
    for (boundary, deltas) in changes {
        let count = match (
            definite_coverage(active[0], active[1]),
            definite_coverage(active[2], active[3]),
        ) {
            (Some(true), Some(true)) => &mut comparison.both_covered_start_count,
            (Some(true), Some(false)) => &mut comparison.upstream_only_start_count,
            (Some(false), Some(true)) => &mut comparison.downstream_only_start_count,
            (Some(false), Some(false)) => &mut comparison.both_empty_start_count,
            _ => &mut comparison.indeterminate_start_count,
        };
        *count += boundary - previous;
        previous = boundary;
        for (count, delta) in active.iter_mut().zip(deltas) {
            *count += delta;
        }
    }
    Some(comparison)
}

/// Enclose a rounded millisecond timestamp and its stated clock uncertainty.
pub fn receipt_bounds_ns(time_ms: f64, bound_ms: f64) -> Option<[u64; 2]> {
    if !time_ms.is_finite() || time_ms < 0.0 || !bound_ms.is_finite() || bound_ms < 0.0 {
        return None;
    }
    let upper = ((time_ms + bound_ms) * 1e6).ceil();
    if !upper.is_finite() || upper >= u64::MAX as f64 {
        return None;
    }
    Some([
        ((time_ms - bound_ms).max(0.0) * 1e6).floor() as u64,
        upper as u64,
    ])
}

/// Count every integer-nanosecond start of a complete half-open rolling window.
/// For receipt [earliest, latest], the start range of guaranteed coverage is
/// [latest - (window - 1), earliest]. The possible range swaps the two bounds.
pub fn coverage(
    interval: [u64; 2],
    window: u64,
    receipts: impl IntoIterator<Item = [u64; 2]>,
) -> Option<Coverage> {
    let counts = count_coverage(interval, window, receipts)?;
    Some(Coverage {
        observation_interval_ns: interval,
        rolling_window_ns: window,
        complete_window_start_count: counts.total,
        guaranteed_covered_fraction: counts.fraction(counts.certain),
        possible_covered_fraction: counts.fraction(counts.possible),
        guaranteed_exactly_one_fraction: counts.fraction(counts.exactly_one),
        every_complete_window_has_receipt: counts.certain == counts.total,
        every_complete_window_has_exactly_one_receipt: counts.exactly_one == counts.total,
        longest_certain_empty_start_span_ns: counts.longest_empty,
    })
}

/// Count windows within disjoint recorded segments, excluding starts that
/// require coverage through a gap. Receipts are already bound to each segment.
pub(crate) fn segmented_coverage<'a>(
    segments: impl IntoIterator<Item = ([u64; 2], &'a [[u64; 2]])>,
    window: u64,
) -> Option<serde_json::Value> {
    let mut intervals = Vec::new();
    let mut combined = Counts::default();
    let mut previous_end = 0;
    for (interval @ [from, until], receipts) in segments {
        let length = until.checked_sub(from)?;
        if from < previous_end || length == 0 {
            return None;
        }
        previous_end = until;
        intervals.push(interval);
        if length < window {
            continue;
        }
        let counts = count_coverage(interval, window, receipts.iter().copied())?;
        combined.total = combined.total.checked_add(counts.total)?;
        combined.certain += counts.certain;
        combined.possible += counts.possible;
        combined.exactly_one += counts.exactly_one;
        combined.longest_empty = combined.longest_empty.max(counts.longest_empty);
    }
    (combined.total > 0).then(|| {
        serde_json::json!({
            "observation_intervals_ns":intervals,"rolling_window_ns":window,
            "complete_window_start_count":combined.total,
            "guaranteed_covered_fraction":combined.fraction(combined.certain),
            "possible_covered_fraction":combined.fraction(combined.possible),
            "guaranteed_exactly_one_fraction":combined.fraction(combined.exactly_one),
            "every_complete_window_has_receipt":combined.certain == combined.total,
            "every_complete_window_has_exactly_one_receipt":combined.exactly_one == combined.total,
            "longest_certain_empty_start_span_ns":combined.longest_empty,
        })
    })
}

#[derive(Default)]
struct Counts {
    total: u64,
    certain: u64,
    possible: u64,
    exactly_one: u64,
    longest_empty: u64,
}

impl Counts {
    fn fraction(&self, count: u64) -> f64 {
        count as f64 / self.total as f64
    }
}

fn last_window_start([from, until]: [u64; 2], window: u64) -> Option<u64> {
    (window > 0 && until.checked_sub(from)? >= window).then(|| until - window)
}

fn receipt_start_ranges(
    [from, last]: [u64; 2],
    window: u64,
    [earliest, latest]: [u64; 2],
) -> Option<[[u64; 2]; 2]> {
    (earliest <= latest).then(|| {
        [[latest, earliest], [earliest, latest]]
            .map(|[entry, exit]| [from.max(entry.saturating_sub(window - 1)), last.min(exit)])
    })
}

fn count_coverage(
    interval @ [from, _]: [u64; 2],
    window: u64,
    receipts: impl IntoIterator<Item = [u64; 2]>,
) -> Option<Counts> {
    let last = last_window_start(interval, window)?;
    let end = last + 1;
    let mut changes = BTreeMap::<u64, [i64; 2]>::new();
    changes.insert(end, [0; 2]);
    for receipt in receipts {
        for (kind, [low, high]) in receipt_start_ranges([from, last], window, receipt)?
            .into_iter()
            .enumerate()
        {
            if low <= high {
                changes.entry(low).or_default()[kind] += 1;
                changes.entry(high + 1).or_default()[kind] -= 1;
            }
        }
    }

    let mut previous = from;
    let (mut guaranteed, mut possible) = (0, 0);
    let (mut certain_starts, mut possible_starts, mut exactly_one) = (0, 0, 0);
    let (mut empty_span, mut longest_empty_span) = (0, 0);
    for (boundary, [delta_guaranteed, delta_possible]) in changes {
        let span = boundary - previous;
        if guaranteed > 0 {
            certain_starts += span;
        }
        if possible > 0 {
            possible_starts += span;
            empty_span = 0;
        } else {
            empty_span += span;
            longest_empty_span = longest_empty_span.max(empty_span);
        }
        if guaranteed == 1 && possible == 1 {
            exactly_one += span;
        }
        previous = boundary;
        guaranteed += delta_guaranteed;
        possible += delta_possible;
    }
    Some(Counts {
        total: end - from,
        certain: certain_starts,
        possible: possible_starts,
        exactly_one,
        longest_empty: longest_empty_span,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delivery_comparison_uses_common_windows_and_preserves_uncertainty() {
        let comparison = compare_delivery([0, 12], 3, [[1, 1], [5, 5]], [[2, 2], [7, 8]]).unwrap();
        assert_eq!(comparison.complete_window_start_count, 10);
        assert_eq!(comparison.both_covered_start_count, 2);
        assert_eq!(comparison.upstream_only_start_count, 2);
        assert_eq!(comparison.downstream_only_start_count, 3);
        assert_eq!(comparison.both_empty_start_count, 1);
        assert_eq!(comparison.indeterminate_start_count, 2);
        assert!(compare_delivery([0, 2], 3, [], []).is_none());
        assert!(compare_delivery([0, 12], 3, [[5, 4]], []).is_none());
    }

    #[test]
    fn all_phases_reveal_bursts_and_timestamp_uncertainty() {
        let periodic = coverage([0, 600], 200, [[0, 0], [200, 200], [400, 400]]).unwrap();
        assert!(periodic.every_complete_window_has_exactly_one_receipt);
        let bunched = coverage([0, 600], 200, [[199, 199], [200, 200], [400, 400]]).unwrap();
        assert!(bunched.every_complete_window_has_receipt);
        assert!(!bunched.every_complete_window_has_exactly_one_receipt);

        let scheduled_but_bunched =
            coverage([0, 600], 200, [[0, 0], [398, 398], [400, 400]]).unwrap();
        assert_eq!(
            scheduled_but_bunched.longest_certain_empty_start_span_ns,
            198
        );
        assert_eq!(
            scheduled_but_bunched.guaranteed_covered_fraction,
            203.0 / 401.0
        );

        let uncertain = coverage([10, 30], 10, [[10, 11], [20, 21], [30, 31]]).unwrap();
        assert!(!uncertain.every_complete_window_has_receipt);
        assert_eq!(uncertain.possible_covered_fraction, 1.0);
        assert_eq!(uncertain.longest_certain_empty_start_span_ns, 0);
        assert_eq!(
            coverage([10, 19], 10, []).map(|c| c.complete_window_start_count),
            None
        );
    }

    #[test]
    fn only_counts_complete_windows_inside_separate_recorded_segments() {
        let observed = segmented_coverage(
            [
                ([0, 400], &[[0, 0], [200, 200]][..]),
                ([800, 1000], &[][..]),
                ([1200, 1399], &[][..]),
            ],
            200,
        )
        .unwrap();
        assert_eq!(observed["complete_window_start_count"], 202);
        assert_eq!(observed["guaranteed_covered_fraction"], 201.0 / 202.0);
        assert_eq!(observed["longest_certain_empty_start_span_ns"], 1);
        assert!(segmented_coverage([([0, 199], &[][..]), ([300, 499], &[][..])], 200).is_none());
    }
}
