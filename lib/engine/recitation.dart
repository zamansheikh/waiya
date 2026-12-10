/// What the recitation engine tells the app: the contract between the screens and the engine.
///
/// The real engine (the Rust port of upstream's `@tilawa/core`, reached through flutter_rust_bridge) and the simulated
/// one used while building screens both implement [RecitationEngine]. The types mirror upstream's events
/// (`upstream/tilawa-core-2.2.0/src/engine/events.ts`), keeping what a screen needs.
library;

import 'dart:async';

/// A word of the Quran: surah, ayah and word, all from 1. Words are counted as in the reference text
/// (`ayahs[i].w` in upstream's `ref-v3.json`, the same text the app shows).
class WordRef implements Comparable<WordRef> {
  const WordRef(this.surah, this.ayah, this.word);

  final int surah;
  final int ayah;
  final int word;

  @override
  int compareTo(WordRef other) => surah != other.surah
      ? surah - other.surah
      : ayah != other.ayah
      ? ayah - other.ayah
      : word - other.word;

  bool operator <(WordRef other) => compareTo(other) < 0;
  bool operator <=(WordRef other) => compareTo(other) <= 0;

  @override
  bool operator ==(Object other) =>
      other is WordRef && other.surah == surah && other.ayah == ayah && other.word == word;

  @override
  int get hashCode => Object.hash(surah, ayah, word);

  @override
  String toString() => '$surah:$ayah:$word';
}

/// A memorization passage: the reciter says which ayahs they are about to recite.
class Passage {
  const Passage(this.surah, this.fromAyah, this.toAyah);

  final int surah;
  final int fromAyah;
  final int toAyah;
}

/// Where the tracker stands. `acquiring`: still finding the place. `locked`: following. `ambiguous`: two or more places
/// fit (repeated phrases). `lost`: the reciter moved somewhere it can't follow yet.
enum TrackerState { acquiring, locked, ambiguous, lost }

/// Upstream's `CheckerState`. Show a mistake once it is `confirmed`, or `suspected` with [MistakeUpdate.due] (a word
/// still owed); take it down if the same id later ends `resolved` or `uncertain`. Plain `suspected` is not for display.
enum MistakeState { suspected, confirmed, resolved, uncertain }

/// The memorization mistakes the engine reports.
enum MistakeKind { wrongWord, omittedWord, addedWord, skippedPassage }

sealed class RecitationEvent {
  const RecitationEvent(this.timeMs);

  /// Milliseconds of audio since the session's first sample.
  final int timeMs;
}

/// Where the reciter is (upstream `PositionEvent`).
class PositionUpdate extends RecitationEvent {
  const PositionUpdate({
    required int timeMs,
    required this.state,
    this.word,
    this.spanStart,
    this.expected,
    this.confidence = 0,
    this.withdrawn = const [],
  }) : super(timeMs);

  final TrackerState state;

  /// The word just recited (upstream `observed[0].word`); null while nothing fits.
  final WordRef? word;

  /// Where the run that ends at [word] started (upstream `observed[0].span.start`).
  final WordRef? spanStart;

  /// In a memorization session, the word the reciter should be on.
  final WordRef? expected;

  final double confidence;

  /// Words shown as recited earlier that turned out to be another place: show them as not recited again.
  final List<WordRef> withdrawn;
}

/// A mistake changing state (upstream `CheckerEvent`). The same [id] goes `suspected` first, then ends in one of the
/// other three.
class MistakeUpdate extends RecitationEvent {
  const MistakeUpdate({
    required int timeMs,
    required this.id,
    required this.state,
    required this.kind,
    required this.location,
    this.expected,
    this.observed,
    this.confidence = 0,
    this.due = false,
  }) : super(timeMs);

  final String id;
  final MistakeState state;
  final MistakeKind kind;

  /// The word the mistake is at (for a skipped passage, its first word).
  final WordRef location;

  /// Phonemes expected and heard, when the engine has them.
  final String? expected;
  final String? observed;
  final double confidence;

