import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:shared_preferences/shared_preferences.dart';
import 'package:waiya/data/pronunciation.dart';
import 'package:waiya/data/quran.dart';
import 'package:waiya/engine/fake_engine.dart';
import 'package:waiya/engine/recitation.dart';
import 'package:waiya/reader/reader_controller.dart';
import 'package:waiya/reader/reader_screen.dart';
import 'package:waiya/reader/word_view.dart';
import 'package:waiya/state/app_state.dart';
import 'package:waiya/theme/theme.dart';
import 'package:waiya/ui/settings_page.dart';

void main() {
  late QuranData quran;
  late PronunciationText english;
  late PronunciationText bangla;

  setUpAll(() async {
    TestWidgetsFlutterBinding.ensureInitialized();
    quran = await QuranData.load();
    english = (await PronunciationText.load(Pronunciation.english))!;
    bangla = (await PronunciationText.load(Pronunciation.bangla))!;
  });

  setUp(() => SharedPreferences.setMockInitialValues({}));

  test('every word of the Quran has its pronunciation in both scripts', () {
    for (final text in [english, bangla]) {
      for (final surah in quran.surahs) {
        for (var a = 1; a <= surah.ayahCount; a++) {
          final said = text.ayahWords(surah.number, a);
          expect(said.length, quran.ayahWords(surah.number, a).length, reason: '${surah.number}:$a');
          expect(said.every((w) => w.isNotEmpty), isTrue, reason: '${surah.number}:$a');
        }
      }
    }
  });

  test('well-known ayahs read as they are usually printed', () {
    String en(int s, int a) => english.ayahWords(s, a).join(' ');
    // Editors write য় as one character or two; the data has one.
    String bn(int s, int a) => bangla.ayahWords(s, a).join(' ').replaceAll('\u09df', '\u09af\u09bc');
    // Joined words, doubled letters, long vowels, and a stop at the end.
    expect(en(1, 1), 'bismil Laahir raḥmaanir raḥeem');
    expect(bn(1, 1), 'বিসমিল লা-হির রাহমা-নির রাহীম');
    expect(en(1, 2), 'alḥamdu lillaahi rabbil ‘aalameen');
    expect(bn(1, 2), 'আলহামদু লিল্লা-হি রাব্বিল ‘আ-লামীন');
    expect(bn(1, 7), 'সিরা-ত্বাল লাযীনা আন‘আমতা ‘আলাইহিম গাইরিল মাগদ্বূবি ‘আলাইহিম ওয়ালাদ্ব দ্বা-ল্লীন');
    expect(en(112, 1), 'qul huwal Laahu aḥad');
    expect(bn(112, 1), 'ক্বুল হুওয়াল লা-হু আহাদ');
    // Idgham (yakun lahu) and iqlab (min ba‘di) are said, not spelled.
    expect(en(112, 4), 'walam yakul lahoo kufuwan aḥad');
    expect(bangla.ayahWords(2, 27).join(' '), contains('মিম বা‘দি'));
    // The opening letters are read by name.
    expect(en(2, 1), 'Alif Laam Meem');
    expect(bn(19, 1), 'কা-ফ হা- ইয়া- ‘আইন সা-দ');
  });

  // Words that Hafs recites by their own rule, not as they are written. tools/check-pronunciation.py checks every word
  // against the marks of the text; these are the ones worth reading with your own eyes.
  const exceptions = [
    // (surah, ayah, word, English, Bangla, what is special)
    (11, 41, 6, 'majrēhaa', 'মাজরে-হা-', 'the one imala'),
    (12, 11, 6, 'ta’mannaa', 'তা’মান্না-', 'one doubled n (with ishmam)'),
    (41, 44, 9, 'a’a‘jamiyyuw', 'আআ‘জামিয়্যুও', 'a softened second hamza'),
    (18, 1, 11, '‘iwajaa…', '‘ইওয়াজা-…', 'sakt'),
    (36, 52, 6, 'marqadinaa…', 'মারক্বাদিনা-…', 'sakt'),
    (75, 27, 2, 'man…', 'মান…', 'sakt keeps the n out of raaq'),
    (83, 14, 2, 'bal…', 'বাল…', 'sakt keeps the l out of raana'),
    (2, 245, 14, 'wayabsuṭu', 'ওয়ায়াবসুত্বু', 'ص read as s'),
    (7, 69, 22, 'basṭatan', 'বাসত্বাতান', 'ص read as s'),
    (88, 22, 3, 'bimuṣayṭir', 'বিমুসাইত্বির', 'ص read as it is'),
    (109, 4, 2, 'ana', 'আনা', 'an alif read only at a stop'),
    (18, 38, 1, 'laakinna', 'লা-কিন্না', 'an alif read only at a stop'),
    (33, 10, 16, 'ẓunoonaa', 'যুনূনা-', 'the same alif, at a stop'),
    (76, 4, 4, 'salaasila', 'সালা-সিলা', 'an alif read only at a stop'),
    (76, 16, 1, 'qawaareera', 'ক্বাওয়া-রীরা', 'an alif never read'),
    (11, 68, 7, 'thamooda', 'ছামূদা', 'an alif never read'),
    (27, 21, 5, 'la’adhbaḥannahoo', 'লাআযবাহান্নাহূ', 'an alif never read'),
    (51, 47, 3, 'bi’aydiw', 'বিআইদিও', 'one ي of the two is read'),
    (49, 11, 30, 'lismul', 'লিসমুল', 'both hamzas of al-ism dropped'),
    (10, 51, 7, 'aal’aana', 'আ-লআ-না', 'a question on the article'),
    (6, 143, 10, 'aadhdhakarayni', 'আ-যযাকারাইনি', 'a question on the article'),
    (21, 88, 7, 'nunjil', 'নুনজিল', 'a small letter that is read'),
    (106, 2, 1, 'eelaafihim', 'ঈলা-ফিহিম', 'a small letter that is read'),
    (25, 69, 7, 'feehee', 'ফীহী', 'the long -hee'),
    (39, 7, 13, 'yarḍahu', 'ইয়ারদ্বাহু', 'the short -hu'),
    (48, 10, 21, '‘alayhul', '‘আলাইহুল', '-hu where -hi is usual'),
    (18, 63, 11, 'ansaaneehu', 'আনসা-নীহু', '-hu where -hi is usual'),
    (11, 42, 8, 'nooḥunib', 'নূহুনিব', 'tanween before a joined word'),
    (77, 20, 2, 'nakhlukkum', 'নাখলুক্কুম', 'ق taken into ك'),
  ];
  for (final (s, a, w, en, bn, why) in exceptions) {
    test('$s:$a $en: $why', () {
      expect(english.word(s, a, w), en);
      expect(bangla.word(s, a, w).replaceAll('\u09df', '\u09af\u09bc'), bn.replaceAll('\u09df', '\u09af\u09bc'));
    });
  }

  Future<ReaderController> pumpChunk(WidgetTester tester, {PronunciationText? said}) async {
    final c = ReaderController(quran: quran, engine: FakeRecitationEngine(), surah: 1);
    addTearDown(c.dispose);
    await tester.pumpWidget(
      MaterialApp(
        theme: buildTheme(Brightness.light),
        home: Scaffold(
          body: SingleChildScrollView(
            child: ChunkView(controller: c, chunk: c.layout.chunks.first, fontSize: 30, pronunciation: said),
          ),
        ),
      ),
    );
    return c;
  }

  testWidgets('each word has its pronunciation right under it', (tester) async {
    await pumpChunk(tester, said: bangla);
    final arabic = tester.getRect(find.text(quran.word(const WordRef(1, 2, 1))));
    final said = tester.getRect(find.text('আলহামদু'));
    expect(said.top, greaterThan(arabic.bottom));
    expect((said.center.dx - arabic.center.dx).abs(), lessThan(1));
  });

  testWidgets('it is not there unless asked for', (tester) async {
    await pumpChunk(tester);
    expect(find.text('আলহামদু'), findsNothing);
    expect(find.text('alḥamdu'), findsNothing);
  });

  testWidgets('hifz hides the pronunciation with the word, and shows both once it is recited', (tester) async {
    final c = await pumpChunk(tester, said: bangla);
    double opacity() => tester
        .widget<AnimatedOpacity>(find.ancestor(of: find.text('আলহামদু'), matching: find.byType(AnimatedOpacity)).first)
        .opacity;
    c.setPassage(const Passage(1, 1, 7));
    c.setHifz(true);
    await tester.pumpAndSettle();
    expect(opacity(), 0);
    c.phase.value = ReaderPhase.listening;
    c.handle(PositionUpdate(timeMs: 0, state: TrackerState.locked, word: const WordRef(1, 2, 1)));
    await tester.pump(const Duration(milliseconds: 900));
    expect(opacity(), 1);
  });

  testWidgets('the reader opens at the ayah asked for, however tall the pronunciation makes the page', (tester) async {
    tester.view.physicalSize = const Size(1080, 2400);
    tester.view.devicePixelRatio = 2.625;
    addTearDown(tester.view.reset);
    for (final p in [Pronunciation.english, Pronunciation.bangla]) {
      for (final (s, a) in [(2, 100), (2, 255), (26, 176)]) {
        await tester.pumpWidget(
          AppScope(
            engine: FakeRecitationEngine(),
            quran: quran,
            settings: AppSettings.memory()..setPronunciation(p),
            child: MaterialApp(
              key: UniqueKey(),
              theme: buildTheme(Brightness.light),
              home: ReaderScreen(surah: s, initialAyah: a),
            ),
          ),
        );
        for (var i = 0; i < 20; i++) {
          await tester.pump(const Duration(milliseconds: 100));
        }
        final first = find.byWidgetPredicate(
          (w) => w is WordView && w.controller.layout.ref(w.index) == WordRef(s, a, 1),
        );
        expect(first, findsOneWidget, reason: '$p $s:$a');
        expect(tester.getRect(first).top, inInclusiveRange(60, 600), reason: '$p $s:$a');
      }
    }
  });

  testWidgets('choosing Bangla in Settings shows it in the reader, at the same ayah', (tester) async {
    tester.view.physicalSize = const Size(1080, 2400);
    tester.view.devicePixelRatio = 2.625;
    addTearDown(tester.view.reset);
    final settings = AppSettings.memory();
    await tester.pumpWidget(
      AppScope(
        engine: FakeRecitationEngine(),
        quran: quran,
        settings: settings,
        child: MaterialApp(theme: buildTheme(Brightness.light), home: const ReaderScreen(surah: 2, initialAyah: 100)),
      ),
    );
    Future<void> frames(int n) async {
      for (var i = 0; i < n; i++) {
        await tester.pump(const Duration(milliseconds: 100));
      }
    }

    Set<int> ayahsOnScreen() => {
      for (final e in find.byType(AyahMarker).evaluate())
        if (tester.getRect(find.byElementPredicate((x) => x == e)) case final r when r.top > 100 && r.bottom < 800)
          (e.widget as AyahMarker).ayah,
    };

    await frames(12);
    final before = ayahsOnScreen();
    expect(before.any((a) => a >= 99 && a <= 104), isTrue, reason: '$before');

    await tester.tap(find.byIcon(Icons.text_fields_rounded));
    await frames(8);
    expect(find.byType(SettingsPage), findsOneWidget);
    await tester.tap(find.text('বাংলা'));
    await frames(4);
    expect(settings.pronunciation, Pronunciation.bangla);
    expect(find.text('আলহামদু'), findsOneWidget, reason: 'the preview shows it');

    await tester.pageBack();
    await frames(14);
    final after = ayahsOnScreen();
    expect(
      after.intersection({
        for (final a in before) ...[a - 1, a, a + 1],
      }),
      isNotEmpty,
      reason: '$before -> $after',
    );
    final first = after.reduce((a, b) => a < b ? a : b);
    expect(find.text(bangla.word(2, first, 1)), findsWidgets);
  });

  test('the choice and the developer unlock are remembered', () async {
    final s = await AppSettings.load();
    expect(s.pronunciation, Pronunciation.off);
    s.setPronunciation(Pronunciation.bangla);
    s.setDeveloper(true);
    final again = await AppSettings.load();
    expect(again.pronunciation, Pronunciation.bangla);
    expect(again.developer, isTrue);
  });
}
