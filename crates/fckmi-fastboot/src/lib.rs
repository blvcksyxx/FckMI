use fckmi_core::{ConnectionMode, Device, FlashPlan};
use std::{path::PathBuf, process::Command};
use thiserror::Error;

pub mod rom_script;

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

    pub fn execute_confirmed(
        &self,
        plan: &FlashPlan,
        device: &Device,
        user_confirmed: bool,
    ) -> Result<Vec<String>, FastbootError> {
        if !user_confirmed {
            return Err(FastbootError::Failed(
                "explicit owner confirmation is required".into(),
            ));
        }
        plan.confirm_and_validate(device)
            .map_err(FastbootError::Failed)?;
        // Validate every image before the first device write, so a corrupt
        // later file cannot leave a multi-partition plan partially applied.
        for action in &plan.actions {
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
        for action in &plan.actions {
            let path = std::path::Path::new(&action.image_path);
            let out = Command::new(&self.executable)
                .args(["-s", &plan.device_serial, "flash", &action.partition])
                .arg(path)
                .output()
                .map_err(|_| FastbootError::Missing)?;
            if !out.status.success() {
                return Err(FastbootError::Failed(
                    String::from_utf8_lossy(&out.stderr).trim().to_owned(),
                ));
            }
            log.push(String::from_utf8_lossy(&out.stdout).to_string());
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
        let (key, value) = line.split_once(':')?;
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

#[cfg(test)]
mod tests {
    use super::parse_unlocked;

    #[test]
    fn parses_standard_fastboot_unlocked_values() {
        assert_eq!(parse_unlocked("unlocked: yes"), Some(true));
        assert_eq!(parse_unlocked("unlocked: no"), Some(false));
        assert_eq!(parse_unlocked("unlocked: "), None);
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
}
