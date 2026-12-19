use fckmi_core::{ConnectionMode, Device, FlashAction, FlashActionKind, FlashPlan, FlashTarget};
use std::{path::PathBuf, process::Command};
use thiserror::Error;

pub mod rom_preflight;
pub mod rom_script;

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FastbootLayoutFacts {
    pub product: Option<String>,
    pub is_userspace: Option<bool>,
    pub current_slot: Option<String>,
    pub slot_count: Option<u8>,
    pub secure: Option<bool>,
    pub unlocked: Option<bool>,
    pub anti_rollback_index: Option<u32>,
    pub partitions: Vec<FastbootPartitionFacts>,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FastbootPartitionFacts {
    pub name: String,
    pub size_bytes: Option<u64>,
    pub has_slot: Option<bool>,
    pub is_logical: Option<bool>,
    pub partition_type: Option<String>,
}

/// Build a review-only Fastboot ROM plan from parsed literal script actions.
/// `partition_size` must return a live value from the connected bootloader;
/// callers must not substitute profile defaults when it fails.
pub fn build_rom_flash_plan(
    serial: String,
    codename: String,
    operation: String,
    target: FlashTarget,
    actions: &[rom_script::ScriptFlashAction],
    _allowed_partitions: &[String],
    mut partition_size: impl FnMut(&str) -> Result<u64, String>,
) -> Result<FlashPlan, String> {
    if serial.trim().is_empty() {
        return Err("Fastboot serial is missing".into());
    }
    if actions.is_empty() {
        return Err("ROM script contains no supported flash actions".into());
    }
    let mut flash_actions = Vec::with_capacity(actions.len());
    let mut erases_user_data = false;
    for action in actions {
        erases_user_data |= action.partition.eq_ignore_ascii_case("userdata")
            || action.kind == FlashActionKind::WipeUserdata;
        if action.product_guard.as_deref() != Some(codename.as_str()) {
            return Err(format!(
                "Script line {} does not guard the connected product {codename}",
                action.line
            ));
        }
        // Review-plan construction is read-only. Live partition sizes are
        // still mandatory; the executor rechecks profile grants before writes.
        let mut image_path = String::new();
        let mut image_size = 0;
        let mut expected_sha256 = String::new();
        let bound = match action.kind {
            FlashActionKind::Flash => {
                let metadata = std::fs::metadata(&action.image_path)
                    .map_err(|error| format!("{}: {error}", action.image_path.display()))?;
                if !metadata.is_file() || metadata.len() == 0 {
                    return Err(format!("Image for {} is empty", action.partition));
                }
                image_path = action.image_path.to_string_lossy().into_owned();
                image_size = metadata.len();
                expected_sha256 = fckmi_security::sha256_file(&action.image_path)
                    .map_err(|error| format!("{}: {error}", action.image_path.display()))?;
                Some(partition_size(&action.partition).map_err(|error| {
                    format!("Cannot safely prepare {}: {error}", action.partition)
                })?)
            }
            FlashActionKind::Erase | FlashActionKind::WipeUserdata => {
                Some(partition_size(&action.partition).map_err(|error| {
                    format!(
                        "Cannot safely prepare erase of {}: {error}",
                        action.partition
                    )
                })?)
            }
            FlashActionKind::SetActiveSlot | FlashActionKind::Reboot => None,
        };
        flash_actions.push(fckmi_core::FlashAction {
            kind: action.kind,
            target: target.clone(),
            partition: action.partition.clone(),
            image_path,
            image_size,
            expected_sha256,
            partition_size: bound,
            argument: action.argument.clone(),
        });
    }
    let plan = FlashPlan {
        device_serial: serial,
        expected_codename: codename,
        operation,
        actions: flash_actions,
        erases_user_data,
        dry_run: true,
    };
    plan.validate().map_err(|error| error.to_string())?;
    Ok(plan)
}

#[derive(Debug, Error)]
pub enum FastbootError {
    #[error("fastboot executable was not found; install official Android SDK Platform-Tools")]
    Missing,
    #[error("fastboot failed: {0}")]
    Failed(String),
    #[error("invalid UTF-8 from fastboot")]
    Encoding,
}

#[derive(Debug, Clone)]
pub struct Fastboot {
    executable: PathBuf,
}

struct ExecutionPolicy<'a> {
    allowed_operations: &'a [String],
    allowed_partitions: &'a [String],
}

