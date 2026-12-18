use serde::{Deserialize, Serialize};
use std::path::Path;
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupManifest {
    pub schema_version: u32,
    pub device_serial: String,
    pub storage: String,
    pub lun: u8,
    pub partition: String,
    pub start_sector: u64,
    pub partition_size: u64,
    pub image_file: String,
    pub image_bytes: u64,
    pub sha256: String,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum BackupManifestError {
    #[error("backup manifest version or device identity does not match")]
    IdentityMismatch,
    #[error("backup manifest contains an invalid partition, path, or digest")]
    InvalidManifest,
    #[error("backup file size does not match its manifest")]
    SizeMismatch,
    #[error("backup file SHA-256 does not match its manifest")]
    ChecksumMismatch,
    #[error("backup file could not be read: {0}")]
    Io(String),
}

impl BackupManifest {
    pub fn validate_file(
        &self,
        image: &Path,
        device_serial: &str,
        storage: &str,
        lun: u8,
    ) -> Result<String, BackupManifestError> {
        let image_name = image
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or(BackupManifestError::InvalidManifest)?;
        if self.schema_version != 1
            || self.device_serial != device_serial
            || self.storage != storage
            || self.lun != lun
        {
            return Err(BackupManifestError::IdentityMismatch);
        }
        if !valid_partition_name(&self.partition)
            || self.image_file != image_name
            || self.image_bytes == 0
            || self.partition_size == 0
            || self.image_bytes != self.partition_size
            || self.sha256.len() != 64
            || !self.sha256.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return Err(BackupManifestError::InvalidManifest);
        }
        let metadata =
            std::fs::metadata(image).map_err(|error| BackupManifestError::Io(error.to_string()))?;
        if !metadata.is_file() || metadata.len() != self.image_bytes {
            return Err(BackupManifestError::SizeMismatch);
        }
        let digest = fckmi_security::sha256_file(image)
            .map_err(|error| BackupManifestError::Io(error.to_string()))?;
        if !digest.eq_ignore_ascii_case(&self.sha256) {
            return Err(BackupManifestError::ChecksumMismatch);
        }
        Ok(digest)
    }
}

fn valid_partition_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::SystemTime;

    fn temp_file(contents: &[u8]) -> std::path::PathBuf {
        let nonce = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("fckmi-backup-{nonce}"));
        std::fs::write(&path, contents).unwrap();
        path
    }

    fn manifest(path: &Path, bytes: &[u8]) -> BackupManifest {
        BackupManifest {
            schema_version: 1,
            device_serial: "mido-serial".into(),
            storage: "emmc".into(),
            lun: 0,
            partition: "boot".into(),
            start_sector: 4096,
            partition_size: bytes.len() as u64,
            image_file: path.file_name().unwrap().to_string_lossy().into_owned(),
            image_bytes: bytes.len() as u64,
            sha256: {
                let path = path.to_path_buf();
                fckmi_security::sha256_file(&path).unwrap()
            },
        }
    }

    #[test]
    fn verifies_managed_backup_identity_size_and_digest() {
        let path = temp_file(b"backup bytes");
        let bytes = std::fs::read(&path).unwrap();
        let manifest = manifest(&path, &bytes);
        assert_eq!(
            manifest
                .validate_file(&path, "mido-serial", "emmc", 0)
                .unwrap(),
            manifest.sha256
        );
        assert_eq!(
            manifest.validate_file(&path, "other", "emmc", 0),
            Err(BackupManifestError::IdentityMismatch)
        );
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn detects_backup_tampering() {
        let path = temp_file(b"backup bytes");
        let bytes = std::fs::read(&path).unwrap();
        let mut manifest = manifest(&path, &bytes);
        manifest.sha256 = "0".repeat(64);
        assert_eq!(
            manifest.validate_file(&path, "mido-serial", "emmc", 0),
            Err(BackupManifestError::ChecksumMismatch)
        );
        let _ = std::fs::remove_file(path);
    }
}
