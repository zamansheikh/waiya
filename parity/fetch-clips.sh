#!/bin/sh
# Builds the parity clips in parity/clips/ (not in git): real recitations from everyayah.com, per ayah, joined and
# converted to 16 kHz mono 16-bit WAV with ffmpeg. Some leave an ayah out on purpose, so the checker has a real skipped
# passage to catch. Usage: parity/fetch-clips.sh
set -eu
cd "$(dirname "$0")"
mkdir -p clips/mp3
clip() { # name reciter ayah...   (ayah as SSSAAA)
  name=$1 reciter=$2; shift 2
  [ -f "clips/$name.wav" ] && return
  list=clips/$name.txt; : > "$list"
  for a in "$@"; do
    f="clips/mp3/${reciter}_$a.mp3"
    [ -f "$f" ] || curl -fsSL --retry 3 -o "$f" "https://everyayah.com/data/$reciter/$a.mp3"
    echo "file 'mp3/${reciter}_$a.mp3'" >> "$list"
  done
  ffmpeg -loglevel error -y -f concat -safe 0 -i "$list" -ac 1 -ar 16000 -sample_fmt s16 "clips/$name.wav"
  rm "$list"
  echo "clips/$name.wav"
}
clip fatiha-alafasy Alafasy_128kbps 001001 001002 001003 001004 001005 001006 001007
clip fatiha-skip4-alafasy Alafasy_128kbps 001001 001002 001003 001005 001006 001007
clip kursi-alafasy Alafasy_128kbps 002255
clip ikhlas-husary Husary_128kbps 112001 112002 112003 112004
clip mulk1-5-skip3-husary Husary_128kbps 067001 067002 067004 067005