impl Fastboot {
    pub fn discover() -> Result<Self, FastbootError> {
        let name = if cfg!(windows) {
            "fastboot.exe"
        } else {
            "fastboot"
        };
        let path = std::env::var_os("FCKMI_FASTBOOT")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(name));
        let ok = if path.components().count() > 1 {
            path.is_file()
        } else {
            Command::new(&path)
                .arg("--version")
                .output()
                .is_ok_and(|output| output.status.success())
        };
        if ok {
            Ok(Self { executable: path })
        } else {
            Err(FastbootError::Missing)
        }
    }

    fn run(&self, args: &[&str]) -> Result<String, FastbootError> {
        let output = Command::new(&self.executable)
            .args(args)
            .output()
            .map_err(|_| FastbootError::Missing)?;
        let stdout = String::from_utf8(output.stdout).map_err(|_| FastbootError::Encoding)?;
        let stderr = String::from_utf8_lossy(&output.stderr);
        if !output.status.success() {
            return Err(FastbootError::Failed(stderr.trim().to_owned()));
        }
        Ok(format!("{stdout}{stderr}"))
    }

    pub fn enumerate(&self) -> Result<Vec<Device>, FastbootError> {
        let output = self.run(&["devices", "-l"])?;
        Ok(output
            .lines()
            .filter_map(|line| {
                let mut fields = line.split_whitespace();
                let serial = fields.next()?;
                if fields.next()? != "fastboot" {
                    return None;
                }
                Some(Device {
                    serial: serial.into(),
                    manufacturer: None,
                    model: None,
                    codename: None,
                    soc: None,
                    mode: ConnectionMode::Fastboot,
                    bootloader_unlocked: None,
                })
            })
            .collect())
    }

    pub fn getvar(&self, serial: &str, key: &str) -> Result<String, FastbootError> {
        if serial.trim().is_empty()
            || !key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b':')
        {
            return Err(FastbootError::Failed("invalid query".into()));
        }
        self.run(&["-s", serial, "getvar", key])
    }

    /// Read the bootloader lock state. Older Xiaomi bootloaders may leave
    /// `getvar unlocked` empty, so callers may use the read-only OEM info query.
    pub fn device_unlocked(&self, serial: &str) -> Result<Option<bool>, FastbootError> {
        if serial.trim().is_empty() {
            return Err(FastbootError::Failed("invalid device serial".into()));
        }
        if let Ok(output) = self.getvar(serial, "unlocked") {
            if let Some(unlocked) = parse_unlocked(&output) {
                return Ok(Some(unlocked));
            }
        }
        let output = self.run(&["-s", serial, "oem", "device-info"])?;
        Ok(parse_unlocked(&output))
    }

    pub fn is_fastbootd(&self, serial: &str) -> Result<bool, FastbootError> {
        let output = self.getvar(serial, "is-userspace")?;
        Ok(parse_is_userspace(&output).unwrap_or(false))
    }

    pub fn partition_size(&self, serial: &str, partition: &str) -> Result<u64, FastbootError> {
        if partition.is_empty()
            || !partition
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            return Err(FastbootError::Failed("invalid partition name".into()));
        }
        let key = format!("partition-size:{partition}");
        let output = self.getvar(serial, &key)?;
        let value = output
            .lines()
            .find_map(|line| line.rsplit_once(':').map(|(_, value)| value.trim()))
            .ok_or_else(|| {
                FastbootError::Failed("device did not return a partition size".into())
            })?;
        let size = value
            .strip_prefix("0x")
            .or_else(|| value.strip_prefix("0X"))
            .and_then(|hex| u64::from_str_radix(hex, 16).ok())
            .or_else(|| value.parse::<u64>().ok())
            .filter(|size| *size > 0)
            .ok_or_else(|| {
                FastbootError::Failed("device returned an invalid partition size".into())
            })?;
        Ok(size)
    }

    /// Read live partitioning and bootloader facts using only Fastboot getvar.
    /// Unsupported or empty variables remain `None`; this method never
    /// promotes a device profile's unknown values or writes to the device.
    pub fn inspect_layout(
        &self,
        serial: &str,
        partitions: &[String],
    ) -> Result<FastbootLayoutFacts, FastbootError> {
        if serial.trim().is_empty() {
            return Err(FastbootError::Failed("invalid device serial".into()));
        }
        // One `getvar all` request avoids dozens of subprocesses for the table.
        // Individual variables absent from this response remain unknown.
        let output = self.getvar(serial, "all")?;
        let get = |key: &str| parse_getvar(&output, key);
        let partition_facts = partitions
            .iter()
            .filter(|partition| {
                !partition.is_empty()
                    && partition
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
            })
            .map(|name| {
                let size_bytes = get(&format!("partition-size:{name}")).and_then(parse_size);
                let has_slot = get(&format!("has-slot:{name}")).and_then(parse_boolean);
                let is_logical = get(&format!("is-logical:{name}")).and_then(parse_boolean);
                let partition_type = get(&format!("partition-type:{name}"));
                FastbootPartitionFacts {
                    name: name.clone(),
                    size_bytes,
                    has_slot,
                    is_logical,
                    partition_type,
                }
            })
            .collect();
        Ok(FastbootLayoutFacts {
            product: get("product"),
            is_userspace: get("is-userspace").and_then(parse_boolean),
            current_slot: get("current-slot")
                .filter(|value| matches!(value.as_str(), "a" | "b" | "_a" | "_b")),
            slot_count: get("slot-count").and_then(|value| value.parse().ok()),
            secure: get("secure").and_then(parse_boolean),
            unlocked: get("unlocked").and_then(parse_boolean),
            anti_rollback_index: get("anti").and_then(|value| parse_index(&value)),
            partitions: partition_facts,
        })
    }

    pub fn execute_confirmed(
        &self,
        plan: &FlashPlan,
        device: &Device,
        user_confirmed: bool,
    ) -> Result<Vec<String>, FastbootError> {
        self.execute_confirmed_with_system_progress(
            plan,
            device,
            user_confirmed,
            |_, _, _, _, _| {},
        )
    }

    pub fn execute_confirmed_with_system_progress(
        &self,
        plan: &FlashPlan,
        device: &Device,
        user_confirmed: bool,
        progress: impl FnMut(usize, usize, &FlashAction, &str, Option<&str>),
    ) -> Result<Vec<String>, FastbootError> {
        self.execute_confirmed_with_progress(
            plan,
            device,
            user_confirmed,
            |serial, action| self.run_action(serial, action),
            progress,
        )
    }

    fn run_action(&self, serial: &str, action: &FlashAction) -> Result<String, FastbootError> {
        let mut command = Command::new(&self.executable);
        command.args(["-s", serial]);
        match action.kind {
            FlashActionKind::Flash => {
                command.args(["flash", action.partition.as_str()]);
                command.arg(&action.image_path);
            }
            FlashActionKind::Erase => {
                command.args(["erase", action.partition.as_str()]);
            }
            FlashActionKind::WipeUserdata => {
                command.arg("-w");
            }
            FlashActionKind::SetActiveSlot => {
                command.args(["set_active", action.argument.as_deref().unwrap_or_default()]);
            }
            FlashActionKind::Reboot => {
                command.arg("reboot");
                if let Some(mode) = action.argument.as_deref().filter(|mode| *mode != "system") {
                    command.arg(mode);
                }
            }
        }
        let output = command.output().map_err(|_| FastbootError::Missing)?;
        if !output.status.success() {
            return Err(FastbootError::Failed(
                String::from_utf8_lossy(&output.stderr).trim().to_owned(),
            ));
        }
        Ok(String::from_utf8_lossy(&output.stdout).to_string())
    }

    /// Execute a reviewed plan through an injected command function. The same
    /// validation and all-image preflight used by production runs before the
    /// first command is invoked, making it suitable for deterministic tests.
    pub fn execute_confirmed_with(
        &self,
        plan: &FlashPlan,
        device: &Device,
        user_confirmed: bool,
        command: impl FnMut(&str, &FlashAction) -> Result<String, FastbootError>,
    ) -> Result<Vec<String>, FastbootError> {
        self.execute_confirmed_with_progress(
            plan,
            device,
            user_confirmed,
            command,
            |_, _, _, _, _| {},
        )
    }

    /// Same validation as `execute_confirmed_with`, with per-action lifecycle
    /// notifications for operation progress and diagnostics.
    pub fn execute_confirmed_with_progress(
        &self,
        plan: &FlashPlan,
        device: &Device,
        user_confirmed: bool,
        command: impl FnMut(&str, &FlashAction) -> Result<String, FastbootError>,
        progress: impl FnMut(usize, usize, &FlashAction, &str, Option<&str>),
    ) -> Result<Vec<String>, FastbootError> {
        let profile = fckmi_devices::profile(&plan.expected_codename)
            .ok_or_else(|| FastbootError::Failed("device profile is not available".into()))?;
        self.execute_confirmed_with_policy_progress(
            plan,
            device,
            user_confirmed,
            &ExecutionPolicy {
                allowed_operations: &profile.allowed_operations,
                allowed_partitions: &profile.allowed_partitions,
            },
            command,
            progress,
        )
    }

    #[cfg(test)]
    fn execute_confirmed_with_policy(
        &self,
        plan: &FlashPlan,
        device: &Device,
        user_confirmed: bool,
        allowed_operations: &[String],
        allowed_partitions: &[String],
        command: impl FnMut(&str, &FlashAction) -> Result<String, FastbootError>,
    ) -> Result<Vec<String>, FastbootError> {
        self.execute_confirmed_with_policy_progress(
            plan,
            device,
            user_confirmed,
            &ExecutionPolicy {
                allowed_operations,
                allowed_partitions,
            },
            command,
            |_, _, _, _, _| {},
        )
    }

    fn execute_confirmed_with_policy_progress(
        &self,
        plan: &FlashPlan,
        device: &Device,
        user_confirmed: bool,
        policy: &ExecutionPolicy<'_>,
        mut command: impl FnMut(&str, &FlashAction) -> Result<String, FastbootError>,
        mut progress: impl FnMut(usize, usize, &FlashAction, &str, Option<&str>),
    ) -> Result<Vec<String>, FastbootError> {
        if !user_confirmed {
            return Err(FastbootError::Failed(
                "explicit owner confirmation is required".into(),
            ));
        }
        if !policy
            .allowed_operations
            .iter()
            .any(|operation| operation == &plan.operation)
            || (plan.operation == "fastboot.fastbootd_flash"
                && fckmi_devices::profile(&plan.expected_codename)
                    .is_none_or(|profile| profile.fastbootd != "yes"))
            || plan.actions.iter().any(|action| {
                let required_operation = match action.kind {
                    FlashActionKind::Flash => plan.operation.as_str(),
                    FlashActionKind::Erase => "fastboot.erase",
                    FlashActionKind::WipeUserdata => "fastboot.wipe_data",
                    FlashActionKind::SetActiveSlot => "fastboot.set_active",
                    FlashActionKind::Reboot => "fastboot.reboot",
                };
                !policy
                    .allowed_operations
                    .iter()
                    .any(|operation| operation == required_operation)
                    || (matches!(
                        action.kind,
                        FlashActionKind::Flash
                            | FlashActionKind::Erase
                            | FlashActionKind::WipeUserdata
                    ) && !policy
                        .allowed_partitions
                        .iter()
                        .any(|partition| partition.eq_ignore_ascii_case(&action.partition)))
            })
        {
            return Err(FastbootError::Failed(
                "write is not allowed by the device profile".into(),
            ));
        }
        match plan.operation.as_str() {
            "fastboot.fastbootd_flash" => plan
                .confirm_fastbootd_and_validate(device, policy.allowed_operations)
                .map_err(FastbootError::Failed)?,
            _ => plan
                .confirm_and_validate(device, policy.allowed_operations)
                .map_err(FastbootError::Failed)?,
        }
        // Validate every image before the first device write, so a corrupt
        // later file cannot leave a multi-partition plan partially applied.
        for action in &plan.actions {
            if !matches!(action.kind, FlashActionKind::Flash) {
                continue;
            }
            let path = std::path::Path::new(&action.image_path);
            let metadata = std::fs::metadata(path)
                .map_err(|error| FastbootError::Failed(error.to_string()))?;
            if metadata.len() != action.image_size {
                return Err(FastbootError::Failed(
                    "image size changed after review".into(),
                ));
            }
            let digest = fckmi_security::sha256_file(path)
                .map_err(|error| FastbootError::Failed(error.to_string()))?;
            if !digest.eq_ignore_ascii_case(&action.expected_sha256) {
                return Err(FastbootError::Failed(
                    "image SHA-256 changed or does not match the reviewed plan".into(),
                ));
            }
        }
        let mut log = Vec::new();
        let total = plan.actions.len();
        for (index, action) in plan.actions.iter().enumerate() {
            let step = index + 1;
            progress(step, total, action, "started", None);
            match command(&plan.device_serial, action) {
                Ok(output) => {
                    progress(step, total, action, "completed", None);
                    log.push(output);
                }
                Err(error) => {
                    let detail = error.to_string();
                    progress(step, total, action, "failed", Some(&detail));
                    return Err(error);
                }
            }
        }
        Ok(log)
    }
}

