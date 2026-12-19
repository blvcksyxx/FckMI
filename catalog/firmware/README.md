# Signed firmware catalog

`index.json` is the bundled version of the catalog. `index.sig` contains a detached Ed25519 signature over the exact UTF-8 bytes of that file. The corresponding public key is pinned in `signing-key.pub`. Runtime catalog updates are fetched only over HTTPS, checked with this key, schema-validated, cached atomically, and rejected if they roll the catalog version back.

The signing private key is kept outside the repository. `scripts/sign_catalog.sh` checks that the supplied Ed25519 key derives the pinned `signing-key.pub`, signs the exact catalog bytes, and verifies the detached signature before replacing `index.sig`. It never prints or copies the private key.

For hosted signing, configure `FCKMI_CATALOG_SIGNING_KEY` as an Actions secret in the GitHub `catalog-signing` environment, and configure required reviewers for that environment in repository settings. The manually dispatched `Sign firmware catalog` workflow emits a seven-day artifact containing the exact JSON/signature pair; it has read-only repository permissions and does not commit or publish a release. Review the catalog diff before dispatching and verify the artifact against the bundled public key before integrating it. If the secret is absent or does not match the pinned public key, signing fails closed.

The original private key is intentionally not stored in this checkout. Do not generate a replacement silently: if the original key is lost, the pinned public key and the application trust anchor must be rotated together after maintainer approval. The rotation must publish a new public key, re-sign the current catalog, bump the catalog schema/version as appropriate, and retain the old public key only if a migration policy explicitly requires it. Never commit or publish any private key.

Firmware metadata sources:

- MIUI 11 Global Fastboot and Recovery packages: [XM Firmware Updater listing](https://xmfirmwareupdater.com/miui/mido/stable/V11.0.2.0.NCFMIXM/); package URLs point directly to Xiaomi's `cdnorg.d.miui.com` host and returned HTTP 200. Exact byte counts are corroborated by `Content-Length` from the alternate Xiaomi package mirrors linked by the tracker. The tracker lists MD5 digests, not SHA-256, so SHA-256 is deliberately unknown until independently calculated from the downloaded file.
- crDroid 7.15: [official SourceForge project directory](https://sourceforge.net/projects/crdroid/files/mido/7.x/) and [crDroid release announcement](https://t.me/s/crDroidDL?q=%23mido). The release announcement lists size and SHA-1, not SHA-256.
- Evolution X 11.12 for Android 16: [official mido device page](https://evolution-x.org/device/mido). The page publishes the direct package URL, exact byte size, MD5 and SHA-256. It marks the device maintained while also flagging this published package as not up-to-date; the catalog preserves that status. The upstream clean-install instructions format data, so the UI warns that user data is erased.

Catalog entries establish source and package metadata, not successful installation on physical hardware. Do not treat region, anti-rollback, bootloader, or recovery compatibility as verified for a particular handset without checking it.
