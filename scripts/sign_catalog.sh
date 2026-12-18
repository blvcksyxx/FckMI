#!/usr/bin/env bash
set -euo pipefail

if [[ -z "${FCKMI_CATALOG_SIGNING_KEY:-}" || ! -f "$FCKMI_CATALOG_SIGNING_KEY" ]]; then
  echo "Set FCKMI_CATALOG_SIGNING_KEY to the maintainer's Ed25519 PEM key." >&2
  exit 2
fi

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
openssl pkeyutl -sign -rawin -inkey "$FCKMI_CATALOG_SIGNING_KEY" \
  -in "$root/catalog/firmware/index.json" -out "$root/catalog/firmware/index.sig.bin"
od -An -vtx1 "$root/catalog/firmware/index.sig.bin" | tr -d ' \n' > "$root/catalog/firmware/index.sig"
printf '\n' >> "$root/catalog/firmware/index.sig"
rm "$root/catalog/firmware/index.sig.bin"
