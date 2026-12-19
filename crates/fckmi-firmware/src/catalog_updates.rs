use crate::FirmwareRecord;
use serde::{Deserialize, Serialize};
use std::{fs, path::Path};
use thiserror::Error;

const PUBLIC_KEY_HEX: &str = include_str!("../../../catalog/firmware/signing-key.pub");
const BUNDLED_PAYLOAD: &str = include_str!("../../../catalog/firmware/index.json");
const BUNDLED_SIGNATURE: &str = include_str!("../../../catalog/firmware/index.sig");
const CATALOG_URL: &str =
    "https://raw.githubusercontent.com/blvcksyxx/FckMI/main/catalog/firmware/index.json";
const SIGNATURE_URL: &str =
    "https://raw.githubusercontent.com/blvcksyxx/FckMI/main/catalog/firmware/index.sig";
const MAX_CATALOG_BYTES: usize = 2 * 1024 * 1024;

#[derive(Debug, Clone, Deserialize, Serialize)]
struct CatalogPayload {
    schema_version: u32,
    catalog_version: u64,
    firmware: Vec<FirmwareRecord>,
}

#[derive(Debug, Serialize, Deserialize)]
struct CachedEnvelope {
    payload: String,
    signature: String,
}

#[derive(Debug, Error)]
pub enum CatalogError {
    #[error("catalog JSON is invalid: {0}")]
    Json(#[from] serde_json::Error),
    #[error("catalog signature is missing, malformed, or invalid")]
    Signature,
    #[error("catalog is invalid: {0}")]
    Invalid(String),
    #[error("catalog version {remote} is older than installed version {current}")]
    Rollback { remote: u64, current: u64 },
    #[error("catalog download failed: {0}")]
    Network(String),
    #[error("catalog cache I/O failed: {0}")]
    Io(#[from] std::io::Error),
}

fn decode_hex(value: &str) -> Result<Vec<u8>, CatalogError> {
    let value = value.trim();
    if !value.len().is_multiple_of(2) || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(CatalogError::Signature);
    }
    (0..value.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&value[i..i + 2], 16).map_err(|_| CatalogError::Signature))
        .collect()
}

fn trusted_key() -> Result<Vec<u8>, CatalogError> {
    decode_hex(PUBLIC_KEY_HEX)
}

fn validate(payload: &CatalogPayload) -> Result<(), CatalogError> {
    if payload.schema_version != 1 || payload.catalog_version == 0 || payload.firmware.is_empty() {
        return Err(CatalogError::Invalid(
            "unsupported version or empty catalog".into(),
        ));
    }
    let mut keys = std::collections::HashSet::new();
    for record in &payload.firmware {
        if record.codename.is_empty()
            || record.rom_name.is_empty()
            || record.version.is_empty()
            || record.file_name.is_empty()
            || Path::new(&record.file_name)
                .file_name()
                .and_then(|n| n.to_str())
                != Some(record.file_name.as_str())
            || !record.download_url.starts_with("https://")
            || !record.source_url.starts_with("https://")
        {
            return Err(CatalogError::Invalid(
                "unsafe or incomplete firmware entry".into(),
            ));
        }
        if let Some(hash) = &record.sha256 {
            if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(CatalogError::Invalid("invalid SHA-256 value".into()));
            }
        }
        if !keys.insert((
            record.codename.as_str(),
            record.rom_name.as_str(),
            record.version.as_str(),
            record.file_name.as_str(),
        )) {
            return Err(CatalogError::Invalid("duplicate firmware entry".into()));
        }
    }
    Ok(())
}

pub fn verify_catalog(
    payload: &str,
    signature_hex: &str,
) -> Result<(u64, Vec<FirmwareRecord>), CatalogError> {
    if payload.len() > MAX_CATALOG_BYTES {
        return Err(CatalogError::Invalid("catalog exceeds 2 MiB".into()));
    }
    let key = trusted_key()?;
    let signature = decode_hex(signature_hex)?;
    if !fckmi_security::verify_ed25519(&key, &signature, payload.as_bytes()) {
        return Err(CatalogError::Signature);
    }
    let catalog: CatalogPayload = serde_json::from_str(payload)?;
    validate(&catalog)?;
    Ok((catalog.catalog_version, catalog.firmware))
}

pub fn bundled_catalog() -> Result<(u64, Vec<FirmwareRecord>), CatalogError> {
    verify_catalog(BUNDLED_PAYLOAD, BUNDLED_SIGNATURE)
}

