import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:shared_preferences/shared_preferences.dart';
import 'package:waiya/data/quran.dart';
import 'package:waiya/engine/recitation.dart';
import 'package:waiya/reader/reader_screen.dart';
import 'package:waiya/reader/word_view.dart';
import 'package:waiya/state/app_state.dart';
import 'package:waiya/theme/theme.dart';

/// An engine whose events the test sends, to put the reciter anywhere on the page.
class _ScriptedEngine implements RecitationEngine {
  final events = StreamController<RecitationEvent>.broadcast();

  @override
  Future<bool> get isReady async => true;

  @override
  Stream<PrepareProgress> prepare() => const Stream.empty();

  @override
  Future<void> warmUp() async {}

  @override
  Future<RecitationSession> start({Passage? passage}) async => _Session(events.stream);
}

class _Session implements RecitationSession {
  _Session(this.events);

  @override
  final Stream<RecitationEvent> events;

  @override
  Future<SessionSummary> stop() async => const SessionSummary(mistakes: [], duration: Duration.zero);
}

void main() {
  late QuranData quran;

  setUpAll(() async {
    TestWidgetsFlutterBinding.ensureInitialized();
    quran = await QuranData.load();
  });

  setUp(() => SharedPreferences.setMockInitialValues({}));

  /// Opens [surah] on a phone-sized screen and starts reciting with an engine the test drives.
  Future<_ScriptedEngine> openReciting(WidgetTester tester, int surah) async {
    tester.view.physicalSize = const Size(1080, 2400);
    tester.view.devicePixelRatio = 2.625;
    addTearDown(tester.view.reset);
    final engine = _ScriptedEngine();
    await tester.pumpWidget(
      MaterialApp(
        theme: buildTheme(Brightness.light),
        home: AppScope(
          engine: engine,
          quran: quran,
          settings: AppSettings.memory(),
          child: ReaderScreen(surah: surah, startReciting: true),
        ),
      ),
    );
    await tester.pump(const Duration(milliseconds: 600));
    return engine;
  }

  Future<void> reciterAt(WidgetTester tester, _ScriptedEngine engine, WordRef word) async {
    engine.events.add(PositionUpdate(timeMs: 0, state: TrackerState.locked, word: word));
    for (var i = 0; i < 12; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
  }

  /// Where [word] is drawn on screen, if it is built and on screen.
  Rect? rectOf(WidgetTester tester, WordRef word) {
    final screen = Offset.zero & tester.view.physicalSize / tester.view.devicePixelRatio;
    for (final e in find.text(quran.word(word)).evaluate()) {
      final r = tester.getRect(find.byElementPredicate((x) => x == e));
      if (screen.overlaps(r)) return r;
    }
    return null;
  }

  testWidgets('the page scrolls to a place far below that is not built yet', (tester) async {
    final engine = await openReciting(tester, 2);
    const far = WordRef(2, 102, 1);
    expect(rectOf(tester, far), isNull, reason: 'ayah 102 starts far off screen');
    await reciterAt(tester, engine, far);
    final r = rectOf(tester, far);
    expect(r, isNotNull, reason: 'the page did not follow the reciter to 2:102');
    final button = tester.getRect(find.bySemanticsLabel('Stop reciting'));
    expect(r!.bottom, lessThan(button.top));
  });

  testWidgets('at the end of a long surah the last line sits just above the controls, not far up the page', (
    tester,
  ) async {
    final engine = await openReciting(tester, 2);
    final last = WordRef(2, 286, quran.ayahWords(2, 286).length);
    await reciterAt(tester, engine, const WordRef(2, 286, 1));
    await reciterAt(tester, engine, last);
    final r = rectOf(tester, last);
    expect(r, isNotNull);
    final button = tester.getRect(find.bySemanticsLabel('Stop reciting'));
    final gap = (button.top - 40) - r!.bottom;
    expect(gap, greaterThan(0), reason: 'under the glow');
    expect(gap, lessThan(100), reason: 'an empty stretch of $gap above the controls');
  });

  for (final surah in [1, 97, 103, 108, 112, 114]) {
    testWidgets('the last ayah of surah $surah comes up out from under the recite button', (tester) async {
      final engine = await openReciting(tester, surah);
      final ayahs = quran.ayahs(surah);
      final last = WordRef(surah, ayahs.length, ayahs.last.length);
      await reciterAt(tester, engine, WordRef(surah, ayahs.length, 1));
      await reciterAt(tester, engine, last);
      final r = rectOf(tester, last);
      expect(r, isNotNull);
      final button = tester.getRect(find.bySemanticsLabel('Stop reciting'));
      // Clear of the button and of the glow around it.
      expect(r!.bottom, lessThan(button.top - 40), reason: 'last word at ${r.bottom}, button at ${button.top}');
    });
  }

  /// The ayah's words as drawn: X recited (solid ink), - still to come (muted), ? not built.
  String drawn(WidgetTester tester, int surah, int ayah) {
    var i = [for (var a = 1; a < ayah; a++) quran.ayahWords(surah, a).length].fold(0, (a, b) => a + b);
    return [
      for (final _ in quran.ayahWords(surah, ayah))
        () {
          final at = i++;
          final word = find.byWidgetPredicate((x) => x is WordView && x.index == at);
          if (word.evaluate().isEmpty) return '?';
          final ink = find.descendant(of: word, matching: find.byType(AnimatedDefaultTextStyle)).first;
          final muted = tester.element(word).wc.inkMuted;
          return tester.widget<AnimatedDefaultTextStyle>(ink).style.color == muted ? '-' : 'X';
        }(),
    ].join();
  }

  /// Recites al-Mulk 1 to 3 word by word.
  Future<void> reciteMulk(WidgetTester tester, _ScriptedEngine engine) async {
    for (var a = 1; a <= 3; a++) {
      for (var w = 1; w <= quran.ayahWords(67, a).length; w++) {
        engine.events.add(
          PositionUpdate(
            timeMs: 0,
            state: TrackerState.locked,
            word: WordRef(67, a, w),
            spanStart: const WordRef(67, 1, 1),
          ),
        );
        await tester.pump(const Duration(milliseconds: 200));
        await tester.pump(const Duration(milliseconds: 200));
      }
    }
    await tester.pump(const Duration(seconds: 1));
  }

  // Every surah counts its words from 0: the page used to keep the old surah's word widgets, deaf to the new one's words,
  // and only the first word of each ayah lit.
  for (final open in [1, 2, 18, 36, 67]) {
    testWidgets('every word lights when al-Mulk is recited with surah $open on the page', (tester) async {
      final engine = await openReciting(tester, open);
      await reciteMulk(tester, engine);
      expect([for (var a = 1; a <= 3; a++) drawn(tester, 67, a)], ['X' * 9, 'X' * 11, 'X' * 18]);
      expect(drawn(tester, 67, 4), matches(r'^[-?]+$'));
    });
  }

  testWidgets('while many surahs fit, the page holds still; then it turns once, to the right place', (tester) async {
    final engine = await openReciting(tester, 36);
    final top = rectOf(tester, const WordRef(36, 2, 1));
    expect(top, isNotNull);
    for (final s in [1, 2, 4, 44, 2]) {
      engine.events.add(
        PositionUpdate(
          timeMs: 0,
          state: TrackerState.ambiguous,
          word: WordRef(s, 5, 2),
          spanStart: WordRef(s, 5, 1),
          places: [
            for (final x in [s, 7, 97]) (start: WordRef(x, 5, 1), word: WordRef(x, 5, 2)),
          ],
        ),
      );
      for (var i = 0; i < 4; i++) {
        await tester.pump(const Duration(milliseconds: 100));
        expect(find.text('Ya-Sin'), findsWidgets);
        expect(rectOf(tester, const WordRef(36, 2, 1)), top);
        expect(find.byKey(const Key('leaving-page')), findsNothing);
      }
    }
    expect(find.text('Several places match, keep reciting'), findsOneWidget);

    const at = WordRef(2, 255, 20);
    engine.events.add(
      const PositionUpdate(timeMs: 0, state: TrackerState.locked, word: at, spanStart: WordRef(2, 255, 14)),
    );
    // Once the new page shows at all, the word is where it stays.
    Rect? landed;
    for (var i = 0; i < 80; i++) {
      await tester.pump(const Duration(milliseconds: 16));
      final page = find.ancestor(of: find.byType(CustomScrollView), matching: find.byType(FadeTransition)).first;
      if (i < 3 || tester.widget<FadeTransition>(page).opacity.value == 0) continue;
      final r = rectOf(tester, at);
      expect(r, isNotNull, reason: 'frame $i');
      landed ??= r;
      expect((r!.top - landed!.top).abs(), lessThan(1), reason: 'moved after it was shown, frame $i');
    }
    expect(landed, isNotNull);
    expect(find.byKey(const Key('leaving-page')), findsNothing, reason: 'the picture is let go');
    expect(drawn(tester, 2, 255).substring(12, 21), '-XXXXXXX-');
  });

  testWidgets('going far into a long surah builds only the words around the place', (tester) async {
    final engine = await openReciting(tester, 36);
    final built = <int>{};
    engine.events.add(const PositionUpdate(timeMs: 0, state: TrackerState.locked, word: WordRef(2, 255, 1)));
    for (var i = 0; i < 40; i++) {
      await tester.pump(const Duration(milliseconds: 16));
      built.addAll(find.byType(WordView, skipOffstage: false).evaluate().map((e) => (e.widget as WordView).index));
    }
    expect(rectOf(tester, const WordRef(2, 255, 1)), isNotNull);
    expect(built.length, lessThan(900), reason: 'al-Baqarah has over 6,000 words');
  });

  for (final (ayah, word) in [(286, 40), (284, 1), (280, 3)]) {
    testWidgets('turning to 2:$ayah, near the end, leaves no empty stretch below the last line', (tester) async {
      final engine = await openReciting(tester, 36);
      await reciterAt(tester, engine, WordRef(2, ayah, word));
      expect(rectOf(tester, WordRef(2, ayah, word)), isNotNull);
      final pos = tester.state<ScrollableState>(find.byType(Scrollable).first).position;
      for (var i = 0; i < 12; i++) {
        pos.jumpTo(pos.maxScrollExtent); // An estimate until the last lines are laid out.
        await tester.pump(const Duration(milliseconds: 100));
      }
      final last = rectOf(tester, WordRef(2, 286, quran.ayahWords(2, 286).length));
      final gap = tester.getRect(find.bySemanticsLabel('Stop reciting')).top - 40 - last!.bottom;
      expect(gap, inInclusiveRange(0, 100));
    });
  }

  testWidgets('the last ayah of a surah opened at its top is followed to its last word', (tester) async {
    final engine = await openReciting(tester, 5);
    for (final w in [1, 6, 11]) {
      await reciterAt(tester, engine, WordRef(5, 120, w));
      expect(rectOf(tester, WordRef(5, 120, w)), isNotNull, reason: 'word $w');
    }
  });

  testWidgets('from the middle of a long surah, the page scrolls up to its banner', (tester) async {
    final engine = await openReciting(tester, 2);
    await reciterAt(tester, engine, const WordRef(2, 20, 1));
    for (var i = 0; i < 30 && rectOf(tester, const WordRef(2, 1, 1)) == null; i++) {
      await tester.drag(find.byType(CustomScrollView), const Offset(0, 500));
      await tester.pump(const Duration(milliseconds: 400));
    }
    expect(rectOf(tester, const WordRef(2, 1, 1)), isNotNull);
    expect(find.text('Medinan · 286 ayahs'), findsOneWidget);
  });

  testWidgets('a place far down the same surah is turned to, and following goes on from there', (tester) async {
    final engine = await openReciting(tester, 2);
    await reciterAt(tester, engine, const WordRef(2, 2, 1));
    await reciterAt(tester, engine, const WordRef(2, 200, 1));
    expect(rectOf(tester, const WordRef(2, 200, 1)), isNotNull);
    for (var a = 201; a <= 204; a++) {
      for (var w = 1; w <= quran.ayahWords(2, a).length; w += 3) {
        engine.events.add(PositionUpdate(timeMs: 0, state: TrackerState.locked, word: WordRef(2, a, w)));
        for (var i = 0; i < 8; i++) {
          await tester.pump(const Duration(milliseconds: 100));
        }
        expect(rectOf(tester, WordRef(2, a, w)), isNotNull, reason: '2:$a:$w');
        expect(find.byKey(const Key('leaving-page')), findsNothing, reason: 'the next line is not a page turn');
      }
    }
  });

  testWidgets('every word lights after a settled place in another surah turned the page and back', (tester) async {
    final engine = await openReciting(tester, 67);
    engine.events.add(const PositionUpdate(timeMs: 0, state: TrackerState.locked, word: WordRef(2, 5, 1)));
    await tester.pump(const Duration(milliseconds: 600));
    await reciteMulk(tester, engine);
    expect([for (var a = 1; a <= 3; a++) drawn(tester, 67, a)], ['X' * 9, 'X' * 11, 'X' * 18]);
  });
}
