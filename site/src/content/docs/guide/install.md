---
title: インストールと更新
description: Rimble Text のインストール、自動更新、アンインストールの方法。
---

## インストール

1. [GitHub Releases](https://github.com/hidemikimura/rimble-text/releases/latest) から `Rimble-Text-<版>.dmg` をダウンロードします。
2. DMG を開き、**Rimble Text** を「アプリケーション」フォルダへドラッグします。
3. 「アプリケーション」フォルダから Rimble Text を開きます。

Rimble Text は Apple の Developer ID で署名し、Apple の公証（ノータリゼーション）を受けています。そのため、「開発元を検証できません」という警告は出ません。初めて開く時は、インターネットから入手したアプリを開いてよいかを macOS が1回だけ尋ねます。

### ターミナルから開く

アプリの中の実行ファイルにファイル名を渡すと、そのファイルを開いて起動します。存在しないパスを渡すと、空の新しいファイルとして開きます。

```sh
"/Applications/Rimble Text.app/Contents/MacOS/rimble-text" memo.txt notes.md
```

## 更新

Rimble Text は起動してから約10秒後に、新しい版が出ていないかを1回だけ確かめます。新しい版があれば知らせるので、「ダウンロードして再起動」を選ぶと、入れ替えて起動し直します。未保存のタブは再起動の後もそのまま戻ります。

- 自分で確かめるには、メニューの **Rimble Text → アップデートを確認…** を選びます。
- 自動で確かめたくない時は、[設定](/settings/settings/)の `check_for_updates` を `false` にします。

ダウンロードした更新は、Ed25519 の署名と SHA-256 で本物かどうかを確かめてから入れ替えます。確かめられないものは使いません。

:::note
Rimble Text を書き込めないフォルダに置いている場合（管理者でない利用者が「アプリケーション」に置いた時など）は、自動で入れ替えられません。その時は新しい DMG から入れ直してください。
:::

## アンインストール

1. 「アプリケーション」フォルダから Rimble Text をゴミ箱へ入れます。
2. 設定と未保存の編集も消す場合は、次のフォルダを削除します。

```text
~/Library/Application Support/Rimble Text/
```

:::caution
このフォルダには、まだ保存していないタブの内容も入っています。消す前に、必要なタブを保存してください。
:::
