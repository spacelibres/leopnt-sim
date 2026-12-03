//! Controlled overlap of two re-encoded laboratory sources. The identities
//! and payload layouts come from retained allocations. The schedule is local.

use starlink_downlink::bits::{bytes_to_bits_msb, format_hex_bytes, parse_hex_bytes};
use starlink_downlink::code5::{
    bits_to_bytes_msb, default_code, descramble_codeword, Code5Record, COUNTER_BIT, GPS_NANOS_BIT,
    GPS_NANOS_WIDTH, GPS_SECONDS_BIT, GPS_SECONDS_WIDTH, K, PN_PHASE,
};
use starlink_downlink::complex::Complex32;
use starlink_downlink::pn::Pn15;
use starlink_downlink::receiver::tracking::track_fleets;
use starlink_downlink::simulation::code5_burst::modulate;
use std::collections::BTreeMap;

fn retimed(words: &[String], counter: u32, gps_ns: u64) -> Vec<String> {
    let codewords = words
        .iter()
        .map(|w| bytes_to_bits_msb(&parse_hex_bytes(w).unwrap()))
        .collect::<Vec<_>>();
    let record = Code5Record::from_codewords(&codewords).unwrap();
    let pn = Pn15::new();
    let mut first = descramble_codeword(&codewords[0], &pn).unwrap();
    let mut put = |offset: usize, width: usize, value: u64| {
        for i in 0..width {
            let bit = record.directory.length * 8 + offset + i;
            let mask = 1 << (bit % 8);
            first[bit / 8] = (first[bit / 8] & !mask) | (((value >> i & 1) as u8) << (bit % 8));
        }
    };
    put(COUNTER_BIT, 32, u64::from(counter));
    put(GPS_SECONDS_BIT, GPS_SECONDS_WIDTH, gps_ns / 1_000_000_000);
    put(GPS_NANOS_BIT, GPS_NANOS_WIDTH, gps_ns % 1_000_000_000);
    let data = (0..K)
        .map(|i| ((first[i / 8] >> (i % 8)) & 1) ^ pn.bit(PN_PHASE + (i ^ 7) as i64))
        .collect::<Vec<_>>();
    let mut output = words.to_vec();
    output[0] = format_hex_bytes(&bits_to_bytes_msb(
        &default_code().encode_systematic(&data).unwrap(),
    ));
    output
}

