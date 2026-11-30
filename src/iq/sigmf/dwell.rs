use super::{invalid, PssSample, ReceivedRecord, Result, Segment};
use serde::Serialize;

/// First verified packet from each of the first four distinct fleets on the
/// fixed-dwell ADC. Only one unambiguous packet can survive each dwell.
#[derive(Default)]
pub(super) struct FirstFour {
    arrivals: Vec<Arrival>,
}

#[derive(Serialize)]
struct Arrival {
    fleet_number: u16,
    allocation_sha256: String,
    capture_segment_sample_start: Option<u64>,
    pss_nearest_sample: PssSample,
}

#[derive(Serialize)]
pub(super) struct Scan {
    status: &'static str,
    arrivals: Vec<Arrival>,
    span_samples: Option<u64>,
    missing_samples: Option<u64>,
    span_basis: Option<&'static str>,
    reason: Option<&'static str>,
}

impl FirstFour {
    pub(super) fn observe(&mut self, r: &ReceivedRecord, segment: Option<&Segment>) -> Result<()> {
        let hash = r
            .allocation_sha256
            .as_deref()
            .ok_or_else(|| invalid("verified dwell has no allocation digest"))?;
        let tick = r
            .window_sample_start
            .checked_add(r.pss_sample_offset.round() as u64)
            .ok_or_else(|| invalid("rounded dwell PSS storage index overflow"))?;
        self.record(r.fleet_number, hash, tick, segment);
        Ok(())
    }

    fn record(&mut self, fleet: u16, digest: &str, storage: u64, segment: Option<&Segment>) {
        if self.arrivals.len() == 4 || self.arrivals.iter().any(|a| a.fleet_number == fleet) {
            return;
        }
        self.arrivals.push(Arrival {
            fleet_number: fleet,
            allocation_sha256: digest.to_owned(),
            capture_segment_sample_start: segment.map(|s| s.start),
            pss_nearest_sample: PssSample::from_storage(storage, segment),
        });
    }

    pub(super) fn finish(self) -> Scan {
        let mut scan = Scan {
            status: "unavailable",
            arrivals: self.arrivals,
            span_samples: None,
            missing_samples: None,
            span_basis: None,
            reason: Some("fewer_than_four_distinct_fleets"),
        };
        let [first, _, _, fourth] = scan.arrivals.as_slice() else {
            return scan;
        };
        scan.status = "available";
        let a = &first.pss_nearest_sample;
        let b = &fourth.pss_nearest_sample;
        let stored = b.storage_index - a.storage_index;
        if first.capture_segment_sample_start == fourth.capture_segment_sample_start {
            scan.span_samples = Some(stored);
            scan.missing_samples = Some(0);
            scan.span_basis = Some("within_capture_segment");
        } else if let (Some(start), Some(end)) = (a.original_stream_index, b.original_stream_index)
        {
            // Metadata validation requires ordered original indices with
            // sufficient room for the intervening stored samples.
            let elapsed = end - start;
            scan.span_samples = Some(elapsed);
            scan.missing_samples = Some(elapsed - stored);
            scan.span_basis = Some("original_stream_indices");
        } else {
            scan.reason = Some("unavailable_original_stream_endpoints");
            return scan;
        }
        scan.reason = None;
        scan
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn segment(start: u64, hardware_index: Option<u64>) -> Segment {
        Segment {
            start,
            hardware_index,
            frequency: None,
            utc: None,
            header: 0,
            missing_before: None,
        }
    }

    fn scan(before: Option<&Segment>, after: Option<&Segment>) -> Scan {
        let mut scan = FirstFour::default();
        for (fleet, tick, capture) in [
            (9, 20, before),
            (9, 21, before),
            (7, 22, before),
            (3, 23, after),
            (1, 24, after),
            (0, 25, after),
        ] {
            scan.record(fleet, "unit-test allocation", tick, capture);
        }
        scan.finish()
    }

    #[test]
    fn fixed_scan_uses_first_occurrences_and_counts_only_encoded_loss() {
        let within = scan(None, None);
        assert_eq!(within.status, "available");
        assert_eq!(
            within
                .arrivals
                .iter()
                .map(|a| a.fleet_number)
                .collect::<Vec<_>>(),
            [9, 7, 3, 1]
        );
        assert_eq!(
            (within.span_samples, within.missing_samples),
            (Some(4), Some(0))
        );
        let original = 9_007_199_254_740_999;
        let a = segment(20, Some(0));
        let b = segment(23, Some(original));
        let across = scan(Some(&a), Some(&b));
        assert_eq!(across.span_basis, Some("original_stream_indices"));
        assert_eq!(across.span_samples, Some(original + 1));
        assert_eq!(across.missing_samples, Some(original - 3));
        let unknown = segment(23, None);
        let unanchored = scan(Some(&a), Some(&unknown));
        assert_eq!(unanchored.status, "available");
        assert_eq!(unanchored.arrivals.len(), 4);
        assert_eq!(
            (unanchored.span_samples, unanchored.missing_samples),
            (None, None)
        );
        assert_eq!(
            unanchored.reason,
            Some("unavailable_original_stream_endpoints")
        );
        let overflow = segment(23, Some(u64::MAX));
        assert_eq!(scan(Some(&a), Some(&overflow)).span_samples, None);
    }

    #[test]
    fn incomplete_scan_keeps_confirmed_packets_without_a_four_fleet_interval() {
        let mut scan = FirstFour::default();
        scan.record(0, "unit-test first allocation", 0, None);
        scan.record(0, "unit-test repeated fleet", 100, None);
        let short = scan.finish();
        assert_eq!(short.status, "unavailable");
        assert_eq!(short.arrivals.len(), 1);
        assert_eq!(short.arrivals[0].pss_nearest_sample.storage_index, 0);
        assert_eq!(short.span_samples, None);
        assert_eq!(short.missing_samples, None);
        assert_eq!(short.reason, Some("fewer_than_four_distinct_fleets"));
    }
}
