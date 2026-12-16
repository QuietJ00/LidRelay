#!/bin/bash
# Stage both official archives. Signing and publication are separate maintainer actions.
set -euo pipefail
cd "$(dirname "$0")"
pr=${1:?Usage: bash release.sh PR_NUMBER}
python3 -I -B .github/release_check.py preflight "$pr"
revision=$(git rev-parse HEAD)
bash build.sh local --package
bash build.sh remote --package
python3 -I -B .github/release_check.py preflight "$pr"
test "$revision" = "$(git rev-parse HEAD)"
stage=$(mktemp -d ".build/release-$revision.XXXXXXXX")
cp ".build/LidRelay Local.zip" "$stage/org.lidrelay.local.zip"
cp .build/LidRelay.zip "$stage/org.lidrelay.desktop.zip"
echo "Review and sign both archives in $stage"
