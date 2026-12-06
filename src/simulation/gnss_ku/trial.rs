//! Static five-source experiment. The receiver reopens only the ADC recording.
use super::*;
use std::collections::{BTreeMap, BTreeSet};

const STEPS: usize = 50;
const CLEAR_SLOT_NS: u64 = 2_000_000;
const OVERLAP_SLOT_NS: u64 = 250_000;
const TRAVEL_GUARD_NS: u64 = 1_000_000;
const ZERO_SATELLITE_DRIFT: f64 = 0.0;

struct Launch {
    state: State,
    transmit_ns: u64,
    first_sample: u64,
    delay_fraction: f64,
    range_m: f64,
    range_rate_m_s: f64,
    waveform: code5_burst::DiagnosticBurst,
}

fn five_states(states: &[State], reference: [f64; 3]) -> Result<Vec<String>> {
    let ranges: Vec<_> = states
        .iter()
        .map(|s| {
            propagation::stationary_range(s.position, reference, true)
                .map(|(range, _)| RangeObservation {
                    satellite_m: s.position,
                    pseudorange_m: range,
                    sigma_m: DIAGNOSTIC_SIGMA_M,
                })
                .ok_or_else(|| invalid("missing rotating-earth reference range"))
        })
        .collect::<Result<_>>()?;
    if states.len() < 5 {
        return Err(invalid("fewer than five healthy broadcast states"));
    }
    let mut best: Option<([usize; 5], f64)> = None;
    for a in 0..states.len() - 4 {
        for b in a + 1..states.len() - 3 {
            for c in b + 1..states.len() - 2 {
                for d in c + 1..states.len() - 1 {
                    for e in d + 1..states.len() {
                        let indices = [a, b, c, d, e];
                        let distinct = indices.map(|i| states[i].id.as_bytes()[0]);
                        if distinct.iter().all(|s| *s == distinct[0]) {
                            continue;
                        }
                        let obs = indices.map(|i| ranges[i]);
                        let trial = refine_ranges(
                            &obs,
                            true,
                            [reference[0], reference[1], reference[2], 0.0],
                            None,
                            true,
                        );
                        if let RangeOutcome::Converged(fit) = trial.outcome {
                            let axis = fit.axes[0];
                            if best.map_or(true, |(_, current)| axis < current) {
                                best = Some((indices, axis));
                            }
                        }
                    }
                }
            }
        }
    }
    let (indices, _) =
        best.ok_or_else(|| invalid("no full-rank five-satellite GPS/BDS selection"))?;
    Ok(indices.iter().map(|&i| states[i].id.clone()).collect())
}

/// A browser transmitter owns the ephemerides and virtual reference point.
pub struct LiveTransmitter {
    plan: gnss_broadcast::Plan,
    anchor: u64,
    templates: Vec<Template>,
    ids: Vec<String>,
    nominal_arrival_ns: u64,
    options: LiveOptions,
}

#[derive(Clone, Copy, Deserialize)]
struct AntennaState {
    position_ecef_m: [f64; 3],
    velocity_ecef_m_s: [f64; 3],
}

impl AntennaState {
    fn at(self, elapsed_s: f64) -> [f64; 3] {
        std::array::from_fn(|axis| {
            self.position_ecef_m[axis] + elapsed_s * self.velocity_ecef_m_s[axis]
        })
    }

    fn valid(self) -> bool {
        gnss_broadcast::checked_ecef(self.position_ecef_m)
            && super::super::numerics::norm(self.velocity_ecef_m_s) <= 15.0
    }
}

#[derive(Deserialize)]
#[serde(default)]
struct LiveOptions {
    periods: usize,
    antenna: Vec<AntennaState>,
    doppler: bool,
    noise_sigma_adc: f64,
    drop_one_link: bool,
    clock: VirtualClock,
}

#[derive(Deserialize)]
#[serde(default)]
struct VirtualClock {
    bias_ns: i64,
    drift_ns_per_s: f64,
}

impl Default for VirtualClock {
    fn default() -> Self {
        Self {
            bias_ns: CLOCK_BIAS_NS as i64,
            drift_ns_per_s: 0.0,
        }
    }
}

impl VirtualClock {
    fn bias_at(&self, period: usize) -> Option<i64> {
        let elapsed_s = period as f64 * PERIOD_NS as f64 / 1e9;
        let shift = (elapsed_s * self.drift_ns_per_s).round();
        (shift.is_finite() && shift >= i64::MIN as f64 && shift < i64::MAX as f64)
            .then(|| self.bias_ns.checked_add(shift as i64))
            .flatten()
    }
}

