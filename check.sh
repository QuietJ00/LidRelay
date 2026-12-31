#!/bin/bash
# Every check by default. CI runs the parts at the same time on separate machines.
set -euo pipefail
cd "$(dirname "$0")"
part=${1:-all}
case "$part" in
  all|runner|clients|local|remote) ;;
  *) echo "usage: bash check.sh [runner|clients|local|remote]" >&2; exit 2 ;;
esac
wants() { [[ "$part" == all || "$part" == "$1" ]]; }
if wants clients; then
python3 -I -B .github/release_check.py test
plutil -lint Resources/{ko,en}.lproj/Localizable.strings
for file in *.sh Icon/*.sh; do bash -n "$file"; done
python3 - <<'PY'
import ast
from pathlib import Path
for path in [*Path('.').glob('*.py'), *Path('tools').glob('*.py')]:
    ast.parse(path.read_text(), filename=str(path))
PY
python3 -I -B tests/no_ruby.py
python3 -I -B tests/translations.py
python3 receipt_test.py
python3 -I -B tests/project_design.py
python3 -I -B tests/project_bundle.py
python3 -I -B tests/install_files.py
python3 -I -B tests/control_bridge.py
# Missing SF Symbols silently render as empty controls.
swift - <<'SWIFT'
import AppKit
for name in ["hand.thumbsup", "hand.thumbsdown", "bubble.left.and.text.bubble.right", "text.quote"] {
    precondition(NSImage(systemSymbolName: name, accessibilityDescription: nil) != nil, name)
}
SWIFT
cat ConversationState.swift tests/conversation-state.swift | /usr/bin/swift -
cat SlashToken.swift tests/composer-commands.swift | /usr/bin/swift -
cat RelaySession.swift tests/session-client.swift | /usr/bin/swift -
/usr/bin/swift tests/answer-markdown.swift
fi
if wants runner; then
python3 -I -B tests/android_build.py
python3 -I -B tests/android_preview.py
python3 -I -B tests/verified_resources.py
cargo fmt --manifest-path runner/Cargo.toml -- --check
cargo test --manifest-path runner/Cargo.toml --locked
cargo build --manifest-path runner/Cargo.toml --locked
python3 -I -B tests/runner_integration.py "${CARGO_TARGET_DIR:-runner/target}/debug/lidrelay-runner"
python3 -I -B tests/runner_session.py "${CARGO_TARGET_DIR:-runner/target}/debug/lidrelay-runner"
python3 -I -B tests/runner_lean.py "${CARGO_TARGET_DIR:-runner/target}/debug/lidrelay-runner"
python3 -I -B tests/mcp_connect.py "${CARGO_TARGET_DIR:-runner/target}/debug/lidrelay-runner"
fi
if [[ "$part" == local || "$part" == remote ]]; then
  bash build.sh "$part" --check
fi
[[ "$part" == all ]] || exit 0
# Both checks use separate temporary bundles. Always collect both exit codes.
bash build.sh local --check &
local_pid=$!
remote_status=0
bash build.sh remote --check || remote_status=$?
local_status=0
wait "$local_pid" || local_status=$?
if (( local_status || remote_status )); then
  echo "Build checks failed (Local $local_status, Remote $remote_status)" >&2
  exit 1
fi
