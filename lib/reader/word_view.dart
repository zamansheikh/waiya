import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/foundation.dart' show ValueListenable;
import 'package:flutter/scheduler.dart';
import 'package:material_ui/material_ui.dart';
import 'package:waiya/data/pronunciation.dart';
import 'package:waiya/data/quran.dart';
import 'package:waiya/reader/reader_controller.dart';
import 'package:waiya/theme/theme.dart';
import 'package:waiya/widgets/ornaments.dart';

TextStyle quranStyle(double size, Color color) =>
    TextStyle(fontFamily: quranFont, fontSize: size, height: 1.0, color: color);

/// The pronunciation under an Arabic word of [arabicSize]: small, but never below what can be read.
TextStyle pronunciationStyle(double arabicSize, Color color) =>
    TextStyle(fontSize: math.max(12.5, arabicSize * 0.42), height: 1.25, color: color);

/// The gap between an Arabic word and its pronunciation: the Quran font's low marks hang below its line.
double pronunciationGap(double arabicSize) => arabicSize * 0.54;

/// One word of the Quran. It listens only to its own [WordVisual], so a recitation event repaints the few words it
/// touches. The word is its own widget so Arabic shaping stays right (words never join across spaces) and each can
/// be highlighted, marked, hidden (hifz) and found.
class WordView extends StatefulWidget {
  const WordView({
    super.key,
    required this.controller,
    required this.index,
    required this.text,
    required this.fontSize,
    this.pronunciation,
    this.onTap,
  });

  final ReaderController controller;
  final int index;
  final String text;
  final double fontSize;

  /// How the word is said, written under it; null when not shown.
  final String? pronunciation;
  final void Function(int index)? onTap;

  @override
  State<WordView> createState() => _WordViewState();
}

class _WordViewState extends State<WordView> with TickerProviderStateMixin {
  late ValueListenable<WordVisual> _listenable;
  late WordVisual _v;
  AnimationController? _reveal;
  AnimationController? _shake;
  bool _peek = false;
  Timer? _peekTimer;

  @override
  void initState() {
    super.initState();
    _attach();
  }

  void _attach() {
    _listenable = widget.controller.visualOf(widget.index);
    _v = _listenable.value;
    _listenable.addListener(_changed);
    if (_v.current) _requestReveal();
  }

  @override
  void didUpdateWidget(WordView old) {
    super.didUpdateWidget(old);
    // Compare what the word listens to, not its index: every surah counts its words from 0, so the same index is another
    // word, with another notifier, once the page shows another surah.
    if (widget.controller.visualOf(widget.index) != _listenable) {
      _listenable.removeListener(_changed);
      _attach();
    }
  }

  @override
  void dispose() {
    _listenable.removeListener(_changed);
    _peekTimer?.cancel();
    _reveal?.dispose();
    _shake?.dispose();
    super.dispose();
  }

  void _requestReveal() {
    SchedulerBinding.instance.addPostFrameCallback((_) {
      if (mounted) widget.controller.revealHandler?.call(context);
    });
  }

  void _changed() {
    final n = _listenable.value;
    final old = _v;
    if (n == old) return;
    if (old.hidden && !n.hidden) {
      _reveal ??= AnimationController(vsync: this, duration: const Duration(milliseconds: 750));
      if (context.reduceMotion) {
        _reveal!.value = 1;
      } else {
        _reveal!.forward(from: 0);
      }
    }
    if (n.mark == MarkKind.confirmed && old.mark != MarkKind.confirmed && !context.reduceMotion) {
      _shake ??= AnimationController(vsync: this, duration: const Duration(milliseconds: 650));
      _shake!.forward(from: 0);
    }
    setState(() => _v = n);
    if (n.current && !old.current) _requestReveal();
  }

  void _togglePeek() {
    setState(() => _peek = true);
    _peekTimer?.cancel();
    _peekTimer = Timer(const Duration(milliseconds: 1600), () {
      if (mounted) setState(() => _peek = false);
    });
  }

