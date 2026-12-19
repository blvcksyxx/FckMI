//! Conservative parser for Xiaomi Fastboot ROM scripts.
//!
//! Scripts are parsed as data and never executed. Only literal, reviewable
//! commands are converted to actions; unknown shell logic fails closed.

use fckmi_core::FlashActionKind;
use serde::Serialize;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScriptFlashAction {
    pub kind: FlashActionKind,
    pub partition: String,
    pub image_path: PathBuf,
    pub argument: Option<String>,
    pub product_guard: Option<String>,
    pub line: usize,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ScriptError {
    #[error("script contains no supported Fastboot commands")]
    Empty,
    #[error("unsupported or ambiguous command on line {0}")]
    UnsupportedCommand(usize),
    #[error("shell syntax is not supported on line {0}")]
    ShellSyntax(usize),
    #[error("invalid partition name on line {0}")]
    InvalidPartition(usize),
    #[error("unsafe image path on line {0}")]
    UnsafePath(usize),
    #[error("image file is missing or is not a regular file on line {0}")]
    MissingImage(usize),
}

/// Parse a supported subset of stock flash_all.bat/.sh without running it.
/// Only literal paths below `rom_root` and static product guards are accepted.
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
    let mut static_variables = HashMap::new();
    let mut product_guard: Option<String> = None;
    let mut anti_rollback_failure_block = false;

    for (index, original) in script.lines().enumerate() {
        let line_no = index + 1;
        let normalized = original
            .replace("$(dirname \"$0\")/", "")
            .replace("$(dirname $0)/", "")
            .replace("`dirname $0`/", "")
            .replace("%~dp0", "");
        let trimmed = normalized.trim().trim_start_matches('@').trim();
        if trimmed.is_empty()
            || trimmed.starts_with('#')
            || trimmed.starts_with("::")
            || trimmed.to_ascii_lowercase().starts_with("rem ")
        {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        if anti_rollback_failure_block {
            if lower == ")" {
                anti_rollback_failure_block = false;
                continue;
            }
            if lower.starts_with("echo ") || lower == "exit /b 1" {
                continue;
            }
            return Err(ScriptError::UnsupportedCommand(line_no));
        }
        if lower.starts_with("set current_anti_ver=") {
            let Some((name, value)) = parse_static_assignment(trimmed) else {
                return Err(ScriptError::UnsupportedCommand(line_no));
            };
            if name != "current_anti_ver" || value.parse::<u32>().is_err() {
                return Err(ScriptError::UnsupportedCommand(line_no));
            }
            static_variables.insert(name, value);
            continue;
        }
        // Xiaomi batch ROMs often contain this read-only shell probe and
        // numeric guard. The GUI does not execute it; its own independent
        // preflight checks live and ROM anti-rollback metadata before writes.
        if lower.starts_with("for /f")
            && lower.contains("getvar anti")
            && lower.contains("set version=")
        {
            continue;
        }
        if lower.starts_with("if [%version%]")
            && lower.contains("equ []")
            && lower.contains("set version=0")
        {
            continue;
        }
        if lower.starts_with("if %version% gtr %current_anti_ver% (") {
            anti_rollback_failure_block = true;
            continue;
        }
        if lower == "echo off"
            || lower.starts_with("echo ")
            || lower == "pause"
            || lower.starts_with("title ")
            || lower == "setlocal"
            || lower.starts_with("setlocal ")
            || lower == "endlocal"
            || lower == "cd /d %~dp0"
            || lower == "cd \"$(dirname \"$0\")\""
            || lower == "cd \"$(dirname $0)\""
        {
            continue;
        }

        if let Some((name, value)) = parse_script_root_assignment(trimmed) {
            static_variables.insert(name, value);
            continue;
        }
        if lower.starts_with("set ") {
            if let Some((name, value)) = parse_static_assignment(trimmed) {
                static_variables.insert(name, value);
                continue;
            }
            return Err(ScriptError::UnsupportedCommand(line_no));
        }

        // Xiaomi's stock scripts commonly stop on a product mismatch. We
        // resolve only a literal/static value and bind it to every later step.
        if lower.contains("getvar product") {
            product_guard = Some(
                extract_guard_product(trimmed, &static_variables)
                    .ok_or(ScriptError::UnsupportedCommand(line_no))?,
            );
            continue;
        }

        let command_line =
            strip_known_failure_tail(trimmed).ok_or(ScriptError::ShellSyntax(line_no))?;
        if command_line.bytes().any(|b| b";&|<>`".contains(&b)) {
            return Err(ScriptError::ShellSyntax(line_no));
        }
        let tokens = tokenize(command_line).ok_or(ScriptError::ShellSyntax(line_no))?;
        if tokens.is_empty() {
            continue;
        }
        let executable = tokens[0].rsplit(['/', '\\']).next().unwrap_or(&tokens[0]);
        let executable_alias = executable
            .strip_prefix('%')
            .and_then(|value| value.strip_suffix('%'))
            .or_else(|| {
                executable
                    .strip_prefix("${")
                    .and_then(|value| value.strip_suffix('}'))
            })
            .or_else(|| executable.strip_prefix('$'));
        let resolved_executable = if let Some(alias) = executable_alias {
            static_variables
                .get(&alias.to_ascii_lowercase())
                .map(String::as_str)
                .ok_or(ScriptError::UnsupportedCommand(line_no))?
        } else {
            executable
        };
        if !matches!(
            resolved_executable.to_ascii_lowercase().as_str(),
            "fastboot" | "fastboot.exe"
        ) {
            return Err(ScriptError::UnsupportedCommand(line_no));
        }
        let args = &tokens[1..];
        let command_pos = args
            .iter()
            .position(|arg| matches!(arg.as_str(), "flash" | "erase" | "set_active" | "reboot"));
        let (kind, partition, image_path, argument) = if args.iter().any(|arg| arg == "-w") {
            if args
                .iter()
                .all(|arg| matches!(arg.as_str(), "%*" | "$@" | "$*" | "-w"))
                && args.last().is_some_and(|arg| arg == "-w")
            {
                (
                    FlashActionKind::WipeUserdata,
                    "userdata".to_owned(),
                    PathBuf::new(),
                    None,
                )
            } else {
                return Err(ScriptError::UnsupportedCommand(line_no));
            }
        } else {
            let pos = command_pos.ok_or(ScriptError::UnsupportedCommand(line_no))?;
            if args[..pos]
                .iter()
                .any(|arg| !matches!(arg.as_str(), "%*" | "$@" | "$*"))
            {
                return Err(ScriptError::UnsupportedCommand(line_no));
            }
            match args[pos].as_str() {
                "flash" if args.len() == pos + 3 => {
                    let partition = validate_partition(&args[pos + 1], line_no)?;
                    let image_arg = expand_script_root(&args[pos + 2], &static_variables)
                        .ok_or(ScriptError::UnsafePath(line_no))?;
                    let path = resolve_image(&root, &image_arg, line_no)?;
                    (FlashActionKind::Flash, partition, path, None)
                }
                "erase" if args.len() == pos + 2 => (
                    FlashActionKind::Erase,
                    validate_partition(&args[pos + 1], line_no)?,
                    PathBuf::new(),
                    None,
                ),
                "set_active"
                    if args.len() == pos + 2 && matches!(args[pos + 1].as_str(), "a" | "b") =>
                {
                    (
                        FlashActionKind::SetActiveSlot,
                        "slot".into(),
                        PathBuf::new(),
                        Some(args[pos + 1].clone()),
                    )
                }
                "reboot"
                    if args.len() == pos + 1
                        || (args.len() == pos + 2
                            && matches!(
                                args[pos + 1].as_str(),
                                "system" | "bootloader" | "fastboot" | "recovery"
                            )) =>
                {
                    (
                        FlashActionKind::Reboot,
                        "reboot".into(),
                        PathBuf::new(),
                        Some(
                            args.get(pos + 1)
                                .cloned()
                                .unwrap_or_else(|| "system".into()),
                        ),
                    )
                }
                _ => return Err(ScriptError::UnsupportedCommand(line_no)),
            }
        };
        actions.push(ScriptFlashAction {
            kind,
            partition,
            image_path,
            argument,
            product_guard: product_guard.clone(),
            line: line_no,
        });
    }
    if actions.is_empty() {
        Err(ScriptError::Empty)
    } else {
        Ok(actions)
    }
}

fn parse_script_root_assignment(line: &str) -> Option<(String, String)> {
    let assignment = line.trim().trim_start_matches("export ");
    let (name, value) = assignment.split_once('=')?;
    let value = value.trim().trim_matches(['"', '\'']);
    if matches!(
        value,
        "$(dirname \"$0\")" | "$(dirname $0)" | "`dirname $0`"
    ) && !name.trim().is_empty()
        && name
            .trim()
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        Some((name.trim().to_ascii_lowercase(), "@script-root".into()))
    } else {
        None
    }
}

