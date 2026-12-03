#!/bin/sh
# 大容量ファイルの確認用に、指定サイズ（GB）のテキストファイルを作る。
# 使い方: scripts/make-large-file.sh <出力先> <GB>
# 中身はログ風の行（日本語を含む UTF-8、LF）の繰り返し。末尾に改行のない 100MB の長大行を足すには LONG_LINE=1。
set -eu
out=$1
gb=$2
python3 - "$out" "$gb" "${LONG_LINE:-0}" <<'PY'
import sys
out, gb, long_line = sys.argv[1], float(sys.argv[2]), sys.argv[3] == "1"
lines = []
for i in range(4096):
    lines.append(f"2026-12-04T10:{i % 60:02d}:{i % 59:02d}Z INFO request id={i:06d} path=/api/items/{i} 処理が完了しました status=200\n")
block = "".join(lines).encode()
target = int(gb * 1024**3)
with open(out, "wb") as f:
    written = 0
    while written + len(block) <= target:
        f.write(block)
        written += len(block)
    if long_line:
        chunk = ('{"key":"値","n":12345},' * 4096).encode()
        for _ in range((100 * 1024**2) // len(chunk)):
            f.write(chunk)
PY
