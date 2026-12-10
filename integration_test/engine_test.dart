import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:waiya/app.dart';
import 'package:waiya/data/quran.dart';
import 'package:waiya/engine/fake_engine.dart';
import 'package:waiya/main.dart' show developerPanels;
import 'package:waiya/src/rust/api/engine.dart';
import 'package:waiya/src/rust/frb_generated.dart';
import 'package:waiya/state/app_state.dart';

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  setUpAll(() async => await RustLib.init());

  testWidgets('The Developer page calls the Rust engine port', (tester) async {
    final info = engineInfo();
    await tester.pumpWidget(
      WaiyaApp(
        engine: FakeRecitationEngine(),
        quran: await QuranData.load(),
        settings: AppSettings.memory(),
        skipStartup: true,
        developerBuilder: (context) => developerPanels(info, '', null),
      ),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('settings')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Developer'));
    await tester.pumpAndSettle();
    expect(find.text('@tilawa/core 2.2.0 (c5010b9)'), findsOneWidget);
  });
}
