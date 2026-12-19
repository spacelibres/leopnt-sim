//! Read GNSS positions as an HTTP consumer on the same host as the bridge.
#[path = "gnss_consumer/stream.rs"]
mod stream;
#[path = "gnss_consumer/browser_cadence.rs"]
mod browser_cadence;
pub(super) use browser_cadence::audit_browser;
pub(super) use stream::measure_stream;

use serde::Deserialize;
use serde_json::{json, Value};
use starlink_downlink::ephemeris::ocm::Epoch;
use starlink_downlink::navigation::cadence;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::OpenOptions,
    io::{self, BufWriter, Read, Write},
    path::Path,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const PERIOD_US: u64 = 200_000;
const RESPONSE_LIMIT: u64 = 256 * 1024;

#[derive(Deserialize)]
struct BridgeSnapshot {
    session: String,
    bridge_snapshot_us: u64,
    fix: Option<Fix>,
    confirmed_fix: Option<Fix>,
}

#[derive(Deserialize)]
struct Fix {
    status: String,
    utc: Option<String>,
    dimension: Option<u8>,
    ellipsoid_m: Option<f64>,
    receiver_position_quality: Option<Value>,
    timing: FixTiming,
}

#[derive(Deserialize)]
struct FixTiming {
    gga: Option<SerialReceipt>,
    nav_sol: Option<SerialReceipt>,
    gst: Option<SerialReceipt>,
    matched_zda: Option<SerialReceipt>,
    matched_rmc: Option<SerialReceipt>,
    date_ready_bridge_us: Option<u64>,
    utc_status: String,
}

#[derive(Deserialize)]
struct SerialReceipt {
    bridge_received_us: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PositionSource {
    Gga,
    NavSol,
}

impl PositionSource {
    fn label(self) -> &'static str {
        match self {
            Self::Gga => "nmea_gga",
            Self::NavSol => "casic_nav_sol",
        }
    }

    fn epoch_provenance(self) -> &'static str {
        match self {
            Self::Gga => "decoded",
            Self::NavSol => "derived",
        }
    }
}

impl FixTiming {
    fn read_times(&self) -> Option<(PositionSource, u64, Option<u64>)> {
        match (&self.gga, &self.nav_sol) {
            (Some(gga), None) => Some((PositionSource::Gga, gga.bridge_received_us,
                self.date_ready_bridge_us.or(self.matched_zda.as_ref().map(|zda| zda.bridge_received_us)))),
            (None, Some(sol)) => Some((PositionSource::NavSol, sol.bridge_received_us, Some(sol.bridge_received_us))),
            _ => None,
        }
    }
}

impl BridgeSnapshot {
    fn dated_fix(&self) -> Option<(&Fix, Epoch, &'static str)> {
        let latest = self.fix.as_ref().filter(|fix| fix.status == "available")?;
        let (fix, selection) = if latest.utc.is_some() {
            let source = latest.timing.read_times()?.0;
            (latest, if source == PositionSource::NavSol { "latest_nav_sol" } else { "latest_gga" })
        } else {
            (self.confirmed_fix.as_ref()?, "confirmed_gga")
        };
        if fix.status != "available" {
            return None;
        }
        let utc = fix.utc.as_deref()?;
        let epoch = Epoch::parse_utc(utc).ok()?;
        Some((fix, epoch, selection))
    }
}

// Bridge and consumer use separate Instant origins. The bridge snapshot occurs
// between the client's request start and decoded response receipt. Each elapsed
// timestamp is truncated to whole microseconds.
fn transport_bounds_us(bridge_event: u64, bridge_snapshot: u64, rtt: u64) -> Option<[u64; 2]> {
    let between = bridge_snapshot.checked_sub(bridge_event)?;
    Some([
        between.saturating_sub(1),
        between.checked_add(rtt)?.checked_add(2)?,
    ])
}

struct Accepted {
    epoch: Epoch,
    session: String,
    consumer_us: u64,
}

#[derive(Default)]
struct Audit {
    latest: Option<Accepted>,
    outcome_counts: BTreeMap<&'static str, u64>,
    source_intervals_ms: Vec<f64>,
    consumer_intervals_ms: Vec<f64>,
    gga_transport_ms: [Vec<f64>; 2],
    nav_sol_transport_ms: [Vec<f64>; 2],
    new_nav_sol_epochs: u64,
    dated_inputs_transport_ms: [Vec<f64>; 2],
    new_fix_periods: BTreeMap<u64, u64>,
    fresh_receipts_us: Vec<u64>,
    valid_3d_fixes: u64,
    bridge_sessions: BTreeSet<String>,
}

