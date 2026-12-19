# Installing FckMI v0.1.0-alpha.1

Download the installer for your operating system from the [GitHub pre-release](https://github.com/blvcksyxx/FckMI/releases/tag/v0.1.0-alpha.1).

## Linux (Debian/Ubuntu)

Download `fckmi_0.1.0_amd64.deb` and install it with:

```sh
sudo apt install ./fckmi_0.1.0_amd64.deb
```

Depending on your distribution, you may instead use `sudo dpkg -i ./fckmi_0.1.0_amd64.deb` and then install any missing dependencies with your package manager.

## Windows

Download and run `FckMI_0.1.0_x64-setup.exe`. Windows may show its standard warning for an unsigned community alpha; verify the asset checksum and obtain the installer only from the FckMI GitHub release page.

## Arch Linux and other distributions

This pre-release attaches the Linux `.deb` and Windows `.exe` produced by CI. It does not include an Arch `.pkg.tar.zst` artifact. Use the repository's packaging instructions and PKGBUILD only if you are comfortable building from source; do not treat an older locally built package as this release.

## Before connecting a phone

Read the release limitations and `docs/IMPLEMENTATION_STATUS.md`. Device detection and read-only inspection may be available, but the alpha does not claim that a ROM is ready to flash. Keep a separate verified backup and follow device-specific instructions. FckMI will block plans with missing trusted provenance or compatibility facts. Do not bypass those checks.
