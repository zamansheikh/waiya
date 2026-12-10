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

The app will download Tilawa's models and Quran reference from tilawa.dev. Their training data and credits are listed
in upstream's `NOTICE.md` and in each model's manifest (`trainingSources`); the Quran text derives from Tanzil. The
app must show those credits before any release.
