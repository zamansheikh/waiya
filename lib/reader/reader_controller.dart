import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:waiya/data/quran.dart';
import 'package:waiya/engine/fake_engine.dart';
import 'package:waiya/engine/recitation.dart';

/// How a word is marked as a mistake.
enum MarkKind { none, confirmed, owed, skipped }

/// What one word looks like. Each word listens to its own [ValueListenable] of this, so an event rebuilds the few
/// words it touches, never the page.
@immutable
class WordVisual {
  const WordVisual({
    this.recited = false,
    this.current = false,
    this.mark = MarkKind.none,
    this.pending = false,
    this.hidden = false,
    this.listening = false,
  });

  /// Heard in this session.
  final bool recited;

  /// The word just recited.
  final bool current;
  final MarkKind mark;

  /// In a session and not heard yet: shown muted.
  final bool pending;

  /// Hifz mode: the word is hidden until it is recited.
  final bool hidden;

  /// In the ayah being played aloud.
  final bool listening;

  @override
  bool operator ==(Object other) =>
      other is WordVisual &&
      other.recited == recited &&
      other.current == current &&
      other.mark == mark &&
      other.pending == pending &&
      other.hidden == hidden &&
      other.listening == listening;

  @override
  int get hashCode => Object.hash(recited, current, mark, pending, hidden, listening);

  @override
  String toString() =>
      'WordVisual(recited: $recited, current: $current, mark: $mark, pending: $pending, hidden: $hidden, '
      'listening: $listening)';
}

/// A run of ayahs laid out as one paragraph of words.
class Chunk {
  const Chunk(this.fromAyah, this.toAyah);
  final int fromAyah;
  final int toAyah;
}

/// Where each word of a surah sits: a flat index from 0, and the paragraphs the text is cut into (so a long surah
/// builds lazily, a paragraph at a time).
class SurahLayout {
  SurahLayout(this.quran, this.surah, {int wordsPerChunk = 55}) {
    final ayahs = quran.ayahs(surah);
    var total = 0;
    var inChunk = 0;
    var from = 1;
    for (var a = 1; a <= ayahs.length; a++) {
      ayahStarts.add(total);
      total += ayahs[a - 1].length;
      inChunk += ayahs[a - 1].length;
      if (inChunk >= wordsPerChunk || a == ayahs.length) {
        chunks.add(Chunk(from, a));
        from = a + 1;
        inChunk = 0;
      }
    }
    wordCount = total;
  }

  final QuranData quran;
  final int surah;
  final List<int> ayahStarts = [];
  final List<Chunk> chunks = [];
  late final int wordCount;

  int get ayahCount => ayahStarts.length;

  int index(int ayah, int word) => ayahStarts[ayah - 1] + word - 1;

  int? indexOf(WordRef r) => r.surah == surah && r.ayah >= 1 && r.ayah <= ayahCount ? index(r.ayah, r.word) : null;

  WordRef ref(int idx) {
    var lo = 0;
    var hi = ayahStarts.length - 1;
    while (lo < hi) {
      final mid = (lo + hi + 1) >> 1;
      if (ayahStarts[mid] <= idx) {
        lo = mid;
      } else {
        hi = mid - 1;
      }
    }
    return WordRef(surah, lo + 1, idx - ayahStarts[lo] + 1);
  }

  int chunkOfAyah(int ayah) => chunks.indexWhere((c) => ayah >= c.fromAyah && ayah <= c.toAyah);

  int ayahEndIndex(int ayah) => ayahStarts[ayah - 1] + quran.ayahWords(surah, ayah).length - 1;
}

enum ReaderPhase { idle, starting, listening, stopping }

class _Range {
  _Range(this.start, this.end, this.kind);
  int start;
  int end;
  final MarkKind kind;
}

/// The reader's state: which words are recited, current, marked or hidden, driven by a recitation session's events.
class ReaderController extends ChangeNotifier {
  ReaderController({required this.quran, required this.engine, required int surah, this.onPlace}) {
    _layout = SurahLayout(quran, surah);
  }

  final QuranData quran;
  final RecitationEngine engine;

  /// Called with the place the reciter reached, for "Continue".
  final void Function(WordRef place)? onPlace;

  late SurahLayout _layout;
  SurahLayout get layout => _layout;
  int get surah => _layout.surah;

  /// The memorization range, or null for free recitation.
  Passage? _passage;
  Passage? get passage => _passage;

  bool _hifz = false;
  bool get hifz => _hifz;

  /// An ayah the view should scroll to after the next rebuild (a new surah, a tapped mistake).
  int? scrollToAyah;

