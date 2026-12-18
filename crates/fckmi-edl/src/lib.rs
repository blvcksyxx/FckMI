use nusb::MaybeFuture;
use serde::Serialize;
use std::{
    path::{Path, PathBuf},
    process::Command,
};
use thiserror::Error;

pub mod backup;
pub mod xml;

pub use backup::{BackupManifest, BackupManifestError};

const QUALCOMM_VID: u16 = 0x05c6;
const EDL_PIDS: [u16; 2] = [0x9008, 0x900e];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EdlDevice {
    pub vendor_id: u16,
    pub product_id: u16,
    pub product: Option<String>,
    pub serial: Option<String>,
    pub qdl_serial: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageType {
    Emmc,
    Ufs,
    Nvme,
    Nand,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EdlPartition {
    pub index: u16,
    pub name: String,
    pub start_sector: u64,
    pub size_bytes: u64,
}

pub fn parse_gpt(output: &str) -> Vec<EdlPartition> {
    output
        .lines()
        .filter_map(|line| {
            let cleaned = strip_ansi(line);
            let line = cleaned.trim();
            let (index, rest) = line.split_once("] ")?;
            let (name, values) = rest.split_once(": start_sector = ")?;
            let (start, size) = values.split_once(", ")?;
            let size = size.split_once(" bytes")?.0;
            Some(EdlPartition {
                index: index.trim_start_matches('[').parse().ok()?,
                name: name.trim().to_owned(),
                start_sector: start.trim().parse().ok()?,
                size_bytes: size.trim().parse().ok()?,
            })
        })
        .collect()
}

fn strip_ansi(value: &str) -> String {
    let mut result = String::with_capacity(value.len());
    let mut escape = false;
    for ch in value.chars() {
        if escape {
            if ch.is_ascii_alphabetic() {
                escape = false;
            }
        } else if ch == '\u{1b}' {
            escape = true;
        } else {
            result.push(ch);
        }
    }
    result
}

impl StorageType {
    fn as_arg(self) -> &'static str {
        match self {
            Self::Emmc => "emmc",
            Self::Ufs => "ufs",
            Self::Nvme => "nvme",
            Self::Nand => "nand",
        }
    }
}

#[derive(Debug, Error)]
pub enum EdlError {
    #[error("qdl-rs executable not found; install the official Qualcomm qdlrs backend")]
    Unavailable,
    #[error("EDL USB scan failed: {0}")]
    Usb(String),
    #[error("qdl-rs failed: {0}")]
    Failed(String),
    #[error("invalid EDL request: {0}")]
    InvalidInput(String),
}

fn qdl_path() -> PathBuf {
    let name = if cfg!(windows) {
        "qdl-rs.exe"
    } else {
        "qdl-rs"
    };
    std::env::var_os("FCKMI_QDL_RS")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(name))
}

fn run_qdl(args: &[String]) -> Result<String, EdlError> {
    let output = Command::new(qdl_path())
        .args(args)
        .output()
        .map_err(|_| EdlError::Unavailable)?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    if output.status.success() {
        Ok(format!("{stdout}{stderr}"))
    } else {
        Err(EdlError::Failed(if stderr.trim().is_empty() {
            stdout.trim().into()
        } else {
            stderr.trim().into()
        }))
    }
}

/// Lists Qualcomm EDL and ramdump USB interfaces by USB identity only; it does not guess a phone model.
pub fn detect_devices() -> Result<Vec<EdlDevice>, EdlError> {
    let devices = nusb::list_devices()
        .wait()
        .map_err(|error| EdlError::Usb(error.to_string()))?;
    Ok(devices
        .filter(|device| {
            device.vendor_id() == QUALCOMM_VID && EDL_PIDS.contains(&device.product_id())
        })
        .map(|device| {
            let product = device.product_string().map(str::to_owned);
            let qdl_serial = product
                .as_deref()
                .and_then(|value| {
                    value
                        .split_once("_SN:")
                        .map(|(_, serial)| serial.trim().to_owned())
                })
                .filter(|serial| !serial.is_empty());
            EdlDevice {
                vendor_id: device.vendor_id(),
                product_id: device.product_id(),
                product,
                serial: device.serial_number().map(str::to_owned),
                qdl_serial,
            }
        })
        .collect())
}

pub fn qdl_rs_status() -> Result<String, EdlError> {
    run_qdl(&["--help".into()])
}

