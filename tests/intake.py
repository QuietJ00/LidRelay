"""Exercise the real --yes path, replacing only the final Ruby transport."""
import importlib.util
import io
import json
from pathlib import Path
import subprocess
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

    def test_book_pages_are_read(self):
        page = ('<?xml version="1.0"?><!DOCTYPE html><html xmlns="http://www.w3.org/1999/xhtml"><head><title>T</title>'
                '<style>p{}</style></head><body><h1>첫&nbsp;장</h1><p>본문 &amp; 내용</p><script>no()</script></body></html>')
        for ext in ("xhtml", "html"):
            if ext == "html":
                page = page.replace("</head>", "")
            book = io.BytesIO()
            with zipfile.ZipFile(book, "w") as z:
                z.writestr("mimetype", "application/epub+zip")
                z.writestr("OEBPS/ch1." + ext, page)
            packet = self.send({"book.epub": book.getvalue(), "z.txt": b"tail"})
            self.assertEqual(packet["items"][0]["text"], f"[OEBPS/ch1.{ext}]\n첫 장\n본문 & 내용")
            self.assertEqual(packet["omitted"], 0)

    def test_comments_smart_art_and_chart_data_are_read(self):
        import openpyxl
        from openpyxl.chart import BarChart, Reference
        from openpyxl.comments import Comment
        book, out = openpyxl.Workbook(), io.BytesIO()
        sheet = book.active
        for row in (["지역", "매출"], ["서울", 7]):
            sheet.append(row)
        sheet["B2"].comment = Comment("다시 확인", "검토자")
        chart = BarChart()
        chart.title = "차트 제목"
        chart.add_data(Reference(sheet, min_col=2, min_row=1, max_row=2), titles_from_data=True)
        sheet.add_chart(chart)
        book.save(out)
        text = self.send({"a.xlsx": out.getvalue()})["items"][0]["text"]
        self.assertIn("B2: ", text)
        self.assertIn("다시 확인", text)
        self.assertIn("차트 제목", text)

        out = io.BytesIO()
        with zipfile.ZipFile(out, "w") as z:
            z.writestr("word/document.xml", "<document><p><t>본문</t></p></document>")
            z.writestr("word/comments.xml", '<w:comments xmlns:w="u"><w:comment><w:p><w:r><w:t>표현을 </w:t></w:r><w:r><w:t>바꿔 주세요</w:t></w:r></w:p></w:comment></w:comments>')
            z.writestr("word/diagrams/data1.xml", '<d:m xmlns:d="u" xmlns:a="v"><a:p><a:r><a:t>기획 단계</a:t></a:r></a:p></d:m>')
            z.writestr("word/charts/chart1.xml", '<c:m xmlns:c="u">' + '<c:v>1</c:v>'*2000 + '<c:v>tail-value</c:v></c:m>')
        text = self.send({"b.docx": out.getvalue()})["items"][0]["text"]
        for part in ("본문", "표현을 바꿔 주세요", "기획 단계", "tail-value"):
            self.assertIn(part, text)

    def test_notes_and_comments_of_a_presentation_reach_the_reader(self):
        def send(note):
            sent = []

            def run(command, **options):
                if "extract" in command:
                    found = dict(slide_runs={"1": "본문"}, slide_source="a" * 64)
                    return subprocess.CompletedProcess(command, 0, json.dumps(found).encode())
                sent.append(options["input"])
                return subprocess.CompletedProcess(command, 0)

            with tempfile.TemporaryDirectory() as folder:
                deck = Path(folder).resolve() / "deck.pptx"
                with zipfile.ZipFile(deck, "w") as z:
                    z.writestr("ppt/slides/slide1.xml", "<sld/>")
                    z.writestr("ppt/slides/_rels/slide1.xml.rels", '<r><x Type="u/notesSlide" Target="../notesSlides/notesSlide1.xml"/></r>')
                    z.writestr("ppt/notesSlides/notesSlide1.xml", f"<n><sp><ph type='body'/><p><t>{note}</t></p></sp></n>")
                    z.writestr("ppt/comments/comment1.xml", '<c:l xmlns:c="u"><c:cm><c:text>제목을 줄여 주세요</c:text></c:cm></c:l>')
                command = ["ref-process.py", "agent", "Agent", "수정", "--automatic", "--yes", "--ref", str(deck)]
                with patch.object(sys, "argv", command), patch.object(refs.subprocess, "run", run), patch.object(sys, "stdout", io.StringIO()):
                    try:
                        refs.main()
                    except SystemExit as end:
                        self.assertFalse(end.code)
            return json.loads(sent[-1].split(b"\n", 1)[1])["items"][0]["text"]

        text = send("발표자 메모")
        for part in ("본문", "발표자 메모", "제목을 줄여 주세요"):
            self.assertIn(part, text)
        with self.assertRaisesRegex(ValueError, "민감정보"):
            send("sk-proj-" + "A1b2C3d4" * 4)

    def test_formula_results_reach_the_reader(self):
        from openpyxl import Workbook
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp).resolve() / "a.xlsx"
            book = Workbook()
            book.active.append([2, 3, "=A1*B1", "글"])
            book.save(path)
            self.assertIn("C1=A1*B1 | D1=글", self.send({"a.xlsx": path.read_bytes()})["items"][0]["text"])
            script = Path(__file__).resolve().parents[1] / "sheet_formulas.py"
            refs.subprocess.run([sys.executable, "-I", "-B", script, path], check=True, capture_output=True)
            self.assertIn("A1=2 | B1=3 | C1=A1*B1 → 6 | D1=글", self.send({"a.xlsx": path.read_bytes()})["items"][0]["text"])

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
