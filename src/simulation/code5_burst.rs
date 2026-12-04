//! Explicit laboratory emission of a verified first allocation. Unknown H2
//! and traffic resources are muted. No receiver coordinate enters modulation.
use crate::code5::{Code5Record, VerifiedAllocation};
use crate::complex::{Complex32, Complex64};
use crate::conv;
use crate::fft::Fft;
use crate::pn::Pn15;
use crate::receiver::{self, pss, resample, sss, COMPLETE_SLOT, CP_SAMPLES, FFT_SIZE};
use crate::Result;

pub struct DiagnosticBurst {
    pub samples: Vec<Complex32>,
    pub record: Code5Record,
    pub allocation_sha256: String,
}

/// Laboratory transmitter state at a printed OCM epoch. The time and CARTPV
/// fields change. The verified fleet, beam reference, counter and opaque
/// template fields keep their bytes and have no new operational interpretation.
pub fn modulate_at_ocm(
    h1: &str,
    words: &[String],
    source_utc: &str,
    source_position: [f64; 3],
    utc: &str,
    position: [f64; 3],
    velocity: [f64; 3],
) -> Result<DiagnosticBurst> {
    modulate_allocation(allocation_at_ocm(
        VerifiedAllocation::parse(h1, words)?,
        words,
        source_utc,
        source_position,
        utc,
        position,
        velocity,
        None,
    )?)
}

fn allocation_at_ocm(
    template: VerifiedAllocation,
    words: &[String],
    source_utc: &str,
    source_position: [f64; 3],
    utc: &str,
    position: [f64; 3],
    velocity: [f64; 3],
    laboratory_slot: Option<u16>,
) -> Result<VerifiedAllocation> {
    use crate::code5::{
        bits_to_bytes_msb, default_code, descramble_codeword, GPS_NANOS_BIT, GPS_NANOS_WIDTH,
        GPS_SECONDS_BIT, GPS_SECONDS_WIDTH, K, PN_PHASE, STATE_START,
    };
    let invalid = |s: &str| crate::Error::InvalidArgument {
        message: s.to_owned(),
    };
    if !source_position
        .iter()
        .chain(&position)
        .all(|x| x.is_finite())
        || !velocity.iter().all(|&x| (x as f32).is_finite())
    {
        return Err(invalid("nonfinite OCM transmit state"));
    }
    let (epoch, tai) = crate::ephemeris::ocm::Epoch::parse_with_tai(utc, 0)?;
    let tai = tai.ok_or_else(|| invalid("OCM UTC is outside the bundled time model"))?;
    let seconds = u32::try_from(tai.sec() - stkcraft_time::convert::gps_to_tai(0.).sec())
        .map_err(|_| invalid("OCM UTC is outside the Code 5 GPS field"))?;
    let nanos = tai.nanos();
    let clock = crate::gps::calibrate(seconds, nanos).map_err(|e| invalid(&e))?;
    if clock.utc_string != epoch.canonical_utc {
        return Err(invalid("OCM transmit epoch does not round trip"));
    }
    let original = &template.record;
    let original_time = crate::gps::calibrate(original.gps.seconds, original.gps.nanoseconds)
        .map_err(|e| invalid(&e))?;
    if original_time.utc_string
        != crate::ephemeris::ocm::Epoch::parse_utc(source_utc)?.canonical_utc
        || !source_position
            .into_iter()
            .zip(original.orbital_state.position)
            .all(|(s, v)| (s - v).abs() <= s.abs() * f64::EPSILON)
    {
        return Err(invalid(
            "source allocation does not match its original OCM object and epoch",
        ));
    }
    let pn = Pn15::new();
    let mut block = descramble_codeword(&template.codewords[0], &pn)?;
    let base = template.record.directory.length * 8;
    if base + GPS_NANOS_BIT + GPS_NANOS_WIDTH > block.len() * 8 {
        return Err(invalid("template state extends beyond the first codeword"));
    }
    let mut put = |field: usize, width: usize, value: u64| {
        for j in 0..width {
            let bit = base + field + j;
            let mask = 1 << (bit % 8);
            block[bit / 8] = (block[bit / 8] & !mask) | (((value >> j & 1) as u8) << (bit % 8));
        }
    };
    for i in 0..3 {
        put(STATE_START + 64 * i, 64, position[i].to_bits());
        put(
            crate::code5::record::VELOCITY_START + 32 * i,
            32,
            u64::from((velocity[i] as f32).to_bits()),
        );
    }
    put(GPS_SECONDS_BIT, GPS_SECONDS_WIDTH, u64::from(seconds));
    put(GPS_NANOS_BIT, GPS_NANOS_WIDTH, u64::from(nanos));
    if let Some(slot) = laboratory_slot {
        // These wire values identify slots of the virtual transmitter bank.
        // They carry no physical fleet identity.
        if !(5..8).contains(&slot) {
            return Err(invalid("invalid expanded laboratory transmitter slot"));
        }
        put(crate::code5::FLEET_BIT, crate::code5::FLEET_WIDTH, u64::from(slot));
    }
    let systematic: Vec<_> = (0..K)
        .map(|i| ((block[i / 8] >> (i % 8)) & 1) ^ pn.bit(PN_PHASE + (i ^ 7) as i64))
        .collect();
    let encoded = default_code().encode_systematic(&systematic)?;
    let mut updated = words.to_vec();
    updated[0] = crate::bits::format_hex_bytes(&bits_to_bytes_msb(&encoded));
    let h1 = crate::bits::format_hex_bytes(&bits_to_bytes_msb(&template.header_bits));
    VerifiedAllocation::parse(&h1, &updated)
}