impl Default for LiveOptions {
    fn default() -> Self {
        Self {
            periods: STEPS,
            antenna: Vec::new(),
            doppler: false,
            noise_sigma_adc: 0.0,
            drop_one_link: false,
            clock: VirtualClock::default(),
        }
    }
}

#[derive(Deserialize)]
struct LiveSetup {
    setup: gnss_broadcast::Setup,
    templates: Templates,
    #[serde(default)]
    options: LiveOptions,
}

impl LiveTransmitter {
    pub fn prepare(input: &[u8]) -> Result<Self> {
        let request: LiveSetup =
            serde_json::from_slice(input).map_err(|error| invalid(error.to_string()))?;
        let options = request.options;
        if !matches!(options.periods, 50 | 300 | 3000)
            || !options.noise_sigma_adc.is_finite()
            || !(0.0..=1000.0).contains(&options.noise_sigma_adc)
            || (!options.antenna.is_empty()
                && (options.antenna.len() != options.periods
                    || options.antenna.iter().any(|state| !state.valid())))
        {
            return Err(invalid(
                "invalid diagnostic Ku duration, antenna motion, or channel",
            ));
        }
        let plan = gnss_broadcast::prepare(request.setup).map_err(invalid)?;
        let anchor = gps_ns(&plan.utc)?;
        if anchor % TICK_NS != 0 {
            return Err(invalid("reference UTC is off the virtual ADC sample grid"));
        }
        if [0, options.periods - 1].iter().any(|&period| {
            options
                .clock
                .bias_at(period)
                .and_then(|bias| anchor.checked_add_signed(bias))
                .is_none()
        }) {
            return Err(invalid(
                "virtual clock bias or drift is outside the supported time range",
            ));
        }
        let templates = Template::from_snapshot(request.templates)?;
        if templates.len() < 5 {
            return Err(invalid("five verified Ku templates are required"));
        }
        let (ids, nominal_arrival_ns) =
            select_schedule(&plan.transmit_states(0.0), plan.origin_ecef_m)?;
        Ok(Self {
            plan,
            anchor,
            templates,
            ids,
            nominal_arrival_ns,
            options,
        })
    }

    pub fn metadata(&self) -> Value {
        json!({
            "diagnostic":true, "utc":self.plan.utc, "satellites":self.ids,
            "periods":self.options.periods, "period_ms":PERIOD_NS / 1_000_000,
            "doppler":self.options.doppler, "noise_sigma_adc":self.options.noise_sigma_adc,
            "drop_one_link":self.options.drop_one_link,
            "sample_rate_hz":FS, "carrier_hz":CARRIER_HZ,
            "clock_bias_ns":self.options.clock.bias_ns,
            "clock_drift_ns_per_s":self.options.clock.drift_ns_per_s,
            "clock_model":"diagnostic_per_window_clock_with_nominal_sample_rate",
            "virtual_reference_ecef_m":self.plan.origin_ecef_m,
        })
    }

    pub fn generate(&self, step: usize) -> Result<(Vec<u8>, Value)> {
        if step >= self.options.periods {
            return Err(invalid("Ku period lies outside the trial"));
        }
        let motion = self.options.antenna.get(step).copied();
        let loss_start = self.options.periods / 2;
        let missed_link = (self.options.drop_one_link
            && (loss_start..loss_start + 5).contains(&step))
        .then(|| self.ids[0].as_str());
        let states = |elapsed| self.plan.transmit_states(elapsed);
        let scenario = Scenario {
            states: &states,
            reference: self.plan.origin_ecef_m,
            anchor: self.anchor,
            templates: &self.templates,
            ids: &self.ids,
            nominal_arrival_ns: self.nominal_arrival_ns,
            motion,
            missed_link,
        };
        let launches = scenario.launches(step, CLEAR_SLOT_NS, self.options.doppler)?;
        let (first, iq) = signal_with_noise(
            &launches.iter().collect::<Vec<_>>(),
            self.options.noise_sigma_adc,
            step as u64,
        )?;
        let midpoint_s = (self.nominal_arrival_ns + 2 * CLEAR_SLOT_NS) as f64 / 1e9;
        let reference = motion.map_or(scenario.reference, |motion| motion.at(midpoint_s));
        let bias_ns = self
            .options
            .clock
            .bias_at(step)
            .ok_or_else(|| invalid("invalid virtual clock bias"))?;
        let clock = self
            .anchor
            .checked_add_signed(bias_ns)
            .ok_or_else(|| invalid("invalid virtual ADC time"))?;
        let ideal: Vec<_> = launches
            .iter()
            .map(|l| RangeObservation {
                satellite_m: l.state.position,
                pseudorange_m: l.range_m + C * bias_ns as f64 / 1e9,
                sigma_m: DIAGNOSTIC_SIGMA_M,
            })
            .collect();
        let ideal_solution = earth_fit(&ideal);
        Ok((
            iq,
            json!({
                "first_sample":first, "clock_gps_ns":clock.to_string(), "expected_clock_bias_ns":bias_ns,
                "truth":truth(step, &launches), "receiver_reference_ecef_m":reference,
                "antenna_velocity_ecef_m_s":motion.map(|state| state.velocity_ecef_m_s),
                "drop_gnss_prn":missed_link, "ideal_solution":ideal_solution,
            }),
        ))
    }
}

