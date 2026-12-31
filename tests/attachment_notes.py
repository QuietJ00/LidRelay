"""Run with the reference extraction environment's Python."""
import importlib.util
import io
import tempfile
from pathlib import Path
from types import SimpleNamespace
from zipfile import ZipFile

path = Path(__file__).resolve().parents[1] / "ref-process.py"
spec = importlib.util.spec_from_file_location("refs", path)
refs = importlib.util.module_from_spec(spec)
spec.loader.exec_module(refs)
refs.args = SimpleNamespace(text_only=False)

deck = io.BytesIO()
with ZipFile(deck, "w") as z:
    z.writestr("ppt/presentation.xml", "<presentation/>")
    z.writestr("ppt/slides/slide3.xml", "<p><t>slide body</t></p>")
    z.writestr("ppt/slides/_rels/slide3.xml.rels", """<Relationships>
        <Relationship Type="test/notesSlide" TargetMode="External" Target="../notesSlides/notesSlide1.xml"/>
        <Relationship Type="test/notesSlide" Target="../notesSlides/notesSlide7.xml"/>
    </Relationships>""")
    z.writestr("ppt/notesSlides/notesSlide1.xml", "<sp><p><t>unlinked</t></p></sp>")
    z.writestr("ppt/notesSlides/notesSlide7.xml", """<notes>
        <sp><ph type="sldNum"/><p><t>footer</t></p></sp>
        <sp><ph type="body"/><p><t>speaker text</t></p></sp>
    </notes>""")
packet = refs.Packet()
packet.add("example.pptx", deck.getvalue())
text = packet.items[0]["text"]
assert "slide body" in text and "[speaker notes for ppt/slides/slide3.xml]\nspeaker text" in text
assert "footer" not in text and "unlinked" not in text

# A project file that is left out must not take the place or the allowance of the next file.
with tempfile.TemporaryDirectory() as folder:
    root = Path(folder).resolve()
    line = "a line\n" * 700_000
    (root / "bad.txt").write_text(line + "api_key = " + "abcdef" * 2 + "\n")
    (root / "good.txt").write_text(line)
    with (root / "huge.bin").open("wb") as out:
        out.truncate(600 * 1024 * 1024)
    packet = refs.Packet()
    packet.optional(root / "bad.txt")
    packet.optional(root / "huge.bin")
    assert len(packet.skip) == 2 and not packet.items, packet.skip
    packet.file(root / "good.txt", "good.txt")
    assert packet.items[0]["id"] == "R1" and packet.items[0]["size"] == len(line)
print("PASS slide-to-note relationship and external target exclusion")
