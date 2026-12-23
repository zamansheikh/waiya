/// The real engine: the Rust port of upstream's `@tilawa/core` (crates/tilawa-engine) behind flutter_rust_bridge
/// (rust/src/api/recite.rs and models.rs), with the microphone recorded here by the `record` package.
library;

import 'dart:async';
import 'dart:io';
import 'dart:math' as math;
import 'dart:typed_data';

import 'package:path_provider/path_provider.dart';
import 'package:record/record.dart';
import 'package:waiya/engine/recitation.dart';
import 'package:waiya/src/rust/api/engine.dart' as rust_engine;
import 'package:waiya/src/rust/api/models.dart' as rust_models;
import 'package:waiya/src/rust/api/recite.dart' as rust;

class RustRecitationEngine implements RecitationEngine {
  RustRecitationEngine({this.tier = 'lite', this.threads = 1});

  /// Model tier: `lite` (25 MB, phones) or `full` (68 MB).
  final String tier;

  /// ONNX Runtime threads. One keeps results identical to upstream's and is plenty fast (docs/PHASE0.md).
  final int threads;

  static const _sampleRate = 16000;
  String? _appDir;
  Future<void>? _loading;

  Future<String> get _dir async => _appDir ??= (await getApplicationSupportDirectory()).path;

  @override
  Future<bool> get isReady async => rust_models.prepareStatus(appDir: await _dir, tierName: tier).ready;

  @override
  Stream<PrepareProgress> prepare() {
    final out = StreamController<PrepareProgress>();
    () async {
      final dir = await _dir;
      final status = rust_models.prepareStatus(appDir: dir, tierName: tier);
      if (!status.ready) {
        final poll = Timer.periodic(const Duration(milliseconds: 200), (_) {
          final p = rust_models.downloadProgress();
          if (p != null && !out.isClosed) {
            out.add(PrepareProgress(stage: p.stage, doneBytes: p.doneBytes.toInt(), totalBytes: p.totalBytes.toInt()));
          }
        });
        try {
          await rust_models.prepare(appDir: dir, tierName: tier);
        } finally {
          poll.cancel();
        }
      }
      final total = status.missingBytes.toInt();
      if (total > 0) out.add(PrepareProgress(stage: 'reference', doneBytes: total, totalBytes: total));
      await _load();
    }().then(
      (_) => out.close(),
      onError: (Object e, StackTrace s) {
        out.addError(e, s);
        out.close();
      },
    );
    return out.stream;
  }

  /// Loads the model and reference once (they stay loaded for every session).
  Future<void> _load() => _loading ??=
      () async {
        final dir = await _dir;
        final status = rust_models.prepareStatus(appDir: dir, tierName: tier);
        if (!status.ready) throw StateError('The engine is not downloaded yet: call prepare() first');
        // Android carries ONNX Runtime inside the app (the onnxruntime-android AAR), found by name; iOS links it in.
        rust_engine.initRuntime(runtimeLibrary: Platform.isAndroid ? 'libonnxruntime.so' : '');
        await rust.loadEngine(modelDir: status.modelDir, referencePath: status.referencePath, threads: threads);
      }().catchError((Object e) {
        _loading = null;
        throw e;
      });

  @override
  Future<void> warmUp() async {
    try {
      if (await isReady) await _load();
    } catch (_) {
      // start() loads again and reports the error where the reciter sees it.
    }
  }

  @override
  Future<RecitationSession> start({Passage? passage}) async {
    await _load();
    final recorder = AudioRecorder();
    if (!await recorder.hasPermission()) {
      await recorder.dispose();
      throw const MicrophoneDenied();
    }
    final recitation = await rust.startRecitation(
      passage: passage == null
          ? null
          : rust.PassageDto(surah: passage.surah, fromAyah: passage.fromAyah, toAyah: passage.toAyah),
    );
    final session = _RustSession(recitation, recorder);
    await session._begin();
    return session;
  }
}

class _RustSession implements RecitationSession {
  _RustSession(this._recitation, this._recorder);

  final rust.Recitation _recitation;
  final AudioRecorder _recorder;
  final _events = StreamController<RecitationEvent>.broadcast();
  final _stopwatch = Stopwatch();
  StreamSubscription<Uint8List>? _audio;
  StreamSubscription<rust.EngineEventDto>? _engine;
  WordRef? _lastWord;
  int _samples = 0;
  int _lastLevelMs = -1000;
  final _engineDone = Completer<void>();
  Future<SessionSummary>? _stopping;

  @override
  Stream<RecitationEvent> get events => _events.stream;

