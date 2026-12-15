"""Prevent Ruby from returning to any launcher or CI build path."""
import re
from pathlib import Path
root = Path(__file__).resolve().parents[1]
files = [*root.glob('*.swift'), *root.glob('*.sh'), *root.glob('*.py'),
         *root.glob('runner/src/**/*.rs'), *root.glob('.github/workflows/*.yml')]
for file in files:
    body = file.read_text()
    for pattern in (r'/(?:usr/)?bin/(?:env )?ruby\b', r'\b(?:menu-status|ref-submit-v1|GitHubRepo)\.rb\b',
                    r'Command::new\("ruby"\)', r"^\s*(?:exec |run: )?ruby\s"):
        assert not re.search(pattern, body, re.MULTILINE), (file.name,pattern)
assert not list(root.glob('*.rb')), 'Legacy worker remains in the distribution'
print('PASS launch, setup and CI paths use the native runner')
