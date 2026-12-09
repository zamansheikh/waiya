#!/bin/sh
# Downloads Microsoft's official ONNX Runtime 1.30.0 for macOS (arm64) into .ort/, for the CLI and desktop tests.
# The sha256 is GitHub's digest of the release asset. Android gets ONNX Runtime from Maven (android/app/build.gradle.kts).
set -eu
ver=1.30.0
sha=6ebb5062a934537c352937821f9fe9718e7de1a2db1122a93dd363ffd53a7012
dir=$(dirname "$0")/../.ort
lib="$dir/libonnxruntime.$ver.dylib"
[ -f "$lib" ] && { echo "$lib"; exit 0; }
mkdir -p "$dir"
tgz="$dir/onnxruntime-osx-arm64-$ver.tgz"
curl -fsSL --retry 3 -o "$tgz" "https://github.com/microsoft/onnxruntime/releases/download/v$ver/onnxruntime-osx-arm64-$ver.tgz"
got=$(shasum -a 256 "$tgz" | cut -d' ' -f1)
[ "$got" = "$sha" ] || { rm -f "$tgz"; echo "sha256 mismatch ($got)" >&2; exit 1; }
tar -xzf "$tgz" -C "$dir" "onnxruntime-osx-arm64-$ver/lib/libonnxruntime.$ver.dylib"
mv "$dir/onnxruntime-osx-arm64-$ver/lib/libonnxruntime.$ver.dylib" "$lib"
rm -rf "$tgz" "$dir/onnxruntime-osx-arm64-$ver"
echo "$lib"