impl Audit {
    fn outcome(&mut self, label: &'static str) -> &'static str {
        *self.outcome_counts.entry(label).or_default() += 1;
        label
    }

    fn record_epoch(
        &mut self,
        epoch: Epoch,
        session: &str,
        consumer_us: u64,
        periods: u64,
        height_available: bool,
    ) -> &'static str {
        if let Some(prior) = &self.latest {
            if epoch.canonical_utc <= prior.epoch.canonical_utc {
                return self.outcome(if epoch.canonical_utc == prior.epoch.canonical_utc {
                    "duplicate_source_epoch"
                } else {
                    "older_source_epoch"
                });
            }
            self.consumer_intervals_ms
                .push((consumer_us - prior.consumer_us) as f64 / 1000.0);
            // POSIX cannot represent a UTC leap second. Only score intervals
            // on the same date and in the same bridge session.
            if session == prior.session && epoch.canonical_utc[..10] == prior.epoch.canonical_utc[..10] {
                if let Some((new, old)) = epoch.unix_ns.zip(prior.epoch.unix_ns) {
                    self.source_intervals_ms.push((new - old) as f64 * 1e-6);
                }
            }
        }
        let period = consumer_us / PERIOD_US;
        if period < periods {
            *self.new_fix_periods.entry(period).or_default() += 1;
        }
        self.fresh_receipts_us.push(consumer_us);
        self.valid_3d_fixes += u64::from(height_available);
        self.latest = Some(Accepted { epoch, session: session.to_owned(), consumer_us });
        self.outcome("new_source_epoch")
    }

    fn record_transport(&mut self, source: PositionSource, bounds: Option<[f64; 2]>, inputs_bounds: Option<[f64; 2]>) {
        let transport = match source {
            PositionSource::Gga => &mut self.gga_transport_ms,
            PositionSource::NavSol => {
                self.new_nav_sol_epochs += 1;
                &mut self.nav_sol_transport_ms
            }
        };
        for (target, limits) in [
            (transport, bounds),
            (&mut self.dated_inputs_transport_ms, inputs_bounds),
        ] {
            if let Some(limits) = limits {
                for (values, bound) in target.iter_mut().zip(limits) {
                    values.push(bound);
                }
            }
        }
    }

    fn consume(
        &mut self,
        snapshot: BridgeSnapshot,
        start_us: u64,
        consumer_us: u64,
        periods: u64,
    ) -> Value {
        self.bridge_sessions.insert(snapshot.session.clone());
        let Some((fix, epoch, selection)) = snapshot.dated_fix() else {
            let timing = snapshot.fix.as_ref().map(|fix| &fix.timing);
            return json!({"outcome":self.outcome("no_dated_fix"),"bridge_session":snapshot.session,
                "bridge_snapshot_us":snapshot.bridge_snapshot_us,"source_epoch_utc":null,
                "latest_gga_bridge_read_us":timing.and_then(|timing| timing.gga.as_ref().map(|gga| gga.bridge_received_us)),
                "latest_gga_utc_status":timing.filter(|timing| timing.gga.is_some()).map(|timing| &timing.utc_status)});
        };
        let Some((source, read_us, date_ready_us)) = fix.timing.read_times() else {
            return json!({"outcome":self.outcome("no_fix_serial_receipt"),"bridge_session":snapshot.session,
                "bridge_snapshot_us":snapshot.bridge_snapshot_us,"source_epoch_utc":null});
        };
        let zda_us = fix
            .timing
            .matched_zda
            .as_ref()
            .map(|zda| zda.bridge_received_us);
        let rmc_us = fix
            .timing
            .matched_rmc
            .as_ref()
            .map(|rmc| rmc.bridge_received_us);
        let mut row = json!({
            "source_epoch_utc":epoch.raw,"source_epoch_provenance":source.epoch_provenance(),"fix_source":source.label(),
            "fix_selection":selection,"bridge_session":snapshot.session,"bridge_snapshot_us":snapshot.bridge_snapshot_us,
            "gga_bridge_read_us":(source == PositionSource::Gga).then_some(read_us),"zda_bridge_read_us":zda_us,
            "nav_sol_bridge_read_us":(source == PositionSource::NavSol).then_some(read_us),
            "gst_bridge_read_us":fix.timing.gst.as_ref().map(|receipt| receipt.bridge_received_us),
            "receiver_position_quality":fix.receiver_position_quality,
            "rmc_bridge_read_us":rmc_us,"date_ready_bridge_us":date_ready_us,"utc_status":fix.timing.utc_status,
            "receiver_solution_completed_us":null,"source_epoch_to_consumer_ms":null,
        });
        let height_available =
            fix.dimension == Some(3) && fix.ellipsoid_m.is_some_and(f64::is_finite);
        let outcome = self.record_epoch(epoch, &snapshot.session, consumer_us, periods, height_available);
        row["outcome"] = json!(outcome);
        if outcome != "new_source_epoch" {
            return row;
        }
        let new_period = consumer_us / PERIOD_US;
        row["consumer_period"] = json!((new_period < periods).then_some(new_period));
        row["receiver_reported_ellipsoid_height_available"] = json!(height_available);
        let bounds = |bridge_us| {
            transport_bounds_us(
                bridge_us,
                snapshot.bridge_snapshot_us,
                consumer_us - start_us,
            )
            .map(|limits| limits.map(|us| us as f64 / 1000.0))
        };
        let packet_bounds = bounds(read_us);
        let dated_bounds = date_ready_us.and_then(|date| bounds(read_us.max(date)));
        row["gga_read_to_consumer_bounds_ms"] = json!((source == PositionSource::Gga).then_some(packet_bounds).flatten());
        row["nav_sol_read_to_consumer_bounds_ms"] = json!((source == PositionSource::NavSol).then_some(packet_bounds).flatten());
        row["dated_inputs_read_to_consumer_bounds_ms"] = json!(dated_bounds);
        self.record_transport(source, packet_bounds, dated_bounds);
        row
    }

