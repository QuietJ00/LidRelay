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
