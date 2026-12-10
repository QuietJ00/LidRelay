"""Install verified monochrome service marks in the current user's icon directory."""
from concurrent.futures import ThreadPoolExecutor
from hashlib import sha256
from pathlib import Path
import os
import re
import subprocess
import tempfile

ROOT = Path.home() / "Library/Application Support/LidRelay/ProviderMarks"
MARKS = {
    "claude": ("https://www.claude.com/icon.svg", "0 0 248 248",
               "8acc0e9913e67719edf3d7608b2eefdbcdc2a5c3da945f45477beadd2d7f68ba"),
    "chatgpt": ("https://chatgpt.com/cdn/assets/startup-v2/optimized/assets/favicon.6a33781f61.svg",
                "10 10 160 160", "d1c194a2543f2a926ab420d36ae8dd4d9ef9d374250f345edc7d2063e0180776"),
    "antigravity": ("https://antigravity.google/favicon.svg", "10 11 92 92",
                    "37137ad6a548d9bb953b6e876af1cc7fa4577cbfc9f6a3b8124aedf83639dcc0"),
}


def install(name):
    url, box, digest = MARKS[name]
    target = ROOT / (name + ".svg")
    if target.is_file() and sha256(target.read_bytes()).hexdigest() == digest:
        return
    try:
        raw = subprocess.check_output([
            "/usr/bin/curl", "-q", "-fsSL", "--proto", "=https", "--max-time", "10",
            "--max-filesize", "65536", url,
        ])
        path = re.search(rb' d="([^"]+)"', raw)
        if not path:
            raise ValueError("missing path")
        svg = (f'<svg xmlns="http://www.w3.org/2000/svg" width="128" height="128" viewBox="{box}">'
               f'<path d="{path[1].decode("ascii")}" fill="#000"/></svg>').encode()
        if sha256(svg).hexdigest() != digest:
            raise ValueError("unrecognized path")
        with tempfile.NamedTemporaryFile(dir=ROOT, delete=False) as temp:
            temp.write(svg)
        os.replace(temp.name, target)
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        print(f"{name} · using system symbol ({error})")


if __name__ == "__main__":
    ROOT.mkdir(mode=0o700, parents=True, exist_ok=True)
    with ThreadPoolExecutor(max_workers=3) as pool:
        list(pool.map(install, MARKS))
