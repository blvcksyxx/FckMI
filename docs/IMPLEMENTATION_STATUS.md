# Acceptance status for v0.1.0

This is the current implementation and remaining-work register. Passing CI validates software behavior only; it is not evidence of device compatibility. No stable release may be published until the owner accepts the hardware results.

## Implemented

- Rust workspace, Tauri 2 + Svelte/TypeScript desktop app, GPL-3.0-only, RU/EN language switch, no accounts or telemetry.
- `mido` profile, Fastboot/EDL USB detection, official external Android Platform-Tools integration, signed Ed25519 catalog updates, local firmware download/import, original branding assets, static website source, Arch PKGBUILD, Windows NSIS workflow.
- Fastboot single-image FlashPlan review and serial confirmation; constrained EDL single-partition GPT/backup/write commands through pinned qdl-rs; qdl-rs BSD-3-Clause license is packaged.
- Fastboot ROM script import supports a deliberately narrow, non-executing `fastboot flash PARTITION IMAGE` subset for BAT/SH. Fastboot multi-image and EDL actions share target-typed `FlashPlan` validation. EDL backup restore now validates a managed sidecar manifest, device/storage/LUN identity, full-partition size, SHA-256, and the live GPT layout before it can create a reviewed restore plan.
- The Fastboot page presents a three-step install flow and accepts a script selected from Firmware import, then routes it into FlashPlan review. ROM-plan construction is extracted into the Fastboot crate and covered by tests for multiple actions, checksums/bounds, unknown partition rejection, and missing live sizes. The Recovery page now has a per-ROM preflight: it requires a Fastboot-detected mido, confirmation that release-specific recovery/base requirements were read, and selection of a local ZIP for SHA-256. A published checksum must match; if upstream has none, the UI explains that a computed hash does not authenticate the archive and requires an explicit acknowledgement. This guide does not install the ZIP or run device-write commands.
- Rust unit checks, frontend diagnostics/build, Linux/Windows release compilation and `.deb`/NSIS artifact generation pass in GitHub Actions.
- Fastboot identity was manually confirmed on the owner's mido. Read-only `oem device-info` confirmed an unlocked bootloader. No partition write has been issued.
- A follow-up read-only Fastboot probe on the connected owner device (2026-12-19) again returned `product: mido`, `secure: yes`, and unlocked. Its live `getvar all` reported `system=0xc0000000` (3 GiB), `cache=0x10000000` (256 MiB), and `userdata=0x5ffb79e00` (25,765,060,096 bytes). It did not report `boot`, `recovery`, or `vendor` partition sizes. These measurements describe the connected handset and are not assumed for other mido devices; missing bounds remain a hard write blocker.
- A later authorized read-only ADB session identified `lineage_mido` and enumerated by-name links (`boot` → `mmcblk0p21`, `recovery` → `mmcblk0p22`); the current OS exposes no `vendor` by-name link. The shell could not read block-device/sysfs sizes, and Magisk/LineageOS did not provide usable root access. No Android-derived sizes are recorded. No data or partition contents were read.
- A real Fastboot session confirmed `product: mido`, unlocked/critical-unlocked, `secure: yes`, and max download size. The current GUI device row omitted the backend-provided bootloader status; the next package adds a visible, localized state label.
- The owner confirmed in Arch packages `0.1.0-6`, `0.1.0-7`, and `0.1.0-8` that Devices displays mido as unlocked and Settings selectors have readable dark/light text. The UI's About/version label remains `0.1.0`; `-8` was the Arch package release number at the time of that interactive check. Synthetic `rawprogram0.xml` and `patch0.xml` were both imported in the GUI; each showed one validated operation and was not executed. This checks only the local importer, not an EDL device.
- On Arch package `0.1.0-12`, the owner confirmed the latest GUI displayed the attached mido as unlocked; read-only Fastboot checks returned `product=mido`, `secure=yes`, and `Device unlocked=true`. On package `0.1.0-13`, the owner confirmed Simple/Expert changes navigation visibility as documented. No partition write was issued.
- The host USB layer and FckMI GUI both detected Qualcomm EDL 9008 after the owner switched modes. The owner returned the handset to Fastboot. No authorized programmer is available, so GPT and backup reads are blocked.

## Remaining engineering work

### Device detection and information

