import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:waiya/data/quran.dart';
import 'package:waiya/engine/fake_engine.dart';
import 'package:waiya/state/app_state.dart';
import 'package:waiya/theme/theme.dart';
import 'package:waiya/ui/about_pages.dart';
import 'package:waiya/ui/settings_page.dart';
import 'package:waiya/version.dart';

void main() {
  late QuranData quran;

  setUpAll(() async {
    TestWidgetsFlutterBinding.ensureInitialized();
    quran = await QuranData.load();
  });

  Future<AppSettings> pump(WidgetTester tester, Widget page, {AppSettings? settings}) async {
    final s = settings ?? AppSettings.memory();
    await tester.pumpWidget(
      AppScope(
        engine: FakeRecitationEngine(),
        quran: quran,
        settings: s,
        child: DeveloperHook(
          builder: (_) => const Text('panels'),
          child: MaterialApp(theme: buildTheme(Brightness.light), home: page),
        ),
      ),
    );
    return s;
  }

  Future<bool> listsDeveloper(WidgetTester tester) async {
    await tester.scrollUntilVisible(find.text('About Waiya'), 200, scrollable: find.byType(Scrollable).first);
    await tester.drag(find.byType(Scrollable).first, const Offset(0, -400));
    await tester.pump(const Duration(milliseconds: 600));
    return find.text('Developer').evaluate().isNotEmpty;
  }

  testWidgets('a release build does not list Developer', (tester) async {
    await pump(tester, const SettingsPage(debugBuild: false));
    expect(await listsDeveloper(tester), isFalse);
  });

  testWidgets('a debug build lists it', (tester) async {
    await pump(tester, const SettingsPage(debugBuild: true));
    expect(await listsDeveloper(tester), isTrue);
  });

  testWidgets('seven taps on the version unlock it, counting down the last ones', (tester) async {
    final s = await pump(tester, const AboutPage());
    final version = find.byKey(const Key('version'));
    for (var i = 1; i <= 6; i++) {
      await tester.tap(version);
      await tester.pump(const Duration(milliseconds: 50));
      expect(s.developer, isFalse, reason: 'after $i taps');
      if (i < 3) expect(find.byType(SnackBar), findsNothing, reason: 'after $i taps');
    }
    await tester.pump(const Duration(milliseconds: 500));
    expect(find.text('You are 1 tap away from Developer.'), findsOneWidget);
    await tester.tap(version);
    expect(s.developer, isTrue);

    await pump(tester, const SettingsPage(debugBuild: false), settings: s);
    expect(await listsDeveloper(tester), isTrue);
  });

  testWidgets('its own switch hides it again', (tester) async {
    final s = AppSettings.memory()..setDeveloper(true);
    await pump(tester, DeveloperPage(builder: (_) => const Text('panels')), settings: s);
    await tester.tap(find.byKey(const Key('developer-switch')));
    expect(s.developer, isFalse);
  });

  test('the version shown is the version built', () {
    final line = File('pubspec.yaml').readAsLinesSync().firstWhere((l) => l.startsWith('version:'));
    expect(line.split(':')[1].trim().split('+').first, appVersion);
  });
}