fn select_schedule(states: &[State], reference: [f64; 3]) -> Result<(Vec<String>, u64)> {
    let ids = five_states(states, reference)?;
    let nominal_arrival_ns = (states
        .iter()
        .filter(|s| ids.contains(&s.id))
        .filter_map(|s| {
            propagation::stationary_range(s.position, reference, true).map(|(r, _)| r / C * 1e9)
        })
        .fold(0.0_f64, f64::max)
        .ceil() as u64
        + TRAVEL_GUARD_NS)
        .div_ceil(TICK_NS)
        * TICK_NS;
    Ok((ids, nominal_arrival_ns))
}

struct Scenario<'a> {
    states: StateProvider<'a>,
    reference: [f64; 3],
    anchor: u64,
    templates: &'a [Template],
    ids: &'a [String],
    nominal_arrival_ns: u64,
    motion: Option<AntennaState>,
    missed_link: Option<&'a str>,
}

impl Scenario<'_> {
    fn launches(&self, step: usize, slot_ns: u64, with_doppler: bool) -> Result<Vec<Launch>> {
        let elapsed = step as u64 * PERIOD_NS;
        let nominal = (self.states)(elapsed as f64 / 1e9);
        self.ids
            .iter()
            .zip(self.templates)
            .enumerate()
            .filter(|(_, (id, _))| self.missed_link != Some(id.as_str()))
            .map(|(index, (id, template))| {
                let approximate = nominal
                    .iter()
                    .find(|s| s.id == *id)
                    .ok_or_else(|| invalid(format!("{id} has no valid state at planned window")))?;
                let nominal_position = self.motion.map_or(self.reference, |motion| {
                    motion.at((self.nominal_arrival_ns + index as u64 * slot_ns) as f64 / 1e9)
                });
                let (nominal_range, _) =
                    propagation::stationary_range(approximate.position, nominal_position, true)
                        .ok_or_else(|| invalid("unavailable nominal path"))?;
                // Fix the laboratory slots in receive time at the emitter only.
                // The decoder sees the absolute ADC indices and transmitted bytes.
                let slot = self.nominal_arrival_ns + index as u64 * slot_ns;
                let advance = ((slot as f64 - nominal_range / C * 1e9) / TICK_NS as f64).round();
                if !(0.0..(PERIOD_NS / TICK_NS) as f64).contains(&advance) {
                    return Err(invalid("diagnostic emission falls outside its period"));
                }
                let emission_elapsed = elapsed + advance as u64 * TICK_NS;
                let transmit_ns = self.anchor + emission_elapsed;
                let state = (self.states)(emission_elapsed as f64 / 1e9)
                    .into_iter()
                    .find(|x| x.id == *id)
                    .ok_or_else(|| {
                        invalid("no valid broadcast state for actual virtual transmission")
                    })?;
                let (range_m, receiver_pos, receiver_vel) = if let Some(motion) = self.motion {
                    moving_path(state.position, motion, advance * TICK_NS as f64 / 1e9)?
                } else {
                    let range = propagation::stationary_range(state.position, self.reference, true)
                        .ok_or_else(|| invalid("unavailable emitted path"))?
                        .0;
                    (range, self.reference, [0.0; 3])
                };
                let transit = range_m / C;
                let tick = transit * FS as f64;
                let delay_fraction = tick.fract();
                let first_sample = emission_elapsed / TICK_NS + tick.floor() as u64;
                let range_rate_m_s = if with_doppler {
                    propagation::range_rate(
                        propagation::rotate_to_receive(state.position, transit),
                        receiver_pos,
                        range_m,
                        transit,
                        state.velocity,
                        receiver_vel,
                    )
                    .ok_or_else(|| invalid("range rate unavailable"))?
                } else {
                    ZERO_SATELLITE_DRIFT
                };
                let waveform =
                    template.render(&state, transmit_ns, range_rate_m_s, delay_fraction)?;
                if waveform.samples.len() == FRAME_SUPPORT {
                    return Err(invalid(
                        "verified allocation reached the diagnostic frame support limit",
                    ));
                }
                Ok(Launch {
                    state,
                    transmit_ns,
                    first_sample,
                    delay_fraction,
                    range_m,
                    range_rate_m_s,
                    waveform,
                })
            })
            .collect()
    }
}

