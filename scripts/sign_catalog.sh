#!/usr/bin/env bash
set -euo pipefail

if [[ -z "${FCKMI_CATALOG_SIGNING_KEY:-}" || ! -f "$FCKMI_CATALOG_SIGNING_KEY" ]]; then
  echo "Set FCKMI_CATALOG_SIGNING_KEY to the maintainer's Ed25519 PEM key." >&2
  exit 2
fi

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
tmp_pub="$(mktemp)"
tmp_sig="$(mktemp)"
tmp_pub_pem="$(mktemp)"
trap 'rm -f "$tmp_pub" "$tmp_sig" "$tmp_pub_pem"' EXIT

# Fail closed if a maintainer accidentally selects a replacement key. The
# application pins the raw Ed25519 public key in signing-key.pub.
openssl pkey -in "$FCKMI_CATALOG_SIGNING_KEY" -pubout -outform DER 2>/dev/null \
  | tail -c 32 | od -An -vtx1 | tr -d ' \n' > "$tmp_pub"
pinned="$(tr -d '[:space:]' < "$root/catalog/firmware/signing-key.pub" | tr '[:upper:]' '[:lower:]')"
derived="$(tr '[:upper:]' '[:lower:]' < "$tmp_pub")"
if [[ -z "$pinned" || "$derived" != "$pinned" ]]; then
  echo "Signing key does not match the pinned catalog public key." >&2
  exit 3
fi

openssl pkeyutl -sign -rawin -inkey "$FCKMI_CATALOG_SIGNING_KEY" \
  -in "$root/catalog/firmware/index.json" -out "$tmp_sig"
openssl pkey -in "$FCKMI_CATALOG_SIGNING_KEY" -pubout -out "$tmp_pub_pem" 2>/dev/null
openssl pkeyutl -verify -rawin -pubin -inkey "$tmp_pub_pem" \
  -in "$root/catalog/firmware/index.json" -sigfile "$tmp_sig" >/dev/null
od -An -vtx1 "$tmp_sig" | tr -d ' \n' > "$root/catalog/firmware/index.sig.tmp"
printf '\n' >> "$root/catalog/firmware/index.sig.tmp"
mv "$root/catalog/firmware/index.sig.tmp" "$root/catalog/firmware/index.sig"
