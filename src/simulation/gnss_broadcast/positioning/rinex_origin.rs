//! Bind a verified subset back to the original observation record indices.
use super::observations;
use crate::{bits::sha256_hex, simulation::rinex_observations::RinexObservations};
use serde::Serialize;

pub(super) struct Mapping {
    original_sha256: String,
    subset_sha256: String,
    original_epochs: usize,
    indices: Vec<usize>,
}

#[derive(Serialize)]
pub(super) struct Summary {
    original_observation_sha256: String,
    solved_observation_sha256: String,
    original_epochs: usize,
    verified_epochs: usize,
    first_original_epoch: Option<usize>,
    last_original_epoch: Option<usize>,
    provenance: &'static str,
}

impl Mapping {
    pub(super) fn verify(
        subset: &observations::ObservationFile,
        subset_text: &str,
        original_text: &str,
        bds_dual_secondary: Option<observations::BdsSecondary>,
        gps_dual_civil: bool,
    ) -> Result<Self, &'static str> {
        let original = observations::read_with_dual_selection(original_text, bds_dual_secondary, gps_dual_civil)?;
        let indices = subset.original_epoch_indices(&original)?;
        let original_sha256 =
            sha256_hex(original_text.as_bytes()).ok_or("无法计算原始 OBS 摘要")?;
        let subset_sha256 = sha256_hex(subset_text.as_bytes()).ok_or("无法计算裁剪 OBS 摘要")?;
        Ok(Self {
            original_sha256,
            subset_sha256,
            original_epochs: original.epochs.len(),
            indices,
        })
    }

    pub(super) fn summary(&self) -> Summary {
        Summary {
            original_observation_sha256: self.original_sha256.clone(),
            solved_observation_sha256: self.subset_sha256.clone(),
            original_epochs: self.original_epochs,
            verified_epochs: self.indices.len(),
            first_original_epoch: self.indices.first().copied(),
            last_original_epoch: self.indices.last().copied(),
            provenance: "derived",
        }
    }

    pub(super) fn remap(
        &self,
        support: &mut Option<RinexObservations>,
    ) -> Result<(), &'static str> {
        let Some(support) = support else {
            return Ok(());
        };
        if support.observation_sha256 != self.subset_sha256 {
            return Err("定位观测标识未绑定当前 OBS");
        }
        for spans in support.epochs_by_satellite.values_mut() {
            let mut mapped: Vec<[usize; 2]> = Vec::new();
            for &[first, last] in spans.iter() {
                for &index in self
                    .indices
                    .get(first..=last)
                    .ok_or("观测历元序号超出裁剪 OBS")?
                {
                    match mapped.last_mut() {
                        Some(span) if span[1].checked_add(1) == Some(index) => span[1] = index,
                        _ => mapped.push([index, index]),
                    }
                }
            }
            *spans = mapped;
        }
        support.observation_sha256.clone_from(&self.original_sha256);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn remap_preserves_missing_original_epochs() {
        let original_sha = "a".repeat(64);
        let subset_sha = "b".repeat(64);
        let mapping = Mapping {
            original_sha256: original_sha.clone(),
            subset_sha256: subset_sha.clone(),
            original_epochs: 11,
            indices: vec![3, 5, 6, 10],
        };
        let mut supported = Some(RinexObservations {
            observation_sha256: subset_sha,
            epochs_by_satellite: BTreeMap::from([("G13".into(), vec![[0, 2], [3, 3]])]),
        });
        mapping.remap(&mut supported).unwrap();
        let support = supported.as_ref().unwrap();
        assert_eq!(support.observation_sha256, original_sha);
        assert_eq!(
            support.epochs_by_satellite["G13"],
            [[3, 3], [5, 6], [10, 10]]
        );
        assert!(support.valid());
        assert!(mapping.remap(&mut supported).is_err());
    }
}
