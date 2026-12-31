"""Exercise the real --yes path, replacing only the final Ruby transport."""
import importlib.util
import io
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch
import zipfile

spec = importlib.util.spec_from_file_location("refs", Path(__file__).resolve().parents[1] / "ref-process.py")
refs = importlib.util.module_from_spec(spec)
spec.loader.exec_module(refs)


class Intake(unittest.TestCase):
    def send(self, files, archive=False):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            if archive:
                with zipfile.ZipFile(root / "kit.zip", "w") as z:
                    for name, value in files.items():
                        z.writestr(name, value)
            else:
                for name, value in files.items():
                    (root / name).write_bytes(value)
            argv = ["ref-process.py", "agent", "Agent", "review", "--automatic", "--yes"]
            for path in sorted(root.iterdir()):
                argv.extend(["--ref", str(path)])
            with patch.object(sys, "argv", argv), patch.object(refs.subprocess, "run") as run, patch.object(sys, "stdout", io.StringIO()):
                run.return_value.returncode = 0
                with self.assertRaises(SystemExit) as done:
                    refs.main()
                self.assertEqual(done.exception.code, 0)
                run.assert_called_once()
                return json.loads(run.call_args.kwargs["input"].split(b"\n", 1)[1])

    def test_crc_failure_preserves_other_entries(self):
        archive = io.BytesIO()
        with zipfile.ZipFile(archive, "w", compression=zipfile.ZIP_STORED) as z:
            z.writestr("before.py", b"print(1)")
            z.writestr("broken.txt", b"bad-CRC")
            z.writestr("after.csv", b"x,y")
        damaged = archive.getvalue().replace(b"bad-CRC", b"bad-crc", 1)
        packet = self.send({"kit.zip": damaged})
        self.assertEqual(packet["omitted"], 1)
        self.assertIn("broken.txt", packet["attachment_notes"][0])
        self.assertEqual([(i["id"], i["text"]) for i in packet["items"]],
                         [("R1", "print(1)"), ("R2", "x,y")])

    def test_broken_optional_image_keeps_document_text_and_next_image(self):
        from PIL import Image
        archive, png = io.BytesIO(), io.BytesIO()
        Image.new("RGB", (4, 4), "blue").save(png, "PNG")
        with zipfile.ZipFile(archive, "w") as z:
            z.writestr("word/document.xml", "<document><p><t>keep this paragraph</t></p></document>")
            z.writestr("word/media/image1.png", b"not an image")
            z.writestr("word/media/image2.png", png.getvalue())
        packet = self.send({"part.docx":archive.getvalue(), "z.txt":b"tail"})
        self.assertEqual(packet["omitted"], 1)
        self.assertIn("keep this paragraph", packet["items"][0]["text"])
        self.assertIn("손상", packet["attachment_notes"][0])
        self.assertEqual(packet["images"][0]["source"], "R1 word/media/image2.png")
        self.assertEqual(packet["items"][1]["id"], "R2")

    def test_package(self):
        data = {f"m/{i}/__init__.py": b"" for i in range(5)}
        data["m/main.py"] = b"print(42)"
        packet = self.send(data, True)
        self.assertEqual(packet["omitted"], 5)
        self.assertIn("__init__.py", packet["attachment_notes"][0])
        self.assertEqual(packet["items"][0]["text"], "print(42)")

    def test_partial(self):
        for archive in (True, False):
            packet = self.send({"empty.txt": b"", "binary.bin": b"\0", "bad.png": b"bad",
                                "code.swift": b"let x = 1", "input.csv": b"a,b\n1,2"}, archive)
            self.assertEqual(packet["omitted"], 3)
            self.assertEqual([i["id"] for i in packet["items"]], ["R1", "R2"])
            self.assertEqual(len(packet["attachment_notes"]), 3)

    def test_corruption(self):
        png = io.BytesIO()
        refs.Image.new("RGB", (256, 256), "blue").save(png, format="PNG")
        packet = self.send({"a.png": png.getvalue()[:60], "b.pdf": b"%PDF-1.6",
                            "c.ipynb": b'{"cells":[null]}', "d.zip": b"bad", "g.xls": b"broken", "h.ppt": b"invalid",
                            "e.md": b"kept", "f.png": png.getvalue()})
        self.assertEqual(packet["omitted"], 6)
        self.assertEqual([i["id"] for i in packet["items"]], ["R1", "R2"])
        self.assertEqual(packet["images"][0]["source"], "R2 image")

    def test_legacy_and_spreadsheet(self):
        book = io.BytesIO()
        with zipfile.ZipFile(book, "w") as z:
            z.writestr("xl/workbook.xml", b"<broken>")
        packet = refs.Packet()
        try:
            with patch.object(refs.subprocess, "run", side_effect=refs.subprocess.TimeoutExpired("textutil", 20)):
                packet.add("broken.rtf", b"bad")
                packet.add("broken.doc", b"bad")
            packet.add("bad.xlsx", book.getvalue())
            packet.add("good.txt", b"ok")
            self.assertEqual(len(packet.skip), 3)
            self.assertEqual(packet.items[0]["id"], "R1")
        finally:
            packet.spool.cleanup()

    def test_finder_and_caches(self):
        packet = self.send({"__MACOSX/._file": b"meta", "src/.DS_Store": b"meta",
                            "src/__pycache__/module.pyc": b"cache", "build/x": b"x",
                            "a\u202eb.py": b"", "lib.py": b"print(1)"}, True)
        self.assertEqual(packet["omitted"], 5)
        self.assertNotIn("\u202e", str(packet["attachment_notes"]))
        self.assertEqual(len(packet["items"]), 1)

    def test_no_usable_content(self):
        with self.assertRaisesRegex(ValueError, "empty.txt"):
            self.send({"empty.txt": b""})

    def test_protected(self):
        for name in (".env", "../outside", "id_rsa", "build/.env", "__MACOSX/../bad"):
            with self.assertRaisesRegex(ValueError, "첨부 확인"):
                self.send({name: b"", "ok.md": b"hello"}, True)
        with self.assertRaisesRegex(ValueError, "민감정보"):
            self.send({"code.py": b"password = 'example123'", "ok.md": b"hello"})


if __name__ == "__main__":
    unittest.main()
