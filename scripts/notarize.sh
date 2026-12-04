#!/bin/bash
# Apple の公証を受け、結果を添付（staple）する。Developer ID で署名したものだけが公証できる。
#
# 使い方: scripts/notarize.sh <.dmg | .app>
# 前提: 公証の認証情報をキーチェーンに保存しておく（1回だけ）:
#   xcrun notarytool store-credentials rimble-notary --apple-id <Apple ID> --team-id <チームID>
# 環境変数: RIMBLE_NOTARY_PROFILE（既定 rimble-notary）
set -euo pipefail

TARGET="${1:?usage: scripts/notarize.sh <dmg|app>}"
PROFILE="${RIMBLE_NOTARY_PROFILE:-rimble-notary}"
[ -e "$TARGET" ] || { echo "not found: $TARGET" >&2; exit 1; }

SUBMIT="$TARGET"
if [ -d "$TARGET" ]; then
    # .app はそのまま送れないので zip にして送る（添付は .app に行う）。
    WORK=$(mktemp -d)
    trap 'rm -rf "$WORK"' EXIT
    SUBMIT="$WORK/$(basename "$TARGET" .app).zip"
    ditto -c -k --keepParent "$TARGET" "$SUBMIT"
fi

xcrun notarytool submit "$SUBMIT" --keychain-profile "$PROFILE" --wait
xcrun stapler staple "$TARGET"
xcrun stapler validate "$TARGET"
