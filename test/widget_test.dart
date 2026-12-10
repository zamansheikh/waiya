import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:shared_preferences/shared_preferences.dart';
import 'package:waiya/app.dart';
import 'package:waiya/data/quran.dart';
import 'package:waiya/engine/fake_engine.dart';
import 'package:waiya/engine/recitation.dart';
import 'package:waiya/reader/reader_controller.dart';
import 'package:waiya/reader/word_view.dart';
import 'package:waiya/state/app_state.dart';
import 'package:waiya/theme/theme.dart';
import 'package:waiya/ui/home_page.dart';
import 'package:waiya/ui/startup_page.dart';
import 'package:waiya/widgets/ornaments.dart';

void main() {
  late QuranData quran;

  setUpAll(() async {
    TestWidgetsFlutterBinding.ensureInitialized();
    quran = await QuranData.load();
  });

  setUp(() => SharedPreferences.setMockInitialValues({}));

  Widget app({RecitationEngine? engine, bool skipStartup = true}) => WaiyaApp(
    engine: engine ?? FakeRecitationEngine(),
    quran: quran,
    settings: AppSettings.memory(),
    skipStartup: skipStartup,
  );

  group('surah list', () {
    testWidgets('lists all 114 surahs lazily and filters on search', (tester) async {
      await tester.pumpWidget(app());
      await tester.pump(const Duration(seconds: 2));
      expect(find.byType(SurahTile), findsWidgets);

      await tester.enterText(find.byKey(const Key('search')), 'baqara');
      await tester.pump(const Duration(seconds: 1));
      expect(find.byType(SurahTile), findsOneWidget);
      expect(find.text('Al-Baqarah'), findsOneWidget);

      await tester.enterText(find.byKey(const Key('search')), 'البقرة');
      await tester.pump(const Duration(seconds: 1));
      expect(find.byType(SurahTile), findsOneWidget);

      await tester.enterText(find.byKey(const Key('search')), 'nothing like this');
      await tester.pump(const Duration(seconds: 1));
      expect(find.byType(SurahTile), findsNothing);
      expect(find.textContaining('No surah matches'), findsOneWidget);
    });

    testWidgets('the Juz tab lists 30 starting points', (tester) async {
      await tester.pumpWidget(app());
      await tester.pump(const Duration(seconds: 1));
      await tester.tap(find.text('Juz'));
      await tester.pump(const Duration(seconds: 2));
      expect(find.text('Juz 1'), findsOneWidget);
      expect(find.text('Starts at Al-Baqarah 2:142'), findsOneWidget);
    });
  });

  group('word rendering', () {
    Future<ReaderController> pumpChunk(WidgetTester tester) async {
      final c = ReaderController(quran: quran, engine: FakeRecitationEngine(), surah: 1);
      addTearDown(c.dispose);
      await tester.pumpWidget(
        MaterialApp(
          theme: buildTheme(Brightness.light),
          home: Scaffold(
            body: SingleChildScrollView(
              child: ChunkView(controller: c, chunk: c.layout.chunks.first, fontSize: 30),
            ),
          ),
        ),
      );
      return c;
    }

    Color? colorOf(WidgetTester tester, String word) {
      final f = find.ancestor(of: find.text(word), matching: find.byType(AnimatedDefaultTextStyle));
      return tester.widget<AnimatedDefaultTextStyle>(f.first).style.color;
    }

    testWidgets('the current word is highlighted and recited words go from muted to full ink', (tester) async {
      final c = await pumpChunk(tester);
      final wc = WaiyaColors.light;
      final word = quran.word(const WordRef(1, 2, 1));
      expect(colorOf(tester, word), wc.ink);
      c.phase.value = ReaderPhase.listening;
      c.setPassage(null); // refreshes every word, as start() does
      c.handle(PositionUpdate(timeMs: 0, state: TrackerState.locked, word: const WordRef(1, 2, 1)));
      // The other words are muted while listening; this one is current and recited.
      await tester.pump(const Duration(milliseconds: 600));
      expect(colorOf(tester, word), wc.ink);
      expect(colorOf(tester, quran.word(const WordRef(1, 2, 2))), wc.inkMuted);
      final glow = find.byWidgetPredicate(
        (w) => w is AnimatedContainer && (w.decoration as BoxDecoration?)?.boxShadow?.isNotEmpty == true,
      );
      expect(glow, findsOneWidget);
      // A word withdrawn goes back to muted.
      c.handle(
        PositionUpdate(
          timeMs: 1,
          state: TrackerState.locked,
          word: const WordRef(1, 2, 2),
          withdrawn: const [WordRef(1, 2, 1)],
        ),
      );
      await tester.pump(const Duration(milliseconds: 600));
      expect(colorOf(tester, word), wc.inkMuted);
      expect(
        find.byWidgetPredicate(
          (w) => w is AnimatedContainer && (w.decoration as BoxDecoration?)?.boxShadow?.isNotEmpty == true,
        ),
        findsOneWidget,
      );
    });

    testWidgets('a confirmed mistake is painted and a resolved one is taken down', (tester) async {
      final c = await pumpChunk(tester);
      MistakeUpdate m(MistakeState s, {bool due = false}) => MistakeUpdate(
        timeMs: 0,
        id: 'x',
        state: s,
        kind: MistakeKind.omittedWord,
        location: const WordRef(1, 2, 2),
        due: due,
      );
      bool marked() => find
          .byWidgetPredicate(
            (w) =>
                w is CustomPaint &&
                (w.foregroundPainter is WavyUnderlinePainter || w.foregroundPainter is DottedOutlinePainter),
          )
          .evaluate()
          .isNotEmpty;
      expect(marked(), isFalse);
      c.handle(m(MistakeState.suspected));
      await tester.pump();
      expect(marked(), isFalse, reason: 'a plain suspicion is not shown');
      c.handle(m(MistakeState.suspected, due: true));
      await tester.pump(const Duration(milliseconds: 100));
      expect(marked(), isTrue, reason: 'due: the word is still owed');
      c.handle(m(MistakeState.resolved));
      await tester.pump(const Duration(milliseconds: 800));
      expect(marked(), isFalse);
      c.handle(m(MistakeState.confirmed));
      await tester.pump(const Duration(milliseconds: 800));
      expect(marked(), isTrue);
    });

    testWidgets('hifz hides the passage and reveals words as they are recited', (tester) async {
      final c = await pumpChunk(tester);
      final first = quran.word(const WordRef(1, 2, 1));
      c.setPassage(const Passage(1, 2, 3));
      c.setHifz(true);
      await tester.pump(const Duration(milliseconds: 600));
      expect(colorOf(tester, first), Colors.transparent);
      expect(colorOf(tester, quran.word(const WordRef(1, 1, 1))), WaiyaColors.light.ink, reason: 'ayah 1 is outside');
      c.phase.value = ReaderPhase.listening;
      c.handle(PositionUpdate(timeMs: 0, state: TrackerState.locked, word: const WordRef(1, 2, 1)));
      await tester.pump(const Duration(milliseconds: 100));
      await tester.pump(const Duration(milliseconds: 1000));
      expect(colorOf(tester, first), WaiyaColors.light.ink);
      expect(colorOf(tester, quran.word(const WordRef(1, 2, 2))), Colors.transparent);
    });
  });

  group('fake engine', () {
    test('is deterministic for a seed and emits the scripted mistakes', () async {
      Future<List<String>> run() async {
        final e = FakeRecitationEngine(speed: 500, seed: 3);
        final s = await e.start(passage: const Passage(2, 1, 8));
        final out = <String>[];
        final sub = s.events.listen((ev) {
          if (ev is PositionUpdate) out.add('p${ev.word}');
          if (ev is MistakeUpdate) out.add('m${ev.id}${ev.state.name}${ev.due}');
        });
        await Future<void>.delayed(const Duration(seconds: 2));
        await s.stop();
        await sub.cancel();
        return out;
      }

      final a = await run();
      expect(a, await run());
      expect(a.where((e) => e.startsWith('mm1')), ['mm1suspectedfalse', 'mm1suspectedtrue', 'mm1confirmedtrue']);
      expect(a.any((e) => e.startsWith('mm2resolved')), isTrue);
      expect(a.any((e) => e == 'p2:1:1'), isTrue);
    });

    test('prepare reports progress, persists readiness, and can fail once', () async {
      final e = FakeRecitationEngine(speed: 100, failPrepareTimes: 1);
      expect(await e.isReady, isFalse);
      await expectLater(e.prepare().drain<void>(), throwsException);
      final progress = await e.prepare().toList();
      expect(progress.first.stage, 'model');
      expect(progress.last.stage, 'reference');
      expect(progress.last.fraction, 1);
      expect(await FakeRecitationEngine().isReady, isTrue);
    });
  });

  testWidgets('first launch shows the download, offers retry on error, then calls onReady', (tester) async {
    final engine = FakeRecitationEngine(failPrepareTimes: 1, prepareDuration: const Duration(milliseconds: 400));
    var ready = false;
    await tester.pumpWidget(
      MaterialApp(
        theme: buildTheme(Brightness.dark),
        home: AppScope(
          engine: engine,
          quran: quran,
          settings: AppSettings.memory(),
          child: StartupPage(onReady: () => ready = true),
        ),
      ),
    );
    await tester.pump(const Duration(milliseconds: 1550));
    await tester.pump(const Duration(milliseconds: 50));
    expect(find.textContaining('Downloading'), findsOneWidget);
    await tester.pump(const Duration(milliseconds: 500));
    expect(find.byKey(const Key('retry')), findsOneWidget);
    await tester.tap(find.byKey(const Key('retry')));
    await tester.pump(const Duration(seconds: 3));
    await tester.pump(const Duration(seconds: 1));
    expect(ready, isTrue);
  });
}
