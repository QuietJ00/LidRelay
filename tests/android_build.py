"""No network, Android installation or project execution required."""
from pathlib import Path
import runpy
import tempfile
import unittest
from unittest.mock import patch

android = runpy.run_path(str(Path(__file__).resolve().parents[1] / "runner/src/guard/android.py"))


class AndroidTests(unittest.TestCase):
    def test_repair_and_rollback(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            dest = root / "35"
            stage = root / "stage"
            dest.mkdir()
            stage.mkdir()
            (dest / "old").touch()
            with self.assertRaises(OSError):
                android["replace_sdk"](stage, dest)
            self.assertTrue((dest / "old").exists())
            (stage / "sdk").mkdir()
            (stage / "sdk/new").touch()
            android["replace_sdk"](stage, dest)
            self.assertTrue((dest / "new").exists())

    def test_checksum_before_unpack(self):
        def corrupt(argv, check):
            self.assertEqual(argv[0], "/usr/bin/curl")
            Path(argv[-2]).write_bytes(b"invalid")
        with tempfile.TemporaryDirectory() as tmp, patch("subprocess.run", corrupt):
            root = Path(tmp).resolve()
            with self.assertRaisesRegex(ValueError, "checksum"):
                android["install"](root, 35)
            self.assertFalse(list(root.iterdir()))

    def test_collection_rejects_symlinks_and_multiple_candidates(self):
        with tempfile.TemporaryDirectory() as tmp:
            stage = Path(tmp)
            work = stage / "work"
            dest = stage / "verified.apk"
            folder = work / "project/app/build/outputs/apk/debug"
            folder.mkdir(parents=True)
            first = folder / "app-debug.apk"
            first.write_bytes(b"one")
            other = folder / "other.apk"
            other.write_bytes(b"two")
            with self.assertRaises(ValueError):
                android["snapshot"](work, dest)
            other.unlink()
            first.unlink()
            first.symlink_to(__file__)
            with self.assertRaises(OSError):
                android["snapshot"](work, dest)
            first.unlink()
            first.write_bytes(b"copy")
            android["snapshot"](work, dest)
            self.assertEqual(dest.read_bytes(), b"copy")
            with self.assertRaises(FileExistsError):
                android["snapshot"](work, dest)
            folder.rename(stage / "outside")
            folder.symlink_to(stage / "outside")
            with self.assertRaises(OSError):
                android["snapshot"](work, stage / "other")


if __name__ == "__main__":
    unittest.main()