  @override
  Widget build(BuildContext context) {
    final wc = context.wc;
    final v = _v;
    final hiddenNow = v.hidden && !_peek;
    final revealing = _reveal != null && _reveal!.isAnimating;
    final marked = v.mark != MarkKind.none;
    // Hifz: a revealed mistake shows in red.
    final inkColor = (widget.controller.hifz && v.mark == MarkKind.confirmed)
        ? wc.rose
        : v.pending
        ? wc.inkMuted
        : wc.ink;

    Widget text = AnimatedDefaultTextStyle(
      duration: context.motion(const Duration(milliseconds: 380)),
      curve: Curves.easeOut,
      style: quranStyle(widget.fontSize, hiddenNow ? Colors.transparent : inkColor),
      child: Text(widget.text, textDirection: TextDirection.rtl),
    );

    if (revealing && !hiddenNow) {
      text = AnimatedBuilder(
        animation: _reveal!,
        builder: (context, _) {
          final t = Curves.easeOutCubic.transform(_reveal!.value);
          return Stack(
            children: [
              Positioned.fill(child: _placeholder(wc, 1 - t)),
              ShaderMask(
                blendMode: BlendMode.dstIn,
                shaderCallback: (r) => LinearGradient(
                  begin: Alignment.centerRight,
                  end: Alignment.centerLeft,
                  colors: const [Color(0xFFFFFFFF), Color(0xFFFFFFFF), Color(0x00FFFFFF), Color(0x00FFFFFF)],
                  stops: [0, math.max(0, t * 1.5 - 0.5), math.min(1, t * 1.5), 1],
                ).createShader(r),
                child: Text(
                  widget.text,
                  textDirection: TextDirection.rtl,
                  style: quranStyle(widget.fontSize, Color.lerp(wc.gold, inkColor, t)!),
                ),
              ),
            ],
          );
        },
      );
    } else if (hiddenNow) {
      text = Stack(
        children: [
          Positioned.fill(child: _placeholder(wc, 1)),
          text,
        ],
      );
    }

    final said = widget.pronunciation;
    if (said != null) {
      text = Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          text,
          SizedBox(height: pronunciationGap(widget.fontSize)),
          // Hidden with its word in hifz mode, or it would give the word away.
          AnimatedOpacity(
            duration: context.motion(const Duration(milliseconds: 380)),
            opacity: hiddenNow ? 0 : 1,
            child: ExcludeSemantics(
              child: Text(
                said,
                textDirection: TextDirection.ltr,
                softWrap: false,
                style: pronunciationStyle(
                  widget.fontSize,
                  v.current || inkColor == wc.rose ? inkColor : inkColor.withValues(alpha: inkColor.a * 0.72),
                ),
              ),
            ),
          ),
        ],
      );
    }

    Widget decorated = AnimatedContainer(
      duration: context.motion(const Duration(milliseconds: 320)),
      curve: Curves.easeOutCubic,
      margin: const EdgeInsets.symmetric(horizontal: 1.5, vertical: 2),
      padding: EdgeInsets.fromLTRB(
        widget.fontSize * 0.12,
        widget.fontSize * 0.28,
        widget.fontSize * 0.12,
        widget.fontSize * (said == null ? 0.28 : 0.2),
      ),
      decoration: BoxDecoration(
        borderRadius: BorderRadius.circular(12),
        color: v.current
            ? wc.goldGlow.withValues(alpha: 0.28)
            : v.listening
            ? wc.teal.withValues(alpha: 0.16)
            : Colors.transparent,
        boxShadow: [
          if (v.current) BoxShadow(color: wc.goldGlow.withValues(alpha: 0.42), blurRadius: 16, spreadRadius: 1),
        ],
      ),
      child: text,
    );

    if (marked) {
      decorated = CustomPaint(
        foregroundPainter: switch (v.mark) {
          MarkKind.confirmed => WavyUnderlinePainter(wc.rose),
          MarkKind.owed => DottedOutlinePainter(wc.amber),
          _ => DottedOutlinePainter(wc.amber, underlineOnly: true),
        },
        child: decorated,
      );
    }

    if (_shake != null) {
      final shake = _shake!;
      decorated = AnimatedBuilder(
        animation: shake,
        builder: (context, child) {
          final t = shake.value;
          final dx = shake.isAnimating ? math.sin(t * math.pi * 7) * 4 * (1 - t) : 0.0;
          final flash = shake.isAnimating ? (1 - t) * 0.28 : 0.0;
          return Transform.translate(
            offset: Offset(dx, 0),
            child: DecoratedBox(
              decoration: BoxDecoration(
                borderRadius: BorderRadius.circular(12),
                color: wc.rose.withValues(alpha: flash),
              ),
              child: child,
            ),
          );
        },
        child: decorated,
      );
    }

    final tappable = marked || hiddenNow || widget.onTap != null;
    if (!tappable) return decorated;
    return GestureDetector(
      behavior: HitTestBehavior.opaque,
      onTap: () {
        if (marked) {
          widget.onTap?.call(widget.index);
        } else if (hiddenNow) {
          _togglePeek();
        }
      },
      child: decorated,
    );
  }

  Widget _placeholder(WaiyaColors wc, double opacity) {
    return Padding(
      padding: EdgeInsets.symmetric(vertical: widget.fontSize * 0.38, horizontal: 2),
      child: DecoratedBox(
        decoration: BoxDecoration(
          borderRadius: BorderRadius.circular(widget.fontSize * 0.2),
          color: wc.ink.withValues(alpha: 0.09 * opacity),
          border: Border.all(color: wc.gold.withValues(alpha: 0.22 * opacity), width: 0.8),
        ),
      ),
    );
  }
}

