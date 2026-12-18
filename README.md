# FckMI

Open-source desktop foundation for servicing Qualcomm-based Xiaomi and Redmi devices. Version 0.1.0 · GPL-3.0-only · by blvcksyxx.

**Current implementation status:** development build, not a device-validated release. The desktop app includes Fastboot discovery and a guarded one-partition FlashPlan review/write path for unlocked `mido`, Qualcomm EDL/ramdump detection with qdl-rs GPT reads, partition backups, and a narrow confirmation-gated partition write flow, a signed and cacheable firmware catalog, resumable downloads, and a guarded local archive importer. EDL programmer selection is user supplied; no loader or authorization bypass is included.

## Supported profile

| Codename | Device | SoC | Storage | Verified operations |
|---|---|---|---|---|
| `mido` | Redmi Note 4 / Redmi Note 4X (Snapdragon) | MSM8953 / Snapdragon 625 | eMMC | Fastboot identity queries; reviewed boot/recovery/system/vendor image writes require exact serial confirmation |

`nikel` is the MediaTek Redmi Note 4 and is not treated as `mido`. No other device is declared supported. Device detection relies on Fastboot product data, never USB VID/PID alone.

## Build prerequisites

- Rust stable toolchain
- Node.js 20+ and npm
- Tauri 2 system prerequisites for your operating system
- Official Android SDK Platform-Tools installed and `fastboot` on `PATH` (or set `FCKMI_FASTBOOT`)
- For EDL reads: the bundled qdl-rs release backend, an authorized programmer supplied by the device owner, and a compatible USB driver. Development builds may set `FCKMI_QDL_RS` to an installed qdl-rs executable.

## Development

```sh
cd apps/desktop
npm install
npm run dev
```

Build the native desktop app with `npm run tauri build` from `apps/desktop` after installing platform dependencies. GitHub Actions builds Linux `.deb` and Windows NSIS packages and attaches the pinned qdl-rs backend. On Arch Linux, `cd packaging/arch && makepkg -si` builds and installs the native `.pkg.tar.zst`, including qdl-rs and its BSD-3-Clause license. The workspace is modular under `crates/`.

## Safety status

The Fastboot screen creates a dry-run FlashPlan, displays image hash and partition bounds, revalidates them before writing, and requires the owner to type the exact device serial. It accepts individual `.img` files only and does not execute imported scripts. The EDL GUI supports GPT reads, partition backups, and a guarded `.img`/`.bin` write flow for `boot`, `recovery`, `system`, or `vendor`: it re-reads GPT at execution time, validates size and SHA-256, and requires an explicit mido compatibility checkbox and exact serial. EDL erase and bulk XML writes are not exposed. No physical writes to `mido` have been performed. Recovery ZIPs must be installed using a compatible recovery; FckMI does not route them through Fastboot or EDL. No EDL authorization bypasses or leaked loaders are included.

The firmware catalog is signed with Ed25519. The public key is pinned in the app; the private signing key is maintainer-held outside this repository. Updates are fetched over HTTPS, signature-checked, schema-validated, cached, and protected against version rollback. The initial mido catalog contains official Xiaomi MIUI 11 Global Fastboot and Recovery packages and crDroid 7.15. The available upstream records publish MD5/SHA-1 rather than SHA-256 for these packages, so SHA-256 remains unknown until a file is downloaded and verified against an upstream digest.

See [research and feature correspondence](docs/RESEARCH.md), [contributing](CONTRIBUTING.md), and [security policy](SECURITY.md).

See the [v0.1.0 acceptance status and remaining work](docs/IMPLEMENTATION_STATUS.md) for the current implementation limits and hardware-test gates.
