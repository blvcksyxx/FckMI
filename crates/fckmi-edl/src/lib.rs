use fckmi_core::{FlashAction, FlashActionKind, FlashPlan, FlashTarget};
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

pub struct RawProgramPlanOptions<'a> {
    pub device_serial: &'a str,
    pub codename: &'a str,
    pub allowed_partitions: &'a [String],
    pub loader_path: &'a Path,
    pub storage: StorageType,
    pub lun: u8,
}

/// Turn validated rawprogram records into a review-only EDL FlashPlan only
/// when every entry maps exactly to one whole live GPT partition and image.
/// Partial writes, other LUNs, implicit fill operations, and unreviewed
/// partition names are intentionally rejected.
pub fn rawprogram_to_flash_plan(
    entries: &[xml::RawProgramEntry],
    image_root: &Path,
    live_gpt: &[EdlPartition],
    options: RawProgramPlanOptions<'_>,
) -> Result<FlashPlan, String> {
    if options.device_serial.trim().is_empty()
        || entries.is_empty()
        || !options.loader_path.is_file()
    {
        return Err(
            "serial, rawprogram entries, and a compatible authorized loader are required".into(),
        );
    }
    let root = image_root
        .canonicalize()
        .map_err(|error| error.to_string())?;
    if !root.is_dir() {
        return Err("rawprogram image root is not a directory".into());
    }
    let storage_name = match options.storage {
        StorageType::Emmc => "emmc",
        StorageType::Ufs => "ufs",
        StorageType::Nvme => "nvme",
        StorageType::Nand => "nand",
    };
    let mut seen = std::collections::HashSet::new();
    let mut actions = Vec::with_capacity(entries.len());
    for entry in entries {
        if !options
            .allowed_partitions
            .iter()
            .any(|partition| partition.eq_ignore_ascii_case(&entry.label))
        {
            return Err(format!(
                "partition {} is not allowed by the device profile",
                entry.label
            ));
        }
        if entry.physical_partition != options.lun {
            return Err(format!(
                "partition {} targets a different physical LUN",
                entry.label
            ));
        }
        if entry.file_sector_offset != 0 || !seen.insert(entry.label.as_str()) {
            return Err(format!(
                "partition {} uses an unsupported file offset or is duplicated",
                entry.label
            ));
        }
        let expected_bytes = entry
            .sector_count
            .checked_mul(u64::from(entry.sector_size))
            .ok_or_else(|| "rawprogram partition size overflows".to_owned())?;
        let partition = live_gpt
            .iter()
            .find(|partition| partition.name == entry.label)
            .ok_or_else(|| format!("partition {} is absent from live GPT", entry.label))?;
        if entry.start_sector != partition.start_sector || expected_bytes != partition.size_bytes {
            return Err(format!(
                "rawprogram layout for {} does not match live GPT",
                entry.label
            ));
        }
        let filename = entry
            .filename
            .as_deref()
            .ok_or_else(|| format!("partition {} has no image file", entry.label))?;
        let relative = Path::new(filename);
        if !fckmi_security::archive_path_is_safe(relative) {
            return Err(format!("image path for {} is unsafe", entry.label));
        }
        let image = root
            .join(relative)
            .canonicalize()
            .map_err(|error| format!("image for {} is unavailable: {error}", entry.label))?;
        if !image.starts_with(&root) {
            return Err(format!(
                "image path for {} escapes the ROM directory",
                entry.label
            ));
        }
        let metadata = std::fs::metadata(&image).map_err(|error| error.to_string())?;
        if !metadata.is_file() || metadata.len() != partition.size_bytes {
            return Err(format!(
                "image for {} must exactly match its live partition size",
                entry.label
            ));
        }
        let expected_sha256 =
            fckmi_security::sha256_file(&image).map_err(|error| error.to_string())?;
        actions.push(FlashAction {
            kind: FlashActionKind::Flash,
            target: FlashTarget::Edl {
                loader_path: options.loader_path.to_string_lossy().into_owned(),
                storage: storage_name.into(),
                lun: options.lun,
                start_sector: partition.start_sector,
            },
            partition: entry.label.clone(),
            image_path: image.to_string_lossy().into_owned(),
            image_size: metadata.len(),
            expected_sha256,
            partition_size: Some(partition.size_bytes),
            argument: None,
        });
    }
    let plan = FlashPlan {
        device_serial: options.device_serial.into(),
        expected_codename: options.codename.into(),
        operation: "edl.flash".into(),
        actions,
        erases_user_data: false,
        dry_run: true,
    };
    plan.validate().map_err(|error| error.to_string())?;
    Ok(plan)
}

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
    pub codename: &'a str,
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
    let profile = fckmi_devices::profile(request.codename)
        .ok_or_else(|| EdlError::InvalidInput("device profile is unavailable".into()))?;
    let expected_storage = match profile.storage.as_str() {
        "eMMC" => StorageType::Emmc,
        "UFS" => StorageType::Ufs,
        _ => {
            return Err(EdlError::InvalidInput(
                "EDL storage type is unknown for the device profile".into(),
            ));
        }
    };
    if request.storage != expected_storage {
        return Err(EdlError::InvalidInput(
            "selected EDL storage type does not match the device profile".into(),
        ));
    }
    write_partition_with_policy(
        request,
        confirmed,
        &profile.allowed_operations,
        &profile.allowed_partitions,
        run_qdl,
    )
}