fn moving_path(
    satellite: [f64; 3],
    motion: AntennaState,
    emission_s: f64,
) -> Result<(f64, [f64; 3], [f64; 3])> {
    let mut transit = propagation::light_step(satellite, motion.at(emission_s), 0.0)[3] / C;
    for _ in 0..12 {
        let receiver = motion.at(emission_s + transit);
        let distance = propagation::light_step(satellite, receiver, transit)[3];
        if (distance - C * transit).abs() <= 1e-7 {
            return Ok((distance, receiver, motion.velocity_ecef_m_s));
        }
        transit = distance / C;
    }
    Err(invalid("moving Ku light time did not converge"))
}

fn signal(launches: &[&Launch]) -> Result<(u64, Vec<u8>)> {
    signal_with_noise(launches, 0.0, 0)
}

fn signal_with_noise(launches: &[&Launch], sigma_adc: f64, seed: u64) -> Result<(u64, Vec<u8>)> {
    let first = launches
        .iter()
        .map(|l| l.first_sample)
        .min()
        .ok_or_else(|| invalid("empty virtual window"))?
        .saturating_sub(CONTEXT);
    let end = launches
        .iter()
        .map(|l| l.first_sample + l.waveform.samples.len() as u64)
        .max()
        .ok_or_else(|| invalid("empty virtual window"))?
        + CONTEXT;
    let mut port = PortMixer::default();
    port.reset((end - first) as usize).map_err(invalid)?;
    for &l in launches {
        accumulate(
            &mut port,
            &l.waveform,
            (l.first_sample - first) as usize,
            l.range_m,
            l.range_rate_m_s,
            l.delay_fraction,
        )?;
    }
    let mut iq = Vec::new();
    port.finish_with_noise(&mut iq, sigma_adc, seed)
        .map_err(invalid)?;
    if iq
        .chunks_exact(2)
        .any(|p| matches!(i16::from_le_bytes([p[0], p[1]]), i16::MIN | i16::MAX))
    {
        return Err(invalid("diagnostic ADC clipped"));
    }
    Ok((first, iq))
}

fn truth(step: usize, launches: &[Launch]) -> Value {
    json!({
        "period": step, "provenance":"broadcast_ephemeris_and_diagnostic_propagation",
        "source_receipts": launches.iter().map(|l| json!({
            "gnss_prn": l.state.id, "fleet_number":l.waveform.record.fleet_number,
            "allocation_sha256":l.waveform.allocation_sha256,
            "transmit_gps_ns":l.transmit_ns.to_string(), "satellite_ecef_m":l.state.position,
            "satellite_velocity_ecef_m_s":l.state.velocity, "geometric_range_m":l.range_m,
            "modeled_rate_m_s": l.range_rate_m_s,
            "expected_receive_sample":l.first_sample, "expected_fraction":l.delay_fraction,
        })).collect::<Vec<_>>()
    })
}

fn log_line(file: &mut impl Write, value: &Value) -> Result<()> {
    serde_json::to_writer(&mut *file, value).map_err(|e| invalid(e.to_string()))?;
    writeln!(file)?;
    Ok(())
}