pub fn modulate(h1_hex: &str, codewords_hex: &[String]) -> Result<DiagnosticBurst> {
    modulate_allocation(VerifiedAllocation::parse(h1_hex, codewords_hex)?)
}

fn modulate_allocation(allocation: VerifiedAllocation) -> Result<DiagnosticBurst> {
    render(allocation, None, None, resample::transmit_250)
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EmissionState {
    source_utc: String,
    source_position_ecef_m: [f64; 3],
    source_velocity_ecef_m_s: [f64; 3],
    source_allocation_sha256: Option<String>,
    source_fleet: Option<u16>,
    laboratory_slot: Option<u16>,
    utc: String,
    position_ecef_m: [f64; 3],
    velocity_ecef_m_s: [f64; 3],
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Propagation {
    range_rate_m_s: f64,
    available_samples: u32,
    port_voltage: Option<Vec<f64>>,
    hfss_through_center_hz: Option<f64>,
    #[serde(default)]
    adc_sample_fraction: f64,
}

/// Render either a nominal laboratory transmitter or a bounded ADC window
/// with the declared relative motion. A changed epoch needs a bound OCM state.
pub fn modulate_path(
    h1: &str,
    words: &[String],
    state: Option<EmissionState>,
    propagation: Option<Propagation>,
) -> Result<DiagnosticBurst> {
    let verified = VerifiedAllocation::parse(h1, words)?;
    let allocation = match state {
        Some(s) => {
            if s.laboratory_slot.is_some()
                && (propagation.is_none() || s.source_allocation_sha256.is_some() || s.source_fleet.is_some())
            {
                return Err(crate::Error::InvalidArgument {
                    message: "laboratory slots apply only to synthesized transmitters, not received allocations".into(),
                });
            }
            if s.source_allocation_sha256
                .as_ref()
                .is_some_and(|d| d != &verified.digest)
            {
                return Err(crate::Error::InvalidArgument {
                    message: "source allocation digest differs from received bytes".into(),
                });
            }
            if s.source_allocation_sha256.is_some()
                && (s.source_fleet != Some(verified.record.fleet_number)
                    || s.source_position_ecef_m != verified.record.orbital_state.position)
            {
                return Err(crate::Error::InvalidArgument {
                    message: "source allocation fleet or exact position differs from its receipt"
                        .into(),
                });
            }
            if !s
                .source_velocity_ecef_m_s
                .iter()
                .all(|v| (*v as f32).is_finite())
                || verified.record.orbital_state.velocity
                    != s.source_velocity_ecef_m_s.map(|v| v as f32)
            {
                return Err(crate::Error::InvalidArgument {
                    message: "source allocation velocity differs from its original OCM state"
                        .into(),
                });
            }
            allocation_at_ocm(
                verified,
                words,
                &s.source_utc,
                s.source_position_ecef_m,
                &s.utc,
                s.position_ecef_m,
                s.velocity_ecef_m_s,
                s.laboratory_slot,
            )?
        }
        None => verified,
    };
    match propagation {
        Some(p) => modulate_moving(allocation, p),
        None => modulate_allocation(allocation),
    }
}

/// Apply one-way first-order Doppler to the envelope of a verified virtual
/// emission. The antenna mixer applies the matching carrier phase separately.
fn modulate_moving(allocation: VerifiedAllocation, path: Propagation) -> Result<DiagnosticBurst> {
    let range_rate_m_s = path.range_rate_m_s;
    let c = crate::doppler::SPEED_OF_LIGHT_M_S;
    if !range_rate_m_s.is_finite() || range_rate_m_s.abs() >= c {
        return Err(crate::Error::InvalidArgument {
            message: "missing or invalid diagnostic line-of-sight range rate".into(),
        });
    }
    if !(0.0..1.0).contains(&path.adc_sample_fraction) {
        return Err(crate::Error::InvalidArgument {
            message: "invalid fractional arrival sample".into(),
        });
    }
    let scale = 1.0 - range_rate_m_s / c;
    let carriers = receiver::loaded_carriers();
    let through = path
        .hfss_through_center_hz
        .map(|center| {
            super::ku_frontend::occupied_response(
                center,
                scale,
                carriers[0],
                *carriers.last().unwrap(),
            )
        })
        .transpose()
        .map_err(|message| crate::Error::InvalidArgument {
            message: message.into(),
        })?;
    render(
        allocation,
        path.port_voltage.as_deref(),
        through.as_deref(),
        |grid| {
            resample::moving_transmit_250(
                grid,
                scale,
                path.available_samples as usize,
                path.adc_sample_fraction,
            )
        },
    )
}

fn render(
    allocation: VerifiedAllocation,
    port_voltage: Option<&[f64]>,
    front_end: Option<&[Complex64]>,
    sample_grid: impl FnOnce(&[Complex32]) -> Vec<Complex32>,
) -> Result<DiagnosticBurst> {
    let grid = allocation_grid(&allocation, port_voltage, front_end, false)?;
    Ok(DiagnosticBurst {
        samples: sample_grid(&grid),
        record: allocation.record,
        allocation_sha256: allocation.digest,
    })
}

/// Re-encode the complete, known OFDM symbols of an independently verified
/// allocation. The last partial symbol and all subsequent traffic are unknown.
pub(crate) fn verified_prefix_grid(h1: &str, words: &[String]) -> Result<Vec<Complex32>> {
    allocation_grid(&VerifiedAllocation::parse(h1, words)?, None, None, true)
}

fn allocation_grid(
    allocation: &VerifiedAllocation,
    port_voltage: Option<&[f64]>,
    front_end: Option<&[Complex64]>,
    complete_prefix_only: bool,
) -> Result<Vec<Complex32>> {
    let first = i32::from(receiver::loaded_carriers()[0]);
    let last = i32::from(*receiver::loaded_carriers().last().unwrap());
    if port_voltage.is_some_and(|v| {
        v.len() != (last - first + 1) as usize
            || v.iter()
                .any(|&w| !w.is_finite() || !(0.0..=1.0 + 1e-12).contains(&w))
    }) {
        return Err(crate::Error::InvalidArgument {
            message: "incomplete or invalid normalized aperture voltage grid".into(),
        });
    }
    let mut bits = Vec::new();
    for chunk in allocation
        .header_bits
        .chunks_exact(conv::RETAINED_BITS_PER_BLOCK)
    {
        bits.extend(conv::encode_block(chunk)?);
    }
    bits.extend(allocation.codewords.iter().flatten().copied());
    let resources = receiver::non_pilot_positions().len();
    if bits.len() > (usize::from(COMPLETE_SLOT) - 1) * resources {
        return Err(crate::Error::InvalidArgument {
            message: "Code 5 allocation exceeds frame capacity".into(),
        });
    }
    let last_slot = if complete_prefix_only {
        1 + (bits.len() / resources) as u16
    } else {
        COMPLETE_SLOT
    };
    let fft = Fft::new(FFT_SIZE);
    let pn = Pn15::new();
    let mut next = bits.into_iter();
    let mut grid = Vec::with_capacity((usize::from(last_slot) + 1) * receiver::SYMBOL_SAMPLES);
    let sample = |z: Complex64| Complex32::new(z.re as f32, z.im as f32);
    let response = |re: Complex64, i: usize| front_end.map_or(re, |s21| re * s21[i]);
    if port_voltage.is_some() || front_end.is_some() {
        let mut incident = pss::reference()[CP_SAMPLES..].to_vec();
        fft.forward(&mut incident);
        let mut useful = vec![Complex64::ZERO; FFT_SIZE];
        for i in 0..(last - first + 1) as usize {
            let bin = (first + i as i32).rem_euclid(FFT_SIZE as i32) as usize;
            let weight = port_voltage.map_or(1.0, |weights| weights[i]);
            useful[bin] = response(incident[bin] * weight, i);
        }
        fft.inverse(&mut useful);
        // This template's prefix carries the opposite sign to its tail.
        grid.extend(
            useful[FFT_SIZE - CP_SAMPLES..]
                .iter()
                .map(|&v| sample(v * -1.0)),
        );
        grid.extend(useful.into_iter().map(sample));
    } else {
        grid.extend(pss::reference().iter().copied().map(sample));
    }
    let gain = FFT_SIZE as f64 / (receiver::loaded_carriers().len() as f64).sqrt();
    for slot in 1..=last_slot {
        let mut bins = vec![Complex64::ZERO; FFT_SIZE];
        for &k in receiver::loaded_carriers() {
            let field = if slot == 1 {
                sss::reference(k)
            } else if crate::grid::is_pilot(k) {
                receiver::pn_reference(slot, k, &pn)
            } else if let Some(bit) = next.next() {
                receiver::pn_reference(slot, k, &pn) * (1.0 - 2.0 * f64::from(bit))
            } else {
                continue;
            };
            let i = (i32::from(k) - first) as usize;
            let weight = port_voltage.map_or(1.0, |v| v[i]);
            bins[(i32::from(k)).rem_euclid(FFT_SIZE as i32) as usize] =
                response(field * (gain * weight), i);
        }
        fft.inverse(&mut bins);
        grid.extend(bins[FFT_SIZE - CP_SAMPLES..].iter().copied().map(sample));
        grid.extend(bins.into_iter().map(sample));
    }
    Ok(grid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn port_weights_act_on_pss_sss_payload_and_pilots_before_sampling() {
        let log: serde_json::Value = serde_json::from_str(include_str!(
            "../../viewer/web/reports/four-code5-diagnostic.json"
        ))
        .unwrap();
        let a = &log["snapshots"][0]["channels"][0]["allocation"];
        let h1 = a["h1_hex"].as_str().unwrap();
        let words: Vec<String> = serde_json::from_value(a["codewords_hex"].clone()).unwrap();
        let run = |w: Option<&[f64]>| {
            render(VerifiedAllocation::parse(h1, &words).unwrap(), w, None, |grid| {
                grid.to_vec()
            })
        };
        let weights: Vec<_> = (0..1024).map(|i| i as f64 / 1023.).collect();
        assert!(run(Some(&weights[..1023])).is_err());
        let mut invalid = weights.clone();
        invalid[2] = f64::NAN;
        assert!(run(Some(&invalid)).is_err());
        let nominal = run(None).unwrap();
        let prefix = verified_prefix_grid(h1, &words).unwrap();
        let resources = 2 * conv::CODED_BITS_PER_BLOCK + words.len() * crate::code5::N;
        let complete_slots = 2 + resources / receiver::non_pilot_positions().len();
        assert_eq!(prefix.len(), complete_slots * receiver::SYMBOL_SAMPLES);
        assert_eq!(prefix, nominal.samples[..prefix.len()]);
        assert!(verified_prefix_grid(h1, &words[..words.len() - 1]).is_err());
        let shaped = run(Some(&weights)).unwrap();
        assert_eq!(shaped.allocation_sha256, nominal.allocation_sha256);
        let fft = Fft::new(FFT_SIZE);
        for slot in [0, 1, 3, receiver::COMPLETE_SLOT as usize] {
            let start = slot * receiver::SYMBOL_SAMPLES;
            let prefix = &shaped.samples[start..start + CP_SAMPLES];
            let tail = &shaped.samples[start + FFT_SIZE..start + FFT_SIZE + CP_SAMPLES];
            for (a, b) in prefix.iter().zip(tail) {
                if slot == 0 {
                    assert_eq!(a.re, -b.re);
                    assert_eq!(a.im, -b.im);
                } else {
                    assert_eq!(a, b);
                }
            }
            let spectrum = |burst: &DiagnosticBurst| {
                let mut bins: Vec<_> = burst.samples
                    [start + CP_SAMPLES..start + receiver::SYMBOL_SAMPLES]
                    .iter()
                    .copied()
                    .map(Complex64::from)
                    .collect();
                fft.forward(&mut bins);
                bins
            };
            let original = spectrum(&nominal);
            let received = spectrum(&shaped);
            let mut active = 0;
            for (i, &w) in weights.iter().enumerate() {
                let bin = (i + FFT_SIZE - 512) % FFT_SIZE;
                let expected = original[bin] * w;
                if original[bin].norm_sqr() > 1. {
                    active += 1;
                }
                assert!((received[bin] - expected).norm_sqr() < 1e-8 * (1. + expected.norm_sqr()));
            }
            assert!(active >= receiver::pilots().len());
        }
    }

    #[test]
    fn ocm_source_reencodes_only_the_clock_and_state_of_its_bound_template() {
        let log: serde_json::Value = serde_json::from_str(include_str!(
            "../../viewer/web/reports/four-code5-diagnostic.json"
        ))
        .unwrap();
        let archive: serde_json::Value = serde_json::from_str(include_str!(
            "../../viewer/web/reports/navigation-case.json"
        ))
        .unwrap();
        let source = &log["snapshots"][0];
        let ch = &source["channels"][0];
        let name = ch["channel_id"].as_str().unwrap();
        let h1 = ch["allocation"]["h1_hex"].as_str().unwrap();
        let words: Vec<String> =
            serde_json::from_value(ch["allocation"]["codewords_hex"].clone()).unwrap();
        let epochs = archive["epochs"].as_array().unwrap();
        let first = epochs.iter().find(|e| e["utc"] == source["utc"]).unwrap();
        let second = &epochs[2];
        let vector = |e: &serde_json::Value, field: &str| -> [f64; 3] {
            serde_json::from_value(e[field][name].clone()).unwrap()
        };
        let origin = vector(first, "positions_ecef_m");
        let utc = first["utc"].as_str().unwrap();
        let make = |e: &serde_json::Value, src: [f64; 3], v: [f64; 3]| {
            modulate_at_ocm(
                h1,
                &words,
                utc,
                src,
                e["utc"].as_str().unwrap(),
                vector(e, "positions_ecef_m"),
                v,
            )
        };
        let original = VerifiedAllocation::parse(h1, &words).unwrap();
        let same = make(first, origin, vector(first, "velocities_ecef_m_s")).unwrap();
        // This stored diagnostic predates round-trip JSON parsing. One
        // position component differs from the OCM by one binary64 step.
        let encoded = original.record.orbital_state.position;
        assert_eq!(
            encoded
                .iter()
                .zip(origin)
                .map(|(a, b)| a.to_bits().abs_diff(b.to_bits()))
                .sum::<u64>(),
            1
        );
        assert_eq!(same.record.orbital_state.position, origin);
        assert_ne!(same.allocation_sha256, original.digest);
        let unchanged = modulate_at_ocm(
            h1,
            &words,
            utc,
            encoded,
            utc,
            encoded,
            vector(first, "velocities_ecef_m_s"),
        )
        .unwrap();
        assert_eq!(unchanged.allocation_sha256, original.digest);
        let velocity = vector(second, "velocities_ecef_m_s");
        let out = make(second, origin, velocity).unwrap();
        assert_ne!(out.allocation_sha256, same.allocation_sha256);
        assert_eq!(out.record.fleet_number, original.record.fleet_number);
        assert_eq!(out.record.counter, original.record.counter);
        assert_eq!(
            out.record.orbital_state.position,
            vector(second, "positions_ecef_m")
        );
        assert_eq!(
            out.record.orbital_state.velocity,
            velocity.map(|v| v as f32)
        );
        let epoch =
            crate::ephemeris::ocm::Epoch::parse_utc(second["utc"].as_str().unwrap()).unwrap();
        let time = out.record.gps;
        assert_eq!(
            crate::gps::calibrate(time.seconds, time.nanoseconds)
                .unwrap()
                .utc_string,
            epoch.canonical_utc
        );
        assert!(make(second, vector(second, "positions_ecef_m"), velocity).is_err());
        assert!(make(second, [f64::INFINITY; 3], velocity).is_err());
        assert!(make(second, origin, [f64::NAN; 3]).is_err());
    }
}
