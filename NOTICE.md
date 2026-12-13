# Notices

## Tilawa

`crates/tilawa-engine` is a port of the Tilawa engine, `@tilawa/core`
(https://github.com/yazinsai/tilawa), which is under the MIT License:

```
MIT License

Copyright (c) 2026 yazinsai

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## ONNX Runtime

The app ships ONNX Runtime by Microsoft (https://github.com/microsoft/onnxruntime): the onnxruntime-android package
on Android and the onnxruntime.xcframework from the Microsoft.ML.OnnxRuntime package on iOS. It is under the MIT
License, Copyright (c) Microsoft Corporation. Its third-party notices ship with those packages
(ThirdPartyNotices.txt) and must reach the app's credits page with the rest.

## Amiri

The app icon's letter is drawn with the Amiri font (https://github.com/aliftype/amiri), Copyright the Amiri Project
Authors, under the SIL Open Font License 1.1: `assets/icon/fonts/OFL-Amiri.txt`.

## Models and data

The app downloads Tilawa's v3 listening model (`tilawa-v3-lite-c16-l256-int8@1`, or the full tier) and its Quran
reference (`ref-v3.json`) from tilawa.dev on first launch; neither is in the repository or the app package. The v3
weights are released by the Tilawa project under **CC BY 4.0** (upstream `docs/model-card.md`), which asks for
attribution. Their training data is listed in upstream's `NOTICE.md` and in each model's manifest
(`trainingSources`); the reference is phonemized from the Tanzil text. The app shows these credits on its Credits page
(`lib/ui/about_pages.dart`).

The pronunciation files in the app (`assets/quran/pronunciation-*.json`) are spelled by `tools/make-pronunciation.py` from
the phonemes in that reference, which `@tilawa/core` (MIT) ships and quran-transcript (MIT) made from the Tanzil text.

## Recitations for listening

When the user listens to an ayah, the app downloads that ayah's recording from EveryAyah
(`https://everyayah.com/data/<reciter>/SSSAAA.mp3`, reciters listed in `lib/engine/ayah_audio.dart`), keeps it in the
app's cache, and credits EveryAyah on the Credits page. No recording is in the repository or the app package. The
app's owner reports (10 December 2026) that EveryAyah permits this use.
