use ed25519_dalek::{Signature, VerifyingKey};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{self, Read},
    path::{Component, Path},
};

pub fn sha256_file(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    let digest = hasher.finalize();
    let mut encoded = String::with_capacity(digest.len() * 2);
    const HEX: &[u8; 16] = b"0123456789abcdef";
    for byte in digest {
        encoded.push(HEX[(byte >> 4) as usize] as char);
        encoded.push(HEX[(byte & 0x0f) as usize] as char);
    }
    Ok(encoded)
}

pub fn sha256_reader_limited(reader: &mut impl Read, max_bytes: u64) -> io::Result<(u64, String)> {
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    let mut total = 0_u64;
    loop {
        let n = reader.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        total = total
            .checked_add(n as u64)
            .filter(|size| *size <= max_bytes)
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "SHA-256 input exceeds limit")
            })?;
        hasher.update(&buffer[..n]);
    }
    let digest = hasher.finalize();
    let mut encoded = String::with_capacity(digest.len() * 2);
    const HEX: &[u8; 16] = b"0123456789abcdef";
    for byte in digest {
        encoded.push(HEX[(byte >> 4) as usize] as char);
        encoded.push(HEX[(byte & 0x0f) as usize] as char);
    }
    Ok((total, encoded))
}

pub fn archive_path_is_safe(path: &Path) -> bool {
    let portable = path.as_os_str().to_string_lossy();
    !portable.is_empty()
        && !portable.contains('\\')
        && !portable.contains(':')
        && !portable.contains('\0')
        && path
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
}

pub fn sha256_matches(path: &Path, expected: &str) -> io::Result<bool> {
    Ok(sha256_file(path)?.eq_ignore_ascii_case(expected.trim()))
}

/// Verifies an Ed25519 signature using strict verification rules.
pub fn verify_ed25519(public_key: &[u8], signature: &[u8], message: &[u8]) -> bool {
    let Ok(public_key): Result<[u8; 32], _> = public_key.try_into() else {
        return false;
    };
    let Ok(key) = VerifyingKey::from_bytes(&public_key) else {
        return false;
    };
    let Ok(signature) = Signature::from_slice(signature) else {
        return false;
    };
    key.verify_strict(message, &signature).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_archive_traversal() {
        assert!(!archive_path_is_safe(Path::new("../../etc/passwd")));
    }

    #[test]
    fn rejects_windows_archive_traversal_on_unix() {
        assert!(!archive_path_is_safe(Path::new(
            r"..\..\Windows\system.ini"
        )));
    }

    #[test]
    fn accepts_relative_archive_path() {
        assert!(archive_path_is_safe(Path::new("images/boot.img")));
    }
}