- USB discovery now polls every five seconds by default and can be disabled in Settings; native OS hotplug notifications and dedicated disconnect/reconnect events are not implemented yet.
- Storage type, full partition map, per-device supported-operation reporting and a dedicated multi-device selection workflow are incomplete.
- A bundled catalog now contains 77 curated Snapdragon Redmi profiles (2014–2026), codename-based Fastboot enrichment, regional/model identifiers where the source index provides them, and search by marketing name, SoC, codename, and region in the desktop app and website. The catalog explicitly labels its scope as non-exhaustive; historical/China-only and newly released regional variants still need source-by-source coverage review. MediaTek-only models are excluded.
- `catalog/devices/index.json` is the source of truth; the JSON Schema defines supported fields. Unknown storage/partition scheme/dynamic partitions/Fastbootd/A-B/AVB/Anti-Rollback remain `unknown` unless a cited source resolves them. ROM and authorized EDL programmer arrays are empty until direct sources are verified. Profile metadata does not grant flash support.
- User JSON profile extensions are read from the app configuration directory `device-profiles/`, matched from Fastboot product codename, and forced to `experimental` with no verified operations or EDL programmer entries. The write path remains hard-coded to the mido allowlist.
- The catalog is software-checked, not a complete hardware database. Most historical chipset/storage rows currently cite the community maintained MobileModels identity index rather than primary specification pages; individual rows that lack an official specification citation still require source review before they should be treated as verified device facts.

### Fastboot and FlashPlan

- ROM archive inspection is guarded. The GUI parses a conservative literal `fastboot flash PARTITION IMAGE` subset from BAT/SH scripts without executing them, builds a multi-action `FlashPlan`, and displays each file, size, bound, and SHA-256. It rejects shell composition, traversal, unsupported Fastboot commands, duplicate partitions, and targets outside the current mido allowlist. The Fastboot and EDL paths now use the shared `FlashPlan` and target-typed actions; EDL execution remains single-action. Full stock-ROM script semantics (erase/wipe operations, additional partitions, critical boot-chain actions), broader Xiaomi script compatibility, operation progress/cancel, post-write content verification, and official unlock guidance remain incomplete. The three-step UI is a guided review flow; it cannot execute typical stock scripts that require unsupported operations.
- The current device returns empty `partition-size` values for boot, recovery, and vendor, while system/cache/userdata bounds are available live. The FlashPlan write path requires a bound for every target, so plans targeting missing bounds remain blocked. ADB exposed by-name links, but size reads were denied without root; no fallback values are used.
- EDL review and execution now consume the shared target-typed `FlashPlan`; GPT is re-read and compared before a confirmed write. EDL still requires an authorized loader and physical validation.
- Anti-rollback preflight and a complete data-loss impact review are not implemented.

### EDL and partition manager

- qdl-rs integration is limited to 9008 detection, GPT listing, selected-partition backup, and a constrained confirmed write. Write-request validation is now testable through an injected executor; software tests assert loader/storage/LUN/serial/partition arguments and ensure confirmation, image hash, and size checks block backend invocation on failure. Hardware validation is pending.
- Compatible-programmer matching, storage-capacity reporting, multi-partition backup, patch XML plan generation, and recovery workflows remain incomplete. Rawprogram XML can now create a multi-action shared EDL FlashPlan only when each entry resolves to an image contained under the XML directory and exactly matches a whole live GPT partition on the selected LUN. It rejects partial file offsets, patches, duplicate or unreviewed partitions, missing images, and any mismatch in sector range, byte size, or image length. The GUI reviews every generated action; execution rechecks every image hash/size and the full live GPT before the first write, then reports that a later qdl failure may follow earlier completed actions. Software-tested only; no EDL programmer was available for hardware validation.
- New EDL backups write a sidecar manifest with serial, storage/LUN, partition layout, byte size and SHA-256. The GUI can prepare a restore from a managed backup; it revalidates the manifest and hash, then compares the recorded layout with the live GPT and creates a shared EDL FlashPlan for review. Restore still requires an authorized loader, live EDL device and a separate explicit write confirmation. Older backups without manifests cannot be restored through this flow. This path has unit/software checks only; EDL hardware testing remains unavailable without a programmer.
- The live GPT table can filter by name, index, sector, and byte size and export the filtered map as an identity-tagged UTF-8 CSV. Cross-device partition-layout compatibility checks remain incomplete.

### Catalog and local firmware