fn parse_unlocked(output: &str) -> Option<bool> {
    output.lines().find_map(|line| {
        let line = line
            .trim()
            .strip_prefix("(bootloader)")
            .unwrap_or(line)
            .trim();
        let (key, value) = line.split_once(": ")?;
        if !matches!(
            key.trim().to_ascii_lowercase().as_str(),
            "unlocked" | "device unlocked"
        ) {
            return None;
        }
        match value.trim().to_ascii_lowercase().as_str() {
            "yes" | "true" | "1" => Some(true),
            "no" | "false" | "0" => Some(false),
            _ => None,
        }
    })
}

fn parse_is_userspace(output: &str) -> Option<bool> {
    output.lines().find_map(|line| {
        let line = line
            .trim()
            .strip_prefix("(bootloader)")
            .unwrap_or(line)
            .trim();
        let (key, value) = line.split_once(':')?;
        if !key.trim().eq_ignore_ascii_case("is-userspace") {
            return None;
        }
        match value.trim().to_ascii_lowercase().as_str() {
            "yes" | "true" | "1" => Some(true),
            "no" | "false" | "0" => Some(false),
            _ => None,
        }
    })
}

fn parse_getvar(output: &str, expected_key: &str) -> Option<String> {
    output.lines().find_map(|line| {
        let line = line
            .trim()
            .strip_prefix("(bootloader)")
            .unwrap_or(line)
            .trim();
        // Fastboot getvar keys themselves may contain colons, e.g.
        // `partition-size:system: 0x...`.
        let (key, value) = line.rsplit_once(": ")?;
        if !key.trim().eq_ignore_ascii_case(expected_key) {
            return None;
        }
        let value = value.trim();
        (!value.is_empty() && !value.eq_ignore_ascii_case("unknown")).then(|| value.to_owned())
    })
}

