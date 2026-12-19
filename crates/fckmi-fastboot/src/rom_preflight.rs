//! Read-only compatibility checks for a Fastboot ROM candidate.

use crate::{rom_script::ScriptFlashAction, FastbootLayoutFacts};
use fckmi_core::{FlashActionKind, FlashTarget};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RomPreflight {
    pub rom_authenticity_verified: bool,
    pub rom_region: Option<String>,
    pub device_region: Option<String>,
    pub region_compatible: Option<bool>,
    pub rom_anti_rollback: Option<u32>,
    pub device_anti_rollback: Option<u32>,
    pub anti_rollback_safe: Option<bool>,
    pub avb_image_present: bool,
    pub device_secure: Option<bool>,
    pub slot_count: Option<u8>,
    pub layout_compatible: bool,
    pub blockers: Vec<String>,
}

impl RomPreflight {
    pub fn can_flash(&self) -> bool {
        self.blockers.is_empty()
    }
}

/// Compare only facts that have a direct source. Missing facts become blockers.
pub fn check_rom_compatibility(
    rom_root: &Path,
    device_region_raw: Option<&str>,
    target: &FlashTarget,
    actions: &[ScriptFlashAction],
    layout: &FastbootLayoutFacts,
    profile: &fckmi_devices::DeviceProfile,
) -> RomPreflight {
    let rom_region = parse_rom_region(rom_root);
    let device_region = device_region_raw.and_then(normalize_region);
    let region_compatible = match (&rom_region, &device_region) {
        (Some(rom), Some(device)) => Some(rom == device),
        _ => None,
    };
    let rom_anti_rollback = parse_anti_rollback(rom_root);
    let device_anti_rollback = layout.anti_rollback_index;
    let anti_rollback_safe = match profile.anti_rollback.as_str() {
        "no" if rom_anti_rollback.is_none() && device_anti_rollback.is_none() => Some(true),
        "no" | "yes" => match (rom_anti_rollback, device_anti_rollback) {
            (Some(rom), Some(device)) => Some(rom >= device),
            _ => None,
        },
        _ => None,
    };
    let avb_image_present = has_vbmeta_image(rom_root);
    // Fastboot's `secure` getvar describes the bootloader's secure state. It
    // is not an AVB verdict, so never use it as a proxy for AVB support.
    let device_secure = layout.secure;
    let has_slot_operations = actions.iter().any(|action| {
        matches!(action.kind, FlashActionKind::SetActiveSlot)
            || action.partition.ends_with("_a")
            || action.partition.ends_with("_b")
    });
    let slot_count = layout.slot_count;
    let live_ab_evidence = matches!(
        layout.current_slot.as_deref(),
        Some("a" | "b" | "_a" | "_b")
    ) || layout
        .partitions
        .iter()
        .any(|partition| partition.has_slot == Some(true));
    let mut blockers = Vec::new();

    // The selected script/image directory is user-controlled. FckMI does not
    // yet bind extracted files to an archive whose digest is in the signed
    // catalog, so names, local hashes, and anti_version.txt cannot establish
    // ROM authenticity.
    let rom_authenticity_verified = false;
    if !rom_authenticity_verified {
        blockers.push(
            "ROM package authenticity is not verified against a trusted signed catalog digest"
                .into(),
        );
    }

    if layout.product.as_deref() != Some(profile.codename.as_str()) {
        blockers.push("Live Fastboot product does not match the selected device profile".into());
    }
    if layout.unlocked == Some(false) {
        blockers.push("Bootloader is locked according to the live Fastboot layout".into());
    }

    match region_compatible {
        Some(true) => {}
        Some(false) => blockers.push("ROM region does not match the device region".into()),
        None => blockers.push("ROM or device region could not be determined".into()),
    }
    match anti_rollback_safe {
        Some(true) => {}
        Some(false) => {
            blockers.push("ROM Anti-Rollback index is lower than the live device index".into())
        }
        None => blockers.push("Anti-Rollback compatibility could not be verified".into()),
    }
    match (profile.avb.as_str(), avb_image_present) {
        ("no", false) => {}
        ("no", true) => blockers.push(
            "The profile says AVB is absent but the ROM contains vbmeta images".into(),
        ),
        ("yes", true) => blockers.push(
            "AVB metadata is present, but its chain, rollback indexes, and signing keys are not authenticated by FckMI".into(),
        ),
        ("yes", false) => blockers.push("The AVB-capable profile requires vbmeta images".into()),
        _ => blockers.push("AVB support is unknown for this device profile".into()),
    }
    match profile.ab_slots.as_str() {
        "unknown" => {
            blockers.push("Slot layout is not confirmed by both profile and bootloader".into())
        }
        "yes" if slot_count.is_some_and(|count| count < 2) => blockers
            .push("ROM script requires A/B slots, but the device reports fewer than two".into()),
        "yes" if slot_count.is_none() && !live_ab_evidence => {
            blockers.push("Slot layout is not confirmed by both profile and bootloader".into())
        }
        "no" if slot_count.is_some_and(|count| count >= 2) || live_ab_evidence => {
            blockers.push("Live slot count conflicts with the device profile".into());
        }
        "no" if slot_count.is_none() => {
            blockers.push("Slot layout is not confirmed by both profile and bootloader".into());
        }
        _ => {}
    }
    if has_slot_operations && !live_ab_evidence && slot_count.is_none_or(|count| count < 2) {
        blockers
            .push("ROM script requires A/B slots, but the device reports fewer than two".into());
    }

    let mut layout_compatible = true;
    for action in actions.iter().filter(|action| {
        matches!(
            action.kind,
            FlashActionKind::Flash | FlashActionKind::Erase | FlashActionKind::WipeUserdata
        )
    }) {
        let fact = layout
            .partitions
            .iter()
            .find(|item| item.name.eq_ignore_ascii_case(&action.partition));
        match fact.and_then(|item| item.is_logical) {
            Some(true) if !matches!(target, FlashTarget::Fastbootd) => {
                layout_compatible = false;
                blockers.push(format!(
                    "{} is logical and requires Fastbootd",
                    action.partition
                ));
            }
            Some(true) if profile.fastbootd != "yes" || layout.is_userspace != Some(true) => {
                layout_compatible = false;
                blockers.push(format!(
                    "Fastbootd is not confirmed for logical partition {}",
                    action.partition
                ));
            }
            Some(true) if profile.dynamic_partitions != "yes" => {
                layout_compatible = false;
                blockers.push(format!(
                    "Dynamic-partition support is not confirmed for {}",
                    action.partition
                ));
            }
            Some(false) => {}
            None => {
                layout_compatible = false;
                blockers.push(format!(
                    "Live logical/physical type is unknown for {}",
                    action.partition
                ));
            }
            _ => {}
        }
        if action.partition.ends_with("_a") || action.partition.ends_with("_b") {
            match fact.and_then(|item| item.has_slot) {
                Some(true) => {}
                Some(false) => {
                    layout_compatible = false;
                    blockers.push(format!(
                        "{} is explicitly reported as an unslotted partition",
                        action.partition
                    ));
                }
                None => {
                    layout_compatible = false;
                    blockers.push(format!("Slot status is unknown for {}", action.partition));
                }
            }
        }
        if action.partition.eq_ignore_ascii_case("super") && profile.dynamic_partitions != "yes" {
            layout_compatible = false;
            blockers
                .push("Dynamic-partition support is not confirmed for the super partition".into());
        }
    }
    if profile.partition_scheme == "unknown" {
        layout_compatible = false;
        blockers.push("Partition scheme is not established by the profile".into());
    }
    RomPreflight {
        rom_authenticity_verified,
        rom_region,
        device_region,
        region_compatible,
        rom_anti_rollback,
        device_anti_rollback,
        anti_rollback_safe,
        avb_image_present,
        device_secure,
        slot_count,
        layout_compatible,
        blockers,
    }
}

