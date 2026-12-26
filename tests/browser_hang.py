"""A page stuck in a loop must be a failure with a reason, not a skipped check."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import time

with tempfile.TemporaryDirectory() as folder:
    task = Path(folder) / "input.json"
    task.write_text(json.dumps({"files": {"index.html": "<p>x</p><script>setTimeout(()=>{while(1);},50)</script>"},
                                "entry": "index.html", "steps": []}))
    started = time.monotonic()
    result = subprocess.run([sys.executable, "-I", "-B", str(Path(__file__).resolve().parents[1] / "web_probe.py"), str(task)],
                            cwd=folder, capture_output=True, text=True, timeout=90)
    report = json.loads(result.stdout.splitlines()[-1])
    assert report["status"] == "failed" and "응답 없음" in " ".join(report["errors"]), (report, result.stderr[-500:])
    print("PASS hang", round(time.monotonic() - started, 1))
