//! End-to-end verification on the published 250 MS/s capture.
//!
//! The test is ignored by default because it reads the 50 MB raw file and
//! resamples it.  Run it explicitly:
//!
//! ```text
//! cargo test --release --test capture250 -- --ignored --nocapture
//! ```

use std::path::Path;

use starlink_downlink::iq;
use starlink_downlink::receiver::capture::{CaptureOptions, CaptureReport};

#[test]
#[ignore = "reads the 50 MB capture and resamples it; run explicitly"]
fn decodes_the_complete_250ms_capture() {
    let path = Path::new("data/Starlink_Downlink_IQ_250MSps.bin");
    if !path.is_file() {
        eprintln!("skipping: {} is not present", path.display());
        return;
    }
    let samples = iq::read_file(path).expect("raw capture");
    assert_eq!(samples.len(), iq::COMPLEX_SAMPLES);

    let report = CaptureReport::run(&samples, &CaptureOptions::default());
    assert_eq!(report.candidates.len(), 10);
    assert_eq!(report.complete_frames, 9);
    assert_eq!(report.h1_crc_count, 10);
    assert_eq!(report.h2_crc_count, 10);
    assert_eq!(report.code5_words, 38);
    assert_eq!(report.code5_clean_words, 38);
    assert_eq!(report.code5_converged, 38);
    assert_eq!(report.code5_changed_bits, 0);
    assert_eq!(report.parsed_records, 10);

    let first = &report.candidates[0];
    assert!(first.complete_frame);
    assert_eq!(
        first.h1.as_ref().expect("first header").words,
        vec![0x3048_A020, 0x0000_00AD]
    );
    assert_eq!(
        first.h2.as_ref().expect("second header").words,
        vec![0x342A_9C80, 0x042E_4062, 0x900E_2800, 0xAAD8_000D]
    );
    assert_eq!(first.code5.len(), 4);
    assert!(first
        .code5
        .iter()
        .all(|word| word.initial_parity_disagreements == 0 && word.changed_bits == 0));
    assert_eq!(
        &first.code5[0].systematic_hex[..42],
        "180001f00f360a1000ff60150001f00f260f803ef0"
    );

    let record = first.record.as_ref().expect("parsed record");
    assert!(record.crc_ok);
    assert_eq!(record.directory.length, 24);
    assert_eq!(record.directory.record_lengths, vec![163, 21, 242]);
    assert_eq!(record.fleet_number, 31848);
    assert_eq!(record.counter, 6942);
    assert_eq!(record.gps.seconds, 1_421_546_979);
    assert_eq!(record.gps.nanoseconds, 258_466_222);
    assert!(record.gps.is_valid());
}
