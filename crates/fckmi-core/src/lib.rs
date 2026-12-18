use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionMode {
    Fastboot,
    Edl9008,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Device {
    pub serial: String,
    pub manufacturer: Option<String>,
    pub model: Option<String>,
    pub codename: Option<String>,
    pub soc: Option<String>,
    pub mode: ConnectionMode,
    pub bootloader_unlocked: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlashAction {
    pub partition: String,
    pub image_path: String,
    pub image_size: u64,
    pub expected_sha256: String,
    pub partition_size: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlashPlan {
    pub device_serial: String,
    pub expected_codename: String,
    pub actions: Vec<FlashAction>,
    pub erases_user_data: bool,
    pub dry_run: bool,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum PlanError {
    #[error("Flash plan has no actions")]
    Empty,
    #[error("Device serial is missing")]
    MissingSerial,
    #[error("Expected device codename is missing")]
    MissingCodename,
    #[error("Invalid partition name: {0}")]
    InvalidPartition(String),
    #[error("Image for partition {0} is empty")]
    EmptyImage(String),
    #[error("A valid SHA-256 digest is required for partition {0}")]
    MissingOrInvalidChecksum(String),
    #[error("Image for partition {0} is larger than its partition")]
    ImageTooLarge(String),
    #[error("Partition size for {0} is required before flashing")]
    MissingPartitionSize(String),
    #[error("Image path for partition {0} is missing")]
    MissingImagePath(String),
}

impl FlashPlan {
    pub fn validate(&self) -> Result<(), PlanError> {
        if self.device_serial.trim().is_empty() {
            return Err(PlanError::MissingSerial);
        }
        if self.expected_codename.trim().is_empty() {
            return Err(PlanError::MissingCodename);
        }
        if self.actions.is_empty() {
            return Err(PlanError::Empty);
        }
        for action in &self.actions {
            let valid = !action.partition.is_empty()
                && action
                    .partition
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
            if !valid {
                return Err(PlanError::InvalidPartition(action.partition.clone()));
            }
            if action.image_size == 0 {
                return Err(PlanError::EmptyImage(action.partition.clone()));
            }
            if action.image_path.trim().is_empty() {
                return Err(PlanError::MissingImagePath(action.partition.clone()));
            }
            if action.expected_sha256.len() != 64
                || !action
                    .expected_sha256
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit())
            {
                return Err(PlanError::MissingOrInvalidChecksum(
                    action.partition.clone(),
                ));
            }
            let Some(partition_size) = action.partition_size else {
                return Err(PlanError::MissingPartitionSize(action.partition.clone()));
            };
            if action.image_size > partition_size {
                return Err(PlanError::ImageTooLarge(action.partition.clone()));
            }
        }
        Ok(())
    }

    pub fn confirm_and_validate(&self, device: &Device) -> Result<(), String> {
        self.validate().map_err(|e| e.to_string())?;
        if self.dry_run {
            return Err("Dry-run plans cannot be executed".into());
        }
        if device.serial != self.device_serial {
            return Err("Connected device serial does not match the reviewed plan".into());
        }
        if device.mode != ConnectionMode::Fastboot {
            return Err("This plan requires a Fastboot device".into());
        }
        if device.codename.as_deref() != Some(self.expected_codename.as_str()) {
            return Err("Device codename does not match the reviewed plan".into());
        }
        if device.bootloader_unlocked != Some(true) {
            return Err("Bootloader must be confirmed unlocked before flashing".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan() -> FlashPlan {
        FlashPlan {
            device_serial: "abc".into(),
            expected_codename: "mido".into(),
            actions: vec![FlashAction {
                partition: "boot".into(),
                image_path: "/tmp/boot.img".into(),
                image_size: 10,
                expected_sha256: "a".repeat(64),
                partition_size: Some(100),
            }],
            erases_user_data: false,
            dry_run: true,
        }
    }

    #[test]
    fn rejects_partition_overflow() {
        let mut p = plan();
        p.actions[0].image_size = 101;
        assert_eq!(p.validate(), Err(PlanError::ImageTooLarge("boot".into())));
    }

    #[test]
    fn rejects_shell_metacharacters_in_partition() {
        let mut p = plan();
        p.actions[0].partition = "boot;reboot".into();
        assert!(matches!(p.validate(), Err(PlanError::InvalidPartition(_))));
    }

    #[test]
    fn rejects_missing_partition_bounds() {
        let mut p = plan();
        p.actions[0].partition_size = None;
        assert_eq!(
            p.validate(),
            Err(PlanError::MissingPartitionSize("boot".into()))
        );
    }

    #[test]
    fn rejects_invalid_checksum() {
        let mut p = plan();
        p.actions[0].expected_sha256 = "not-a-digest".into();
        assert_eq!(
            p.validate(),
            Err(PlanError::MissingOrInvalidChecksum("boot".into()))
        );
    }
}
