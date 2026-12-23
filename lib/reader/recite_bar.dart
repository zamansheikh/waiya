import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';
import 'package:waiya/engine/recitation.dart';
import 'package:waiya/reader/reader_controller.dart';
import 'package:waiya/theme/theme.dart';

/// The microphone button with pulse rings driven by the live level.
class MicButton extends StatefulWidget {
  const MicButton({super.key, required this.controller, required this.onPressed});

  final ReaderController controller;
  final VoidCallback onPressed;

  @override
  State<MicButton> createState() => _MicButtonState();
}

class _MicButtonState extends State<MicButton> with SingleTickerProviderStateMixin {
  late final AnimationController _anim = AnimationController(vsync: this, duration: const Duration(milliseconds: 2600));
  double _smooth = 0;

  @override
  void initState() {
    super.initState();
    widget.controller.phase.addListener(_phase);
    _phase();
  }

  void _phase() {
    final active = widget.controller.phase.value == ReaderPhase.listening;
    if (active && !_anim.isAnimating && !context.reduceMotion) {
      _anim.repeat();
    } else if (!active) {
      _anim.stop();
    }
  }

  @override
  void dispose() {
    widget.controller.phase.removeListener(_phase);
    _anim.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final c = widget.controller;
    return ValueListenableBuilder<ReaderPhase>(
      valueListenable: c.phase,
      builder: (context, phase, _) {
        final listening = phase == ReaderPhase.listening;
        final busy = phase == ReaderPhase.starting || phase == ReaderPhase.stopping;
        return SizedBox(
          width: 190,
          height: 150,
          child: Stack(
            alignment: Alignment.center,
            children: [
              if (listening)
                Positioned.fill(
                  child: RepaintBoundary(
                    child: AnimatedBuilder(
                      animation: Listenable.merge([_anim, c.level]),
                      builder: (context, _) {
                        final target = ((c.level.value + 60) / 42).clamp(0.0, 1.0);
                        _smooth += (target - _smooth) * 0.25;
                        return CustomPaint(painter: _PulsePainter(_anim.value, _smooth, context.wc.gold));
                      },
                    ),
                  ),
                ),
              Semantics(
                button: true,
                label: listening ? 'Stop reciting' : 'Start reciting',
                child: GestureDetector(
                  onTap: busy ? null : widget.onPressed,
                  child: AnimatedContainer(
                    duration: context.motion(const Duration(milliseconds: 300)),
                    curve: Curves.easeOutBack,
                    width: listening ? 72 : 80,
                    height: listening ? 72 : 80,
                    decoration: BoxDecoration(
                      shape: BoxShape.circle,
                      gradient: listening
                          ? LinearGradient(
                              begin: Alignment.topLeft,
                              end: Alignment.bottomRight,
                              colors: [context.wc.rose, Color.lerp(context.wc.rose, Colors.black, 0.25)!],
                            )
                          : Brand.goldGradient,
                      boxShadow: [
                        BoxShadow(
                          color: (listening ? context.wc.rose : Brand.goldDark).withValues(alpha: 0.5),
                          blurRadius: 22,
                          offset: const Offset(0, 8),
                        ),
                      ],
                    ),
                    child: AnimatedSwitcher(
                      duration: context.motion(const Duration(milliseconds: 220)),
                      child: busy
                          ? const Padding(
                              key: ValueKey('busy'),
                              padding: EdgeInsets.all(24),
                              child: CircularProgressIndicator(strokeWidth: 3, color: Brand.teal900),
                            )
                          : Icon(
                              listening ? Icons.stop_rounded : Icons.mic_rounded,
                              key: ValueKey(listening),
                              size: listening ? 34 : 38,
                              color: listening ? Colors.white : Brand.teal900,
                            ),
                    ),
                  ),
                ),
              ),
            ],
          ),
        );
      },
    );
  }
}

class _PulsePainter extends CustomPainter {
  _PulsePainter(this.t, this.level, this.color);
  final double t;
  final double level;
  final Color color;

