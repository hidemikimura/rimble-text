# 文字コード（M3）の手動確認手順

文字コードの判定・開き直し・保存・改行コードの変換を人が確認する手順です。所要時間は約10分。
自動テストでは次を確かめています。

- ed-io: 判定と、Shift_JIS / EUC-JP / ISO-2022-JP / UTF-16 の往復でバイトが一致すること、損失あり、表現できない文字、変換したファイルの復元。
- ed-core: 改行コードの変換と、1回の Undo で戻ること。
- ed-mac: ステータスバー、選択範囲の移し替え、開き直しの状態。

メニュー・アラート・ステータスバーのクリックは、ここで確認します。

## 準備

```bash
cargo build --release
mkdir -p /tmp/rimble-m3 && cd /tmp/rimble-m3
printf '日本語のテキストです。\r\n二行目\r\n' | iconv -f UTF-8 -t SHIFT_JIS > sjis.txt
printf 'EUC-JPの文書\n二行目\n' | iconv -f UTF-8 -t EUC-JP > euc.txt
printf '\xef\xbb\xbfBOM付きUTF-8\n' > bom.txt
printf 'abc\xff\xfe日本語\n' > broken.txt
cp sjis.txt sjis.orig && cp euc.txt euc.orig
cd - && export RIMBLE_SESSION_DIR=/tmp/rimble-m3/session
target/release/rimble-text /tmp/rimble-m3/*.txt
```

## 確認

| # | 操作 | 期待される結果 |
| --- | --- | --- |
| 1 | 各タブを選ぶ | ステータスバー右下に `sjis.txt`「Shift_JIS／CRLF」、`euc.txt`「EUC-JP／LF」、`bom.txt`「UTF-8（BOM 付き）／LF」と出る。日本語は文字化けしない |
| 2 | `sjis.txt` に1文字打って消し、Cmd+S。ターミナルで `cmp /tmp/rimble-m3/sjis.txt /tmp/rimble-m3/sjis.orig` | 何も出ない（バイト一致）。`euc.txt` も同様 |
| 3 | `sjis.txt` に「😀」を入力して Cmd+S | 「「😀」（L 行目、C 文字目）は Shift_JIS で表現できません」と出る。「キャンセル」ではファイルは変わらない |
| 4 | もう一度 Cmd+S で「置換して保存」 | 保存される。`iconv -f SHIFT_JIS -t UTF-8 /tmp/rimble-m3/sjis.txt` で絵文字が `?` になっている |
| 5 | 3 と同じ状態を作り、「UTF-8で保存」 | 保存され、ステータスバーが「UTF-8」に変わる |
| 6 | ステータスバーの文字コードをクリック →「文字コードを指定して開き直す」→「EUC-JP」 | 今の文字コードにチェックが付いている。未保存なら確認が出る。開き直すと文字化けした表示になる（Shift_JIS を EUC-JP として読んだため）。ステータスバーに橙色の「損失あり」が出る |
| 7 | 6 の状態で Cmd+S | 「上書きしますか？」の警告が出る。「キャンセル」で保存しない |
| 8 | ファイルメニュー →「文字コードを指定して開き直す」→「Shift_JIS」 | 正しい表示に戻る。「損失あり」が消える。カーソル位置は保たれる |
| 9 | `broken.txt` を選ぶ | `\xff\xfe` が「�」で表示され、「損失あり」が出る |
| 10 | 任意のタブで「文字コードを指定して保存」→「UTF-16LE」、`xxd <ファイル> \| head -1` | 先頭が `fffe`（BOM）で、UTF-16LE で書かれている。ステータスバーが「UTF-16LE」になる |
| 11 | ステータスバーの「CRLF」をクリック →「LF」 | 表示は変わらず、ステータスバーが「LF」になる。タブに ● が付く。Cmd+S の後 `xxd` で `0d0a` がなく `0a` だけ |
| 12 | 11 の直後に Cmd+Z | 改行コードの変換が1回で戻る |
| 13 | 編集した状態で `pkill -9 rimble-text`、再起動 | Shift_JIS などのタブは同じ文字コードのまま、未保存の編集が戻る |
| 14 | カーソルを動かす。1行の中を選択する。複数行を選択する | ステータスバー左端が `Line n, Column n` → `n characters selected` → `n lines, n characters selected` と変わる（列と文字数は文字単位、CRLF は1文字） |
| 15 | ステータスバーの文字コードの左にある「パスをコピー」をクリックし、任意の場所に Cmd+V | 文言が約1.5秒「コピーしました」になって戻る。タブのファイルの絶対パスが貼り付けられる。無題のタブではボタンが出ない |
