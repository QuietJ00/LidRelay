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
# Do not replace a worker while a checkpoint is in use.
"$python" - "$base" <<'PYTHON'
import fcntl, pathlib,sys
for lock in pathlib.Path(sys.argv[1]).glob('runs/dev-*/run.lock'):
    if lock.is_symlink():sys.exit('Unexpected lock path')
    with lock.open("r") as f:
        try:fcntl.flock(f,fcntl.LOCK_EX|fcntl.LOCK_NB)
        except BlockingIOError:sys.exit('Wait for active jobs to finish before upgrading.')
PYTHON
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
for source in *.py; do
  case "$source" in *test*.py) continue ;; esac
  install -m 600 "$source" "$base/$source"
done
install -m 600 LayoutProbe.swift "$base/"
install -m 600 doc-fonts/* "$base/doc-fonts/"
install -m 700 "$target/release/lidrelay-runner" "$base/.new-runner-$$"
"$base/.new-runner-$$" models
mv -f "$base/.new-runner-$$" "$base/lidrelay-runner"
if [[ ! -L "$link" || $(readlink "$link") != "$base/lidrelay-runner" ]]; then
  ln -s "$base/lidrelay-runner" "$link.new-$$"
  mv -f "$link.new-$$" "$link"
fi
echo "Settings: $base/models.json"
