//! Build the viewer's spectral raster from the repository recording and its metadata.
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use starlink_downlink::iq::{
    self,
    spectrum::{HannSpectrum, FFT, HOP, WINDOW},
};
use starlink_downlink::receiver::{
    self,
    capture::{CaptureOptions, CaptureReport, FrameReport},
    ofdm::Grid,
};
use std::{error::Error, fs, io::Write, path::Path};

const FILE: &str = "Starlink_Downlink_IQ_250MSps.bin";
const SCHEMA: &str = "leopnt-reference-waterfall/v1";
const ROW: usize = 25_000;

#[derive(Deserialize)]
struct Metadata {
    filename: String,
    format: String,
    sample_rate_hz: u32,
    complex_samples: usize,
    size_bytes: usize,
    sha256: String,
}

fn read_source(dir: &Path) -> Result<(Metadata, Vec<u8>), Box<dyn Error>> {
    let meta: Metadata = serde_json::from_slice(&fs::read(dir.join("metadata.json"))?)?;
    if meta.filename != FILE
        || meta.format != "little-endian interleaved int16 I,Q"
        || meta.sample_rate_hz != iq::SAMPLE_RATE_HZ
        || meta.complex_samples != iq::COMPLEX_SAMPLES
    {
        return Err("录波文件名、布局、样点数或采样率与参考录波不符".into());
    }
    let raw = fs::read(dir.join(FILE))?;
    if raw.len() != meta.size_bytes
        || raw.len() != meta.complex_samples * 4
        || raw.len() % (4 * ROW) != 0
    {
        return Err("录波长度与元数据不符".into());
    }
    let sha = format!("{:x}", Sha256::digest(&raw));
    if sha != meta.sha256 {
        return Err("录波 SHA-256 与元数据不符".into());
    }
    Ok((meta, raw))
}

fn analyze(meta: &Metadata, raw: &[u8]) -> Result<(Value, Vec<u8>), Box<dyn Error>> {
    let mut spectrum = HannSpectrum::default();
    let mut raster = Vec::with_capacity(raw.len() / (ROW * 4) * FFT * 4);
    for row in raw.chunks_exact(4 * ROW) {
        let samples = iq::decode_interleaved_i16(row, Some(ROW))?;
        for value in spectrum
            .density(&samples)
            .ok_or("incomplete spectral row")?
        {
            raster.extend(value.to_le_bytes());
        }
    }
    Ok((
        json!({
            "schema": SCHEMA, "status": "available", "source": FILE, "source_sha256": meta.sha256,
            "sample_count": meta.complex_samples, "sample_rate_hz": meta.sample_rate_hz,
            "row_samples": ROW, "window_samples": WINDOW, "hop_samples": HOP, "fft_bins": FFT,
            "density_unit": "ADC_count^2/Hz", "time_origin": "first_file_sample",
            "calibrated_rf_hz": null, "first_sample_utc": null
        }),
        raster,
    ))
}

const SYMBOL_SCHEMA: &str = "leopnt-subcarrier-symbols/v1";

fn symbol_frame(dir: &Path, frame: &FrameReport, grid: &Grid) -> Result<Value, Box<dyn Error>> {
    let record = frame.record.as_ref().ok_or("缺少校验通过的记录")?;
    let pss = frame.pss_epoch.ok_or("缺少 PSS 同步时刻")?;
    let slots = grid.data_slots();
    let indexes = receiver::non_pilot_positions();
    if slots.is_empty()
        || slots.len() != grid.data_rows().len()
        || slots.first() != Some(&receiver::FIRST_DATA_SLOT)
        || slots.windows(2).any(|s| s[1] != s[0] + 1)
        || slots.last() != frame.last_observed_slot.as_ref()
        || indexes.len() != starlink_downlink::grid::NON_PILOT_PER_SLOT
    {
        return Err("解调时隙或子载波映射不完整".into());
    }
    let mut bytes = Vec::with_capacity(slots.len() * indexes.len() * 8);
    for row in grid.data_rows() {
        if row.len() != receiver::loaded_carriers().len() {
            return Err("缺少频域采样值".into());
        }
        for &index in indexes {
            // An FFT/N is the coherent average after mixing this carrier to DC.
            // Keep the observed complex channel and PN phase, before equalization.
            for component in [row[index].re, row[index].im] {
                let value = (component / receiver::FFT_SIZE as f64) as f32;
                if !value.is_finite() {
                    return Err("频域样值超出可表示范围".into());
                }
                bytes.extend(value.to_le_bytes());
            }
        }
    }
    let hash = format!("{:x}", Sha256::digest(&bytes));
    fs::write(dir.join(format!("{hash}.cf32le")), bytes)?;
    Ok(
        json!({"sha256":hash, "fleet":record.fleet_number, "counter":record.counter,
        "first_slot": slots[0], "last_slot": slots[slots.len()-1], "complete": frame.complete_frame,
        "pss_grid_sample":pss, "baseband_correction_hz": frame.cfo_hz,
        "tracking_scale_fit":frame.sampling_scale}),
    )
}

