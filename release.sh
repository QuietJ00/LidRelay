#!/bin/bash
# Stage both official archives. Signing and publication are separate maintainer actions.
set -euo pipefail
cd "$(dirname "$0")"
pr=${1:?Usage: bash release.sh PR_NUMBER}
revision=$(git rev-parse HEAD)
python3 -I -B .github/release_check.py preflight "$pr"
# Never include an ignored resource or a pre-existing ZIP from a developer checkout.
source_dir=$(mktemp -d "${TMPDIR:-/tmp}/lidrelay-release.XXXXXXXX")
trap 'rm -rf -- "$source_dir"' EXIT
git archive --format=tar "$revision" | tar -xf - -C "$source_dir"
bash "$source_dir/build.sh" local --package
bash "$source_dir/build.sh" remote --package
python3 -I -B .github/release_check.py preflight "$pr"
test "$revision" = "$(git rev-parse HEAD)"
mkdir -p .build
stage=$(mktemp -d ".build/release-$revision.XXXXXXXX")
cp "$source_dir/.build/LidRelay Local.zip" "$stage/org.lidrelay.local.zip"
cp "$source_dir/.build/LidRelay.zip" "$stage/org.lidrelay.desktop.zip"
echo "Review and sign both archives in $stage"
