#!/bin/bash
# リリースビルドから「Rimble Text.app」を組み立てる（署名はしない。scripts/sign.sh で行う）。
#
# 使い方: scripts/bundle.sh [出力先(既定 target/bundle)]
# 環境変数:
#   RIMBLE_UPDATE_PUBLIC_KEY  自動更新の公開鍵（16進。rimble-update-sign public-key で表示）。空なら自動更新は無効
#   RIMBLE_UPDATE_FEED        latest.json の URL（既定: origin の GitHub Releases の最新版）
set -euo pipefail
cd "$(dirname "$0")/.."

OUT="${1:-target/bundle}"
APP="$OUT/Rimble Text.app"
VERSION=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)
[ -n "$VERSION" ] || { echo "version not found in Cargo.toml" >&2; exit 1; }

default_feed() {
    local repo
    repo=$(scripts/github-repo.sh)
    [ -n "$repo" ] && echo "https://github.com/$repo/releases/latest/download/latest.json"
}
FEED="${RIMBLE_UPDATE_FEED:-$(default_feed || true)}"
[ -n "$FEED" ] || echo "note: no GitHub origin and RIMBLE_UPDATE_FEED is not set; automatic updates are disabled in this build" >&2
PUBLIC_KEY="${RIMBLE_UPDATE_PUBLIC_KEY:-}"

cargo build --release -p ed-app

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/release/rimble-text "$APP/Contents/MacOS/rimble-text"
printf 'APPL????' > "$APP/Contents/PkgInfo"

# アイコン: Icon Composer の書類（assets/AppIcon.icon）を actool で Assets.car と AppIcon.icns にする。
# 編集は Xcode に入っている Icon Composer で assets/AppIcon.icon を開いて行う。
xcrun actool assets/AppIcon.icon --compile "$APP/Contents/Resources" --platform macosx \
    --minimum-deployment-target 26.7 --app-icon AppIcon \
    --output-partial-info-plist "$OUT/AppIcon.partial.plist" >/dev/null
rm -f "$OUT/AppIcon.partial.plist"

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleDevelopmentRegion</key><string>ja</string>
	<key>CFBundleExecutable</key><string>rimble-text</string>
	<key>CFBundleIconFile</key><string>AppIcon</string>
	<key>CFBundleIconName</key><string>AppIcon</string>
	<key>CFBundleIdentifier</key><string>io.rimble-text.RimbleText</string>
	<key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
	<key>CFBundleName</key><string>Rimble Text</string>
	<key>CFBundleDisplayName</key><string>Rimble Text</string>
	<key>CFBundlePackageType</key><string>APPL</string>
	<key>CFBundleShortVersionString</key><string>$VERSION</string>
	<key>CFBundleVersion</key><string>$VERSION</string>
	<key>LSMinimumSystemVersion</key><string>26.7</string>
	<key>LSApplicationCategoryType</key><string>public.app-category.developer-tools</string>
	<key>NSHighResolutionCapable</key><true/>
	<key>NSPrincipalClass</key><string>NSApplication</string>
	<key>NSSupportsAutomaticTermination</key><false/>
	<key>CFBundleDocumentTypes</key>
	<array>
		<dict>
			<key>CFBundleTypeName</key><string>Text</string>
			<key>CFBundleTypeRole</key><string>Editor</string>
			<key>LSHandlerRank</key><string>Alternate</string>
			<key>LSItemContentTypes</key>
			<array>
				<string>public.text</string>
				<string>public.data</string>
			</array>
		</dict>
	</array>
	<key>RimbleUpdateFeedURL</key><string>$FEED</string>
	<key>RimbleUpdatePublicKey</key><string>$PUBLIC_KEY</string>
</dict>
</plist>
PLIST
plutil -lint "$APP/Contents/Info.plist" >/dev/null

echo "$APP (version $VERSION)"
[ -n "$PUBLIC_KEY" ] || echo "note: RIMBLE_UPDATE_PUBLIC_KEY is empty; automatic updates are disabled in this build" >&2
