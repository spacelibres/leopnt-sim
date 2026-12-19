//! File receipt declarations for causal RINEX replay.
use crate::bits::format_hex_bytes;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Manifest {
    schema: String,
    time_source: String,
    #[serde(default)]
    diagnostic: bool,
    files: Vec<FileReceipt>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct FileReceipt {
    sha256: String,
    available_gps_s: Option<f64>,
}

#[derive(Serialize)]
pub(super) struct Coverage {
    time_source: String,
    diagnostic: bool,
    files: Vec<FileReceipt>,
    excluded_files_without_receipt: usize,
    epochs_without_reception_time: usize,
}

impl Manifest {
    pub(super) fn validate(&self, navigation: &[String]) -> Result<(), String> {
        if self.schema != "leopnt.rinex-navigation-receipts/v1"
            || self.time_source.trim().is_empty()
            || self.files.len() != navigation.len()
        {
            return Err("星历收件清单须有时标来源，并按顺序覆盖全部 NAV 文件".into());
        }
        for (index, (receipt, text)) in self.files.iter().zip(navigation).enumerate() {
            let digest = format_hex_bytes(&Sha256::digest(text.as_bytes()));
            if !digest.eq_ignore_ascii_case(&receipt.sha256) {
                return Err(format!("第 {} 份 NAV 的 SHA-256 与星历收件清单不一致", index + 1));
            }
            if receipt.available_gps_s.is_some_and(|time| !time.is_finite() || time < 0.0) {
                return Err(format!("第 {} 份 NAV 的可用时刻须为非负 GPS 秒，未知填 null", index + 1));
            }
        }
        Ok(())
    }

    pub(super) fn available(&self, index: usize) -> Option<f64> {
        self.files[index].available_gps_s
    }

    pub(super) fn coverage(&self, epochs_without_reception_time: usize) -> Coverage {
        Coverage {
            time_source: self.time_source.clone(),
            diagnostic: self.diagnostic,
            files: self.files.clone(),
            excluded_files_without_receipt: self.files.iter().filter(|receipt| receipt.available_gps_s.is_none()).count(),
            epochs_without_reception_time,
        }
    }
}