fn parse_boolean(value: String) -> Option<bool> {
    match value.to_ascii_lowercase().as_str() {
        "yes" | "true" | "1" => Some(true),
        "no" | "false" | "0" => Some(false),
        _ => None,
    }
}

fn parse_size(value: String) -> Option<u64> {
    value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
        .and_then(|hex| u64::from_str_radix(hex, 16).ok())
        .or_else(|| value.parse::<u64>().ok())
        .filter(|size| *size > 0)
}

fn parse_index(raw: &str) -> Option<u32> {
    let value = raw.trim();
    value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
        .map_or_else(
            || value.parse().ok(),
            |hex| u32::from_str_radix(hex, 16).ok(),
        )
}

#[cfg(test)]
mod tests {
    use super::{
        build_rom_flash_plan, parse_getvar, parse_index, parse_is_userspace, parse_unlocked,
        rom_script::ScriptFlashAction, ExecutionPolicy, Fastboot, FastbootError,
    };
    use fckmi_core::{
        ConnectionMode, Device, FlashAction, FlashActionKind, FlashPlan, FlashTarget,
    };
    use std::{path::PathBuf, time::SystemTime};

    struct ImageFixture(Vec<PathBuf>);

    impl ImageFixture {
        fn new(images: &[(&str, &[u8])]) -> Self {
            let nonce = SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let root = std::env::temp_dir().join(format!("fckmi-fastboot-test-{nonce}"));
            std::fs::create_dir_all(&root).unwrap();
            let paths = images
                .iter()
                .map(|(name, contents)| {
                    let path = root.join(name);
                    std::fs::write(&path, contents).unwrap();
                    path
                })
                .collect();
            Self(paths)
        }
    }

