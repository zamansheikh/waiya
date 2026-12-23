import 'package:flutter_test/flutter_test.dart';
import 'package:waiya/data/quran.dart';
import 'package:waiya/engine/fake_engine.dart';
import 'package:waiya/engine/recitation.dart';
import 'package:waiya/reader/reader_controller.dart';

PositionUpdate pos(
  int s,
  int a,
  int w, {
  int t = 0,
  WordRef? span,
  List<WordRef> withdrawn = const [],
  TrackerState state = TrackerState.locked,
}) => PositionUpdate(timeMs: t, state: state, word: WordRef(s, a, w), spanStart: span, withdrawn: withdrawn);

MistakeUpdate mistake(String id, MistakeState state, MistakeKind kind, WordRef at, {bool due = false}) =>
    MistakeUpdate(timeMs: 0, id: id, state: state, kind: kind, location: at, due: due);

void main() {
  late QuranData quran;
  late ReaderController c;

  setUpAll(() async {
    TestWidgetsFlutterBinding.ensureInitialized();
    quran = await QuranData.load();
  });

  setUp(() {
    c = ReaderController(quran: quran, engine: FakeRecitationEngine(), surah: 1);
  });

  tearDown(() => c.dispose());

  WordVisual v(int ayah, int word) => c.visualOf(c.layout.index(ayah, word)).value;

  test('layout maps words to indices and back', () {
    final l = c.layout;
    expect(l.wordCount, 29); // Al-Fatiha has 29 words in ref-v3
    expect(l.index(1, 1), 0);
    expect(l.index(2, 1), 4);
    expect(l.ref(4), const WordRef(1, 2, 1));
    expect(l.ref(l.wordCount - 1), const WordRef(1, 7, quranLastWord));
  });

  test('current word and recited words follow position events', () {
    c.phase.value = ReaderPhase.listening; // as if a session were running
    final first = c.visualOf(c.layout.index(1, 1));
    expect(first.value.pending, isTrue);
    c.handle(pos(1, 1, 1));
    expect(v(1, 1).current, isTrue);
    expect(v(1, 1).recited, isTrue);
    expect(v(1, 1).pending, isFalse);
    c.handle(pos(1, 1, 2));
    expect(v(1, 1).current, isFalse, reason: 'the glow moves on');
    expect(v(1, 1).recited, isTrue, reason: 'but the word stays recited');
    expect(v(1, 2).current, isTrue);
    expect(v(1, 3).pending, isTrue);
    expect(c.tracker.value, TrackerState.locked);
  });

  test('withdrawn words go back to not recited', () {
    c.phase.value = ReaderPhase.listening;
    c.handle(pos(1, 1, 1));
    c.handle(pos(1, 1, 2));
    c.handle(pos(1, 1, 3, withdrawn: const [WordRef(1, 1, 1), WordRef(1, 1, 2)]));
    expect(v(1, 1).recited, isFalse);
    expect(v(1, 2).recited, isFalse);
    expect(v(1, 3).recited, isTrue);
  });

  test('a run lights every word from its start, however long it has grown', () {
    final ctl = ReaderController(quran: quran, engine: FakeRecitationEngine(), surah: 2);
    addTearDown(ctl.dispose);
    WordVisual at(int ayah, int word) => ctl.visualOf(ctl.layout.index(ayah, word)).value;
    const from = WordRef(2, 255, 1);
    ctl.handle(pos(2, 255, 44, span: from));
    expect(at(255, 1).recited, isTrue, reason: '43 words back');
    // Word 45 had no event of its own: the engine wasn't sure of it.
    ctl.handle(pos(2, 255, 46, span: from));
    expect(at(255, 45).recited, isTrue);
    expect(at(255, 47).recited, isFalse);
    expect(at(254, 1).recited, isFalse);
  });

  test('a run that came in from the surah before lights this one from its top', () {
    c.handle(pos(2, 1, 1, span: const WordRef(1, 6, 1)));
    c.handle(pos(2, 2, 3, span: const WordRef(1, 6, 1)));
    expect(c.surah, 2);
    expect([for (var i = 0; i < 5; i++) c.visualOf(i).value.recited], [true, true, true, true, false]);
  });

  group('a guess', () {
    const guess = TrackerState.ambiguous;

    test('is shown, and taken down when the reciter turns out to be elsewhere', () {
      c.phase.value = ReaderPhase.listening;
      c.handle(pos(1, 1, 4, span: const WordRef(1, 1, 3), state: guess));
      expect(v(1, 3).recited, isTrue);
      expect(v(1, 4).current, isTrue);
      c.handle(pos(1, 5, 2, span: const WordRef(1, 5, 1)));
      expect(v(1, 3).recited, isFalse);
      expect(v(1, 3).pending, isTrue);
      expect(v(1, 4).current, isFalse);
      expect(v(5, 1).recited, isTrue);
      expect(c.recitedCount, 2);
    });

    test('that proves right stays', () {
      c.handle(pos(1, 2, 2, span: const WordRef(1, 2, 1), state: guess));
      c.handle(pos(1, 2, 3, span: const WordRef(1, 2, 1)));
      c.handle(pos(1, 5, 1, span: const WordRef(1, 5, 1), state: guess));
      c.handle(const PositionUpdate(timeMs: 0, state: TrackerState.lost));
      expect([for (var w = 1; w <= 3; w++) v(2, w).recited], [true, true, true], reason: 'it was settled before');
      expect(v(5, 1).recited, isFalse, reason: 'nothing fits: the guess goes');
      expect(v(5, 1).current, isFalse);
    });

    test('never takes down a word that was already recited', () {
      c.handle(pos(1, 2, 4, span: const WordRef(1, 2, 1)));
      c.handle(pos(1, 2, 2, span: const WordRef(1, 2, 1), state: guess));
      c.handle(pos(1, 6, 1, span: const WordRef(1, 6, 1)));
      expect([for (var w = 1; w <= 4; w++) v(2, w).recited], [true, true, true, true]);
    });

    test('uncovers nothing in hifz mode', () {
      c.setPassage(const Passage(1, 2, 7));
      c.setHifz(true);
      c.phase.value = ReaderPhase.listening;
      c.handle(pos(1, 3, 1, span: const WordRef(1, 3, 1), state: guess));
      expect(v(3, 1).hidden, isTrue);
      c.handle(pos(1, 2, 1, span: const WordRef(1, 2, 1)));
      expect(v(3, 1).hidden, isTrue);
      expect(v(2, 1).hidden, isFalse);
    });

    test('never turns the page, and is not remembered as the place reached', () {
      final places = <WordRef>[];
      final ctl = ReaderController(quran: quran, engine: FakeRecitationEngine(), surah: 36, onPlace: places.add);
      addTearDown(ctl.dispose);
      var rebuilt = 0;
      ctl.addListener(() => rebuilt++);
      for (final s in [1, 2, 4, 44, 97]) {
        ctl.handle(pos(s, 1, 2, span: WordRef(s, 1, 1), state: guess));
        expect(ctl.surah, 36);
      }
      expect((rebuilt, places.length, ctl.recitedCount), (0, 0, 0));
      ctl.handle(pos(97, 1, 5, span: const WordRef(97, 1, 1)));
      expect((ctl.surah, rebuilt, places.length, ctl.recitedCount), (97, 1, 1, 5));
    });

    test('lights the place on screen among all that fit', () {
      final ctl = ReaderController(quran: quran, engine: FakeRecitationEngine(), surah: 3)..isInView = (i) => i < 40;
      addTearDown(ctl.dispose);
      ctl.handle(
        const PositionUpdate(
          timeMs: 0,
          state: guess,
          word: WordRef(2, 1, 1),
          spanStart: WordRef(2, 1, 1),
          places: [
            (start: WordRef(2, 1, 1), word: WordRef(2, 1, 1)),
            (start: WordRef(3, 190, 1), word: WordRef(3, 190, 1)),
            (start: WordRef(3, 1, 1), word: WordRef(3, 1, 1)),
          ],
        ),
      );
      expect(ctl.surah, 3);
      expect(ctl.currentWord, const WordRef(3, 1, 1), reason: '3:190 is out of sight');
      expect(ctl.recitedCount, 1);
    });

    test('that fell is not followed by another before the place is settled', () {
      c.handle(pos(1, 1, 3, span: const WordRef(1, 1, 3), state: guess));
      c.handle(pos(1, 3, 1, span: const WordRef(1, 3, 1), state: guess));
      expect(c.recitedCount, 0);
      c.handle(pos(1, 1, 3, span: const WordRef(1, 1, 3), state: guess));
      expect(c.recitedCount, 0);
      c.handle(pos(1, 3, 2, span: const WordRef(1, 3, 1)));
      expect(c.recitedCount, 2);
    });

    test('the status stays calm while the place is searched', () {
      final said = <TrackerState?>[];
      c.tracker.addListener(() => said.add(c.tracker.value));
      const lost = PositionUpdate(timeMs: 0, state: TrackerState.lost);
      c.handle(lost);
      c.handle(pos(2, 1, 1, state: guess));
      c.handle(lost);
      c.handle(pos(3, 1, 1, state: TrackerState.acquiring));
      c.handle(pos(4, 1, 1, state: guess));
      c.handle(pos(1, 2, 1));
      c.handle(lost);
      expect(said, [TrackerState.acquiring, guess, TrackerState.locked, TrackerState.lost]);
    });
  });

  test('a notifier only fires for the words an event touches', () {
    c.phase.value = ReaderPhase.listening;
    var far = 0;
    c.visualOf(c.layout.index(1, 6)).addListener(() => far++);
    var near = 0;
    c.visualOf(c.layout.index(1, 1)).addListener(() => near++);
    c.handle(pos(1, 1, 1));
    expect(near, 1);
    expect(far, 0);
  });

  group('mistakes', () {
    const loc = WordRef(1, 2, 1);

    test('confirmed is shown, suspected is not until due', () {
      c.handle(mistake('a', MistakeState.suspected, MistakeKind.omittedWord, loc));
      expect(v(2, 1).mark, MarkKind.none);
      c.handle(mistake('a', MistakeState.suspected, MistakeKind.omittedWord, loc, due: true));
      expect(v(2, 1).mark, MarkKind.owed);
      c.handle(mistake('a', MistakeState.confirmed, MistakeKind.omittedWord, loc, due: true));
      expect(v(2, 1).mark, MarkKind.confirmed);
      expect(c.mistakeAt(c.layout.index(2, 1))?.id, 'a');
    });

    test('a mistake ending resolved or uncertain is taken down', () {
      c.handle(mistake('b', MistakeState.suspected, MistakeKind.wrongWord, loc, due: true));
      expect(v(2, 1).mark, MarkKind.owed);
      c.handle(mistake('b', MistakeState.resolved, MistakeKind.wrongWord, loc));
      expect(v(2, 1).mark, MarkKind.none);
      expect(c.mistakeAt(c.layout.index(2, 1)), isNull);

      c.handle(mistake('c', MistakeState.confirmed, MistakeKind.wrongWord, loc));
      expect(v(2, 1).mark, MarkKind.confirmed);
      c.handle(mistake('c', MistakeState.uncertain, MistakeKind.wrongWord, loc));
      expect(v(2, 1).mark, MarkKind.none);
    });

    test('a skipped passage marks the run up to where the reciter turned up', () {
      c.phase.value = ReaderPhase.listening;
      c.handle(pos(1, 2, 1));
      c.handle(mistake('s', MistakeState.confirmed, MistakeKind.skippedPassage, const WordRef(1, 2, 2)));
      expect(v(2, 2).mark, MarkKind.skipped);
      expect(v(2, 3).mark, MarkKind.none);
      c.handle(pos(1, 2, 5)); // the reciter is back four words later
      for (final w in [2, 3, 4]) {
        expect(v(2, w).mark, MarkKind.skipped, reason: 'word $w');
      }
      expect(v(2, 5).mark, MarkKind.none);
      expect(v(2, 5).recited, isTrue);
      expect(v(2, 3).recited, isFalse);
    });
  });

  group('hifz', () {
    test('words of the passage are hidden, and revealed as they are recited', () {
      c.setPassage(const Passage(1, 2, 3));
      c.setHifz(true);
      expect(v(2, 1).hidden, isTrue);
      expect(v(3, 1).hidden, isTrue);
      expect(v(1, 1).hidden, isFalse, reason: 'outside the passage');
      expect(v(4, 1).hidden, isFalse);
      c.phase.value = ReaderPhase.listening;
      c.handle(pos(1, 2, 1));
      expect(v(2, 1).hidden, isFalse);
      expect(v(2, 2).hidden, isTrue);
    });

    test('a shown mistake is revealed', () {
      c.setPassage(const Passage(1, 2, 3));
      c.setHifz(true);
      c.handle(mistake('m', MistakeState.confirmed, MistakeKind.omittedWord, const WordRef(1, 2, 2)));
      expect(v(2, 2).hidden, isFalse);
      expect(v(2, 2).mark, MarkKind.confirmed);
    });

    test('hifz off shows everything; no passage hides nothing', () {
      c.setHifz(true);
      expect(v(2, 1).hidden, isFalse);
      c.setPassage(const Passage(1, 2, 3));
      expect(v(2, 1).hidden, isTrue);
      c.setHifz(false);
      expect(v(2, 1).hidden, isFalse);
    });
  });

  test('free recitation follows the reciter into another surah', () {
    c.phase.value = ReaderPhase.listening;
    c.handle(pos(1, 7, 3));
    c.handle(pos(2, 1, 1));
    expect(c.surah, 2);
    expect(c.scrollToAyah, 1);
    expect(c.visualOf(0).value.current, isTrue);
  });

  test('a full fake session ends with the confirmed mistakes in its summary', () async {
    final engine = FakeRecitationEngine(speed: 200);
    final ctl = ReaderController(quran: quran, engine: engine, surah: 2);
    ctl.setPassage(const Passage(2, 1, 12));
    await ctl.start();
    // Run until the script is done: 12 ayahs of Al-Baqarah.
    await Future<void>.delayed(const Duration(seconds: 3));
    final summary = await ctl.stop();
    expect(summary, isNotNull);
    expect(ctl.recitedCount, greaterThan(40));
    expect(summary!.mistakes.where((m) => m.kind == MistakeKind.omittedWord), isNotEmpty);
    expect(summary.mistakes.where((m) => m.kind == MistakeKind.wrongWord), isEmpty, reason: 'self-corrected');
    ctl.dispose();
  });
}

const quranLastWord = 9; // 1:7 has nine words