pub fn cached_catalog(path: &Path) -> Result<Option<(u64, Vec<FirmwareRecord>)>, CatalogError> {
    if !path.exists() {
        return Ok(None);
    }
    let bytes = fs::read(path)?;
    if bytes.len() > MAX_CATALOG_BYTES + 4096 {
        return Err(CatalogError::Invalid(
            "catalog cache exceeds size limit".into(),
        ));
    }
    let cache: CachedEnvelope = serde_json::from_slice(&bytes)?;
    let verified = verify_catalog(&cache.payload, &cache.signature)?;
    let (bundled_version, _) = bundled_catalog()?;
    if verified.0 < bundled_version {
        return Err(CatalogError::Rollback {
            remote: verified.0,
            current: bundled_version,
        });
    }
    Ok(Some(verified))
}

pub fn write_cache(path: &Path, payload: String, signature: String) -> Result<u64, CatalogError> {
    let (version, _) = verify_catalog(&payload, &signature)?;
    let (bundled_version, _) = bundled_catalog()?;
    if version < bundled_version {
        return Err(CatalogError::Rollback {
            remote: version,
            current: bundled_version,
        });
    }
    let parent = path
        .parent()
        .ok_or_else(|| CatalogError::Invalid("cache path has no parent".into()))?;
    fs::create_dir_all(parent)?;
    let temp = path.with_extension("tmp");
    fs::write(
        &temp,
        serde_json::to_vec(&CachedEnvelope { payload, signature })?,
    )?;
    if path.exists() {
        let backup = path.with_extension("bak");
        if backup.exists() {
            fs::remove_file(&backup)?;
        }
        fs::rename(path, &backup)?;
        if let Err(error) = fs::rename(&temp, path) {
            let _ = fs::rename(&backup, path);
            return Err(CatalogError::Io(error));
        }
        let _ = fs::remove_file(backup);
    } else {
        fs::rename(temp, path)?;
    }
    Ok(version)
}

pub async fn fetch_and_cache(path: &Path) -> Result<(u64, Vec<FirmwareRecord>), CatalogError> {
    crate::tls::ensure_rustls_provider();
    let client = reqwest::Client::builder()
        .https_only(true)
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| CatalogError::Network(e.to_string()))?;
    let payload = client
        .get(CATALOG_URL)
        .send()
        .await
        .map_err(|e| CatalogError::Network(e.to_string()))?
        .error_for_status()
        .map_err(|e| CatalogError::Network(e.to_string()))?
        .bytes()
        .await
        .map_err(|e| CatalogError::Network(e.to_string()))?;
    let signature = client
        .get(SIGNATURE_URL)
        .send()
        .await
        .map_err(|e| CatalogError::Network(e.to_string()))?
        .error_for_status()
        .map_err(|e| CatalogError::Network(e.to_string()))?
        .bytes()
        .await
        .map_err(|e| CatalogError::Network(e.to_string()))?;
    if payload.len() > MAX_CATALOG_BYTES || signature.len() > 256 {
        return Err(CatalogError::Invalid(
            "catalog response exceeds size limit".into(),
        ));
    }
    let payload =
        String::from_utf8(payload.to_vec()).map_err(|e| CatalogError::Invalid(e.to_string()))?;
    let signature = String::from_utf8(signature.to_vec()).map_err(|_| CatalogError::Signature)?;
    let (version, records) = verify_catalog(&payload, &signature)?;
    let current = cached_catalog(path)
        .ok()
        .flatten()
        .map(|(current, _)| current)
        .unwrap_or_else(|| bundled_catalog().map(|(version, _)| version).unwrap_or(1));
    if version < current {
        return Err(CatalogError::Rollback {
            remote: version,
            current,
        });
    }
    write_cache(path, payload, signature)?;
    Ok((version, records))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bundled_catalog_has_a_valid_signature() {
        let (version, records) = bundled_catalog().unwrap();
        assert!(version >= 1);
        assert!(records.iter().any(|r| r.rom_name.starts_with("MIUI")));
    }
    #[test]
    fn rejects_tampered_bundled_payload() {
        let changed = BUNDLED_PAYLOAD.replace("mido", "fake");
        assert!(matches!(
            verify_catalog(&changed, BUNDLED_SIGNATURE),
            Err(CatalogError::Signature)
        ));
    }

    #[test]
    fn rejects_a_cache_whose_signature_was_corrupted_after_write() {
        let path = std::env::temp_dir().join(format!(
            "fckmi-catalog-cache-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        write_cache(
            &path,
            BUNDLED_PAYLOAD.to_owned(),
            BUNDLED_SIGNATURE.to_owned(),
        )
        .unwrap();

        let mut cache: CachedEnvelope = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let first = cache.signature.remove(0);
        cache
            .signature
            .insert(0, if first == '0' { '1' } else { '0' });
        fs::write(&path, serde_json::to_vec(&cache).unwrap()).unwrap();

        assert!(matches!(
            cached_catalog(&path),
            Err(CatalogError::Signature)
        ));
        fs::remove_file(path).unwrap();
    }
}
