#!/bin/sh
# Downloads a Tilawa v3 model (manifest + ONNX graph) from tilawa.dev into models/<tier>/, checked against the sha256
# in https://tilawa.dev/v3/manifest.json. Usage: tools/fetch-model.sh [lite|full]   (default lite)
set -eu
tier=${1:-lite}
case $tier in
  lite) id=tilawa-v3-lite-c16-l256-int8
        manifest_sha=4d1d829d57b9488701d7fe700f5e3ef7aa026df7c5053a7da1e67e62e5d840d1
        model_sha=532f6195f75e4801ce4f99797de891debc5dc6bde27d9cfc4d9a8ab87409533a ;;
  full) id=tilawa-v3-full-c16-l256-int8
        manifest_sha=f32d22f578146620486ce3a76525c77f5f268a5f77eb1eb315fde76a6cdbfd3d
        model_sha=411d8e8b2767953c456bb0fe1daa937b7de8631f8e88e8fbed647c3b09c4f6b0 ;;
  *) echo "usage: $0 [lite|full]" >&2; exit 2 ;;
esac
dir=$(dirname "$0")/../models/$tier
mkdir -p "$dir"
fetch() { # file sha256
  if [ -f "$dir/$1" ] && [ "$(shasum -a 256 "$dir/$1" | cut -d' ' -f1)" = "$2" ]; then echo "$tier/$1: already here"; return; fi
  curl -fsSL --retry 3 -o "$dir/$1.part" "https://tilawa.dev/v3/models/$id/1/$1"
  got=$(shasum -a 256 "$dir/$1.part" | cut -d' ' -f1)
  if [ "$got" != "$2" ]; then rm -f "$dir/$1.part"; echo "$tier/$1: sha256 mismatch ($got)" >&2; exit 1; fi
  mv "$dir/$1.part" "$dir/$1"
  echo "$tier/$1: ok"
}
fetch manifest.json "$manifest_sha"
fetch model.onnx "$model_sha"