fn expand_script_root(image: &str, variables: &HashMap<String, String>) -> Option<String> {
    if !image.contains('$') {
        return Some(image.to_owned());
    }
    for (name, value) in variables {
        if value == "@script-root" {
            for prefix in [format!("${name}/"), format!("${{{name}}}/")] {
                if let Some(suffix) = image.strip_prefix(&prefix) {
                    return Some(suffix.to_owned());
                }
            }
        }
    }
    None
}

fn parse_static_assignment(line: &str) -> Option<(String, String)> {
    let (name, value) = line
        .trim()
        .trim_start_matches('@')
        .trim()
        .strip_prefix("set ")?
        .trim()
        .trim_matches('"')
        .split_once('=')?;
    let name = name.trim();
    let value = value.trim().trim_matches('"').trim_matches('\'');
    if name.is_empty()
        || value.is_empty()
        || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        || !value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
    {
        return None;
    }
    Some((name.to_ascii_lowercase(), value.to_owned()))
}

fn extract_guard_product(line: &str, variables: &HashMap<String, String>) -> Option<String> {
    let lower = line.to_ascii_lowercase();
    let pos = lower.find("product:")? + "product:".len();
    let mut expr = line[pos..].trim_start().trim_start_matches('*').trim();
    expr = expr.split('$').next()?.trim().trim_matches(['"', '\'']);
    let raw = if expr.starts_with('%') && expr.ends_with('%') {
        variables
            .get(&expr[1..expr.len() - 1].to_ascii_lowercase())?
            .as_str()
    } else {
        expr.trim_start_matches('^')
    };
    let value: String = raw
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
        .collect();
    (!value.is_empty()).then_some(value)
}

