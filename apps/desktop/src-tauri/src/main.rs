use fckmi_core::{ConnectionMode, Device, FlashAction, FlashActionKind, FlashPlan, FlashTarget};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, OnceLock,
    },
};
use tauri::{Emitter, Manager};

static FIRMWARE_DOWNLOAD_CANCELLATIONS: OnceLock<Mutex<HashMap<String, Arc<AtomicBool>>>> =
    OnceLock::new();

fn active_firmware_downloads() -> &'static Mutex<HashMap<String, Arc<AtomicBool>>> {
    FIRMWARE_DOWNLOAD_CANCELLATIONS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn firmware_download_key(codename: &str, version: &str) -> String {
    format!("{codename}\0{version}")
}

#[derive(Serialize)]
struct DeviceResult {
    devices: Vec<Device>,
    backend_available: bool,
    message: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct FlashReview {
    plan: FlashPlan,
    device_model: String,
    image_sha256: String,
    rom_preflight: Option<fckmi_fastboot::rom_preflight::RomPreflight>,
    rom_script_path: Option<String>,
    rom_archive_provenance: Option<RomArchiveProvenance>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct RomArchiveProvenance {
    archive_path: String,
    archive_sha256: String,
    catalog_codename: String,
    catalog_version: String,
}

#[derive(Serialize)]
struct FlashExecutionResult {
    log: Vec<String>,
    device_serial: String,
    partition: String,
}

fn profile_operation(
    codename: &str,
    operation: &str,
) -> Result<fckmi_devices::DeviceProfile, String> {
    let profile = fckmi_devices::profile(codename)
        .ok_or_else(|| format!("No device profile is available for {codename}"))?;
    if !profile
        .allowed_operations
        .iter()
        .any(|allowed| allowed == operation)
    {
        return Err(format!(
            "Operation {operation} is not permitted by the {codename} profile"
        ));
    }
    if operation == "fastboot.fastbootd_flash" && profile.fastbootd != "yes" {
        return Err(format!(
            "Fastbootd is not confirmed by the {codename} profile"
        ));
    }
    if operation.starts_with("edl.") && !matches!(profile.storage.as_str(), "eMMC" | "UFS") {
        return Err(format!("EDL storage type is unknown for {codename}"));
    }
    Ok(profile)
}

fn validate_profile_storage(
    profile: &fckmi_devices::DeviceProfile,
    storage: fckmi_edl::StorageType,
) -> Result<(), String> {
    let expected = match profile.storage.as_str() {
        "eMMC" => fckmi_edl::StorageType::Emmc,
        "UFS" => fckmi_edl::StorageType::Ufs,
        _ => {
            return Err(format!(
                "EDL storage type is unknown for {}",
                profile.codename
            ))
        }
    };
    if storage != expected {
        return Err(format!(
            "Selected EDL storage type does not match the {} profile",
            profile.codename
        ));
    }
    Ok(())
}

fn profile_partition_allowed(profile: &fckmi_devices::DeviceProfile, partition: &str) -> bool {
    profile
        .allowed_partitions
        .iter()
        .any(|allowed| allowed.eq_ignore_ascii_case(partition))
}

fn current_fastboot_device(
    fastboot: &fckmi_fastboot::Fastboot,
    serial: &str,
) -> Result<Device, String> {
    let mut device = fastboot
        .enumerate()
        .map_err(|error| error.to_string())?
        .into_iter()
        .find(|device| device.serial == serial)
        .ok_or_else(|| "Selected Fastboot device is no longer connected".to_owned())?;
    let product = fastboot
        .getvar(serial, "product")
        .map_err(|error| error.to_string())?;
    let codename = product
        .lines()
        .find_map(|line| {
            line.rsplit_once(':')
                .map(|(_, value)| value.trim().to_owned())
        })
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "Fastboot did not return a product codename".to_owned())?;
    let profile = fckmi_devices::profile(&codename)
        .ok_or_else(|| format!("Unsupported device profile: {codename}"))?;
    let unlocked = if fckmi_devices::operation_allowed(&codename, "fastboot.read_unlock_state") {
        fastboot.device_unlocked(serial).ok().flatten()
    } else {
        None
    };
    device.manufacturer = Some("Xiaomi".into());
    device.model = profile.marketing_names.first().cloned();
    device.codename = Some(codename);
    device.soc = (profile.soc != "unknown").then(|| profile.soc.clone());
    device.mode = if fastboot.is_fastbootd(serial).unwrap_or(false) {
        ConnectionMode::Fastbootd
    } else {
        ConnectionMode::Fastboot
    };
    device.bootloader_unlocked = unlocked;
    Ok(device)
}

#[tauri::command]
fn prepare_fastboot_flash(
    serial: String,
    partition: String,
    image_path: String,
) -> Result<FlashReview, String> {
    let fastboot = fckmi_fastboot::Fastboot::discover().map_err(|error| error.to_string())?;
    let device = current_fastboot_device(&fastboot, &serial)?;
    let codename = device
        .codename
        .as_deref()
        .ok_or_else(|| "Device codename is unavailable".to_owned())?;
    let (operation, target) = match device.mode {
        ConnectionMode::Fastboot => ("fastboot.flash", FlashTarget::Fastboot),
        ConnectionMode::Fastbootd => ("fastboot.fastbootd_flash", FlashTarget::Fastbootd),
        ConnectionMode::Edl9008 => return Err("Fastboot mode is required".into()),
    };
    // Preparing a dry-run review plan is read-only. The write operation is
    // still rejected at execution unless this profile explicitly grants it.
    let profile = fckmi_devices::profile(codename)
        .ok_or_else(|| format!("No device profile is available for {codename}"))?;
    if operation == "fastboot.fastbootd_flash" && profile.fastbootd != "yes" {
        return Err(format!(
            "Fastbootd is not confirmed by the {codename} profile"
        ));
    }
    if device.bootloader_unlocked != Some(true) {
        return Err("Fastboot must confirm the bootloader is unlocked".into());
    }
    let partition_size = fastboot
        .partition_size(&serial, &partition)
        .map_err(|error| error.to_string())?;
    let image = Path::new(&image_path);
    if image
        .extension()
        .and_then(|extension| extension.to_str())
        .is_none_or(|extension| !extension.eq_ignore_ascii_case("img"))
    {
        return Err(
            "Select a single .img file; archives and recovery ZIPs are not Fastboot images".into(),
        );
    }
    let metadata = std::fs::metadata(image).map_err(|error| error.to_string())?;
    if !metadata.is_file() || metadata.len() == 0 {
        return Err("Selected image is empty or is not a regular file".into());
    }
    let image_sha256 = fckmi_security::sha256_file(image).map_err(|error| error.to_string())?;
    let plan = FlashPlan {
        device_serial: serial,
        expected_codename: codename.to_owned(),
        operation: operation.into(),
        actions: vec![FlashAction {
            kind: FlashActionKind::Flash,
            target,
            partition,
            image_path: image_path.clone(),
            image_size: metadata.len(),
            expected_sha256: image_sha256.clone(),
            partition_size: Some(partition_size),
            argument: None,
        }],
        erases_user_data: false,
        dry_run: true,
    };
    plan.validate().map_err(|error| error.to_string())?;
    tracing::info!(serial = %plan.device_serial, partition = %plan.actions[0].partition, bytes = metadata.len(), sha256 = %image_sha256, "Fastboot dry-run plan prepared");
    Ok(FlashReview {
        plan,
        device_model: device.model.unwrap_or_else(|| codename.to_owned()),
        image_sha256,
        rom_preflight: None,
        rom_script_path: None,
        rom_archive_provenance: None,
    })
}

#[tauri::command]
fn prepare_fastboot_rom_plan(
    app: tauri::AppHandle,
    serial: String,
    script_path: String,
) -> Result<FlashReview, String> {
    let script = Path::new(&script_path);
    let extension = script
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default();
    if !extension.eq_ignore_ascii_case("bat") && !extension.eq_ignore_ascii_case("sh") {
        return Err("Select a flash_all.bat or flash_all.sh file".into());
    }
    let metadata = std::fs::metadata(script).map_err(|error| error.to_string())?;
    if !metadata.is_file() || metadata.len() == 0 || metadata.len() > 2 * 1024 * 1024 {
        return Err("Fastboot script must be a non-empty regular file under 2 MiB".into());
    }
    let contents = std::fs::read_to_string(script)
        .map_err(|error| format!("Fastboot script is not valid UTF-8: {error}"))?;
    let root = script
        .parent()
        .ok_or_else(|| "Fastboot script has no parent directory".to_owned())?;
    let parsed = fckmi_fastboot::rom_script::parse_flash_script(&contents, root)
        .map_err(|error| error.to_string())?;
    if parsed.is_empty() {
        return Err("The selected script contains no supported flash actions".into());
    }

    let fastboot = fckmi_fastboot::Fastboot::discover().map_err(|error| error.to_string())?;
    let device = current_fastboot_device(&fastboot, &serial)?;
    let codename = device
        .codename
        .as_deref()
        .ok_or_else(|| "Device codename is unavailable".to_owned())?;
    let (operation, target) = match device.mode {
        ConnectionMode::Fastboot => ("fastboot.flash_rom", FlashTarget::Fastboot),
        ConnectionMode::Fastbootd => ("fastboot.fastbootd_flash", FlashTarget::Fastbootd),
        ConnectionMode::Edl9008 => return Err("Fastboot mode is required".into()),
    };
    // Review preparation is strictly read-only; the executor applies the
    // profile's write grants and operation-specific permissions again.
    let profile = fckmi_devices::profile(codename)
        .ok_or_else(|| format!("No device profile is available for {codename}"))?;
    if operation == "fastboot.fastbootd_flash" && profile.fastbootd != "yes" {
        return Err(format!(
            "Fastbootd is not confirmed by the {codename} profile"
        ));
    }
    if device.bootloader_unlocked != Some(true) {
        return Err("Fastboot must confirm that the bootloader is unlocked".into());
    }

    let partition_names = parsed
        .iter()
        .filter(|action| {
            matches!(
                action.kind,
                FlashActionKind::Flash | FlashActionKind::Erase | FlashActionKind::WipeUserdata
            )
        })
        .map(|action| action.partition.clone())
        .collect::<Vec<_>>();
    let live_layout = fastboot
        .inspect_layout(&serial, &partition_names)
        .map_err(|error| error.to_string())?;
    let device_region = fastboot.getvar(&serial, "region").ok();
    let rom_archive_provenance =
        verify_rom_archive_provenance(&app, script, root, &parsed, codename)?;
    let rom_preflight = fckmi_fastboot::rom_preflight::check_rom_compatibility(
        root,
        device_region.as_deref(),
        &target,
        &parsed,
        &live_layout,
        &profile,
        rom_archive_provenance.is_some(),
    );
    let plan = fckmi_fastboot::build_rom_flash_plan(
        serial,
        codename.to_owned(),
        operation.to_owned(),
        target.clone(),
        &parsed,
        &profile.allowed_partitions,
        |partition| {
            fastboot
                .partition_size(&device.serial, partition)
                .map_err(|error| error.to_string())
        },
    )?;
    let image_sha256 = plan
        .actions
        .iter()
        .find(|action| !action.expected_sha256.is_empty())
        .map(|action| action.expected_sha256.clone())
        .unwrap_or_default();
    tracing::info!(serial = %plan.device_serial, actions = plan.actions.len(), "Fastboot ROM dry-run plan prepared; no device commands executed");
    Ok(FlashReview {
        plan,
        device_model: device.model.unwrap_or_else(|| codename.to_owned()),
        image_sha256,
        rom_preflight: Some(rom_preflight),
        rom_script_path: Some(script.to_string_lossy().into_owned()),
        rom_archive_provenance,
    })
}

#[tauri::command]
fn execute_fastboot_flash(
    app: tauri::AppHandle,
    reviewed_review: FlashReview,
    confirmation_serial: String,
) -> Result<FlashExecutionResult, String> {
    let reviewed_plan = reviewed_review.plan;
    if !reviewed_plan.dry_run {
        return Err("Only a dry-run plan can be submitted for final review".into());
    }
    if confirmation_serial != reviewed_plan.device_serial {
        return Err("Type the exact device serial to confirm this write".into());
    }
    let fastboot = fckmi_fastboot::Fastboot::discover().map_err(|error| error.to_string())?;
    let device = current_fastboot_device(&fastboot, &reviewed_plan.device_serial)?;
    if device.codename.as_deref() != Some(reviewed_plan.expected_codename.as_str()) {
        return Err("Device codename changed after review".into());
    }
    let profile = profile_operation(&reviewed_plan.expected_codename, &reviewed_plan.operation)?;
    if reviewed_plan.operation == "fastboot.flash_rom" {
        let script_path = reviewed_review
            .rom_script_path
            .as_deref()
            .ok_or_else(|| "Reviewed ROM script path is missing; prepare a new plan".to_owned())?;
        let script = Path::new(script_path);
        let script_metadata = std::fs::metadata(script).map_err(|error| error.to_string())?;
        if !script_metadata.is_file()
            || script_metadata.len() == 0
            || script_metadata.len() > 2 * 1024 * 1024
        {
            return Err("Reviewed ROM script changed size or type; prepare a new plan".into());
        }
        let contents = std::fs::read_to_string(script)
            .map_err(|error| format!("Cannot re-read reviewed ROM script: {error}"))?;
        let root = script
            .parent()
            .ok_or_else(|| "ROM script has no parent directory".to_owned())?;
        let parsed = fckmi_fastboot::rom_script::parse_flash_script(&contents, root)
            .map_err(|error| format!("ROM script changed or is no longer supported: {error}"))?;
        let target = match device.mode {
            ConnectionMode::Fastboot => FlashTarget::Fastboot,
            ConnectionMode::Fastbootd => FlashTarget::Fastbootd,
            ConnectionMode::Edl9008 => return Err("Fastboot mode is required".into()),
        };
        let verified_provenance = verify_rom_archive_provenance(
            &app,
            script,
            root,
            &parsed,
            &reviewed_plan.expected_codename,
        )?
        .ok_or_else(|| {
            "ROM archive is not authenticated by the signed firmware catalog".to_owned()
        })?;
        if reviewed_review.rom_archive_provenance.as_ref() != Some(&verified_provenance) {
            return Err("ROM archive provenance changed after review; prepare a new plan".into());
        }
        let names = parsed
            .iter()
            .filter(|action| {
                matches!(
                    action.kind,
                    FlashActionKind::Flash | FlashActionKind::Erase | FlashActionKind::WipeUserdata
                )
            })
            .map(|action| action.partition.clone())
            .collect::<Vec<_>>();
        let live_layout = fastboot
            .inspect_layout(&reviewed_plan.device_serial, &names)
            .map_err(|error| error.to_string())?;
        let device_region = fastboot.getvar(&reviewed_plan.device_serial, "region").ok();
        let preflight = fckmi_fastboot::rom_preflight::check_rom_compatibility(
            root,
            device_region.as_deref(),
            &target,
            &parsed,
            &live_layout,
            &profile,
            true,
        );
        if !preflight.can_flash() {
            return Err(format!(
                "ROM compatibility preflight blocks writing: {}",
                preflight.blockers.join("; ")
            ));
        }
        let fresh_plan = fckmi_fastboot::build_rom_flash_plan(
            reviewed_plan.device_serial.clone(),
            reviewed_plan.expected_codename.clone(),
            reviewed_plan.operation.clone(),
            target,
            &parsed,
            &profile.allowed_partitions,
            |partition| {
                fastboot
                    .partition_size(&reviewed_plan.device_serial, partition)
                    .map_err(|error| error.to_string())
            },
        )?;
        if serde_json::to_value(&fresh_plan).map_err(|error| error.to_string())?
            != serde_json::to_value(&reviewed_plan).map_err(|error| error.to_string())?
        {
            return Err(
                "ROM contents or live facts changed after review; prepare a new plan".into(),
            );
        }
    }
    for action in &reviewed_plan.actions {
        if !matches!(
            action.target,
            FlashTarget::Fastboot | FlashTarget::Fastbootd
        ) || (matches!(
            action.kind,
            FlashActionKind::Flash | FlashActionKind::Erase | FlashActionKind::WipeUserdata
        ) && !profile_partition_allowed(&profile, &action.partition))
        {
            return Err(format!(
                "Partition {} is blocked by the {} Fastboot profile",
                action.partition, profile.codename
            ));
        }
        if matches!(
            action.kind,
            FlashActionKind::Flash | FlashActionKind::Erase | FlashActionKind::WipeUserdata
        ) {
            let current_size = fastboot
                .partition_size(&reviewed_plan.device_serial, &action.partition)
                .map_err(|error| error.to_string())?;
            if Some(current_size) != action.partition_size {
                return Err(format!(
                    "Partition size for {} changed after review; prepare a new plan",
                    action.partition
                ));
            }
        }
    }
    let partition_name = reviewed_plan
        .actions
        .iter()
        .map(|action| action.partition.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let mut executable_plan = reviewed_plan;
    executable_plan.dry_run = false;
    let log = fastboot
        .execute_confirmed(&executable_plan, &device, true)
        .map_err(|error| error.to_string())?;
    tracing::info!(serial = %executable_plan.device_serial, partition = %partition_name, "Confirmed Fastboot flash completed");
    Ok(FlashExecutionResult {
        log,
        device_serial: executable_plan.device_serial,
        partition: partition_name,
    })
}

#[derive(Serialize, Clone)]
struct FirmwareProgress {
    codename: String,
    version: String,
    downloaded_bytes: u64,
    total_bytes: Option<u64>,
}

#[derive(Serialize)]
struct DownloadSummary {
    path: String,
    bytes: u64,
    sha256: String,
    trusted_checksum_verified: bool,
}

#[derive(Serialize)]
struct ImportSummary {
    kind: String,
    destination: String,
    imported_files: usize,
    bytes: u64,
    source_sha256: String,
    xml_operations: Option<usize>,
}

#[derive(Serialize)]
struct FastbootScriptAnalysis {
    script_path: String,
    actions: Vec<FastbootScriptAction>,
    executable: bool,
}

#[derive(Serialize)]
struct FastbootScriptAction {
    kind: FlashActionKind,
    partition: String,
    image_path: String,
    image_size: u64,
    sha256: Option<String>,
    argument: Option<String>,
    product_guard: Option<String>,
    line: usize,
}

/// Parses a Fastboot ROM script as data. The script itself is never executed.
#[tauri::command]
fn analyze_fastboot_script(script_path: String) -> Result<FastbootScriptAnalysis, String> {
    let script = Path::new(&script_path);
    let extension = script
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default();
    if !extension.eq_ignore_ascii_case("bat") && !extension.eq_ignore_ascii_case("sh") {
        return Err("Select a flash_all.bat or flash_all.sh file".into());
    }
    let metadata = std::fs::metadata(script).map_err(|error| error.to_string())?;
    if !metadata.is_file() || metadata.len() == 0 || metadata.len() > 2 * 1024 * 1024 {
        return Err("Fastboot script must be a non-empty regular file under 2 MiB".into());
    }
    let contents = std::fs::read_to_string(script)
        .map_err(|error| format!("Fastboot script is not valid UTF-8: {error}"))?;
    let root = script
        .parent()
        .ok_or_else(|| "Fastboot script has no parent directory".to_owned())?;
    let parsed = fckmi_fastboot::rom_script::parse_flash_script(&contents, root)
        .map_err(|error| error.to_string())?;
    let actions = parsed
        .into_iter()
        .map(|action| {
            let (image_path, image_size, sha256) = if action.kind == FlashActionKind::Flash {
                let metadata =
                    std::fs::metadata(&action.image_path).map_err(|error| error.to_string())?;
                let sha256 = fckmi_security::sha256_file(&action.image_path)
                    .map_err(|error| error.to_string())?;
                (
                    action.image_path.to_string_lossy().into_owned(),
                    metadata.len(),
                    Some(sha256),
                )
            } else {
                (String::new(), 0, None)
            };
            Ok(FastbootScriptAction {
                kind: action.kind,
                partition: action.partition,
                image_path,
                image_size,
                sha256,
                argument: action.argument,
                product_guard: action.product_guard,
                line: action.line,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    tracing::info!(script = %script_path, actions = actions.len(), "Fastboot ROM script parsed; no commands executed");
    Ok(FastbootScriptAnalysis {
        script_path,
        actions,
        executable: false,
    })
}

#[tauri::command]
async fn import_firmware(app: tauri::AppHandle, source: String) -> Result<ImportSummary, String> {
    let source = Path::new(&source).to_path_buf();
    if !source.is_file() {
        return Err("Selected firmware file is not accessible".into());
    }
    let xml_operations = if source
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("xml"))
    {
        let metadata = std::fs::metadata(&source).map_err(|error| error.to_string())?;
        if metadata.len() > 4 * 1024 * 1024 {
            return Err("EDL XML exceeds the 4 MiB validation limit".into());
        }
        let name = source
            .file_name()
            .and_then(|value| value.to_str())
            .ok_or_else(|| "Invalid XML filename".to_owned())?
            .to_ascii_lowercase();
        let contents = std::fs::read_to_string(&source).map_err(|error| error.to_string())?;
        let operations = if name.starts_with("rawprogram") {
            fckmi_edl::xml::validate_rawprogram_xml(&contents)
                .map_err(|error| format!("Rawprogram XML validation failed: {error}"))?
                .len()
        } else if name.starts_with("patch") {
            fckmi_edl::xml::validate_patch_xml(&contents)
                .map_err(|error| format!("Patch XML validation failed: {error}"))?
                .len()
        } else {
            return Err("EDL XML filename must begin with rawprogram or patch".into());
        };
        Some(operations)
    } else {
        None
    };
    let source_sha256 = fckmi_security::sha256_file(&source).map_err(|error| error.to_string())?;
    let destination_root = app
        .path()
        .app_data_dir()
        .map_err(|error| error.to_string())?
        .join("imports");
    std::fs::create_dir_all(&destination_root).map_err(|error| error.to_string())?;
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|error| error.to_string())?
        .as_nanos();
    let destination = destination_root.join(unique.to_string());
    let origin_source = source.clone();
    let origin_source_sha256 = source_sha256.clone();
    let report = tauri::async_runtime::spawn_blocking(move || {
        fckmi_firmware::import::import_local(&source, &destination, 100_000, 4 * 1024 * 1024 * 1024)
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(|error| error.to_string())?;
    if matches!(
        &report.kind,
        fckmi_firmware::import::LocalFirmwareKind::FastbootArchive
            | fckmi_firmware::import::LocalFirmwareKind::EdlArchive
            | fckmi_firmware::import::LocalFirmwareKind::RecoveryZip
    ) {
        if let Err(error) = fckmi_firmware::import::write_archive_origin(
            &report.destination,
            &origin_source,
            &origin_source_sha256,
        ) {
            let _ = std::fs::remove_dir_all(&report.destination);
            return Err(error.to_string());
        }
    }
    let kind = match report.kind {
        fckmi_firmware::import::LocalFirmwareKind::FastbootArchive => "Fastboot archive",
        fckmi_firmware::import::LocalFirmwareKind::EdlArchive => "EDL archive",
        fckmi_firmware::import::LocalFirmwareKind::RecoveryZip => "Recovery ZIP",
        fckmi_firmware::import::LocalFirmwareKind::Image => "Partition image",
        fckmi_firmware::import::LocalFirmwareKind::RawprogramXml => "Rawprogram XML",
        fckmi_firmware::import::LocalFirmwareKind::PatchXml => "Patch XML",
    };
    tracing::info!(
        kind,
        imported_files = report.imported_files,
        bytes = report.bytes,
        xml_operations = ?xml_operations,
        "Firmware package imported locally"
    );
    Ok(ImportSummary {
        kind: kind.into(),
        destination: report.destination.to_string_lossy().into_owned(),
        imported_files: report.imported_files,
        bytes: report.bytes,
        source_sha256,
        xml_operations,
    })
}

#[derive(Serialize)]
struct EdlDeviceResult {
    devices: Vec<fckmi_edl::EdlDevice>,
    backend_available: bool,
    message: Option<String>,
}

#[derive(Serialize)]
struct EdlBackupResult {
    path: String,
    log: String,
    bytes: u64,
    sha256: String,
}

#[derive(Serialize)]
struct BackupEntry {
    path: String,
    name: String,
    bytes: u64,
}

#[derive(Serialize)]
struct BackupVerification {
    path: String,
    bytes: u64,
    sha256: String,
}

#[derive(Serialize)]
struct EdlFlashResult {
    log: String,
    sha256: String,
    bytes: u64,
    partitions: Vec<String>,
}

fn parse_storage(value: &str) -> Result<fckmi_edl::StorageType, String> {
    match value {
        "emmc" => Ok(fckmi_edl::StorageType::Emmc),
        "ufs" => Ok(fckmi_edl::StorageType::Ufs),
        "nvme" => Ok(fckmi_edl::StorageType::Nvme),
        "nand" => Ok(fckmi_edl::StorageType::Nand),
        _ => Err("Storage type must be emmc, ufs, nvme or nand".into()),
    }
}

fn validate_edl_serial(serial: &str) -> Result<(), String> {
    let found = fckmi_edl::detect_devices().map_err(|error| error.to_string())?;
    if found
        .iter()
        .filter(|device| device.product_id == 0x9008)
        .filter_map(|device| device.qdl_serial.as_deref())
        .any(|value| value == serial)
    {
        Ok(())
    } else {
        Err("Selected EDL USB serial is no longer connected or could not be identified".into())
    }
}

fn storage_name(storage: fckmi_edl::StorageType) -> &'static str {
    match storage {
        fckmi_edl::StorageType::Emmc => "emmc",
        fckmi_edl::StorageType::Ufs => "ufs",
        fckmi_edl::StorageType::Nvme => "nvme",
        fckmi_edl::StorageType::Nand => "nand",
    }
}

fn backup_manifest_path(image: &Path) -> PathBuf {
    let filename = image
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("backup");
    image.with_file_name(format!("{filename}.manifest.json"))
}

#[tauri::command]
async fn prepare_edl_flash(
    codename: String,
    loader_path: String,
    storage: String,
    lun: u8,
    serial: String,
    partition: String,
    image_path: String,
) -> Result<FlashReview, String> {
    let profile = profile_operation(&codename, "edl.review_flash_plan")?;
    let storage_type = parse_storage(&storage)?;
    validate_profile_storage(&profile, storage_type)?;
    validate_edl_serial(&serial)?;
    let loader = Path::new(&loader_path);
    if !loader.is_file() {
        return Err("Select a compatible programmer you are authorized to use".into());
    }
    let image = Path::new(&image_path);
    let metadata = std::fs::metadata(image).map_err(|error| error.to_string())?;
    let image_extension_ok = image
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("img") || extension.eq_ignore_ascii_case("bin")
        });
    if !image_extension_ok || !metadata.is_file() || metadata.len() == 0 {
        return Err("Selected image is empty or is not a regular file".into());
    }
    let image_sha256 = fckmi_security::sha256_file(image).map_err(|error| error.to_string())?;
    let loader_for_read = loader_path.clone();
    let serial_for_read = serial.clone();
    let partitions = tauri::async_runtime::spawn_blocking(move || {
        let output = fckmi_edl::read_gpt(
            Path::new(&loader_for_read),
            storage_type,
            lun,
            Some(&serial_for_read),
        )
        .map_err(|error| error.to_string())?;
        Ok::<_, String>(fckmi_edl::parse_gpt(&output))
    })
    .await
    .map_err(|error| error.to_string())??;
    let target = partitions
        .iter()
        .find(|entry| entry.name == partition)
        .ok_or_else(|| "Selected partition was not found in the live GPT".to_owned())?;
    if metadata.len() > target.size_bytes {
        return Err("Image exceeds the live GPT partition size".into());
    }
    tracing::warn!(serial = %serial, partition = %partition, bytes = metadata.len(), "EDL write dry-run plan prepared; no device write issued");
    let plan = FlashPlan {
        device_serial: serial,
        expected_codename: codename.clone(),
        operation: "edl.flash".into(),
        actions: vec![FlashAction {
            kind: FlashActionKind::Flash,
            target: FlashTarget::Edl {
                loader_path,
                storage,
                lun,
                start_sector: target.start_sector,
            },
            partition,
            image_path,
            image_size: metadata.len(),
            expected_sha256: image_sha256.clone(),
            partition_size: Some(target.size_bytes),
            argument: None,
        }],
        erases_user_data: false,
        dry_run: true,
    };
    plan.validate().map_err(|error| error.to_string())?;
    Ok(FlashReview {
        plan,
        device_model: format!(
            "{} (owner-selected; EDL does not identify model)",
            profile.marketing_names.join(" / ")
        ),
        image_sha256,
        rom_preflight: None,
        rom_script_path: None,
        rom_archive_provenance: None,
    })
}

#[tauri::command]
async fn execute_edl_flash(
    reviewed_plan: FlashReview,
    confirmation_serial: String,
    confirmed_codename: String,
) -> Result<EdlFlashResult, String> {
    let reviewed_plan = reviewed_plan.plan;
    if !reviewed_plan.dry_run || confirmation_serial != reviewed_plan.device_serial {
        return Err("A dry-run plan and exact serial confirmation are required".into());
    }
    let profile = profile_operation(&reviewed_plan.expected_codename, "edl.flash")?;
    if confirmed_codename != reviewed_plan.expected_codename {
        return Err("Owner confirmation must match the exact planned device codename".into());
    }
    reviewed_plan
        .validate()
        .map_err(|error| error.to_string())?;
    let first = reviewed_plan
        .actions
        .first()
        .ok_or_else(|| "EDL plan has no actions".to_owned())?;
    let FlashTarget::Edl {
        loader_path,
        storage,
        lun,
        ..
    } = &first.target
    else {
        return Err("EDL execution accepts EDL-targeted FlashPlan actions only".into());
    };
    let mut layout = Vec::with_capacity(reviewed_plan.actions.len());
    let mut seen_partitions = std::collections::HashSet::new();
    let mut total_bytes = 0u64;
    for action in &reviewed_plan.actions {
        if !seen_partitions.insert(action.partition.as_str()) {
            return Err(format!(
                "Partition {} appears more than once in the EDL plan",
                action.partition
            ));
        }
        if !profile_partition_allowed(&profile, &action.partition) {
            return Err(format!(
                "Partition {} is blocked by the {} EDL profile",
                action.partition, profile.codename
            ));
        }
        let FlashTarget::Edl {
            loader_path: action_loader,
            storage: action_storage,
            lun: action_lun,
            start_sector,
        } = &action.target
        else {
            return Err("EDL execution accepts EDL-targeted FlashPlan actions only".into());
        };
        if action_loader != loader_path || action_storage != storage || action_lun != lun {
            return Err("Every EDL action must use the same loader, storage type, and LUN".into());
        }
        let image = Path::new(&action.image_path);
        let image_extension_ok = image
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| {
                extension.eq_ignore_ascii_case("img") || extension.eq_ignore_ascii_case("bin")
            });
        let metadata = std::fs::metadata(image).map_err(|error| error.to_string())?;
        if !image_extension_ok || !metadata.is_file() || metadata.len() != action.image_size {
            return Err(format!(
                "Image for {} changed type or size after review",
                action.partition
            ));
        }
        let digest = fckmi_security::sha256_file(image).map_err(|error| error.to_string())?;
        if !digest.eq_ignore_ascii_case(&action.expected_sha256) {
            return Err(format!(
                "Image for {} changed after review; prepare a new EDL plan",
                action.partition
            ));
        }
        let partition_size = action
            .partition_size
            .ok_or_else(|| format!("EDL plan is missing the GPT size for {}", action.partition))?;
        if metadata.len() > partition_size {
            return Err(format!(
                "Image for {} exceeds its live GPT partition",
                action.partition
            ));
        }
        total_bytes = total_bytes
            .checked_add(metadata.len())
            .ok_or_else(|| "Total EDL image size overflows".to_owned())?;
        layout.push((action.partition.clone(), *start_sector, partition_size));
    }
    validate_edl_serial(&reviewed_plan.device_serial)?;
    let storage_type = parse_storage(storage)?;
    let loader = loader_path.clone();
    let serial = reviewed_plan.device_serial.clone();
    let lun = *lun;
    let expected_layout = layout.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let output = fckmi_edl::read_gpt(Path::new(&loader), storage_type, lun, Some(&serial))
            .map_err(|error| error.to_string())?;
        let live = fckmi_edl::parse_gpt(&output);
        for (partition, start_sector, size) in &expected_layout {
            let entry = live
                .iter()
                .find(|entry| entry.name == *partition)
                .ok_or_else(|| format!("Partition {partition} disappeared from the live GPT"))?;
            if entry.start_sector != *start_sector || entry.size_bytes != *size {
                return Err(format!(
                    "Live GPT changed for {partition}; prepare a new EDL plan"
                ));
            }
        }
        Ok::<_, String>(())
    })
    .await
    .map_err(|error| error.to_string())??;
    let mut executable_plan = reviewed_plan.clone();
    executable_plan.dry_run = false;
    executable_plan
        .confirm_edl_and_validate(
            &reviewed_plan.device_serial,
            &confirmed_codename,
            &profile.allowed_operations,
        )
        .map_err(|error| error.to_string())?;
    let loader_path = loader_path.clone();
    let serial = reviewed_plan.device_serial.clone();
    let codename = reviewed_plan.expected_codename.clone();
    let actions = reviewed_plan.actions.clone();
    let log = tauri::async_runtime::spawn_blocking(move || {
        let mut outputs = Vec::with_capacity(actions.len());
        for action in actions {
            let partition_size = action
                .partition_size
                .ok_or_else(|| "missing GPT partition size".to_owned())?;
            let request = fckmi_edl::EdlWriteRequest {
                codename: &codename,
                loader: Path::new(&loader_path),
                storage: storage_type,
                lun,
                serial: &serial,
                partition: &action.partition,
                image: Path::new(&action.image_path),
                expected_sha256: &action.expected_sha256,
                partition_size,
            };
            let output = fckmi_edl::write_partition_confirmed(request, true).map_err(|error| {
                format!(
                    "EDL write failed for {}. Earlier actions may already be written: {error}",
                    action.partition
                )
            })?;
            outputs.push(format!("{}: {}", action.partition, output));
        }
        Ok::<_, String>(outputs.join("\n"))
    })
    .await
    .map_err(|error| error.to_string())??;
    let hashes = reviewed_plan
        .actions
        .iter()
        .map(|action| format!("{}={}", action.partition, action.expected_sha256))
        .collect::<Vec<_>>()
        .join("; ");
    let partitions = reviewed_plan
        .actions
        .iter()
        .map(|action| action.partition.clone())
        .collect::<Vec<_>>();
    tracing::warn!(partitions = %partitions.join(", "), bytes = total_bytes, "Owner-confirmed EDL FlashPlan completed");
    Ok(EdlFlashResult {
        log,
        sha256: hashes,
        bytes: total_bytes,
        partitions,
    })
}

