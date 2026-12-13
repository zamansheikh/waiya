import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';
import 'package:waiya/data/quran.dart';
import 'package:waiya/engine/recitation.dart';
import 'package:waiya/theme/theme.dart';

// ---------------------------------------------------------------------------------------------------------------
// Range picker

/// What the reciter chose in the range sheet.
class RangeChoice {
  const RangeChoice(this.passage, this.hifz);

  /// Null: free recitation.
  final Passage? passage;
  final bool hifz;
}

Future<RangeChoice?> showRangeSheet(
  BuildContext context, {
  required Surah surah,
  required Passage? current,
  required bool hifz,
}) {
  return showModalBottomSheet<RangeChoice>(
    context: context,
    isScrollControlled: true,
    builder: (_) => _RangeSheet(surah: surah, current: current, hifz: hifz),
  );
}

class _RangeSheet extends StatefulWidget {
  const _RangeSheet({required this.surah, required this.current, required this.hifz});

  final Surah surah;
  final Passage? current;
  final bool hifz;

  @override
  State<_RangeSheet> createState() => _RangeSheetState();
}

class _RangeSheetState extends State<_RangeSheet> {
  late bool _memorize = widget.current != null;
  late int _from = widget.current?.fromAyah ?? 1;
  late int _to = widget.current?.toAyah ?? math.min(widget.surah.ayahCount, 7);
  late bool _hifz = widget.hifz;
  late final _fromCtl = FixedExtentScrollController(initialItem: _from - 1);
  late final _toCtl = FixedExtentScrollController(initialItem: _to - 1);

  @override
  void dispose() {
    _fromCtl.dispose();
    _toCtl.dispose();
    super.dispose();
  }

  void _setRange(int from, int to) {
    setState(() {
      _from = from;
      _to = to;
    });
    _fromCtl.animateToItem(from - 1, duration: const Duration(milliseconds: 300), curve: Curves.easeOutCubic);
    _toCtl.animateToItem(to - 1, duration: const Duration(milliseconds: 300), curve: Curves.easeOutCubic);
  }

