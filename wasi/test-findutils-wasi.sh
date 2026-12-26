#!/usr/bin/env bash
# Smoke test for the find and xargs components under the wasmtime CLI.
#
# The wasmtime CLI has no monocp:host interface, so this test covers all that
# works without a child process. find -exec and xargs COMMAND need the Lodebear
# sandbox; see WASI-BUILD.md for the commands to run there.
#
# Environment:
#   FIND_WASM    component to test (default: build-wasip2/find.wasm)
#   XARGS_WASM   component to test (default: build-wasip2/xargs.wasm)
#   WASMTIME     wasmtime CLI, version 52 or later (default: wasmtime on PATH)
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
FIND_WASM="${FIND_WASM:-$ROOT/build-wasip2/find.wasm}"
XARGS_WASM="${XARGS_WASM:-$ROOT/build-wasip2/xargs.wasm}"
WASMTIME="${WASMTIME:-wasmtime}"

command -v "$WASMTIME" >/dev/null || { echo "Missing $WASMTIME"; exit 1; }
for component in "$FIND_WASM" "$XARGS_WASM"; do
  [[ -f "$component" ]] || { echo "Missing $component; run ./build-findutils-wasi.sh"; exit 1; }
done

T="$(mktemp -d)"
trap 'rm -rf "$T"' EXIT
mkdir -p "$T/tree/sub/deep" "$T/tree/empty" "$T/tree/skip" "$T/many" "$T/other"
cd "$T/tree"
printf 'needle\n' >a.txt
printf 'x\n' >sub/B.TXT
head -c 5000 /dev/zero >sub/deep/big.bin
: >sub/zero.txt
printf 'x\n' >skip/c.txt
touch -d '10 days ago' sub/B.TXT
ln -s a.txt link
ln -s sub dirlink
ln -s .. sub/loop
for i in $(seq 5000); do : >"$T/many/file-$i.txt"; done

# An unknown import traps when it is called, so the rest of the program runs.
wasm() {
  local component="$1" name="$2"
  shift 2
  timeout 60 "$WASMTIME" run --argv0 "$name" -W unknown-imports-trap=y \
    -S cli-exit-with-code --dir "$T::/t" --env "PWD=/t/${DIR:-tree}" "$component" "$@"
}
find() { wasm "$FIND_WASM" find "$@"; }
xargs() { wasm "$XARGS_WASM" xargs "$@"; }
# For the checks that need a pipe inside bash -c.
export T WASMTIME FIND_WASM XARGS_WASM
export -f wasm find xargs

failures=0
# check NAME EXPECTED-STATUS EXPECTED-OUTPUT COMMAND...; the output is sorted.
check() {
  local name="$1" want_status="$2" want="$3" got status=0
  shift 3
  got="$("$@" 2>&1)" || status=$?
  got="$(sort <<<"$got")"
  if [[ "$got" == "$want" && "$status" == "$want_status" ]]; then
    echo "PASS $name"
  else
    echo "FAIL $name: status $status, output:"
    echo "$got" | head -5
    failures=$((failures + 1))
  fi
}
lines() { printf '%s\n' "$@"; }

check "name" 0 "$(lines ./a.txt ./skip/c.txt ./sub/zero.txt)" find . -name '*.txt'
check "iname with depth limits" 0 ./sub/B.TXT find . -mindepth 2 -maxdepth 2 -iname 'b.txt'
check "prune" 0 "$(lines ./a.txt ./sub/zero.txt)" find . -path ./skip -prune -o -name '*.txt' -print
check "operators" 0 ./sub/deep/big.bin find . -type f ! \( -name '*.txt' -o -name '*.TXT' \)
check "size" 0 sub/deep/big.bin find sub -size +4k
check "mtime" 0 ./sub/B.TXT find . -type f -mtime +5
check "newer" 0 "" find sub -name B.TXT -newer a.txt
check "empty" 0 "$(lines ./empty ./sub/zero.txt)" find . -empty
check "regex" 0 ./a.txt find . -regextype egrep -regex './(a|b)\.txt'
check "printf" 0 "a.txt 7 644 -rw-r--r--" find a.txt -printf '%p %s %m %M\n'
check "print0" 0 "a.txt|" bash -c 'set -o pipefail; find a.txt -print0 | tr "\0" "|"'
check "follow links" 1 "$(lines dirlink/B.TXT dirlink/deep/big.bin dirlink/zero.txt \
  "find: 'dirlink/loop/dirlink': Symbolic link loop" "find: 'dirlink/loop/sub': Symbolic link loop")" \
  find -L dirlink -path 'dirlink/loop/*' -prune -o -type f -print
check "missing path" 1 "find: 'nosuch': No such file or directory" find nosuch
check "missing working directory" 1 "find: cannot enter '/t/gone': No such file or directory" \
  bash -c 'DIR=gone find .'
check "5000 files" 0 5000 bash -c 'set -o pipefail; DIR=many find . -type f | wc -l'
check "delete" 0 "" find . -name '*.txt' -delete
check "deleted" 0 "" find . -name '*.txt'

check "xargs without a command" 0 "a b c" xargs < <(printf 'a b\nc\n')
check "xargs -n" 0 "$(lines "a b" c)" xargs -n 2 < <(printf 'a\nb\nc\n')
check "xargs -0" 0 "a b" xargs -0 < <(printf 'a b\0')
check "xargs -r" 0 "" xargs -r </dev/null
check "xargs unmatched quote" 1 \
  "xargs: unmatched single quote; by default quotes are special to xargs unless you use the -0 option" \
  xargs < <(printf "it's\n")
check "xargs missing input file" 1 "xargs: Failed to open nosuch: No such file or directory" xargs -a nosuch

if ((failures)); then
  echo "$failures checks failed"
  exit 1
fi
echo "All checks passed"
