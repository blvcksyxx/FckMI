import unittest

from scripts.sync_lineage_catalog import latest_signed_zip, sync


def build(codename="garnet", url="https://mirrorbits.lineageos.org/full/garnet/latest.zip", digest="a" * 64):
    return [{
        "version": "24.0",
        "date": "2026-12-16",
        "files": [{
            "filename": f"lineage-24.0-20261216-nightly-{codename}-signed.zip",
            "url": url,
            "sha256": digest,
            "size": 123456,
            "datetime": 1797391323,
            "date": "2026-12-16",
            "type": "nightly",
        }],
    }]


class LineageCatalogTests(unittest.TestCase):
    def test_accepts_latest_signed_exact_codename_build_with_digest(self):
        result = latest_signed_zip("garnet", build())
        self.assertEqual(result["checksum"], "a" * 64)
        self.assertIn("garnet", result["name"])

    def test_rejects_foreign_host_unsigned_and_invalid_digest(self):
        self.assertIsNone(latest_signed_zip("garnet", build(url="https://example.com/build.zip")))
        self.assertIsNone(latest_signed_zip("garnet", build(digest="not-a-hash")))
        unsigned = build()
        unsigned[0]["files"][0]["filename"] = "lineage-garnet.zip"
        self.assertIsNone(latest_signed_zip("garnet", unsigned))

    def test_sync_preserves_manual_metadata_and_does_not_infer_other_codenames(self):
        data = {"devices": [{
            "codename": "garnet",
            "firmware_catalog": {"custom_roms": [{"name": "Community ROM", "source_kind": "community"}]},
        }, {
            "codename": "mido",
            "firmware_catalog": {"custom_roms": []},
        }]}
        added = sync(data, fetcher=lambda code: build() if code == "garnet" else [], delay_seconds=0)
        self.assertEqual(added, ["garnet"])
        self.assertEqual(len(data["devices"][0]["firmware_catalog"]["custom_roms"]), 2)
        self.assertEqual(data["devices"][1]["firmware_catalog"]["custom_roms"], [])


if __name__ == "__main__":
    unittest.main()
