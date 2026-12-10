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
  [[ -L "$link" && $(readlink "$link") == "$base/lidrelay.rb" ]] || {
    echo "Existing command at $link" >&2; exit 1;
  }
fi
mkdir -p "$base" "$HOME/.local/bin"
for dir in "$base/runs" "$base/inbox" "$base/doc-fonts" "$HOME/$prefix-Results" "$HOME/$prefix-Projects"; do
  [[ ! -L "$dir" ]] || { echo "Refusing linked directory: $dir" >&2; exit 1; }
  mkdir -p "$dir"
done
# Use the resolved executable so the sandbox only needs access to one Python tree.
python=$("$python" -c 'import os,sys; print(os.path.realpath(sys.executable))')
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
/usr/bin/ruby -r ./model_settings.rb -e 'ModelSettings.load(ARGV.fetch(0))' "$base/models.json"
for source in *.py *.rb; do
  case "$source" in *test*.rb|*test*.py|regress.rb|lidrelay.rb) continue ;; esac
  install -m 600 "$source" "$base/$source"
done
install -m 600 LayoutProbe.swift "$base/"
install -m 600 doc-fonts/* "$base/doc-fonts/"
install -m 700 lidrelay.rb "$base/lidrelay.rb"
if [[ ! -L "$link" ]]; then ln -s "$base/lidrelay.rb" "$link"; fi
"$link" models
echo "Settings: $base/models.json"