    impl Drop for ImageFixture {
        fn drop(&mut self) {
            if let Some(root) = self.0.first().and_then(|path| path.parent()) {
                let _ = std::fs::remove_dir_all(root);
            }
        }
    }

    fn action(path: &std::path::Path, partition: &str, line: usize) -> ScriptFlashAction {
        ScriptFlashAction {
            kind: FlashActionKind::Flash,
            partition: partition.into(),
            image_path: path.into(),
            argument: None,
            product_guard: Some("mido".into()),
            line,
        }
    }

    #[test]
    fn parses_standard_fastboot_unlocked_values() {
        assert_eq!(parse_unlocked("unlocked: yes"), Some(true));
        assert_eq!(parse_unlocked("unlocked: no"), Some(false));
        assert_eq!(parse_unlocked("unlocked: "), None);
    }

    #[test]
    fn identifies_fastbootd_only_from_explicit_userspace_value() {
        assert_eq!(
            parse_is_userspace("(bootloader) is-userspace: yes"),
            Some(true)
        );
        assert_eq!(
            parse_is_userspace("(bootloader) is-userspace: no"),
            Some(false)
        );
        assert_eq!(parse_is_userspace("product: mido"), None);
    }

    #[test]
    fn parses_live_partition_and_rollback_variables_without_inference() {
        assert_eq!(
            parse_getvar("(bootloader) current-slot: b", "current-slot"),
            Some("b".into())
        );
        assert_eq!(
            parse_getvar("(bootloader) has-slot:boot: yes", "has-slot:boot"),
            Some("yes".into())
        );
        assert_eq!(
            parse_getvar("(bootloader) anti: 4", "anti"),
            Some("4".into())
        );
        assert_eq!(parse_getvar("(bootloader) secure: ", "secure"), None);
        assert_eq!(
            parse_getvar("(bootloader) is-logical:system: yes", "is-logical:system"),
            Some("yes".into())
        );
        assert_eq!(parse_index("4"), Some(4));
        assert_eq!(parse_index("0x10"), Some(16));
        assert_eq!(
            parse_getvar(
                "(bootloader) partition-size:system: 0x1000",
                "partition-size:system"
            ),
            Some("0x1000".into())
        );
    }

