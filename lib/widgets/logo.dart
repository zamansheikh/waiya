import 'dart:math' as math;

import 'package:flutter/foundation.dart' show ValueListenable;
import 'package:material_ui/material_ui.dart';
import 'package:waiya/theme/theme.dart';

/// The ع of the app icon: it draws in from the top, then sound arcs pulse toward its head.
class WaiyaLogo extends StatefulWidget {
  const WaiyaLogo({super.key, this.size = 180, this.animate = true, this.progress});

  final double size;
  final bool animate;

  /// Optional progress (0..1) shown as a gold arc around the mark (used while getting ready).
  final ValueListenable<double>? progress;

  @override
  State<WaiyaLogo> createState() => _WaiyaLogoState();
}

class _WaiyaLogoState extends State<WaiyaLogo> with TickerProviderStateMixin {
  late final AnimationController _intro = AnimationController(
    vsync: this,
    duration: const Duration(milliseconds: 1500),
  );
  late final AnimationController _pulse = AnimationController(
    vsync: this,
    duration: const Duration(milliseconds: 2200),
  );

  @override
  void initState() {
    super.initState();
    if (widget.animate) {
      _intro.forward().then((_) {
        if (mounted) _pulse.repeat();
      });
    } else {
      _intro.value = 1;
      _pulse.value = 0.5;
    }
  }

  @override
  void dispose() {
    _intro.dispose();
    _pulse.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final s = widget.size;
    if (context.reduceMotion && _intro.isAnimating) {
      _intro.value = 1;
    }
    return SizedBox(
      width: s,
      height: s,
      child: AnimatedBuilder(
        animation: Listenable.merge([_intro, _pulse, ?widget.progress]),
        builder: (context, _) {
          final t = Curves.easeOutCubic.transform(_intro.value);
          return Stack(
            alignment: Alignment.center,
            children: [
              if (widget.progress != null)
                Positioned.fill(child: CustomPaint(painter: _ProgressRingPainter(widget.progress!.value, t))),
              Positioned.fill(child: CustomPaint(painter: _GlyphPainter(t))),
              Positioned.fill(child: CustomPaint(painter: _ArcsPainter(_intro.value, _pulse.value))),
            ],
          );
        },
      ),
    );
  }
}

class _ArcsPainter extends CustomPainter {
  _ArcsPainter(this.intro, this.pulse);
  final double intro;
  final double pulse;

  @override
  void paint(Canvas canvas, Size size) {
    final s = size.width;
    final c = Offset(s * -0.01, s * 0.33);
    for (var i = 0; i < 3; i++) {
      // Waves travel outward: each arc's alpha rises and falls in turn.
      final phase = ((pulse * 3) - i) % 3;
      final wave = intro < 1 ? (intro > 0.7 ? (intro - 0.7) / 0.3 : 0.0) : math.max(0.0, 1 - phase * 1.1);
      final alpha = (0.28 + 0.72 * wave).clamp(0.0, 1.0) * (intro > 0.7 ? 1.0 : 0.0);
      final r = s * (0.21 + i * 0.09);
      final paint = Paint()
        ..color = Brand.goldLight.withValues(alpha: alpha)
        ..style = PaintingStyle.stroke
        ..strokeCap = StrokeCap.round
        ..strokeWidth = s * 0.028;
      canvas.drawArc(Rect.fromCircle(center: c, radius: r), -0.66, 1.32, false, paint);
    }
  }

  @override
  bool shouldRepaint(_ArcsPainter old) => old.intro != intro || old.pulse != pulse;
}

class _ProgressRingPainter extends CustomPainter {
  _ProgressRingPainter(this.value, this.fade);
  final double value;
  final double fade;

  @override
  void paint(Canvas canvas, Size size) {
    final rect = Offset.zero & size;
    final r = rect.deflate(2);
    canvas.drawArc(
      r,
      0,
      math.pi * 2,
      false,
      Paint()
        ..color = Brand.goldLight.withValues(alpha: 0.14 * fade)
        ..style = PaintingStyle.stroke
        ..strokeWidth = 3,
    );
    canvas.drawArc(
      r,
      -math.pi / 2,
      math.pi * 2 * value.clamp(0, 1),
      false,
      Paint()
        ..shader = SweepGradient(
          startAngle: -math.pi / 2,
          endAngle: math.pi * 1.5,
          colors: const [Brand.goldDark, Brand.goldLight, Brand.goldDark],
          transform: const GradientRotation(-math.pi / 2),
        ).createShader(r)
        ..style = PaintingStyle.stroke
        ..strokeCap = StrokeCap.round
        ..strokeWidth = 4,
    );
  }

  @override
  bool shouldRepaint(_ProgressRingPainter old) => old.value != value || old.fade != fade;
}

/// The letter itself, drawn in one canvas so nothing clips it: it wipes in from the top, in the brand gold.
class _GlyphPainter extends CustomPainter {
  _GlyphPainter(this.t);
  final double t;

  @override
  void paint(Canvas canvas, Size size) {
    if (t <= 0) return;
    final s = size.width;
    final tp = TextPainter(
      textDirection: TextDirection.rtl,
      text: TextSpan(
        text: 'ع',
        style: TextStyle(
          fontFamily: arabicFont,
          fontWeight: FontWeight.w700,
          fontSize: s * 0.78,
          height: 1.0,
          foreground: Paint()..shader = Brand.goldGradient.createShader(Rect.fromLTWH(0, s * 0.2, s, s * 0.6)),
        ),
      ),
    )..layout();
    final at = Offset((s - tp.width) / 2 + s * 0.03, (s - tp.height) / 2 - s * 0.1 + (1 - t) * s * 0.05);
    canvas.save();
    canvas.clipRect(Rect.fromLTWH(0, 0, s, s * (t * 1.15).clamp(0, 1)));
    canvas.saveLayer(Offset.zero & size, Paint()..color = Color.fromRGBO(255, 255, 255, t.clamp(0, 1)));
    tp.paint(canvas, at);
    canvas.restore();
    canvas.restore();
  }

  @override
  bool shouldRepaint(_GlyphPainter old) => old.t != t;
}
