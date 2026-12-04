# ドキュメントサイトの公開（Cloudflare Pages）

ドキュメントサイトは `site/`（Astro Starlight）にあり、Cloudflare Pages の GitHub 連携で `https://rimble-text.io` に公開する。一度つなげば、`main` に push するたびに自動でビルド・公開される。

## 手元で確かめる

```bash
cd site
npm ci            # 初回のみ
npm run dev       # http://localhost:4321 で確かめる（保存で再読み込み）
npm run build     # 公開と同じものを site/dist に作る
```

ページは `site/src/content/docs/` の Markdown。サイドバーの並びは `site/astro.config.mjs` の `sidebar`。

## 初回の設定（Cloudflare のダッシュボードで1回だけ）

### 1. Pages のプロジェクトを作る

1. Cloudflare のダッシュボードで **Workers & Pages** を開き、**作成（Create）** を押す。
2. **Pages** を選び、**既存の Git リポジトリをインポート（Import an existing Git repository）** を選ぶ。
3. GitHub アカウントをつなぎ、`hidemikimura/rimble-text` を選ぶ。
   - Cloudflare の GitHub アプリに渡す権限は、このリポジトリだけにしておく。
4. ビルドの設定:

| 項目 | 値 |
| --- | --- |
| プロジェクト名 | `rimble-text`（`rimble-text.pages.dev` になる） |
| 本番ブランチ | `main` |
| フレームワークのプリセット | Astro |
| ビルドコマンド | `npm run build` |
| ビルドの出力先 | `dist` |
| ルートディレクトリ（詳細設定） | `site` |

Node.js の版は `site/.node-version`（24）で指定している。

5. **保存してデプロイ** を押す。数分で `https://rimble-text.pages.dev` に公開される。

### 2. Rust だけの変更でビルドしないようにする

プロジェクトの **設定 → ビルド → ビルドの監視パス（Build watch paths）** で、含めるパスを `site/*` にする。`site/` の外だけを変えた push ではビルドしない。

### 3. rimble-text.io をつなぐ

1. プロジェクトの **カスタムドメイン（Custom domains）** → **カスタムドメインを設定** を押す。
2. `rimble-text.io` を入れて続ける。ドメインが同じ Cloudflare アカウントで管理されているので、DNS のレコード（CNAME）は自動で足される。
3. 状態が「有効（Active）」になり、証明書が発行されるまで数分待つ。
4. `www.rimble-text.io` も使うなら、同じ手順で足すか、リダイレクトのルールで `rimble-text.io` へ転送する。

## 更新の流れ

- `site/` の中を変えて `main` に push すると、自動で本番に公開される。
- `main` 以外のブランチに push すると、プレビューの URL（`<ブランチ名>.rimble-text.pages.dev`）が作られる。
- 公開の履歴と、前の版に戻す操作は、プロジェクトの **デプロイ（Deployments）** にある。

## 注意

- ダッシュボードの項目名は Cloudflare の変更で変わることがある。
- 応答ヘッダーは `site/public/_headers` で設定している。
