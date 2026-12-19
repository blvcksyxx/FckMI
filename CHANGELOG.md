# Changelog

## v0.1.0-alpha.1 — 2026-12-19

First public alpha for community feedback.

### Added

- Fastboot ROM review binds imported scripts and images to their original archive. The archive digest must match a signed catalog record for the same device and Fastboot installation method; extracted files are rechecked at review and again before execution.
- Firmware downloads require a well-formed trusted SHA-256 from the signed catalog.
- Fastboot preflight exposes archive-authenticity, region, Anti-Rollback, AVB, slot, Fastbootd, and live partition-layout blockers. Unknown or conflicting facts keep writing blocked.
- RU/EN messages explain ROM-authenticity and AVB blockers.

### Validation

- GitHub Actions passed Rust formatting, Clippy, workspace tests, release compilation on Linux and Windows, frontend checks/tests/build, and Linux `.deb` and Windows NSIS packaging.
- These are software/CI results. No full ROM flash has been performed or confirmed on physical hardware.

### Known limitations

- This is an alpha. It is not a declaration of complete device support or a stable release.
- The signed catalog currently has no trusted SHA-256 for a Fastboot ROM for mido. Existing Recovery ZIP checksums do not authenticate Fastboot archives, so full-ROM writing remains blocked.
- AVB signature chains and rollback metadata are not cryptographically verified against a trusted device-specific root key. AVB-capable or unknown profiles remain blocked.
- mido boot, recovery, and vendor partition sizes are still unavailable from live Fastboot facts. No fallback sizes are used.
- Device profiles grant no unvalidated write operations. EDL requires an authorized programmer and hardware validation; authorization checks are not bypassed.
- No GPT read, EDL backup, or physical partition write has been recorded for this release.

See [IMPLEMENTATION_STATUS.md](docs/IMPLEMENTATION_STATUS.md) for the detailed status and hardware-session record.
