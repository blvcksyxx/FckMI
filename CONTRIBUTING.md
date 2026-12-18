# Contributing

Contributions should use English for source, comments, commits, and primary documentation. Keep device support evidence-specific: include the exact codename, variant, source URLs, tested operation, and whether testing used hardware or mocks. Do not add undocumented claims from SoC or USB IDs alone.

Never add leaked or unlicensed loaders, account/FRP/EDL authorization bypasses, or direct execution of imported BAT/SH scripts. Flash writes must use validated plans and separate owner confirmation. Hardware write tests are never part of CI.

Before submitting, run `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, and `npm run check` / `npm run build` in `apps/desktop`.
