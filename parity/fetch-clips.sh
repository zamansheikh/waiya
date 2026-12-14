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
# A reciter who goes elsewhere in the middle of a session: al-Fatiha 2, a short silence, then Ayat al-Kursi from its word 26
# on (integration_test/engine_clip_test.dart: the words said before the engine finds the new place must light too).
[ -f clips/jump-kursi26-alafasy.wav ] || {
  ffmpeg -loglevel error -y -i clips/mp3/Alafasy_128kbps_001002.mp3 -i clips/kursi-alafasy.wav -filter_complex \
    "[0]aresample=16000,aformat=channel_layouts=mono,apad=pad_dur=0.7[a];\
[1]atrim=24.41,asetpts=N/SR/TB,afade=in:d=0.025[b];[a][b]concat=n=2:v=0:a=1" \
    -ac 1 -ar 16000 -sample_fmt s16 clips/jump-kursi26-alafasy.wav
  echo clips/jump-kursi26-alafasy.wav
}
