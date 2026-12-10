import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';
import 'package:waiya/theme/theme.dart';

/// The path of an eight-pointed star: two squares, one turned 45 degrees (the rub el hizb outline).
Path starPath(Offset c, double r, {double rotation = -math.pi / 8}) {
  final inner = r * math.cos(math.pi / 4) / math.cos(math.pi / 8);
  final p = Path();
  for (var i = 0; i < 16; i++) {
    final a = rotation + i * math.pi / 8;
    final rr = i.isEven ? r : inner;
    final pt = c + Offset(math.cos(a), math.sin(a)) * rr;
    i == 0 ? p.moveTo(pt.dx, pt.dy) : p.lineTo(pt.dx, pt.dy);
  }
  return p..close();
}

class StarMedallionPainter extends CustomPainter {
  StarMedallionPainter({required this.fill, required this.line, this.lineWidth = 1.4});

  final List<Color> fill;
  final Color line;
  final double lineWidth;

  @override
  void paint(Canvas canvas, Size size) {
    final c = size.center(Offset.zero);
    final r = size.shortestSide / 2 - lineWidth;
    final star = starPath(c, r);
    canvas.drawPath(
      star,
      Paint()
        ..shader = LinearGradient(
          begin: Alignment.topLeft,
          end: Alignment.bottomRight,
          colors: fill,
        ).createShader(Offset.zero & size),
    );
    canvas.drawPath(
      star,
      Paint()
        ..style = PaintingStyle.stroke
        ..strokeWidth = lineWidth
        ..strokeJoin = StrokeJoin.round
        ..color = line,
    );
    canvas.drawPath(
      starPath(c, r * 0.8),
      Paint()
        ..style = PaintingStyle.stroke
        ..strokeWidth = lineWidth * 0.6
        ..color = line.withValues(alpha: 0.5),
    );
  }

  @override
  bool shouldRepaint(StarMedallionPainter old) => old.fill != fill || old.line != line;
}

/// A number inside an eight-pointed star.
class StarMedallion extends StatelessWidget {
  const StarMedallion({super.key, required this.number, this.size = 48, this.filled = false});

  final String number;
  final double size;

  /// Solid gold star (on dark banners) instead of a tinted one.
  final bool filled;

  @override
  Widget build(BuildContext context) {
    final wc = context.wc;
    final dark = Theme.of(context).brightness == Brightness.dark;
    return SizedBox(
      width: size,
      height: size,
      child: CustomPaint(
        painter: StarMedallionPainter(
          fill: filled
              ? const [Brand.goldLight, Brand.goldDark]
              : [wc.gold.withValues(alpha: dark ? 0.22 : 0.16), wc.gold.withValues(alpha: dark ? 0.08 : 0.06)],
          line: filled ? Brand.teal900.withValues(alpha: 0.6) : wc.gold,
        ),
        child: Center(
          child: Text(
            number,
            style: TextStyle(
              fontSize: size * (number.length > 2 ? 0.28 : 0.34),
              fontWeight: FontWeight.w700,
              color: filled ? Brand.teal900 : wc.ink,
              height: 1,
              fontFeatures: const [FontFeature.tabularFigures()],
            ),
          ),
        ),
      ),
    );
  }
}

/// The ornamental banner above a surah: a teal cartouche with gold double rule, lattice and star ends.
class SurahBannerPainter extends CustomPainter {
  SurahBannerPainter({this.dark = false});
  final bool dark;

  @override
  void paint(Canvas canvas, Size size) {
    final outer = RRect.fromRectAndRadius(Offset.zero & size, const Radius.circular(18));
    canvas.drawRRect(
      outer,
      Paint()
        ..shader = const LinearGradient(
          begin: Alignment.topLeft,
          end: Alignment.bottomRight,
          colors: [Brand.tealLight, Brand.teal700, Brand.teal900],
          stops: [0, 0.45, 1],
        ).createShader(Offset.zero & size),
    );
    final gold = Paint()
      ..shader = Brand.goldGradient.createShader(Offset.zero & size)
      ..style = PaintingStyle.stroke
      ..strokeWidth = 2.2;
    canvas.drawRRect(outer.deflate(1.5), gold);
    canvas.drawRRect(
      outer.deflate(7),
      gold
        ..strokeWidth = 0.9
        ..color = Brand.goldLight,
    );

    // A lattice of small diamonds between the end medallions.
    final clip = outer.deflate(8);
    canvas.save();
    canvas.clipRRect(clip);
    final lattice = Paint()
      ..color = Brand.goldLight.withValues(alpha: 0.13)
      ..style = PaintingStyle.stroke
      ..strokeWidth = 0.8;
    const step = 14.0;
    for (var x = -size.height; x < size.width + size.height; x += step) {
      canvas.drawLine(Offset(x, 0), Offset(x + size.height, size.height), lattice);
      canvas.drawLine(Offset(x, size.height), Offset(x + size.height, 0), lattice);
    }
    canvas.restore();

    // Star medallions at both ends.
    final r = size.height * 0.30;
    for (final cx in [size.height * 0.62, size.width - size.height * 0.62]) {
      final c = Offset(cx, size.height / 2);
      canvas.drawCircle(c, r * 1.25, Paint()..color = Brand.teal900.withValues(alpha: 0.55));
      canvas.drawPath(
        starPath(c, r),
        Paint()..shader = Brand.goldGradient.createShader(Rect.fromCircle(center: c, radius: r)),
      );
      canvas.drawPath(starPath(c, r * 0.55), Paint()..color = Brand.teal900);
      canvas.drawCircle(c, r * 0.18, Paint()..color = Brand.goldLight);
    }
  }

