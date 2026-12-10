import 'dart:math';
import 'dart:async';

import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';
import 'package:waiya/data/quran.dart';
import 'package:waiya/engine/recitation.dart';
import 'package:waiya/reader/recite_bar.dart';
import 'package:waiya/reader/reader_controller.dart';
import 'package:waiya/reader/sheets.dart';
import 'package:waiya/reader/word_view.dart';
import 'package:waiya/state/app_state.dart';
import 'package:waiya/theme/theme.dart';
import 'package:waiya/ui/settings_page.dart';
import 'package:waiya/widgets/ornaments.dart';

/// The surah as Quran text, with live following when the reciter recites.
class ReaderScreen extends StatefulWidget {
  const ReaderScreen({
    super.key,
    required this.surah,
    this.initialAyah,
    this.heroTag,
    this.startReciting = false,
    this.demo,
  });

  final int surah;
  final int? initialAyah;

  /// The surah tile's hero tag, when opened from the list.
  final Object? heroTag;

  /// Begin free recitation as soon as the screen opens (the Home "Recite" button).
  final bool startReciting;

  /// Play this recorded recitation through the engine as soon as the screen opens (the Home demo card).
  final DemoRecitation? demo;

  @override
  State<ReaderScreen> createState() => _ReaderScreenState();
}

class _ReaderScreenState extends State<ReaderScreen> {
  ReaderController? _ctl;
  final _scroll = ScrollController();
  final _chunkKeys = <int, GlobalKey>{};
  final _chunkHeights = <int, double>{};
  GlobalKey? _anchorKey;
  int? _anchorAyah;
  DateTime _pausedUntil = DateTime.fromMillisecondsSinceEpoch(0);
  final _following = ValueNotifier<bool>(true);
  Timer? _resumeTimer;
  late final int _openedSurah = widget.surah;