fn earth_fit(ranges: &[RangeObservation]) -> Value {
    let seeds = range_candidates(ranges, true).unwrap_or_default();
    let mut solutions: Vec<_> = Vec::new();
    let mut geometry_only = None;
    if seeds.is_empty() && !ranges.is_empty() {
        // Report linearized rank at a neutral Earth-surface point, without
        // publishing that point or using the simulation reference.
        geometry_only = refine_ranges(
            ranges,
            true,
            [crate::geodesy::WGS84_A, 0.0, 0.0, 0.0],
            None,
            false,
        )
        .geometry;
    }
    let mut rank = geometry_only.as_ref().map_or(0, |geometry| geometry.rank);
    for seed in seeds {
        let trial = refine_ranges(ranges, true, seed, None, true);
        rank = rank.max(trial.geometry.as_ref().map_or(0, |g| g.rank));
        if let (Some(geometry), RangeOutcome::Converged(fit)) = (trial.geometry, trial.outcome) {
            let height = ecef_to_geodetic(fit.point_m).height_m;
            if (-1000.0..=10_000.0).contains(&height)
                && geometry.rank == 4
                && geometry
                    .condition_number
                    .is_some_and(|condition| condition <= 1e4)
                && fit.normalized_residuals.iter().all(|r| r.abs() <= 6.0)
            {
                solutions.push((geometry, fit));
            }
        }
    }
    if solutions.len() == 1 {
        let (geometry, fit) = solutions.remove(0);
        return json!({
            "status":"available","rank": geometry.rank, "provenance":"derived",
            "identifiable_2d":true,"missing_inputs":[],"reason":"unique ground-compatible four-state range solution",
            "position_ecef_m":fit.point_m,"clock_bias_m":fit.clock_bias_m,
            "clock_provenance":"fitted_nuisance","condition_number":geometry.condition_number,
            "uncertainty":{"axes": fit.axes}, "normalized_residuals":fit.normalized_residuals,
        });
    }
    json!({"status":"underdetermined","rank":rank,"position_ecef_m":null,"clock_bias_m":null,
        "provenance":"unavailable","identifiable_2d":false,"uncertainty":{"axes":[],
           "linearized_geometry":geometry_only},
        "missing_inputs":["unique_full_rank_range_solution"],
        "reason":if solutions.is_empty() {"no acceptable ground-compatible range solution"}
            else {"multiple ground-compatible range solutions"}})
}

#[derive(Deserialize)]
struct Metadata {
    global: Clock,
    captures: Vec<Span>,
}

#[derive(Deserialize)]
struct Clock {
    #[serde(rename = "core:sha512")]
    sha512: String,
    #[serde(rename = "leopnt:virtual_adc_gps_origin_ns")]
    gps_origin: String,
}

#[derive(Deserialize)]
struct Span {
    #[serde(rename = "core:sample_start")]
    storage_start: u64,
    #[serde(rename = "core:global_index")]
    first: u64,
}

pub(super) fn receive_only(input: &Path, output: &Path) -> Result<()> {
    let (frames, _) = replay(input, false)?;
    let file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(output)?;
    let mut log = BufWriter::new(file);
    for frame in &frames {
        log_line(&mut log, frame)?;
    }
    log.flush()?;
    let fixes = frames
        .iter()
        .filter(|frame| frame["solution"]["status"] == "available")
        .count();
    println!(
        "{}",
        json!({"verified_windows":frames.len(),"unique_fixes":fixes})
    );
    Ok(())
}

fn from_observation(row: &Value) -> Result<RangeObservation> {
    Ok(RangeObservation {
        satellite_m: serde_json::from_value(row["satellite_ecef_m"].clone())
            .map_err(|e| invalid(e.to_string()))?,
        pseudorange_m: row["pseudorange_m"]
            .as_f64()
            .ok_or_else(|| invalid("receiver row lacks pseudorange"))?,
        sigma_m: row["sigma_m"]
            .as_f64()
            .ok_or_else(|| invalid("receiver row lacks diagnostic sigma"))?,
    })
}

/// Decode and solve one window using only digitized samples and the ADC time base.
pub fn receive_window(iq: &[u8], first: u64, gps: u64) -> Result<Value> {
    receive_window_inner(iq, first, gps, false)
}

fn receive_window_inner(iq: &[u8], first: u64, gps: u64, count_only: bool) -> Result<Value> {
    let report = decode_trial_adc(iq, first, Some(gps), DIAGNOSTIC_SIGMA_M, 1.0, true, true)?;
    let mut by_fleet = BTreeMap::new();
    let mut duplicates = BTreeSet::new();
    for row in observations(&report) {
        let id = row["fleet_number"]
            .as_u64()
            .ok_or_else(|| invalid("missing decoded fleet"))?;
        if by_fleet.insert(id, from_observation(row)?).is_some() {
            duplicates.insert(id);
        }
    }
    let ranges: Vec<_> = by_fleet
        .into_iter()
        .filter_map(|(id, range)| (!duplicates.contains(&id)).then_some(range))
        .collect();
    let fit = if count_only {
        Value::Null
    } else {
        earth_fit(&ranges)
    };
    Ok(json!({"receiver":report,"solution":fit,"valid_range_count":ranges.len()}))
}