    #[test]
    fn parses_xiaomi_oem_device_info_without_matching_critical_state() {
        let output = "(bootloader) Device critical unlocked: false\n(bootloader) Device unlocked: true\nOKAY";
        assert_eq!(parse_unlocked(output), Some(true));
        assert_eq!(
            parse_unlocked("(bootloader) Device unlocked: false"),
            Some(false)
        );
    }

    #[test]
    fn rom_script_actions_become_review_only_plan_with_live_bounds_and_hashes() {
        let image = ImageFixture::new(&[("boot.img", b"verified test image")]);
        let image_path = &image.0[0];
        let actions = vec![
            action(image_path, "boot", 12),
            action(image_path, "system", 20),
        ];
        let plan = build_rom_flash_plan(
            "mido-serial".into(),
            "mido".into(),
            "fastboot.flash_rom".into(),
            FlashTarget::Fastboot,
            &actions,
            &["boot".into(), "system".into()],
            |partition| Ok(if partition == "boot" { 64 } else { 1024 }),
        )
        .unwrap();

        assert_eq!(plan.expected_codename, "mido");
        assert_eq!(plan.actions.len(), 2);
        assert!(plan.dry_run);
        assert_eq!(plan.actions[0].partition_size, Some(64));
        assert_eq!(
            plan.actions[0].image_size,
            b"verified test image".len() as u64
        );
        assert_eq!(
            plan.actions[0].expected_sha256,
            fckmi_security::sha256_file(image_path).unwrap()
        );
        plan.validate().unwrap();
    }

