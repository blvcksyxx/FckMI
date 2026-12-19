# Community hardware testing protocol

This protocol records hardware evidence for FckMI without treating a device profile or a successful software test as proof of flashing support. The first physical reference device is the owner's Redmi Note 4 (`mido`). Other Qualcomm Redmi models must be tested independently by exact codename, region/SKU, storage type, and bootloader state.

## Safety rules

- Begin with read-only discovery. Never ask a tester to unlock, erase, change slots, write GPT, or flash a partition as part of discovery.
- EDL tests require a programmer the tester is authorized to use. Do not bypass Xiaomi/Qualcomm authorization, use leaked loaders, or recommend test points that defeat access controls.
- Any write test requires the device owner to approve the exact device serial, ROM digest, target partitions, sizes, data-loss effects, rollback/AVB findings, and recovery path immediately before execution.
- Stop if the reported codename, region, slot scheme, partition size, AVB state, Anti-Rollback state, storage type, or image digest is unknown or contradictory. Never substitute a model-derived size.
- A failed write attempt is not a test case. Never deliberately test destructive failure modes on a device without a verified recovery path and a separate owner approval.

## Evidence stages

| Stage | Checks | Classification impact |
| --- | --- | --- |
| A. Discovery | USB identity, exact Fastboot product, serial redacted in public reports, reboot/disconnect/reconnect behavior | Software detection evidence only |
| B. Read-only facts | Bootloader unlock response, region, slot count/current slot, Fastbootd, partition sizes/types, AVB/secure facts, Anti-Rollback value | Can confirm only the individual facts with raw redacted command output |
| C. Non-writing workflows | FlashPlan parsing, preflight blockers, backup listing, restore-plan validation without executing it | Software workflow evidence only |
| D. Recovery readiness | Authorized service/recovery route, independent backup, owner confirms data-loss and recovery plan | Required before any write test |
| E. Approved write test | Exact ROM/archive digest, exact plan and partition map, serial rechecked, owner approval recorded, post-write boot and integrity checks | Hardware confirmation only for this exact device variant and tested operation |

Stages A-C do not establish that a model is safe to flash. Stage E does not automatically generalize to regional or memory variants.

## Required test record

- FckMI version, package/build ID, operating system, backend versions
- Redmi marketing name, codename, exact model/SKU, region, RAM/storage variant, eMMC/UFS
- Fastboot and recovery versions; bootloader state; whether the device was already modified
- Raw read-only facts with serial, IMEI, and personal paths removed
- ROM name, region, source, signed-catalog version, archive SHA-256, and AVB/rollback evidence
- Reviewed FlashPlan JSON, live partition sizes/types, operation result, and post-boot checks
- Explicit owner confirmation reference for every physical write
- Tester, date, outcome, logs, and any recovery actions

Do not publish personal identifiers, authorization tokens, programmer files, or private catalog-signing material. Reports with incomplete or contradictory evidence remain experimental and must not grant write permissions.

## Current reference device

`mido` has owner-confirmed Fastboot detection and unlocked state. EDL 9008 detection was observed, but no authorized programmer was available; GPT reading, backup, and EDL writes have not been performed. No ROM write has been performed. These facts do not qualify `mido` as hardware-confirmed for flashing.