/// Reads GPT using the supplied, user-selected programmer. No write command is available here.
pub fn read_gpt(
    loader: &Path,
    storage: StorageType,
    lun: u8,
    serial: Option<&str>,
) -> Result<String, EdlError> {
    validate_loader(loader)?;
    let mut args = common_args(loader, storage, lun, serial);
    args.push("print-gpt".into());
    run_qdl(&args)
}

/// Backs up one named partition to a new directory via qdl-rs. The partition name is constrained
/// because qdl-rs uses it to create a file in the output directory.
pub fn backup_partition(
    loader: &Path,
    storage: StorageType,
    lun: u8,
    serial: Option<&str>,
    partition: &str,
    output_dir: &Path,
) -> Result<String, EdlError> {
    validate_loader(loader)?;
    if !valid_partition(partition) {
        return Err(EdlError::InvalidInput("invalid partition name".into()));
    }
    if output_dir.exists() && !output_dir.is_dir() {
        return Err(EdlError::InvalidInput(
            "backup destination is not a directory".into(),
        ));
    }
    let mut args = common_args(loader, storage, lun, serial);
    args.extend([
        "dump-part".into(),
        partition.into(),
        "-o".into(),
        output_dir.to_string_lossy().into_owned(),
    ]);
    run_qdl(&args)
}

/// Execute a write only after the caller has reviewed the device, partition and verified image.
/// This library primitive is deliberately not registered as a desktop command until hardware
/// compatibility and owner-approved confirmation UX are implemented for a specific profile.
pub struct EdlWriteRequest<'a> {
    pub loader: &'a Path,
    pub storage: StorageType,
    pub lun: u8,
    pub serial: &'a str,
    pub partition: &'a str,
    pub image: &'a Path,
    pub expected_sha256: &'a str,
    pub partition_size: u64,
}

pub fn write_partition_confirmed(
    request: EdlWriteRequest<'_>,
    confirmed: bool,
) -> Result<String, EdlError> {
    write_partition_with(request, confirmed, run_qdl)
}

fn write_partition_with(
    request: EdlWriteRequest<'_>,
    confirmed: bool,
    execute: impl FnOnce(&[String]) -> Result<String, EdlError>,
) -> Result<String, EdlError> {
    if !confirmed {
        return Err(EdlError::InvalidInput(
            "explicit owner confirmation is required".into(),
        ));
    }
    validate_loader(request.loader)?;
    if request.serial.trim().is_empty() || !valid_partition(request.partition) {
        return Err(EdlError::InvalidInput(
            "serial and valid partition are required".into(),
        ));
    }
    if request.expected_sha256.len() != 64
        || !request
            .expected_sha256
            .bytes()
            .all(|b| b.is_ascii_hexdigit())
    {
        return Err(EdlError::InvalidInput("valid SHA-256 is required".into()));
    }
    let metadata = std::fs::metadata(request.image)
        .map_err(|error| EdlError::InvalidInput(error.to_string()))?;
    if !metadata.is_file() || metadata.len() == 0 || metadata.len() > request.partition_size {
        return Err(EdlError::InvalidInput(
            "image size is empty or exceeds the partition".into(),
        ));
    }
    let digest = fckmi_security::sha256_file(request.image)
        .map_err(|error| EdlError::InvalidInput(error.to_string()))?;
    if !digest.eq_ignore_ascii_case(request.expected_sha256) {
        return Err(EdlError::InvalidInput(
            "image SHA-256 does not match the reviewed value".into(),
        ));
    }
    let mut args = common_args(
        request.loader,
        request.storage,
        request.lun,
        Some(request.serial),
    );
    args.extend([
        "write".into(),
        request.partition.into(),
        request.image.to_string_lossy().into_owned(),
    ]);
    execute(&args)
}

fn validate_loader(loader: &Path) -> Result<(), EdlError> {
    if !loader.is_file() {
        return Err(EdlError::InvalidInput(
            "select a compatible, authorized programmer file".into(),
        ));
    }
    Ok(())
}

fn common_args(loader: &Path, storage: StorageType, lun: u8, serial: Option<&str>) -> Vec<String> {
    let mut args = vec![
        "--backend".into(),
        "usb".into(),
        "--loader-path".into(),
        loader.to_string_lossy().into_owned(),
        "--storage-type".into(),
        storage.as_arg().into(),
        "--phys-part-idx".into(),
        lun.to_string(),
    ];
    if let Some(serial) = serial.filter(|value| !value.trim().is_empty()) {
        args.extend(["--serial-no".into(), serial.into()]);
    }
    args
}

