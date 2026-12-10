#!/bin/sh
# Upstream's output for every clip, free recitation and the clip's passage: parity/golden/<clip>.<mode>.json, plus a
# replay of the same evidence (…replay.json) that tests the engine alone. Needs fetch-clips.sh and the lite model.
set -eu
cd "$(dirname "$0")"
mkdir -p golden
run() { # clip passage
  node upstream-run.mjs "clips/$1.wav" "golden/$1.free.json"
  node upstream-run.mjs "clips/$1.wav" "golden/$1.mem.json" --passage "$2"
}
run fatiha-alafasy 1:1-7
run fatiha-skip4-alafasy 1:1-7
run kursi-alafasy 2:255
run ikhlas-husary 112:1-4
run mulk1-5-skip3-husary 67:1-5