#[tauri::command]
async fn read_edl_gpt(
    codename: String,
    loader_path: String,
    storage: String,
    lun: u8,
    serial: String,
) -> Result<Vec<fckmi_edl::EdlPartition>, String> {
    let profile = profile_operation(&codename, "edl.read_gpt")?;
    let storage = parse_storage(&storage)?;
    validate_profile_storage(&profile, storage)?;
    validate_edl_serial(&serial)?;
    let output = tauri::async_runtime::spawn_blocking(move || {
        fckmi_edl::read_gpt(Path::new(&loader_path), storage, lun, Some(&serial))
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(|error| error.to_string())?;
    let partitions = fckmi_edl::parse_gpt(&output);
    if partitions.is_empty() {
        return Err("qdl-rs returned no parseable GPT entries".into());
    }
    tracing::info!(partition_count = partitions.len(), "EDL GPT read completed");
    Ok(partitions)
}

#[tauri::command]
async fn prepare_edl_xml_flash(
    codename: String,
    loader_path: String,
    storage: String,
    lun: u8,
    serial: String,
    xml_path: String,
) -> Result<FlashReview, String> {
    let profile = profile_operation(&codename, "edl.review_flash_plan")?;
    let storage_type = parse_storage(&storage)?;
    validate_profile_storage(&profile, storage_type)?;
    validate_edl_serial(&serial)?;
    let loader = Path::new(&loader_path);
    if !loader.is_file() {
        return Err("Select a compatible programmer you are authorized to use".into());
    }
    let source = Path::new(&xml_path);
    if !source.is_file()
        || source
            .extension()
            .and_then(|value| value.to_str())
            .is_none_or(|value| !value.eq_ignore_ascii_case("xml"))
    {
        return Err("Select a rawprogram XML file".into());
    }
    let metadata = std::fs::metadata(source).map_err(|error| error.to_string())?;
    if metadata.len() == 0 || metadata.len() > 4 * 1024 * 1024 {
        return Err("rawprogram XML is empty or exceeds the 4 MiB validation limit".into());
    }
    let xml = std::fs::read_to_string(source).map_err(|error| error.to_string())?;
    let entries =
        fckmi_edl::xml::validate_rawprogram_xml(&xml).map_err(|error| error.to_string())?;
    let root = source
        .parent()
        .ok_or_else(|| "XML file has no parent directory".to_owned())?
        .to_path_buf();
    let loader_for_gpt = loader_path.clone();
    let serial_for_gpt = serial.clone();
    let live_gpt = tauri::async_runtime::spawn_blocking(move || {
        let output = fckmi_edl::read_gpt(
            Path::new(&loader_for_gpt),
            storage_type,
            lun,
            Some(&serial_for_gpt),
        )
        .map_err(|error| error.to_string())?;
        let partitions = fckmi_edl::parse_gpt(&output);
        if partitions.is_empty() {
            return Err("qdl-rs returned no parseable GPT entries".into());
        }
        Ok::<_, String>(partitions)
    })
    .await
    .map_err(|error| error.to_string())??;
    let gpt_partition_names = live_gpt
        .iter()
        .map(|partition| partition.name.clone())
        .collect::<Vec<_>>();
    let plan = fckmi_edl::rawprogram_to_flash_plan(
        &entries,
        &root,
        &live_gpt,
        fckmi_edl::RawProgramPlanOptions {
            device_serial: &serial,
            codename: &codename,
            allowed_partitions: &gpt_partition_names,
            loader_path: loader,
            storage: storage_type,
            lun,
        },
    )?;
    let image_sha256 = plan.actions[0].expected_sha256.clone();
    Ok(FlashReview {
        device_model: format!(
            "{} (owner-selected; EDL does not identify model)",
            profile.marketing_names.join(" / ")
        ),
        plan,
        image_sha256,
        rom_preflight: None,
        rom_script_path: None,
        rom_archive_provenance: None,
    })
}

#[tauri::command]
async fn backup_edl_partition(
    app: tauri::AppHandle,
    codename: String,
    loader_path: String,
    storage: String,
    lun: u8,
    serial: String,
    partition: String,
) -> Result<EdlBackupResult, String> {
    let profile = profile_operation(&codename, "edl.backup")?;
    let storage = parse_storage(&storage)?;
    validate_profile_storage(&profile, storage)?;
    validate_edl_serial(&serial)?;
    if !partition
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
        || partition.is_empty()
    {
        return Err("Invalid partition name".into());
    }
    let loader = Path::new(&loader_path);
    if !loader.is_file() {
        return Err("Select a compatible programmer you are authorized to use".into());
    }
    let loader_for_gpt = loader_path.clone();
    let serial_for_gpt = serial.clone();
    let requested_partition = partition.clone();
    let gpt = tauri::async_runtime::spawn_blocking(move || {
        let output = fckmi_edl::read_gpt(
            Path::new(&loader_for_gpt),
            storage,
            lun,
            Some(&serial_for_gpt),
        )
        .map_err(|error| error.to_string())?;
        fckmi_edl::parse_gpt(&output)
            .into_iter()
            .find(|entry| entry.name == requested_partition)
            .ok_or_else(|| "Selected partition was not found in the live GPT".to_owned())
    })
    .await
    .map_err(|error| error.to_string())??;
    let directory = app
        .path()
        .app_data_dir()
        .map_err(|error| error.to_string())?
        .join("backups")
        .join("edl")
        .join(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_err(|error| error.to_string())?
                .as_nanos()
                .to_string(),
        );
    let image = directory.join(&partition);
    let partition_log = partition.clone();
    let serial_for_backup = serial.clone();
    let partition_for_backup = partition.clone();
    let path = tauri::async_runtime::spawn_blocking({
        let directory = directory.clone();
        move || {
            fckmi_edl::backup_partition(
                Path::new(&loader_path),
                storage,
                lun,
                Some(&serial_for_backup),
                &partition_for_backup,
                &directory,
            )
        }
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(|error| error.to_string())?;
    let metadata = std::fs::metadata(&image).map_err(|error| error.to_string())?;
    let sha256 = fckmi_security::sha256_file(&image).map_err(|error| error.to_string())?;
    if metadata.len() == 0 || metadata.len() != gpt.size_bytes {
        let _ = std::fs::remove_file(&image);
        return Err("qdl-rs backup size does not match the full live GPT partition".into());
    }
    let image_file = image
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| "Invalid backup filename".to_owned())?
        .to_owned();
    let manifest = fckmi_edl::BackupManifest {
        schema_version: 1,
        device_serial: serial.clone(),
        storage: storage_name(storage).to_owned(),
        lun,
        partition: partition.clone(),
        start_sector: gpt.start_sector,
        partition_size: gpt.size_bytes,
        image_file,
        image_bytes: metadata.len(),
        sha256: sha256.clone(),
    };
    let manifest_path = backup_manifest_path(&image);
    let manifest_bytes = serde_json::to_vec_pretty(&manifest).map_err(|error| error.to_string())?;
    std::fs::write(&manifest_path, manifest_bytes).map_err(|error| error.to_string())?;
    tracing::info!(partition = %partition_log, bytes = metadata.len(), sha256 = %sha256, "EDL partition backup completed");
    Ok(EdlBackupResult {
        path: image.to_string_lossy().into_owned(),
        log: path,
        bytes: metadata.len(),
        sha256,
    })
}

#[tauri::command]
async fn prepare_backup_restore(
    app: tauri::AppHandle,
    codename: String,
    path: String,
    loader_path: String,
    storage: String,
    lun: u8,
    serial: String,
) -> Result<FlashReview, String> {
    let root = app
        .path()
        .app_data_dir()
        .map_err(|error| error.to_string())?
        .join("backups")
        .join("edl")
        .canonicalize()
        .map_err(|error| error.to_string())?;
    let image = Path::new(&path)
        .canonicalize()
        .map_err(|error| error.to_string())?;
    if !image.starts_with(&root) || !image.is_file() {
        return Err("Restore accepts only managed EDL backup files".into());
    }
    let manifest_path = backup_manifest_path(&image);
    let metadata = std::fs::metadata(&manifest_path).map_err(|error| error.to_string())?;
    if metadata.len() == 0 || metadata.len() > 64 * 1024 {
        return Err("Backup manifest is missing or exceeds its validation limit".into());
    }
    let manifest: fckmi_edl::BackupManifest =
        serde_json::from_slice(&std::fs::read(&manifest_path).map_err(|error| error.to_string())?)
            .map_err(|error| format!("Invalid backup manifest: {error}"))?;
    manifest
        .validate_file(&image, &serial, &storage, lun)
        .map_err(|error| error.to_string())?;
    let expected_start_sector = manifest.start_sector;
    let expected_partition_size = manifest.partition_size;
    let partition = manifest.partition.clone();
    let review = prepare_edl_flash(
        codename,
        loader_path,
        storage,
        lun,
        serial,
        partition,
        image.to_string_lossy().into_owned(),
    )
    .await?;
    let action = review
        .plan
        .actions
        .first()
        .ok_or_else(|| "Restore plan has no partition action".to_owned())?;
    let FlashTarget::Edl { start_sector, .. } = &action.target else {
        return Err("Restore plan does not target EDL".into());
    };
    if *start_sector != expected_start_sector
        || action.partition_size != Some(expected_partition_size)
    {
        return Err("Backup partition layout does not match the live GPT".into());
    }
    Ok(review)
}

#[tauri::command]
fn list_backups(app: tauri::AppHandle) -> Result<Vec<BackupEntry>, String> {
    let root = app
        .path()
        .app_data_dir()
        .map_err(|error| error.to_string())?
        .join("backups")
        .join("edl");
    if !root.exists() {
        return Ok(Vec::new());
    }
    let mut pending = vec![root];
    let mut entries = Vec::new();
    while let Some(directory) = pending.pop() {
        for item in std::fs::read_dir(directory).map_err(|error| error.to_string())? {
            let item = item.map_err(|error| error.to_string())?;
            let file_type = item.file_type().map_err(|error| error.to_string())?;
            if file_type.is_dir() {
                pending.push(item.path());
            } else if file_type.is_file() {
                let path = item.path();
                if path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.ends_with(".manifest.json"))
                {
                    continue;
                }
                let metadata = item.metadata().map_err(|error| error.to_string())?;
                entries.push(BackupEntry {
                    name: path
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or("backup")
                        .to_owned(),
                    path: path.to_string_lossy().into_owned(),
                    bytes: metadata.len(),
                });
            }
        }
    }
    entries.sort_by(|left, right| left.path.cmp(&right.path));
    Ok(entries)
}

#[tauri::command]
fn verify_backup(app: tauri::AppHandle, path: String) -> Result<BackupVerification, String> {
    let root = app
        .path()
        .app_data_dir()
        .map_err(|error| error.to_string())?
        .join("backups")
        .join("edl")
        .canonicalize()
        .map_err(|error| error.to_string())?;
    let backup = Path::new(&path)
        .canonicalize()
        .map_err(|error| error.to_string())?;
    if !backup.starts_with(&root) || !backup.is_file() {
        return Err("Only files in the managed EDL backup directory can be verified".into());
    }
    let metadata = std::fs::metadata(&backup).map_err(|error| error.to_string())?;
    let sha256 = fckmi_security::sha256_file(&backup).map_err(|error| error.to_string())?;
    tracing::info!(path = %backup.display(), bytes = metadata.len(), sha256 = %sha256, "Managed backup integrity hash computed");
    Ok(BackupVerification {
        path: backup.to_string_lossy().into_owned(),
        bytes: metadata.len(),
        sha256,
    })
}

#[tauri::command]
fn detect_edl_devices() -> EdlDeviceResult {
    let qdl_available = fckmi_edl::qdl_rs_status().is_ok();
    match fckmi_edl::detect_devices() {
        Ok(devices) => EdlDeviceResult {
            devices,
            backend_available: qdl_available,
            message: if qdl_available {
                None
            } else {
                Some("Install qdl-rs to start an EDL session; no programmer is bundled.".into())
            },
        },
        Err(error) => EdlDeviceResult {
            devices: vec![],
            backend_available: qdl_available,
            message: Some(error.to_string()),
        },
    }
}

#[tauri::command]
fn device_compatibility_catalog(
    app: tauri::AppHandle,
) -> Result<Vec<fckmi_devices::DeviceProfile>, String> {
    let directory = app
        .path()
        .app_config_dir()
        .map_err(|error| error.to_string())?
        .join("device-profiles");
    Ok(fckmi_devices::profiles_with_external(&directory))
}

#[tauri::command]
fn detect_fastboot_devices(app: tauri::AppHandle) -> DeviceResult {
    tracing::info!("Starting Fastboot device discovery");
    let extension_profiles = app
        .path()
        .app_config_dir()
        .ok()
        .map(|path| fckmi_devices::profiles_with_external(&path.join("device-profiles")))
        .unwrap_or_else(fckmi_devices::profiles);
    match fckmi_fastboot::Fastboot::discover() {
        Ok(fastboot) => match fastboot.enumerate() {
            Ok(mut devices) => {
                tracing::info!(device_count = devices.len(), "Fastboot discovery completed");
                for device in &mut devices {
                    if let Ok(product) = fastboot.getvar(&device.serial, "product") {
                        let value = product.lines().find_map(|line| {
                            line.split_once(':')
                                .map(|(_, value)| value.trim().to_owned())
                        });
                        if let Some(codename) = value.filter(|value| !value.is_empty()) {
                            device.codename = Some(codename.clone());
                            if let Some(profile) = extension_profiles.iter().find(|profile| {
                                profile.codename.eq_ignore_ascii_case(&codename)
                                    || profile
                                        .codename_aliases
                                        .iter()
                                        .any(|alias| alias.eq_ignore_ascii_case(&codename))
                            }) {
                                device.manufacturer = Some("Xiaomi".into());
                                device.model = profile.marketing_names.first().cloned();
                                device.soc =
                                    (profile.soc != "unknown").then(|| profile.soc.clone());
                            }
                        }
                    }
                    if fastboot.is_fastbootd(&device.serial).unwrap_or(false) {
                        device.mode = ConnectionMode::Fastbootd;
                    }
                    if device.codename.as_deref().is_some_and(|codename| {
                        fckmi_devices::operation_allowed(codename, "fastboot.read_unlock_state")
                    }) {
                        device.bootloader_unlocked =
                            fastboot.device_unlocked(&device.serial).ok().flatten();
                    }
                }
                DeviceResult {
                    devices,
                    backend_available: true,
                    message: None,
                }
            }
            Err(error) => {
                tracing::error!(error = %error, "Fastboot discovery failed");
                DeviceResult {
                    devices: vec![],
                    backend_available: false,
                    message: Some(error.to_string()),
                }
            }
        },
        Err(error) => {
            tracing::warn!(error = %error, "Fastboot executable is unavailable");
            DeviceResult {
                devices: vec![],
                backend_available: false,
                message: Some(error.to_string()),
            }
        }
    }
}

#[tauri::command]
fn inspect_fastboot_layout(serial: String) -> Result<fckmi_fastboot::FastbootLayoutFacts, String> {
    let fastboot = fckmi_fastboot::Fastboot::discover().map_err(|error| error.to_string())?;
    let connected = fastboot
        .enumerate()
        .map_err(|error| error.to_string())?
        .into_iter()
        .any(|device| device.serial == serial);
    if !connected {
        return Err("Selected Fastboot device is no longer connected".into());
    }
    let partitions = [
        "boot", "recovery", "system", "vendor", "product", "super", "vbmeta", "userdata",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect::<Vec<_>>();
    fastboot
        .inspect_layout(&serial, &partitions)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn firmware_catalog(app: tauri::AppHandle) -> Vec<fckmi_firmware::FirmwareRecord> {
    let cache_path = app
        .path()
        .app_data_dir()
        .ok()
        .map(|path| path.join("catalog-v1.json"));
    cache_path
        .and_then(|path| {
            fckmi_firmware::catalog_updates::cached_catalog(&path)
                .ok()
                .flatten()
        })
        .map(|(_, records)| records)
        .unwrap_or_else(fckmi_firmware::bundled_catalog)
}

fn verify_rom_archive_provenance(
    app: &tauri::AppHandle,
    script: &Path,
    package_root: &Path,
    actions: &[fckmi_fastboot::rom_script::ScriptFlashAction],
    codename: &str,
) -> Result<Option<RomArchiveProvenance>, String> {
    let imports_path = app
        .path()
        .app_data_dir()
        .map_err(|error| error.to_string())?
        .join("imports");
    let imports_root = match imports_path.canonicalize() {
        Ok(path) => path,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.to_string()),
    };
    let package_root = package_root
        .canonicalize()
        .map_err(|error| error.to_string())?;
    if !package_root.starts_with(&imports_root) {
        return Ok(None);
    }
    let script = script.canonicalize().map_err(|error| error.to_string())?;
    if !script.starts_with(&package_root) {
        return Err("ROM script resolves outside its managed import directory".into());
    }
    let mut origin_root = Some(package_root.as_path());
    let mut origin = None;
    while let Some(candidate) = origin_root {
        if candidate == imports_root.as_path() {
            break;
        }
        if let Some(found) = fckmi_firmware::import::read_archive_origin(candidate)
            .map_err(|error| error.to_string())?
        {
            origin = Some((candidate.to_path_buf(), found));
            break;
        }
        origin_root = candidate.parent();
    }
    let Some((origin_root, origin)) = origin else {
        return Ok(None);
    };
    let archive = Path::new(&origin.source_path)
        .canonicalize()
        .map_err(|_| "Original ROM archive is no longer available".to_owned())?;
    let metadata = std::fs::metadata(&archive).map_err(|error| error.to_string())?;
    if !metadata.is_file() || metadata.len() > 4 * 1024 * 1024 * 1024 {
        return Err(
            "Original ROM archive is not a regular file under the import size limit".into(),
        );
    }
    let archive_sha256 =
        fckmi_security::sha256_file(&archive).map_err(|error| error.to_string())?;
    if !archive_sha256.eq_ignore_ascii_case(&origin.source_sha256) {
        return Err("Original ROM archive changed after import".into());
    }
    let record = firmware_catalog(app.clone()).into_iter().find(|record| {
        record.codename == codename
            && record
                .installation_method
                .to_ascii_lowercase()
                .contains("fastboot")
            && record
                .trusted_sha256()
                .is_some_and(|digest| digest.eq_ignore_ascii_case(&archive_sha256))
    });
    let Some(record) = record else {
        return Ok(None);
    };
    let mut expected: Vec<(PathBuf, u64, String)> = Vec::with_capacity(actions.len() + 1);
    let script_relative = script
        .strip_prefix(&origin_root)
        .map_err(|_| "ROM script is outside its archive extraction root".to_owned())?;
    expected.push((
        script_relative.to_path_buf(),
        std::fs::metadata(&script)
            .map_err(|error| error.to_string())?
            .len(),
        fckmi_security::sha256_file(&script).map_err(|error| error.to_string())?,
    ));
    for action in actions.iter().filter(|action| {
        matches!(action.kind, FlashActionKind::Flash) && !action.image_path.as_os_str().is_empty()
    }) {
        let image = action
            .image_path
            .canonicalize()
            .map_err(|error| format!("ROM image is unavailable: {error}"))?;
        if !image.starts_with(&origin_root) {
            return Err(format!(
                "ROM image {} escapes its import root",
                action.partition
            ));
        }
        let metadata = std::fs::metadata(&image).map_err(|error| error.to_string())?;
        if !metadata.is_file() || metadata.len() == 0 {
            return Err(format!(
                "ROM image {} is not a regular non-empty file",
                action.partition
            ));
        }
        let entry = (
            image
                .strip_prefix(&origin_root)
                .map_err(|_| "ROM image is outside its archive extraction root".to_owned())?
                .to_path_buf(),
            metadata.len(),
            fckmi_security::sha256_file(&image).map_err(|error| error.to_string())?,
        );
        if let Some(existing) = expected.iter().find(|item| item.0 == entry.0) {
            if existing != &entry {
                return Err("One ROM archive member resolves to conflicting image bytes".into());
            }
        } else {
            expected.push(entry);
        }
    }
    let archive_matches = fckmi_firmware::import::archive_entries_match(&archive, &expected)
        .map_err(|error| error.to_string())?;
    if !archive_matches {
        return Err(
            "An extracted ROM script or image differs from the authenticated archive".into(),
        );
    }
    Ok(Some(RomArchiveProvenance {
        archive_path: archive.to_string_lossy().into_owned(),
        archive_sha256,
        catalog_codename: record.codename,
        catalog_version: record.version,
    }))
}

#[tauri::command]
async fn update_firmware_catalog(app: tauri::AppHandle) -> Result<u64, String> {
    let path = app
        .path()
        .app_data_dir()
        .map_err(|error| error.to_string())?
        .join("catalog-v1.json");
    let (version, records) = fckmi_firmware::catalog_updates::fetch_and_cache(&path)
        .await
        .map_err(|error| error.to_string())?;
    tracing::info!(
        catalog_version = version,
        records = records.len(),
        "Verified signed firmware catalog update"
    );
    Ok(version)
}

#[tauri::command]
async fn download_firmware(
    app: tauri::AppHandle,
    codename: String,
    version: String,
) -> Result<DownloadSummary, String> {
    let record = firmware_catalog(app.clone())
        .into_iter()
        .find(|item| item.codename == codename && item.version == version)
        .ok_or_else(|| "Firmware record is not in the bundled catalog".to_owned())?;
    let trusted_sha256 = record
        .trusted_sha256()
        .ok_or_else(|| "This catalog item has no trusted SHA-256; download is disabled".to_owned())?
        .to_owned();
    let download_key = firmware_download_key(&codename, &version);
    let cancelled = Arc::new(AtomicBool::new(false));
    if Path::new(&record.file_name)
        .file_name()
        .and_then(|name| name.to_str())
        != Some(record.file_name.as_str())
    {
        return Err("Catalog contains an unsafe filename".into());
    }
    let destination = app
        .path()
        .download_dir()
        .map_err(|error| error.to_string())?
        .join("FckMI")
        .join(&record.codename)
        .join(&record.file_name);
    let app_handle = app.clone();
    let progress_codename = record.codename.clone();
    let progress_version = record.version.clone();
    {
        let mut active = active_firmware_downloads()
            .lock()
            .map_err(|_| "Download state lock is unavailable".to_owned())?;
        if active.contains_key(&download_key) {
            return Err("This firmware download is already running".into());
        }
        active.insert(download_key.clone(), cancelled.clone());
    }
    let result = fckmi_firmware::download::download_resumable_with_progress_and_cancel(
        &record.download_url,
        &destination,
        Some(&trusted_sha256),
        record.file_size_bytes,
        4 * 1024 * 1024 * 1024,
        move |downloaded_bytes, total_bytes| {
            let _ = app_handle.emit(
                "firmware-download-progress",
                FirmwareProgress {
                    codename: progress_codename.clone(),
                    version: progress_version.clone(),
                    downloaded_bytes,
                    total_bytes,
                },
            );
        },
        {
            let cancelled = cancelled.clone();
            move || cancelled.load(Ordering::Relaxed)
        },
    )
    .await;
    if let Ok(mut active) = active_firmware_downloads().lock() {
        active.remove(&download_key);
    }
    let report = result.map_err(|error| error.to_string())?;
    tracing::info!(
        codename = %record.codename,
        version = %record.version,
        bytes = report.bytes,
        sha256 = %report.sha256,
        trusted_checksum_verified = report.checksum_verified,
        "Firmware download completed"
    );
    Ok(DownloadSummary {
        path: report.path.to_string_lossy().into_owned(),
        bytes: report.bytes,
        sha256: report.sha256,
        trusted_checksum_verified: report.checksum_verified,
    })
}

#[tauri::command]
fn cancel_firmware_download(
    app: tauri::AppHandle,
    codename: String,
    version: String,
) -> Result<(), String> {
    if !firmware_catalog(app)
        .iter()
        .any(|record| record.codename == codename && record.version == version)
    {
        return Err("Firmware record is not in the catalog".into());
    }
    let key = firmware_download_key(&codename, &version);
    let active = active_firmware_downloads()
        .lock()
        .map_err(|_| "Download state lock is unavailable".to_owned())?;
    let cancelled = active
        .get(&key)
        .ok_or_else(|| "No matching firmware download is running".to_owned())?;
    cancelled.store(true, Ordering::Relaxed);
    Ok(())
}

fn calculate_recovery_archive_sha256(path: &Path) -> Result<String, String> {
    if path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_none_or(|extension| !extension.eq_ignore_ascii_case("zip"))
    {
        return Err("Select a Recovery ZIP archive".into());
    }
    let path = path
        .canonicalize()
        .map_err(|error| format!("Cannot access archive: {error}"))?;
    let metadata = std::fs::metadata(&path).map_err(|error| error.to_string())?;
    if !metadata.is_file() || metadata.len() == 0 || metadata.len() > 4 * 1024 * 1024 * 1024 {
        return Err("Archive must be a non-empty regular file no larger than 4 GiB".into());
    }
    fckmi_security::sha256_file(&path).map_err(|error| error.to_string())
}

#[tauri::command]
fn hash_recovery_archive(path: String) -> Result<String, String> {
    calculate_recovery_archive_sha256(Path::new(&path))
}

fn main() {
    let _ = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::INFO)
        .try_init();
    tauri::Builder::default()
        .setup(|app| {
            let executable = if cfg!(windows) {
                "qdl-rs.exe"
            } else {
                "qdl-rs"
            };
            let bundled_qdl = app
                .path()
                .resource_dir()?
                .join("resources")
                .join(executable);
            if bundled_qdl.is_file() {
                std::env::set_var("FCKMI_QDL_RS", bundled_qdl);
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            detect_fastboot_devices,
            inspect_fastboot_layout,
            device_compatibility_catalog,
            prepare_fastboot_flash,
            prepare_fastboot_rom_plan,
            execute_fastboot_flash,
            detect_edl_devices,
            read_edl_gpt,
            prepare_edl_xml_flash,
            backup_edl_partition,
            prepare_backup_restore,
            list_backups,
            verify_backup,
            prepare_edl_flash,
            execute_edl_flash,
            firmware_catalog,
            update_firmware_catalog,
            analyze_fastboot_script,
            import_firmware,
            download_firmware,
            cancel_firmware_download,
            hash_recovery_archive
        ])
        .plugin(tauri_plugin_dialog::init())
        .run(tauri::generate_context!())
        .expect("error while running FckMI desktop application");
}

#[cfg(test)]
mod recovery_archive_tests {
    use super::calculate_recovery_archive_sha256;
    use std::{fs, path::PathBuf, time::SystemTime};

    fn fixture() -> (PathBuf, PathBuf) {
        let nonce = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory = std::env::temp_dir().join(format!("fckmi-recovery-hash-{nonce}"));
        fs::create_dir_all(&directory).unwrap();
        let archive = directory.join("rom.zip");
        fs::write(&archive, b"fixture zip bytes").unwrap();
        (directory, archive)
    }

    #[test]
    fn hashes_nonempty_zip_and_rejects_other_files_and_empty_archives() {
        let (directory, archive) = fixture();
        let digest = calculate_recovery_archive_sha256(&archive).unwrap();
        assert_eq!(digest.len(), 64);

        let image = directory.join("boot.img");
        fs::write(&image, b"image").unwrap();
        assert!(calculate_recovery_archive_sha256(&image).is_err());

        let empty_archive = directory.join("empty.zip");
        fs::write(&empty_archive, []).unwrap();
        assert!(calculate_recovery_archive_sha256(&empty_archive).is_err());
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn recovery_archive_sha256_is_stable_for_the_selected_file() {
        let (directory, archive) = fixture();
        let first = calculate_recovery_archive_sha256(&archive).unwrap();
        let second = calculate_recovery_archive_sha256(&archive).unwrap();
        assert_eq!(first, second);
        fs::remove_dir_all(directory).unwrap();
    }
}
