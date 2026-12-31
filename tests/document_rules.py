"""Regressions for generated documents. Run with doc-runtime Python on a Mac. No network."""
import datetime
import importlib.util
import json
import re
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from zipfile import ZipFile

from docx import Document
from docx.oxml.ns import qn
from openpyxl import Workbook, load_workbook
from PIL import Image
from pptx import Presentation
from pptx.chart.data import CategoryChartData
from pptx.dml.color import RGBColor
from pptx.enum.chart import XL_CHART_TYPE
from pptx.util import Pt
from pypdf import PdfReader

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
spec = importlib.util.spec_from_file_location("sheet_formulas", ROOT / "sheet_formulas.py")
sheet_formulas = importlib.util.module_from_spec(spec)
spec.loader.exec_module(sheet_formulas)
import platform_worker


class Documents(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.dir = Path(folder.name)

    def script(self, name, *args):
        return subprocess.run([sys.executable, "-I", "-B", str(ROOT / name), *map(str, args)],
                              cwd=self.dir, capture_output=True, text=True)

    def render(self, data, *formats, error=None):
        (self.dir / "input.json").write_text(json.dumps({"title": "검증 자료", **data}))
        result = self.script("doc-render.py", *formats)
        if error is None:
            self.assertEqual(result.returncode, 0, result.stderr)
        else:
            self.assertNotEqual(result.returncode, 0)
            self.assertIn(error, result.stderr)
        return result

    def sheet(self, rows, error=None, **extra):
        return self.render({"sheets": [{"name": "표", "rows": rows, **extra}]}, "xlsx", error=error)

    def test_pdf_keeps_units_and_symbols(self):
        text = "25℃, CO₂ 400 ppm, 84㎡, 10Ω, 5μm, 측정 ①"
        chart = {"kind": "bar", "title": "온도 (℃)", "labels": ["10Ω", "5㎡"], "values": [100 / 3, 5]}
        self.render({"sections": [{"heading": "단위", "paragraphs": [text], "visual": chart}]}, "pdf", "docx")
        found = "".join(p.extract_text() for p in PdfReader(self.dir / "document.pdf").pages)
        for symbol in "℃₂㎡Ωμ①":
            self.assertIn(symbol, found)

    def test_characters_that_cannot_be_shown_are_named(self):
        self.render({"sections": [{"heading": "x", "paragraphs": ["완료 \U0001f680"]}]}, "pdf", error="\U0001f680")

    def test_chart_numbers_are_short(self):
        spec = importlib.util.spec_from_file_location("document_figures", ROOT / "document_figures.py")
        figures = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(figures)
        cases = [(100 / 3, "33.33"), (12345678, "12345678"), (0.00012345, "0.000123"), (2.5, "2.5"), (-7.0, "-7")]
        for value, expected in cases:
            self.assertEqual(figures.number(value), expected)

    def test_word_uses_named_fonts_and_a4(self):
        self.render({"sections": [{"heading": "제목", "table": [["가"], ["나"]]}]}, "docx")
        doc = Document(self.dir / "document.docx")
        self.assertAlmostEqual(doc.sections[0].page_width.pt, 595.3, delta=1)
        fonts = doc.styles["Heading 1"].element.rPr.rFonts
        self.assertFalse([k for k in fonts.attrib if k.endswith("Theme")])
        self.assertEqual(fonts.get(qn("w:eastAsia")), "Apple SD Gothic Neo")

    def test_every_powerpoint_run_is_styled(self):
        self.render({"slides": [
            {"title": "아주 긴 제목이 두 줄로 나뉘는지 확인하는 표지", "bullets": ["설명"]},
            {"title": "비교", "bullets": ["결론"], "table": [["항목", "값"], ["A", "1"]]}]}, "pptx")
        count = 0
        with ZipFile(self.dir / "document.pptx") as package:
            from lxml import etree
            for n in (1, 2):
                tree = etree.fromstring(package.read(f"ppt/slides/slide{n}.xml"))
                for run in tree.iterfind(".//{*}r"):
                    style = run.find("{*}rPr")
                    self.assertTrue(int(style.get("sz")) >= 1400)
                    self.assertEqual([c.tag.split("}")[1] for c in style], ["solidFill", "latin", "ea"])
                    count += 1
        self.assertGreater(count, 5)

    def test_a_formula_kept_as_text_is_reported(self):
        done = self.sheet([["가", "합"], [1, "'=SUM(A2:A2)"], [2, "'=== 메모"]])
        rows = json.loads(done.stdout.split("calculated ", 1)[1].splitlines()[0])
        self.assertEqual(rows, [{"cell": "표!B2", "formula": "=SUM(A2:A2)", "shown_as_text": True}])

    def test_a_workbook_without_results_gets_them(self):
        path = self.dir / "made.xlsx"

        def make(*rows):
            book = Workbook()
            for row in rows:
                book.active.append(row)
            book.save(path)
            return path.read_bytes()

        make(["값", 20, 22], ["합", "=SUM(B1:C1)", '=IF(B2>40,"예","아니오")'])
        done = self.script("sheet_formulas.py", path)
        self.assertEqual((done.returncode, done.stdout), (0, "2\n"), done.stderr)
        self.assertEqual([c.value for c in load_workbook(path, data_only=True).active[2]], ["합", 42, "예"])
        self.assertEqual(load_workbook(path).active["B2"].value, "=SUM(B1:C1)")
        kept = path.read_bytes()
        # Finished, faulty and unknown formulas leave the file as it is.
        self.assertNotEqual(self.script("sheet_formulas.py", path).returncode, 0)
        self.assertEqual(path.read_bytes(), kept)
        for cell in ("=1/A2", "=A1+B1/A2", "=VLOOKUP(1,A1:B1,2)"):
            before = make([1, 2], [0, cell])
            self.assertNotEqual(self.script("sheet_formulas.py", path).returncode, 0, cell)
            self.assertEqual(path.read_bytes(), before)
        # Dates count as the day numbers that Excel uses, and stay dates in the file.
        make([datetime.date(2026, 1, 2), datetime.date(2026, 1, 31), "=B1-A1", "=A1+1"],
             ["가", 5, "=SUM(B2:B2)", '=IF(A1<B1,"앞","뒤")'])
        done = self.script("sheet_formulas.py", path)
        self.assertEqual((done.returncode, done.stdout), (0, "4\n"), done.stderr)
        sheet = load_workbook(path, data_only=True).active
        self.assertEqual([sheet[c].value for c in ("C1", "D1", "C2", "D2")], [29, 46025, 5, "앞"])
        self.assertEqual(sheet["A1"].value, datetime.datetime(2026, 1, 2))

    def test_formulas_are_calculated_and_stored(self):
        self.sheet([["품목", "수량", "단가", "금액", "비율"],
                    ["가", 3, 1000, "=B2*C2", "=D2/$D$4"], ["나", 2, 2500, "=B3*C3", "=D3/$D$4"],
                    ["합계", "=SUM(B2:B3)", None, "=SUM(D2:D3)", '=IF(D4>7000,"초과","정상")'],
                    ["예시", "=1+1", '=HYPERLINK("http://a.invalid")', "'=B2*C2", None]], formats={"E": "0.0%"})
        path = self.dir / "document.xlsx"
        values, source = load_workbook(path, data_only=True).active, load_workbook(path).active
        self.assertEqual([values[c].value for c in ("D2", "D3", "B4", "D4", "E4")], [3000, 5000, 5, 8000, "초과"])
        self.assertEqual((source["D4"].value, source["D4"].data_type), ("=SUM(D2:D3)", "f"))
        self.assertEqual((values["E2"].value, source["E2"].number_format), (.375, "0.0%"))
        for cell in ("B5", "C5", "D5"):
            self.assertEqual(source[cell].data_type, "s")
        self.assertEqual(source["D5"].value, "=B2*C2")
        self.assertEqual(json.loads(self.script("layout_check.py", "xlsx", "new").stdout)["errors"], [])

    def test_decimals_compare_like_excel(self):
        self.sheet([["가", "나", "합"], [0.1, 0.2, 0.3], ['=IF(SUM(A2:B2)=C2,"OK","NO")', "=A2+B2=C2", "=A2+B2>C2"]])
        row = load_workbook(self.dir / "document.xlsx", data_only=True).active[3]
        self.assertEqual([c.value for c in row], ["OK", True, False])

    def test_formulas_reach_other_sheets(self):
        self.render({"sheets": [{"name": "입력 값", "rows": [["수"], [4]]},
                                {"name": "요약", "rows": [["결과"], ["='입력 값'!A2*2"]]}]}, "xlsx")
        self.assertEqual(load_workbook(self.dir / "document.xlsx", data_only=True)["요약"]["A2"].value, 8)

    def test_bad_formulas_name_their_cell(self):
        for formula, error in [("=SUM(A2:A3)", "순환 참조"), ("=A2/B9", "#DIV/0!"), ("=A1+1", "#VALUE!"),
                               ("=VLOOKUP(A2,B2:C9,2)", "지원하지 않는 수식"), ("=없음!A1", "없는 시트"),
                               ("=AVERAGE(D1:D9)", "#DIV/0!"), ("=A2+", "지원하지 않는 수식")]:
            with self.subTest(formula):
                self.sheet([["값"], [5], [formula]], error=error)
                self.assertIn("표!A3", self.script("doc-render.py", "xlsx").stderr)

    def test_arithmetic_follows_excel(self):
        cases = [("=-A1^2", 4), ("=2*(A1+3)%", .1), ("=ROUND(2.5*A1,0)", 5), ("=ROUND(-A1/4,0)", -1),
                 ('=COUNTIF(A1:C1,">2")', 2), ('=SUMIF(A1:C1,">=3",A1:C1)', 7), ("=IFERROR(A1/0,-1)", -1),
                 ('=A1&"개"', "2개"), ("=MEDIAN(A1:C1)", 3), ("=AND(A1=2,B1<>C1)", True), ("=10-A1-B1", 5),
                 ("=COUNTA(A1:E1)", 4), ('=COUNTIF(A1:E1,"<>")', 4), ('=COUNTIF(A1:E1,"")', 1),
                 ('=COUNTIF(A1:E1,"<>x")', 4), ('=SUMIFS(A1:C1,A1:C1,"<>")', 9), ('=SUMIFS(A1:C1,A1:C1,">2",A1:C1,"<4")', 3), ('=COUNTIFS(A1:C1,">2")', 2),
                 ('=AVERAGEIFS(A1:C1,A1:C1,">2")', 3.5), ('=SUMIFS(A1:C1,A1:C1,">9")', 0)]
        for formula, expected in cases:
            key = ("S", 2, 1)
            result = sheet_formulas.calculate({"S": [[2, 3, 4, "x", None], [formula]]}, {key: formula})
            self.assertAlmostEqual(result[key], expected, msg=formula) if type(expected) is float \
                else self.assertEqual(result[key], expected, formula)

    def test_whole_columns_and_rows(self):
        rows = [["지역", "금액", "비고"], ["북부", 10, None], ["남부", 5, "x"], ["북부", 7, None]]
        cases = [("=SUM(B:B)", 22), ("=SUM($B:$B)", 22), ("=sum(b:b)", 22), ("=AVERAGE(자료!B:B)", 22 / 3), ("=MAX(A:C)", 10),
                 ("=COUNT(B:B)", 3), ("=COUNTA(C:C)", 2), ('=SUMIF(A:A,"북부",B:B)', 17), ("=SUM(2:2)", 10), ("=SUM(2:3)", 15),
                 ('=SUMIFS(B:B,A:A,"북부",B:B,">8")', 10), ('=COUNTIFS(A:A,"북부",C:C,"")', 2), ("=SUM(B:B)/COUNT(B:B)*3", 22),
                 # Excel also counts the empty cells down to the end of the sheet.
                 ('=COUNTIF(C:C,"")', 1048574), ('=COUNTIF(A:A,"<>북부")', 1048574), ('=COUNTIFS(C:C,"",B:B,"")', 1048572)]
        for formula, expected in cases:
            self.assertTrue(sheet_formulas.looks_like_formula(formula.replace("자료!", "")), formula)
            # On another sheet that is longer than the data.
            sheets = {"자료": rows, "요약": [[""]] * 8 + [[formula]]}
            source = re.sub(r"(?<![\w!$:])(\$?[A-Za-z]:|\d:)", r"자료!\1", formula)
            result = sheet_formulas.calculate(sheets, {("요약", 9, 1): source})
            self.assertAlmostEqual(result["요약", 9, 1], expected, msg=source)
        for formula, reason in (("=SUM(A:A)", "순환"), ("=B:B+1", "범위"), ('=SUMIFS(B:B,A1:A4,"x")', "크기")):
            with self.assertRaisesRegex(ValueError, reason, msg=formula):
                sheet_formulas.calculate({"S": rows + [[formula]]}, {("S", 5, 1): formula})
        for text in ("=A:B", "=비율(A:B)", '=SUM("A:B")', "=10:30 회의"):
            self.assertFalse(sheet_formulas.looks_like_formula(text), text)
        self.sheet([["지역", "금액", "합계"], ["북부", 10, "=SUM(B:B)"], ["남부", 5, '=SUMIF(A:A,"남부",B:B)']])
        saved = load_workbook(self.dir / "document.xlsx", data_only=True).active
        self.assertEqual([saved["C2"].value, saved["C3"].value], [15, 5])
        self.assertEqual(load_workbook(self.dir / "document.xlsx").active["C2"].value, "=SUM(B:B)")

    def test_numbers_stored_as_text_and_wildcards_follow_excel(self):
        row = ["7", 7, "서울역", "서울*", "1,000", True]
        cases = [("=COUNTIF(A1:F1,7)", 2), ('=COUNTIF(A1:F1,"<>7")', 4), ('=COUNTIF(A1:F1,">6")', 1), ("=A1+1", 8),
                 ("=E1*2", 2000), ('=IFERROR(A1*1,"x")', 7), ('=IFERROR(C1*1,"x")', "x"), ('=SUM("3",4,TRUE)', 8),
                 ("=SUM(A1:F1)", 7), ('=COUNTIF(A1:F1,"서울*")', 2), ('=COUNTIF(A1:F1,"서울~*")', 1),
                 ('=COUNTIF(A1:F1,"???")', 2), ('=COUNTIF(A1:F1,"<>서울*")', 4), ('=COUNTIF(A1:F1,TRUE)', 1),
                 ('=COUNT("3","x",4)', 2)]
        for formula, expected in cases:
            result = sheet_formulas.calculate({"S": [row, [formula]]}, {("S", 2, 1): formula})
            self.assertEqual(result["S", 2, 1], expected, formula)

    def test_a_blank_row_separates_two_tables(self):
        self.sheet([["지역", "상태", "금액"], ["북부", "정상", 10], ["북부", "취소", 5], [], ["합계", '=SUMIFS(C2:C3,A2:A3,"북부",B2:B3,"정상")']])
        self.assertEqual(load_workbook(self.dir / "document.xlsx", data_only=True).active["B5"].value, 10)
        self.assertIn('"value": "10"', self.script("doc-render.py", "xlsx").stdout)
        self.sheet([[], ["값"]], error="row 1 in sheet")

    def test_conditions_need_equal_ranges(self):
        for formula in ('=SUMIFS(A1:C1,A1:B1,">2")', '=SUMIFS(A1:C1,A1:C1)', '=COUNTIFS(A1:C1)'):
            with self.assertRaises(ValueError, msg=formula):
                sheet_formulas.calculate({"S": [[2, 3, 4], [formula]]}, {("S", 2, 1): formula})

    def test_long_running_balance(self):
        rows = [["잔액"], [1]] + [[f"=A{n}+1"] for n in range(2, 2000)]
        self.sheet(rows)
        self.assertEqual(load_workbook(self.dir / "document.xlsx", data_only=True).active["A2000"].value, 1999)

    def test_long_chain_that_points_down(self):
        rows = [["잔액"]] + [[f"=A{n+1}+1"] for n in range(2, 2000)] + [[1]]
        self.sheet(rows)
        self.assertEqual(load_workbook(self.dir / "document.xlsx", data_only=True).active["A2"].value, 1999)
        loop = {("S", n, 1): f"=A{n % 1500 + 1}" for n in range(1, 1501)}
        with self.assertRaises(ValueError):
            sheet_formulas.calculate({"S": [[f] for f in loop.values()]}, loop)

    def test_divider_text_is_not_a_formula(self):
        for text in ["=== Q1 ===", "== A1 ==", "====B2"]:
            self.assertFalse(sheet_formulas.looks_like_formula(text), text)
        for text in ["=A1", "==A1", "=A1=B1"]:
            self.assertTrue(sheet_formulas.looks_like_formula(text), text)
        self.sheet([["구분"], ["=== Q1 ==="]])
        self.assertEqual(load_workbook(self.dir / "document.xlsx").active["A2"].value, "=== Q1 ===")

    def deck(self, text, width=140, left=20):
        deck = Presentation()
        slide = deck.slides.add_slide(deck.slide_layouts[6])
        for x, value in ((left, text), (deck.slide_width.pt - 40, "장식")):
            box = slide.shapes.add_textbox(Pt(x), Pt(20), Pt(width), Pt(40))
            box.text_frame.text = value
        deck.save(self.dir / "source.pptx")
        data = json.loads(self.script("ppt-edit.py", "extract", self.dir / "source.pptx").stdout)
        return data["slide_source"], next(k for k, v in data["slide_runs"].items() if v == text)

    def edit(self, digest, key, text):
        (self.dir / "input.json").write_text(json.dumps({"edits": {key: text}}))
        return self.script("ppt-edit.py", "render", self.dir / "source.pptx", digest)

    def test_original_offslide_shapes_do_not_block_an_edit(self):
        digest, key = self.deck("Q3 Revenue")
        self.assertEqual(self.edit(digest, key, "Q4 Revenue").returncode, 0)
        report = json.loads(self.script("layout_check.py", "pptx", "edit").stdout)
        self.assertEqual(report["errors"], [])

    def test_wide_korean_replacement_is_refused(self):
        digest, key = self.deck("Q3 Revenue")
        self.assertIn("Shorten replacement", self.edit(digest, key, "3분기매출총이익률증가").stderr)
        self.assertEqual(self.edit(digest, key, "3분기 매출").returncode, 0)

    def preview(self, build):
        deck = Presentation()
        build(deck.slides.add_slide(deck.slide_layouts[6]).shapes)
        deck.save(self.dir / "document.pptx")
        result = self.script("runner/src/pipeline/office_preview.py")
        self.assertEqual(result.returncode, 0, result.stderr)
        report = json.loads(result.stdout)
        self.assertEqual(report["failed"], [])
        return report, Image.open(self.dir / report["sheets"][0]["file"]).convert("RGB")

    def test_an_unusual_slide_does_not_hide_the_others(self):
        deck = Presentation()
        for _ in range(2):
            slide = deck.slides.add_slide(deck.slide_layouts[6])
        slide.background.fill.solid()
        slide.background.fill.fore_color.rgb = RGBColor(0, 0, 0)
        slide._element.find(".//" + qn("a:srgbClr")).set("val", "zzzzzz")
        deck.save(self.dir / "document.pptx")
        result = self.script("runner/src/pipeline/office_preview.py")
        self.assertEqual(result.returncode, 0, result.stderr)
        report = json.loads(result.stdout)
        self.assertEqual([report["failed"], report["sheets"][0]["slides"]], [[2], [1]])

    def test_slide_preview_shows_what_is_on_the_slide(self):
        def build(shapes):
            box = shapes.add_shape(1, Pt(0), Pt(0), Pt(360), Pt(270))
            box.fill.solid()
            box.fill.fore_color.rgb = RGBColor(0xF3, 0xF4, 0xF6)
            box.line.fill.background()
            shapes.add_textbox(Pt(400), Pt(20), Pt(300), Pt(40)).text_frame.text = "전년 대비 \u22125.2%"
        report, image = self.preview(build)
        self.assertEqual(report["notes"], [])
        self.assertEqual(image.getpixel((200, 300)), (0xF3, 0xF4, 0xF6))
        self.assertEqual(image.getpixel((700, 600)), (255, 255, 255))
        self.assertLess(image.crop((530, 20, 940, 90)).getchannel("R").getextrema()[0], 60)

    def test_slide_preview_reports_text_that_does_not_fit_and_internal_labels(self):
        def build(shapes):
            frame = shapes.add_textbox(Pt(20), Pt(20), Pt(120), Pt(30)).text_frame
            frame.word_wrap = True
            frame.text = "상자보다 훨씬 긴 한국어 문장이 여러 줄로 넘칩니다. " * 4
            shapes.add_textbox(Pt(20), Pt(480), Pt(300), Pt(30)).text_frame.text = "출처 R1·R2, R² 0.9"
        notes = " ".join(self.preview(build)[0]["notes"])
        self.assertIn("may not fit", notes)
        self.assertIn("shows R1, R2.", notes)

    def test_slide_preview_draws_tables_groups_and_charts(self):
        def build(shapes):
            table = shapes.add_table(2, 2, Pt(10), Pt(10), Pt(200), Pt(60)).table
            table.cell(1, 1).text = "19.05"
            data = CategoryChartData()
            data.categories = ["1월", "2월"]
            data.add_series("매출", (3, None))
            for kind in (XL_CHART_TYPE.COLUMN_CLUSTERED, XL_CHART_TYPE.BAR_CLUSTERED, XL_CHART_TYPE.LINE, XL_CHART_TYPE.PIE):
                shapes.add_chart(kind, Pt(300), Pt(200), Pt(300), Pt(200), data)
            shapes.add_group_shape([shapes.add_shape(9, Pt(10), Pt(200), Pt(50), Pt(50))])
        self.assertIn("charts", self.preview(build)[0]["simplified"])

    def test_a_run_without_tests_is_not_a_pass(self):
        for tool, output, expected in [
                ("cargo", "running 0 tests\ntest result: ok. 0 passed; 0 failed", False),
                ("cargo", "test result: ok. 3 passed; 0 failed\ntest result: ok. 0 passed", True),
                ("go", "?   demo [no test files]", False), ("go", "ok  \tdemo\t0.1s", True),
                ("go", "ok  \tdemo\t0.1s [no tests to run]", False),
                ("swift", "Executed 0 tests\nTest run with 5 tests passed", True),
                ("swift", "Executed 0 tests", False), ("npm", "done", None)]:
            self.assertEqual(platform_worker.executed(tool, output), expected, output)
        (self.dir / "package.json").write_text('{"scripts":{"test":"echo no tests"}}')
        with self.assertRaises(platform_worker.Unavailable):
            platform_worker.choose("node", self.dir)


if __name__ == "__main__":
    unittest.main(verbosity=1)
