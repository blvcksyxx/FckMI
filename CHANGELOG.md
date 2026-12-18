# Changelog

## 0.1.0 — development snapshot

- Added modular Rust workspace and Tauri 2 / Svelte desktop shell.
- Added Fastboot device discovery using official Android Platform-Tools.
- Connected one-partition Fastboot writes to the GUI through reviewed FlashPlans, exact serial confirmation, identity/size revalidation, and SHA-256 verification.
- Added Qualcomm EDL/ramdump USB detection, qdl-rs GPT reads, partition backup, and SHA-256 verification.
- Added signed Ed25519 catalog updates, pinned public-key verification, rollback rejection, and verified local caching.
- Added bounded ZIP/TAR/TGZ import with traversal and link rejection, plus native file selection.
- Added resumable HTTPS firmware downloads with progress, file-size limits, and SHA-256 verification when the upstream catalog supplies a trusted digest.
- Added a device profile for Xiaomi Redmi Note 4 / 4X Snapdragon (`mido`).
- Added official MIUI 11 Global Fastboot and Recovery upstream entries, plus crDroid 7.15 metadata for `mido`.
- Added English/Russian desktop labels, branding, a static website, Linux/Windows CI, and Linux/Windows package jobs.
- Fastboot and constrained single-partition EDL writes require an explicit reviewed plan and owner confirmation; EDL erase/bulk writes remain unavailable. No physical device tests have been performed. Stable release remains blocked on hardware testing.
