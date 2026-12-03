#!/bin/sh
# 起動から最初のフレーム表示までの時間を N 回計測し、中央値を出す。
# 使い方: scripts/bench-startup.sh [回数(既定10)] [バイナリ(既定 target/release/rimble-text)]
set -eu

RUNS="${1:-10}"
BIN="${2:-target/release/rimble-text}"
[ -x "$BIN" ] || { echo "not found: $BIN (run: cargo build --release)" >&2; exit 1; }

results=""
i=1
while [ "$i" -le "$RUNS" ]; do
    line=$(RIMBLE_EXIT_AFTER_FIRST_FRAME=1 "$BIN" 2>&1 | grep '^\[startup\]' || true)
    ms=$(printf '%s\n' "$line" | sed -n 's/.*presented: \([0-9.]*\) ms since process start.*/\1/p')
    [ -n "$ms" ] || { echo "run $i: no measurement" >&2; exit 1; }
    echo "run $i: $line"
    results="$results$ms\n"
    i=$((i + 1))
    sleep 0.3
done

printf "$results" | sort -n | awk '
    { v[NR] = $1 }
    END {
        median = (NR % 2) ? v[(NR + 1) / 2] : (v[NR / 2] + v[NR / 2 + 1]) / 2
        printf "runs=%d  min=%.2f ms  median=%.2f ms  max=%.2f ms\n", NR, v[1], median, v[NR]
    }'
