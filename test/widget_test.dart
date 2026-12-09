import 'package:flutter_test/flutter_test.dart';
import 'package:tilawa_mobile/main.dart';
import 'package:tilawa_mobile/src/rust/api/engine.dart';

void main() {
  testWidgets('Shows which engine port it runs', (tester) async {
    await tester.pumpWidget(
      const TilawaApp(
        engine: EngineInfo(
          portVersion: '0.1.0',
          upstreamSdk: '2.2.0',
          upstreamCommit: 'c5010b95a60acb1099fa03207bbfaefb438f8ed6',
        ),
      ),
    );
    expect(find.text('Rust port 0.1.0'), findsOneWidget);
    expect(find.text('@tilawa/core 2.2.0 (c5010b9)'), findsOneWidget);
  });
}