fn strip_known_failure_tail(line: &str) -> Option<&str> {
    let Some((command, handler)) = line.split_once("||") else {
        return Some(line);
    };
    let lower = handler.to_ascii_lowercase();
    let safe_exit = lower.contains("exit")
        && !lower.contains("fastboot")
        && !lower.contains('$')
        && !lower.contains('%')
        && lower.bytes().all(|b| {
            b.is_ascii_alphanumeric() || b.is_ascii_whitespace() || b"@/\\.&\"'".contains(&b)
        });
    safe_exit.then_some(command.trim_end())
}

fn validate_partition(value: &str, line: usize) -> Result<String, ScriptError> {
    if value.is_empty()
        || !value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        Err(ScriptError::InvalidPartition(line))
    } else {
        Ok(value.into())
    }
}

fn resolve_image(root: &Path, raw: &str, line: usize) -> Result<PathBuf, ScriptError> {
    if raw.is_empty()
        || raw.starts_with(['/', '\\'])
        || raw.contains(':')
        || raw.contains('\0')
        || raw.contains('$')
        || raw.contains('%')
    {
        return Err(ScriptError::UnsafePath(line));
    }
    let portable = raw.replace('\\', "/");
    let relative = Path::new(&portable);
    if !fckmi_security::archive_path_is_safe(relative) {
        return Err(ScriptError::UnsafePath(line));
    }
    let path = portable
        .split('/')
        .filter(|part| !part.is_empty())
        .fold(root.to_path_buf(), |p, part| p.join(part));
    let resolved = path
        .canonicalize()
        .map_err(|_| ScriptError::MissingImage(line))?;
    if !resolved.starts_with(root)
        || !resolved
            .metadata()
            .is_ok_and(|m| m.is_file() && m.len() > 0)
    {
        return Err(ScriptError::MissingImage(line));
    }
    Ok(resolved)
}