  /// Called after the reciter's settled place moves to [WordRef]: the view brings it into sight.
  void Function(WordRef word)? onCurrentChanged;

  /// Whether a word is on screen now, answered by the view. A guess lights only words the reciter is looking at.
  bool Function(int idx)? isInView;

  final ValueNotifier<ReaderPhase> phase = ValueNotifier(ReaderPhase.idle);

  /// What to tell the reciter about the search, steadier than the engine's own state (see [_showState]).
  final ValueNotifier<TrackerState?> tracker = ValueNotifier(null);
  final ValueNotifier<double> level = ValueNotifier(-100);
  final ValueNotifier<Duration> elapsed = ValueNotifier(Duration.zero);

  bool get sessionActive => phase.value == ReaderPhase.listening || phase.value == ReaderPhase.starting;

  final Set<int> _recited = {};

  /// The words of [_recited] lit while the place was still a guess (not `locked`): taken down again if the reciter turns
  /// out to be elsewhere.
  final Set<int> _guessed = {};

  /// The engine has been sure of the place at least once in this session.
  bool _settled = false;

  /// A guess was shown and proved wrong: no other is shown before the place is settled, so the page can't flicker
  /// between them.
  bool _guessFailed = false;
  int? _current;
  int? _lastIdx;
  final Map<int, MarkKind> _marks = {};
  final Map<String, MistakeUpdate> _shown = {};
  final Map<String, _Range> _ranges = {};
  final Map<int, ValueNotifier<WordVisual>> _notifiers = {};

  RecitationSession? _session;
  StreamSubscription<RecitationEvent>? _sub;
  Timer? _clock;
  DateTime? _startedAt;
  Completer<void>? _drained;
  SessionSummary? lastSummary;

  int get recitedCount => _recited.length;
  int get shownMistakeCount => _shown.length;

  /// The mistake on a word, if one is shown.
  MistakeUpdate? mistakeAt(int idx) {
    for (final e in _shown.entries) {
      final r = _ranges[e.key];
      if (r != null && idx >= r.start && idx <= r.end) return e.value;
    }
    return null;
  }

  WordRef? get currentWord => _current == null ? null : _layout.ref(_current!);

  // --- views ---

  ValueListenable<WordVisual> visualOf(int idx) => _notifiers.putIfAbsent(idx, () => ValueNotifier(_compute(idx)));

  WordVisual _compute(int idx) {
    final recited = _recited.contains(idx);
    final mark = _marks[idx] ?? MarkKind.none;
    final p = _passage;
    final inPassage = p != null && idx >= _passageStart && idx <= _passageEnd;
    return WordVisual(
      recited: recited,
      current: idx == _current,
      mark: mark,
      pending: sessionActive && !recited && (p == null || inPassage),
      hidden: _hifz && inPassage && !recited && mark == MarkKind.none,
      listening: _listening != null && idx >= _layout.index(_listening!, 1) && idx <= _layout.ayahEndIndex(_listening!),
    );
  }

  int? _listening;

  /// The ayah of this surah being played aloud, or null.
  int? get listeningAyah => _listening;

  /// Marks [ayah]'s words as the one being played aloud (null: none).
  void setListening(int? ayah) {
    if (ayah == _listening) return;
    final old = _listening;
    _listening = ayah;
    for (final a in [old, ayah]) {
      if (a == null || a < 1 || a > _layout.ayahCount) continue;
      for (var i = _layout.index(a, 1); i <= _layout.ayahEndIndex(a); i++) {
        _refresh(i);
      }
    }
  }

  int get _passageStart => _passage == null ? 0 : _layout.index(_passage!.fromAyah, 1);
  int get _passageEnd => _passage == null ? 0 : _layout.ayahEndIndex(_passage!.toAyah);

  void _refresh(int idx) {
    final n = _notifiers[idx];
    if (n != null) n.value = _compute(idx);
  }

  void _refreshAll() {
    for (final e in _notifiers.entries) {
      e.value.value = _compute(e.key);
    }
  }

  // --- configuration ---

  void setHifz(bool v) {
    if (_hifz == v) return;
    _hifz = v;
    // Hifz outside a session starts from a clean page: the last session's recited words would otherwise show.
    if (v && !sessionActive) _clearProgress();
    _refreshAll();
    notifyListeners();
  }

  /// Selects the memorization range (null: free recitation).
  void setPassage(Passage? p) {
    _passage = p;
    if (_hifz && !sessionActive) _clearProgress();
    _refreshAll();
    notifyListeners();
  }

