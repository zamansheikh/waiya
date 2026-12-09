import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:tilawa_mobile/src/rust/api/engine.dart';
import 'package:tilawa_mobile/src/rust/api/models.dart';

/// Phase 0 (docs/PLAN.md): download the lite model on first launch, then time it on this phone.
class SpikePanel extends StatefulWidget {
  const SpikePanel({super.key, required this.appDir, this.runtimeError});

  final String appDir;

  /// Why ONNX Runtime didn't load, if it didn't.
  final String? runtimeError;

  @override
  State<SpikePanel> createState() => _SpikePanelState();
}

class _SpikePanelState extends State<SpikePanel> {
  static const _tier = 'lite';
  late ModelStatus _status = _read();
  DownloadProgress? _progress;
  Timer? _poll;
  bool _busy = false;
  int _threads = 1;
  BenchResult? _result;
  String? _error;

  ModelStatus _read() => modelStatus(appDir: widget.appDir, tierName: _tier);

  @override
  void dispose() {
    _poll?.cancel();
    super.dispose();
  }

  Future<void> _download() async {
    setState(() => (_busy = true, _error = null));
    _poll = Timer.periodic(const Duration(milliseconds: 250), (_) {
      setState(() => _progress = downloadProgress());
    });
    try {
      await downloadModel(appDir: widget.appDir, tierName: _tier);
    } catch (e) {
      _error = '$e';
    }
    _poll?.cancel();
    setState(() => (_busy = false, _progress = null, _status = _read()));
  }

  Future<void> _bench() async {
    setState(() => (_busy = true, _error = null, _result = null));
    try {
      _result = await benchModel(modelDir: _status.dir, calls: 60, threads: _threads);
    } catch (e) {
      _error = '$e';
    }
    setState(() => _busy = false);
  }

  String _mb(BigInt bytes) => '${(bytes.toDouble() / 1e6).toStringAsFixed(1)} MB';

  @override
  Widget build(BuildContext context) {
    final p = _progress;
    final r = _result;
    final text = Theme.of(context).textTheme;
    return Card(
      margin: const EdgeInsets.only(top: 16),
      child: Padding(
        padding: const EdgeInsets.all(16),
        child: Column(
          crossAxisAlignment: .start,
          spacing: 12,
          children: [
            Text('Phase 0: the model on this phone', style: text.titleMedium),
            if (widget.runtimeError case final e?) Text('ONNX Runtime did not load: $e'),
            Text(
              _status.ready
                  ? 'Model $_tier: ready'
                  : p != null
                  ? 'Model $_tier: downloading ${_mb(p.doneBytes)} of ${_mb(p.totalBytes)}'
                  : 'Model $_tier: not downloaded (${_mb(_status.downloadBytes)})',
              key: const Key('model-status'),
            ),
            if (p != null) LinearProgressIndicator(value: p.doneBytes.toDouble() / p.totalBytes.toDouble()),
            if (!_status.ready)
              FilledButton(
                key: const Key('download'),
                onPressed: _busy ? null : _download,
                child: const Text('Download'),
              )
            else ...[
              SegmentedButton<int>(
                segments: const [
                  ButtonSegment(value: 1, label: Text('1 thread')),
                  ButtonSegment(value: 2, label: Text('2 threads')),
                  ButtonSegment(value: 4, label: Text('4 threads')),
                ],
                selected: {_threads},
                onSelectionChanged: _busy ? null : (s) => setState(() => _threads = s.first),
              ),
              FilledButton(
                key: const Key('bench'),
                onPressed: _busy ? null : _bench,
                child: Text(_busy ? 'Running…' : 'Run 60 calls'),
              ),
            ],
            if (r != null)
              Text(
                'Load ${r.loadMs.toStringAsFixed(0)} ms, first call ${r.firstCallMs.toStringAsFixed(1)} ms\n'
                'Per call: median ${r.medianMs.toStringAsFixed(1)} ms, p95 ${r.p95Ms.toStringAsFixed(1)} ms\n'
                'Each call covers ${r.callAudioMs.toStringAsFixed(0)} ms of audio: '
                '${(r.realTimeFactor * 100).toStringAsFixed(1)}% of real time\n'
                'Checksum ${r.checksum.toStringAsFixed(4)}',
                key: const Key('bench-result'),
              ),
            if (_error case final e?) Text(e, style: TextStyle(color: Theme.of(context).colorScheme.error)),
          ],
        ),
      ),
    );
  }
}
