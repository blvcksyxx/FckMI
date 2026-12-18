# Signed firmware catalog

`index.json` is the bundled version of the catalog. `index.sig` contains a detached Ed25519 signature over the exact UTF-8 bytes of that file. The corresponding public key is pinned in `signing-key.pub`. Runtime catalog updates are fetched only over HTTPS, checked with this key, schema-validated, cached atomically, and rejected if they roll the catalog version back.

The signing private key is kept outside the repository. To update the catalog, increment `catalog_version`, edit `index.json`, and run `scripts/sign_catalog.sh` with `FCKMI_CATALOG_SIGNING_KEY` pointing to the maintainer's private PEM. Never commit or publish that private key.

Firmware metadata sources:

- MIUI 11 Global Fastboot and Recovery packages: [XM Firmware Updater listing](https://xmfirmwareupdater.com/miui/mido/stable/V11.0.2.0.NCFMIXM/); package URLs point directly to Xiaomi's `cdnorg.d.miui.com` host and returned HTTP 200. Exact byte counts are corroborated by `Content-Length` from the alternate Xiaomi package mirrors linked by the tracker. The tracker lists MD5 digests, not SHA-256, so SHA-256 is deliberately unknown until independently calculated from the downloaded file.
- crDroid 7.15: [official SourceForge project directory](https://sourceforge.net/projects/crdroid/files/mido/7.x/) and [crDroid release announcement](https://t.me/s/crDroidDL?q=%23mido). The release announcement lists size and SHA-1, not SHA-256.
- Evolution X 11.12 for Android 16: [official mido device page](https://evolution-x.org/device/mido). The page publishes the direct package URL, exact byte size, MD5 and SHA-256. It marks the device maintained while also flagging this published package as not up-to-date; the catalog preserves that status. The upstream clean-install instructions format data, so the UI warns that user data is erased.

Catalog entries establish source and package metadata, not successful installation on physical hardware. Do not treat region, anti-rollback, bootloader, or recovery compatibility as verified for a particular handset without checking it.