fn valid_partition(partition: &str) -> bool {
    !partition.is_empty()
        && partition.len() <= 64
        && partition
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::SystemTime;

    struct WriteFixture {
        root: PathBuf,
        loader: PathBuf,
        image: PathBuf,
    }

    impl WriteFixture {
        fn new() -> Self {
            let nonce = SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let root = std::env::temp_dir().join(format!("fckmi-edl-write-{nonce}"));
            std::fs::create_dir_all(&root).unwrap();
            let loader = root.join("authorized-test-loader.elf");
            let image = root.join("boot.img");
            std::fs::write(&loader, b"test loader fixture").unwrap();
            std::fs::write(&image, b"test partition image").unwrap();
            Self {
                root,
                loader,
                image,
            }
        }
    }

    impl Drop for WriteFixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn write_request<'a>(fixture: &'a WriteFixture, digest: &'a str) -> EdlWriteRequest<'a> {
        EdlWriteRequest {
            loader: &fixture.loader,
            storage: StorageType::Emmc,
            lun: 0,
            serial: "mido-edl-serial",
            partition: "boot",
            image: &fixture.image,
            expected_sha256: digest,
            partition_size: 64,
        }
    }

    #[test]
    fn partition_names_are_safe_for_output_paths_and_cli() {
        assert!(valid_partition("modemst1"));
        assert!(!valid_partition("../boot"));
        assert!(!valid_partition("boot;erase userdata"));
    }

    #[test]
    fn writes_require_explicit_confirmation() {
        let result = write_partition_confirmed(
            EdlWriteRequest {
                loader: Path::new("missing-loader"),
                storage: StorageType::Emmc,
                lun: 0,
                serial: "serial",
                partition: "boot",
                image: Path::new("missing-image"),
                expected_sha256: &"0".repeat(64),
                partition_size: 1024,
            },
            false,
        );
        assert!(
            matches!(result, Err(EdlError::InvalidInput(message)) if message.contains("confirmation"))
        );
    }

    #[test]
    fn confirmed_edl_write_validates_then_invokes_selected_loader_and_serial() {
        let fixture = WriteFixture::new();
        let digest = fckmi_security::sha256_file(&fixture.image).unwrap();
        let mut captured = None;
        let result = write_partition_with(write_request(&fixture, &digest), true, |args| {
            captured = Some(args.to_vec());
            Ok("mock qdl response".into())
        })
        .unwrap();

        assert_eq!(result, "mock qdl response");
        let args = captured.unwrap();
        assert_eq!(args[0..2], ["--backend", "usb"]);
        assert_eq!(args[2], "--loader-path");
        assert_eq!(args[3], fixture.loader.to_string_lossy());
        assert_eq!(args[4..6], ["--storage-type", "emmc"]);
        assert_eq!(args[6..8], ["--phys-part-idx", "0"]);
        assert_eq!(args[8..10], ["--serial-no", "mido-edl-serial"]);
        assert_eq!(
            args[10..],
            ["write", "boot", fixture.image.to_string_lossy().as_ref()]
        );
    }

    #[test]
    fn edl_write_blocks_bad_digest_or_partition_bound_before_backend_call() {
        let fixture = WriteFixture::new();
        let mut backend_calls = 0;
        let result = write_partition_with(write_request(&fixture, &"0".repeat(64)), true, |_| {
            backend_calls += 1;
            Ok(String::new())
        });
        assert!(
            matches!(result, Err(EdlError::InvalidInput(message)) if message.contains("SHA-256"))
        );
        assert_eq!(backend_calls, 0);

        let digest = fckmi_security::sha256_file(&fixture.image).unwrap();
        let mut request = write_request(&fixture, &digest);
        request.partition_size = 1;
        let result = write_partition_with(request, true, |_| {
            backend_calls += 1;
            Ok(String::new())
        });
        assert!(
            matches!(result, Err(EdlError::InvalidInput(message)) if message.contains("exceeds the partition"))
        );
        assert_eq!(backend_calls, 0);
    }

    #[test]
    fn parses_qdl_gpt_rows() {
        let rows = parse_gpt("GPT on physical partition 0 of emmc:\n[1] boot: start_sector = 4096, 67108864 bytes (65536 kiB)\n");
        assert_eq!(
            rows,
            vec![EdlPartition {
                index: 1,
                name: "boot".into(),
                start_sector: 4096,
                size_bytes: 67108864
            }]
        );
    }
}
