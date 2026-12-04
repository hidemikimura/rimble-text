#!/bin/bash
# 配布物を作る: .app の組み立て → 署名 →（Developer ID なら）公証 → 更新用の zip → DMG → latest.json。
# アップロードはしない。最後に GitHub Releases へ上げるコマンドを表示する。
#
# 使い方: scripts/release.sh [メモ]
# 環境変数:
#   RIMBLE_SIGN_IDENTITY      署名に使う証明書（既定は scripts/sign.sh が探す）
#   RIMBLE_NOTARY_PROFILE     公証の認証情報（notarytool store-credentials の名前。既定 rimble-notary）
#   RIMBLE_UPDATE_KEY         自動更新の秘密鍵ファイル（rimble-update-sign keygen で作る）。なければ latest.json を作らない
#   RIMBLE_UPDATE_PUBLIC_KEY  省略時は RIMBLE_UPDATE_KEY から求めてアプリに埋め込む
#   RIMBLE_RELEASE_REPO       GitHub のリポジトリ（owner/name。既定は origin）
set -euo pipefail
cd "$(dirname "$0")/.."

NOTES="${1:-}"
VERSION=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)
[ -n "$VERSION" ] || { echo "error: version not found in Cargo.toml" >&2; exit 1; }
REPO="${RIMBLE_RELEASE_REPO:-$(scripts/github-repo.sh)}"
if [ -n "${RIMBLE_UPDATE_KEY:-}" ] && [ -z "$REPO" ]; then
    echo "error: set RIMBLE_RELEASE_REPO=owner/name (no GitHub origin) to build latest.json" >&2
    exit 1
fi
OUT="target/release-artifacts/$VERSION"
APP="$OUT/Rimble Text.app"
ZIP="$OUT/Rimble-Text-$VERSION.zip"
DMG="$OUT/Rimble-Text-$VERSION.dmg"
mkdir -p "$OUT"
# 前回の latest.json が残っていると、今回の鍵なしの版でも誤って上げかねないので消す。
rm -f "$OUT/latest.json"

sign_tool() { cargo run --quiet --release -p ed-update --bin rimble-update-sign -- "$@"; }

if [ -n "${RIMBLE_UPDATE_KEY:-}" ] && [ -z "${RIMBLE_UPDATE_PUBLIC_KEY:-}" ]; then
    RIMBLE_UPDATE_PUBLIC_KEY=$(sign_tool public-key "$RIMBLE_UPDATE_KEY")
    export RIMBLE_UPDATE_PUBLIC_KEY
fi

scripts/bundle.sh "$OUT" >/dev/null
IDENTITY=$(scripts/sign.sh "$APP" | tail -1)

NOTARIZE=0
case "$IDENTITY" in
    "Developer ID Application"*)
        if xcrun notarytool history --keychain-profile "${RIMBLE_NOTARY_PROFILE:-rimble-notary}" >/dev/null 2>&1; then
            NOTARIZE=1
        else
            echo "note: notary profile not found; skipping notarization (see scripts/notarize.sh)" >&2
        fi
        ;;
    *) echo "note: not signed with Developer ID; skipping notarization" >&2 ;;
esac

[ "$NOTARIZE" = 1 ] && scripts/notarize.sh "$APP"

# 自動更新が取りに来る zip（公証の結果を添付した .app を入れる）。
rm -f "$ZIP"
ditto -c -k --keepParent "$APP" "$ZIP"

scripts/make-dmg.sh "$APP" "$DMG" >/dev/null
[ "$IDENTITY" = "-" ] || RIMBLE_SIGN_IDENTITY="$IDENTITY" scripts/sign.sh "$DMG" >/dev/null
[ "$NOTARIZE" = 1 ] && scripts/notarize.sh "$DMG"

ASSETS=("$DMG" "$ZIP")
if [ -n "${RIMBLE_UPDATE_KEY:-}" ]; then
    URL="https://github.com/$REPO/releases/download/v$VERSION/$(basename "$ZIP")"
    sign_tool manifest "$RIMBLE_UPDATE_KEY" "$VERSION" "$URL" "$ZIP" "$NOTES" > "$OUT/latest.json"
    ASSETS+=("$OUT/latest.json")
else
    echo "note: RIMBLE_UPDATE_KEY is not set; latest.json was not created (automatic updates need it)" >&2
fi

echo "artifacts in $OUT (signed with: $IDENTITY, notarized: $NOTARIZE)"
printf 'upload with:\n  gh release create v%s --repo %s --title "Rimble Text %s"' "$VERSION" "${REPO:-OWNER/NAME}" "$VERSION"
printf ' "%s"' "${ASSETS[@]}"
printf '\n'
