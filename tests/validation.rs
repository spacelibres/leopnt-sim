//! Validation against the repository's published nine-frame tables.

use std::path::PathBuf;

use starlink_downlink::allocation::{build_working_map, working_unit, MapInputs};
use starlink_downlink::dataset::Dataset;
use starlink_downlink::frame::FrameRanges;
use starlink_downlink::grid::{Resource, NON_PILOT_TOTAL};
use starlink_downlink::header::PduHeader;
use starlink_downlink::pn::Pn15;
use starlink_downlink::validation::validate_dataset_dir;
use starlink_downlink::Error;

fn data_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data")
}

#[test]
fn all_published_headers_decode_and_match_their_labels() {
    let dataset = Dataset::load_dir(data_dir()).unwrap();
    assert_eq!(dataset.headers.len(), 18);

    for record in &dataset.headers {
        let header = PduHeader::from_words(&record.words).unwrap();
        assert_eq!(header.blocks, record.blocks);
        assert_eq!(record.range.symbols, record.blocks * 114);
        assert_eq!(header.crc_observed, record.crc_observed);
        assert_eq!(header.crc_computed, record.crc_predicted);
        assert_eq!(header.entries.len(), record.d);
        assert_eq!(header.entries.len(), record.labels.len());

        for (entry, label) in header.entries.iter().zip(&record.labels) {
            assert_eq!(entry.index_7bit, label.index_7bit());
            assert_eq!(entry.unresolved_bit, 0);
            assert_eq!(entry.index_8bit, label.index_8bit());
            assert_eq!(entry.quantity, label.quantity);
        }
    }
}

#[test]
fn all_published_frames_have_consistent_ranges() {
    let dataset = Dataset::load_dir(data_dir()).unwrap();
    assert_eq!(dataset.frames.len(), 9);

    for frame in &dataset.frames {
        let header1 = dataset
            .header(frame.source_record_id, 1)
            .expect("first header");
        let header2 = dataset
            .header(frame.source_record_id, 2)
            .expect("second header");

        assert_eq!(header1.range, frame.pdu1);
        assert_eq!(header2.range, frame.pdu2);
        assert_eq!(frame.pdu1.symbols, 228);
        assert_eq!(frame.pdu2.symbols, frame.second_header_blocks * 114);
        assert_eq!(frame.code5.symbols, usize::from(frame.code5_words) * 2048);

        let decoded1 = PduHeader::from_words(&header1.words).unwrap();
        let decoded2 = PduHeader::from_words(&header2.words).unwrap();
        assert_eq!(decoded1.entries[0].quantity, frame.code5_words);
        assert_eq!(decoded2.blocks, frame.second_header_blocks);
        assert_eq!(decoded2.entries.len(), frame.second_header_d);

        assert_eq!(frame.pdu1.end.next().unwrap(), frame.code5.start);
        assert_eq!(frame.code5.end.next().unwrap(), frame.pdu2.start);

        assert_eq!(frame.raw_failed_checks, 0);
        assert_eq!(frame.raw_parity_disagreements, 0);
        assert_eq!(frame.changed_bits, 0);
        assert_eq!(frame.final_failed_checks, 0);
        assert_eq!(frame.reencoding_errors, 0);
    }
}

#[test]
fn fully_modelled_frames_rebuild_a_complete_map() {
    let dataset = Dataset::load_dir(data_dir()).unwrap();
    let last = Resource::new(301, 1003).unwrap();
    let mut modelled = 0;

    for frame in &dataset.frames {
        let header1 = PduHeader::from_words(
            &dataset
                .header(frame.source_record_id, 1)
                .expect("first header")
                .words,
        )
        .unwrap();
        let header2 = PduHeader::from_words(
            &dataset
                .header(frame.source_record_id, 2)
                .expect("second header")
                .words,
        )
        .unwrap();

        let known = header2
            .entries
            .iter()
            .all(|entry| working_unit(u16::from(entry.index_8bit)).is_some());
        let ranges = FrameRanges {
            pdu1: frame.pdu1,
            code5: frame.code5,
            pdu2: frame.pdu2,
        };

        if !known {
            let error = build_working_map(&MapInputs {
                header1: &header1,
                header2: &header2,
                pdu1: ranges.pdu1,
                code5: ranges.code5,
                pdu2: ranges.pdu2,
            })
            .unwrap_err();
            assert!(matches!(error, Error::UnsupportedAllocation { .. }));
            continue;
        }

        modelled += 1;
        let map = build_working_map(&MapInputs {
            header1: &header1,
            header2: &header2,
            pdu1: ranges.pdu1,
            code5: ranges.code5,
            pdu2: ranges.pdu2,
        })
        .unwrap();
        assert_eq!(map.total_symbols(), NON_PILOT_TOTAL, "{}", frame.label);
        assert_eq!(
            map.regions.last().unwrap().range.end,
            last,
            "{}",
            frame.label
        );

        if frame.label == "F250" {
            assert_eq!(map.regions.len(), 9);
            assert_eq!(map.regions[7].range.start, Resource::new(211, 973).unwrap());
            assert_eq!(map.regions[7].range.end, Resource::new(300, 95).unwrap());
            assert_eq!(map.regions[8].range.symbols, 1912);
        }
    }

    assert_eq!(modelled, 6, "six frames use only modelled MCS units");
}

#[test]
fn dataset_report_matches_the_published_totals() {
    let report = validate_dataset_dir(data_dir()).unwrap();
    assert_eq!(report.headers, 18);
    assert_eq!(report.frames, 9);
    assert_eq!(report.mcs_pairs, 52);
    assert_eq!(report.coding_blocks, 55);
    assert_eq!(report.code5_words, 35);
    assert_eq!(report.modelled_maps, 6);
    assert_eq!(report.conditional_only_frames.len(), 3);
}

#[test]
fn frozen_pn_alignment_is_reproduced() {
    let pn = Pn15::new();
    assert_eq!(pn.bits().len(), 32_767);
    assert_eq!(pn.components(0), (1, 0));
    assert_eq!(pn.phase_quarter(0), 3);
    assert_eq!(starlink_downlink::grid::pn_index(17, -496).unwrap(), 16);
    assert_eq!(pn.components(16), (1, 1));
    assert_eq!(pn.phase_quarter(16), 0);
}
