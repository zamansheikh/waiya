import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:tilawa_mobile/main.dart';
import 'package:tilawa_mobile/src/rust/api/engine.dart';
import 'package:tilawa_mobile/src/rust/frb_generated.dart';

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  setUpAll(() async => await RustLib.init());

  testWidgets('The app calls the Rust engine port', (tester) async {
    await tester.pumpWidget(TilawaApp(engine: engineInfo()));
    expect(find.text('@tilawa/core 2.2.0 (c5010b9)'), findsOneWidget);
  });
}
