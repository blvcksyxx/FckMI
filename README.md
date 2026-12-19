# FckMI

Open-source desktop tool for servicing Qualcomm Xiaomi and Redmi devices. Version 0.1.0-alpha.1 · GPL-3.0-only · by blvcksyxx.

**Alpha status:** software-validated, not device-validated. Fastboot/EDL discovery, read-only device inspection, signed catalog handling, and dry-run FlashPlan review are available. Profiles do not grant unvalidated writes. ROM flashing remains blocked where archive provenance, AVB, Anti-Rollback, region, slot, or live partition-size facts are missing. No full physical ROM flash has been confirmed.

## Supported profile

| Codename | Device | SoC | Storage | Verified operations |
|---|---|---|---|---|
| `mido` | Redmi Note 4 / Redmi Note 4X (Snapdragon) | MSM8953 / Snapdragon 625 | eMMC | Experimental profile; Fastboot identity and read-only device facts |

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

## Alpha installation

See [installation instructions](docs/INSTALL_ALPHA.md) and the [v0.1.0-alpha.1 release](https://github.com/blvcksyxx/FckMI/releases/tag/v0.1.0-alpha.1).

## Safety status

Fastboot ROM scripts are parsed as data and never executed. Managed imports preserve the original archive path and digest; the source archive, script, and images are rechecked before an execution request. The archive must match a signed catalog entry for that codename and Fastboot installation method. The current signed mido catalog does not contain a trusted Fastboot archive SHA-256, so this gate blocks full-ROM writes. The mido profile also grants no write operations. EDL write support requires an authorized programmer and is not hardware-validated. No EDL authorization bypasses or leaked loaders are included. No GPT read, EDL backup, or physical partition write is recorded for this alpha.

The firmware catalog is signed with Ed25519. The public key is pinned in the app; the private signing key is maintainer-held outside this repository. Updates are fetched over HTTPS, signature-checked, schema-validated, cached, and protected against version rollback. Firmware downloads without a valid trusted SHA-256 are disabled. AVB signature chains and rollback metadata are not cryptographically verified against device-specific trust anchors; AVB-capable or unknown profiles remain blocked. Unknown partition sizes are not inferred.

See [research and feature correspondence](docs/RESEARCH.md), [contributing](CONTRIBUTING.md), and [security policy](SECURITY.md).

See [CHANGELOG.md](CHANGELOG.md) and the [v0.1.0 acceptance status and remaining work](docs/IMPLEMENTATION_STATUS.md) for limitations and test gates.