- The bundled records are MIUI 11 Global Stable (Fastboot and Recovery), crDroid 7.15 Android 11, and Evolution X 11.12 Android 16 for `mido`. The Evolution X source publishes a direct package link and exact SHA-256 but flags that file as not up-to-date. Verified HyperOS and official LineageOS packages for `mido` are absent; LineageOS marks the device no longer maintained.
- Archive extraction is path/size guarded, but recovery archives and stock Fastboot scripts are not yet converted into complete reviewed plans. Safe rawprogram XML entries can be converted into a reviewed multi-action EDL plan when they match whole live GPT partitions. Patch XML remains validation-only.
- Signed catalog updates and firmware downloads use reqwest's native TLS backend with system certificate validation (OpenSSL on Linux and the platform TLS backend on Windows). Firmware downloads can be cancelled while waiting on HTTP headers or streaming chunks; partial data is preserved for resume, while the final destination is not created. A cancellation command is exposed in the UI. Tests verify cancellation before networking and during a throttled stream, `.part` retention, HTTP Range resume, final size, and SHA-256. The production downloader remains HTTPS-only; the test-only loopback HTTP fixture is not compiled into release builds.
- Recovery ZIP installation instructions are not yet a guided, project-specific wizard.

### GUI, website, and platform integration

- Firmware catalog now requires a selected or uniquely detected device codename and filters records by exact equality; there is no fuzzy fallback to a different model. It reports when no verified sources exist. This still does not resolve region-specific firmware compatibility automatically.
- Overview, devices, flash, firmware, partitions, backups, recovery, logs, settings and about have working paths. Simple mode now hides GPT/backup/log pages and Expert mode reveals them; the mode is persisted locally. Recovery gives guarded, source-linked ZIP instructions but is not yet a fully project-specific installation wizard.
- RU/EN coverage is incomplete for several operation details and error messages.
- Website pages are static source only; deployment at `fckmi.blvcksyxx.xyz` is not configured or published.
- Arch package releases `0.1.0-9` through `0.1.0-13` were built through the full native PKGBUILD. For `0.1.0-15`, a `.pkg.tar.zst` was assembled with `makepkg` from the release binary produced by direct Cargo, and installed user-locally at `~/.local/opt/fckmi/0.1.0-15`; the app launched in Wayland and the owner confirmed mido is visible. Full makepkg builds of `-15` (ring) and `-16` (AWS-LC) failed while linking their static crypto libraries on this Arch toolchain. Release `-17` uses platform native TLS and was successfully built with the full native PKGBUILD. Releases `-18` and `-19` were also built from the full native PKGBUILD and include qdl-rs and its BSD-3-Clause license. The user-local launcher now selects `~/.local/opt/fckmi/0.1.0-19`; its process log reports one Fastboot device. The UI automation inventory does not expose native windows in this session, so the owner has not visually confirmed package `-19`. System package registration and udev rule installation require root, which the current `no new privileges` container blocks.
- Windows USB-driver presence/installation guidance needs validation on a Windows host; no driver changes are made automatically.

### Regression and release

- Test coverage is currently unit-focused, including Node tests for catalog and partition search/CSV escaping, EDL XML validation and exact live-GPT rawprogram-to-FlashPlan conversion, backup manifest identity/size/hash tampering, ROM script-to-FlashPlan composition, Fastboot preflight/confirmation against an injected mock transport, EDL write argument/precondition checks against an injected executor, corrupted catalog-cache signature rejection, corrupt ZIP cleanup, Recovery ZIP checksum file validation, and in-memory mock USB/EDL fixture scenarios for multiple devices, disconnect, GPT listing, and seeded backup data. Those device mocks are not wired into the production GUI. Missing cases include Tauri GUI workflows and screenshots.
- Actual EDL detection/GPT/backup require the owner to switch the phone to EDL and provide a compatible programmer they are authorized to use. Those results must be recorded separately from software tests.
- ROM flashing requires a later, separate confirmation for the exact reviewed plan. The current session has not flashed the phone.
- Stable tag/release `v0.1.0` remains blocked on hardware tests, acceptance of results, and the outstanding release-critical work above.

## Device session recorded so far

- Fastboot USB detection: one device.
- Fastboot `product`: `mido`.
- Fastboot `oem device-info`: `Device unlocked: true`; `Device critical unlocked: true`.
- `secure`: `yes`.
- Read-only `getvar all`: partition sizes returned for system, cache, and userdata; boot, recovery, and vendor sizes were absent. See the dated measured values above. No unsupported size fallback was used.
- EDL USB identity: Qualcomm `05c6:9008`, confirmed by the FckMI GUI; handset identity still comes only from the prior Fastboot mido session.
- No GPT read, backup, or physical write has been performed yet.