  Future<void> _begin() async {
    _engine = _recitation.events().listen(
      (e) {
        final event = _map(e);
        if (event is PositionUpdate && event.word != null && event.state == TrackerState.locked) _lastWord = event.word;
        if (event != null && !_events.isClosed) _events.add(event);
      },
      onDone: () => _engineDone.isCompleted ? null : _engineDone.complete(),
      onError: (Object e) => _events.isClosed ? null : _events.addError(e),
    );
    final stream = await _recorder.startStream(
      const RecordConfig(encoder: AudioEncoder.pcm16bits, sampleRate: RustRecitationEngine._sampleRate, numChannels: 1),
    );
    _stopwatch.start();
    _audio = stream.listen((chunk) {
      _recitation.pushPcm16(bytes: chunk, sampleRate: RustRecitationEngine._sampleRate);
      _samples += chunk.length ~/ 2;
      // A level about ten times a second is plenty for the meter, whatever size the recorder's chunks are.
      final ms = _samples * 1000 ~/ RustRecitationEngine._sampleRate;
      if (ms - _lastLevelMs >= 100 && !_events.isClosed) {
        _lastLevelMs = ms;
        _events.add(LevelUpdate(timeMs: ms, db: _levelDb(chunk)));
      }
    });
  }

  @override
  Future<SessionSummary> stop() => _stopping ??= () async {
    // Keep listening a moment: the stop tap often lands on the last syllable, and the microphone runs a little behind.
    // Unheard words at the end of a memorization passage would otherwise count as skipped.
    await Future<void>.delayed(const Duration(milliseconds: 600));
    // Stopping the recorder flushes what it still holds into the stream: wait for that before the engine ends.
    final drained = Completer<void>();
    _audio?.onDone(() => drained.isCompleted ? null : drained.complete());
    await _recorder.stop();
    await drained.future.timeout(const Duration(seconds: 1), onTimeout: () {});
    await _audio?.cancel();
    await _recorder.dispose();
    _stopwatch.stop();
    final mistakes = await _recitation.finish();
    // The engine's last events (decisions made at the end) come through the stream before it closes.
    await _engineDone.future.timeout(const Duration(seconds: 2), onTimeout: () {});
    await _engine?.cancel();
    await _events.close();
    return SessionSummary(
      mistakes: mistakes.map(_map).whereType<MistakeUpdate>().toList(),
      duration: _stopwatch.elapsed,
      lastWord: _lastWord,
    );
  }();

  /// RMS level of 16-bit little-endian PCM, in dB below full scale.
  static double _levelDb(Uint8List bytes) {
    final pcm = bytes.buffer.asByteData(bytes.offsetInBytes, bytes.lengthInBytes);
    final n = bytes.lengthInBytes ~/ 2;
    if (n == 0) return -100;
    var sum = 0.0;
    for (var i = 0; i < n; i++) {
      final s = pcm.getInt16(i * 2, Endian.little) / 32768.0;
      sum += s * s;
    }
    final ms = sum / n;
    return ms <= 0 ? -100 : math.max(-100, 10 * math.log(ms) / math.ln10);
  }
}

WordRef? _word(rust.WordDto? w) => w == null ? null : WordRef(w.surah, w.ayah, w.word);

RecitationEvent? _map(rust.EngineEventDto e) {
  final time = e.timeMs.round();
  switch (e.kind) {
    case 'position':
      return PositionUpdate(
        timeMs: time,
        state: switch (e.trackerState) {
          'locked' => TrackerState.locked,
          'ambiguous' => TrackerState.ambiguous,
          'lost' => TrackerState.lost,
          _ => TrackerState.acquiring,
        },
        word: _word(e.word),
        spanStart: _word(e.spanStart),
        places: [for (final p in e.places) (start: _word(p.start)!, word: _word(p.word)!)],
        expected: _word(e.expected),
        confidence: e.confidence,
        withdrawn: e.withdrawn.map((w) => WordRef(w.surah, w.ayah, w.word)).toList(),
      );
    case 'checker':
      final kind = switch (e.errorClass) {
        'wrong_word' => MistakeKind.wrongWord,
        'omitted_word' => MistakeKind.omittedWord,
        'added_word' => MistakeKind.addedWord,
        'skipped_passage' => MistakeKind.skippedPassage,
        _ => null, // pronunciation classes: not reported in memorization sessions
      };
      final location = _word(e.location);
      if (kind == null || location == null || e.id == null) return null;
      return MistakeUpdate(
        timeMs: time,
        id: e.id!,
        state: switch (e.checkerState) {
          'confirmed' => MistakeState.confirmed,
          'resolved' => MistakeState.resolved,
          'uncertain' => MistakeState.uncertain,
          _ => MistakeState.suspected,
        },
        kind: kind,
        location: location,
        expected: e.expectedPhonemes,
        observed: e.observedPhonemes,
        confidence: e.confidence,
        due: e.due,
      );
  }
  return null;
}
