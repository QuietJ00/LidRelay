"""Check tracked paths and common personal identifiers without printing matched data."""
import re
import subprocess
from pathlib import Path

PRIVATE = re.compile(
    r"(^|/)(?:\.env(?:\..*)?|\.ssh|id_(?:ed25519|rsa)|models\.json|projects\.json|"
    r"inbox|runs|studio-library|doc-runtime|[^/]+\.(?:key|pem|log|p12|mobileprovision))(/|$)", re.I)
HOME = re.compile(rb"/(?:Users|home)/[a-zA-Z0-9_.-]+/")
PHONE = re.compile(rb"(?<!\d)(?:010|\+82[- ]?10)[- ]?\d{4}[- ]?\d{4}(?!\d)")
MAIL = re.compile(rb"(?<![\w.+-])[\w][\w.+-]*@(?:[\w-]+\.)+[A-Za-z]{2,}\b")


def sensitive(path, line):
    if path == "execution_policy.rb":
        line = line.replace(b"/Users/" + b"alice/", b"").replace(b"someone" + b"@example.com", b"")
        line = line.replace(b"https://u:p" + b"@github.com/", b"").replace(b"https://u:p" + b"@gitlab.com/", b"")
    line = re.sub(rb"@[123]x\.(?:png|jpg|pdf|webp)\b", b"", line)
    line = line.replace(b"git@" + b"github.com:", b"")
    return HOME.search(line) or PHONE.search(line) or MAIL.search(line)


def main():
    files = subprocess.check_output(["git", "ls-files", "-z"]).decode().split("\0")
    failures = 0
    for name in filter(None, files):
        path = Path(name)
        if PRIVATE.search(name) or path.is_symlink() or not path.is_file():
            failures += 1
            print("Private path or unsupported file type detected")
            continue
        if name.startswith("Resources/Answer/") and (name.endswith((".min.js", ".min.css")) or "/licenses/" in name):
            continue  # Third-party author contact details. Gitleaks still scans these files.
        with path.open("rb") as stream:
            prefix = stream.read(8192)
            stream.seek(0)
            if prefix.startswith((b"\xff\xfe", b"\xfe\xff")):
                lines = (line.encode() for line in stream.read().decode("utf-16").splitlines())
            elif b"\x00" in prefix:
                continue
            else:
                lines = stream
            for number, line in enumerate(lines, 1):
                if sensitive(name, line):
                    failures += 1
                    print(f"Check personal data in {ascii(name)} at line {number}")
    if failures:
        raise SystemExit(f"Privacy check failed ({failures} matches)")


if __name__ == "__main__":
    main()