#[test]
#[ignore = "renders two overlapping 250 MS/s laboratory waveforms; run explicitly"]
fn tracks_two_sources_across_late_acquisition_loss_and_reentry() {
    let source: serde_json::Value = serde_json::from_str(include_str!(
        "../viewer/web/reports/four-code5-diagnostic.json"
    ))
    .unwrap();
    let source_slots: [&[u32]; 2] = [&[0, 4, 8, 12, 16, 20, 24, 28, 32], &[4, 8, 24, 28, 32]];
    let mut mixed = vec![Complex32::ZERO; 36 * 250_000_000usize / 750];
    let mut expected = BTreeMap::new();
    let mut fleet_ids = Vec::new();
    for (s, slots) in source_slots.into_iter().enumerate() {
        let allocation = &source["snapshots"][0]["channels"][s]["allocation"];
        let h1 = allocation["h1_hex"].as_str().unwrap();
        let words: Vec<String> =
            serde_json::from_value(allocation["codewords_hex"].clone()).unwrap();
        for &slot in slots {
            let start =
                ((u64::from(slot) * 250_000_000 + 375) / 750) as usize + 32_000 + s * 114_000;
            let gps_ns = 1_450_000_000_000_000_000 + start as u64 * 4;
            let counter = 8_000 + s as u32 * 600 + slot;
            let burst = modulate(h1, &retimed(&words, counter, gps_ns)).unwrap();
            let fleet = burst.record.fleet_number;
            if slot == slots[0] {
                fleet_ids.push(fleet);
            }
            assert_eq!(burst.record.gps.total_nanoseconds(), Some(gps_ns as i64));
            assert_eq!(burst.record.counter, counter);
            expected.insert(
                (fleet, counter),
                (start, burst.allocation_sha256, gps_ns as i64),
            );
            // Different frequency offsets and gains on the same ADC. Both
            // symbol envelopes are active where the frames overlap.
            let gain = if s == 0 { 1_100.0 } else { 850.0 };
            for (n, (sample, &wave)) in mixed[start..].iter_mut().zip(&burst.samples).enumerate() {
                let phase = std::f64::consts::TAU * 82_000.0 * s as f64 * n as f64 / 250_000_000.0;
                let (im, re) = phase.sin_cos();
                *sample = *sample + wave * Complex32::new(re as f32, im as f32) * gain;
            }
        }
    }
    let mut bytes = Vec::with_capacity(mixed.len() * 4);
    for sample in mixed {
        bytes.extend((sample.re.round() as i16).to_le_bytes());
        bytes.extend((sample.im.round() as i16).to_le_bytes());
    }
    let started = std::time::Instant::now();
    let report = track_fleets(bytes.as_slice()).unwrap();
    eprintln!(
        "tracked in {:?}, {} reuse",
        started.elapsed(),
        report.reused_pilot_packets
    );
    assert_eq!(report.source_samples as usize, bytes.len() / 4);
    assert_eq!(report.packets.len(), expected.len());
    assert_eq!(report.drops_to_acquisition, 1);
    assert!(report.reused_pilot_packets > 0);

    // Shift a burst after the short pilot age limit. The other fleet has
    // no burst over this interval. The extended reuse must refit, keeping
    // the same verified control record.
    let shifted_frame = report
        .packets
        .iter()
        .find(|p| p.fleet_number == fleet_ids[0] && p.counter == 8_020)
        .unwrap();
    let pilot_origin = report
        .packets
        .iter()
        .find(|p| {
            p.fleet_number == shifted_frame.fleet_number
                && Some(p.counter) == shifted_frame.reused_pilot_counter
        })
        .unwrap();
    assert!(shifted_frame.pss_sample_offset - pilot_origin.pss_sample_offset > 16e-3 * 250e6);
    let (start, digest, gps_ns) = &expected[&(shifted_frame.fleet_number, shifted_frame.counter)];
    let mut shifted = bytes.clone();
    for (n, adc) in shifted[start * 4..(start + 315_000) * 4]
        .chunks_exact_mut(4)
        .enumerate()
    {
        let phase = std::f64::consts::TAU * 225_000.0 * n as f64 / 250_000_000.0;
        let (im, re) = phase.sin_cos();
        let i = f64::from(i16::from_le_bytes([adc[0], adc[1]]));
        let q = f64::from(i16::from_le_bytes([adc[2], adc[3]]));
        adc[..2].copy_from_slice(&((i * re - q * im).round() as i16).to_le_bytes());
        adc[2..].copy_from_slice(&((i * im + q * re).round() as i16).to_le_bytes());
    }
    let recovered = track_fleets(shifted.as_slice()).unwrap();
    assert_eq!(recovered.packets.len(), expected.len());
    assert!(recovered.full_pilot_retries > report.full_pilot_retries);
    let refitted = recovered
        .packets
        .iter()
        .find(|p| {
            p.fleet_number == shifted_frame.fleet_number && p.counter == shifted_frame.counter
        })
        .unwrap();
    assert!(refitted.reused_pilot_counter.is_none());
    assert_eq!(&refitted.allocation_sha256, digest);
    assert_eq!(refitted.gps_ns, *gps_ns);
    for packet in report.packets {
        let (start, sha, gps_ns) = expected
            .remove(&(packet.fleet_number, packet.counter))
            .unwrap();
        assert_eq!(packet.allocation_sha256, sha);
        assert_eq!(packet.gps_ns, gps_ns);
        assert!((packet.pss_sample_offset - start as f64).abs() < 2.0);
        if let Some(counter) = packet.reused_pilot_counter {
            assert_eq!(
                (8_000..8_600).contains(&counter),
                packet.fleet_number == fleet_ids[0]
            );
        }
        let acquiring = (packet.fleet_number == fleet_ids[0] && packet.counter == 8_000)
            || (packet.fleet_number == fleet_ids[1] && [8_604, 8_624].contains(&packet.counter));
        assert_eq!(
            packet.source,
            if acquiring { "acquisition" } else { "tracked" }
        );
    }
    assert!(expected.is_empty());
}
