#!/bin/bash
# origin の GitHub リポジトリを owner/name で出す（GitHub でなければ何も出さない）。
# https://github.com/o/r(.git)、git@github.com:o/r(.git)、ssh://git@github.com/o/r(.git) を受け付ける。
set -uo pipefail
origin=$(git -C "$(dirname "$0")/.." remote get-url origin 2>/dev/null || true)
origin="${origin%.git}"
case "$origin" in
    https://github.com/*) echo "${origin#https://github.com/}" ;;
    git@github.com:*) echo "${origin#git@github.com:}" ;;
    ssh://git@github.com/*) echo "${origin#ssh://git@github.com/}" ;;
esac
