---
name: rimble-release
description: Rimble Text の新しい版を出す手順（版を上げる → release.sh で署名・公証・latest.json → 確認 → GitHub Releases に公開 → 文書を更新）。利用者が「リリースして」「0.x.y で出して」と言った時に使う。
---

# Rimble Text のリリース

公開は外に出る操作なので、利用者が「公開して」「リリースして」と言った時だけ `gh release create` まで進む。版だけ言われて公開の指示がなければ、成果物を確かめた後で公開してよいか尋ねる。

## 1. 版を決めてコミット

- 版はルート `Cargo.toml` の `version`（6行目）だけ。機能を足したら 0.x.0、直しだけなら 0.x.y を上げる。利用者が版を言ったらそれに従う。
- 先に未コミットの作業をコミットする（コミットは機能ごと、版上げは `chore: 0.x.y` の別コミット）。
- 版を上げたら `cargo build --release` で Cargo.lock も更新し、Cargo.toml と Cargo.lock をコミットしてプッシュする。

## 2. 成果物を作る（公証で数分かかるので裏で走らせる）

```bash
PATH=$HOME/.cargo/bin:$PATH RIMBLE_UPDATE_KEY=$HOME/.config/rimble-text/update-signing.key scripts/release.sh "利用者向けのメモ（日本語1〜2文）"
```

- メモは latest.json に入り、更新の確認画面にそのまま出る。署名の対象なので後から変えられない。
- 秘密鍵 `~/.config/rimble-text/update-signing.key` はリポジトリに入れない。中身を表示もしない。
- 出力は `target/release-artifacts/<版>/`（`Rimble Text.app`・`.dmg`・`.zip`・`latest.json`）。ログはスクラッチパッドに書き出す。

## 3. 公開前の確認（全部通ってから公開）

```bash
R=target/release-artifacts/<版>
cat $R/latest.json                                   # version・url・notes
shasum -a 256 $R/Rimble-Text-<版>.zip                # latest.json の sha256 と一致
spctl -a -vv "$R/Rimble Text.app"                    # accepted / Notarized Developer ID
/usr/libexec/PlistBuddy -c "Print CFBundleShortVersionString" -c "Print RimbleUpdatePublicKey" "$R/Rimble Text.app/Contents/Info.plist"
```

公開鍵は `3328b123c8d03c5db3bd394ba2a002f875a378c68ab57c1b444666246f8ebb20` のまま（変わると既存の利用者が更新できなくなる）。ログの末尾が `notarized: 1` と `exit 0` であること。

## 4. 公開

release.sh が表示する `gh release create …` に `--notes "<メモ>"` を足して実行する。公開後に確かめる:

```bash
curl -sL https://github.com/hidemikimura/rimble-text/releases/latest/download/latest.json | grep version
```

## 5. 後始末

- CLAUDE.md の「現在のマイルストーン」に `**v0.x.y 公開（日付）** — 何が変わったか` を足し、コミットしてプッシュする（利用者の指示があってから）。
- 自動更新の通し（前の版 → アップデートを確認… → 新しい版）は利用者の Mac でしか確かめられない。確かめてもらったら CLAUDE.md・DESIGN.md に書く。

## 詰まった時

- 公証の認証情報が消えた（`notarytool` が認証で失敗）: 利用者に `xcrun notarytool store-credentials rimble-notary` をやり直してもらう（パスワード・API キーは扱わない）。
- 初回の公証は Apple 側で数時間かかることがある。2回目以降は数分。
