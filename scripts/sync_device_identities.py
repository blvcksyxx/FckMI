#!/usr/bin/env python3
"""Safely refresh Redmi identity/model-number metadata from MobileModels.

This updater is deliberately additive: it does not create profiles, infer SoCs,
change operation grants, or remove identifiers. Its output should be reviewed as
a pull request before becoming part of a release.
"""

import json
import re
import sys
from pathlib import Path
from urllib.request import Request, urlopen

ROOT = Path(__file__).resolve().parents[1]
INDEX = ROOT / "catalog/devices/index.json"
COPIES = (ROOT / "apps/desktop/src/data/devices.json", ROOT / "website/devices.json")
SOURCE_URL = "https://raw.githubusercontent.com/KHwang9883/MobileModels/master/brands/xiaomi_en.md"
REGION_MARKERS = (
    "Global", "India", "China", "China Mobile", "China Unicom", "China Telecom",
    "Taiwan", "Brazil", "Japan", "Russia", "Europe", "South Korea", "Indonesia",
    "Mexico", "Turkey", "Latin America", "Saudi Arabia", "Hong Kong", "Pakistan",
)


def fetch_source():
    request = Request(SOURCE_URL, headers={"User-Agent": "FckMI-device-identity-sync/1.0"})
    with urlopen(request, timeout=30) as response:
        content = response.read(2_000_001)
    if len(content) > 2_000_000:
        raise ValueError("MobileModels source exceeded the 2 MB safety limit")
    return content.decode("utf-8")


def parse_blocks(markdown):
    blocks = []
    header = None
    body = []
    for line in markdown.splitlines():
        if re.match(r"^\s*(?:\*\*)?\[[^]]+\]", line):
            if header is not None:
                blocks.append((header, body))
            header, body = line, []
        elif header is not None:
            body.append(line)
    if header is not None:
        blocks.append((header, body))
    return blocks


def update(data, markdown):
    blocks = parse_blocks(markdown)
    changed = []
    for profile in data["devices"]:
        codename = profile["codename"]
        pattern = re.compile(r"\(`" + re.escape(codename) + r"`\)", re.IGNORECASE)
        matches = [(header, body) for header, body in blocks if pattern.search(header)]
        if not matches:
            # Some profiles are legacy/community aliases not listed in the
            # English index. They remain untouched rather than being guessed.
            continue
        identifiers = list(profile.get("model_numbers", []))
        seen = set(identifiers)
        regions = list(profile.get("regions", []))
        seen_regions = {region.casefold() for region in regions}
        for _, body in matches:
            for line in body:
                if not line.lstrip().startswith("`"):
                    continue
                prefix = line.split(":", 1)[0]
                for identifier in re.findall(r"`([A-Za-z0-9-]{5,16})`", prefix):
                    if identifier not in seen:
                        identifiers.append(identifier)
                        seen.add(identifier)
                description = line.split(":", 1)[-1]
                for region in REGION_MARKERS:
                    if region.casefold() in description.casefold() and region.casefold() not in seen_regions:
                        regions.append(region)
                        seen_regions.add(region.casefold())
        old = profile.get("model_numbers", [])
        new = identifiers
        if new != old:
            profile["model_numbers"] = new
            changed.append(codename)
        profile["regions"] = regions
    return changed


def main():
    try:
        data = json.loads(INDEX.read_text(encoding="utf-8"))
        changed = update(data, fetch_source())
        encoded = json.dumps(data, ensure_ascii=False, indent=2) + "\n"
        INDEX.write_text(encoded, encoding="utf-8")
        for path in COPIES:
            path.write_text(encoded, encoding="utf-8")
        print(f"Refreshed identity metadata for {len(changed)} profiles: {', '.join(changed) or 'no changes'}")
    except Exception as error:  # surfaced as a failed scheduled workflow
        print(f"ERROR device identity sync failed: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