  @override
  bool shouldRepaint(SurahBannerPainter old) => old.dark != dark;
}

/// A thin ornamental rule with a small star in the middle.
class OrnamentRule extends StatelessWidget {
  const OrnamentRule({super.key, this.width = 180});
  final double width;

  @override
  Widget build(BuildContext context) {
    final c = context.wc.gold;
    return SizedBox(
      width: width,
      height: 18,
      child: CustomPaint(painter: _RulePainter(c)),
    );
  }
}

class _RulePainter extends CustomPainter {
  _RulePainter(this.color);
  final Color color;

  @override
  void paint(Canvas canvas, Size size) {
    final y = size.height / 2;
    final mid = size.width / 2;
    final shader = LinearGradient(colors: [color.withValues(alpha: 0), color, color.withValues(alpha: 0)])
        .createShader(Offset.zero & size);
    canvas.drawLine(
      Offset(0, y),
      Offset(mid - 12, y),
      Paint()
        ..shader = shader
        ..strokeWidth = 1,
    );
    canvas.drawLine(
      Offset(mid + 12, y),
      Offset(size.width, y),
      Paint()
        ..shader = shader
        ..strokeWidth = 1,
    );
    canvas.drawPath(starPath(Offset(mid, y), 6), Paint()..color = color);
  }

  @override
  bool shouldRepaint(_RulePainter old) => old.color != color;
}

/// Strokes [path] as a dashed line.
void drawDashed(Canvas canvas, Path path, Paint paint, {double dash = 3, double gap = 3}) {
  for (final m in path.computeMetrics()) {
    var d = 0.0;
    while (d < m.length) {
      canvas.drawPath(m.extractPath(d, math.min(d + dash, m.length)), paint);
      d += dash + gap;
    }
  }
}

/// A wavy line along the bottom of [size], for a confirmed mistake.
class WavyUnderlinePainter extends CustomPainter {
  WavyUnderlinePainter(this.color);
  final Color color;

  @override
  void paint(Canvas canvas, Size size) {
    final y = size.height - 3;
    final p = Path()..moveTo(2, y);
    const wave = 5.0;
    var x = 2.0;
    var up = true;
    while (x < size.width - 2) {
      p.quadraticBezierTo(x + wave / 2, up ? y - 2.6 : y + 2.6, math.min(x + wave, size.width - 2), y);
      x += wave;
      up = !up;
    }
    canvas.drawPath(
      p,
      Paint()
        ..color = color
        ..style = PaintingStyle.stroke
        ..strokeWidth = 1.8
        ..strokeCap = StrokeCap.round,
    );
  }

  @override
  bool shouldRepaint(WavyUnderlinePainter old) => old.color != color;
}

/// A dotted rounded outline ("word still owed") or a dashed underline (skipped passage).
class DottedOutlinePainter extends CustomPainter {
  DottedOutlinePainter(this.color, {this.underlineOnly = false});
  final Color color;
  final bool underlineOnly;

  @override
  void paint(Canvas canvas, Size size) {
    final paint = Paint()
      ..color = color
      ..style = PaintingStyle.stroke
      ..strokeWidth = 1.8
      ..strokeCap = StrokeCap.round;
    final path = Path();
    if (underlineOnly) {
      path
        ..moveTo(1, size.height - 3)
        ..lineTo(size.width - 1, size.height - 3);
      drawDashed(canvas, path, paint, dash: 6, gap: 4);
    } else {
      path.addRRect(RRect.fromRectAndRadius((Offset.zero & size).deflate(2), const Radius.circular(10)));
      drawDashed(canvas, path, paint, dash: 0.1, gap: 4.2);
    }
  }

  @override
  bool shouldRepaint(DottedOutlinePainter old) => old.color != color || old.underlineOnly != underlineOnly;
}
