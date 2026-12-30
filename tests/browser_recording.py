import tempfile
from pathlib import Path
import sys
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from web_probe import run

with tempfile.TemporaryDirectory() as folder:
    out = Path(folder)
    files = {"index.html": """<button onclick="this.textContent='Done'">Start</button>"""}
    result = run(files, "index.html", [{"click":"button"}, {"text":"Done"}], out)
    print(result)
    assert result["status"] == "passed" and result["recorded"] and len(result["images"]) == 6
    assert (out / "walkthrough.webm").read_bytes().startswith(bytes.fromhex("1a45dfa3"))
    files["index.html"] = "<button>Start</button>"
    result = run(files, "index.html", [{"click":"button"}, {"text":"Done"}], out)
    print(result)
    assert result["status"] == "failed" and "2단계" in result["errors"][0]
    assert all("failed" in name for name in result["images"]) and len(result["images"]) == 6

    # A successful click must not mask a layout regression.
    files["index.html"] = """
        <style>button {position:absolute; top:0; left:0; width:28px; white-space:nowrap}</style>
        <button>One long label</button><button>Two long labels</button>
        <div style="width:1900px">Overflow</div>"""
    result = run(files, "index.html", [], out)
    assert result["status"] == "failed" and len(result["images"]) == 6, result
    assert len(result["errors"]) == 6 and all("가로 넘침" in item for item in result["errors"]), result
    assert any("겹침 후보 1 · 잘림 후보 2" in item for item in result["warnings"])

# Binary resources are scoped to the job, checked before use, and served
# through the same offline origin as the source snapshot.
from web_probe import load_assets
import hashlib
with tempfile.TemporaryDirectory() as folder:
    out = Path(folder)
    data = b"\x00asm\x01\x00\x00\x00"
    (out / "0").write_bytes(data)
    manifest = {"demo/test.wasm": {"id":0,"size":len(data),"sha":hashlib.sha256(data).hexdigest()}}
    assets = load_assets(out, manifest)
    files = {"index.html":'<a href="./demo/">Go</a>',"demo/index.html": """
    <p id="status">Loading</p><script>
    fetch('test.wasm').then(r=>r.arrayBuffer()).then(b=>WebAssembly.compile(b))
      .then(()=>document.getElementById('status').textContent='Ready');
    </script>"""}
    result = run(files, "index.html", [{"click":"a"},{"text":"Ready"}], out, assets)
    assert result["status"] == "passed", result
    (out / "0").write_bytes(b"x"*len(data))
    try:
        load_assets(out, manifest)
    except ValueError:
        pass
    else:
        raise AssertionError("modified asset accepted")