    #[test]
    fn rom_plan_fails_closed_on_missing_live_partition_bound() {
        let image = ImageFixture::new(&[("boot.img", b"verified test image")]);
        let actions = vec![action(&image.0[0], "boot", 3)];
        assert_eq!(
            build_rom_flash_plan(
                "mido-serial".into(),
                "mido".into(),
                "fastboot.flash_rom".into(),
                FlashTarget::Fastboot,
                &actions,
                &["boot".into()],
                |_| { Err("bootloader returned an empty partition-size".into()) }
            ),
            Err("Cannot safely prepare boot: bootloader returned an empty partition-size".into())
        );
    }

    #[test]
    fn rom_plan_can_review_blocked_partitions_but_rejects_oversized_images() {
        let image = ImageFixture::new(&[("boot.img", b"verified test image")]);
        let blocked_write = build_rom_flash_plan(
            "mido-serial".into(),
            "mido".into(),
            "fastboot.flash_rom".into(),
            FlashTarget::Fastboot,
            &[action(&image.0[0], "userdata", 9)],
            &[],
            |_| Ok(1024),
        )
        .unwrap();
        assert!(blocked_write.erases_user_data);
        assert!(blocked_write.dry_run);
        assert!(build_rom_flash_plan(
            "mido-serial".into(),
            "mido".into(),
            "fastboot.flash_rom".into(),
            FlashTarget::Fastboot,
            &[action(&image.0[0], "boot", 9)],
            &["boot".into()],
            |_| { Ok(1) }
        )
        .unwrap_err()
        .contains("larger than its partition"));
    }

    fn reviewed_plan(images: &[PathBuf]) -> FlashPlan {
        FlashPlan {
            device_serial: "mido-serial".into(),
            expected_codename: "mido".into(),
            operation: "fastboot.flash".into(),
            actions: images
                .iter()
                .enumerate()
                .map(|(index, path)| FlashAction {
                    kind: FlashActionKind::Flash,
                    target: FlashTarget::Fastboot,
                    partition: if index == 0 { "boot" } else { "system" }.into(),
                    image_path: path.to_string_lossy().into_owned(),
                    image_size: std::fs::metadata(path).unwrap().len(),
                    expected_sha256: fckmi_security::sha256_file(path).unwrap(),
                    partition_size: Some(1024),
                    argument: None,
                })
                .collect(),
            erases_user_data: false,
            dry_run: false,
        }
    }

    fn connected_device() -> Device {
        Device {
            serial: "mido-serial".into(),
            manufacturer: Some("Xiaomi".into()),
            model: Some("Redmi Note 4".into()),
            codename: Some("mido".into()),
            soc: Some("Qualcomm Snapdragon 625".into()),
            mode: ConnectionMode::Fastboot,
            bootloader_unlocked: Some(true),
        }
    }

