use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

const DEVICE_INDEX: &str = include_str!("../../../catalog/devices/index.json");

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceProfile {
    pub codename: String,
    #[serde(default)]
    pub codename_aliases: Vec<String>,
    pub marketing_names: Vec<String>,
    #[serde(default)]
    pub model_numbers: Vec<String>,
    #[serde(default)]
    pub regions: Vec<String>,
    pub soc: String,
    pub storage: String,
    pub partition_scheme: String,
    pub dynamic_partitions: String,
    pub fastbootd: String,
    pub ab_slots: String,
    pub anti_rollback: String,
    pub avb: String,
    pub support_status: String,
    #[serde(default)]
    pub allowed_operations: Vec<String>,
    #[serde(default)]
    pub allowed_partitions: Vec<String>,
    #[serde(default)]
    pub verified_operations: Vec<String>,
    pub firmware_catalog: FirmwareCatalog,
    pub rom_metadata_status: String,
    pub source: ProfileSource,
    #[serde(default)]
    pub external: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FirmwareCatalog {
    #[serde(default)]
    pub official_roms: Vec<FirmwareSource>,
    #[serde(default)]
    pub custom_roms: Vec<FirmwareSource>,
    #[serde(default)]
    pub edl_programmers: Vec<ProgrammerSource>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FirmwareSource {
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub source_url: Option<String>,
    pub source_kind: String,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub checksum: Option<String>,
    #[serde(default)]
    pub region: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProgrammerSource {
    pub name: String,
    pub url: String,
    pub authorization: String,
    #[serde(default)]
    pub storage: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileSource {
    pub model_identity: String,
    pub soc_and_storage: String,
    pub chipset_note: String,
    pub launch_year: u16,
    pub source_kind: String,
}

#[derive(Debug, Deserialize)]
struct DeviceIndex {
    devices: Vec<DeviceProfile>,
}

fn bundled() -> Vec<DeviceProfile> {
    serde_json::from_str::<DeviceIndex>(DEVICE_INDEX)
        .expect("bundled device catalog must be valid JSON")
        .devices
}

pub fn profiles() -> Vec<DeviceProfile> {
    bundled()
}

/// Load user-supplied metadata profiles from a directory. Extensions are forced to
/// experimental and are never granted verified operations or programmer entries.
pub fn load_external_profiles(directory: &Path) -> Vec<DeviceProfile> {
    let Ok(entries) = fs::read_dir(directory) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "json"))
        .filter_map(|entry| fs::read_to_string(entry.path()).ok())
        .filter_map(|contents| serde_json::from_str::<DeviceProfile>(&contents).ok())
        .filter(|profile| {
            !profile.codename.trim().is_empty()
                && profile
                    .codename
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_')
                && !bundled()
                    .iter()
                    .any(|known| known.codename == profile.codename)
        })
        .map(|mut profile| {
            profile.support_status = "experimental".into();
            profile.allowed_operations = vec![
                "fastboot.discover".into(),
                "fastboot.read_identity".into(),
                "edl.enumerate".into(),
            ];
            profile.allowed_partitions.clear();
            profile.verified_operations.clear();
            profile.firmware_catalog.edl_programmers.clear();
            profile.external = true;
            profile
        })
        .collect()
}

pub fn profiles_with_external(directory: &Path) -> Vec<DeviceProfile> {
    let mut known = bundled();
    known.extend(load_external_profiles(directory));
    known
}

pub fn search(query: &str) -> Vec<DeviceProfile> {
    let needle = query.trim().to_lowercase();
    let mut rows = bundled();
    if needle.is_empty() {
        return rows;
    }
    rows.retain(|row| {
        row.codename.to_lowercase().contains(&needle)
            || row
                .codename_aliases
                .iter()
                .any(|alias| alias.to_lowercase().contains(&needle))
            || row.soc.to_lowercase().contains(&needle)
            || row
                .marketing_names
                .iter()
                .any(|name| name.to_lowercase().contains(&needle))
            || row
                .regions
                .iter()
                .any(|region| region.to_lowercase().contains(&needle))
            || row
                .model_numbers
                .iter()
                .any(|number| number.to_lowercase().contains(&needle))
    });
    rows
}

pub fn profile(codename: &str) -> Option<DeviceProfile> {
    bundled().into_iter().find(|row| {
        row.codename.eq_ignore_ascii_case(codename)
            || row
                .codename_aliases
                .iter()
                .any(|alias| alias.eq_ignore_ascii_case(codename))
    })
}

pub fn operation_allowed(codename: &str, operation: &str) -> bool {
    profile(codename).is_some_and(|profile| {
        profile
            .allowed_operations
            .iter()
            .any(|item| item == operation)
    })
}

pub fn partition_allowed(codename: &str, partition: &str) -> bool {
    profile(codename).is_some_and(|profile| {
        profile.allowed_operations.iter().any(|item| {
            matches!(
                item.as_str(),
                "fastboot.flash"
                    | "fastboot.flash_rom"
                    | "fastboot.fastbootd_flash"
                    | "fastboot.erase"
                    | "fastboot.wipe_data"
                    | "fastboot.set_active"
                    | "edl.flash"
                    | "edl.restore"
            )
        }) && profile
            .allowed_partitions
            .iter()
            .any(|item| item.eq_ignore_ascii_case(partition))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn catalog_has_unique_qualcomm_profiles_and_explicit_unknowns() {
        let rows = profiles();
        assert!(rows.len() >= 30);
        assert!(rows
            .iter()
            .all(|row| !row.soc.to_lowercase().contains("mediatek")));
        assert!(rows.iter().any(|row| row.codename == "mido"));
        assert!(rows.iter().all(|row| row.partition_scheme == "unknown"
            || ["a_only", "ab"].contains(&row.partition_scheme.as_str())));
        assert!(rows.iter().all(|row| {
            row.allowed_partitions.is_empty()
                && !row.allowed_operations.iter().any(|operation| {
                    matches!(
                        operation.as_str(),
                        "fastboot.flash"
                            | "fastboot.flash_rom"
                            | "fastboot.fastbootd_flash"
                            | "fastboot.erase"
                            | "fastboot.wipe_data"
                            | "fastboot.set_active"
                            | "edl.flash"
                            | "edl.restore"
                    )
                })
        }));
        let mut codes = rows
            .iter()
            .map(|row| row.codename.as_str())
            .collect::<Vec<_>>();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), rows.len());
    }

    #[test]
    fn search_matches_model_soc_and_codename() {
        assert_eq!(search("mido")[0].codename, "mido");
        assert!(search("Snapdragon 625")
            .iter()
            .any(|row| row.codename == "mido"));
        assert!(search("Note 17").iter().any(|row| row.codename == "mist"));
        assert!(search("moscow").iter().any(|row| row.codename == "iolite"));
        assert_eq!(profile("moscow").unwrap().codename, "iolite");
        assert!(operation_allowed("mido", "fastboot.read_identity"));
        assert!(!operation_allowed("mido", "fastboot.flash"));
        assert!(!partition_allowed("mido", "boot"));
    }

    #[test]
    fn external_profiles_are_untrusted_and_cannot_grant_operations() {
        let dir = std::env::temp_dir().join(format!(
            "fckmi-device-ext-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let mut candidate = profile("mido").unwrap();
        candidate.codename = "test_profile".into();
        candidate.support_status = "hardware_tested".into();
        candidate.verified_operations.push("flash".into());
        candidate
            .firmware_catalog
            .edl_programmers
            .push(ProgrammerSource {
                name: "fake".into(),
                url: "https://invalid.example".into(),
                authorization: "authorized".into(),
                storage: None,
            });
        fs::write(
            dir.join("test.json"),
            serde_json::to_vec(&candidate).unwrap(),
        )
        .unwrap();
        let loaded = load_external_profiles(&dir);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].support_status, "experimental");
        assert!(loaded[0].verified_operations.is_empty());
        assert!(!loaded[0]
            .allowed_operations
            .iter()
            .any(|item| item.ends_with(".flash")));
        assert!(loaded[0].allowed_partitions.is_empty());
        assert!(loaded[0].firmware_catalog.edl_programmers.is_empty());
        let _ = fs::remove_dir_all(dir);
    }
}
