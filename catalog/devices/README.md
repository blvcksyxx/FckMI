# Device identity metadata

`index.json` is a curated compatibility metadata snapshot. The scheduled
`Refresh official Xiaomi ROM references` workflow reads the official Xiaomi ROM
portal API and proposes exact codename/region references in a pull request.
It stores only the official portal link and package version, never the signed,
time-limited direct download URL. It does not infer sales model numbers, SoCs,
partition layouts, flash compatibility, or permissions.

Legacy `marketing_names`, `model_numbers`, and regional identity values in the
current snapshot were previously collected from the MobileModels Xiaomi index,
which is licensed CC BY-NC-SA 4.0. The scheduled updater no longer reads that
source. Those legacy fields still need independent, source-by-source
replacement before the entire historical identity database can be described as
license-cleared. Do not treat those fields as verified hardware or sales-SKU
facts.

The weekly `Refresh official ROM references` workflow queries the official
LineageOS builds API using each exact catalog codename. It proposes the most
recent signed ZIP only when the upstream response provides a matching codename,
an official LineageOS mirror URL, and a SHA-256 digest. Empty results remain
empty; community ROM indexes and other models with a similar chipset are never
substituted. These links are references only and do not certify regional
compatibility or a successful installation.

The catalog is not exhaustive. A model record is not a verified firmware or
flash-compatibility claim. Unknown values remain `unknown`; dangerous writes
remain disabled unless a trusted bundled profile explicitly grants the exact
operation and partition after device-specific validation.
