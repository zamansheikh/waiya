import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:shared_preferences/shared_preferences.dart';
import 'package:waiya/data/quran.dart';
import 'package:waiya/engine/ayah_audio.dart';
import 'package:waiya/engine/fake_engine.dart';
import 'package:waiya/reader/reader_screen.dart';
import 'package:waiya/reader/word_view.dart';
import 'package:waiya/state/app_state.dart';
import 'package:waiya/theme/theme.dart';

/// Recordings named "surah:ayah", fetched at once or failing on demand.
class FakeSource implements AyahSource {
  final fetched = <String>[];
  bool fail = false;

  @override
  Future<String> fetch(Reciter reciter, int surah, int ayah) async {
    if (fail) throw Exception('offline');
    fetched.add('$surah:$ayah');
    return '$surah:$ayah';
  }
}

/// An audio output whose recordings end when the test says so.
class FakeOut implements AudioOut {
  final played = <String>[];
  Completer<void>? _playing;
  bool paused = false;

  bool get playing => _playing != null;

  /// The recording now playing reaches its end.
  void end() {
    final p = _playing;
    _playing = null;
    p?.complete();
  }

  @override
  Future<void> play(String path) {
    played.add(path);
    return (_playing = Completer<void>()).future;
  }

  @override
  Future<void> pause() async => paused = true;

  @override
  Future<void> resume() async => paused = false;

  @override
  Future<void> stop() async => end();

  @override
  Future<void> dispose() async => end();
}

