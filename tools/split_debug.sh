#!/usr/bin/env bash
# 把除錯資訊從 AmberPlayer.exe 拆到 AmberPlayer.debug（exe 從約 21MB 變約 5MB）。
# 當機時 crash.log 的「AmberPlayer.exe+0x1234」可以用：
#   x86_64-w64-mingw32-addr2line -f -C -e AmberPlayer.debug 0x140001234
# （位址＝映像基底 0x140000000 + 偏移）查出原始碼位置。
set -euo pipefail
EXE="${1:-target/x86_64-pc-windows-gnu/release/AmberPlayer.exe}"
OC="${OBJCOPY:-x86_64-w64-mingw32-objcopy}"
DIR="$(dirname "$EXE")"
DBG="$DIR/AmberPlayer.debug"
"$OC" --only-keep-debug "$EXE" "$DBG"
"$OC" --strip-debug "$EXE"
( cd "$DIR" && "$OC" --add-gnu-debuglink=AmberPlayer.debug AmberPlayer.exe )
ls -la "$EXE" "$DBG"
