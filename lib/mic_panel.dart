import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:record/record.dart';
import 'package:tilawa_mobile/src/rust/api/audio.dart';

/// Phase 0 (docs/PLAN.md): microphone audio reaching Rust. Records 16 kHz mono 16-bit PCM, the listener's input rate,
/// and pushes every chunk into a Rust probe that counts it.
class MicPanel extends StatefulWidget {
  const MicPanel({super.key});

  @override
  State<MicPanel> createState() => _MicPanelState();
}

class _MicPanelState extends State<MicPanel> {
  static const _rate = 16000;
  final _recorder = AudioRecorder();
  StreamSubscription<List<int>>? _sub;
  MicProbe? _probe;
  MicStats? _stats;
  String? _error;

  @override
  void dispose() {
    _sub?.cancel();
    _recorder.dispose();
    super.dispose();
  }

  Future<void> _start() async {
    setState(() => _error = null);
    try {
      if (!await _recorder.hasPermission()) {
        setState(() => _error = 'No microphone permission.');
        return;
      }
      final stream = await _recorder.startStream(
        const RecordConfig(encoder: AudioEncoder.pcm16bits, sampleRate: _rate, numChannels: 1),
      );
      final probe = MicProbe(sampleRate: _rate);
      _probe = probe;
      _sub = stream.listen(
        (chunk) => setState(() => _stats = probe.pushPcm16(bytes: chunk)),
        onError: (Object e) => setState(() => _error = '$e'),
      );
      setState(() {});
    } catch (e) {
      setState(() => _error = '$e');
    }
  }

  Future<void> _stop() async {
    await _sub?.cancel();
    _sub = null;
    await _recorder.stop();
    setState(() => _stats = _probe?.stats());
  }

  @override
  Widget build(BuildContext context) {
    final s = _stats;
    final listening = _sub != null;
    return Card(
      margin: const EdgeInsets.only(top: 16),
      child: Padding(
        padding: const EdgeInsets.all(16),
        child: Column(
          crossAxisAlignment: .start,
          spacing: 12,
          children: [
            Text('Phase 0: microphone to Rust', style: Theme.of(context).textTheme.titleMedium),
            FilledButton(
              key: const Key('mic'),
              onPressed: listening ? _stop : _start,
              child: Text(listening ? 'Stop' : 'Listen'),
            ),
            if (s != null) ...[
              LinearProgressIndicator(value: ((s.lastRmsDb + 60) / 60).clamp(0, 1)),
              Text(
                '${s.chunks} chunks, ${s.audioSeconds.toStringAsFixed(1)} s of audio '
                'in ${s.wallSeconds.toStringAsFixed(1)} s\n'
                'Level ${s.lastRmsDb.toStringAsFixed(0)} dB',
                key: const Key('mic-stats'),
              ),
            ],
            if (_error case final e?) Text(e, style: TextStyle(color: Theme.of(context).colorScheme.error)),
          ],
        ),
      ),
    );
  }
}
