/// A simulated engine, for building and demoing the screens without the Rust engine.
///
/// It walks through a passage word by word and emits the events the real engine would: an `acquiring` phase, locked
/// positions every 300-700 ms, levels about ten times a second, and scripted mistakes (an omission that is suspected,
/// then due, then confirmed; a wrong word the reciter corrects, which ends `resolved`; a skipped passage).
library;

import 'dart:async';
import 'dart:math';

import 'package:shared_preferences/shared_preferences.dart';
import 'package:waiya/data/quran.dart';
import 'package:waiya/engine/recitation.dart';

/// Fake-only: where free recitation should "be heard". The real engine finds the place itself.
abstract interface class StartHintable {
  WordRef? get startHint;
  set startHint(WordRef? value);
}

/// Which mistakes the simulated reciter makes.
class FakeScript {
  const FakeScript({this.omission = true, this.selfCorrection = true, this.skip = true});

  /// No mistakes at all.
  const FakeScript.clean() : omission = false, selfCorrection = false, skip = false;

  final bool omission;
  final bool selfCorrection;
  final bool skip;
}

class FakeRecitationEngine implements RecitationEngine, StartHintable {
  FakeRecitationEngine({
    this.seed = 7,
    this.speed = 1,
    this.prepareDuration = const Duration(seconds: 3),
    this.script = const FakeScript(),
    this.failPrepareTimes = 0,
    this.maxWords = 450,
    this._quran,
  });

  static const _readyKey = 'fake_engine_ready';
  static const modelBytes = 25 * 1000 * 1000;
  static const referenceBytes = 8 * 1000 * 1000;

  final int seed;

  /// Playback speed: 1 is real time; tests use a large value.
  final double speed;
  final Duration prepareDuration;
  final FakeScript script;

  /// Makes the first calls to [prepare] fail midway, to show the retry.
  int failPrepareTimes;
  final int maxWords;
  QuranData? _quran;
  bool? _ready;

  @override
  Future<void> warmUp() async {}

  @override
  Future<DemoSession> startDemo(DemoRecitation demo) async {
    final inner = await start(passage: demo.passage);
    return _FakeDemoSession(inner, Duration(milliseconds: (demo.ayahs.length * 4500 / speed).round()));
  }

  @override
  WordRef? startHint;

  @override
  Future<bool> get isReady async {
    if (_ready != null) return _ready!;
    try {
      final p = await SharedPreferences.getInstance();
      return _ready = p.getBool(_readyKey) ?? false;
    } catch (_) {
      return _ready = false;
    }
  }

  @override
  Stream<PrepareProgress> prepare() async* {
    if (await isReady) return;
    const total = modelBytes + referenceBytes;
    const steps = 50;
    final stepDelay = Duration(microseconds: prepareDuration.inMicroseconds ~/ steps ~/ max(speed, 1));
    final failAt = failPrepareTimes > 0 ? steps ~/ 2 : -1;
    if (failPrepareTimes > 0) failPrepareTimes--;
    for (var i = 1; i <= steps; i++) {
      await Future<void>.delayed(stepDelay);
      if (i == failAt) throw Exception('Could not reach the download server. Check your connection.');
      final done = (total * i / steps).round();
      yield done <= modelBytes
          ? PrepareProgress(stage: 'model', doneBytes: done, totalBytes: modelBytes)
          : PrepareProgress(stage: 'reference', doneBytes: done - modelBytes, totalBytes: referenceBytes);
    }
    _ready = true;
    try {
      (await SharedPreferences.getInstance()).setBool(_readyKey, true);
    } catch (_) {}
  }

  /// Forgets that the download happened (the Developer page uses it to replay the first launch).
  Future<void> reset() async {
    _ready = false;
    (await SharedPreferences.getInstance()).remove(_readyKey);
  }

