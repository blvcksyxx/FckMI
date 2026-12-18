use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct DeviceProfile {
    pub manufacturer: &'static str,
    pub model: &'static str,
    pub codename: &'static str,
    pub soc: &'static str,
    pub storage: &'static str,
    pub confidence: &'static str,
    pub operations: Vec<&'static str>,
}

pub fn profile(codename: &str) -> Option<DeviceProfile> {
    match codename {
        "mido" => Some(DeviceProfile {
            manufacturer: "Xiaomi",
            model: "Redmi Note 4 / Redmi Note 4X (Snapdragon)",
            codename: "mido",
            soc: "Qualcomm MSM8953 / Snapdragon 625",
            storage: "eMMC",
            confidence: "profile_only; verify codename from device",
            operations: vec!["fastboot_enumeration", "fastboot_read_only_info"],
        }),
        // The MediaTek Redmi Note 4 is nikel and is intentionally not mapped to mido.
        _ => None,
    }
}