fn build_symbols(dir: &Path, meta: &Metadata, raw: &[u8]) -> Result<Value, Box<dyn Error>> {
    let samples = iq::decode_interleaved_i16(raw, Some(meta.complex_samples))?;
    let values = receiver::resample::resample(&samples);
    drop(samples);
    let mut frames = Vec::new();
    let mut status = Ok(());
    CaptureReport::run_resampled_with_verified_grids(
        meta.complex_samples,
        &values,
        &CaptureOptions::default(),
        |frame, grid| {
            if status.is_ok() {
                status = symbol_frame(dir, frame, grid).map(|index| frames.push(index));
            }
        },
    );
    status?;
    if frames.is_empty() {
        return Err("录波中没有通过记录校验的同步帧".into());
    }
    let carriers: Vec<_> = receiver::non_pilot_positions()
        .iter()
        .map(|&i| receiver::loaded_carriers()[i])
        .collect();
    Ok(
        json!({"schema": SYMBOL_SCHEMA, "status":"available", "source":FILE, "source_sha256":meta.sha256,
        "stage":"synchronized_fft_divided_by_length_before_equalization", "unit":"ADC_count",
        "grid_rate_hz": receiver::GRID_RATE_HZ, "fft_size":receiver::FFT_SIZE,
        "spacing_hz":receiver::SUBCARRIER_SPACING_HZ, "carriers":carriers, "frames":frames}),
    )
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if !(2..=3).contains(&args.len()) {
        return Err("usage: capture_waterfall DATA_DIRECTORY OUTPUT [SYMBOL_DIRECTORY]".into());
    }
    let source = read_source(Path::new(&args[0]));
    if let Some(output) = args.get(2) {
        let dir = Path::new(output);
        fs::create_dir_all(dir)?;
        let result = match &source {
            Ok((meta, raw)) => build_symbols(dir, meta, raw),
            Err(error) => Err(error.to_string().into()),
        };
        let manifest = result.unwrap_or_else(|err|
            json!({"schema":SYMBOL_SCHEMA,"source":FILE,"status":"unavailable","reason":err.to_string()}));
        fs::write(dir.join("index.json"), serde_json::to_vec(&manifest)?)?;
    }
    let (header, raster) = source.and_then(|(meta, raw)| analyze(&meta,&raw)).unwrap_or_else(|err| {
        eprintln!("Reference waterfall unavailable: {err}");
        (json!({"schema":SCHEMA, "status":"unavailable","source":FILE,"reason":err.to_string()}), Vec::new())
    });
    // One response binds the provenance and dimensions to the corresponding raster.
    let mut file = std::io::BufWriter::new(fs::File::create(&args[1])?);
    writeln!(file, "{header}")?;
    file.write_all(&raster)?;
    file.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn complex_quarter_rate_tones_have_signed_bins_and_integrated_power() {
        for sign in [-1i16, 1] {
            let period = [(120i16, 0i16), (0, sign * 120), (-120, 0), (0, -sign * 120)];
            let mut raw = Vec::new();
            for &(i, q) in period.iter().cycle().take(ROW) {
                raw.extend(i.to_le_bytes());
                raw.extend(q.to_le_bytes());
            }
            let power = HannSpectrum::default()
                .density(&iq::decode_interleaved_i16(&raw, Some(ROW)).unwrap())
                .unwrap();
            let peak = power
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.total_cmp(b.1))
                .unwrap()
                .0;
            assert_eq!(peak, if sign == 1 { 3 * FFT / 4 } else { FFT / 4 });
            let total = power.iter().map(|p| f64::from(*p)).sum::<f64>()
                * f64::from(iq::SAMPLE_RATE_HZ)
                / FFT as f64;
            assert!((total - 120f64.powi(2)).abs() < 0.01);
        }
    }
    #[test]
    fn zero_is_distinct_from_a_missing_or_partial_input() {
        let mut spectrum = HannSpectrum::default();
        assert!(spectrum
            .density(&iq::decode_interleaved_i16(&vec![0; ROW * 4], Some(ROW)).unwrap())
            .unwrap()
            .iter()
            .all(|&p| p == 0.));
        assert!(spectrum.density(&[]).is_none());
        assert!(iq::decode_interleaved_i16(&[0; 5], Some(ROW)).is_err());
        assert!(read_source(Path::new(file!())).is_err());
    }
}
