//! Assess receipt-side attitude availability without assigning device sample times.

use super::Frame;
use serde_json::{json, Value};
use starlink_downlink::{host_receipts::Capture, navigation::cadence};

const WINDOW_NS: u64 = 200_000_000;

#[derive(Clone, Copy)]
pub(crate) struct Policy {
    pub max_separation_ms: u32,
    pub max_wait_ms: u32,
}

#[derive(Debug)]
enum Selection {
    Prior(Frame),
    AfterWait(Frame),
    OutsideSharedInterval,
    ObservationEnded,
    NoMatch,
}

impl Policy {
    fn select(
        self,
        frames: &[Frame],
        previous: Option<Frame>,
        interval: Option<(u64, u64)>,
        ready: u64,
        frequency: u64,
    ) -> Selection {
        let Some((_, end)) = interval.filter(|&(start, end)| start < ready && ready < end) else {
            return Selection::OutsideSharedInterval;
        };
        let within = |difference: u64, limit: u32| {
            (u128::from(difference) + 1) * 1000 <= u128::from(limit) * u128::from(frequency)
        };
        if let Some(prior) =
            previous.filter(|prior| within(ready - prior.tick, self.max_separation_ms))
        {
            return Selection::Prior(prior);
        }
        let wait = self.max_wait_ms.min(self.max_separation_ms);
        if wait == 0 {
            return Selection::NoMatch;
        }
        // Only use events whose order is certain at the host counter's resolution.
        let index = frames.partition_point(|frame| frame.tick <= ready.saturating_add(1));
        if let Some(&frame) = frames.get(index).filter(|frame| frame.tick < end) {
            if within(frame.tick - ready, wait) {
                return Selection::AfterWait(frame);
            }
        }
        if u128::from(end - ready) * 1000 < u128::from(wait) * u128::from(frequency) {
            return Selection::ObservationEnded;
        }
        Selection::NoMatch
    }
}

pub(super) struct Audit<'a> {
    policy: Policy,
    capture: &'a Capture,
    frames: &'a [Frame],
    interval: Option<(u64, u64)>,
    immediate: Vec<[u64; 2]>,
    after_wait: Vec<[u64; 2]>,
    outside: usize,
    at_end: usize,
    no_match: usize,
}

impl<'a> Audit<'a> {
    pub fn new(
        policy: Policy,
        capture: &'a Capture,
        frames: &'a [Frame],
        interval: Option<(u64, u64)>,
    ) -> Self {
        Self {
            policy,
            capture,
            frames,
            interval,
            immediate: Vec::new(),
            after_wait: Vec::new(),
            outside: 0,
            at_end: 0,
            no_match: 0,
        }
    }

    pub fn assess(&mut self, ready: u64, previous: Option<Frame>) -> std::io::Result<Value> {
        let (kind, frame, output_tick, receipts) = match self.policy.select(
            self.frames,
            previous,
            self.interval,
            ready,
            self.capture.ticks_per_second(),
        ) {
            Selection::Prior(frame) => ("ready_at_gnss_receipt", frame, ready, &mut self.immediate),
            Selection::AfterWait(frame) => (
                "ready_after_attitude_receive",
                frame,
                frame.tick,
                &mut self.after_wait,
            ),
            Selection::OutsideSharedInterval => {
                self.outside += 1;
                return Ok(unavailable("outside_joint_receipt_interval"));
            }
            Selection::ObservationEnded => {
                self.at_end += 1;
                return Ok(unavailable("observation_ended_before_wait_limit"));
            }
            Selection::NoMatch => {
                self.no_match += 1;
                return Ok(unavailable("no_attitude_receipt_within_limits"));
            }
        };
        let separation = ready.abs_diff(frame.tick);
        let bounds_ms = |ticks: u64| {
            [
                self.capture.ticks_to_ms(ticks - 1),
                self.capture.ticks_to_ms(ticks + 1),
            ]
        };
        receipts.push(
            self.capture
                .relative_counter_bounds_ns(output_tick)
                .ok_or_else(|| {
                    super::invalid("attitude readiness host receipt exceeds numeric range")
                })?,
        );
        Ok(
            json!({"status":"available","outcome":kind,"attitude_frame":frame.report(),
            "receipt_separation_ms_bounds":bounds_ms(separation),
            "extra_wait_ms_bounds":if output_tick > ready { bounds_ms(output_tick - ready) } else { [0.0; 2] },
            "ready_host_tick":output_tick.to_string()}),
        )
    }

    pub fn summary(&self) -> Value {
        let coverage = self.interval.and_then(|(start, end)| {
            let interval = [
                self.capture.relative_counter_bounds_ns(start)?[1],
                self.capture.relative_counter_bounds_ns(end)?[0],
            ];
            let upper = cadence::coverage(
                interval,
                WINDOW_NS,
                self.immediate.iter().chain(&self.after_wait).copied(),
            )?;
            let baseline = cadence::coverage(interval, WINDOW_NS, self.immediate.iter().copied())?;
            Some(json!({"immediate":baseline,"bounded_wait":upper}))
        });
        json!({"diagnostic":true,"provenance":"derived","scope":"host_receipt_availability_only",
            "max_receipt_separation_ms":self.policy.max_separation_ms,"max_wait_ms":self.policy.max_wait_ms,
            "ready_immediately":self.immediate.len(),"ready_after_wait":self.after_wait.len(),
            "outside_joint_receipt_interval":self.outside,"observation_ended_before_wait_limit":self.at_end,
            "no_attitude_receipt_within_limits":self.no_match,"rolling_200ms":coverage,
            "reason_if_no_rolling_comparison":coverage.is_none().then_some("no_complete_window_in_joint_receipt_interval"),
            "device_sample_alignment":null,"position_fusion_input":null,
            "fusion_input_reason":"requires_independent_device_sample_alignment_and_calibrated_navigation_inputs"})
    }
}

fn unavailable(reason: &'static str) -> Value {
    json!({"status":"unavailable","reason":reason,"attitude_frame":null,"ready_host_tick":null,
        "receipt_separation_ms_bounds":null,"extra_wait_ms_bounds":null})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_immediate_data_and_obeys_causal_wait_and_recording_extent() {
        let policy = Policy {
            max_separation_ms: 10,
            max_wait_ms: 6,
        };
        let prior = Frame {
            end_byte: 4,
            tick: 91,
        };
        let ambiguous = Frame {
            end_byte: 9,
            tick: 101,
        };
        let later = Frame {
            end_byte: 14,
            tick: 105,
        };
        let interval = Some((1, 130));
        assert!(matches!(
            policy.select(&[prior, ambiguous, later], Some(prior), interval, 100, 1000),
            Selection::Prior(_)
        ));
        assert!(
            matches!(policy.select(&[ambiguous, later], None, interval, 100, 1000),
            Selection::AfterWait(frame) if frame.end_byte == 14)
        );
        assert!(matches!(
            policy.select(&[ambiguous, later], None, Some((1, 105)), 100, 1000),
            Selection::ObservationEnded
        ));
        let over_limit = Frame {
            end_byte: 16,
            tick: 106,
        };
        assert!(matches!(
            policy.select(&[ambiguous, over_limit], None, interval, 100, 1000),
            Selection::NoMatch
        ));
    }
}