    fn summary(mut self, periods: u64, observation_end_us: u64) -> Value {
        let consumed = self.new_fix_periods.len();
        let unique = self.new_fix_periods.values().filter(|&&count| count == 1).count();
        let mut previous_end = 0;
        let mut longest_gap = 0;
        for period in self.new_fix_periods.into_keys() {
            longest_gap = longest_gap.max(period - previous_end);
            previous_end = period + 1;
        }
        let p95 = |samples: &mut [f64]| {
            samples.sort_by(f64::total_cmp);
            (95 * samples.len())
                .div_ceil(100)
                .checked_sub(1)
                .map(|i| samples[i])
        };
        let p95_bounds = |[mut lower, mut upper]: [Vec<f64>; 2]| {
            p95(&mut lower)
                .zip(p95(&mut upper))
                .map(|(lo, hi)| [lo, hi])
        };
        let observation_end_ns = observation_end_us.min(periods * PERIOD_US) * 1_000;
        // The stream subtracts two elapsed timestamps rounded down to microseconds.
        // Bound both consumers conservatively by one microsecond in either direction.
        let rolling = cadence::coverage([0, observation_end_ns], PERIOD_US * 1_000,
            self.fresh_receipts_us.iter().map(|&received| {
                let ns = received * 1_000;
                [ns.saturating_sub(1_000), ns + 1_000]
            }));
        let nmea_only = self.new_nav_sol_epochs == 0;
        let gap_ms = longest_gap.max(periods-previous_end)*(PERIOD_US/1000);
        json!({
            "event":"end","provenance":"derived","timing_scope":"gnss_serial_read_to_http_consumer",
            "planned_consumer_periods":periods,"period_ms":PERIOD_US/1000,
            "periods_with_new_fix":consumed,"fraction_with_new_fix":consumed as f64/periods as f64,
            "periods_with_exactly_one_new_fix":unique,"periods_with_multiple_new_fix":consumed-unique,
            "longest_gap_without_new_fix_ms":gap_ms,"new_nav_sol_epochs":self.new_nav_sol_epochs,
            "periods_with_new_gga":nmea_only.then_some(consumed),"fraction_with_new_gga":nmea_only.then_some(consumed as f64/periods as f64),
            "periods_with_exactly_one_new_gga":nmea_only.then_some(unique),"periods_with_multiple_new_gga":nmea_only.then_some(consumed-unique),
            "longest_gap_without_new_gga_ms":nmea_only.then_some(gap_ms),
            "rolling_consumer_cadence":rolling,
            "rolling_consumer_cadence_reason":rolling.is_none().then_some("observation_interval_shorter_than_one_complete_window"),
            "receiver_reported_fixes_with_ellipsoid_height":self.valid_3d_fixes,
            "outcome_counts":self.outcome_counts,"bridge_sessions":self.bridge_sessions.len(),
            "source_interval_samples":self.source_intervals_ms.len(),
            "p95_source_epoch_interval_ms":p95(&mut self.source_intervals_ms),
            "p95_consumer_new_epoch_interval_ms":p95(&mut self.consumer_intervals_ms),
            "gga_transport_samples":self.gga_transport_ms[0].len(),
            "p95_gga_read_to_consumer_bounds_ms":p95_bounds(self.gga_transport_ms),
            "nav_sol_transport_samples":self.nav_sol_transport_ms[0].len(),
            "p95_nav_sol_read_to_consumer_bounds_ms":p95_bounds(self.nav_sol_transport_ms),
            "p95_dated_inputs_read_to_consumer_bounds_ms":p95_bounds(self.dated_inputs_transport_ms),
            "receiver_solution_completed_us":null,"p95_source_epoch_to_consumer_ms":null,
            "hardware_publication":null,
            "unavailable_reason":"no receiver solve timestamp or calibrated receiver-to-host clock alignment",
        })
    }
}

