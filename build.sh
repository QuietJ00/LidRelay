#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
variant=${1:-remote}
case "$variant" in
  remote) name=LidRelay; identifier=org.lidrelay.desktop; flag=REMOTE_CLIENT ;;
  local) name="LidRelay Local"; identifier=org.lidrelay.local; flag=LOCAL_ONLY ;;
  *) echo "usage: bash build.sh [remote|local] [--check|--install|--package]" >&2; exit 2 ;;
esac
target="$HOME/Applications/$name.app"
action=${2:---check}
case "$action" in
  --check|--package|--install) ;;
  *) echo "Choose --check, --install or --package" >&2; exit 2 ;;
esac
if [[ "$action" == --install ]]; then
  mkdir -p "$HOME/Applications"
  stage=$(mktemp -d "$HOME/Applications/.lidrelay-build.XXXXXX")
else
  stage=$(mktemp -d "${TMPDIR:-/tmp}/.lidrelay-build.XXXXXX")
fi
trap 'rm -r -- "$stage"' EXIT
app="$stage/$name.app"
dest="$app/Contents"
mkdir -p "$dest/MacOS" "$dest/Resources"
cp Info.plist "$dest/"
cp -R Resources/en.lproj Resources/ko.lproj "$dest/Resources/"
cp -R Resources/Answer "$dest/Resources/"
cp LICENSE THIRD_PARTY_NOTICES.md BRANDING.md Resources/LidRelay.icns "$dest/Resources/"
plutil -replace CFBundleIdentifier -string "$identifier" "$dest/Info.plist"
plutil -replace CFBundleDisplayName -string "$name" "$dest/Info.plist"
plutil -replace CFBundleName -string "$name" "$dest/Info.plist"
if [[ $variant == local ]]; then
  plutil -remove NSLocalNetworkUsageDescription "$dest/Info.plist"
fi
plutil -lint "$dest/Info.plist"
if [[ $variant == remote ]];then
  bash ControlHost/package.sh "$dest/Resources"
  cp ControlHost/bridge.py "$dest/Resources/"
fi
cp Resources/android_preview.py "$dest/Resources/"
sources=(AndroidPreview.swift Style.swift RemoteDesktop.swift Desktop.swift SlashToken.swift Starters.swift Transcript.swift RequestTemplates.swift ModelHistory.swift ConversationState.swift Schedules.swift Compare.swift CLIInstaller.swift Endpoint.swift RelaySession.swift Solo.swift ModelPreferences.swift SkillPreferences.swift PlanPreview.swift Mission.swift AppPreferences.swift RelayGlyph.swift TranscriptScroll.swift AppUpdater.swift PlatformReport.swift Dashboard.swift SourcePages.swift LiveAnswer.swift Workspace.swift Feedback.swift Activity.swift AgentNetwork.swift ProjectSpace.swift Usage.swift RichAnswer.swift Permissions.swift Changes.swift Revisions.swift ArtifactHistory.swift Preview.swift Library.swift Drafts.swift Paste.swift GitHubRepo.swift Compose.swift Downloads.swift Panel.swift Models.swift Detail.swift DetailBody.swift ReviewActions.swift main.swift)
swiftc -D "$flag" -whole-module-optimization -swift-version 5 -target arm64-apple-macos14.0 -O "${sources[@]}" -o "$dest/MacOS/LidRelay"
swiftc -target arm64-apple-macos14.0 -O Update.swift -o "$dest/MacOS/InstallUpdate"
codesign --force --sign - "$dest/MacOS/InstallUpdate"
codesign --force --sign - "$app"
codesign --verify --deep --strict "$app"
if [[ "$action" == --install ]]; then
  if [[ ${LIDRELAY_MARKS:-0} == 1 ]]; then python3 Icon/providers.py; fi
  /usr/bin/swift Update.swift "$app" "$target" "$identifier"
elif [[ "$action" == --package ]]; then
  mkdir -p .build
  ditto -c -k --keepParent "$app" ".build/$name.zip"
else
  # CI cross-compiles the release binary on Intel. Run the test on the host.
  swiftc -D "$flag" -D ENVIRONMENT_CONTRACT -whole-module-optimization -swift-version 5 -target "$(uname -m)-apple-macos14.0" \
    "${sources[@]}" tests/environment-contract.swift tests/attachment-contract.swift tests/record-contract.swift tests/dashboard.swift tests/ui-contract.swift -o "$stage/check-environment"
  "$stage/check-environment" --check-environment
  cp -R Resources/{ko,en}.lproj "$stage/"
  for language in ko en; do
    "$stage/check-environment" --check-layout "$language" -AppleLanguages "($language)" -installedIcons NO
  done
  if [[ "${CHECK_WEBKIT:-0}" = 1 ]]; then
    "$stage/check-environment" --check-artifact
  fi
  echo "빌드 및 서명 검증 완료 · 설치본 변경 없음"
fi
