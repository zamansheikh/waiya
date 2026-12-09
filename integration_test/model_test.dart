import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:path_provider/path_provider.dart';
import 'package:tilawa_mobile/src/rust/api/engine.dart';
import 'package:tilawa_mobile/src/rust/api/models.dart';
import 'package:tilawa_mobile/src/rust/frb_generated.dart';

/// Phase 0 on a device: download the lite model, run 60 calls on one thread, and print the timings.
void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  setUpAll(() async => await RustLib.init());

  testWidgets(
    'Downloads the lite model and runs it faster than real time',
    (tester) async {
      initRuntime(runtimeLibrary: Platform.isAndroid ? 'libonnxruntime.so' : '');
      final appDir = (await getApplicationSupportDirectory()).path;
      final dir = await downloadModel(appDir: appDir, tierName: 'lite');
      expect(modelStatus(appDir: appDir, tierName: 'lite').ready, isTrue);
      for (final threads in [1, 2]) {
        final r = await benchModel(modelDir: dir, calls: 60, threads: threads);
        // ignore: avoid_print
        print(
          'PHASE0 ${Platform.operatingSystem} threads=$threads load=${r.loadMs.toStringAsFixed(0)}ms '
          'first=${r.firstCallMs.toStringAsFixed(1)}ms median=${r.medianMs.toStringAsFixed(1)}ms '
          'p95=${r.p95Ms.toStringAsFixed(1)}ms rtf=${r.realTimeFactor.toStringAsFixed(3)} '
          'checksum=${r.checksum.toStringAsFixed(4)}',
        );
        expect(r.realTimeFactor, lessThan(1));
      }
    },
    timeout: const Timeout(Duration(minutes: 10)),
  );
}