  @override
  Future<RecitationSession> start({Passage? passage}) async {
    final quran = _quran ??= await QuranData.load();
    final words = <WordRef>[];
    if (passage != null) {
      for (var a = passage.fromAyah; a <= passage.toAyah; a++) {
        final n = quran.ayahWords(passage.surah, a).length;
        for (var w = 1; w <= n; w++) {
          words.add(WordRef(passage.surah, a, w));
        }
      }
    } else {
      final hint = startHint ?? const WordRef(1, 1, 1);
      final ayahs = quran.ayahs(hint.surah);
      for (var a = hint.ayah; a <= ayahs.length && words.length < maxWords; a++) {
        for (var w = a == hint.ayah ? hint.word : 1; w <= ayahs[a - 1].length; w++) {
          words.add(WordRef(hint.surah, a, w));
        }
      }
    }
    final tl = _buildTimeline(words, passage != null, Random(seed));
    return _FakeSession(tl, speed: speed, rng: Random(seed + 1));
  }

  _Timeline _buildTimeline(List<WordRef> seq, bool memorization, Random rng) {
    final events = <RecitationEvent>[];
    final windows = <(int, int)>[];
    var t = 0;
    // About a second of "finding your place".
    for (; t < 1000; t += 250) {
      events.add(PositionUpdate(timeMs: t, state: TrackerState.acquiring));
    }
    final n = seq.length;
    final long = n >= 30;
    final omit = script.omission && long ? 5 + rng.nextInt(4) : -1;
    final fix = script.selfCorrection && long ? (omit < 0 ? 5 : omit + 8) + rng.nextInt(3) : -1;
    final skipAt = script.skip && n >= 50 ? (fix < 0 ? 10 : fix + 9) + rng.nextInt(4) : -1;
    const skipLen = 4;
    var idCounter = 0;
    final riders = <int, List<MistakeUpdate Function(int)>>{};
    int dt() => 300 + rng.nextInt(400);
    WordRef? expectedAfter(int i) => memorization && i + 1 < n ? seq[i + 1] : null;

    for (var i = 0; i < n; i++) {
      final start = t;
      t += dt();
      if (i == omit) {
        // Not recited. The checker suspects it on the next word, it falls due after that, then is confirmed.
        final id = 'm${++idCounter}';
        MistakeUpdate Function(int) m(MistakeState s, {bool due = false}) =>
            (at) => MistakeUpdate(
              timeMs: at,
              id: id,
              state: s,
              kind: MistakeKind.omittedWord,
              location: seq[i],
              expected: 'w',
              confidence: 0.8,
              due: due,
            );
        // These ride on the position events of the words after the missing one.
        riders[i + 1] = [m(MistakeState.suspected)];
        riders[i + 2] = [m(MistakeState.suspected, due: true)];
        riders[i + 4] = [m(MistakeState.confirmed, due: true)];
        t = start; // no time spent on the missing word
        continue;
      }
      if (i == fix) {
        final id = 'm${++idCounter}';
        events.add(
          MistakeUpdate(
            timeMs: start + 200,
            id: id,
            state: MistakeState.suspected,
            kind: MistakeKind.wrongWord,
            location: seq[i],
            expected: 'a',
            observed: 'b',
            confidence: 0.7,
            due: true,
          ),
        );
        t = start + 900; // a pause, then the word said again properly
        events.add(
          MistakeUpdate(
            timeMs: t,
            id: id,
            state: MistakeState.resolved,
            kind: MistakeKind.wrongWord,
            location: seq[i],
            confidence: 0.9,
          ),
        );
      }
      if (i == skipAt) {
        // Jump ahead: [skipAt, skipAt+skipLen) never recited.
        final id = 'm${++idCounter}';
        final after = min(i + skipLen, n - 1);
        events.add(
          MistakeUpdate(
            timeMs: t,
            id: id,
            state: MistakeState.confirmed,
            kind: MistakeKind.skippedPassage,
            location: seq[i],
            confidence: 0.9,
          ),
        );
        windows.add((t - 250, t));
        events.add(
          PositionUpdate(
            timeMs: t,
            state: TrackerState.locked,
            word: seq[after],
            spanStart: seq[after],
            expected: expectedAfter(after),
            confidence: 0.85,
          ),
        );
        i = after;
        continue;
      }
      windows.add((max(start, t - 260), t));
      events.add(
        PositionUpdate(
          timeMs: t,
          state: TrackerState.locked,
          word: seq[i],
          spanStart: seq[i],
          expected: expectedAfter(i),
          confidence: 0.9,
        ),
      );
      for (final make in riders[i] ?? const <MistakeUpdate Function(int)>[]) {
        events.add(make(t));
      }
    }
    return _Timeline(events, windows);
  }
}