  /// A suspected omission the reciter has read past: may be shown as a word still owed.
  final bool due;

  /// Whether a screen should show it now (see [MistakeState]).
  bool get shown => state == MistakeState.confirmed || (state == MistakeState.suspected && due);
}

/// The microphone's loudness, a few times a second, for a level meter.
class LevelUpdate extends RecitationEvent {
  const LevelUpdate({required int timeMs, required this.db}) : super(timeMs);

  /// Loudness in dB below full scale, -100 (silence) to 0.
  final double db;
}

/// How far getting ready (the model and reference download on first launch) has come.
class PrepareProgress {
  const PrepareProgress({required this.stage, required this.doneBytes, required this.totalBytes});

  /// What is being fetched: `model` or `reference`.
  final String stage;
  final int doneBytes;
  final int totalBytes;

  double get fraction => totalBytes == 0 ? 0 : doneBytes / totalBytes;
}

/// What a finished session found.
class SessionSummary {
  const SessionSummary({required this.mistakes, required this.duration, this.lastWord});

  /// Every mistake that ended `confirmed`, in order.
  final List<MistakeUpdate> mistakes;
  final Duration duration;

  /// The last word heard, to offer "continue from here".
  final WordRef? lastWord;
}

/// One recitation: listening from [RecitationEngine.start] until [stop].
abstract class RecitationSession {
  /// Position, mistake and level events, in order. Closes after [stop].
  Stream<RecitationEvent> get events;

  /// Stops listening, lets the engine decide every open mistake, and returns what it found.
  Future<SessionSummary> stop();
}

/// A recorded recitation played through the engine instead of the microphone: the in-app demo of how Waiya follows
/// and catches a mistake. The audio is downloaded from everyayah.com when the demo is opened (not shipped in the app).
class DemoRecitation {
  const DemoRecitation({
    required this.passage,
    required this.ayahs,
    required this.reciter,
    required this.everyAyahFolder,
    required this.note,
  });

  /// The memorization session the demo runs.
  final Passage passage;

  /// The ayahs of [passage]'s surah actually played, in order (leaving one out is the demo's mistake).
  final List<int> ayahs;

  final String reciter;

  /// The reciter's folder on everyayah.com (`https://everyayah.com/data/<folder>/SSSAAA.mp3`).
  final String everyAyahFolder;

  /// What the demo leaves out, to show on screen.
  final String note;

  /// Al-Fatiha by Mishary Rashid Alafasy, with ayah 4 left out.
  static const fatihaSkip = DemoRecitation(
    passage: Passage(1, 1, 7),
    ayahs: [1, 2, 3, 5, 6, 7],
    reciter: 'Mishary Rashid Alafasy',
    everyAyahFolder: 'Alafasy_128kbps',
    note: 'Ayah 4 is left out on purpose',
  );
}

/// A demo's session: like a recitation, but it plays the audio itself and [finished] completes when the audio ends.
abstract class DemoSession implements RecitationSession {
  Future<void> get finished;
}

abstract class RecitationEngine {
  /// Whether the model and reference are on the phone.
  Future<bool> get isReady;

  /// Downloads whatever is missing (first launch), reporting progress; completes when ready.
  Stream<PrepareProgress> prepare();

  /// Loads what's already downloaded in the background, so the first [start] is instant. Never throws; does nothing
  /// before the first download.
  Future<void> warmUp();

  /// Starts listening. With a [passage], a memorization session for it; without, free recitation anywhere in the
  /// Quran. Throws [MicrophoneDenied] if the reciter refused the microphone.
  Future<RecitationSession> start({Passage? passage});

  /// Plays [demo]'s recitation through the engine (downloading it first if needed) as a memorization session.
  Future<DemoSession> startDemo(DemoRecitation demo);
}

class MicrophoneDenied implements Exception {
  const MicrophoneDenied();

  @override
  String toString() => 'Microphone permission denied';
}