  ReaderController get ctl => _ctl!;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (_ctl != null) return;
    final scope = AppScope.of(context);
    _ctl = ReaderController(
      quran: scope.quran,
      engine: scope.engine,
      surah: widget.surah,
      onPlace: (w) => scope.settings.remember(w.surah, w.ayah),
    );
    ctl.setHifz(scope.settings.hifzDefault);
    ctl.revealHandler = (c) => _reveal(c as BuildContext);
    ctl.onCurrentChanged = _currentChanged;
    ctl.addListener(_structure);
    _shownSurah = widget.surah;
    final target = widget.initialAyah;
    if (target != null && target > 1) ctl.scrollToAyah = target;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      scope.settings.remember(widget.surah, widget.initialAyah ?? 1);
      _consumeScroll(animate: false);
      if (widget.startReciting) _toggleSession();
      if (widget.demo case final demo?) _startDemo(demo);
    });
  }

  @override
  void dispose() {
    _resumeTimer?.cancel();
    _ctl?.removeListener(_structure);
    _ctl?.dispose();
    _scroll.dispose();
    _following.dispose();
    super.dispose();
  }

  int? _shownSurah;

  void _structure() {
    if (!mounted) return;
    if (_shownSurah != null && _shownSurah != ctl.surah && _scroll.hasClients) {
      _scroll.jumpTo(0);
      _chunkHeights.clear();
    }
    _shownSurah = ctl.surah;
    setState(() {});
    WidgetsBinding.instance.addPostFrameCallback((_) => _consumeScroll(animate: true));
  }

  // --- scrolling ---

  GlobalKey _chunkKey(int i) => _chunkKeys.putIfAbsent(i, GlobalKey.new);

  double _estimateOffset(int chunk) {
    final known = _chunkHeights.values;
    final avg = known.isEmpty ? 430.0 : known.reduce((a, b) => a + b) / known.length;
    var y = 300.0;
    for (var i = 0; i < chunk; i++) {
      y += _chunkHeights[i] ?? avg;
    }
    return y;
  }

  void _consumeScroll({required bool animate}) {
    final ayah = ctl.scrollToAyah;
    if (ayah == null || !mounted) return;
    ctl.scrollToAyah = null;
    _scrollToAyah(ayah, animate: animate);
  }

  Future<void> _scrollToAyah(int ayah, {required bool animate}) async {
    if (!_scroll.hasClients) return;
    final chunk = ctl.layout.chunkOfAyah(ayah);
    if (chunk < 0) return;
    setState(() {
      _anchorAyah = ayah;
      _anchorKey = GlobalKey();
    });
    _pausedUntil = DateTime.fromMillisecondsSinceEpoch(0);
    final duration = animate && !context.reduceMotion ? const Duration(milliseconds: 450) : Duration.zero;
    for (var attempt = 0; attempt < 5 && mounted; attempt++) {
      await WidgetsBinding.instance.endOfFrame;
      final c = _anchorKey?.currentContext;
      if (c != null && c.mounted) {
        await Scrollable.ensureVisible(c, alignment: 0.22, duration: duration, curve: Curves.easeInOutCubic);
        return;
      }
      final target = _estimateOffset(chunk).clamp(0.0, _scroll.position.maxScrollExtent);
      _scroll.jumpTo(target);
    }
  }

  /// Counts the word widgets' requests to be brought into sight, so [_currentChanged] can tell whether one came.
  int _reveals = 0;

  /// The reciter's place moved. A built word asks to be revealed itself, in a post-frame callback registered before this
  /// one; when none asked, the word isn't built (far below or above), so scroll to its ayah instead.
  void _currentChanged(WordRef word) {
    final before = _reveals;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted || _reveals != before || ctl.currentWord != word) return;
      if (DateTime.now().isBefore(_pausedUntil)) {
        _following.value = false;
        return;
      }
      _scrollToAyah(word.ayah, animate: true);
    });
    WidgetsBinding.instance.scheduleFrame();
  }

  void _reveal(BuildContext c) {
    _reveals++;
    if (!mounted || !_scroll.hasClients) return;
    if (DateTime.now().isBefore(_pausedUntil)) {
      _following.value = false;
      return;
    }
    final ro = c.findRenderObject();
    if (ro == null || !ro.attached) return;
    final viewport = RenderAbstractViewport.maybeOf(ro);
    if (viewport == null) return;
    final pos = _scroll.position;
    final target = viewport.getOffsetToReveal(ro, 0.36).offset.clamp(pos.minScrollExtent, pos.maxScrollExtent);
    if ((target - pos.pixels).abs() < pos.viewportDimension * 0.2) return;
    pos.animateTo(target, duration: c.motion(const Duration(milliseconds: 650)), curve: Curves.easeInOutCubic);
  }

  bool _onScroll(ScrollNotification n) {
    if (n is ScrollStartNotification && n.dragDetails != null && ctl.sessionActive) {
      _pausedUntil = DateTime.now().add(const Duration(seconds: 5));
      _resumeTimer?.cancel();
      _resumeTimer = Timer(const Duration(seconds: 5), () {
        // Following resumes by itself on the next word, quietly.
        _following.value = true;
      });
    }
    return false;
  }

  void _followAgain() {
    _pausedUntil = DateTime.fromMillisecondsSinceEpoch(0);
    _following.value = true;
    final w = ctl.currentWord;
    if (w != null) ctl.scrollToAyah = w.ayah;
    _consumeScroll(animate: true);
  }

  // --- actions ---

  Future<void> _toggleSession() async {
    if (ctl.phase.value == ReaderPhase.listening) {
      await _stop();
      return;
    }
    if (ctl.phase.value != ReaderPhase.idle) return;
    if (ctl.hifz && ctl.passage == null) {
      final ok = await _pickRange(memorize: true);
      if (!ok) return;
    }
    await _start();
  }

  Future<void> _start() async {
    try {
      final focus = _focusWord();
      await ctl.start(focus: focus);
      _following.value = true;
      _pausedUntil = DateTime.fromMillisecondsSinceEpoch(0);
    } on MicrophoneDenied {
      if (!mounted) return;
      ScaffoldMessenger.of(context)
          .showSnackBar(const SnackBar(content: Text('Waiya needs the microphone to listen. Allow it in Settings.')));
    }
  }

  /// Plays the demo recitation through the engine; when it has played to the end, stops and shows the summary.
  Future<void> _startDemo(DemoRecitation demo) async {
    ctl.setHifz(false);
    try {
      await ctl.start(demo: demo);
    } catch (e) {
      if (!mounted) return;
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(content: Text('The sample recitation could not be loaded. Check the internet connection. ($e)')),
      );
      return;
    }
    await ctl.demoFinished;
    // A moment for the engine to confirm what it heard last, as a reciter would pause before stopping.
    await Future<void>.delayed(const Duration(milliseconds: 1500));
    if (mounted && ctl.sessionActive) await _stop();
  }

  WordRef _focusWord() {
    final last = AppScope.of(context).settings.last.value;
    final ayah = last != null && last.surah == ctl.surah ? last.ayah : 1;
    return WordRef(ctl.surah, ayah, 1);
  }

  Future<void> _stop() async {
    final summary = await ctl.stop();
    if (summary == null || !mounted) return;
    final res = await showSummarySheet(context, summary: summary, recitedWords: ctl.recitedCount, quran: ctl.quran);
    if (!mounted) return;
    switch (res?.action) {
      case SummaryAction.again:
        await _start();
      case SummaryAction.jump:
        final w = res!.jumpTo!;
        ctl.showSurah(w.surah, focusAyah: w.ayah);
      case SummaryAction.continueReading || null:
        break;
    }
  }

  Future<bool> _pickRange({bool memorize = false}) async {
    final choice = await showRangeSheet(
      context,
      surah: ctl.quran.surah(ctl.surah),
      current:
          ctl.passage ?? (memorize ? Passage(ctl.surah, 1, ctl.quran.surah(ctl.surah).ayahCount.clamp(1, 7)) : null),
      hifz: ctl.hifz || memorize,
    );
    if (choice == null) return false;
    ctl.setPassage(choice.passage);
    ctl.setHifz(choice.hifz);
    if (choice.passage != null) ctl.scrollToAyah = choice.passage!.fromAyah;
    _consumeScroll(animate: true);
    return choice.passage != null || !memorize;
  }

  Future<void> _toggleHifz() async {
    if (ctl.hifz) {
      ctl.setHifz(false);
    } else if (ctl.passage == null) {
      await _pickRange(memorize: true);
    } else {
      ctl.setHifz(true);
    }
  }

  void _onWordTap(int idx) {
    final m = ctl.mistakeAt(idx);
    if (m == null) return;
    showMistakeSheet(context, m, ctl.quran.word(ctl.layout.ref(idx)));
  }

  void _onMarkerTap(int ayah) {
    if (ctl.sessionActive) return;
    showModalBottomSheet<void>(
      context: context,
      builder: (sheet) => SafeArea(
        child: Padding(
          padding: const EdgeInsets.only(bottom: 12),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              Padding(
                padding: const EdgeInsets.only(bottom: 4),
                child: Text(
                  'Ayah $ayah',
                  style: Theme.of(context).textTheme.titleMedium?.copyWith(fontWeight: FontWeight.w700),
                ),
              ),
              ListTile(
                leading: const Icon(Icons.bookmark_added_outlined),
                title: const Text('Memorize this ayah'),
                onTap: () {
                  Navigator.pop(sheet);
                  ctl.setPassage(Passage(ctl.surah, ayah, ayah));
                },
              ),
              ListTile(
                leading: const Icon(Icons.keyboard_double_arrow_down_rounded),
                title: const Text('Memorize from here to the end'),
                onTap: () {
                  Navigator.pop(sheet);
                  ctl.setPassage(Passage(ctl.surah, ayah, ctl.layout.ayahCount));
                },
              ),
              if (ctl.passage != null)
                ListTile(
                  leading: const Icon(Icons.close_rounded),
                  title: const Text('Clear the range'),
                  onTap: () {
                    Navigator.pop(sheet);
                    ctl.setPassage(null);
                  },
                ),
            ],
          ),
        ),
      ),
    );
  }

  // --- build ---

  @override
  Widget build(BuildContext context) {
    final wc = context.wc;
    final scope = AppScope.of(context);
    final surah = ctl.quran.surah(ctl.surah);
    final dark = Theme.of(context).brightness == Brightness.dark;
    return AnnotatedRegion<SystemUiOverlayStyle>(
      value: dark ? SystemUiOverlayStyle.light : SystemUiOverlayStyle.dark,
      child: Scaffold(
        backgroundColor: wc.paperEdge,
        body: Stack(
          children: [
            Positioned.fill(
              child: DecoratedBox(
                decoration: BoxDecoration(
                  gradient: RadialGradient(
                    center: const Alignment(0, -0.4),
                    radius: 1.3,
                    colors: [wc.paper, Color.lerp(wc.paper, wc.paperEdge, 0.8)!],
                  ),
                ),
              ),
            ),
            SafeArea(
              bottom: false,
              child: Column(
                children: [
                  _topBar(context, surah),
                  Padding(
                    padding: const EdgeInsets.only(bottom: 6),
                    child: TrackerChip(controller: ctl, onResume: _restartFromHere),
                  ),
                  if (widget.demo case final demo?) _DemoNote(demo: demo),
                  Expanded(
                    child: Padding(
                      padding: const EdgeInsets.fromLTRB(10, 0, 10, 0),
                      child: DecoratedBox(
                        decoration: BoxDecoration(
                          borderRadius: const BorderRadius.vertical(top: Radius.circular(22)),
                          border: Border.all(color: wc.frame.withValues(alpha: 0.7), width: 1),
                          color: wc.paper.withValues(alpha: 0.55),
                        ),
                        child: ClipRRect(
                          borderRadius: const BorderRadius.vertical(top: Radius.circular(21)),
                          child: NotificationListener<ScrollNotification>(
                            onNotification: _onScroll,
                            child: ListenableBuilder(
                              listenable: scope.settings,
                              builder: (context, _) => _page(context, surah, scope.settings.textSize),
                            ),
                          ),
                        ),
                      ),
                    ),
                  ),
                ],
              ),
            ),
            Positioned(left: 0, right: 0, bottom: 0, child: _bottomBar(context)),
          ],
        ),
      ),
    );
  }

  Future<void> _restartFromHere() async {
    await ctl.stop();
    if (!mounted) return;
    await _start();
  }

  Widget _topBar(BuildContext context, Surah surah) {
    final wc = context.wc;
    return Padding(
      padding: const EdgeInsets.fromLTRB(4, 4, 4, 6),
      child: Row(
        children: [
          IconButton(
            icon: const Icon(Icons.arrow_back_ios_new_rounded, size: 20),
            tooltip: 'Back',
            onPressed: () => Navigator.maybePop(context),
          ),
          Expanded(
            child: Column(
              children: [
                Text(
                  surah.transliteration,
                  style: Theme.of(context).textTheme.titleMedium?.copyWith(fontWeight: FontWeight.w700),
                ),
                Text(
                  '${surah.english} · ${surah.ayahCount} ayahs',
                  style: Theme.of(context).textTheme.bodySmall?.copyWith(color: wc.ink.withValues(alpha: 0.6)),
                ),
              ],
            ),
          ),
          IconButton(
            icon: const Icon(Icons.text_fields_rounded),
            tooltip: 'Text size',
            onPressed: () => Navigator.push(context, MaterialPageRoute<void>(builder: (_) => const SettingsPage())),
          ),
        ],
      ),
    );
  }

  Widget _page(BuildContext context, Surah surah, double fontSize) {
    final layout = ctl.layout;
    final wc = context.wc;
    final hero = widget.heroTag != null && surah.number == _openedSurah;
    Widget banner = _SurahBanner(surah: surah);
    if (hero) {
      banner = Hero(
        tag: widget.heroTag!,
        flightShuttleBuilder: (context, anim, dir, from, to) => AnimatedBuilder(
          animation: anim,
          builder: (context, _) => CustomPaint(painter: SurahBannerPainter()),
        ),
        child: banner,
      );
    }
    return CustomScrollView(
      controller: _scroll,
      physics: const BouncingScrollPhysics(parent: AlwaysScrollableScrollPhysics()),
      slivers: [
        SliverToBoxAdapter(
          child: Padding(
            padding: const EdgeInsets.fromLTRB(14, 16, 14, 4),
            child: Column(
              children: [
                banner,
                const SizedBox(height: 10),
                Text(
                  '${surah.placeLabel} · ${surah.ayahCount} ayahs',
                  style: TextStyle(fontSize: 12, letterSpacing: 0.8, color: wc.ink.withValues(alpha: 0.5)),
                ),
                if (surah.hasSeparateBasmala) ...[
                  const SizedBox(height: 18),
                  Directionality(
                    textDirection: TextDirection.rtl,
                    child: Text(
                      ctl.quran.ayahWords(1, 1).join(' '),
                      textAlign: TextAlign.center,
                      style: quranStyle(fontSize * 1.05, wc.ink).copyWith(height: 1.6),
                    ),
                  ),
                ],
                const SizedBox(height: 8),
                const OrnamentRule(),
                const SizedBox(height: 8),
              ],
            ),
          ),
        ),
        SliverPadding(
          padding: const EdgeInsets.fromLTRB(14, 0, 14, 0),
          sliver: SliverList.builder(
            itemCount: layout.chunks.length,
            findChildIndexCallback: null,
            itemBuilder: (context, i) {
              final chunk = layout.chunks[i];
              final key = _chunkKey(i);
              WidgetsBinding.instance.addPostFrameCallback((_) {
                final h = key.currentContext?.size?.height;
                if (h != null) _chunkHeights[i] = h;
              });
              return Padding(
                key: key,
                padding: const EdgeInsets.only(bottom: 6),
                child: ChunkView(
                  controller: ctl,
                  chunk: chunk,
                  fontSize: fontSize,
                  anchorAyah: _anchorAyah != null && _anchorAyah! >= chunk.fromAyah && _anchorAyah! <= chunk.toAyah
                      ? _anchorAyah
                      : null,
                  anchorKey: _anchorKey,
                  onWordTap: _onWordTap,
                  onMarkerTap: _onMarkerTap,
                ),
              );
            },
          ),
        ),
        // Room below the last ayah, so that it too can scroll up to the reading line (36% down, where _reveal puts the
        // current word) instead of staying under the recite button.
        SliverLayoutBuilder(
          builder: (context, constraints) => SliverToBoxAdapter(
            child: SizedBox(height: max(210.0, constraints.viewportMainAxisExtent * 0.6)),
          ),
        ),
      ],
    );
  }

  Widget _bottomBar(BuildContext context) {
    final wc = context.wc;
    return IgnorePointer(
      ignoring: false,
      child: DecoratedBox(
        decoration: BoxDecoration(
          gradient: LinearGradient(
            begin: Alignment.topCenter,
            end: Alignment.bottomCenter,
            colors: [wc.paper.withValues(alpha: 0), wc.paper.withValues(alpha: 0.92), wc.paper],
            stops: const [0, 0.45, 1],
          ),
        ),
        child: SafeArea(
          top: false,
          child: Padding(
            padding: const EdgeInsets.fromLTRB(20, 34, 20, 4),
            child: Stack(
              alignment: Alignment.bottomCenter,
              children: [
                Row(
                  mainAxisAlignment: MainAxisAlignment.spaceBetween,
                  crossAxisAlignment: CrossAxisAlignment.end,
                  children: [
                    ValueListenableBuilder<ReaderPhase>(
                      valueListenable: ctl.phase,
                      builder: (context, phase, _) => ListenableBuilder(
                        listenable: ctl,
                        builder: (context, _) => _SideButton(
                          icon: ctl.passage == null ? Icons.travel_explore_rounded : Icons.bookmark_added_rounded,
                          label: ctl.passage == null ? 'Free' : 'Ayahs ${ctl.passage!.fromAyah}–${ctl.passage!.toAyah}',
                          active: ctl.passage != null,
                          onTap: phase == ReaderPhase.idle ? _pickRange : null,
                        ),
                      ),
                    ),
                    ListenableBuilder(
                      listenable: ctl,
                      builder: (context, _) => _SideButton(
                        key: const Key('hifz-toggle'),
                        icon: ctl.hifz ? Icons.visibility_off_rounded : Icons.visibility_rounded,
                        label: 'Hifz',
                        active: ctl.hifz,
                        onTap: _toggleHifz,
                      ),
                    ),
                  ],
                ),
                MicButton(controller: ctl, onPressed: _toggleSession),
                Positioned(
                  bottom: 100,
                  child: ValueListenableBuilder<bool>(
                    valueListenable: _following,
                    builder: (context, following, _) => AnimatedSwitcher(
                      duration: context.motion(const Duration(milliseconds: 250)),
                      child: following || !ctl.sessionActive
                          ? const SizedBox.shrink()
                          : ActionChip(
                              avatar: const Icon(Icons.my_location_rounded, size: 16),
                              label: const Text('Follow'),
                              onPressed: _followAgain,
                            ),
                    ),
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

class _SideButton extends StatelessWidget {
  const _SideButton({super.key, required this.icon, required this.label, required this.active, required this.onTap});

  final IconData icon;
  final String label;
  final bool active;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final wc = context.wc;
    final color = onTap == null ? wc.ink.withValues(alpha: 0.3) : (active ? wc.gold : wc.ink.withValues(alpha: 0.75));
    return GestureDetector(
      onTap: onTap,
      behavior: HitTestBehavior.opaque,
      child: SizedBox(
        width: 84,
        child: Padding(
          padding: const EdgeInsets.only(bottom: 14),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              AnimatedContainer(
                duration: context.motion(const Duration(milliseconds: 250)),
                width: 48,
                height: 48,
                decoration: BoxDecoration(
                  shape: BoxShape.circle,
                  color: active ? wc.gold.withValues(alpha: 0.16) : wc.ink.withValues(alpha: 0.06),
                  border: Border.all(color: active ? wc.gold.withValues(alpha: 0.6) : Colors.transparent),
                ),
                child: Icon(icon, color: color, size: 22),
              ),
              const SizedBox(height: 4),
              Text(
                label,
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: TextStyle(fontSize: 11, fontWeight: FontWeight.w600, color: color),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

/// The ornamental surah header: the banner with the Arabic name.
class _SurahBanner extends StatelessWidget {
  const _SurahBanner({required this.surah});
  final Surah surah;

  @override
  Widget build(BuildContext context) {
    return SizedBox(
      height: 92,
      width: double.infinity,
      child: CustomPaint(
        painter: SurahBannerPainter(),
        child: Center(
          child: Directionality(
            textDirection: TextDirection.rtl,
            child: ShaderMask(
              shaderCallback: (r) => Brand.goldGradient.createShader(r),
              blendMode: BlendMode.srcIn,
              child: Text(
                'سُورَةُ ${surah.arabic}',
                style: const TextStyle(fontFamily: quranFont, fontSize: 34, height: 1.3, color: Colors.white),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// What the demo plays, above the page.
class _DemoNote extends StatelessWidget {
  const _DemoNote({required this.demo});

  final DemoRecitation demo;

  @override
  Widget build(BuildContext context) {
    final wc = context.wc;
    final text = Theme.of(context).textTheme;
    return Padding(
      padding: const EdgeInsets.fromLTRB(24, 0, 24, 8),
      child: Text.rich(
        TextSpan(children: [
          TextSpan(text: 'Sample recitation · ${demo.reciter}\n', style: text.labelMedium?.copyWith(color: wc.gold)),
          TextSpan(text: '${demo.note}. Watch Waiya follow and catch it.', style: text.bodySmall?.copyWith(color: wc.inkMuted)),
        ]),
        textAlign: TextAlign.center,
      ),
    );
  }
}
