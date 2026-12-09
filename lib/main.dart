import 'package:material_ui/material_ui.dart';
import 'package:tilawa_mobile/src/rust/api/engine.dart';
import 'package:tilawa_mobile/src/rust/frb_generated.dart';

Future<void> main() async {
  await RustLib.init();
  runApp(TilawaApp(engine: engineInfo()));
}

/// The app. For now one page showing which engine port it runs; recitation comes with phase 1 (docs/PLAN.md).
class TilawaApp extends StatelessWidget {
  const TilawaApp({super.key, required this.engine});

  final EngineInfo engine;

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'Tilawa',
      theme: ThemeData(colorScheme: .fromSeed(seedColor: Colors.teal)),
      home: Scaffold(
        appBar: AppBar(title: const Text('Tilawa')),
        body: ListView(
          padding: const EdgeInsets.all(16),
          children: [
            ListTile(
              title: const Text('Engine'),
              subtitle: Text('Rust port ${engine.portVersion}'),
            ),
            ListTile(
              title: const Text('Follows'),
              subtitle: Text(
                '@tilawa/core ${engine.upstreamSdk} '
                '(${engine.upstreamCommit.substring(0, 7)})',
              ),
            ),
          ],
        ),
      ),
    );
  }
}
