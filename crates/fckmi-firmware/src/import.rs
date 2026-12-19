use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalFirmwareKind {
    FastbootArchive,
    EdlArchive,
    RecoveryZip,
    Image,
    RawprogramXml,
    PatchXml,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportReport {
    pub kind: LocalFirmwareKind,
    pub imported_files: usize,
    pub bytes: u64,
    pub destination: PathBuf,
}

const ORIGIN_MANIFEST: &str = ".fckmi-origin.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchiveOrigin {
    pub schema_version: u32,
    pub source_path: String,
    pub source_sha256: String,
}

pub fn write_archive_origin(
    package_root: &Path,
    source_path: &Path,
    source_sha256: &str,
) -> Result<(), ImportError> {
    if source_sha256.len() != 64 || !source_sha256.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(ImportError::Archive(
            "invalid source archive SHA-256".into(),
        ));
    }
    let archive_sha256 = fckmi_security::sha256_file(source_path)?;
    if !archive_sha256.eq_ignore_ascii_case(source_sha256) {
        return Err(ImportError::Archive(
            "source archive changed while it was being imported".into(),
        ));
    }
    let source_path = source_path
        .canonicalize()
        .map_err(ImportError::Io)?
        .to_string_lossy()
        .into_owned();
    let manifest = ArchiveOrigin {
        schema_version: 1,
        source_path,
        source_sha256: source_sha256.to_ascii_lowercase(),
    };
    let path = package_root.join(ORIGIN_MANIFEST);
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    serde_json::to_writer(&mut file, &manifest)
        .map_err(|error| ImportError::Archive(error.to_string()))?;
    file.sync_all()?;
    Ok(())
}

pub fn read_archive_origin(package_root: &Path) -> Result<Option<ArchiveOrigin>, ImportError> {
    let path = package_root.join(ORIGIN_MANIFEST);
    if !path.exists() {
        return Ok(None);
    }
    let metadata = fs::metadata(&path)?;
    if !metadata.is_file() || metadata.len() == 0 || metadata.len() > 16 * 1024 {
        return Err(ImportError::Archive("invalid origin manifest size".into()));
    }
    let manifest: ArchiveOrigin = serde_json::from_slice(&fs::read(path)?)
        .map_err(|error| ImportError::Archive(error.to_string()))?;
    if manifest.schema_version != 1
        || manifest.source_path.is_empty()
        || manifest.source_sha256.len() != 64
        || !manifest
            .source_sha256
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit())
    {
        return Err(ImportError::Archive(
            "invalid origin manifest fields".into(),
        ));
    }
    Ok(Some(manifest))
}