fn write_partition_with_policy(
    request: EdlWriteRequest<'_>,
    confirmed: bool,
    allowed_operations: &[String],
    allowed_partitions: &[String],
    execute: impl FnOnce(&[String]) -> Result<String, EdlError>,
) -> Result<String, EdlError> {
    if !confirmed {
        return Err(EdlError::InvalidInput(
            "explicit owner confirmation is required".into(),
        ));
    }
    if !allowed_operations
        .iter()
        .any(|operation| operation == "edl.flash")
        || !allowed_partitions
            .iter()
            .any(|partition| partition.eq_ignore_ascii_case(request.partition))
    {
        return Err(EdlError::InvalidInput(
            "write is not allowed by the device profile".into(),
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
            codename: "mido",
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
                codename: "mido",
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
        let result = write_partition_with_policy(
            write_request(&fixture, &digest),
            true,
            &["edl.flash".into()],
            &["boot".into()],
            |args| {
                captured = Some(args.to_vec());
                Ok("mock qdl response".into())
            },
        )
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
        let result = write_partition_with_policy(
            write_request(&fixture, &"0".repeat(64)),
            true,
            &["edl.flash".into()],
            &["boot".into()],
            |_| {
                backend_calls += 1;
                Ok(String::new())
            },
        );
        assert!(
            matches!(result, Err(EdlError::InvalidInput(message)) if message.contains("SHA-256"))
        );
        assert_eq!(backend_calls, 0);

        let digest = fckmi_security::sha256_file(&fixture.image).unwrap();
        let mut request = write_request(&fixture, &digest);
        request.partition_size = 1;
        let result = write_partition_with_policy(
            request,
            true,
            &["edl.flash".into()],
            &["boot".into()],
            |_| {
                backend_calls += 1;
                Ok(String::new())
            },
        );
        assert!(
            matches!(result, Err(EdlError::InvalidInput(message)) if message.contains("exceeds the partition"))
        );
        assert_eq!(backend_calls, 0);
    }

    #[test]
    fn rawprogram_plan_requires_exact_live_whole_partition_images() {
        let fixture = WriteFixture::new();
        let image_root = fixture.root.join("rom");
        std::fs::create_dir_all(image_root.join("images")).unwrap();
        std::fs::write(image_root.join("images/boot.img"), vec![0x5a; 512]).unwrap();
        std::fs::write(image_root.join("images/system.img"), vec![0xa5; 512]).unwrap();
        let entry = xml::RawProgramEntry {
            label: "boot".into(),
            filename: Some("images/boot.img".into()),
            physical_partition: 0,
            start_sector: 4096,
            sector_count: 1,
            sector_size: 512,
            file_sector_offset: 0,
        };
        let system_entry = xml::RawProgramEntry {
            label: "system".into(),
            filename: Some("images/system.img".into()),
            physical_partition: 0,
            start_sector: 8192,
            sector_count: 1,
            sector_size: 512,
            file_sector_offset: 0,
        };
        let entries = [entry.clone(), system_entry.clone()];
        let live_gpt = [
            EdlPartition {
                index: 1,
                name: "boot".into(),
                start_sector: 4096,
                size_bytes: 512,
            },
            EdlPartition {
                index: 2,
                name: "system".into(),
                start_sector: 8192,
                size_bytes: 512,
            },
        ];
        let allowed_partitions = vec!["boot".to_owned(), "system".to_owned()];
        let plan = rawprogram_to_flash_plan(
            &entries,
            &image_root,
            &live_gpt,
            RawProgramPlanOptions {
                device_serial: "mido-edl-serial",
                codename: "mido",
                allowed_partitions: &allowed_partitions,
                loader_path: &fixture.loader,
                storage: StorageType::Emmc,
                lun: 0,
            },
        )
        .unwrap();
        assert_eq!(plan.actions.len(), 2);
        assert!(plan.dry_run);
        assert_eq!(plan.actions[0].partition_size, Some(512));
        assert_eq!(plan.actions[0].image_size, 512);

        let mut different_layout = live_gpt.clone();
        different_layout[0].start_sector += 1;
        assert!(rawprogram_to_flash_plan(
            &entries,
            &image_root,
            &different_layout,
            RawProgramPlanOptions {
                device_serial: "mido-edl-serial",
                codename: "mido",
                allowed_partitions: &allowed_partitions,
                loader_path: &fixture.loader,
                storage: StorageType::Emmc,
                lun: 0,
            },
        )
        .unwrap_err()
        .contains("does not match live GPT"));

        let mut partial_entry = system_entry;
        partial_entry.file_sector_offset = 1;
        assert!(rawprogram_to_flash_plan(
            &[partial_entry],
            &image_root,
            &live_gpt,
            RawProgramPlanOptions {
                device_serial: "mido-edl-serial",
                codename: "mido",
                allowed_partitions: &allowed_partitions,
                loader_path: &fixture.loader,
                storage: StorageType::Emmc,
                lun: 0,
            },
        )
        .unwrap_err()
        .contains("file offset"));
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
