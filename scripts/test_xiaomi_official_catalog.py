import unittest

from scripts.sync_xiaomi_official_catalog import API_URL, GENERATED_KIND, PORTAL_URL, update


class XiaomiOfficialCatalogTests(unittest.TestCase):
    def test_stores_only_exact_codenames_and_never_persists_signed_download_urls(self):
        data = {"devices": [{"codename": "flute", "firmware_catalog": {"official_roms": []}}, {"codename": "mido", "firmware_catalog": {"official_roms": []}}]}
        feed = {"code": 0, "data": [
            {"key": "flute_global_global_F", "package_name": "★REDMI Pad 2 Pro Latest Global Stable Version Fastboot File Download", "package_url": "https://ultimateota.d.miui.com/OS3.0.304.0.WPWMIXM/flute_global_images_OS3.0.304.0.WPWMIXM.tgz?t=123&s=secret"},
            {"key": "flute_eea_global_eea_F", "package_name": "REDMI Pad 2 Pro Latest EEA Stable Version Fastboot File Download", "package_url": "https://ultimateota.d.miui.com/OS3.0.7.0.WPWEUXM/flute_eea_images.tgz?t=124&s=secret"},
            {"key": "flute_global_global_R", "package_name": "REDMI Pad 2 Pro Latest Global Recovery File Download", "package_url": "https://ultimateota.d.miui.com/V2/flute.zip?t=126&s=secret"},
            {"key": "flute_global_global_F", "package_name": "Bad host Latest Global Fastboot File Download", "package_url": "https://evil.example/OS3.0.1/flute.tgz"},
        ]}
        self.assertEqual(update(data, feed), ["flute"])
        records = data["devices"][0]["firmware_catalog"]["official_roms"]
        self.assertEqual(len(records), 2)
        self.assertEqual({entry["region"] for entry in records}, {"global", "eea"})
        self.assertTrue(all(entry["source_kind"] == GENERATED_KIND for entry in records))
        self.assertTrue(all(entry["url"] == PORTAL_URL and entry["source_url"] == API_URL for entry in records))
        self.assertTrue(all("?t=" not in entry["url"] for entry in records))

    def test_preserves_manual_records_and_removes_stale_generated_records(self):
        manual = {"name": "manual", "url": PORTAL_URL, "source_kind": "curated"}
        old = {"name": "old", "url": PORTAL_URL, "source_kind": GENERATED_KIND, "region": "global"}
        data = {"devices": [{"codename": "foo", "firmware_catalog": {"official_roms": [manual, old]}}]}
        self.assertEqual(update(data, {"code": 0, "data": []}), ["foo"])
        self.assertEqual(data["devices"][0]["firmware_catalog"]["official_roms"], [manual])


if __name__ == "__main__":
    unittest.main()
