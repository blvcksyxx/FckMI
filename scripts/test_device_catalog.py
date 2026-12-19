import unittest

from scripts.sync_device_identities import parse_blocks, update


class DeviceIdentitySyncTests(unittest.TestCase):
    def test_only_exact_codename_blocks_add_model_numbers(self):
        data = {
            "devices": [
                {"codename": "mido", "model_numbers": ["old"]},
                {"codename": "ido", "model_numbers": []},
            ]
        }
        markdown = """# Devices
[`C6`] Redmi Note 4 (`mido`):
`2016100` `2016102`: Redmi Note 4 Global

[`A9`] Redmi 3 (`ido`):
`2015816`: Redmi 3 Global
"""
        self.assertEqual(update(data, markdown), ["mido", "ido"])
        self.assertEqual(data["devices"][0]["model_numbers"], ["old", "2016100", "2016102"])
        self.assertEqual(data["devices"][1]["model_numbers"], ["2015816"])

    def test_unknown_and_missing_codenames_are_not_inferred(self):
        blocks = parse_blocks("[`A`] Redmi (`moscow`):\n`M12345`: model\n")
        data = {"devices": [{"codename": "mosc", "model_numbers": []}]}
        self.assertEqual(update(data, "[`A`] Redmi (`moscow`):\n`M12345`: model\n"), [])
        self.assertEqual(blocks[0][1], ["`M12345`: model"])


if __name__ == "__main__":
    unittest.main()