  /// Shows another surah (free recitation moved on, or the user picked one). Clears what the old one marked.
  void showSurah(int s, {int? focusAyah}) {
    if (s == surah) {
      scrollToAyah = focusAyah;
      notifyListeners();
      return;
    }
    _layout = SurahLayout(quran, s);
    _notifiers.clear();
    _recited.clear();
    _guessed.clear();
    _marks.clear();
    _shown.clear();
    _ranges.clear();
    _current = null;
    _lastIdx = null;
    if (_passage != null && _passage!.surah != s) _passage = null;
    scrollToAyah = focusAyah;
    notifyListeners();
  }

  void _clearProgress() {
    _recited.clear();
    _guessed.clear();
    _marks.clear();
    _shown.clear();
    _ranges.clear();
    _current = null;
    _lastIdx = null;
  }

  // --- the session ---

  Future<void> start({WordRef? focus}) async {
    if (phase.value != ReaderPhase.idle) return;
    _clearProgress();
    _settled = false;
    _guessFailed = false;
    tracker.value = TrackerState.acquiring;
    elapsed.value = Duration.zero;
    level.value = -100;
    phase.value = ReaderPhase.starting;
    _refreshAll();
    try {
      if (engine case final StartHintable h) {
        h.startHint = _passage == null ? (focus ?? WordRef(surah, 1, 1)) : null;
      }
      _session = await engine.start(passage: _passage);
    } catch (_) {
      phase.value = ReaderPhase.idle;
      tracker.value = null;
      _refreshAll();
      rethrow;
    }
    _drained = Completer<void>();
    _sub = _session!.events.listen(handle, onDone: () => _drained?.complete());
    _startedAt = DateTime.now();
    _clock = Timer.periodic(const Duration(milliseconds: 500), (_) {
      elapsed.value = DateTime.now().difference(_startedAt!);
    });
    phase.value = ReaderPhase.listening;
  }

  Future<SessionSummary?> stop() async {
    final session = _session;
    if (session == null || phase.value == ReaderPhase.stopping) return null;
    phase.value = ReaderPhase.stopping;
    _clock?.cancel();
    final summary = await session.stop();
    await _drained?.future.timeout(const Duration(milliseconds: 500), onTimeout: () {});
    await _sub?.cancel();
    _sub = null;
    _session = null;
    tracker.value = null;
    level.value = -100;
    phase.value = ReaderPhase.idle;
    _current = null;
    _refreshAll();
    lastSummary = summary;
    return summary;
  }

  // --- events ---

  void handle(RecitationEvent e) {
    switch (e) {
      case LevelUpdate():
        level.value = e.db;
      case PositionUpdate():
        _onPosition(e);
      case MistakeUpdate():
        _onMistake(e);
    }
  }

  void _onPosition(PositionUpdate p) {
    _showState(p.state);
    for (final w in p.withdrawn) {
      final i = _layout.indexOf(w);
      if (i != null && _recited.remove(i)) _refresh(i);
    }
    // Until the engine is sure, the page stays where it is: a few words can fit many surahs, and the best of them changes
    // from word to word.
    if (p.state != TrackerState.locked) return _onGuess(p);
    _settled = true;
    final word = p.word;
    if (word == null) return;
    if (word.surah != surah) {
      if (_passage != null) return _dropGuesses();
      showSurah(word.surah, focusAyah: word.ayah);
    }
    final idx = _layout.indexOf(word);
    if (idx == null) return;
    final start = _runStart(p.spanStart, idx);
    _dropGuesses(keepFrom: start, keepTo: idx);
    final guessed = _guessed.isNotEmpty;
    _guessed.clear();
    final old = _current;
    _current = idx;
    _lastIdx = idx;
    // Every word of the run, not just the last: one the engine wasn't sure of has no event of its own.
    for (var i = start; i <= idx; i++) {
      if (_recited.add(i) || i == idx) _refresh(i);
    }
    if (old != null && old != idx) _refresh(old);
    if (old != idx || guessed) onCurrentChanged?.call(word);
    // A skipped passage ends where the reciter turned up again.
    for (final entry in _ranges.entries) {
      final r = entry.value;
      if (r.kind == MarkKind.skipped && r.start < idx && r.end < idx - 1 && r.end == r.start) {
        _setRange(entry.key, r.start, idx - 1, MarkKind.skipped);
      }
    }
    onPlace?.call(word);
  }