fn tokenize(line: &str) -> Option<Vec<String>> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote = None;
    for c in line.chars() {
        match (quote, c) {
            (Some(q), x) if q == x => quote = None,
            (Some(_), x) => cur.push(x),
            (None, '\'' | '"') => quote = Some(c),
            (None, x) if x.is_whitespace() => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            (None, x) => cur.push(x),
        }
    }
    if quote.is_some() {
        return None;
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, time::SystemTime};
    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let n = SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let p = std::env::temp_dir().join(format!("fckmi-rom-script-{n}"));
            fs::create_dir_all(p.join("images")).unwrap();
            fs::write(p.join("images/boot.img"), b"boot").unwrap();
            Self(p)
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn parses_stock_commands_in_order_without_execution() {
        let f = Fixture::new();
        let s = r#"set p="mido"
fastboot %* getvar product 2>&1 | findstr /r /x /c:"product: *%p%$" || exit /B 1
fastboot %* erase boot || @echo "erase error" && exit /B 1
fastboot %* flash boot images/boot.img || @echo "flash error" && exit /B 1
fastboot %* -w
fastboot %* set_active a
fastboot %* reboot
"#;
        let a = parse_flash_script(s, &f.0).unwrap();
        assert_eq!(a.len(), 5);
        assert_eq!(a[0].kind, FlashActionKind::Erase);
        assert_eq!(a[1].product_guard.as_deref(), Some("mido"));
        assert_eq!(a[2].kind, FlashActionKind::WipeUserdata);
        assert_eq!(a[3].argument.as_deref(), Some("a"));
        assert_eq!(a[4].argument.as_deref(), Some("system"));
    }

    #[test]
    fn resolves_static_fastboot_batch_alias_without_running_the_script() {
        let fixture = Fixture::new();
        let script = "@echo off\nsetlocal enabledelayedexpansion\nset fastboot=fastboot.exe\nfastboot %* getvar product 2>&1 | findstr /r /x /c:\"product: *mido$\" || exit /B 1\n%fastboot% %* flash boot images/boot.img\n";
        let actions = parse_flash_script(script, &fixture.0).unwrap();
        assert_eq!(actions.len(), 1);
        assert_eq!(actions[0].product_guard.as_deref(), Some("mido"));
        assert_eq!(actions[0].kind, FlashActionKind::Flash);
    }

    #[test]
    fn accepts_only_the_known_non_executed_xiaomi_anti_rollback_guard() {
        let fixture = Fixture::new();
        let script = "@echo off\nfastboot %* getvar product 2>&1 | findstr /r /x /c:\"product: *mido$\" || exit /B 1\nset CURRENT_ANTI_VER=3\nfor /f \"tokens=2 delims=: \" %%i in ('fastboot %* getvar anti 2^>^&1 ^| findstr /r /c:\"anti:\"') do (set version=%%i)\nif [%version%] EQU [] set version=0\nif %version% GTR %CURRENT_ANTI_VER% (\n@echo Anti rollback check failed\nexit /B 1\n)\nfastboot %* flash boot images/boot.img\n";
        let actions = parse_flash_script(script, &fixture.0).unwrap();
        assert_eq!(actions.len(), 1);
        assert_eq!(actions[0].partition, "boot");

        let unexpected = script.replace("exit /B 1\n)", "fastboot %* erase boot\n)");
        assert!(parse_flash_script(&unexpected, &fixture.0).is_err());
    }
    #[test]
    fn parses_shell_flash_and_fixed_root_expression() {
        let f = Fixture::new();
        let a=parse_flash_script("fastboot $* getvar product 2>&1 | grep '^product: *mido$'\nfastboot $* flash boot `dirname $0`/images/boot.img\n",&f.0).unwrap();
        assert_eq!(a[0].product_guard.as_deref(), Some("mido"));
        assert!(a[0].image_path.ends_with("images/boot.img"));
        let shell = "fastboot_dir=\"$(dirname \"$0\")\"\nfastboot $* getvar product 2>&1 | grep '^product: *mido$'\nfastboot $* flash boot \"$fastboot_dir/images/boot.img\"\n";
        let from_variable = parse_flash_script(shell, &f.0).unwrap();
        assert!(from_variable[0].image_path.ends_with("images/boot.img"));
    }
    #[test]
    fn rejects_dynamic_shell_and_paths() {
        let f = Fixture::new();
        assert!(matches!(
            parse_flash_script(
                "if true; then fastboot flash boot images/boot.img; fi",
                &f.0
            ),
            Err(ScriptError::ShellSyntax(1))
        ));
        assert!(matches!(
            parse_flash_script("fastboot flash boot ../boot.img", &f.0),
            Err(ScriptError::UnsafePath(1))
        ));
        assert!(matches!(
            parse_flash_script("set p=%device%", &f.0),
            Err(ScriptError::UnsupportedCommand(1))
        ));
    }
    #[test]
    fn rejects_unsupported_fastboot_and_missing_image() {
        let f = Fixture::new();
        assert!(matches!(
            parse_flash_script("fastboot oem unlock", &f.0),
            Err(ScriptError::UnsupportedCommand(1))
        ));
        assert!(matches!(
            parse_flash_script("fastboot flash boot images/missing.img", &f.0),
            Err(ScriptError::MissingImage(1))
        ));
    }
}
