#!/bin/bash
# Optional dependencies live on the execution Mac. No provider login is performed.
set -euo pipefail
umask 077
export PATH="$HOME/.local/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"
case "${1:-}" in
  remote) base="$HOME/.local/share/lidrelay" ;;
  local) base="$HOME/.local/share/lidrelay-local" ;;
  *) echo 'usage: bash setup-tools.sh local|remote browser|mcp'; exit 2 ;;
esac
source_dir=$(cd "$(dirname "$0")" && pwd)
cd "$base"
test -x doc-runtime/bin/python && test ! -L "$base" || exit 1
case "${2:-}" in
  browser)
    test ! -L browser-runtime
    doc-runtime/bin/python -m venv browser-runtime
    browser-runtime/bin/python -m pip install 'playwright==1.65.3'
    browser-runtime/bin/python -m playwright install chromium --only-shell
    ;;
  mcp)
    test ! -L mcp-runtime && test ! -L mcp-servers.json || exit 1
    mkdir -p mcp-runtime
    install -m 600 "$source_dir"/connectors/package{,-lock}.json mcp-runtime/
    npm ci --prefix "$base/mcp-runtime" --ignore-scripts --no-fund --no-audit
    doc-runtime/bin/python -I -B - <<'PY'
import json, os
from pathlib import Path
base = Path.cwd()
target = base/'mcp-servers.json'
if target.exists() and (target.stat().st_mode & 0o077 or target.stat().st_uid != os.getuid()):
    raise SystemExit("Check file owner and set chmod 600 on mcp-servers.json")
data = json.loads(target.read_text()) if target.exists() else {"mcpServers": {}}
for name, tools in [("figma", ["get_design_context", "get_metadata"]), ("notion", ["notion-search", "notion-fetch"])]:
    data["mcpServers"].setdefault(name, {
        "command":str(base/"mcp-runtime/node_modules/.bin/mcp-remote"),
        "args":["https://mcp."+name+".com/mcp"], "tools":tools})
tmp = base/(".mcp-"+str(os.getpid()))
with tmp.open("x") as stream:
    json.dump(data, stream, indent=2)
tmp.replace(target)
PY
    echo "Sign in separately on this Mac before enabling a connector."
    ;;
  *) echo "Choose browser or mcp"; exit 2 ;;
esac
