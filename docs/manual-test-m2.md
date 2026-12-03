# 未保存復元（M2）の手動確認手順

終了・強制終了の後に、タブと未保存の編集が元どおりに戻るかを人が確認する手順です。所要時間は約10分。
自動テストでは ed-io（ジャーナル・復元）と ed-mac（セッションの組み立て・遅延復元）を確かめています。
アラートの表示とキー入力からの一連の流れは、ここで確認します。

## 準備

普段のセッション（`~/Library/Application Support/Rimble Text/session/`）を汚さないよう、確認用の保存先を使う。

```bash
cargo build --release
mkdir -p /tmp/rimble-m2 && printf 'alpha\nbeta\n' > /tmp/rimble-m2/a.txt && printf 'gamma\n' > /tmp/rimble-m2/b.txt
export RIMBLE_SESSION_DIR=/tmp/rimble-m2/session RIMBLE_FLUSH_INTERVAL_SECS=2
target/release/rimble-text /tmp/rimble-m2/a.txt /tmp/rimble-m2/b.txt
```

`RIMBLE_FLUSH_INTERVAL_SECS=2` は書き出し間隔を既定の30秒から2秒に縮める（強制終了の確認を待たずに済ませるため）。

## 確認

| # | 操作 | 期待される結果 |
| --- | --- | --- |
| 1 | `a.txt` に文字を打つ。Cmd+N で無題タブを作り日本語を打つ。`b.txt` は触らない。カーソルを適当な位置に置く | 編集したタブに ● が付く |
| 2 | 3秒待ってから、別のターミナルで `pkill -9 rimble-text` | 確認なしで消える |
| 3 | 準備の最後の行（`target/release/...`）を引数なしで再実行 | ウィンドウが同じ位置・大きさで開き、3つのタブとアクティブなタブ・カーソル位置・スクロールが戻る。`a.txt` と無題タブに ● が付いている |
| 4 | 各タブをクリック | 未保存の内容がそのまま戻っている。`b.txt` は元の内容のまま |
| 5 | 文字を打ってすぐ Cmd+Q | 保存の確認は出ずに終了する。再起動すると直前の入力まで戻る（終了時に書き出す） |
| 6 | 終了した状態で `printf 'changed\n' > /tmp/rimble-m2/a.txt` を実行してから起動し、`a.txt` を選ぶ | 「ディスク上で変更されています」のアラートが出る。表示は未保存の編集を含む前回の内容 |
| 7 | 6 の `a.txt` で Cmd+S、Cmd+Q、再起動 | ● のない状態で、保存した内容が開く。アラートは出ない |
| 8 | 無題タブに打ってすぐ（2秒以内）に `pkill -9 rimble-text`、再起動して無題タブを選ぶ | 書き出し前の入力は失われ、「未保存の変更を復元できませんでした」のアラートが出る |
| 9 | 未保存のタブの × を押して「保存しない」、Cmd+Q、再起動 | 閉じたタブは戻らない。`ls /tmp/rimble-m2/session/clones /tmp/rimble-m2/session/buffers` に、そのタブの ID のファイルが残っていない |
| 10 | 別のアプリに切り替え（Cmd+Tab）、すぐに `pkill -9 rimble-text` | 切り替えの時点で書き出しているので、直前の入力まで戻る |

確認が終わったら `unset RIMBLE_SESSION_DIR RIMBLE_FLUSH_INTERVAL_SECS` と `rm -rf /tmp/rimble-m2` で片付ける。

## 既知の制限（M2 時点）

- Undo の履歴は復元しない（DESIGN.md 6章、v1 の対象外）。
- 書き出し間隔（既定30秒）の間に強制終了すると、その間の入力は失われる。
- クローンできず64MBを超えるファイル（APFS 以外のボリューム）は、元ファイルが変わっていない場合だけ未保存の編集を戻せる。一度保存した後の編集は戻せない。