void main() {
  late FakeSource source;
  late FakeOut out;
  late AyahPlayer player;
  // The reader disposes of the player it was given; a test that opens one leaves it to the reader.
  var ownPlayer = true;

  setUp(() {
    ownPlayer = true;
    source = FakeSource();
    out = FakeOut();
    // Surah 1 has 7 ayahs, the others 3, to keep the runs short.
    player = AyahPlayer(source: source, out: () => out, ayahCount: (s) => s == 1 ? 7 : 3);
  });

  tearDown(() {
    if (ownPlayer) player.dispose();
  });

  Future<void> settle() => Future<void>.delayed(Duration.zero);

  test('one ayah plays once and the player is done', () async {
    unawaited(player.listen(2, 2));
    await settle();
    expect(player.active, isTrue);
    expect(player.ayah, 2);
    out.end();
    await settle();
    expect(out.played, ['2:2']);
    expect(player.active, isFalse);
  });

  test('from ayah 1 of a surah the basmala plays first, then each ayah to the end', () async {
    unawaited(player.listen(2, 1, continuous: true));
    await settle();
    expect(player.basmala, isTrue);
    final seen = <int?>[];
    player.addListener(() => seen.add(player.ayah));
    for (var i = 0; i < 4; i++) {
      out.end();
      await settle();
    }
    expect(out.played, ['1:1', '2:1', '2:2', '2:3']);
    expect(player.active, isFalse);
    expect(seen, containsAllInOrder([1, 2, 3, null]));
  });

  test('Al-Fatiha and At-Tawbah start without a separate basmala', () async {
    unawaited(player.listen(1, 1, continuous: true));
    await settle();
    expect(out.played, ['1:1']);
    expect(player.basmala, isFalse);
    await player.stop();
    unawaited(player.listen(9, 1, continuous: true));
    await settle();
    expect(out.played, ['1:1', '9:1']);
  });

  test('going ayah by ayah fetches the next ayah while one plays', () async {
    unawaited(player.listen(2, 2, continuous: true));
    await settle();
    expect(source.fetched, containsAll(['2:2', '2:3']));
  });

  test('repeat plays the same ayah until stopped', () async {
    unawaited(player.listen(2, 2, continuous: true));
    await settle();
    player.toggleRepeat();
    for (var i = 0; i < 3; i++) {
      out.end();
      await settle();
    }
    expect(out.played, ['2:2', '2:2', '2:2', '2:2']);
    await player.stop();
    await settle();
    expect(player.active, isFalse);
    expect(out.played.length, 4);
  });

  test('a new ayah cuts off the one playing', () async {
    unawaited(player.listen(2, 1, continuous: true));
    await settle();
    unawaited(player.listen(3, 3));
    await settle();
    out.end();
    await settle();
    expect(out.played, ['1:1', '3:3']);
    expect(player.active, isFalse);
  });

  test('pause and resume reach the output', () async {
    unawaited(player.listen(2, 2));
    await settle();
    await player.togglePause();
    expect(player.paused, isTrue);
    expect(out.paused, isTrue);
    await player.togglePause();
    expect(out.paused, isFalse);
  });

  test('a failed download stops with a message', () async {
    source.fail = true;
    await player.listen(2, 2);
    expect(player.active, isFalse);
    expect(player.error, contains('internet'));
    expect(out.played, isEmpty);
  });

  test('the cache completes its fetches, downloads each recording once at a time, and again after a failure', () async {
    var downloads = 0;
    var fail = false;
    final cache = EveryAyahCache.using((r, s, a) async {
      downloads++;
      await Future<void>.delayed(const Duration(milliseconds: 5));
      if (fail) throw Exception('offline');
      return '${r.folder}/$s:$a';
    });
    final r = reciters.first;
    final both = await Future.wait([cache.fetch(r, 1, 2), cache.fetch(r, 1, 2)]).timeout(const Duration(seconds: 2));
    expect(both, ['Alafasy_128kbps/1:2', 'Alafasy_128kbps/1:2']);
    expect(downloads, 1);
    expect(await cache.fetch(r, 1, 2).timeout(const Duration(seconds: 2)), 'Alafasy_128kbps/1:2');
    expect(downloads, 2);
    fail = true;
    await expectLater(cache.fetch(r, 1, 3).timeout(const Duration(seconds: 2)), throwsException);
    fail = false;
    expect(await cache.fetch(r, 1, 3).timeout(const Duration(seconds: 2)), 'Alafasy_128kbps/1:3');
  });

  test('every reciter has a distinct id and folder, and an unknown id falls back to the first', () {
    expect(reciters.map((r) => r.id).toSet().length, reciters.length);
    expect(reciters.map((r) => r.folder).toSet().length, reciters.length);
    expect(reciterById('nobody'), reciters.first);
    expect(
      everyAyahUrl(reciterById('husary'), 2, 255).toString(),
      'https://everyayah.com/data/Husary_128kbps/002255.mp3',
    );
  });

  group('in the reader', () {
    late QuranData quran;

    setUpAll(() async {
      TestWidgetsFlutterBinding.ensureInitialized();
      quran = await QuranData.load();
    });

    setUp(() => SharedPreferences.setMockInitialValues({}));

    Future<void> openFatiha(WidgetTester tester) async {
      tester.view.physicalSize = const Size(1080, 2400);
      tester.view.devicePixelRatio = 2.625;
      addTearDown(tester.view.reset);
      player.dispose();
      ownPlayer = false;
      player = AyahPlayer(source: source, out: () => out, ayahCount: (s) => quran.ayahs(s).length);
      await tester.pumpWidget(
        MaterialApp(
          theme: buildTheme(Brightness.light),
          home: AppScope(
            engine: FakeRecitationEngine(speed: 50),
            quran: quran,
            settings: AppSettings.memory(),
            ayahPlayer: () => player,
            child: const ReaderScreen(surah: 1),
          ),
        ),
      );
      await tester.pump(const Duration(milliseconds: 600));
    }

    bool listening(WidgetTester tester, int ayah) {
      final ctl = tester.widget<ChunkView>(find.byType(ChunkView).first).controller;
      final words = quran.ayahWords(1, ayah).length;
      return List.generate(words, (w) => ctl.visualOf(ctl.layout.index(ayah, w + 1)).value.listening).every((b) => b);
    }

    testWidgets('tapping an ayah number lets you listen to it, tinted on the page, with a bar to stop', (tester) async {
      await openFatiha(tester);
      await tester.tap(find.byWidgetPredicate((w) => w is AyahMarker && w.ayah == 2));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('listen-ayah')));
      await tester.pumpAndSettle();
      expect(out.played, ['1:2']);
      expect(find.byKey(const Key('listen-bar')), findsOneWidget);
      expect(find.text('Al-Fatihah · Ayah 2'), findsOneWidget);
      expect(listening(tester, 2), isTrue);
      expect(listening(tester, 3), isFalse);

      out.end();
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('listen-bar')), findsNothing);
      expect(listening(tester, 2), isFalse);
    });

    testWidgets('starting to recite stops the listening, so the microphone does not hear it', (tester) async {
      await openFatiha(tester);
      await tester.tap(find.byWidgetPredicate((w) => w is AyahMarker && w.ayah == 3));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('listen-from-here')));
      await tester.pumpAndSettle();
      expect(player.active, isTrue);
      await tester.tap(find.bySemanticsLabel('Start reciting'));
      await tester.pump(const Duration(milliseconds: 300));
      expect(player.active, isFalse);
      expect(out.playing, isFalse);
      await tester.tap(find.bySemanticsLabel('Stop reciting'));
      for (var i = 0; i < 4; i++) {
        await tester.pump(const Duration(milliseconds: 500));
      }
    });
  });
}
