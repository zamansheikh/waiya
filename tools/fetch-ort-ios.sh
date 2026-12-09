#!/bin/sh
# Puts Microsoft's ONNX Runtime 1.30.0 for iOS (a static xcframework: device arm64, simulator arm64/x86_64) at
# rust_builder/ios/Frameworks/onnxruntime.xcframework, where the bridge's podspec vendors it and crates/tilawa-ort
# links it (ORT_IOS_XCFWK_PATH). Run it once before the first iOS build.
#
# It comes from Microsoft's official NuGet package Microsoft.ML.OnnxRuntime 1.30.0, checked against the SHA-512 in
# NuGet's catalog. The usual source, the onnxruntime-c CocoaPod, downloads from download.onnxruntime.ai, which has
# been unreachable since at least 30 November 2026.
set -eu
ver=1.30.0
sha512=xTgo+P2WWI1BrKQb91+G8YR1s/SFH07xZuc42kdgS2I6GLGOAKnMVhFqCk7nmce6L6ajho8wAcqixYAiwfE79g==
root=$(cd "$(dirname "$0")/.." && pwd)
dest=$root/rust_builder/ios/Frameworks
[ -d "$dest/onnxruntime.xcframework" ] && { echo "$dest/onnxruntime.xcframework"; exit 0; }
work=$root/.ort/nuget
mkdir -p "$work" "$dest"
pkg=$work/microsoft.ml.onnxruntime.$ver.nupkg
if [ ! -f "$pkg" ] || [ "$(openssl dgst -sha512 -binary "$pkg" | base64)" != "$sha512" ]; then
  curl -fsSL --retry 3 -o "$pkg" "https://api.nuget.org/v3-flatcontainer/microsoft.ml.onnxruntime/$ver/microsoft.ml.onnxruntime.$ver.nupkg"
  got=$(openssl dgst -sha512 -binary "$pkg" | base64)
  [ "$got" = "$sha512" ] || { rm -f "$pkg"; echo "SHA-512 mismatch ($got)" >&2; exit 1; }
fi
unzip -q -o -d "$work" "$pkg" runtimes/ios/native/onnxruntime.xcframework.zip
unzip -q -o -d "$dest" "$work/runtimes/ios/native/onnxruntime.xcframework.zip"
rm -rf "$work/runtimes"
echo "$dest/onnxruntime.xcframework"
