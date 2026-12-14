import 'dart:async';
import 'dart:io';
import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:path_provider/path_provider.dart';
import 'package:waiya/src/rust/api/engine.dart' as rust_engine;
import 'package:waiya/src/rust/api/models.dart' as rust_models;
import 'package:waiya/src/rust/api/recite.dart' as rust;
import 'package:waiya/src/rust/frb_generated.dart';

/// The real engine on a device, end to end: downloads the model and reference, loads the engine, and streams a real
/// recitation through the same bridge calls the microphone uses (100 ms of 16-bit PCM at a time). The clip is Al-Fatiha
/// with ayah 4 left out (parity/fetch-clips.sh), served from the Mac so recordings stay out of git:
///
///   (cd parity/clips && python3 -m http.server 8765)
///   flutter test integration_test/engine_clip_test.dart -d DEVICE_ID
///
/// The engine must follow to the last word (1:7:9) and confirm a skipped passage at 1:4:1, as upstream does.
void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  setUpAll(() async => await RustLib.init());

  testWidgets('A recitation with a skipped ayah, through the real engine', (tester) async {
    final host = const String.fromEnvironment('CLIP_HOST', defaultValue: '') != ''
        ? const String.fromEnvironment('CLIP_HOST')
        : (Platform.isAndroid ? '10.0.2.2' : '127.0.0.1');
    final wav = await _download('http://$host:8765/fatiha-skip4-alafasy.wav');
    final pcm = _pcm16Of(wav);

    rust_engine.initRuntime(runtimeLibrary: Platform.isAndroid ? 'libonnxruntime.so' : '');
    final appDir = (await getApplicationSupportDirectory()).path;
    final status = await rust_models.prepare(appDir: appDir, tierName: 'lite');
    expect(status.ready, isTrue);
    final loadWatch = Stopwatch()..start();
    await rust.loadEngine(modelDir: status.modelDir, referencePath: status.referencePath, threads: 1);
    loadWatch.stop();

    final recitation = await rust.startRecitation(passage: const rust.PassageDto(surah: 1, fromAyah: 1, toAyah: 7));
    final events = <rust.EngineEventDto>[];
    final done = Completer<void>();
    recitation.events().listen(events.add, onDone: done.complete);

    final watch = Stopwatch()..start();
    const chunk = 3200; // 100 ms
    for (var i = 0; i < pcm.length; i += chunk) {
      recitation.pushPcm16(bytes: pcm.sublist(i, i + chunk > pcm.length ? pcm.length : i + chunk), sampleRate: 16000);
    }
    final mistakes = await recitation.finish();
    await done.future.timeout(const Duration(seconds: 10));
    watch.stop();

    final positions = events.where((e) => e.kind == 'position').toList();
    final last = positions.lastWhere((e) => e.word != null).word!;
    final confirmed = events.where((e) => e.kind == 'checker' && e.checkerState == 'confirmed').toList();
    final seconds = pcm.length / 2 / 16000;
    // ignore: avoid_print
    print(
      'ENGINE ${Platform.operatingSystem}: load ${loadWatch.elapsedMilliseconds} ms; ${seconds.toStringAsFixed(1)} s '
      'of audio in ${watch.elapsedMilliseconds} ms; ${events.length} events; last ${last.surah}:${last.ayah}:'
      '${last.word}; confirmed ${confirmed.map((e) => '${e.errorClass}@${e.location!.surah}:${e.location!.ayah}:${e.location!.word}').join(', ')}',
    );

    expect([last.surah, last.ayah, last.word], [1, 7, 9]);
    expect(mistakes.map((m) => '${m.errorClass}@${m.location!.surah}:${m.location!.ayah}:${m.location!.word}'), [
      'skipped_passage@1:4:1',
    ]);
  }, timeout: const Timeout(Duration(minutes: 10)));

  // Al-Fatiha 2, then Ayat al-Kursi from its word 26 on. The engine finds the new place a word or two late, and the run must
  // still start at the word the reciter started on (crates/tilawa-engine/src/lookback.rs).
  testWidgets('A jump to the middle of an ayah, from its first word', (tester) async {
    final host = const String.fromEnvironment('CLIP_HOST', defaultValue: '') != ''
        ? const String.fromEnvironment('CLIP_HOST')
        : (Platform.isAndroid ? '10.0.2.2' : '127.0.0.1');
    final pcm = _pcm16Of(await _download('http://$host:8765/jump-kursi26-alafasy.wav'));
    final recitation = await rust.startRecitation();
    final events = <rust.EngineEventDto>[];
    final done = Completer<void>();
    recitation.events().listen(events.add, onDone: done.complete);
    for (var i = 0; i < pcm.length; i += 3200) {
      recitation.pushPcm16(bytes: pcm.sublist(i, i + 3200 > pcm.length ? pcm.length : i + 3200), sampleRate: 16000);
    }
    await recitation.finish();
    await done.future.timeout(const Duration(seconds: 10));

    final after = events
        .where((e) => e.kind == 'position' && e.trackerState == 'locked' && e.word!.ayah == 255)
        .toList();
    // ignore: avoid_print
    print(
      'JUMP ${Platform.operatingSystem}: found at word ${after.first.word!.word}; run from word ${after.first.spanStart!.word}; last ${after.last.word!.word}',
    );
    expect(after.first.word!.word, greaterThan(26), reason: 'the clip no longer tests anything');
    expect(after.map((e) => (e.spanStart!.surah, e.spanStart!.ayah, e.spanStart!.word)).toSet(), {(2, 255, 26)});
    expect(after.last.word!.word, 50);
  }, timeout: const Timeout(Duration(minutes: 5)));
}

Future<Uint8List> _download(String url) async {
  final client = HttpClient();
  try {
    final response = await (await client.getUrl(Uri.parse(url))).close();
    if (response.statusCode != 200) throw StateError('$url: HTTP ${response.statusCode}');
    final bytes = BytesBuilder(copy: false);
    await response.forEach(bytes.add);
    return bytes.takeBytes();
  } finally {
    client.close();
  }
}

/// The `data` chunk of a 16-bit PCM WAV.
Uint8List _pcm16Of(Uint8List wav) {
  final view = ByteData.sublistView(wav);
  var o = 12;
  while (o + 8 <= wav.length) {
    final id = String.fromCharCodes(wav.sublist(o, o + 4));
    final size = view.getUint32(o + 4, Endian.little);
    if (id == 'data') return Uint8List.sublistView(wav, o + 8, o + 8 + size);
    o += 8 + size + (size & 1);
  }
  throw StateError('no data chunk');
}