#[derive(Debug, Error)]
pub enum ImportError {
    #[error("unsupported firmware file type")]
    UnsupportedType,
    #[error("archive entry has an unsafe path")]
    UnsafePath,
    #[error("archive contains a link or unsupported special file")]
    UnsupportedEntry,
    #[error("archive exceeds the configured file count or expanded size limit")]
    TooLarge,
    #[error("destination already exists")]
    DestinationExists,
    #[error("invalid destination")]
    InvalidDestination,
    #[error("archive is invalid: {0}")]
    Archive(String),
    #[error("file operation failed: {0}")]
    Io(#[from] io::Error),
}

/// Imports supported local firmware containers without executing bundled scripts.
/// ZIP/TAR entries are extracted only beneath a new destination and are subject to size limits.
pub fn import_local(
    source: &Path,
    destination: &Path,
    max_files: usize,
    max_expanded_bytes: u64,
) -> Result<ImportReport, ImportError> {
    if destination.exists() {
        return Err(ImportError::DestinationExists);
    }
    let name = source
        .file_name()
        .and_then(|value| value.to_str())
        .ok_or(ImportError::UnsupportedType)?;
    let lower = name.to_ascii_lowercase();
    let extension = source
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let kind = classify(&lower, &extension).ok_or(ImportError::UnsupportedType)?;
    if max_files == 0 || max_expanded_bytes == 0 {
        return Err(ImportError::TooLarge);
    }
    let is_archive = matches!(
        kind,
        LocalFirmwareKind::FastbootArchive
            | LocalFirmwareKind::EdlArchive
            | LocalFirmwareKind::RecoveryZip
    );
    if !is_archive {
        return import_single(source, destination, kind, max_expanded_bytes);
    }
    fs::create_dir_all(destination)?;
    let result = if extension == "zip" {
        extract_zip(source, destination, max_files, max_expanded_bytes)
    } else if extension == "tar" {
        extract_tar(
            File::open(source)?,
            destination,
            max_files,
            max_expanded_bytes,
        )
    } else {
        extract_tar(
            GzDecoder::new(File::open(source)?),
            destination,
            max_files,
            max_expanded_bytes,
        )
    };
    match result {
        Ok((imported_files, bytes)) => Ok(ImportReport {
            kind,
            imported_files,
            bytes,
            destination: destination.to_path_buf(),
        }),
        Err(error) => {
            let _ = fs::remove_dir_all(destination);
            Err(error)
        }
    }
}

/// Re-reads selected entries from the source archive and verifies their size
/// and digest. Callers must first authenticate the complete archive digest
/// against the signed firmware catalog.
pub fn archive_entries_match(
    source: &Path,
    expected: &[(PathBuf, u64, String)],
) -> Result<bool, ImportError> {
    if expected.is_empty() {
        return Ok(false);
    }
    let mut wanted = HashMap::new();
    for (path, size, digest) in expected {
        if !fckmi_security::archive_path_is_safe(path)
            || digest.len() != 64
            || !digest.bytes().all(|byte| byte.is_ascii_hexdigit())
            || wanted
                .insert(
                    path.to_string_lossy().replace('\\', "/"),
                    (*size, digest.to_ascii_lowercase()),
                )
                .is_some()
        {
            return Ok(false);
        }
    }
    let extension = source
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let mut found = HashSet::new();
    if extension == "zip" {
        let file = File::open(source)?;
        let mut archive =
            zip::ZipArchive::new(file).map_err(|error| ImportError::Archive(error.to_string()))?;
        for index in 0..archive.len() {
            let mut entry = archive
                .by_index(index)
                .map_err(|error| ImportError::Archive(error.to_string()))?;
            let name = entry
                .name()
                .map_err(|error| ImportError::Archive(error.to_string()))?
                .replace('\\', "/");
            let Some((size, digest)) = wanted.get(&name) else {
                continue;
            };
            if !fckmi_security::archive_path_is_safe(Path::new(&name)) {
                return Ok(false);
            }
            if entry.is_dir()
                || entry
                    .unix_mode()
                    .is_some_and(|mode| mode & 0o170000 != 0o100000)
                || entry.size() != *size
            {
                return Ok(false);
            }
            let (actual_size, actual_digest) =
                fckmi_security::sha256_reader_limited(&mut entry, *size)?;
            if actual_size != *size || !actual_digest.eq_ignore_ascii_case(digest) {
                return Ok(false);
            }
            if !found.insert(name) {
                return Ok(false);
            }
        }
    } else {
        let reader: Box<dyn Read> = if extension == "tar" {
            Box::new(File::open(source)?)
        } else if matches!(extension.as_str(), "tgz" | "gz") {
            Box::new(GzDecoder::new(File::open(source)?))
        } else {
            return Err(ImportError::UnsupportedType);
        };
        let mut archive = tar::Archive::new(reader);
        for item in archive
            .entries()
            .map_err(|error| ImportError::Archive(error.to_string()))?
        {
            let mut entry = item.map_err(|error| ImportError::Archive(error.to_string()))?;
            let path = entry
                .path()
                .map_err(|error| ImportError::Archive(error.to_string()))?
                .into_owned();
            if !fckmi_security::archive_path_is_safe(&path) {
                continue;
            }
            let name = path.to_string_lossy().replace('\\', "/");
            let Some((size, digest)) = wanted.get(&name) else {
                continue;
            };
            if !fckmi_security::archive_path_is_safe(Path::new(&name)) {
                return Ok(false);
            }
            if !entry.header().entry_type().is_file() || entry.size() != *size {
                return Ok(false);
            }
            let (actual_size, actual_digest) =
                fckmi_security::sha256_reader_limited(&mut entry, *size)?;
            if actual_size != *size || !actual_digest.eq_ignore_ascii_case(digest) {
                return Ok(false);
            }
            if !found.insert(name) {
                return Ok(false);
            }
        }
    }
    Ok(found.len() == wanted.len())
}

fn classify(name: &str, extension: &str) -> Option<LocalFirmwareKind> {
    match extension {
        "zip" if name.contains("edl") || name.contains("rawprogram") => {
            Some(LocalFirmwareKind::EdlArchive)
        }
        "zip" if name.contains("fastboot") || name.contains("images") => {
            Some(LocalFirmwareKind::FastbootArchive)
        }
        "zip" => Some(LocalFirmwareKind::RecoveryZip),
        "tgz" | "gz" | "tar" => Some(LocalFirmwareKind::FastbootArchive),
        "img" | "bin" => Some(LocalFirmwareKind::Image),
        "xml" if name.starts_with("rawprogram") => Some(LocalFirmwareKind::RawprogramXml),
        "xml" if name.starts_with("patch") => Some(LocalFirmwareKind::PatchXml),
        _ => None,
    }
}

fn import_single(
    source: &Path,
    destination: &Path,
    kind: LocalFirmwareKind,
    max_bytes: u64,
) -> Result<ImportReport, ImportError> {
    let metadata = fs::metadata(source)?;
    if !metadata.is_file() || metadata.len() > max_bytes {
        return Err(ImportError::TooLarge);
    }
    let filename = source.file_name().ok_or(ImportError::UnsupportedType)?;
    let target = if destination.extension().is_some() {
        destination.to_path_buf()
    } else {
        destination.join(filename)
    };
    if target.exists() {
        return Err(ImportError::DestinationExists);
    }
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut input = File::open(source)?;
    let mut output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&target)?;
    let bytes = match copy_limited(&mut input, &mut output, 0, max_bytes) {
        Ok(bytes) => bytes,
        Err(error) => {
            drop(output);
            let _ = fs::remove_file(&target);
            return Err(error);
        }
    };
    output.sync_all()?;
    Ok(ImportReport {
        kind,
        imported_files: 1,
        bytes,
        destination: target,
    })
}

