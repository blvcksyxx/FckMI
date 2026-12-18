# Research notes

Research checked on 2026-12-18. Rust stable 1.100.1 is installed; dependencies are pinned in Cargo manifests and Cargo.lock. The desktop app uses Tauri 2.13.1, Svelte 5.61.0, Vite 8.4.3, Tokio 1.54.2, Reqwest 0.13.5, and SHA-2 0.11.3. CI runs Rust formatting, linting, tests, Linux/Windows builds, frontend checks, and package jobs.

| Project | Relevant findings | FckMI mapping |
|---|---|---|
| [Umbrage](https://github.com/progzone122/umbrage) | GUI for MediaTek devices built around Penumbra; advertises step-by-step workflows, community templates, partition backup/write, raw read/write, reboot modes, and scatter support. Its MediaTek protocol and exploit features do not transfer to Qualcomm. | Borrow the guided, minimal workflow and device profile/catalog concept. No copied code, branding, or exploit workflows. |
| [Qualcomm qdlrs](https://github.com/qualcomm/qdlrs) | Rust implementation of Sahara and Firehose; includes a CLI, protocol library, USB wrappers, and qramdump. The CLI supports `print-gpt`, `dump-part`, and mutating write commands; Windows requires a compatible USB/serial driver. | Pinned upstream revision `6f9d0e2435dae819e631b041377ae75073fcb633` is bundled in CI release packages. FckMI detects Qualcomm 9008/900E interfaces, reads GPT, backs up a selected partition, and exposes a confirmation-gated single-partition write for a constrained allowlist. Programmer selection remains user supplied. |
| [Qualcomm qdl](https://github.com/qualcomm/qdl) | C EDL utility with USB and Windows QUD backends, XML/package input, serial selection, and dry-run support. BSD-3-Clause. | Alternative future backend. Not bundled or invoked in this snapshot. |
| [Android Platform-Tools](https://developer.android.com/tools/releases/platform-tools) | Official Android SDK package contains `fastboot`; Google recommends the latest Platform-Tools and documents backward compatibility. | FckMI invokes an externally installed official `fastboot` executable; no binary redistribution here. |
| [MIUI 11 Global for mido](https://xmfirmwareupdater.com/miui/mido/stable/V11.0.2.0.NCFMIXM/) | XM Firmware Updater identifies V11.0.2.0.NCFMIXM as the Global Stable `mido_global` release, lists both package names and MD5 values. Xiaomi's `cdnorg.d.miui.com` returned HTTP 200; exact byte counts are corroborated by `Content-Length` from alternate Xiaomi mirrors listed by the tracker. | Catalog links directly to Xiaomi and labels each package's installation mode. SHA-256 is not claimed because the tracker lists MD5 only. |
| [crDroid mido 7.x](https://sourceforge.net/projects/crdroid/files/mido/7.x/) | Source index lists `crDroidAndroid-11.0-20220220-mido-v7.15.zip`, dated 2022-02-23, size shown as 751.0 MB. | Catalog records source and recovery ZIP method. Size/checksum are omitted from the app data until machine-readable exact values can be verified. |
| [Evolution X mido](https://evolution-x.org/device/mido) | Official device page lists an Android 16 vanilla package, exact byte size and SHA-256. The page marks mido maintained but flags the published package as behind the latest version; its clean-install instructions require formatting data. | Added as an official recovery ZIP record with exact upstream SHA-256 and a clear data-loss warning; it is not the Android 11 target build. |
| [Tauri 2](https://v2.tauri.app/) | Tauri 2 combines a JavaScript frontend with native app logic and supports cross-platform builds. | Rust command boundary with Svelte/TypeScript UI. |

## Feature correspondence

| Umbrage feature | FckMI v0.1 development snapshot |
|---|---|
| Step-by-step minimalist UX | Desktop navigation, Simple/Expert switch, local settings, automatic five-second USB discovery and recovery ZIP guidance are present; the complete guided ROM installer is pending. |
| Community device templates | One verified profile record for mido; no community upload service. |
| Bootloader unlocking | Not implemented; official OEM workflows only, no bypass. |
| Partition dump/write | EDL GPT and selected partition backup via qdl-rs, plus a constrained reviewed EDL single-partition write; Fastboot GUI supports one reviewed, serial-confirmed partition image through FlashPlan. |
| Raw read/write | Not implemented. |
| Reboot modes | Not implemented in the UI. |
| Scatter files | MTK-specific and not applicable; rawprogram/patch XML files can be imported for local inspection but are not executed. |

Umbrage is AGPL-3.0. FckMI does not reuse its source or interface assets.