fn write_line(writer: &mut impl Write, row: &Value) -> io::Result<()> {
    serde_json::to_writer(&mut *writer, row)?;
    writer.write_all(b"\n")
}

fn request(agent: &ureq::Agent, url: &str) -> Result<BridgeSnapshot, Box<dyn std::error::Error>> {
    let response = agent.get(url).call()?;
    if response.status() != 200 {
        return Err("unexpected GNSS bridge HTTP status".into());
    }
    let mut bytes = Vec::new();
    response
        .into_reader()
        .take(RESPONSE_LIMIT + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > RESPONSE_LIMIT {
        return Err("GNSS bridge snapshot exceeds size limit".into());
    }
    Ok(serde_json::from_slice(&bytes)?)
}

pub(super) fn measure(port: u16, periods: u32, trace: &Path) -> io::Result<Value> {
    if port == 0 || periods == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "port and period count must be positive",
        ));
    }
    let periods = u64::from(periods);
    let mut output = BufWriter::new(
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(trace)?,
    );
    let agent = ureq::AgentBuilder::new()
        .try_proxy_from_env(false)
        .redirects(0)
        .timeout_connect(Duration::from_millis(150))
        .timeout(Duration::from_millis(180))
        .build();
    let url = format!("http://127.0.0.1:{port}/gnss");
    let clock = Instant::now();
    let start = SystemTime::now().duration_since(UNIX_EPOCH).ok();
    write_line(
        &mut output,
        &json!({
            "event":"start","schema":"leopnt.gnss-consumer/v1","source":url,
            "consumer_source":"starlink-attitude loopback HTTP acceptance consumer",
            "timing_scope":"gnss_serial_read_to_http_consumer","period_ms":PERIOD_US/1000,"period_count":periods,
            "consumer_clock":"host_monotonic_elapsed_us","host_start_unix_ns":start.map(|value| value.as_nanos().to_string()),
        }),
    )?;
    let mut audit = Audit::default();
    let mut period = 0;
    while period < periods {
        let scheduled = clock + Duration::from_micros(period * PERIOD_US);
        while let Some(wait) = scheduled
            .checked_duration_since(Instant::now())
            .filter(|wait| !wait.is_zero())
        {
            std::thread::sleep(wait);
        }
        let due = (super::tick(clock) / PERIOD_US).min(periods);
        while period < due {
            write_line(
                &mut output,
                &json!({"event":"poll","request_period":period,
                "outcome":audit.outcome("scheduler_skipped"),"request_started_us":null,"consumer_received_us":null}),
            )?;
            period += 1;
        }
        if period == periods {
            break;
        }
        let request_us = super::tick(clock);
        let response = request(&agent, &url);
        let finished_us = super::tick(clock);
        let mut row = match response {
            Ok(snapshot) => audit.consume(snapshot, request_us, finished_us, periods),
            Err(error) => {
                json!({"outcome":audit.outcome("bridge_request_failed"),"reason":error.to_string()})
            }
        };
        let received = row.get("bridge_snapshot_us").map(|_| finished_us);
        row["event"] = json!("poll");
        row["request_period"] = json!(period);
        row["request_started_us"] = json!(request_us);
        row["consumer_received_us"] = json!(received);
        write_line(&mut output, &row)?;
        period += 1;
    }
    let summary = audit.summary(periods, super::tick(clock));
    write_line(&mut output, &summary)?;
    output.flush()?;
    Ok(json!({"trace":trace,"summary":summary}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fix(utc: Option<&str>, gga_us: u64, zda_us: Option<u64>) -> Fix {
        Fix {
            status: "available".into(),
            utc: utc.map(str::to_owned),
            dimension: Some(3),
            ellipsoid_m: Some(12.0),
            receiver_position_quality: None,
            timing: FixTiming {
                gga: Some(SerialReceipt {
                    bridge_received_us: gga_us,
                }),
                nav_sol: None,
                gst: None,
                matched_zda: zda_us.map(|bridge_received_us| SerialReceipt { bridge_received_us }),
                matched_rmc: None,
                date_ready_bridge_us: zda_us,
                utc_status: if zda_us.is_some() {
                    "same_second_zda"
                } else {
                    "no_fresh_qualified_utc_date"
                }
                .into(),
            },
        }
    }

    fn snapshot(fix: Fix) -> BridgeSnapshot {
        BridgeSnapshot {
            session: "synthetic bridge".into(),
            bridge_snapshot_us: 302_000,
            fix: Some(fix),
            confirmed_fix: None,
        }
    }

    #[test]
    fn position_consumer_deduplicates_source_epochs_and_counts_actual_receipt_windows() {
        let mut audit = Audit::default();
        let mut pending = snapshot(fix(None, 301_000, None));
        pending.confirmed_fix = Some(fix(Some("2026-12-15T00:01:00.00Z"), 299_000, Some(301_000)));
        let first = audit.consume(pending, 199_900, 200_200, 8);
        assert_eq!(first["outcome"], "new_source_epoch");
        assert_eq!(first["fix_selection"], "confirmed_gga");
        assert_eq!(first["consumer_period"], 1);
        assert_eq!(
            first["gga_read_to_consumer_bounds_ms"],
            json!([2.999, 3.302])
        );
        assert_eq!(
            first["dated_inputs_read_to_consumer_bounds_ms"],
            json!([0.999, 1.302])
        );
        assert!(first["receiver_solution_completed_us"].is_null());

        let repeat = snapshot(fix(Some("2026-12-15T00:01:00Z"), 300_000, Some(301_000)));
        assert_eq!(
            audit.consume(repeat, 399_900, 400_200, 8)["outcome"],
            "duplicate_source_epoch"
        );
        let older = snapshot(fix(Some("2026-12-15T00:00:59.00Z"), 300_000, Some(301_000)));
        assert_eq!(
            audit.consume(older, 599_900, 600_200, 8)["outcome"],
            "older_source_epoch"
        );
        let undated = snapshot(fix(None, 300_000, None));
        let pending = audit.consume(undated, 799_900, 800_200, 8);
        assert_eq!(pending["outcome"], "no_dated_fix");
        assert!(pending["source_epoch_utc"].is_null());
        assert_eq!(pending["latest_gga_bridge_read_us"], 300_000);
        let next = snapshot(fix(Some("2026-12-15T00:01:01.00Z"), 300_000, Some(301_000)));
        assert_eq!(
            audit.consume(next, 999_900, 1_000_200, 8)["consumer_period"],
            5
        );
        let summary = audit.summary(8, 8 * PERIOD_US);
        assert_eq!(summary["periods_with_new_gga"], 2);
        assert_eq!(summary["longest_gap_without_new_gga_ms"], 600);
        assert_eq!(summary["p95_source_epoch_interval_ms"], 1_000.0);
        assert_eq!(summary["p95_consumer_new_epoch_interval_ms"], 800.0);
        assert!(summary["hardware_publication"].is_null());
    }

    #[test]
    fn transport_bounds_require_causal_bridge_timestamps() {
        assert_eq!(transport_bounds_us(200, 199, 110), None);
        assert_eq!(transport_bounds_us(100, 100, 24), Some([0, 26]));
        let summary = Audit::default().summary(4, 4 * PERIOD_US);
        assert_eq!(summary["longest_gap_without_new_gga_ms"], 800);
        assert!(summary["p95_gga_read_to_consumer_bounds_ms"].is_null());
    }
}