fn extract_zip(
    source: &Path,
    destination: &Path,
    max_files: usize,
    max_bytes: u64,
) -> Result<(usize, u64), ImportError> {
    let file = File::open(source)?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|error| ImportError::Archive(error.to_string()))?;
    if archive.len() > max_files {
        return Err(ImportError::TooLarge);
    }
    let mut count = 0;
    let mut total = 0_u64;
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|error| ImportError::Archive(error.to_string()))?;
        let entry_name = entry
            .name()
            .map_err(|error| ImportError::Archive(error.to_string()))?
            .into_owned();
        if entry_name.contains('\\') {
            return Err(ImportError::UnsafePath);
        }
        let relative = Path::new(&entry_name);
        if !fckmi_security::archive_path_is_safe(relative) {
            return Err(ImportError::UnsafePath);
        }
        if entry
            .unix_mode()
            .is_some_and(|mode| mode & 0o170000 == 0o120000)
        {
            return Err(ImportError::UnsupportedEntry);
        }
        let target = destination.join(relative);
        if entry.is_dir() {
            fs::create_dir_all(&target)?;
            continue;
        }
        count += 1;
        if count > max_files || entry.size() > max_bytes.saturating_sub(total) {
            return Err(ImportError::TooLarge);
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut output = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)?;
        total = copy_limited(&mut entry, &mut output, total, max_bytes)?;
    }
    Ok((count, total))
}

fn extract_tar(
    reader: impl Read,
    destination: &Path,
    max_files: usize,
    max_bytes: u64,
) -> Result<(usize, u64), ImportError> {
    let mut archive = tar::Archive::new(reader);
    let entries = archive
        .entries()
        .map_err(|error| ImportError::Archive(error.to_string()))?;
    let mut count = 0;
    let mut total = 0_u64;
    for item in entries {
        let mut entry = item.map_err(|error| ImportError::Archive(error.to_string()))?;
        let entry_type = entry.header().entry_type();
        if entry_type.is_dir() {
            let relative = entry
                .path()
                .map_err(|error| ImportError::Archive(error.to_string()))?
                .into_owned();
            if !fckmi_security::archive_path_is_safe(&relative) {
                return Err(ImportError::UnsafePath);
            }
            fs::create_dir_all(destination.join(relative))?;
            continue;
        }
        if !entry_type.is_file() {
            return Err(ImportError::UnsupportedEntry);
        }
        let relative = entry
            .path()
            .map_err(|error| ImportError::Archive(error.to_string()))?
            .into_owned();
        if !fckmi_security::archive_path_is_safe(&relative) {
            return Err(ImportError::UnsafePath);
        }
        count += 1;
        let declared = entry
            .header()
            .size()
            .map_err(|error| ImportError::Archive(error.to_string()))?;
        if count > max_files || declared > max_bytes.saturating_sub(total) {
            return Err(ImportError::TooLarge);
        }
        let target = destination.join(relative);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut output = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)?;
        total = copy_limited(&mut entry, &mut output, total, max_bytes)?;
    }
    Ok((count, total))
}

