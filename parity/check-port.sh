#!/bin/sh
# The whole Rust engine against upstream: every clip, free and memorization, from audio and as a replay of upstream's
# recorded evidence. Needs fetch-clips.sh, make-golden.sh, the lite model and `cargo build --release -p tilawa-cli`.
set -u
cd "$(dirname "$0")/.."
mkdir -p parity/out
fails=0
check() { # name want got [compare flags]
  if node parity/compare-runs.mjs "$2" "$3" ${4:-} > /dev/null; then echo "identical  $1"; else echo "DIFFERENT  $1"; fails=$((fails + 1)); fi
}
for spec in "fatiha-alafasy 1:1-7" "fatiha-skip4-alafasy 1:1-7" "kursi-alafasy 2:255" "ikhlas-husary 112:1-4" "mulk1-5-skip3-husary 67:1-5"; do
  set -- $spec
  for mode in free mem; do
    if [ "$mode" = mem ]; then passage="--passage $2"; else passage=""; fi
    ./target/release/tilawa run "parity/clips/$1.wav" "parity/out/$1.$mode.json" $passage > /dev/null
    check "audio  $1.$mode" "parity/golden/$1.$mode.json" "parity/out/$1.$mode.json"
    ./target/release/tilawa run "parity/golden/$1.$mode.json" "parity/out/$1.$mode.replay.json" $passage > /dev/null
    check "replay $1.$mode" "parity/golden/$1.$mode.json" "parity/out/$1.$mode.replay.json" "--part subscribed"
  done
done
echo "$fails different"
[ "$fails" = 0 ]
