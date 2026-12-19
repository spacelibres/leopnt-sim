//! GNSS-orbit / Ku ADC experiment with separate transmitter and receiver inputs.
mod reference;
mod trial;

pub use trial::{receive_window, LiveTransmitter};

use super::{code5_burst, gnss_broadcast, port_mixer::PortMixer, propagation};
use crate::{
    code5::VerifiedAllocation,
    complex::Complex64,
    doppler::SPEED_OF_LIGHT_M_S as C,
    ephemeris::ocm::Epoch,
    fft::Fft,
    geodesy::{ecef_to_geodetic, geodetic_to_ecef, local_enu, Geodetic},
    iq::{self, sigmf::decode_trial_adc},
    navigation::{range_candidates, refine_ranges, RangeObservation, RangeOutcome},
    Error, Result,
};
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha512};
use std::{
    f64::consts::TAU,
    fs::{self, File},
    io::{BufWriter, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

const FS: u64 = iq::SAMPLE_RATE_HZ as u64;
const TICK_NS: u64 = 1_000_000_000 / FS;
const PERIOD_NS: u64 = 200_000_000;
const FRAME_SUPPORT: usize = 400_000;
const CONTEXT: u64 = FS / 1_000;
const CARRIER_HZ: f64 = 11_700_000_000.0;
const CALIBRATION_LIMIT_NS: f64 = 1.0;
const CLOCK_BIAS_NS: u64 = 80;
const DIAGNOSTIC_SIGMA_M: f64 = C * 1e-9;

fn invalid(reason: impl Into<String>) -> Error {
    Error::InvalidArgument {
        message: reason.into(),
    }
}

fn read_json<T: DeserializeOwned>(path: &Path) -> Result<T> {
    let bytes = fs::read(path)?;
    serde_json::from_slice(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes))
        .map_err(|e| invalid(format!("{}: {e}", path.display())))
}

fn write_json(path: &Path, value: &Value) -> Result<()> {
    let mut out = BufWriter::new(File::create(path)?);
    serde_json::to_writer_pretty(&mut out, value).map_err(|e| invalid(e.to_string()))?;
    writeln!(out)?;
    out.flush()?;
    Ok(())
}

#[derive(Deserialize)]
struct Observed {
    fix: Fix,
    satellites: Vec<Value>,
}

#[derive(Deserialize)]
struct Fix {
    utc: String,
    longitude_deg: f64,
    latitude_deg: f64,
    ellipsoid_m: f64,
}

#[derive(Deserialize)]
struct Templates {
    snapshots: Vec<Snapshot>,
}

#[derive(Deserialize)]
struct Snapshot {
    channels: Vec<Channel>,
}

#[derive(Deserialize)]
struct Channel {
    allocation: Words,
}

#[derive(Deserialize)]
struct Words {
    h1_hex: String,
    codewords_hex: Vec<String>,
}

struct Template {
    words: Words,
    original: VerifiedAllocation,
    utc: String,
}

/// Earth-fixed laboratory transmitter state in metres and metres per second.
/// A provider supplies these states at seconds relative to the trial epoch.
pub(super) struct State {
    pub id: String,
    pub position: [f64; 3],
    pub velocity: [f64; 3],
}
type StateProvider<'a> = &'a dyn Fn(f64) -> Vec<State>;

fn gps_ns(utc: &str) -> Result<u64> {
    let (_, tai) = Epoch::parse_with_tai(utc, 0)?;
    let tai = tai.ok_or_else(|| invalid("UTC outside bundled time coverage"))?;
    let seconds = u64::try_from(tai.sec() - stkcraft_time::convert::gps_to_tai(0.0).sec())
        .map_err(|_| invalid("UTC before GPS start"))?;
    Ok(seconds * 1_000_000_000 + u64::from(tai.nanos()))
}

fn utc_at(ns: u64) -> Result<String> {
    let seconds = u32::try_from(ns / 1_000_000_000)
        .map_err(|_| invalid("time outside Code 5 seconds field"))?;
    crate::gps::calibrate(seconds, (ns % 1_000_000_000) as u32)
        .map(|time| time.utc_string)
        .map_err(invalid)
}

impl Template {
    fn read(path: &Path) -> Result<Vec<Self>> {
        Self::from_snapshot(read_json(path)?)
    }

    fn from_snapshot(raw: Templates) -> Result<Vec<Self>> {
        raw.snapshots
            .into_iter()
            .next()
            .ok_or_else(|| invalid("missing verified template snapshot"))?
            .channels
            .into_iter()
            .map(|channel| {
                let original = VerifiedAllocation::parse(
                    &channel.allocation.h1_hex,
                    &channel.allocation.codewords_hex,
                )?;
                let time = &original.record.gps;
                let utc = crate::gps::calibrate(time.seconds, time.nanoseconds)
                    .map_err(invalid)?
                    .utc_string;
                Ok(Self {
                    words: channel.allocation,
                    original,
                    utc,
                })
            })
            .collect()
    }

    fn render(
        &self,
        state: &State,
        transmit_ns: u64,
        rate: f64,
        fraction: f64,
    ) -> Result<code5_burst::DiagnosticBurst> {
        let format = |e: serde_json::Error| invalid(e.to_string());
        let emission = serde_json::from_value(json!({
            "source_utc": self.utc,
            "source_position_ecef_m": self.original.record.orbital_state.position,
            "source_velocity_ecef_m_s": self.original.record.orbital_state.velocity,
            "utc": utc_at(transmit_ns)?,
            "position_ecef_m": state.position,
            "velocity_ecef_m_s": state.velocity,
        }))
        .map_err(format)?;
        let propagation = serde_json::from_value(json!({
            "range_rate_m_s": rate,
            "available_samples": FRAME_SUPPORT,
            "adc_sample_fraction": fraction,
        }))
        .map_err(format)?;
        code5_burst::modulate_path(
            &self.words.h1_hex,
            &self.words.codewords_hex,
            Some(emission),
            Some(propagation),
        )
    }
}

fn accumulate(
    port: &mut PortMixer,
    burst: &code5_burst::DiagnosticBurst,
    index: usize,
    distance: f64,
    rate: f64,
    fractional: f64,
) -> Result<()> {
    let mut bytes = Vec::with_capacity(8 * burst.samples.len());
    for sample in &burst.samples {
        bytes.extend(sample.re.to_le_bytes());
        bytes.extend(sample.im.to_le_bytes());
    }
    port.add_at_fraction(
        &bytes, index, distance, rate, CARRIER_HZ, 5_000.0, fractional,
    )
    .map_err(invalid)?;
    Ok(())
}

fn mix_single(
    burst: &code5_burst::DiagnosticBurst,
    index: usize,
    distance: f64,
    rate: f64,
    fraction: f64,
) -> Result<Vec<u8>> {
    let mut port = PortMixer::default();
    port.reset(index + burst.samples.len() + CONTEXT as usize)
        .map_err(invalid)?;
    accumulate(&mut port, burst, index, distance, rate, fraction)?;
    let mut data = Vec::new();
    port.finish(&mut data).map_err(invalid)?;
    Ok(data)
}

// Independent from the Ku PSS estimator and the transmit resampler: compare
// the stored ADC spectra to a zero-fraction reference with the same Doppler.
fn spectral_shift(reference: &[u8], received: &[u8], start_sample: usize) -> f64 {
    const N: usize = 32768;
    let load = |iq: &[u8]| {
        iq[4 * (start_sample - 128)..]
            .chunks_exact(4)
            .take(N)
            .map(|word| {
                let i = i16::from_le_bytes([word[0], word[1]]);
                let q = i16::from_le_bytes([word[2], word[3]]);
                Complex64::new(f64::from(i), f64::from(q))
            })
            .collect::<Vec<_>>()
    };
    let fft = Fft::new(N);
    let mut a = load(reference);
    let mut b = load(received);
    a.resize(N, Complex64::ZERO);
    b.resize(N, Complex64::ZERO);
    fft.forward(&mut a);
    fft.forward(&mut b);
    let cross: Vec<_> = a
        .into_iter()
        .zip(b)
        .enumerate()
        .map(|(k, (x, y))| {
            let k = if k < N / 2 {
                k as f64
            } else {
                k as f64 - N as f64
            };
            (TAU * k / N as f64, y * x.conj())
        })
        .collect();
    let score = |shift| {
        cross
            .iter()
            .map(|&(f, x)| x * Complex64::from_polar(1.0, f * shift))
            .fold(Complex64::ZERO, |a, b| a + b)
            .norm_sqr()
    };
    let (mut lo, mut hi) = (-0.3, 1.2);
    for _ in 0..35 {
        let a = (2.0 * lo + hi) / 3.0;
        let b = (lo + 2.0 * hi) / 3.0;
        if score(a) < score(b) {
            lo = a;
        } else {
            hi = b;
        }
    }
    (lo + hi) * 0.5
}

fn observations(report: &Value) -> Vec<&Value> {
    report["groups"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|group| group["observations"].as_array().into_iter().flatten())
        .collect()
}

fn verified_fields(
    row: &Value,
    burst: &code5_burst::DiagnosticBurst,
    transmit_ns: u64,
    state: &State,
) -> bool {
    row["fleet_number"].as_u64() == Some(u64::from(burst.record.fleet_number))
        && row["allocation_sha256"].as_str() == Some(&burst.allocation_sha256)
        && row["state_gps_ns"].as_str() == Some(&transmit_ns.to_string())
        && row["satellite_ecef_m"] == json!(state.position)
}

fn check_single(
    states: StateProvider<'_>,
    templates: &[Template],
    anchor: u64,
    out: &Path,
    source_digests: &Value,
) -> Result<()> {
    let state = states(0.0)
        .into_iter()
        .next()
        .ok_or_else(|| invalid("no broadcast-derived satellite at the checked epoch"))?;
    let template = &templates[0];
    let delay_tick = FS / 250;
    let index = CONTEXT as usize + 512;
    let first = delay_tick - index as u64;
    let range = C * delay_tick as f64 / FS as f64;
    let mut rows = Vec::new();
    for rate in [0.0, 500.0] {
        let nominal = template.render(&state, anchor, rate, 0.0)?;
        let reference = mix_single(&nominal, index, range, rate, 0.0)?;
        for fraction in [0.0, 0.25, 0.5, 0.75] {
            let burst = template.render(&state, anchor, rate, fraction)?;
            let iq = mix_single(
                &burst,
                index,
                range + C * fraction / FS as f64,
                rate,
                fraction,
            )?;
            let independent = spectral_shift(&reference, &iq, index);
            let received = decode_trial_adc(
                &iq,
                first,
                Some(anchor),
                DIAGNOSTIC_SIGMA_M,
                1.0,
                true,
                true,
            )?;
            let observed = observations(&received);
            let row = observed
                .iter()
                .find(|row| verified_fields(row, &burst, anchor, &state));
            let measured_residual = row
                .and_then(|r| {
                    Some(
                        (r["receive_sample"].as_u64()? as i64 - delay_tick as i64) as f64
                            + r["receive_sample_fraction"].as_f64()?
                            - fraction,
                    )
                })
                .map(|samples| samples * TICK_NS as f64);
            let independent_residual = (independent - fraction) * TICK_NS as f64;
            let label = format!("single-r{}-f{}", rate as u32, (fraction * 100.0) as u32);
            let mut capture = Capture::create(out, &label, anchor)?;
            capture.write(first, &iq)?;
            capture.finish()?;
            rows.push(json!({
                "case": label, "satellite": state.id, "frame_fields_match": row.is_some(),
                "assumed_range_rate_m_s": rate, "applied_delay_ticks": delay_tick as f64 + fraction,
                "independent_waveform_residual_ns": independent_residual,
                "decoded_timing_residual_ns": measured_residual, "receiver": received,
                "passed": independent_residual.abs() <= CALIBRATION_LIMIT_NS
                    && measured_residual.is_some_and(|error| error.abs() <= CALIBRATION_LIMIT_NS),
            }));
            eprintln!(
                "{label}: waveform {independent_residual:+.4} ns, Ku {measured_residual:?} ns"
            );
        }
    }
    let passed = rows.iter().all(|row| row["passed"] == true);
    write_json(
        &out.join("single-check.json"),
        &json!({
            "diagnostic": true, "status": if passed { "passed" } else { "failed" },
            "source_digests":source_digests,
        "range_rate_provenance": "diagnostic_configuration",
            "residual_provenance": "measured_from_virtual_iq", "delay_limit_ns": CALIBRATION_LIMIT_NS,
            "observations": rows,
        }),
    )?;
    if passed {
        Ok(())
    } else {
        Err(invalid("single-satellite calibration did not meet 1 ns"))
    }
}

struct Capture {
    base: PathBuf,
    clock: u64,
    file: BufWriter<File>,
    bytes: usize,
    hash: Sha512,
    spans: Vec<Value>,
}

impl Capture {
    fn create(dir: &Path, name: &str, clock: u64) -> Result<Self> {
        let base = dir.join(name);
        let file = BufWriter::new(File::create(base.with_extension("sigmf-data"))?);
        Ok(Self {
            base,
            file,
            clock,
            bytes: 0,
            hash: Sha512::new(),
            spans: Vec::new(),
        })
    }

    fn write(&mut self, adc_index: u64, bytes: &[u8]) -> Result<()> {
        self.spans.push(json!({"core:sample_start": self.bytes / 4, "core:global_index": adc_index,
            "core:datetime": utc_at(self.clock + adc_index * TICK_NS)?, "core:frequency": CARRIER_HZ}));
        self.file.write_all(bytes)?;
        self.hash.update(bytes);
        self.bytes += bytes.len();
        Ok(())
    }

    fn finish(mut self) -> Result<()> {
        self.file.flush()?;
        write_json(
            &self.base.with_extension("sigmf-meta"),
            &json!({
                "global": {"core:datatype":"ci16_le","core:sample_rate":FS,"core:version":"1.2.0",
                    "core:num_channels":1,"core:sha512":format!("{:x}",self.hash.finalize()),
                    "core:description":"Diagnostic virtual Ku IQ. Each packed capture records its original ADC stream index.",
                    "leopnt:diagnostic":true,"leopnt:tx_timing_rule":"decoded Code 5 state epoch is the simulated PSS transmission epoch",
                    "leopnt:virtual_adc_gps_origin_ns":self.clock.to_string()},
                "captures":self.spans,"annotations":[]
            }),
        )
    }
}

/// Run the agreed offline calibration and mixed-IQ trials from explicit files.
pub(super) fn satellite_position_replay(manifest_json: &str) -> Result<Value> {
    reference::satellite_report(manifest_json)
}

/// Check an assembled IMU input with the same time rules used by positioning replay.
pub fn inspect_imu_replay_input(input: Value) -> Result<Value> {
    reference::inspect_imu_replay_input(input)
}

pub fn run(args: &[String]) -> Result<()> {
    #[cfg(not(target_arch = "wasm32"))]
    if args == ["fusion-consumer"] {
        return reference::receive_fusion_pipe();
    }
    if let [command, input] = args {
        if command == "fusion-audit" {
            let manifest = fs::read_to_string(input)?;
            let mut satellite = reference::satellite_report(&manifest)?;
            let comparison = &mut satellite["inertial_comparison"];
            let delivery = comparison["delivery_trace"].take();
            let reason = delivery.is_null().then(|| comparison["delivery_trace_reason"]
                .as_str().unwrap_or("fusion_delivery_trace_or_inertial_comparison_missing"));
            let report = json!({
                "status": if delivery.is_null() { "unavailable" } else { "available" },
                "reason": reason,
                "hardware_publication": null,
                "hardware_publication_reason": "this audit verifies a trace bound to replay endpoints",
                "delivery_trace": delivery,
            });
            println!("{}", serde_json::to_string_pretty(&report).map_err(|e| invalid(e.to_string()))?);
            return Ok(());
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    if let [command, input, options @ ..] = args {
        if command == "fusion-timing" {
            let process = match options {
                [] => false,
                [flag] if flag == "--consumer-process" => true,
                _ => return Err(invalid("gnss-ku fusion-timing INPUTS.json [--consumer-process]")),
            };
            let manifest = fs::read(input)?;
            let digest = format!("{:x}", sha2::Sha256::digest(&manifest));
            let manifest = std::str::from_utf8(&manifest).map_err(|error| invalid(error.to_string()))?;
            let report = reference::paced_fusion(manifest, digest, process)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&report)
                    .map_err(|error| invalid(error.to_string()))?
            );
            return Ok(());
        }
    }
    if let [command, input, capture @ ..] = args {
        if command == "reference" {
            let capture = match capture {
                [] => None,
                [path] => Some(Path::new(path)),
                _ => return Err(invalid("gnss-ku reference INPUTS.json [ORIGINAL_IQ_OR_SIGMF_META]")),
            };
            let (manifest, _) = reference::read_manifest(&fs::read_to_string(input)?)?;
            let report = reference::assess(manifest, capture)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&report).map_err(|e| invalid(e.to_string()))?
            );
            return Ok(());
        }
    }
    if let [command, input, output] = args {
        if command == "receive" {
            return trial::receive_only(Path::new(input), Path::new(output));
        }
    }
    let [stage, observed, navigation, templates, output] = args else {
        return Err(invalid(
            "gnss-ku <check|trial> OBSERVED.json NAV.rnx TEMPLATES.json OUTPUT_DIR",
        ));
    };
    let digest =
        |path: &str| -> Result<String> { Ok(format!("{:x}", Sha512::digest(fs::read(path)?))) };
    let source_digests = json!({
        "observed_sha512":digest(observed)?,
        "rinex_sha512":digest(navigation)?,
        "code5_templates_sha512":digest(templates)?,
    });
    let observed_path = Path::new(observed);
    let observed: Observed = read_json(observed_path)?;
    let out = Path::new(output);
    fs::create_dir_all(out)?;
    let fix = observed.fix;
    if !(-90.0..=90.0).contains(&fix.latitude_deg)
        || !(-180.0..=180.0).contains(&fix.longitude_deg)
        || !fix.ellipsoid_m.is_finite()
    {
        return Err(invalid("invalid WGS84 reference fix"));
    }
    let anchor = gps_ns(&fix.utc)?;
    if anchor % TICK_NS != 0 {
        return Err(invalid("reference UTC is off the virtual ADC sample grid"));
    }
    let reference = geodetic_to_ecef(Geodetic {
        longitude_deg: fix.longitude_deg,
        latitude_deg: fix.latitude_deg,
        height_m: fix.ellipsoid_m,
    });
    let rinex = fs::read_to_string(navigation)?;
    let setup = serde_json::from_value(json!({
        "utc":fix.utc, "origin_ecef_m":reference, "observed":observed.satellites,
        "duration_s":10.2, "rinex":[rinex],
    }))
    .map_err(|e| invalid(e.to_string()))?;
    let plan = gnss_broadcast::prepare(setup).map_err(invalid)?;
    let templates = Template::read(Path::new(templates))?;
    if templates.len() < 5 {
        return Err(invalid("five verified Ku templates are required"));
    }
    let states = |elapsed| plan.transmit_states(elapsed);
    match stage.as_str() {
        "check" => check_single(&states, &templates, anchor, out, &source_digests),
        "trial" => trial::execute(&states, &templates, anchor, reference, out, &source_digests),
        _ => Err(invalid("stage must be check or trial")),
    }
}
