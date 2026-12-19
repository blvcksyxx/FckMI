# Device identity metadata

`index.json` is a curated compatibility metadata snapshot. The scheduled
`Refresh device identity metadata` workflow reads the Xiaomi English model index
from [KHwang9883/MobileModels](https://github.com/KHwang9883/MobileModels/blob/master/brands/xiaomi_en.md)
and proposes additive model-number updates in a pull request. That upstream
project is licensed CC BY-NC-SA 4.0; derived identity compilations need review
for attribution and license compatibility before redistribution. The updater
does not copy upstream prose, infer Qualcomm SoCs, add devices, select ROMs, or
grant permissions. Human review is required to merge its proposal.

The catalog is not exhaustive. A model record is not a verified firmware or
flash-compatibility claim. Unknown values remain `unknown`; dangerous writes
remain disabled unless a trusted bundled profile explicitly grants the exact
operation and partition after device-specific validation.