fn parse_rom_region(root: &Path) -> Option<String> {
    let text = root.to_string_lossy().to_ascii_uppercase();
    [
        ("MIXM", "global"),
        ("EUXM", "eea"),
        ("INXM", "india"),
        ("CNXM", "china"),
        ("RUXM", "russia"),
        ("TWXM", "taiwan"),
        ("IDXM", "indonesia"),
        ("TRXM", "turkey"),
        ("JPXM", "japan"),
    ]
    .iter()
    .find_map(|(code, region)| text.contains(code).then(|| (*region).to_owned()))
}

fn normalize_region(raw: &str) -> Option<String> {
    let value = raw.trim().trim_matches('"');
    let value = value
        .rsplit_once(':')
        .map_or(value, |(_, value)| value.trim());
    match value.to_ascii_lowercase().as_str() {
        "global" | "mi" => Some("global".into()),
        "eea" | "eu" | "europe" => Some("eea".into()),
        "in" | "india" => Some("india".into()),
        "cn" | "china" => Some("china".into()),
        "ru" | "russia" => Some("russia".into()),
        "tw" | "taiwan" => Some("taiwan".into()),
        "id" | "indonesia" => Some("indonesia".into()),
        "tr" | "turkey" => Some("turkey".into()),
        "jp" | "japan" => Some("japan".into()),
        _ => None,
    }
}

