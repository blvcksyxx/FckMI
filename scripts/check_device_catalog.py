#!/usr/bin/env python3
"""Validate the curated device catalog and optionally check cited URLs."""

import argparse
import json
import re
import sys
import time
from pathlib import Path
from urllib.error import HTTPError, URLError
from urllib.request import Request, urlopen

ROOT = Path(__file__).resolve().parents[1]
INDEX = ROOT / "catalog/devices/index.json"
SCHEMA = ROOT / "catalog/schemas/device.schema.json"
COPIES = (ROOT / "apps/desktop/src/data/devices.json", ROOT / "website/devices.json")
OPERATIONS = {
    "fastboot.discover",
    "fastboot.read_identity",
    "fastboot.read_partition_sizes",
    "fastboot.read_unlock_state",
    "fastboot.flash",
    "fastboot.flash_rom",
    "fastboot.fastbootd_flash",
    "fastboot.erase",
    "fastboot.wipe_data",
    "fastboot.set_active",
    "fastboot.reboot",
    "edl.enumerate",
    "edl.read_gpt",
    "edl.backup",
    "edl.review_flash_plan",
    "edl.flash",
    "edl.restore",
}
WRITE_OPERATIONS = {
    "fastboot.flash",
    "fastboot.flash_rom",
    "fastboot.fastbootd_flash",
    "fastboot.erase",
    "fastboot.wipe_data",
    "fastboot.set_active",
    "edl.flash",
    "edl.restore",
}


def validate_catalog():
    schema = json.loads(SCHEMA.read_text())
    data = json.loads(INDEX.read_text())
    errors = []
    if schema.get("$schema") != "https://json-schema.org/draft/2020-12/schema":
        errors.append("device schema draft is missing or unsupported")
    if data.get("schema_version") != 1 or not data.get("devices"):
        errors.append("catalog version is invalid or catalog is empty")
    seen_codes = set()
    for row in data.get("devices", []):
        code = row.get("codename", "")
        identity = [code, *row.get("codename_aliases", [])]
        if not code or any(not item.replace("_", "").isalnum() for item in identity):
            errors.append(f"invalid codename or alias: {code!r}")
        for item in identity:
            normalized = item.casefold()
            if normalized in seen_codes:
                errors.append(f"duplicate codename or alias: {item}")
            seen_codes.add(normalized)
        if any(token in row.get("soc", "").casefold() for token in ("mediatek", "dimensity", "helio")):
            errors.append(f"MediaTek-only profile present: {code}")
        if row.get("storage") not in {"eMMC", "UFS", "unknown"}:
            errors.append(f"invalid storage value: {code}")
        if row.get("support_status") not in {"experimental", "software_verified", "hardware_tested"}:
            errors.append(f"invalid support status: {code}")
        operations = set(row.get("allowed_operations", []))
        if operations - OPERATIONS:
            errors.append(f"unknown allowed operation in {code}: {sorted(operations - OPERATIONS)}")
        if operations & WRITE_OPERATIONS and not row.get("allowed_partitions"):
            errors.append(f"write capability has no partition allowlist: {code}")
        if row.get("support_status") == "experimental" and operations & WRITE_OPERATIONS:
            errors.append(f"experimental profile has write capability: {code}")
        source = row.get("source", {})
        for field in ("model_identity", "soc_and_storage"):
            url = source.get(field, "")
            if not url.startswith("https://"):
                errors.append(f"{code}: {field} must use HTTPS")
        firmware_catalog = row.get("firmware_catalog", {})
        for category in ("official_roms", "custom_roms"):
            for rom in firmware_catalog.get(category, []):
                if not rom.get("name") or not rom.get("url", "").startswith("https://"):
                    errors.append(f"{code}: incomplete or non-HTTPS {category} record")
                checksum = rom.get("checksum")
                if checksum and not re.fullmatch(r"[a-fA-F0-9]{64}", checksum):
                    errors.append(f"{code}: invalid ROM SHA-256")
                if rom.get("source_kind") == "official LineageOS OTA API":
                    expected_source = f"https://download.lineageos.org/api/v2/devices/{code}/builds"
                    if rom.get("source_url") != expected_source or not checksum:
                        errors.append(f"{code}: official LineageOS entry lacks exact-codename source and SHA-256")
                if rom.get("source_kind") == "xiaomi_official_api":
                    if (rom.get("url") != "https://new.c.mi.com/global/miuidownload/index"
                            or rom.get("source_url") != "https://sgp-api.buy.mi.com/bbs/api/global/phone/getlinepackagelist"
                            or not rom.get("region")
                            or not re.fullmatch(r"[A-Za-z0-9._-]+", rom.get("version", ""))):
                        errors.append(f"{code}: Xiaomi official reference has invalid source, version, or region")
    for copy in COPIES:
        if json.loads(copy.read_text()) != data:
            errors.append(f"catalog copy differs from source: {copy.relative_to(ROOT)}")
    return data, errors


def verify_urls(data):
    urls = sorted({
        url
        for row in data["devices"]
        for url in [
            row["source"]["model_identity"],
            row["source"]["soc_and_storage"],
            *[
                item.get(key, "")
                for category in ("official_roms", "custom_roms")
                for item in row.get("firmware_catalog", {}).get(category, [])
                for key in ("url", "source_url")
            ],
        ]
        if url.startswith("https://")
    })
    failures = []
    for url in urls:
        request = Request(url, headers={"User-Agent": "FckMI-device-catalog-check/1.0"})
        try:
            with urlopen(request, timeout=20) as response:
                if response.status >= 400:
                    failures.append(f"HTTP {response.status}: {url}")
        except HTTPError as error:
            if error.code not in (403, 429, 500, 502, 503, 504):
                failures.append(f"HTTP {error.code}: {url}")
            else:
                print(f"WARN temporarily unavailable HTTP {error.code}: {url}")
        except (URLError, TimeoutError) as error:
            failures.append(f"unreachable ({error}): {url}")
        time.sleep(0.1)
    return failures, len(urls)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--check-urls", action="store_true", help="fetch each unique cited source")
    args = parser.parse_args()
    data, errors = validate_catalog()
    print(f"Validated {len(data.get('devices', []))} device profiles and synchronized copies")
    if args.check_urls:
        failures, count = verify_urls(data)
        print(f"Checked {count} unique source URLs")
        errors.extend(failures)
    for error in errors:
        print(f"ERROR {error}", file=sys.stderr)
    return 1 if errors else 0


if __name__ == "__main__":
    raise SystemExit(main())
