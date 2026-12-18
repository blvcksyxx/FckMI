# Windows packaging

Tauri's NSIS target is configured in `apps/desktop/src-tauri/tauri.conf.json`. The Windows GitHub Actions package job builds the x86_64 application and pinned qdl-rs backend, creates the NSIS installer, and uploads the bundle as an artifact. Tauri's installer handles app files and uninstall; FckMI does not install or change USB drivers.

Fastboot requires official Android Platform-Tools on `PATH` or `FCKMI_FASTBOOT`. EDL uses the bundled qdl-rs backend, but the owner must supply a compatible authorized programmer and install a compatible USB driver if needed. The app never changes drivers automatically. Physical device compatibility has not been validated.
