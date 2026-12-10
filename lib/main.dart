import 'dart:async';
import 'dart:io';

import 'package:material_ui/material_ui.dart';
import 'package:path_provider/path_provider.dart';
import 'package:waiya/app.dart';
import 'package:waiya/data/quran.dart';
import 'package:waiya/engine/engine_provider.dart';
import 'package:waiya/mic_panel.dart';
import 'package:waiya/spike_panel.dart';
import 'package:waiya/src/rust/api/engine.dart';
import 'package:waiya/src/rust/frb_generated.dart';
import 'package:waiya/state/app_state.dart';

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
  final (quran, settings) = await (QuranData.load(), AppSettings.load()).wait;
  final info = engineInfo();
  final engine = createEngine(settings);
  // The model and reference load in the background while the home screen draws, so the first mic tap is instant.
  unawaited(engine.warmUp());
  runApp(
    WaiyaApp(
      engine: engine,
      quran: quran,
      settings: settings,
      developerBuilder: (context) => developerPanels(info, appDir, runtimeError),
    ),
  );
}

/// The phase-0 panels (they call the real Rust bridge), reached from Settings > Developer.
Widget developerPanels(EngineInfo info, String appDir, String? runtimeError) => Column(
  crossAxisAlignment: CrossAxisAlignment.stretch,
  children: [
    ListTile(title: const Text('Engine'), subtitle: Text('Rust port ${info.portVersion}')),
    ListTile(
      title: const Text('Follows'),
      subtitle: Text('@tilawa/core ${info.upstreamSdk} (${info.upstreamCommit.substring(0, 7)})'),
    ),
    SpikePanel(appDir: appDir, runtimeError: runtimeError),
    const MicPanel(),
  ],
);
