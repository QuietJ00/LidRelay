import io
import json
from pathlib import Path
import sys
import tempfile
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import studio_library as lib

with tempfile.TemporaryDirectory() as temp:
    lib.BASE = Path(temp).resolve()
    a, b = "a"*16, "b"*16
    (lib.BASE/"projects.json").write_text(json.dumps({"folders": {a:{}, b:{}}}))
    def read(k):
        return lib.library(dict(folderID=k, method="read"), io.BytesIO())
    def save(k, **kw):
        return lib.library(dict(folderID=k, method="save", memory="", instructions="", keep=[],
                                version=read(k)["version"], files=[], **kw), io.BytesIO())
    assert read(a)["design"] == lib.DEFAULT_DESIGN
    design=dict(template="technical",accent="#0F766E",rules="문단별 간격")
    save(a, design=design)
    assert save(a)["design"] == design
    assert read(b)["design"] == lib.DEFAULT_DESIGN
    for bad in [None, {}, dict(design,template="invalid"), dict(design,rules="가"*700)]:
        try:
            save(a,design=bad)
            raise AssertionError("invalid preference accepted")
        except ValueError:
            assert read(a)["design"] == design
    save(a, design=lib.DEFAULT_DESIGN)
    assert read(a)["design"] == lib.DEFAULT_DESIGN
    print("PASS design scope, old client, validation and reset")
