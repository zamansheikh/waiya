import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:waiya/engine/recitation.dart';
import 'package:waiya/state/app_state.dart';
import 'package:waiya/theme/theme.dart';
import 'package:waiya/widgets/logo.dart';

/// First launch: the logo, the promise, and the model and reference download. Calls [onReady] when the engine is
/// ready (after a short moment on the logo when nothing needed downloading).
class StartupPage extends StatefulWidget {
  const StartupPage({super.key, required this.onReady});
  final VoidCallback onReady;

  @override
  State<StartupPage> createState() => _StartupPageState();
}

class _StartupPageState extends State<StartupPage> {
  final _progress = ValueNotifier<double>(0);
  PrepareProgress? _last;
  String? _error;
  bool _downloading = false;
  bool _done = false;
  bool _started = false;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (_started) return;
    _started = true;
    unawaited(_run());
  }

  @override
  void dispose() {
    _progress.dispose();
    super.dispose();
  }

  Future<void> _run() async {
    final engine = AppScope.of(context).engine;
    final minSplash = Future<void>.delayed(const Duration(milliseconds: 2300));
    setState(() => _error = null);
    try {
      final ready = await engine.isReady;
      if (!ready) {
        setState(() => _downloading = true);
        await _intro();
        var modelDone = 0;
        await for (final p in engine.prepare()) {
          if (!mounted) return;
          if (p.stage == 'model') modelDone = p.totalBytes;
          final total = modelDone == 0 ? p.totalBytes * 1.32 : modelDone * 1.32;
          final done = (p.stage == 'model' ? p.doneBytes : modelDone + p.doneBytes).toDouble();
          _progress.value = (done / total).clamp(0, 1);
          setState(() => _last = p);
        }
        _progress.value = 1;
      }
      await minSplash;
      if (!mounted) return;
      setState(() => _done = true);
      await Future<void>.delayed(const Duration(milliseconds: 450));
      if (mounted) widget.onReady();
    } catch (e) {
      if (!mounted) return;
      setState(() {
        _error = '$e'.replaceFirst('Exception: ', '');
        _downloading = false;
      });
    }
  }

  Future<void> _intro() => Future<void>.delayed(const Duration(milliseconds: 1500));

  String _mb(int b) => (b / 1e6).toStringAsFixed(1);

  @override
  Widget build(BuildContext context) {
    final p = _last;
    return Scaffold(
      backgroundColor: Brand.teal900,
      body: Container(
        decoration: const BoxDecoration(
          gradient: RadialGradient(
            center: Alignment(0, -0.35),
            radius: 1.2,
            colors: [Brand.tealLight, Brand.teal700, Brand.teal900],
            stops: [0, 0.5, 1],
          ),
        ),
        child: SafeArea(
          child: Center(
            child: Padding(
              padding: const EdgeInsets.symmetric(horizontal: 36),
              child: Column(
                mainAxisSize: MainAxisSize.min,
                children: [
                  WaiyaLogo(size: 190, progress: _downloading ? _progress : null),
                  const SizedBox(height: 18),
                  const Text(
                    'واعية',
                    style: TextStyle(
                      fontFamily: arabicFont,
                      fontSize: 44,
                      fontWeight: FontWeight.w700,
                      color: Brand.goldLight,
                    ),
                  ),
                  const Text(
                    'Waiya',
                    style: TextStyle(
                      fontSize: 18,
                      letterSpacing: 6,
                      color: Colors.white70,
                      fontWeight: FontWeight.w300,
                    ),
                  ),
                  const SizedBox(height: 28),
                  TweenAnimationBuilder<double>(
                    tween: Tween(begin: 0, end: 1),
                    duration: context.motion(const Duration(milliseconds: 1200)),
                    curve: Curves.easeOut,
                    builder: (context, v, child) => Opacity(
                      opacity: v,
                      child: Transform.translate(offset: Offset(0, 10 * (1 - v)), child: child),
                    ),
                    child: const Text(
                      'Listens to your recitation.\nAudio never leaves your phone.',
                      textAlign: TextAlign.center,
                      style: TextStyle(fontSize: 17, height: 1.5, color: Colors.white),
                    ),
                  ),
                  const SizedBox(height: 36),
                  SizedBox(
                    height: 124,
                    child: AnimatedSwitcher(
                      duration: context.motion(const Duration(milliseconds: 350)),
                      child: _error != null
                          ? Column(
                              key: const ValueKey('error'),
                              children: [
                                Text(
                                  _error!,
                                  textAlign: TextAlign.center,
                                  style: const TextStyle(color: Color(0xFFFFB4BF)),
                                ),
                                const SizedBox(height: 12),
                                FilledButton.icon(
                                  key: const Key('retry'),
                                  style: FilledButton.styleFrom(
                                    backgroundColor: Brand.goldLight,
                                    foregroundColor: Brand.teal900,
                                  ),
                                  onPressed: _run,
                                  icon: const Icon(Icons.refresh_rounded),
                                  label: const Text('Try again'),
                                ),
                              ],
                            )
                          : _done
                          ? const Row(
                              key: ValueKey('done'),
                              mainAxisAlignment: MainAxisAlignment.center,
                              children: [
                                Icon(Icons.check_circle_rounded, color: Brand.goldLight),
                                SizedBox(width: 8),
                                Text('Ready', style: TextStyle(color: Colors.white, fontSize: 16)),
                              ],
                            )
                          : _downloading
                          ? Column(
                              key: const ValueKey('progress'),
                              children: [
                                Text(
                                  p == null
                                      ? 'Getting ready…'
                                      : p.stage == 'model'
                                      ? 'Downloading the listening model'
                                      : 'Downloading the Quran reference',
                                  style: const TextStyle(color: Colors.white, fontSize: 15),
                                ),
                                const SizedBox(height: 10),
                                ValueListenableBuilder<double>(
                                  valueListenable: _progress,
                                  builder: (context, v, _) => ClipRRect(
                                    borderRadius: BorderRadius.circular(6),
                                    child: SizedBox(
                                      height: 6,
                                      child: Stack(
                                        children: [
                                          Container(color: Colors.white12),
                                          FractionallySizedBox(
                                            widthFactor: v,
                                            child: Container(
                                              decoration: const BoxDecoration(
                                                gradient: LinearGradient(colors: [Brand.goldDark, Brand.goldLight]),
                                              ),
                                            ),
                                          ),
                                        ],
                                      ),
                                    ),
                                  ),
                                ),
                                const SizedBox(height: 8),
                                Text(
                                  p == null ? '' : '${_mb(p.doneBytes)} of ${_mb(p.totalBytes)} MB   ·   one time only',
                                  key: const Key('prepare-sizes'),
                                  style: const TextStyle(color: Colors.white60, fontSize: 13),
                                ),
                              ],
                            )
                          : const SizedBox(key: ValueKey('idle')),
                    ),
                  ),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}