// Deliberately accepts no access to broadcast ephemeris, launch ledger or reference position.
fn replay(adc: &Path, count_only: bool) -> Result<(Vec<Value>, Value)> {
    let meta: Metadata = read_json(&adc.with_extension("sigmf-meta"))?;
    let gps = meta
        .global
        .gps_origin
        .parse()
        .map_err(|_| invalid("invalid virtual ADC clock"))?;
    let mut file = File::open(adc.with_extension("sigmf-data"))?;
    let size = file.metadata()?.len();
    if size == 0 || size % 4 != 0 || meta.captures.first().map(|s| s.storage_start) != Some(0) {
        return Err(invalid("invalid packed ADC recording"));
    }
    let mut hash = Sha512::new();
    let mut frames = Vec::new();
    let mut no_clock = Value::Null;
    for (step, span) in meta.captures.iter().enumerate() {
        let end = meta
            .captures
            .get(step + 1)
            .map_or(size / 4, |next| next.storage_start);
        if !(span.storage_start + 1..=size / 4).contains(&end) {
            return Err(invalid("nonmonotonic capture indices"));
        }
        file.seek(SeekFrom::Start(span.storage_start * 4))?;
        let mut bytes = vec![0; (end - span.storage_start) as usize * 4];
        file.read_exact(&mut bytes)?;
        hash.update(&bytes);
        let start = std::time::Instant::now();
        let mut result = receive_window_inner(&bytes, span.first, gps, count_only)?;
        let report = &result["receiver"];
        let valid_ranges = &result["valid_range_count"];
        let fit = &result["solution"];
        let runtime_ms = start.elapsed().as_secs_f64() * 1000.0;
        if step == 0 && !count_only {
            let untimed = decode_trial_adc(
                &bytes,
                span.first,
                None,
                DIAGNOSTIC_SIGMA_M,
                1.0,
                true,
                true,
            )?;
            if untimed["verified_packets"] != report["verified_packets"]
                || !observations(&untimed).is_empty()
            {
                return Err(invalid(
                    "unclocked replay must preserve frames and withhold ranges",
                ));
            }
            no_clock = json!({
                "receiver":untimed,
                "solution":earth_fit(&[]),
                "status":"adc_clock_unavailable",
            });
        }
        eprintln!(
            "{} window {:02}: {} verified, {} ranges, {}, {:.1} ms",
            adc.file_name().unwrap_or_default().to_string_lossy(),
            step + 1,
            report["verified_packets"],
            valid_ranges,
            fit["status"],
            runtime_ms
        );
        result["period"] = json!(step);
        result["desktop_compute_ms"] = json!(runtime_ms);
        frames.push(result);
    }
    if format!("{:x}", hash.finalize()) != meta.global.sha512 {
        return Err(invalid("ADC recording checksum mismatch"));
    }
    Ok((frames, no_clock))
}

fn score_window(rx: &Value, tx: &Value, reference: [f64; 3]) -> Result<Value> {
    let sent = tx["source_receipts"]
        .as_array()
        .ok_or_else(|| invalid("missing transmission receipts"))?;
    let ideal: Vec<_> = sent
        .iter()
        .map(|entry| {
            Ok(RangeObservation {
                satellite_m: serde_json::from_value(entry["satellite_ecef_m"].clone())
                    .map_err(|e| invalid(e.to_string()))?,
                pseudorange_m: entry["geometric_range_m"]
                    .as_f64()
                    .ok_or_else(|| invalid("missing geometric range"))?
                    + C * CLOCK_BIAS_NS as f64 * 1e-9,
                sigma_m: DIAGNOSTIC_SIGMA_M,
            })
        })
        .collect::<Result<_>>()?;
    let score_position = |fit: &Value| {
        let position: Option<[f64; 3]> =
            serde_json::from_value(fit["position_ecef_m"].clone()).ok()?;
        let enu = local_enu(reference, position?);
        Some(json!({"spatial_m":enu.range_m,"height_m":enu.up_m,"horizontal_m":enu.horizontal_m}))
    };
    let perfect = earth_fit(&ideal);
    let entries: Vec<_> = observations(&rx["receiver"]).into_iter().map(|row| {
        let expected = sent.iter().find(|r| r["allocation_sha256"] == row["allocation_sha256"]);
        let matched = expected.is_some_and(|r|
            r["satellite_ecef_m"] == row["satellite_ecef_m"] && r["transmit_gps_ns"] == row["state_gps_ns"]);
        let error = expected.and_then(|r| {
            if !matched { return None; }
            let ticks = (row["receive_sample"].as_u64()? as i64 - r["expected_receive_sample"].as_u64()? as i64) as f64
                + row["receive_sample_fraction"].as_f64()? - r["expected_fraction"].as_f64()?;
            Some(ticks * TICK_NS as f64)
        });
        json!({"fleet_number":row["fleet_number"],"fields_match":matched,"arrival_error_ns":error})
    }).collect();
    Ok(json!({"period":rx["period"],"ideal_solution":perfect,
        "ideal_error":score_position(&perfect),"receiver_error":score_position(&rx["solution"]),
        "arrival_checks":entries,"provenance":"virtual_truth_scoring"}))
}