  @override
  void paint(Canvas canvas, Size size) {
    final c = size.center(Offset.zero);
    // A steady halo that breathes with the voice, and rings drifting outward.
    canvas.drawCircle(
      c,
      44 + level * 14,
      Paint()
        ..shader = RadialGradient(
          colors: [
            color.withValues(alpha: 0.30 + level * 0.3),
            color.withValues(alpha: 0),
          ],
        ).createShader(Rect.fromCircle(center: c, radius: 44 + level * 14)),
    );
    for (var i = 0; i < 3; i++) {
      final p = (t + i / 3) % 1.0;
      final radius = 38 + p * (30 + level * 34);
      canvas.drawCircle(
        c,
        radius,
        Paint()
          ..style = PaintingStyle.stroke
          ..strokeWidth = 2.2 - p * 1.4
          ..color = color.withValues(alpha: math.max(0, (1 - p) * (0.25 + level * 0.55))),
      );
    }
  }

  @override
  bool shouldRepaint(_PulsePainter old) => true;
}

/// "Finding your place…" / "Following" / "Several places match" / "Lost", and the elapsed time.
class TrackerChip extends StatelessWidget {
  const TrackerChip({super.key, required this.controller, this.onResume});

  final ReaderController controller;
  final VoidCallback? onResume;

  static (String, IconData) describe(TrackerState s) => switch (s) {
    TrackerState.acquiring => ('Finding your place…', Icons.search_rounded),
    TrackerState.locked => ('Following', Icons.hearing_rounded),
    TrackerState.ambiguous => ('Several places match, keep reciting', Icons.alt_route_rounded),
    TrackerState.lost => ('Lost — tap to resume', Icons.refresh_rounded),
  };

  @override
  Widget build(BuildContext context) {
    final wc = context.wc;
    return ListenableBuilder(
      listenable: Listenable.merge([controller.tracker, controller.phase]),
      builder: (context, _) {
        final state = controller.tracker.value;
        final visible = state != null;
        return AnimatedSwitcher(
          duration: context.motion(const Duration(milliseconds: 300)),
          transitionBuilder: (child, anim) => FadeTransition(
            opacity: anim,
            child: SlideTransition(
              position: Tween(begin: const Offset(0, -0.4), end: Offset.zero).animate(anim),
              child: child,
            ),
          ),
          child: !visible ? const SizedBox(key: ValueKey('none'), height: 0) : _chip(context, state, wc),
        );
      },
    );
  }

  Widget _chip(BuildContext context, TrackerState state, WaiyaColors wc) {
    // Before audio flows (while the engine loads) nothing is being searched yet.
    final (label, icon) = controller.phase.value == ReaderPhase.starting
        ? ('Getting ready…', Icons.hourglass_top_rounded)
        : describe(state);
    final color = switch (state) {
      TrackerState.locked => wc.teal,
      TrackerState.acquiring => wc.gold,
      TrackerState.ambiguous => wc.amber,
      TrackerState.lost => wc.rose,
    };
    return GestureDetector(
      key: ValueKey(state),
      onTap: state == TrackerState.lost ? onResume : null,
      child: AnimatedContainer(
        duration: context.motion(const Duration(milliseconds: 300)),
        height: 36,
        padding: const EdgeInsets.symmetric(horizontal: 14),
        decoration: BoxDecoration(
          color: color.withValues(alpha: 0.14),
          borderRadius: BorderRadius.circular(20),
          border: Border.all(color: color.withValues(alpha: 0.45)),
        ),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            Icon(icon, size: 17, color: color),
            const SizedBox(width: 7),
            Flexible(
              child: Text(
                label,
                key: const Key('tracker-label'),
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: TextStyle(color: color, fontWeight: FontWeight.w700, fontSize: 13),
              ),
            ),
            const SizedBox(width: 10),
            ValueListenableBuilder<Duration>(
              valueListenable: controller.elapsed,
              builder: (context, d, _) {
                final s = d.inSeconds;
                return Text(
                  '${s ~/ 60}:${(s % 60).toString().padLeft(2, '0')}',
                  style: TextStyle(
                    color: color.withValues(alpha: 0.8),
                    fontSize: 13,
                    fontFeatures: const [FontFeature.tabularFigures()],
                  ),
                );
              },
            ),
          ],
        ),
      ),
    );
  }
}
