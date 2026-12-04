#!/bin/bash
# .app（または .dmg）に署名する。Hardened Runtime を有効にする（公証に必要）。
#
# 使い方: scripts/sign.sh <Rimble Text.app | .dmg>
# 署名に使う証明書（RIMBLE_SIGN_IDENTITY がなければ順に探す）:
#   1. Developer ID Application（配布・公証できる）
#   2. Apple Development（自分の Mac でだけ動く）
#   3. アドホック署名（"-"）
# 標準出力の最後の行に使った証明書の名前を出す（release.sh が公証できるかの判断に使う）。
set -euo pipefail

TARGET="${1:?usage: scripts/sign.sh <app|dmg>}"
[ -e "$TARGET" ] || { echo "not found: $TARGET" >&2; exit 1; }

find_identity() {
    security find-identity -v -p codesigning 2>/dev/null | sed -n "s/.*\"\($1[^\"]*\)\".*/\1/p" | head -1
}
IDENTITY="${RIMBLE_SIGN_IDENTITY:-}"
[ -n "$IDENTITY" ] || IDENTITY=$(find_identity "Developer ID Application")
[ -n "$IDENTITY" ] || IDENTITY=$(find_identity "Apple Development")
[ -n "$IDENTITY" ] || IDENTITY="-"

options=(--force --sign "$IDENTITY")
case "$TARGET" in
    *.app) options+=(--options runtime) ;;
esac
case "$IDENTITY" in
    "Developer ID Application"*) options+=(--timestamp) ;;
    *) echo "note: signing with \"$IDENTITY\" (not Developer ID); the result runs only on this Mac and cannot be notarized" >&2 ;;
esac

codesign "${options[@]}" "$TARGET"
codesign --verify --strict --verbose=2 "$TARGET" >&2
echo "$IDENTITY"