fn rmse(values: &[f64]) -> Option<f64> {
    (!values.is_empty())
        .then(|| (values.iter().map(|v| v * v).sum::<f64>() / values.len() as f64).sqrt())
}

fn fixed_quantile(values: &[f64], fraction: f64) -> Option<f64> {
    let mut sorted = values.to_vec();
    sorted.sort_unstable_by(f64::total_cmp);
    (!sorted.is_empty()).then(|| sorted[(fraction * sorted.len() as f64).ceil() as usize - 1])
}

pub(super) fn execute(
    states: StateProvider<'_>,
    templates: &[Template],
    anchor: u64,
    reference: [f64; 3],
    out: &Path,
    source_digests: &Value,
) -> Result<()> {
    let calibration: Value = read_json(&out.join("single-check.json"))?;
    if calibration["status"] != "passed" || calibration["source_digests"] != *source_digests {
        return Err(invalid(
            "single-star diagnostics must meet the timing gate first",
        ));
    }
    write_json(
        &out.join("summary.json"),
        &json!({"diagnostic":true,"status":"running"}),
    )?;
    let at_start = states(0.0);
    let (ids, nominal_arrival_ns) = select_schedule(&at_start, reference)?;
    let scenario = Scenario {
        states,
        reference,
        anchor,
        templates,
        ids: &ids,
        nominal_arrival_ns,
        motion: None,
        missed_link: None,
    };
    write_json(
        &out.join("scenario.json"),
        &json!({
            "diagnostic":true,"source":"local GPS/BDS RINEX broadcast ephemeris",
        "source_digests":source_digests,
            "chosen_satellites":scenario.ids, "virtual_receiver_reference_ecef_m":scenario.reference,
            "carrier_hz":CARRIER_HZ,"carrier_provenance":"diagnostic_configuration",
            "sample_rate_hz":FS,"period_ns":PERIOD_NS,"clock_bias_ns":CLOCK_BIAS_NS,
            "clock_bias_input_provenance":"controlled_diagnostic_input",
            "clear_arrival_slot_spacing_ns":CLEAR_SLOT_NS,"overlap_arrival_slot_spacing_ns":OVERLAP_SLOT_NS,
            "estimated_positions_are_static_ground_solutions":true,
        }),
    )?;
    let clock = anchor + CLOCK_BIAS_NS;
    let mut mixed = Capture::create(out, "mixed-five-satellites", clock)?;
    let mut one = Capture::create(out, "five-isolated-epoch0", clock)?;
    let mut sent = Vec::new();
    let mut sent_file = BufWriter::new(File::create(out.join("transmitter.jsonl"))?);
    for step in 0..STEPS {
        let launches = scenario.launches(step, CLEAR_SLOT_NS, false)?;
        if step == 0 {
            let mut sorted: Vec<_> = launches.iter().collect();
            sorted.sort_by_key(|launch| launch.first_sample);
            for channel in sorted {
                let (first, bytes) = signal(&[channel])?;
                one.write(first, &bytes)?;
            }
        }
        let (first, iq) = signal(&launches.iter().collect::<Vec<_>>())?;
        mixed.write(first, &iq)?;
        let row = truth(step, &launches);
        log_line(&mut sent_file, &row)?;
        sent.push(row);
        if (step + 1) % 10 == 0 {
            eprintln!("generated {}/{} mixed windows", step + 1, STEPS);
        }
    }
    mixed.finish()?;
    one.finish()?;
    sent_file.flush()?;
    let (rx, with_clock_removed) = replay(&out.join("mixed-five-satellites"), false)?;
    let (single, _) = replay(&out.join("five-isolated-epoch0"), true)?;

    let mut rx_file = BufWriter::new(File::create(out.join("receiver.jsonl"))?);
    let mut score_file = BufWriter::new(File::create(out.join("comparison.jsonl"))?);
    let mut errors = Vec::new();
    let mut heights = Vec::new();
    let mut ideal_errors = Vec::new();
    let mut arrival_errors = Vec::new();
    let mut exact_fields = 0;
    let mut checked_fields = 0;
    let mut time_ms = Vec::new();
    for (received, expected) in rx.iter().zip(&sent) {
        let result = score_window(received, expected, reference)?;
        if let Some(v) = result["receiver_error"]["spatial_m"].as_f64() {
            errors.push(v);
        }
        if let Some(v) = result["receiver_error"]["height_m"].as_f64() {
            heights.push(v.abs());
        }
        if let Some(v) = result["ideal_error"]["spatial_m"].as_f64() {
            ideal_errors.push(v);
        }
        if let Some(v) = received["desktop_compute_ms"].as_f64() {
            time_ms.push(v);
        }
        for row in result["arrival_checks"].as_array().into_iter().flatten() {
            checked_fields += 1;
            if row["fields_match"] == true {
                exact_fields += 1;
            }
            if let Some(v) = row["arrival_error_ns"].as_f64() {
                arrival_errors.push(v.abs());
            }
        }
        log_line(&mut rx_file, received)?;
        log_line(&mut score_file, &result)?;
    }
    rx_file.flush()?;
    score_file.flush()?;
    let single_checks: Vec<_> = single
        .iter()
        .map(|frame| score_window(frame, &sent[0], reference))
        .collect::<Result<_>>()?;
    write_json(
        &out.join("isolated-epoch0.json"),
        &json!({"receiver":single,"comparison":single_checks}),
    )?;
    write_json(&out.join("no-adc-clock.json"), &with_clock_removed)?;
    // Preserve the primary acceptance result even when the deliberately
    // overlapping case is underdetermined.
    let mut extras = Vec::new();
    for (name, slot, doppler) in [
        ("overlap-epoch25", OVERLAP_SLOT_NS, false),
        ("doppler-epoch25", CLEAR_SLOT_NS, true),
    ] {
        let launches = scenario.launches(25, slot, doppler)?;
        let (first, iq) = signal(&launches.iter().collect::<Vec<_>>())?;
        let mut capture = Capture::create(out, name, clock)?;
        capture.write(first, &iq)?;
        capture.finish()?;
        let expected = truth(25, &launches);
        let (receive, _) = replay(&out.join(name), false)?;
        let mut comparison = score_window(&receive[0], &expected, reference)?;
        comparison["period"] = json!(25);
        extras.push(
            json!({"case":name,"launches":expected,"receiver":receive,"comparison":comparison}),
        );
    }
    write_json(&out.join("stress-epoch25.json"), &json!(extras))?;
    let summary = json!({
        "diagnostic":true, "status":"completed", "planned_periods":STEPS, "cadence_hz":5,
        "ideal_unique_fixes":ideal_errors.len(),"ideal_3d_rmse_m":rmse(&ideal_errors),
        "mixed_unique_fixes":errors.len(),"mixed_3d_rmse_m":rmse(&errors),
        "mixed_3d_p95_m":fixed_quantile(&errors,0.95), "mixed_height_p95_m":fixed_quantile(&heights,0.95),
        "mixed_capture_decoded_fields_matched":exact_fields,"mixed_capture_fields_checked":checked_fields,
        "mixed_arrival_abs_p95_ns":fixed_quantile(&arrival_errors,0.95),
        "mixed_desktop_compute_p95_ms":fixed_quantile(&time_ms,0.95),
        "isolated_epoch0_decoded_frames":single.iter().filter(|frame|frame["valid_range_count"]==1).count(),
        "no_adc_clock_ranges":observations(&with_clock_removed["receiver"]).len(),
        "no_adc_clock_verified_frames":with_clock_removed["receiver"]["verified_packets"],
        "error_provenance":"position compared to virtual reference phase centre",
    });
    write_json(&out.join("summary.json"), &summary)?;
    println!("{}", summary);
    Ok(())
}
