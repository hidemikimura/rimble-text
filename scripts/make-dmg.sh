#!/bin/bash
# 署名済みの .app から配布用の DMG（アプリケーションフォルダへのリンク入り）を作る。
#
# 使い方: scripts/make-dmg.sh <Rimble Text.app> <出力.dmg>
set -euo pipefail

APP="${1:?usage: scripts/make-dmg.sh <app> <dmg>}"
DMG="${2:?usage: scripts/make-dmg.sh <app> <dmg>}"
[ -d "$APP" ] || { echo "not found: $APP" >&2; exit 1; }

STAGING=$(mktemp -d)
trap 'rm -rf "$STAGING"' EXIT
ditto "$APP" "$STAGING/$(basename "$APP")"
ln -s /Applications "$STAGING/Applications"
rm -f "$DMG"
hdiutil create -quiet -volname "Rimble Text" -srcfolder "$STAGING" -fs HFS+ -format UDZO -ov "$DMG"
echo "$DMG"