fn copy_limited(
    input: &mut impl Read,
    output: &mut impl Write,
    total: u64,
    limit: u64,
) -> Result<u64, ImportError> {
    let mut current = total;
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let read = input.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        current = current
            .checked_add(read as u64)
            .ok_or(ImportError::TooLarge)?;
        if current > limit {
            return Err(ImportError::TooLarge);
        }
        output.write_all(&buffer[..read])?;
    }
    output.flush()?;
    Ok(current)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_path(tag: &str) -> PathBuf {
        let id = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("fckmi-{tag}-{}-{id}", std::process::id()))
    }

    #[test]
    fn refuses_zip_path_traversal_and_cleans_partial_import() {
        let source = temp_path("traversal").with_extension("zip");
        let destination = temp_path("traversal-out");
        let file = File::create(&source).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        writer
            .start_file("../escape.img", zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(b"bad").unwrap();
        writer.finish().unwrap();
        let error = import_local(&source, &destination, 10, 1024).unwrap_err();
        assert!(
            matches!(error, ImportError::UnsafePath),
            "unexpected importer error: {error:?}"
        );
        assert!(!destination.exists());
        let _ = fs::remove_file(source);
    }

    #[test]
    fn rejects_corrupt_zip_and_removes_created_destination() {
        let source = temp_path("corrupt").with_extension("zip");
        let destination = temp_path("corrupt-out");
        fs::write(&source, b"not a zip archive").unwrap();

        assert!(matches!(
            import_local(&source, &destination, 10, 1024),
            Err(ImportError::Archive(_))
        ));
        assert!(!destination.exists());
        fs::remove_file(source).unwrap();
    }

    #[test]
    fn archive_entry_verification_binds_extracted_file_bytes_to_archive() {
        let source = temp_path("origin").with_extension("tgz");
        let payload = b"archive-bound boot image";
        let file = File::create(&source).unwrap();
        let encoder = flate2::write::GzEncoder::new(file, flate2::Compression::default());
        let mut archive = tar::Builder::new(encoder);
        let mut header = tar::Header::new_gnu();
        header.set_size(payload.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        archive
            .append_data(&mut header, "device/images/boot.img", &payload[..])
            .unwrap();
        let encoder = archive.into_inner().unwrap();
        encoder.finish().unwrap();

        let digest_path = write_test_file("boot-digest", payload);
        let digest = fckmi_security::sha256_file(&digest_path).unwrap();
        let _ = fs::remove_file(digest_path);
        let expected = vec![(
            PathBuf::from("device/images/boot.img"),
            payload.len() as u64,
            digest,
        )];
        assert!(archive_entries_match(&source, &expected).unwrap());
        let mut changed = expected;
        changed[0].2 = "0".repeat(64);
        assert!(!archive_entries_match(&source, &changed).unwrap());
        let _ = fs::remove_file(source);
    }

    #[test]
    fn archive_origin_manifest_is_written_only_for_the_matching_source_digest() {
        let source = write_test_file("origin-source", b"signed archive bytes");
        let package_root = temp_path("origin-root");
        fs::create_dir_all(&package_root).unwrap();
        let digest = fckmi_security::sha256_file(&source).unwrap();
        write_archive_origin(&package_root, &source, &digest).unwrap();
        let origin = read_archive_origin(&package_root).unwrap().unwrap();
        assert_eq!(origin.source_sha256, digest);
        assert!(matches!(
            write_archive_origin(&package_root, &source, &"0".repeat(64)),
            Err(ImportError::Archive(_))
        ));
        fs::remove_file(source).unwrap();
        fs::remove_dir_all(package_root).unwrap();
    }

    fn write_test_file(tag: &str, bytes: &[u8]) -> PathBuf {
        let path = temp_path(tag);
        fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn archive_names_reject_windows_paths_even_on_unix() {
        assert!(!fckmi_security::archive_path_is_safe(Path::new(
            r"C:\\Windows\\x"
        )));
    }

    #[test]
    fn reports_single_image_kind_without_unpacking() {
        assert_eq!(classify("boot.img", "img"), Some(LocalFirmwareKind::Image));
    }
}
