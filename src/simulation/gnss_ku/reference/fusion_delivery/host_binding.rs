//! Reconcile exported replay timestamps and payloads with the native pipe recorder.
use super::{invalid, Check, Deserialize, Event, Result, Time};
use crate::bits::sha256_hex;
use std::collections::BTreeMap;

const PROTOCOL: &str = "leopnt.fusion-consumer-pipe/v1";
const QPC: &str = "windows_query_performance_counter";

pub(in crate::simulation::gnss_ku::reference) fn elapsed_ns(
    frequency: u64,
    origin: u64,
    tick: u64,
) -> Option<u64> {
    let delta = u128::from(tick.checked_sub(origin)?);
    u64::try_from((delta * 1_000_000_000).checked_div(u128::from(frequency))?).ok()
}

pub(in crate::simulation::gnss_ku::reference) fn minimum_bound_ms(frequency: u64) -> f64 {
    // One counter tick plus the fraction discarded by conversion to integer nanoseconds.
    1e3 / frequency as f64 + 1e-6
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HostClock {
    source: String,
    capture_session: String,
    ticks_per_second: String,
    start_tick: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HostRow {
    period: u32,
    solver_completed_tick: String,
    solver_payload_sha256: String,
    consumer_received_tick: Option<String>,
    consumer_payload_sha256: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct HostReceipts {
    schema: String,
    solver_process_id: u32,
    consumer_process_id: u32,
    solver_host_monotonic: HostClock,
    consumer_host_monotonic: HostClock,
    consumer_end_tick: String,
    rows: Vec<HostRow>,
}

struct BoundEvent<'a> {
    epoch: Time,
    digest: &'a str,
}

pub(super) struct Binding<'a> {
    rows: BTreeMap<u32, (BoundEvent<'a>, Option<BoundEvent<'a>>)>,
}

fn tick(text: &str) -> Result<u64> {
    text.parse()
        .map_err(|_| invalid("invalid fusion host receipt tick or frequency"))
}

fn valid_digest(digest: &str) -> bool {
    digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit())
}

impl HostReceipts {
    pub(super) fn bind(
        &self,
        origin: Time,
        observed: [Time; 2],
        bounds_ms: [f64; 2],
        periods: u32,
    ) -> Result<Binding<'_>> {
        let solver = &self.solver_host_monotonic;
        let consumer = &self.consumer_host_monotonic;
        let frequency = tick(&solver.ticks_per_second)?;
        let start = tick(&solver.start_tick)?;
        let end = tick(&self.consumer_end_tick)?;
        let session = &solver.capture_session;
        if self.schema != PROTOCOL
            || self.solver_process_id == 0
            || self.consumer_process_id == 0
            || self.solver_process_id == self.consumer_process_id
            || solver.source != QPC
            || consumer.source != QPC
            || !(16..=64).contains(&session.len())
            || !session
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            || consumer.capture_session != *session
            || tick(&consumer.ticks_per_second)? != frequency
            || frequency == 0
            || tick(&consumer.start_tick)? > start
            || bounds_ms
                .into_iter()
                .any(|bound| bound < minimum_bound_ms(frequency))
        {
            return Err(invalid(
                "inconsistent fusion host receipt clocks or error bounds",
            ));
        }
        let mapped = |counter| {
            elapsed_ns(frequency, start, counter)
                .and_then(|ns| origin.checked_add_ns(ns))
                .ok_or_else(|| invalid("fusion host counter is outside the replay clock"))
        };
        if observed[0] < origin || observed[1] > mapped(end)? {
            return Err(invalid(
                "fusion observation interval exceeds recorded host receipt bounds",
            ));
        }
        let mut rows = BTreeMap::new();
        let (mut previous_period, mut last_solver, mut last_consumer) = (None, start, start);
        for row in &self.rows {
            let counter = tick(&row.solver_completed_tick)?;
            if row.period >= periods
                || previous_period.is_some_and(|prior| row.period <= prior)
                || counter < last_solver
                || counter > end
                || !valid_digest(&row.solver_payload_sha256)
            {
                return Err(invalid("invalid fusion solver host receipt sequence"));
            }
            let consumed = match (&row.consumer_received_tick, &row.consumer_payload_sha256) {
                (Some(time), Some(digest)) => {
                    let counter = tick(time)?;
                    if counter < last_consumer || counter > end || !valid_digest(digest) {
                        return Err(invalid("invalid fusion consumer host receipt sequence"));
                    }
                    last_consumer = counter;
                    Some(BoundEvent {
                        epoch: mapped(counter)?,
                        digest,
                    })
                }
                (None, None) => None,
                _ => {
                    return Err(invalid(
                        "fusion consumer host receipt requires both time and digest",
                    ))
                }
            };
            rows.insert(
                row.period,
                (
                    BoundEvent {
                        epoch: mapped(counter)?,
                        digest: &row.solver_payload_sha256,
                    },
                    consumed,
                ),
            );
            previous_period = Some(row.period);
            last_solver = counter;
        }
        Ok(Binding { rows })
    }
}

impl Binding<'_> {
    pub(super) fn agrees(
        &self,
        period: u32,
        solver: (Time, &Event),
        consumer: (Time, &Event),
    ) -> Check<()> {
        let pair = self
            .rows
            .get(&period)
            .ok_or("host_receipts_period_missing")?;
        let recorded_consumer = pair.1.as_ref().ok_or("host_consumer_receipt_missing")?;
        for (recorded, (time, event), time_reason, bytes_reason) in [
            (
                &pair.0,
                solver,
                "solver_epoch_does_not_match_host_receipt",
                "solver_payload_does_not_match_host_receipt",
            ),
            (
                recorded_consumer,
                consumer,
                "consumer_epoch_does_not_match_host_receipt",
                "consumer_payload_does_not_match_host_receipt",
            ),
        ] {
            if recorded.epoch != time {
                return Err(time_reason);
            }
            if !sha256_hex(event.payload_json.as_bytes())
                .is_some_and(|digest| digest.eq_ignore_ascii_case(recorded.digest))
            {
                return Err(bytes_reason);
            }
        }
        Ok(())
    }

    pub(super) fn periods(&self) -> impl Iterator<Item = u32> + '_ {
        self.rows.keys().copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_without_rounding_absolute_counter_values() {
        let start = u64::MAX - 10;
        assert_eq!(elapsed_ns(3_000_000, start, start + 1), Some(333));
        assert_eq!(elapsed_ns(3_000_000, start, start + 3), Some(1000));
        assert_eq!(elapsed_ns(3_000_000, start, start - 1), None);
        assert_eq!(elapsed_ns(0, start, start + 1), None);
        assert_eq!(elapsed_ns(1, 0, u64::MAX), None);
    }
}
