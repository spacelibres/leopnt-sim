//! Verify which decoded PSS sample picks are covered by a supplied emission witness.
use super::{counter, Broadcast, CaptureBinding};
use crate::bits::{parse_hex_bytes, sha256_hex};
use serde::{Deserialize, Deserializer};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Evidence {
    pub(super) source: String,
    pub(super) evidence_sha256: String,
    reference_dataset_sha512: String,
    rover_dataset_sha512: String,
    frames: Vec<Frame>,
    artifact_format: Option<Format>,
}

#[derive(Deserialize)]
enum Format {
    #[serde(rename = "leopnt.ku-emission-sample-binding/v1")]
    SampleBinding,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Frame {
    allocation_sha256: String,
    fleet_number: u64,
    frame_counter: u64,
    message_gps_ns: String,
}

#[derive(Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct FrameIdentity {
    allocation: [u8; 32],
    fleet: u64,
    counter: u64,
    message_gps_ns: u64,
}

impl FrameIdentity {
    pub(super) fn from_broadcast(key: Broadcast<'_>) -> Option<Self> {
        if key.allocation.len() != 64
            || !key.allocation.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return None;
        }
        Some(Self {
            allocation: parse_hex_bytes(key.allocation).ok()?.try_into().ok()?,
            fleet: key.fleet,
            counter: key.counter,
            message_gps_ns: key.message_gps_ns,
        })
    }
}

impl Frame {
    pub(super) fn identity(&self) -> Option<FrameIdentity> {
        FrameIdentity::from_broadcast(Broadcast {
            allocation: &self.allocation_sha256,
            fleet: self.fleet_number,
            counter: self.frame_counter,
            message_gps_ns: self.message_gps_ns.parse().ok()?,
        })
    }
}

fn decimal_sample<'de, D: Deserializer<'de>>(decoder: D) -> Result<u64, D::Error> {
    let text = String::deserialize(decoder)?;
    if text.bytes().all(|byte| byte.is_ascii_digit()) {
        if let Ok(sample) = text.parse() {
            return Ok(sample);
        }
    }
    Err(serde::de::Error::custom("expected a decimal sample index"))
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Address {
    #[serde(deserialize_with = "decimal_sample")]
    segment_start: u64,
    channel_index: u64,
    #[serde(deserialize_with = "decimal_sample")]
    storage_index: u64,
}

impl Address {
    pub(super) fn new(segment_start: u64, channel_index: u64, storage_index: u64) -> Self {
        Self {
            segment_start,
            channel_index,
            storage_index,
        }
    }

    pub(super) fn from_packet(packet: &Value) -> Option<Self> {
        Some(Self::new(
            counter(&packet["capture_segment_start"])?,
            counter(&packet["channel_index"])?,
            counter(&packet["storage_index"])?,
        ))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Witness {
    schema: Format,
    reference: CaptureBinding,
    rover: CaptureBinding,
    frames: Vec<WitnessFrame>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WitnessFrame {
    broadcast: Frame,
    reference: Address,
    rover: Address,
}

pub(super) struct Frames {
    sample_bound: bool,
    entries: BTreeMap<FrameIdentity, Option<[Address; 2]>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PairMatch {
    Unlisted,
    IdentityOnly,
    SampleAddressMismatch,
    SampleBound,
}

impl PairMatch {
    pub(super) fn agrees(self, diagnostic: bool) -> bool {
        self == Self::SampleBound || (diagnostic && self == Self::IdentityOnly)
    }
}

impl Frames {
    pub(super) fn sample_bound(&self) -> bool {
        self.sample_bound
    }

    pub(super) fn scope(&self) -> &'static str {
        if self.sample_bound {
            "sample_binding"
        } else {
            "diagnostic_identity_only"
        }
    }

    pub(super) fn compare_pair(
        &self,
        key: Broadcast<'_>,
        addresses: [Option<Address>; 2],
    ) -> PairMatch {
        let entry = FrameIdentity::from_broadcast(key).and_then(|key| self.entries.get(&key));
        match entry {
            None => PairMatch::Unlisted,
            Some(None) => PairMatch::IdentityOnly,
            Some(Some(expected)) if expected.map(Some) == addresses => PairMatch::SampleBound,
            Some(Some(_)) => PairMatch::SampleAddressMismatch,
        }
    }
}

pub(super) struct VerificationError {
    pub(super) reason: &'static str,
    pub(super) digest_verified: bool,
}

impl Evidence {
    fn identities(
        &self,
        reference: &str,
        other: &str,
    ) -> Option<BTreeMap<FrameIdentity, Option<[Address; 2]>>> {
        if self.source.trim().is_empty()
            || self.evidence_sha256.len() != 64
            || !self
                .evidence_sha256
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit())
            || !self
                .reference_dataset_sha512
                .eq_ignore_ascii_case(reference)
            || !self.rover_dataset_sha512.eq_ignore_ascii_case(other)
            || self.frames.is_empty()
        {
            return None;
        }
        let mut entries = BTreeMap::new();
        for frame in &self.frames {
            if entries.insert(frame.identity()?, None).is_some() {
                return None;
            }
        }
        Some(entries)
    }

    pub(super) fn verify(
        &self,
        artifact: Option<&[u8]>,
        captures: [(&str, &str); 2],
    ) -> Result<Frames, VerificationError> {
        let unverified_digest = |reason| VerificationError {
            reason,
            digest_verified: false,
        };
        let checked_digest = |reason| VerificationError {
            reason,
            digest_verified: true,
        };
        let mut entries = self
            .identities(captures[0].0, captures[1].0)
            .ok_or_else(|| unverified_digest("invalid_common_emission_evidence"))?;
        let artifact =
            artifact.ok_or_else(|| unverified_digest("common_emission_artifact_unavailable"))?;
        if artifact.is_empty()
            || !sha256_hex(artifact)
                .is_some_and(|hash| hash.eq_ignore_ascii_case(&self.evidence_sha256))
        {
            return Err(unverified_digest(
                "common_emission_artifact_digest_mismatch",
            ));
        }
        let Some(Format::SampleBinding) = self.artifact_format else {
            return Ok(Frames {
                sample_bound: false,
                entries,
            });
        };

        let invalid = || checked_digest("invalid_common_emission_sample_binding");
        let Witness {
            schema: Format::SampleBinding,
            reference,
            rover,
            frames,
        } = serde_json::from_slice(artifact).map_err(|_| invalid())?;
        if ![reference, rover]
            .into_iter()
            .zip(captures)
            .all(|(binding, (iq, metadata))| binding.matches(iq, metadata))
        {
            return Err(checked_digest(
                "common_emission_sample_binding_capture_mismatch",
            ));
        }
        if frames.len() != entries.len() {
            return Err(invalid());
        }
        let mut samples = [BTreeSet::new(), BTreeSet::new()];
        for frame in frames {
            let key = frame.broadcast.identity().ok_or_else(invalid)?;
            let entry = entries.get_mut(&key).ok_or_else(invalid)?;
            let addresses = [frame.reference, frame.rover];
            if entry.is_some()
                || addresses.iter().zip(&mut samples).any(|(address, picks)| {
                    address.storage_index < address.segment_start
                        || !picks.insert((address.channel_index, address.storage_index))
                })
            {
                return Err(invalid());
            }
            *entry = Some(addresses);
        }
        Ok(Frames {
            sample_bound: true,
            entries,
        })
    }
}