  @override
  Widget build(BuildContext context) {
    final n = widget.surah.ayahCount;
    final theme = Theme.of(context);
    final wc = context.wc;
    return SafeArea(
      child: Padding(
        padding: const EdgeInsets.fromLTRB(24, 0, 24, 20),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Text(
              'How do you want to recite?',
              style: theme.textTheme.titleLarge?.copyWith(fontWeight: FontWeight.w700),
            ),
            const SizedBox(height: 14),
            SegmentedButton<bool>(
              showSelectedIcon: false,
              segments: const [
                ButtonSegment(value: false, label: Text('Free recitation'), icon: Icon(Icons.travel_explore_rounded)),
                ButtonSegment(value: true, label: Text('Memorize a range'), icon: Icon(Icons.bookmark_added_outlined)),
              ],
              selected: {_memorize},
              onSelectionChanged: (s) => setState(() => _memorize = s.first),
            ),
            const SizedBox(height: 10),
            AnimatedCrossFade(
              duration: context.motion(const Duration(milliseconds: 250)),
              crossFadeState: _memorize ? CrossFadeState.showSecond : CrossFadeState.showFirst,
              firstChild: Padding(
                padding: const EdgeInsets.symmetric(vertical: 18),
                child: Text(
                  'Recite from anywhere. Waiya finds where you are in the Quran and follows you.',
                  style: theme.textTheme.bodyMedium?.copyWith(
                    color: theme.colorScheme.onSurface.withValues(alpha: 0.7),
                  ),
                ),
              ),
              secondChild: Column(
                children: [
                  const SizedBox(height: 8),
                  SizedBox(
                    height: 150,
                    child: Row(
                      children: [
                        Expanded(
                          child: _wheel(
                            'From ayah',
                            _fromCtl,
                            n,
                            (v) => setState(() {
                              _from = v;
                              if (_to < v) {
                                _to = v;
                                _toCtl.animateToItem(
                                  v - 1,
                                  duration: const Duration(milliseconds: 200),
                                  curve: Curves.easeOut,
                                );
                              }
                            }),
                          ),
                        ),
                        Container(width: 1, margin: const EdgeInsets.symmetric(vertical: 24), color: wc.frame),
                        Expanded(
                          child: _wheel(
                            'To ayah',
                            _toCtl,
                            n,
                            (v) => setState(() {
                              _to = v;
                              if (_from > v) {
                                _from = v;
                                _fromCtl.animateToItem(
                                  v - 1,
                                  duration: const Duration(milliseconds: 200),
                                  curve: Curves.easeOut,
                                );
                              }
                            }),
                          ),
                        ),
                      ],
                    ),
                  ),
                  Wrap(
                    spacing: 8,
                    children: [
                      ActionChip(label: const Text('Whole surah'), onPressed: () => _setRange(1, n)),
                      if (n > 5) ActionChip(label: const Text('First 5'), onPressed: () => _setRange(1, 5)),
                      if (n > 10) ActionChip(label: const Text('First 10'), onPressed: () => _setRange(1, 10)),
                    ],
                  ),
                  const SizedBox(height: 4),
                  SwitchListTile(
                    contentPadding: EdgeInsets.zero,
                    title: const Text('Hifz mode'),
                    subtitle: const Text('Hide the words and reveal them as you recite'),
                    value: _hifz,
                    onChanged: (v) => setState(() => _hifz = v),
                  ),
                ],
              ),
            ),
            const SizedBox(height: 8),
            FilledButton(
              style: FilledButton.styleFrom(minimumSize: const Size.fromHeight(52)),
              onPressed: () => Navigator.pop(
                context,
                RangeChoice(_memorize ? Passage(widget.surah.number, _from, _to) : null, _memorize && _hifz),
              ),
              child: Text(_memorize ? 'Use ayahs $_from to $_to' : 'Use free recitation'),
            ),
          ],
        ),
      ),
    );
  }

  Widget _wheel(String label, FixedExtentScrollController ctl, int count, ValueChanged<int> onChanged) {
    final wc = context.wc;
    return Stack(
      alignment: Alignment.center,
      children: [
        IgnorePointer(
          child: Container(
            height: 44,
            margin: const EdgeInsets.symmetric(horizontal: 14),
            decoration: BoxDecoration(
              borderRadius: BorderRadius.circular(12),
              color: wc.gold.withValues(alpha: 0.12),
              border: Border.all(color: wc.gold.withValues(alpha: 0.4)),
            ),
          ),
        ),
        ListWheelScrollView.useDelegate(
          controller: ctl,
          itemExtent: 44,
          perspective: 0.004,
          diameterRatio: 1.8,
          physics: const FixedExtentScrollPhysics(),
          onSelectedItemChanged: (i) => onChanged(i + 1),
          childDelegate: ListWheelChildBuilderDelegate(
            childCount: count,
            builder: (context, i) => Center(
              child: Text(
                '${i + 1}',
                style: TextStyle(fontSize: 22, fontWeight: FontWeight.w600, color: wc.ink),
              ),
            ),
          ),
        ),
        Positioned(
          top: 0,
          child: Text(label, style: TextStyle(fontSize: 11, letterSpacing: 0.6, color: wc.ink.withValues(alpha: 0.55))),
        ),
      ],
    );
  }
}

// ---------------------------------------------------------------------------------------------------------------
// Mistake explanation

String mistakeTitle(MistakeUpdate m) => switch (m.kind) {
  MistakeKind.wrongWord => 'A different word',
  MistakeKind.omittedWord => 'A word was left out',
  MistakeKind.addedWord => 'An extra word',
  MistakeKind.skippedPassage => 'A passage was skipped',
};

String mistakeBody(MistakeUpdate m) {
  final confirmed = m.state == MistakeState.confirmed;
  return switch (m.kind) {
    MistakeKind.wrongWord =>
      'This word sounded like another word. ${confirmed ? 'Waiya is sure.' : 'Say it again to correct it.'}',
    MistakeKind.omittedWord =>
      confirmed
          ? 'You moved on without reciting this word.'
          : 'You may have passed this word. Waiya is waiting a moment in case you go back to it.',
    MistakeKind.addedWord => 'A word was recited here that the text does not have.',
    MistakeKind.skippedPassage => 'You jumped from here over a part of the text. The skipped words are underlined.',
  };
}