fn parse_anti_rollback(root: &Path) -> Option<u32> {
    [
        root.join("anti_version.txt"),
        root.join("images/anti_version.txt"),
    ]
    .iter()
    .find_map(|path| {
        let metadata = path.metadata().ok()?;
        if !metadata.is_file() || metadata.len() > 64 {
            return None;
        }
        let value = std::fs::read_to_string(path).ok()?;
        let value = value.trim();
        value
            .strip_prefix("0x")
            .or_else(|| value.strip_prefix("0X"))
            .map_or_else(
                || value.parse().ok(),
                |hex| u32::from_str_radix(hex, 16).ok(),
            )
    })
}

fn has_vbmeta_image(root: &Path) -> bool {
    [root.to_path_buf(), root.join("images")]
        .iter()
        .any(|directory| {
            std::fs::read_dir(directory).ok().is_some_and(|entries| {
                entries.filter_map(Result::ok).any(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .to_ascii_lowercase()
                        .starts_with("vbmeta")
                        && entry
                            .path()
                            .extension()
                            .is_some_and(|extension| extension.eq_ignore_ascii_case("img"))
                        && entry
                            .metadata()
                            .is_ok_and(|metadata| metadata.is_file() && metadata.len() > 0)
                })
            })
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FastbootLayoutFacts, FastbootPartitionFacts};

    fn action() -> ScriptFlashAction {
        ScriptFlashAction {
            kind: FlashActionKind::Flash,
            partition: "boot".into(),
            image_path: Path::new("boot.img").into(),
            argument: None,
            line: 1,
            product_guard: Some("mido".into()),
        }
    }

    fn layout(region_index: Option<u32>) -> FastbootLayoutFacts {
        FastbootLayoutFacts {
            product: Some("mido".into()),
            is_userspace: Some(false),
            current_slot: Some("".into()),
            slot_count: Some(1),
            secure: Some(false),
            unlocked: Some(true),
            anti_rollback_index: region_index,
            partitions: vec![FastbootPartitionFacts {
                name: "boot".into(),
                size_bytes: Some(64 * 1024 * 1024),
                has_slot: Some(false),
                is_logical: Some(false),
                partition_type: None,
            }],
        }
    }

    #[test]
    fn unknown_security_and_partition_facts_block_rom_review() {
        let profile = fckmi_devices::profile("mido").unwrap();
        let result = check_rom_compatibility(
            Path::new("/tmp/mido_global_V14.0.1.0.MGGMIXM"),
            Some("(bootloader) region: global"),
            &FlashTarget::Fastboot,
            &[action()],
            &layout(None),
            &profile,
        );
        assert_eq!(result.region_compatible, Some(true));
        assert!(!result.can_flash());
        assert!(result
            .blockers
            .iter()
            .any(|item| item.contains("Anti-Rollback")));
        assert!(result.blockers.iter().any(|item| item.contains("AVB")));
        assert!(result
            .blockers
            .iter()
            .any(|item| item.contains("Partition scheme")));
    }

    #[test]
    fn mismatched_rom_region_is_reported_as_blocker() {
        let profile = fckmi_devices::profile("mido").unwrap();
        let result = check_rom_compatibility(
            Path::new("/tmp/mido_eea_V14.0.1.0.MGGEUXM"),
            Some("global"),
            &FlashTarget::Fastboot,
            &[action()],
            &layout(None),
            &profile,
        );
        assert_eq!(result.region_compatible, Some(false));
        assert!(result
            .blockers
            .iter()
            .any(|item| item.contains("region does not match")));
    }

    #[test]
    fn matching_fully_known_legacy_device_facts_pass_preflight() {
        let mut profile = fckmi_devices::profile("mido").unwrap();
        profile.anti_rollback = "no".into();
        profile.avb = "no".into();
        profile.ab_slots = "no".into();
        profile.partition_scheme = "legacy".into();
        profile.dynamic_partitions = "no".into();
        let result = check_rom_compatibility(
            Path::new("/tmp/mido_global_V14.0.1.0.MGGMIXM"),
            Some("(bootloader) region: global"),
            &FlashTarget::Fastboot,
            &[action()],
            &layout(None),
            &profile,
        );
        assert!(!result.can_flash());
        assert!(result
            .blockers
            .iter()
            .any(|item| item.contains("authenticity")));
    }

    #[test]
    fn legacy_non_avb_profile_does_not_conflict_with_fastboot_secure_flag() {
        let mut profile = fckmi_devices::profile("mido").unwrap();
        profile.anti_rollback = "no".into();
        profile.avb = "no".into();
        profile.ab_slots = "no".into();
        profile.partition_scheme = "legacy".into();
        profile.dynamic_partitions = "no".into();
        let mut live = layout(None);
        live.secure = Some(true);
        let result = check_rom_compatibility(
            Path::new("/tmp/mido_global_V14.0.1.0.MGGMIXM"),
            Some("global"),
            &FlashTarget::Fastboot,
            &[action()],
            &live,
            &profile,
        );
        assert!(!result.can_flash());
        assert_eq!(result.device_secure, Some(true));
        assert!(!result
            .blockers
            .iter()
            .any(|item| item.contains("AVB/secure state conflicts")));
    }

    #[test]
    fn unknown_or_unverified_avb_stays_blocked() {
        let profile = fckmi_devices::profile("mido").unwrap();
        let result = check_rom_compatibility(
            Path::new("/tmp/mido_global_V14.0.1.0.MGGMIXM"),
            Some("global"),
            &FlashTarget::Fastboot,
            &[action()],
            &layout(None),
            &profile,
        );
        assert!(result
            .blockers
            .iter()
            .any(|item| item.contains("AVB support is unknown")));
    }

    #[test]
    fn avb_images_are_blocked_until_chain_and_rollback_metadata_are_authenticated() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("fckmi-vbmeta-{nonce}_MIXM"));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("vbmeta.img"), b"synthetic vbmeta fixture").unwrap();
        let mut profile = fckmi_devices::profile("mido").unwrap();
        profile.anti_rollback = "no".into();
        profile.avb = "yes".into();
        profile.ab_slots = "no".into();
        profile.partition_scheme = "legacy".into();
        profile.dynamic_partitions = "no".into();
        let result = check_rom_compatibility(
            &root,
            Some("global"),
            &FlashTarget::Fastboot,
            &[action()],
            &layout(None),
            &profile,
        );
        let _ = std::fs::remove_dir_all(root);
        assert!(result.avb_image_present);
        assert!(result.blockers.iter().any(|item| {
            item.contains("chain, rollback indexes, and signing keys are not authenticated")
        }));
    }

    #[test]
    fn current_slot_is_direct_ab_evidence_when_count_is_not_reported() {
        let mut profile = fckmi_devices::profile("mido").unwrap();
        profile.anti_rollback = "no".into();
        profile.avb = "no".into();
        profile.ab_slots = "yes".into();
        profile.partition_scheme = "A/B".into();
        let mut live = layout(None);
        live.slot_count = None;
        live.current_slot = Some("a".into());
        let result = check_rom_compatibility(
            Path::new("/tmp/mido_global_V14.0.1.0.MGGMIXM"),
            Some("global"),
            &FlashTarget::Fastboot,
            &[action()],
            &live,
            &profile,
        );
        assert!(!result.can_flash());
        assert!(result
            .blockers
            .iter()
            .any(|item| item.contains("authenticity")));
    }

    #[test]
    fn super_image_requires_explicit_dynamic_partition_support() {
        let profile = fckmi_devices::profile("mido").unwrap();
        let mut super_action = action();
        super_action.partition = "super".into();
        let mut live = layout(None);
        live.partitions[0].name = "super".into();
        let result = check_rom_compatibility(
            Path::new("/tmp/mido_global_V14.0.1.0.MGGMIXM"),
            Some("global"),
            &FlashTarget::Fastboot,
            &[super_action],
            &live,
            &profile,
        );
        assert!(result
            .blockers
            .iter()
            .any(|item| item.contains("super partition")));
    }

    #[test]
    fn compares_available_anti_rollback_indexes_even_when_profile_says_no() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("fckmi-rom-arb-{nonce}_MIXM"));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("anti_version.txt"), "0x2\n").unwrap();
        let mut profile = fckmi_devices::profile("mido").unwrap();
        profile.anti_rollback = "no".into();
        profile.avb = "no".into();
        profile.ab_slots = "no".into();
        profile.partition_scheme = "legacy".into();
        let result = check_rom_compatibility(
            &root,
            Some("global"),
            &FlashTarget::Fastboot,
            &[action()],
            &layout(Some(3)),
            &profile,
        );
        let _ = std::fs::remove_dir_all(root);
        assert_eq!(result.rom_anti_rollback, Some(2));
        assert_eq!(result.anti_rollback_safe, Some(false));
        assert!(result
            .blockers
            .iter()
            .any(|item| item.contains("Anti-Rollback index is lower")));
    }
}