class _Timeline {
  _Timeline(this.events, this.windows);
  final List<RecitationEvent> events;

  /// Spans where the reciter is audibly speaking a word.
  final List<(int, int)> windows;
}

class _FakeSession implements RecitationSession {
  _FakeSession(this._tl, {required this._speed, required this._rng}) {
    _controller = StreamController<RecitationEvent>(onListen: _begin, onCancel: _end);
  }

  static const _stepMs = 100;

  final _Timeline _tl;
  final Random _rng;
  final double _speed;
  late final StreamController<RecitationEvent> _controller;
  Timer? _timer;
  int _now = 0;
  int _next = 0;
  var _windowIdx = 0;
  bool _stopped = false;
  WordRef? _lastWord;
  final Map<String, MistakeUpdate> _open = {};
  final List<MistakeUpdate> _confirmed = [];
  double _level = -70;

  @override
  Stream<RecitationEvent> get events => _controller.stream;

  void _begin() {
    final period = Duration(microseconds: (_stepMs * 1000 / _speed).round());
    _timer = Timer.periodic(period, (_) => _tick());
  }

  void _end() => _timer?.cancel();

  void _tick() {
    if (_stopped) return;
    _now += _stepMs;
    while (_next < _tl.events.length && _tl.events[_next].timeMs <= _now) {
      _emit(_tl.events[_next++]);
    }
    // A natural-looking envelope: syllable ripples inside word windows, a quiet floor between them.
    while (_windowIdx < _tl.windows.length && _tl.windows[_windowIdx].$2 < _now) {
      _windowIdx++;
    }
    var target = -64 + _rng.nextDouble() * 5;
    if (_windowIdx < _tl.windows.length) {
      final (a, b) = _tl.windows[_windowIdx];
      if (_now >= a) {
        final f = (_now - a) / max(1, b - a);
        target = -34 + 13 * sin(f * pi) + 6 * sin(f * 9 * pi) + (_rng.nextDouble() - 0.5) * 4;
      }
    }
    _level += (target - _level) * 0.6;
    _controller.add(LevelUpdate(timeMs: _now, db: _level.clamp(-100, 0).toDouble()));
  }

  void _emit(RecitationEvent e) {
    if (e is PositionUpdate && e.word != null) _lastWord = e.word;
    if (e is MistakeUpdate) {
      switch (e.state) {
        case MistakeState.suspected:
          _open[e.id] = e;
        case MistakeState.confirmed:
          _open.remove(e.id);
          _confirmed.add(e);
        case MistakeState.resolved || MistakeState.uncertain:
          _open.remove(e.id);
      }
    }
    _controller.add(e);
  }

  @override
  Future<SessionSummary> stop() async {
    if (!_stopped) {
      _stopped = true;
      _timer?.cancel();
      // The engine decides every open mistake: a suspected omission still owed is confirmed.
      for (final m in _open.values.toList()) {
        if (m.state == MistakeState.suspected && m.due) {
          final c = MistakeUpdate(
            timeMs: _now,
            id: m.id,
            state: MistakeState.confirmed,
            kind: m.kind,
            location: m.location,
            expected: m.expected,
            due: true,
          );
          _confirmed.add(c);
          _controller.add(c);
        }
      }
      _open.clear();
      if (!_controller.isClosed) await _controller.close();
    }
    return SessionSummary(
      mistakes: List.of(_confirmed),
      duration: Duration(milliseconds: _now),
      lastWord: _lastWord,
    );
  }
}

/// The simulated engine's demo: its usual walk through the passage, "finished" after about as long as the audio.
class _FakeDemoSession implements DemoSession {
  _FakeDemoSession(this._inner, Duration length) {
    _timer = Timer(length, () => _finished.isCompleted ? null : _finished.complete());
  }

  final RecitationSession _inner;
  final _finished = Completer<void>();
  late final Timer _timer;

  @override
  Stream<RecitationEvent> get events => _inner.events;

  @override
  Future<void> get finished => _finished.future;

  @override
  Future<SessionSummary> stop() {
    _timer.cancel();
    if (!_finished.isCompleted) _finished.complete();
    return _inner.stop();
  }
}
