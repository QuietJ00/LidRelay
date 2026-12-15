#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
for file in *.rb; do /usr/bin/ruby -c "$file" >/dev/null; done
for file in *.sh Icon/*.sh; do bash -n "$file"; done
python3 - <<'PY'
import ast
from pathlib import Path
for path in Path('.').glob('*.py'):
    ast.parse(path.read_text(), filename=str(path))
PY
/usr/bin/ruby test_model_settings.rb
/usr/bin/ruby pipeline_test.rb
/usr/bin/ruby tests/requested_outputs.rb
/usr/bin/ruby tests/quality.rb
/usr/bin/ruby tests/run_control.rb
/usr/bin/ruby tests/evidence_reader.rb
/usr/bin/ruby tests/interactive.rb
/usr/bin/ruby tests/control_integration.rb
/usr/bin/ruby tests/outcome.rb
/usr/bin/ruby tests/visual_review.rb
/usr/bin/ruby tests/codex_update.rb
/usr/bin/ruby tests/attachment_budget.rb
/usr/bin/ruby tests/attachment_review.rb
/usr/bin/ruby capabilities_test.rb
/usr/bin/ruby platform_test.rb
/usr/bin/ruby mission_test.rb
/usr/bin/ruby status-test.rb
/usr/bin/ruby regress.rb
/usr/bin/ruby execution_policy.rb
/usr/bin/ruby studio.rb --test-requests
python3 receipt_test.py
python3 -I -B tests/project_design.py
cat ConversationState.swift tests/conversation-state.swift | /usr/bin/swift -
cat SlashToken.swift tests/composer-commands.swift | /usr/bin/swift -
bash build.sh local --check
bash build.sh remote --check
