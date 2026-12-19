//! Conservative parser for the direct `fastboot flash PARTITION IMAGE` subset.
//!
//! This module never executes a ROM script. It accepts only literal image paths
//! beneath the imported ROM directory and rejects shell composition and other
//! Fastboot operations so a caller can build a separately reviewed plan.

use serde::Serialize;
use std::path::{Path, PathBuf};
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScriptFlashAction {
    pub partition: String,
    pub image_path: PathBuf,
    pub line: usize,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ScriptError {
    #[error("script contains no supported Fastboot flash commands")]
    Empty,
    #[error("unsupported or ambiguous Fastboot command on line {0}")]
    UnsupportedCommand(usize),
    #[error("shell syntax is not supported on line {0}")]
    ShellSyntax(usize),
    #[error("invalid partition name on line {0}")]
    InvalidPartition(usize),
    #[error("unsafe image path on line {0}")]
    UnsafePath(usize),
    #[error("image file is missing or is not a regular file on line {0}")]
    MissingImage(usize),
    #[error("partition is flashed more than once on line {0}")]
    DuplicatePartition(usize),
}

/// Parses literal direct flash commands from Xiaomi BAT/SH script text.
///
/// Accepted examples:
/// `fastboot %* flash boot images/boot.img`
/// `fastboot "$@" flash system images/system.img`
///
/// The script's conditions and non-Fastboot lines are not evaluated. Each
/// returned action must still pass device, size, checksum, and owner-review
/// checks before it can be executed.
pub fn parse_flash_script(
    script: &str,
    rom_root: &Path,
) -> Result<Vec<ScriptFlashAction>, ScriptError> {
    let root = rom_root
        .canonicalize()
        .map_err(|_| ScriptError::MissingImage(0))?;
    if !root.is_dir() {
        return Err(ScriptError::MissingImage(0));
    }

    let mut actions = Vec::new();
    for (index, line) in script.lines().enumerate() {
        let line_no = index + 1;
        // Normalize only fixed script-directory expressions as literal text;
        // nothing is passed to a shell for expansion or execution.
        let normalized = line
            .replace("$(dirname \"$0\")/", "")
            .replace("$(dirname $0)/", "")
            .replace("`dirname $0`/", "")
            .replace("%~dp0", "");
        let trimmed = normalized.trim_start().trim_start_matches('@').trim_start();
        if trimmed.is_empty()
            || trimmed.starts_with('#')
            || trimmed.starts_with("::")
            || trimmed.to_ascii_lowercase().starts_with("rem ")
        {
            continue;
        }
        let tokens = tokenize(trimmed).ok_or(ScriptError::ShellSyntax(line_no))?;
        if tokens.is_empty() {
            continue;
        }
        let executable = tokens[0].rsplit(['/', '\\']).next().unwrap_or(&tokens[0]);
        if !matches!(
            executable.to_ascii_lowercase().as_str(),
            "fastboot" | "fastboot.exe"
        ) {
            if tokens.iter().any(|token| {
                matches!(
                    token.to_ascii_lowercase().as_str(),
                    "fastboot" | "fastboot.exe"
                )
            }) {
                return Err(ScriptError::UnsupportedCommand(line_no));
            }
            continue;
        }
        if let Some(position) = tokens.iter().position(|token| token == "getvar") {
            // Xiaomi scripts commonly check `product` using a grep/findstr
            // pipeline. It is a read-only guard, so it is skipped here.
            if !tokens[position + 1..].iter().any(|token| {
                matches!(
                    token.to_ascii_lowercase().as_str(),
                    "fastboot" | "fastboot.exe"
                )
            }) {
                continue;
            }
            return Err(ScriptError::UnsupportedCommand(line_no));
        }
        if trimmed.bytes().any(|byte| b";&|<>`".contains(&byte)) {
            return Err(ScriptError::ShellSyntax(line_no));
        }

        let command_pos = tokens
            .iter()
            .position(|token| token == "flash")
            .ok_or(ScriptError::UnsupportedCommand(line_no))?;
        if tokens.len() != command_pos + 3
            || tokens[command_pos + 1..]
                .iter()
                .any(|token| token.contains('$') || token.contains('%'))
            || tokens[1..command_pos]
                .iter()
                .any(|token| !matches!(token.as_str(), "%*" | "$@" | "$*"))
        {
            return Err(ScriptError::UnsupportedCommand(line_no));
        }

        let partition = &tokens[command_pos + 1];
        if partition.is_empty()
            || !partition
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
        {
            return Err(ScriptError::InvalidPartition(line_no));
        }
        if actions
            .iter()
            .any(|action: &ScriptFlashAction| action.partition == *partition)
        {
            return Err(ScriptError::DuplicatePartition(line_no));
        }

        let raw_path = &tokens[command_pos + 2];
        if raw_path.is_empty()
            || raw_path.starts_with(['/', '\\'])
            || raw_path.contains(':')
            || raw_path.contains('\0')
            || raw_path.contains('$')
            || raw_path.contains('%')
        {
            return Err(ScriptError::UnsafePath(line_no));
        }
        let portable_path = raw_path.replace('\\', "/");
        let relative = Path::new(&portable_path);
        if !fckmi_security::archive_path_is_safe(relative) {
            return Err(ScriptError::UnsafePath(line_no));
        }
        // Join each already-validated portable segment separately. This avoids
        // mixed slash handling differences between Unix and Windows paths.
        let image_path = portable_path
            .split('/')
            .filter(|segment| !segment.is_empty())
            .fold(root.clone(), |path, segment| path.join(segment));
        let resolved = image_path
            .canonicalize()
            .map_err(|_| ScriptError::MissingImage(line_no))?;
        if !resolved.starts_with(&root)
            || !resolved
                .metadata()
                .is_ok_and(|metadata| metadata.is_file() && metadata.len() > 0)
        {
            return Err(ScriptError::MissingImage(line_no));
        }
        actions.push(ScriptFlashAction {
            partition: partition.clone(),
            image_path: resolved,
            line: line_no,
        });
    }

    if actions.is_empty() {
        Err(ScriptError::Empty)
    } else {
        Ok(actions)
    }
}

fn tokenize(line: &str) -> Option<Vec<String>> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut quote = None;
    for character in line.chars() {
        match (quote, character) {
            (Some(expected), value) if value == expected => quote = None,
            (Some(_), value) => current.push(value),
            (None, '\'' | '"') => quote = Some(character),
            (None, value) if value.is_whitespace() => {
                if !current.is_empty() {
                    tokens.push(std::mem::take(&mut current));
                }
            }
            (None, value) => current.push(value),
        }
    }
    if quote.is_some() {
        return None;
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    Some(tokens)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, time::SystemTime};

    struct Fixture(PathBuf);

    impl Fixture {
        fn new() -> Self {
            let nonce = SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!("fckmi-rom-script-{nonce}"));
            fs::create_dir_all(path.join("images")).unwrap();
            fs::write(path.join("images/boot.img"), b"boot image").unwrap();
            fs::write(path.join("images/system.img"), b"system image").unwrap();
            Self(path)
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn parses_batch_and_shell_argument_placeholders_without_running_them() {
        let fixture = Fixture::new();
        let script = "@echo off\nfastboot %* flash boot %~dp0images\\boot.img\nfastboot \"$@\" flash system images/system.img\n";
        let actions = parse_flash_script(script, &fixture.0).unwrap();
        assert_eq!(actions.len(), 2);
        assert_eq!(actions[0].partition, "boot");
        assert_eq!(actions[1].partition, "system");
        assert_eq!(
            actions[0].image_path,
            fixture.0.join("images/boot.img").canonicalize().unwrap()
        );
    }

    #[test]
    fn ignores_read_only_product_guard_and_normalizes_fixed_shell_root() {
        let fixture = Fixture::new();
        let script = "fastboot $* getvar product 2>&1 | grep '^product: *mido$'\nfastboot $* flash boot `dirname $0`/images/boot.img\n";
        let actions = parse_flash_script(script, &fixture.0).unwrap();
        assert_eq!(actions.len(), 1);
        assert_eq!(actions[0].partition, "boot");
        assert!(actions[0].image_path.ends_with("images/boot.img"));
    }

    #[test]
    fn rejects_shell_composition_and_non_flash_fastboot_commands() {
        let fixture = Fixture::new();
        assert_eq!(
            parse_flash_script("fastboot flash boot images/boot.img && reboot", &fixture.0),
            Err(ScriptError::ShellSyntax(1))
        );
        assert_eq!(
            parse_flash_script("fastboot erase userdata", &fixture.0),
            Err(ScriptError::UnsupportedCommand(1))
        );
    }

    #[test]
    fn rejects_traversal_missing_files_and_duplicate_partitions() {
        let fixture = Fixture::new();
        assert_eq!(
            parse_flash_script("fastboot flash boot ../boot.img", &fixture.0),
            Err(ScriptError::UnsafePath(1))
        );
        assert_eq!(
            parse_flash_script("fastboot flash boot images/missing.img", &fixture.0),
            Err(ScriptError::MissingImage(1))
        );
        assert_eq!(
            parse_flash_script(
                "fastboot flash boot images/boot.img\nfastboot flash boot images/boot.img",
                &fixture.0
            ),
            Err(ScriptError::DuplicatePartition(2))
        );
    }
}
