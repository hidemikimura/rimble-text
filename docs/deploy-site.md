# ドキュメントサイトの公開（Cloudflare Workers）

ドキュメントサイトは `site/`（Astro Starlight）にある。Cloudflare の Workers（静的アセット）で GitHub と連携し、`https://rimble-text.io` に公開する。一度つなげば、`main` に push するたびに自動でビルド・公開される。

Cloudflare では Pages が Workers に統合されたので、Pages ではなく Workers として作る。設定は `site/wrangler.jsonc`（ビルドした `site/dist` をそのまま配る。Worker のコードはない）。

## 手元で確かめる

```bash
cd site
npm ci                  # 初回のみ
npm run dev             # http://localhost:4321 で確かめる（保存で再読み込み）
npm run build           # 公開と同じものを site/dist に作る
npx wrangler dev        # site/dist を Cloudflare と同じ配り方で http://localhost:8787 に出す
```

ページは `site/src/content/docs/` の Markdown。サイドバーの並びは `site/astro.config.mjs` の `sidebar`。

## 初回の設定（Cloudflare のダッシュボードで1回だけ）

### 1. Worker を作る

1. Cloudflare のダッシュボードで **Workers & Pages** を開き、**作成（Create application）** を押す。
2. **リポジトリをインポート（Import a repository / Continue with GitHub）** を選ぶ。
3. GitHub アカウントをつなぎ、`hidemikimura/rimble-text` を選ぶ。
   - Cloudflare の GitHub アプリに渡す権限は、このリポジトリだけにしておく。
4. 設定の画面:

| 項目 | 値 |
| --- | --- |
| プロジェクト名 | `rimble-text`（`site/wrangler.jsonc` の `name` と同じにする） |
| ビルドコマンド（Build command） | `npm run build` |
| デプロイコマンド（Deploy command） | `npx wrangler deploy` |
| main 以外のブランチのデプロイコマンド | `npx wrangler versions upload`（既定のまま） |
| パス（詳細設定の Path / Root directory） | `site` |

Node.js の版は `site/.node-version`（24）で指定している。

5. **デプロイ（Deploy）** を押す。数分で `https://rimble-text.<アカウントのサブドメイン>.workers.dev` に公開される。

### 2. Rust だけの変更でビルドしないようにする

Worker の **設定（Settings） → ビルド（Build） → ビルドの監視パス（Build watch paths）** で、含めるパスを `site/*` にする。`site/` の外だけを変えた push ではビルドしない。

### 3. rimble-text.io をつなぐ

1. Worker の **設定（Settings） → ドメインとルート（Domains & Routes）** で **追加（Add）** → **カスタムドメイン（Custom domain）** を選ぶ。
2. `rimble-text.io` を入れて追加する。ドメインが同じ Cloudflare アカウントで管理されているので、DNS のレコードと証明書は自動で用意される。
   - 同じ名前の DNS レコード（A・CNAME など）がすでにあると追加できない。その時は DNS の画面で古いレコードを消してからやり直す。
3. 数分待って `https://rimble-text.io` が開けば完了。
4. `www.rimble-text.io` も使うなら、同じ手順で足すか、リダイレクトのルールで `rimble-text.io` へ転送する。
5. 要らなければ、同じ画面で `workers.dev` の公開を無効にする。

## 更新の流れ

- `site/` の中を変えて `main` に push すると、自動で本番に公開される。
- `main` 以外のブランチに push すると、本番は変えずに新しい版だけが上がる（設定でプレビューの URL を有効にすれば確かめられる）。
- 公開の履歴と、前の版に戻す操作は、Worker の **デプロイ（Deployments）** にある。

## 配り方（site/wrangler.jsonc）

- ない URL には `dist/404.html`（日本語の 404 ページ）を 404 で返す。
- 末尾のスラッシュがない URL は、スラッシュ付きへ転送する（`/guide/find` → `/guide/find/`）。
- 応答ヘッダーは `site/public/_headers` で設定している（`nosniff`・`DENY`、`/_astro/*` の長いキャッシュ）。

ダッシュボードの項目名は Cloudflare の変更で変わることがある。
