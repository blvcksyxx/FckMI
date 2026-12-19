#!/usr/bin/env python3
"""Refresh official Xiaomi ROM portal references without storing expiring URLs."""

import json
import re
import sys
from pathlib import Path
from urllib.parse import urlparse
from urllib.request import Request, urlopen

ROOT = Path(__file__).resolve().parents[1]
INDEX = ROOT / "catalog/devices/index.json"
COPIES = (ROOT / "apps/desktop/src/data/devices.json", ROOT / "website/devices.json")
API_URL = "https://sgp-api.buy.mi.com/bbs/api/global/phone/getlinepackagelist"
PORTAL_URL = "https://new.c.mi.com/global/miuidownload/index"
GENERATED_KIND = "xiaomi_official_api"
MAX_RESPONSE_BYTES = 16 * 1024 * 1024


def fetch_feed():
    request = Request(API_URL, headers={"User-Agent": "FckMI-official-ROM-catalog/1.0"})
    with urlopen(request, timeout=30) as response:
        if response.status != 200:
            raise ValueError(f"Xiaomi ROM endpoint returned HTTP {response.status}")
        raw = response.read(MAX_RESPONSE_BYTES + 1)
    if len(raw) > MAX_RESPONSE_BYTES:
        raise ValueError("Xiaomi ROM response exceeded the 16 MiB safety limit")
    return json.loads(raw.decode("utf-8"))


def normalize_records(feed, known_codenames):
    if not isinstance(feed, dict) or feed.get("code") != 0 or not isinstance(feed.get("data"), list):
        raise ValueError("Xiaomi ROM response has an unexpected schema")
    records = {}
    for item in feed["data"]:
        if not isinstance(item, dict):
            continue
        key = item.get("key")
        name = item.get("package_name")
        download = item.get("package_url")
        if not isinstance(key, str) or not isinstance(name, str) or not isinstance(download, str):
            continue
        # The product codename is the leading component of Xiaomi's portal key.
        codename = key.split("_", 1)[0].lower()
        if codename not in known_codenames:
            continue
        if "fastboot file download" not in name.casefold() or "latest" not in name.casefold():
            continue
        parts = key.split("_")
        if len(parts) < 3:
            continue
        region = parts[-2].lower()
        parsed = urlparse(download)
        if parsed.scheme != "https" or parsed.hostname not in {"ultimateota.d.miui.com", "cdnorg.d.miui.com"}:
            continue
        version = parsed.path.strip("/").split("/")[0]
        if not version or not re.fullmatch(r"[A-Za-z0-9._-]+", version):
            continue
        record = {
            "name": name.strip().lstrip("★").strip(),
            "url": PORTAL_URL,
            "source_url": API_URL,
            "source_kind": GENERATED_KIND,
            "version": version,
            "region": region,
        }
        rank = item.get("display_order")
        rank = rank if isinstance(rank, int) else 0
        current = records.setdefault(codename, {}).get(region)
        if current is None or rank >= current["rank"]:
            record["rank"] = rank
            records[codename][region] = record
    return {
        codename: {region: {key: value for key, value in record.items() if key != "rank"}
                   for region, record in variants.items()}
        for codename, variants in records.items()
    }


def update(data, feed):
    devices = data.get("devices")
    if not isinstance(devices, list) or not devices:
        raise ValueError("device catalog has no profiles")
    records = normalize_records(feed, {row["codename"].lower() for row in devices})
    changed = []
    for profile in devices:
        catalog = profile.setdefault("firmware_catalog", {}).setdefault("official_roms", [])
        manual = [item for item in catalog if item.get("source_kind") != GENERATED_KIND]
        generated = [records[profile["codename"].lower()][region]
                     for region in sorted(records.get(profile["codename"].lower(), {}))]
        new_catalog = manual + generated
        if catalog != new_catalog:
            profile["firmware_catalog"]["official_roms"] = new_catalog
            changed.append(profile["codename"])
    return changed


def main():
    try:
        data = json.loads(INDEX.read_text(encoding="utf-8"))
        changed = update(data, fetch_feed())
        encoded = json.dumps(data, ensure_ascii=False, indent=2) + "\n"
        INDEX.write_text(encoded, encoding="utf-8")
        for path in COPIES:
            path.write_text(encoded, encoding="utf-8")
        print(f"Updated official Xiaomi ROM references for {len(changed)} profiles")
    except Exception as error:
        print(f"ERROR Xiaomi official catalog sync failed: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
