#!/bin/bash
set -euo pipefail
umask 077
cd "$(dirname "$0")"
case "${1:-}" in
  local) tool=lidrelay-local; prefix=LidRelay-Local ;;
  remote) tool=lidrelay; prefix=LidRelay ;;
  *) echo 'usage: bash setup.sh local|remote' >&2; exit 2 ;;
esac
base="$HOME/.local/share/$tool"
link="$HOME/.local/bin/$tool"
python=${PYTHON:-python3}
"$python" -c 'import sys; assert sys.version_info >= (3, 10), "Python 3.10+ required"'
if [[ -L "$base" || -L "$base/doc-runtime" || -L "$base/models.json" ]]; then
  echo "Unsafe installation path" >&2
  exit 1
fi
if [[ -e "$link" || -L "$link" ]]; then
  [[ -L "$link" && ( $(readlink "$link") == "$base/lidrelay.rb" || $(readlink "$link") == "$base/lidrelay-runner" ) ]] || {
    echo "Existing command at $link" >&2; exit 1;
  }
fi
command -v cargo >/dev/null || { echo "Install Rust and Cargo first."; exit 1; }
target=$(mktemp -d)
trap 'rm -r -- "$target"' EXIT
cargo build --locked --release --manifest-path runner/Cargo.toml --target-dir "$target"
mkdir -p "$base" "$HOME/.local/bin"
# BEGIN lock
# New jobs wait on this lock, so none can start with half of the old files. The shell
# keeps descriptor 9, and with it the lock, until setup ends.
updates="$HOME/.local/share/.lidrelay-updates"
[[ ! -L "$updates" && ! -L "$updates/active" ]] || { echo "Unsafe installation path" >&2; exit 1; }
mkdir -p "$updates"
exec 9<>"$updates/active"
"$python" - "$base" <<'PYTHON'
import fcntl, pathlib, sys
BUSY = 'Wait for active jobs to finish before upgrading.'
try:fcntl.flock(9,fcntl.LOCK_EX|fcntl.LOCK_NB)
except BlockingIOError:sys.exit(BUSY)
for lock in pathlib.Path(sys.argv[1]).glob('runs/dev-*/run.lock'):
    if lock.is_symlink():sys.exit('Unexpected lock path')
    with lock.open("r") as f:
        try:fcntl.flock(f,fcntl.LOCK_EX|fcntl.LOCK_NB)
        except BlockingIOError:sys.exit(BUSY)
PYTHON
# END lock
for dir in "$base/runs" "$base/inbox" "$base/doc-fonts" "$HOME/$prefix-Results" "$HOME/$prefix-Projects"; do
  [[ ! -L "$dir" ]] || { echo "Refusing linked directory: $dir" >&2; exit 1; }
  mkdir -p "$dir"
done
# Use the resolved executable so the sandbox only needs access to one Python tree.
python=$("$python" -c 'import os,sys; print(os.path.realpath(sys.executable))')
"$python" -I - "$base" <<'PYTHON'
from pathlib import Path
import sys
base = Path(sys.argv[1]).resolve()
root = Path(sys.executable).resolve().parent.parent
if root in base.parents or (root.is_relative_to(base.parent) and not root.is_relative_to(base.parent/"uv/python")) or len(root.parents) < 2:
    sys.exit("Choose a dedicated Python installation outside the worker storage.")
PYTHON
"$python" -m venv "$base/doc-runtime"
"$python" - "$base/doc-runtime/bin" <<'PYTHON'
from pathlib import Path
import os, sys
binary = Path(sys.argv[1]) / Path(sys.executable).name
if binary.is_symlink() and binary.resolve() == Path(sys.executable).resolve():
    temp = binary.with_name(".interpreter-" + str(os.getpid()))
    temp.symlink_to(binary.resolve())
    temp.replace(binary)
PYTHON
"$base/doc-runtime/bin/python" -m pip install --disable-pip-version-check -r requirements.txt
"$base/doc-runtime/bin/python" -I -B -c 'import docx, pptx, openpyxl, reportlab, pypdf, pypdfium2, pillow_heif, xlrd, olefile, defusedxml, lxml'
if [[ ! -e "$base/models.json" ]]; then
  install -m 600 models.example.json "$base/models.json"
fi
# Prepare and try the new set first, then switch all of it or nothing.
stage=$(mktemp -d "$base/.install-XXXXXX")
trap 'rm -r -- "$target"; [[ ! -d "$stage" ]] || rm -r -- "$stage"' EXIT
mkdir "$stage/doc-fonts"
for source in *.py; do
  case "$source" in *test*.py) continue ;; esac
  install -m 600 "$source" "$stage/$source"
done
swiftc -O -parse-as-library ControlHost/Encoder.swift WebEncoder.swift -o "$stage/web-encoder"
chmod 700 "$stage/web-encoder"
install -m 600 LayoutProbe.swift "$stage/"
install -m 600 doc-fonts/* "$stage/doc-fonts/"
install -m 700 "$target/release/lidrelay-runner" "$stage/lidrelay-runner"
# The runner reads its settings from its own folder.
install -m 600 "$base/models.json" "$stage/models.json"
"$stage/lidrelay-runner" models
rm -- "$stage/models.json"
"$python" -I -B tools/replace_files.py "$base" "$stage"
if [[ ! -L "$link" || $(readlink "$link") != "$base/lidrelay-runner" ]]; then
  ln -s "$base/lidrelay-runner" "$link.new-$$"
  mv -f "$link.new-$$" "$link"
fi
echo "Settings: $base/models.json"