void showMistakeSheet(BuildContext context, MistakeUpdate m, String word, {String? pronunciation}) {
  final wc = context.wc;
  final confirmed = m.state == MistakeState.confirmed;
  final color = confirmed ? wc.rose : wc.amber;
  showModalBottomSheet<void>(
    context: context,
    builder: (_) => SafeArea(
      child: Padding(
        padding: const EdgeInsets.fromLTRB(24, 0, 24, 24),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Row(
              children: [
                Container(
                  padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 4),
                  decoration: BoxDecoration(
                    color: color.withValues(alpha: 0.14),
                    borderRadius: BorderRadius.circular(20),
                  ),
                  child: Text(
                    confirmed ? 'Mistake' : 'Word still owed',
                    style: TextStyle(color: color, fontWeight: FontWeight.w700, fontSize: 12),
                  ),
                ),
                const Spacer(),
                Column(
                  children: [
                    Directionality(
                      textDirection: TextDirection.rtl,
                      child: Text(
                        word,
                        style: TextStyle(fontFamily: quranFont, fontSize: 34, color: wc.ink),
                      ),
                    ),
                    if (pronunciation != null)
                      Text(pronunciation, style: TextStyle(fontSize: 15, color: wc.ink.withValues(alpha: 0.7))),
                  ],
                ),
              ],
            ),
            const SizedBox(height: 12),
            Text(mistakeTitle(m), style: Theme.of(context).textTheme.titleLarge?.copyWith(fontWeight: FontWeight.w700)),
            const SizedBox(height: 6),
            Text(mistakeBody(m), style: Theme.of(context).textTheme.bodyLarge),
            const SizedBox(height: 8),
            Text(
              '${m.location.surah}:${m.location.ayah}, word ${m.location.word}',
              style: Theme.of(context).textTheme.bodySmall?.copyWith(color: wc.ink.withValues(alpha: 0.55)),
            ),
          ],
        ),
      ),
    ),
  );
}

// ---------------------------------------------------------------------------------------------------------------
// Session summary

enum SummaryAction { again, continueReading, jump }

class SummaryResult {
  const SummaryResult(this.action, {this.jumpTo});
  final SummaryAction action;
  final WordRef? jumpTo;
}

Future<SummaryResult?> showSummarySheet(
  BuildContext context, {
  required SessionSummary summary,
  required int recitedWords,
  required QuranData quran,
}) {
  return showModalBottomSheet<SummaryResult>(
    context: context,
    isScrollControlled: true,
    builder: (_) => SummarySheet(summary: summary, recitedWords: recitedWords, quran: quran),
  );
}

class SummarySheet extends StatelessWidget {
  const SummarySheet({super.key, required this.summary, required this.recitedWords, required this.quran});

  final SessionSummary summary;
  final int recitedWords;
  final QuranData quran;

  double get accuracy {
    final total = recitedWords + summary.mistakes.length;
    return total == 0 ? 0 : recitedWords / total;
  }