/// The ayah end marker: U+06DD with the Arabic-Indic number, which the Amiri Quran font draws as an ornate rosette.
class AyahMarker extends StatelessWidget {
  const AyahMarker({super.key, required this.ayah, required this.fontSize, this.onTap});

  final int ayah;
  final double fontSize;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final wc = context.wc;
    return GestureDetector(
      onTap: onTap,
      behavior: HitTestBehavior.opaque,
      child: Padding(
        padding: EdgeInsets.symmetric(horizontal: 3, vertical: fontSize * 0.28 + 2),
        child: Text(
          '۝${arabicDigits(ayah)}',
          textDirection: TextDirection.rtl,
          style: TextStyle(fontFamily: quranFont, fontSize: fontSize * 0.92, height: 1.0, color: wc.gold),
        ),
      ),
    );
  }
}

/// A paragraph of ayahs: every word its own widget in an RTL [Wrap].
class ChunkView extends StatelessWidget {
  const ChunkView({
    super.key,
    required this.controller,
    required this.chunk,
    required this.fontSize,
    this.pronunciation,
    this.anchorAyah,
    this.anchorKey,
    this.onWordTap,
    this.onMarkerTap,
  });

  final ReaderController controller;
  final Chunk chunk;
  final double fontSize;

  /// Written under each word when given.
  final PronunciationText? pronunciation;

  /// The ayah whose first word carries [anchorKey], so the view can scroll to it.
  final int? anchorAyah;
  final GlobalKey? anchorKey;
  final void Function(int index)? onWordTap;
  final void Function(int ayah)? onMarkerTap;

  @override
  Widget build(BuildContext context) {
    final layout = controller.layout;
    final children = <Widget>[];
    for (var a = chunk.fromAyah; a <= chunk.toAyah; a++) {
      final words = controller.quran.ayahWords(layout.surah, a);
      final said = pronunciation?.ayahWords(layout.surah, a);
      for (var w = 0; w < words.length; w++) {
        final i = layout.ayahStarts[a - 1] + w;
        children.add(
          WordView(
            key: a == anchorAyah && w == 0 && anchorKey != null ? anchorKey : ValueKey(i),
            controller: controller,
            index: i,
            text: words[w],
            fontSize: fontSize,
            pronunciation: said?[w],
            onTap: onWordTap,
          ),
        );
      }
      children.add(AyahMarker(ayah: a, fontSize: fontSize, onTap: onMarkerTap == null ? null : () => onMarkerTap!(a)));
    }
    return Directionality(
      textDirection: TextDirection.rtl,
      child: Wrap(textDirection: TextDirection.rtl, alignment: WrapAlignment.start, runSpacing: 0, children: children),
    );
  }
}
