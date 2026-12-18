# Interactive `mido` validation

This is a development build. Keep the phone's USB cable disconnected until the app is open and the test owner is ready. The first session is read-only; it does not require or imply authorization to write firmware.

## Before connecting

1. Confirm the handset is the Snapdragon Redmi Note 4/4X (`mido`), not the MediaTek `nikel` variant. Record the model number and current MIUI region/build from Settings or the bootloader screen.
2. Back up irreplaceable phone data. Charge above 50%, use a known data cable, and keep the original region/build information available.
3. Install official Android Platform-Tools. For EDL, install the appropriate driver and use only a programmer that the device owner is authorized to use. FckMI does not bundle loaders.
4. Launch FckMI and open **Devices** before connecting the handset.

## Read-only session

1. Enter Fastboot with the phone powered off, then hold **Volume Down + Power**. Connect USB and press **Refresh devices**.
2. Check that product/codename reads `mido`, a serial is present, and the bootloader state matches the phone. Record any backend errors; stop if product identity is missing or mismatched.
3. Open **Partitions** only if testing EDL. Connect the phone in EDL, select the authorized programmer, storage type `eMMC`, LUN `0`, then read GPT. Compare names and sizes with a trusted `mido` layout. A USB VID/PID alone does not establish handset identity.
4. If the owner approves a backup, back up a non-sensitive partition and record its size and SHA-256. Do not back up device-unique partitions to shared storage.

## Fastboot FlashPlan review

1. Use a known-good, independently sourced `.img` for `mido`; select a destination partition that matches the image. Recovery ZIP/TGZ packages are not accepted by this workflow.
2. In **Flash**, select the discovered device and image, then prepare a dry-run plan. Confirm the codename, serial, target partition, image size, partition bound, and SHA-256.
3. Stop if the image is not specifically intended for this device and partition, if the bootloader is not reported unlocked, or if any bound/hash looks wrong. Cancel the review to leave the phone unchanged.
4. Writing is a separate owner action in the UI: the exact serial must be typed and the write button clicked. The assistant will not click it or initiate a physical write. Only continue when the owner explicitly authorizes that specific plan.

## Record results

Record OS/app build, `mido` variant and region, host OS, Platform-Tools/qdl-rs versions, detected identity, operation, result, and sanitized logs. Never publish the serial, IMEI, account details, programmer payload, or device-unique partition contents. Any mismatch or unexpected reset ends the session; do not retry writes blindly.
