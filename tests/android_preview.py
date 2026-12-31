"""Exercise the Android side panel input protocol without a device or SDK."""
from pathlib import Path
import base64
import runpy
import unittest

preview = runpy.run_path(str(Path(__file__).resolve().parents[1] / "Resources/android_preview.py"))
gesture = preview["gesture"]


class Preview(unittest.TestCase):
    def test_require_offline_before_install(self):
        def ready(*values):
            replies = iter(values)
            return preview["offline"](lambda *args: next(replies))
        self.assertTrue(ready(b"0", b"1", b"  Active default network: none"))
        self.assertFalse(ready(b"0", b"1", b"Active default network: 100"))
        self.assertFalse(ready(b"0", b"1", b""))
        self.assertFalse(ready(b"1"))
        self.assertFalse(ready(b"0", b"0"))

    def test_scaled_coordinates(self):
        self.assertEqual(gesture("tap 0 0"), ["input", "tap", "0", "0"])
        self.assertEqual(gesture("swipe 1 1 0 0 340"), ["input", "swipe", "719", "1439", "0", "0", "340"])
        self.assertEqual(gesture("key 53"), ["input", "keyevent", "4"])

    def test_commands_are_not_shell_text(self):
        for action in ["text !", "tap invalid 0", "tap 1.5 0", "tap nan 0", "swipe 1 0 1 1 30000", "shell id", "key 12345"]:
            self.assertIsNone(gesture(action))
        for payload in [b"; exit", b"$HOME", b"a\nb", b"$(id)", b"a" * 33]:
            self.assertIsNone(gesture("text " + base64.b64encode(payload).decode()))


if __name__ == "__main__":
    unittest.main()