  /// Before the place is settled: lights the words only if one of the places that fit is on screen, and never moves the
  /// page. In hifz mode nothing is uncovered on a guess. After the first settled place, words wait for the next one.
  void _onGuess(PositionUpdate p) {
    if (_settled || _guessFailed || _hifz) return _dropGuesses();
    final places = p.places.isNotEmpty
        ? p.places
        : [if (p.word != null) (start: p.spanStart ?? p.word!, word: p.word!)];
    (int, int)? shown;
    for (final place in places) {
      final idx = _layout.indexOf(place.word);
      if (idx == null || (_passage != null && (idx < _passageStart || idx > _passageEnd))) continue;
      final start = _runStart(place.start, idx);
      if (_guessed.isEmpty) {
        final inView = isInView;
        if (inView != null && !(inView(start) && inView(idx))) continue;
      } else if (!_guessed.any((i) => i >= start && i <= idx)) {
        continue; // Another place than the one shown.
      }
      shown = (start, idx);
      break;
    }
    if (shown == null) {
      _guessFailed = _guessed.isNotEmpty;
      return _dropGuesses();
    }
    final (start, idx) = shown;
    _dropGuesses(keepFrom: start, keepTo: idx);
    final old = _current;
    _current = idx;
    for (var i = start; i <= idx; i++) {
      if (_recited.add(i)) _guessed.add(i);
      _refresh(i);
    }
    if (old != null && old != idx) _refresh(old);
  }

  /// The engine's state changes with every sound while it searches; the reciter is told only what matters to them. Before
  /// the place is first settled nothing is "lost", and "several places match" stays until one is found.
  void _showState(TrackerState s) {
    if (s == TrackerState.locked) {
      tracker.value = s;
    } else if (tracker.value == TrackerState.ambiguous) {
      if (_settled && s == TrackerState.lost) tracker.value = s;
    } else {
      tracker.value = s == TrackerState.lost && !_settled ? TrackerState.acquiring : s;
    }
  }

  /// Where the run that ends at [idx] starts on this page: one that came in from an earlier surah starts at the top.
  int _runStart(WordRef? from, int idx) {
    if (from == null) return idx;
    if (from.surah < surah) return 0;
    final i = _layout.indexOf(from);
    return i == null || i > idx ? idx : i;
  }

  /// Takes down the guessed words outside [keepFrom]..[keepTo] (all of them without a range).
  void _dropGuesses({int keepFrom = 0, int keepTo = -1}) {
    for (final i in _guessed.where((i) => i < keepFrom || i > keepTo).toList()) {
      _guessed.remove(i);
      _recited.remove(i);
      if (_current == i) _current = null;
      _refresh(i);
    }
  }

  void _onMistake(MistakeUpdate m) {
    final idx = _layout.indexOf(m.location);
    if (idx == null) return;
    if (!m.shown) {
      _shown.remove(m.id);
      _clearRange(m.id);
      return;
    }
    _shown[m.id] = m;
    final kind = m.kind == MistakeKind.skippedPassage
        ? MarkKind.skipped
        : m.state == MistakeState.confirmed
        ? MarkKind.confirmed
        : MarkKind.owed;
    var end = idx;
    if (kind == MarkKind.skipped && _lastIdx != null && _lastIdx! > idx) end = _lastIdx! - 1;
    _setRange(m.id, idx, end, kind);
  }

  void _setRange(String id, int start, int end, MarkKind kind) {
    final old = _ranges[id];
    _ranges[id] = _Range(start, end, kind);
    if (old != null) _recomputeMarks(old.start, old.end);
    _recomputeMarks(start, end);
  }

  void _clearRange(String id) {
    final old = _ranges.remove(id);
    if (old != null) _recomputeMarks(old.start, old.end);
  }

  void _recomputeMarks(int start, int end) {
    for (var i = start; i <= end; i++) {
      var best = MarkKind.none;
      for (final r in _ranges.values) {
        if (i >= r.start && i <= r.end) best = _stronger(best, r.kind);
      }
      if (best == MarkKind.none) {
        _marks.remove(i);
      } else {
        _marks[i] = best;
      }
      _refresh(i);
    }
  }

  static MarkKind _stronger(MarkKind a, MarkKind b) {
    int rank(MarkKind k) => switch (k) {
      MarkKind.none => 0,
      MarkKind.skipped => 1,
      MarkKind.owed => 2,
      MarkKind.confirmed => 3,
    };
    return rank(b) > rank(a) ? b : a;
  }

  @override
  void dispose() {
    _clock?.cancel();
    _sub?.cancel();
    final s = _session;
    if (s != null) unawaited(s.stop());
    super.dispose();
  }
}
