use serde::{Deserialize, Serialize};

pub mod catalog_updates;
pub mod download;
pub mod import;
mod tls;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FirmwareRecord {
    pub codename: String,
    pub rom_name: String,
    pub version: String,
    pub android_version: String,
    pub release_date: String,
    pub file_name: String,
    pub download_url: String,
    pub source_url: String,
    pub file_size_bytes: Option<u64>,
    pub sha256: Option<String>,
    pub signature: String,
    pub installation_method: String,
    pub gapps: String,
    pub maintainer: String,
    pub official: bool,
    pub maintenance: String,
    pub known_issues: Vec<String>,
}

pub fn bundled_catalog() -> Vec<FirmwareRecord> {
    catalog_updates::bundled_catalog()
        .expect("embedded firmware catalog signature must be valid")
        .1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_is_codename_specific() {
        assert!(bundled_catalog().iter().all(|r| r.codename == "mido"));
    }
}
