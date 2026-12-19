use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionMode {
    Fastboot,
    Fastbootd,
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
#[serde(tag = "transport", rename_all = "snake_case")]
pub enum FlashTarget {
    Fastboot,
    Fastbootd,
    Edl {
        loader_path: String,
        storage: String,
        lun: u8,
        start_sector: u64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlashActionKind {
    Flash,
    Erase,
    WipeUserdata,
    SetActiveSlot,
    Reboot,
}

impl Default for FlashActionKind {
    fn default() -> Self {
        Self::Flash
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlashAction {
    #[serde(default)]
    pub kind: FlashActionKind,
    pub target: FlashTarget,
    pub partition: String,
    pub image_path: String,
    pub image_size: u64,
    pub expected_sha256: String,
    pub partition_size: Option<u64>,
    #[serde(default)]
    pub argument: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlashPlan {
    pub device_serial: String,
    pub expected_codename: String,
    pub operation: String,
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
    #[error("Flash plan mixes Fastboot and EDL actions")]
    MixedTransports,
    #[error("Flash plan mixes bootloader Fastboot and Fastbootd actions")]
    MixedFastbootModes,
    #[error("EDL action for partition {0} is missing its programmer or storage type")]
    InvalidEdlTarget(String),
    #[error("EDL execution requires explicit owner confirmation of the planned device identity")]
    EdlIdentityNotConfirmed,
    #[error("The device profile does not allow this write operation")]
    OperationNotAllowed,
    #[error("Dry-run plans cannot be executed")]
    DryRunExecution,
    #[error("Connected device serial does not match the reviewed plan")]
    SerialMismatch,
}

impl FlashPlan {
    pub fn validate(&self) -> Result<(), PlanError> {
        if self.device_serial.trim().is_empty() {
            return Err(PlanError::MissingSerial);
        }
        if self.expected_codename.trim().is_empty() {
            return Err(PlanError::MissingCodename);
        }
        if !matches!(
            self.operation.as_str(),
            "fastboot.flash"
                | "fastboot.flash_rom"
                | "fastboot.fastbootd_flash"
                | "edl.flash"
                | "edl.restore"
        ) {
            return Err(PlanError::OperationNotAllowed);
        }
        if self.actions.is_empty() {
            return Err(PlanError::Empty);
        }
        let actual_data_loss = self.actions.iter().any(|action| {
            matches!(action.kind, FlashActionKind::WipeUserdata)
                || (matches!(action.kind, FlashActionKind::Erase | FlashActionKind::Flash)
                    && action.partition.eq_ignore_ascii_case("userdata"))
        });
        if actual_data_loss != self.erases_user_data {
            return Err(PlanError::OperationNotAllowed);
        }
        let has_fastboot = self.actions.iter().any(|action| {
            matches!(
                action.target,
                FlashTarget::Fastboot | FlashTarget::Fastbootd
            )
        });
        let has_bootloader_fastboot = self
            .actions
            .iter()
            .any(|action| matches!(action.target, FlashTarget::Fastboot));
        let has_fastbootd = self
            .actions
            .iter()
            .any(|action| matches!(action.target, FlashTarget::Fastbootd));
        let has_edl = self
            .actions
            .iter()
            .any(|action| matches!(action.target, FlashTarget::Edl { .. }));
        if has_fastboot && has_edl {
            return Err(PlanError::MixedTransports);
        }
        if has_bootloader_fastboot && has_fastbootd {
            return Err(PlanError::MixedFastbootModes);
        }
        for action in &self.actions {
            let target_matches_operation = match &action.target {
                FlashTarget::Fastboot => {
                    matches!(
                        self.operation.as_str(),
                        "fastboot.flash" | "fastboot.flash_rom"
                    )
                }
                FlashTarget::Fastbootd => self.operation == "fastboot.fastbootd_flash",
                FlashTarget::Edl { .. } => {
                    matches!(self.operation.as_str(), "edl.flash" | "edl.restore")
                }
            };
            if !target_matches_operation {
                return Err(PlanError::OperationNotAllowed);
            }
            let partition_command = matches!(
                action.kind,
                FlashActionKind::Flash | FlashActionKind::Erase | FlashActionKind::WipeUserdata
            );
            let valid_partition = !action.partition.is_empty()
                && action
                    .partition
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
            if partition_command && !valid_partition {
                return Err(PlanError::InvalidPartition(action.partition.clone()));
            }
            if matches!(
                action.kind,
                FlashActionKind::Erase | FlashActionKind::WipeUserdata
            ) && matches!(action.target, FlashTarget::Edl { .. })
            {
                return Err(PlanError::OperationNotAllowed);
            }
            if matches!(action.kind, FlashActionKind::WipeUserdata)
                && (!self.erases_user_data || !action.partition.eq_ignore_ascii_case("userdata"))
            {
                return Err(PlanError::OperationNotAllowed);
            }
            if matches!(action.kind, FlashActionKind::SetActiveSlot)
                && (!matches!(
                    action.target,
                    FlashTarget::Fastboot | FlashTarget::Fastbootd
                ) || action.partition != "slot"
                    || !matches!(action.argument.as_deref(), Some("a" | "b")))
            {
                return Err(PlanError::OperationNotAllowed);
            }
            if matches!(action.kind, FlashActionKind::Reboot)
                && (!matches!(
                    action.target,
                    FlashTarget::Fastboot | FlashTarget::Fastbootd
                ) || action.partition != "reboot"
                    || !matches!(
                        action.argument.as_deref(),
                        Some("system" | "bootloader" | "fastboot" | "recovery")
                    ))
            {
                return Err(PlanError::OperationNotAllowed);
            }
            if !matches!(action.kind, FlashActionKind::Flash)
                && (action.image_size != 0
                    || !action.image_path.is_empty()
                    || !action.expected_sha256.is_empty())
            {
                return Err(PlanError::OperationNotAllowed);
            }
            if let FlashTarget::Edl {
                loader_path,
                storage,
                ..
            } = &action.target
            {
                if loader_path.trim().is_empty()
                    || !matches!(storage.as_str(), "emmc" | "ufs" | "nvme" | "nand")
                {
                    return Err(PlanError::InvalidEdlTarget(action.partition.clone()));
                }
            }
            if !matches!(action.kind, FlashActionKind::Flash) {
                if matches!(
                    action.kind,
                    FlashActionKind::Erase | FlashActionKind::WipeUserdata
                ) && action.partition_size.is_none_or(|size| size == 0)
                {
                    return Err(PlanError::MissingPartitionSize(action.partition.clone()));
                }
                if matches!(
                    action.kind,
                    FlashActionKind::SetActiveSlot | FlashActionKind::Reboot
                ) && action.partition_size.is_some()
                {
                    return Err(PlanError::OperationNotAllowed);
                }
                continue;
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

    pub fn confirm_and_validate(
        &self,
        device: &Device,
        allowed_operations: &[String],
    ) -> Result<(), String> {
        self.validate().map_err(|e| e.to_string())?;
        if !allowed_operations
            .iter()
            .any(|operation| operation == &self.operation)
            || !matches!(
                self.operation.as_str(),
                "fastboot.flash" | "fastboot.flash_rom"
            )
        {
            return Err(PlanError::OperationNotAllowed.to_string());
        }
        if self
            .actions
            .iter()
            .any(|action| !matches!(action.target, FlashTarget::Fastboot))
        {
            return Err("This execution path accepts Fastboot actions only".into());
        }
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

    pub fn confirm_fastbootd_and_validate(
        &self,
        device: &Device,
        allowed_operations: &[String],
    ) -> Result<(), String> {
        self.validate().map_err(|error| error.to_string())?;
        if self.operation != "fastboot.fastbootd_flash"
            || !allowed_operations
                .iter()
                .any(|operation| operation == &self.operation)
            || self
                .actions
                .iter()
                .any(|action| !matches!(action.target, FlashTarget::Fastbootd))
        {
            return Err(PlanError::OperationNotAllowed.to_string());
        }
        if self.dry_run || device.mode != ConnectionMode::Fastbootd {
            return Err("This plan requires an active Fastbootd session".into());
        }
        if device.serial != self.device_serial {
            return Err("Connected device serial does not match the reviewed plan".into());
        }
        if device.codename.as_deref() != Some(self.expected_codename.as_str()) {
            return Err("Device codename does not match the reviewed plan".into());
        }
        if device.bootloader_unlocked != Some(true) {
            return Err("Bootloader must be confirmed unlocked before flashing".into());
        }
        Ok(())
    }

    pub fn confirm_edl_and_validate(
        &self,
        connected_serial: &str,
        confirmed_codename: &str,
        allowed_operations: &[String],
    ) -> Result<(), PlanError> {
        self.validate()?;
        if self.dry_run {
            return Err(PlanError::DryRunExecution);
        }
        if connected_serial != self.device_serial {
            return Err(PlanError::SerialMismatch);
        }
        if self.expected_codename != confirmed_codename {
            return Err(PlanError::EdlIdentityNotConfirmed);
        }
        if !allowed_operations
            .iter()
            .any(|operation| operation == &self.operation)
            || !matches!(self.operation.as_str(), "edl.flash" | "edl.restore")
        {
            return Err(PlanError::OperationNotAllowed);
        }
        if self
            .actions
            .iter()
            .any(|action| !matches!(action.target, FlashTarget::Edl { .. }))
        {
            return Err(PlanError::MixedTransports);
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
            operation: "fastboot.flash".into(),
            actions: vec![FlashAction {
                kind: FlashActionKind::Flash,
                target: FlashTarget::Fastboot,
                partition: "boot".into(),
                image_path: "/tmp/boot.img".into(),
                image_size: 10,
                expected_sha256: "a".repeat(64),
                partition_size: Some(100),
                argument: None,
            }],
            erases_user_data: false,
            dry_run: true,
        }
    }

    fn edl_plan() -> FlashPlan {
        let mut plan = plan();
        plan.actions[0].target = FlashTarget::Edl {
            loader_path: "/authorized/test-loader.elf".into(),
            storage: "emmc".into(),
            lun: 0,
            start_sector: 4096,
        };
        plan.operation = "edl.flash".into();
        plan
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

    #[test]
    fn rejects_mixed_transport_actions() {
        let mut plan = plan();
        let mut edl = plan.actions[0].clone();
        edl.target = FlashTarget::Edl {
            loader_path: "/authorized/test-loader.elf".into(),
            storage: "emmc".into(),
            lun: 0,
            start_sector: 4096,
        };
        plan.actions.push(edl);
        assert_eq!(plan.validate(), Err(PlanError::MixedTransports));
    }

    #[test]
    fn edl_execution_uses_shared_plan_and_requires_model_confirmation() {
        let mut plan = edl_plan();
        assert_eq!(
            plan.confirm_edl_and_validate("abc", "mido", &["edl.flash".into()]),
            Err(PlanError::DryRunExecution)
        );
        plan.dry_run = false;
        assert_eq!(
            plan.confirm_edl_and_validate("abc", "other", &["edl.flash".into()]),
            Err(PlanError::EdlIdentityNotConfirmed)
        );
        assert!(plan
            .confirm_edl_and_validate("abc", "mido", &["edl.flash".into()])
            .is_ok());
        assert_eq!(
            plan.confirm_edl_and_validate("other", "mido", &["edl.flash".into()]),
            Err(PlanError::SerialMismatch)
        );
    }

    #[test]
    fn stock_fastboot_side_effects_are_typed_and_require_consistent_bounds() {
        let mut wipe = plan();
        wipe.operation = "fastboot.flash_rom".into();
        wipe.actions[0] = FlashAction {
            kind: FlashActionKind::WipeUserdata,
            target: FlashTarget::Fastboot,
            partition: "userdata".into(),
            image_path: String::new(),
            image_size: 0,
            expected_sha256: String::new(),
            partition_size: Some(1024),
            argument: None,
        };
        wipe.erases_user_data = true;
        assert!(wipe.validate().is_ok());
        wipe.erases_user_data = false;
        assert_eq!(wipe.validate(), Err(PlanError::OperationNotAllowed));

        let mut slot = plan();
        slot.operation = "fastboot.flash_rom".into();
        slot.actions[0] = FlashAction {
            kind: FlashActionKind::SetActiveSlot,
            target: FlashTarget::Fastboot,
            partition: "slot".into(),
            image_path: String::new(),
            image_size: 0,
            expected_sha256: String::new(),
            partition_size: None,
            argument: Some("current".into()),
        };
        assert_eq!(slot.validate(), Err(PlanError::OperationNotAllowed));

        let mut edl_erase = plan();
        edl_erase.operation = "edl.flash".into();
        edl_erase.actions[0] = FlashAction {
            kind: FlashActionKind::Erase,
            target: FlashTarget::Edl {
                loader_path: "/authorized/test-loader.elf".into(),
                storage: "emmc".into(),
                lun: 0,
                start_sector: 4096,
            },
            partition: "userdata".into(),
            image_path: String::new(),
            image_size: 0,
            expected_sha256: String::new(),
            partition_size: Some(1024),
            argument: None,
        };
        edl_erase.erases_user_data = true;
        assert_eq!(edl_erase.validate(), Err(PlanError::OperationNotAllowed));
    }
}
