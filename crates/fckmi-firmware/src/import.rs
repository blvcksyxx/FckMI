use flate2::read::GzDecoder;
use std::{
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
