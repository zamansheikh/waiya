import 'dart:io';

import 'package:material_ui/material_ui.dart';
import 'package:path_provider/path_provider.dart';
import 'package:tilawa_mobile/mic_panel.dart';
import 'package:tilawa_mobile/spike_panel.dart';
import 'package:tilawa_mobile/src/rust/api/engine.dart';
import 'package:tilawa_mobile/src/rust/frb_generated.dart';

Future<void> main() async {
  WidgetsFlutterBinding.ensureInitialized();
  await RustLib.init();
  final appDir = (await getApplicationSupportDirectory()).path;
  String? runtimeError;
  try {
    // Android carries ONNX Runtime inside the app (the onnxruntime-android AAR), found by name. iOS links it in.
    initRuntime(runtimeLibrary: Platform.isAndroid ? 'libonnxruntime.so' : '');
  } catch (e) {
    runtimeError = '$e';
  }
  runApp(
    TilawaApp(
      engine: engineInfo(),
      spike: Column(
        crossAxisAlignment: .stretch,
        children: [
          SpikePanel(appDir: appDir, runtimeError: runtimeError),
          const MicPanel(),
        ],
      ),
    ),
  );
}

/// The app. For now one page: which engine port it runs, and the phase 0 measurements (docs/PLAN.md).
class TilawaApp extends StatelessWidget {
  const TilawaApp({super.key, required this.engine, this.spike});

  final EngineInfo engine;

  /// The phase 0 panel; left out where there's no Rust library to call (widget tests).
  final Widget? spike;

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
            ?spike,
          ],
        ),
      ),
    );
  }
}