  String get _duration {
    final s = summary.duration.inSeconds;
    return '${s ~/ 60}:${(s % 60).toString().padLeft(2, '0')}';
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final wc = context.wc;
    final mistakes = summary.mistakes;
    return SafeArea(
      child: ConstrainedBox(
        constraints: BoxConstraints(maxHeight: MediaQuery.sizeOf(context).height * 0.82),
        child: Padding(
          padding: const EdgeInsets.fromLTRB(24, 0, 24, 20),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Row(
                children: [
                  TweenAnimationBuilder<double>(
                    tween: Tween(begin: 0, end: accuracy),
                    duration: context.motion(const Duration(milliseconds: 1400)),
                    curve: Curves.easeOutCubic,
                    builder: (context, v, _) => SizedBox(
                      width: 116,
                      height: 116,
                      child: CustomPaint(
                        painter: _RingPainter(v, wc.gold, wc.ink.withValues(alpha: 0.08)),
                        child: Center(
                          child: Column(
                            mainAxisSize: MainAxisSize.min,
                            children: [
                              Text(
                                '${(v * 100).round()}%',
                                style: theme.textTheme.headlineSmall?.copyWith(fontWeight: FontWeight.w800),
                              ),
                              Text(
                                'accuracy',
                                style: theme.textTheme.labelSmall?.copyWith(color: wc.ink.withValues(alpha: 0.6)),
                              ),
                            ],
                          ),
                        ),
                      ),
                    ),
                  ),
                  const SizedBox(width: 22),
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(
                          'Session complete',
                          style: theme.textTheme.titleLarge?.copyWith(fontWeight: FontWeight.w700),
                        ),
                        const SizedBox(height: 10),
                        _stat(context, Icons.check_circle_outline_rounded, '$recitedWords words recited', wc.teal),
                        _stat(
                          context,
                          Icons.error_outline_rounded,
                          '${mistakes.length} ${mistakes.length == 1 ? 'mistake' : 'mistakes'}',
                          mistakes.isEmpty ? wc.teal : wc.rose,
                        ),
                        _stat(context, Icons.timer_outlined, _duration, wc.gold),
                      ],
                    ),
                  ),
                ],
              ),
              if (mistakes.isNotEmpty) ...[
                const SizedBox(height: 18),
                Text('Mistakes', style: theme.textTheme.titleSmall?.copyWith(color: wc.ink.withValues(alpha: 0.6))),
                const SizedBox(height: 4),
                Flexible(
                  child: ListView(
                    shrinkWrap: true,
                    children: [
                      for (final m in mistakes)
                        ListTile(
                          contentPadding: EdgeInsets.zero,
                          dense: true,
                          onTap: () => Navigator.pop(context, SummaryResult(SummaryAction.jump, jumpTo: m.location)),
                          leading: CircleAvatar(
                            radius: 16,
                            backgroundColor: wc.rose.withValues(alpha: 0.12),
                            child: Icon(Icons.priority_high_rounded, size: 18, color: wc.rose),
                          ),
                          title: Text(mistakeTitle(m)),
                          subtitle: Text(
                            '${quran.surah(m.location.surah).transliteration} ${m.location.surah}:${m.location.ayah}',
                          ),
                          trailing: Directionality(
                            textDirection: TextDirection.rtl,
                            child: Text(
                              quran.word(m.location),
                              style: TextStyle(fontFamily: quranFont, fontSize: 24, color: wc.ink),
                            ),
                          ),
                        ),
                    ],
                  ),
                ),
              ] else ...[
                const SizedBox(height: 14),
                Text(
                  recitedWords == 0
                      ? 'No recitation was heard. Check the microphone and recite a little louder.'
                      : 'No mistakes. Well done.',
                  style: theme.textTheme.bodyLarge?.copyWith(color: recitedWords == 0 ? theme.hintColor : wc.teal),
                ),
              ],
              const SizedBox(height: 16),
              Row(
                children: [
                  Expanded(
                    child: OutlinedButton(
                      style: OutlinedButton.styleFrom(minimumSize: const Size.fromHeight(50)),
                      onPressed: () => Navigator.pop(context, const SummaryResult(SummaryAction.again)),
                      child: const Text('Recite again'),
                    ),
                  ),
                  const SizedBox(width: 12),
                  Expanded(
                    child: FilledButton(
                      style: FilledButton.styleFrom(minimumSize: const Size.fromHeight(50)),
                      onPressed: () => Navigator.pop(context, const SummaryResult(SummaryAction.continueReading)),
                      child: const Text('Continue'),
                    ),
                  ),
                ],
              ),
            ],
          ),
        ),
      ),
    );
  }

  Widget _stat(BuildContext context, IconData icon, String text, Color color) => Padding(
    padding: const EdgeInsets.symmetric(vertical: 3),
    child: Row(
      children: [
        Icon(icon, size: 18, color: color),
        const SizedBox(width: 8),
        Expanded(child: Text(text, style: Theme.of(context).textTheme.bodyMedium)),
      ],
    ),
  );
}

class _RingPainter extends CustomPainter {
  _RingPainter(this.value, this.color, this.track);
  final double value;
  final Color color;
  final Color track;

  @override
  void paint(Canvas canvas, Size size) {
    final r = (Offset.zero & size).deflate(7);
    canvas.drawArc(
      r,
      0,
      math.pi * 2,
      false,
      Paint()
        ..color = track
        ..style = PaintingStyle.stroke
        ..strokeWidth = 10,
    );
    canvas.drawArc(
      r,
      -math.pi / 2,
      math.pi * 2 * value,
      false,
      Paint()
        ..shader = SweepGradient(
          colors: [Brand.goldDark, Brand.goldLight, color],
          transform: const GradientRotation(-math.pi / 2),
        ).createShader(r)
        ..style = PaintingStyle.stroke
        ..strokeCap = StrokeCap.round
        ..strokeWidth = 10,
    );
  }

  @override
  bool shouldRepaint(_RingPainter old) => old.value != value || old.color != color;
}
