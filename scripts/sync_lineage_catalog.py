#!/usr/bin/env python3
"""Refresh official LineageOS download references for exact known codenames."""

import json
import re
import sys
import time
from pathlib import Path
from urllib.error import HTTPError, URLError
from urllib.request import Request, urlopen

ROOT = Path(__file__).resolve().parents[1]
INDEX = ROOT / "catalog/devices/index.json"
COPIES = (ROOT / "apps/desktop/src/data/devices.json", ROOT / "website/devices.json")
API = "https://download.lineageos.org/api/v2/devices/{}/builds"
MAX_RESPONSE = 4 * 1024 * 1024
GENERATED_SOURCE = "official LineageOS OTA API"


def fetch_builds(codename):
    if not re.fullmatch(r"[A-Za-z0-9_]+", codename):
        raise ValueError(f"unsafe codename {codename!r}")
    request = Request(API.format(codename), headers={"User-Agent": "FckMI-ROM-catalog-sync/1.0"})
    try:
        with urlopen(request, timeout=20) as response:
            body = response.read(MAX_RESPONSE + 1)
    except HTTPError as error:
        # LineageOS uses an empty list for unsupported/discontinued devices;
        # HTTP errors indicate a broken source request and must fail closed.
        raise RuntimeError(f"LineageOS API HTTP {error.code} for {codename}") from error
    except URLError as error:
        raise RuntimeError(f"LineageOS API unavailable for {codename}: {error}") from error
    if len(body) > MAX_RESPONSE:
        raise ValueError(f"LineageOS API response for {codename} exceeded 4 MiB")
    payload = json.loads(body)
    if not isinstance(payload, list):
        raise ValueError(f"LineageOS API response for {codename} was not a build list")
    return payload


def latest_signed_zip(codename, builds):
    candidates = []
    for build in builds:
        if not isinstance(build, dict) or not isinstance(build.get("files"), list):
            raise ValueError(f"invalid build record for {codename}")
        for item in build["files"]:
            filename = item.get("filename", "")
            url = item.get("url", "")
            digest = item.get("sha256", "")
            if (
                re.search(
                    rf"-(?:nightly|weekly|experimental)-{re.escape(codename)}-signed\.zip$",
                    filename,
                    re.IGNORECASE,
                )
                and url.startswith("https://mirrorbits.lineageos.org/")
                and re.fullmatch(r"[a-fA-F0-9]{64}", digest)
                and isinstance(item.get("size"), int)
                and item["size"] > 0
                and item.get("type") in {"nightly", "weekly", "experimental"}
            ):
                candidates.append((int(item.get("datetime", 0)), build, item))
    if not candidates:
        return None
    _, build, item = max(candidates, key=lambda row: row[0])
    version = str(build.get("version", "unknown"))
    date = str(item.get("date") or build.get("date") or "unknown")
    return {
        "name": f"LineageOS {version} {item['type']} ({codename})",
        "url": item["url"],
        "source_url": API.format(codename),
        "source_kind": GENERATED_SOURCE,
        "version": f"{version} · {date}",
        "checksum": item["sha256"].lower(),
    }


def sync(data, fetcher=fetch_builds, delay_seconds=0.1):
    updated = []
    for profile in data["devices"]:
        codename = profile["codename"]
        builds = fetcher(codename)
        roms = profile.setdefault("firmware_catalog", {}).setdefault("custom_roms", [])
        # Preserve manually curated entries and replace only records generated
        # by this exact upstream source. An empty API result does not erase an
        # existing record during a transient upstream data regression.
        manual = [rom for rom in roms if rom.get("source_kind") != GENERATED_SOURCE]
        generated = latest_signed_zip(codename, builds)
        if generated:
            roms[:] = manual + [generated]
            profile["rom_metadata_status"] = (
                f"Official LineageOS package reference ({generated['version']}); "
                "physical compatibility and installation are unverified"
            )
            updated.append(codename)
        time.sleep(delay_seconds)
    return updated


def main():
    try:
        data = json.loads(INDEX.read_text(encoding="utf-8"))
        updated = sync(data)
        encoded = json.dumps(data, ensure_ascii=False, indent=2) + "\n"
        INDEX.write_text(encoded, encoding="utf-8")
        for path in COPIES:
            path.write_text(encoded, encoding="utf-8")
        print(f"Refreshed official LineageOS ROM references for {len(updated)} codenames: {', '.join(updated) or 'none'}")
    except Exception as error:
        print(f"ERROR LineageOS catalog sync failed: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
