"""Run against a fresh offline Chromium. Pass an encoder to also test the real codec."""
import hashlib
import json
import shutil
import socket
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
import browser_live as live


def launch(text, steps):
    html = text.encode()
    (job / "work/page.html").write_bytes(html)
    request = dict(tool="browser", file="page.html", steps=steps, sha256=hashlib.sha256(html).hexdigest())
    data.write_text(json.dumps(request))
    image.unlink(missing_ok=True)
    return subprocess.Popen([sys.executable, "-I", "-B", str(base / "extension_tools.py"), str(data)],
                            stdout=subprocess.PIPE, stderr=subprocess.PIPE)


def connect():
    deadline = time.monotonic() + 12
    while time.monotonic() < deadline:
        peer = socket.socket(socket.AF_UNIX)
        peer.settimeout(6)
        try:
            peer.connect(str(live.address(job) / "link"))
            return peer
        except (ConnectionRefusedError, FileNotFoundError):
            peer.close()
            time.sleep(.025)
    raise AssertionError("browser did not start")


def frame(peer, action=""):
    def read(n):
        b = b""
        while len(b) < n:
            part = peer.recv(n-len(b))
            assert part
            b += part
        return b
    meta, video = read(int.from_bytes(read(4), "big")).split(b"\n", 1)
    sid, count, mode, *_ = meta.decode().split()
    # Even a valid inter frame for a static page can be only a few bytes.
    for kind in (7, 8):
        length = int.from_bytes(video[:2], "big")
        assert 0 < length <= len(video)-2 and video[2] & 31 == kind
        video = video[2+length:]
    assert video
    while video:
        length = int.from_bytes(video[:4], "big")
        assert 0 < length <= len(video)-4
        video = video[4+length:]
    prefix = f"{sid} {count} "
    peer.sendall(((prefix + action + "\n" if action else "") + prefix + "ack\n").encode())
    return mode


sample = live.packet(b"frame")
for cut in range(1,len(sample)):
    partial = bytearray()
    assert not list(live.complete_frames(partial, sample[:cut]))
    assert list(live.complete_frames(partial, sample[cut:] + sample)) == [sample, sample]
    assert not partial

with tempfile.TemporaryDirectory() as folder:
    base = Path(folder).resolve()
    for source in ["browser_live.py", "extension_tools.py"]:
        shutil.copy(ROOT / source, base)
    job = base / "runs/dev-20260101-000000-abcdef"
    (job / "work").mkdir(parents=True)
    data, image = job / "q.json", job / "q.json.png"
    private = launch('<input type=password value="NEVER_RECORD">', [])
    output = private.communicate(timeout=20)
    assert private.returncode and b"NEVER_RECORD" not in b"".join(output) and not image.exists()
    page = """<button style="width:300px;height:200px" onclick="this.textContent='changed'">start</button>
    <script>setTimeout(()=>document.body.id="ready",2000)</script>"""
    child = launch(page, [{"click":"button"}, {"wait":"#ready"}])
    stdout, stderr = child.communicate(timeout=20)
    assert child.returncode == 0 and b"changed" in stdout and image.exists(), stderr
    assert not live.address(job).exists()
    if len(sys.argv) > 1:
        shutil.copy(sys.argv[1], base / "web-encoder")
        child = launch(page, [{"wait":"#ready"}])
        with connect() as peer:
            assert frame(peer, "take") == "auto"
            assert frame(peer, "click 50 50") == "manual"
            assert frame(peer) == "manual"
        time.sleep(.3)
        with connect() as peer:
            assert frame(peer, "resume") == "paused"
            assert frame(peer) == "auto"
        stdout, stderr = child.communicate(timeout=15)
        assert child.returncode == 0 and b"changed" in stdout, (stdout, stderr)
        child = launch(page, [{"wait":"#ready"}])
        with connect() as peer:
            frame(peer, "stop")
        child.communicate(timeout=10)
        assert child.returncode and not image.exists()
        print("PASS manual click, disconnect, revoke, resume, viewer exit and stop")
    print("PASS private input, isolated actions and cleanup")