    #[test]
    fn preflights_every_rom_image_before_invoking_any_write() {
        let images = ImageFixture::new(&[("boot.img", b"boot"), ("system.img", b"system")]);
        let plan = reviewed_plan(&images.0);
        std::fs::write(&images.0[1], b"changed after review").unwrap();
        let backend = Fastboot {
            executable: PathBuf::new(),
        };
        let mut writes = Vec::new();
        let result = backend.execute_confirmed_with_policy(
            &plan,
            &connected_device(),
            true,
            &["fastboot.flash".into()],
            &["boot".into(), "system".into()],
            |_, action| {
                writes.push(action.partition.clone());
                Ok("ok".into())
            },
        );
        assert!(matches!(result, Err(FastbootError::Failed(_))));
        assert!(writes.is_empty());
    }

    #[test]
    fn injected_execution_requires_exact_identity_unlock_and_confirmation() {
        let images = ImageFixture::new(&[("boot.img", b"boot")]);
        let plan = reviewed_plan(&images.0);
        let backend = Fastboot {
            executable: PathBuf::new(),
        };
        let mut writes = Vec::new();
        let denied = backend.execute_confirmed_with_policy(
            &plan,
            &connected_device(),
            false,
            &["fastboot.flash".into()],
            &["boot".into(), "system".into()],
            |_, action| {
                writes.push(action.partition.clone());
                Ok("ok".into())
            },
        );
        assert!(matches!(denied, Err(FastbootError::Failed(_))));
        assert!(writes.is_empty());

        let mut locked = connected_device();
        locked.bootloader_unlocked = Some(false);
        let denied = backend.execute_confirmed_with_policy(
            &plan,
            &locked,
            true,
            &["fastboot.flash".into()],
            &["boot".into(), "system".into()],
            |_, action| {
                writes.push(action.partition.clone());
                Ok("ok".into())
            },
        );
        assert!(matches!(denied, Err(FastbootError::Failed(_))));
        assert!(writes.is_empty());

        let log = backend
            .execute_confirmed_with_policy(
                &plan,
                &connected_device(),
                true,
                &["fastboot.flash".into()],
                &["boot".into(), "system".into()],
                |serial, action| {
                    assert_eq!(serial, "mido-serial");
                    writes.push(action.partition.clone());
                    Ok("simulated success".into())
                },
            )
            .unwrap();
        assert_eq!(writes, ["boot"]);
        assert_eq!(log, ["simulated success"]);
    }

    #[test]
    fn action_progress_reports_failure_details_without_continuing_the_plan() {
        let images = ImageFixture::new(&[("boot.img", b"boot"), ("system.img", b"system")]);
        let plan = reviewed_plan(&images.0);
        let backend = Fastboot {
            executable: PathBuf::new(),
        };
        let mut progress = Vec::new();
        let mut invoked = Vec::new();
        let result = backend.execute_confirmed_with_policy_progress(
            &plan,
            &connected_device(),
            true,
            &ExecutionPolicy {
                allowed_operations: &["fastboot.flash".into()],
                allowed_partitions: &["boot".into(), "system".into()],
            },
            |_, action| {
                invoked.push(action.partition.clone());
                Err(FastbootError::Failed("mock transport error".into()))
            },
            |index, total, action, status, detail| {
                progress.push((
                    index,
                    total,
                    action.partition.clone(),
                    status.to_owned(),
                    detail.map(str::to_owned),
                ));
            },
        );

        assert!(matches!(result, Err(FastbootError::Failed(_))));
        assert_eq!(invoked, ["boot"]);
        assert_eq!(
            progress,
            [
                (1, 2, "boot".into(), "started".into(), None),
                (
                    1,
                    2,
                    "boot".into(),
                    "failed".into(),
                    Some("fastboot failed: mock transport error".into())
                )
            ]
        );
    }
}
