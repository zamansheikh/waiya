import 'dart:async';

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';
import 'package:waiya/data/quran.dart';
import 'package:waiya/engine/recitation.dart';
import 'package:waiya/reader/reader_screen.dart';
import 'package:waiya/state/app_state.dart';
import 'package:waiya/theme/theme.dart';
import 'package:waiya/ui/settings_page.dart';
import 'package:waiya/widgets/ornaments.dart';

/// Fades and lifts its child in, one after another by [index] (only the first screenful is staggered).
class StaggerIn extends StatefulWidget {
  const StaggerIn({super.key, required this.index, required this.child});
  final int index;
  final Widget child;

  @override
  State<StaggerIn> createState() => _StaggerInState();
}

class _StaggerInState extends State<StaggerIn> with SingleTickerProviderStateMixin {
  late final AnimationController _c = AnimationController(vsync: this, duration: const Duration(milliseconds: 520));
  Timer? _t;
  bool _started = false;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (_started) return;
    _started = true;
    if (context.reduceMotion) {
      _c.value = 1;
      return;
    }
    final delay = widget.index < 12 ? widget.index * 55 : 0;
    _t = Timer(Duration(milliseconds: delay), () {
      if (mounted) _c.forward();
    });
  }

  @override
  void dispose() {
    _t?.cancel();
    _c.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final curve = CurvedAnimation(parent: _c, curve: Curves.easeOutCubic);
    return FadeTransition(
      opacity: curve,
      child: SlideTransition(
        position: Tween(begin: const Offset(0, 0.18), end: Offset.zero).animate(curve),
        child: widget.child,
      ),
    );
  }
}

class HomePage extends StatefulWidget {
  const HomePage({super.key});

  @override
  State<HomePage> createState() => _HomePageState();
}

class _HomePageState extends State<HomePage> {
  final _search = TextEditingController();
  int _tab = 0;
  String _query = '';

  @override
  void dispose() {
    _search.dispose();
    super.dispose();
  }

  void _open(int surah, {int? ayah, bool recite = false, Object? hero, DemoRecitation? demo}) {
    Navigator.push(
      context,
      PageRouteBuilder<void>(
        transitionDuration: context.motion(const Duration(milliseconds: 520)),
        reverseTransitionDuration: context.motion(const Duration(milliseconds: 380)),
        pageBuilder: (_, _, _) =>
            ReaderScreen(surah: surah, initialAyah: ayah, heroTag: hero, startReciting: recite, demo: demo),
        transitionsBuilder: (_, anim, _, child) => FadeTransition(
          opacity: CurvedAnimation(parent: anim, curve: Curves.easeOut),
          child: child,
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final scope = AppScope.of(context);
    final quran = scope.quran;
    final wc = context.wc;
    final theme = Theme.of(context);
    final results = searchSurahs(quran.surahs, _query);
    return AnnotatedRegion<SystemUiOverlayStyle>(
      value: SystemUiOverlayStyle.light,
      child: Scaffold(
        body: CustomScrollView(
          slivers: [
            SliverToBoxAdapter(
              child: _Header(
                onSettings: () =>
                    Navigator.push(context, MaterialPageRoute<void>(builder: (_) => const SettingsPage())),
                card: ValueListenableBuilder<LastPosition?>(
                  valueListenable: scope.settings.last,
                  builder: (context, last, _) {
                    final s = quran.surah(last?.surah ?? 1);
                    return _ContinueCard(
                      surah: s,
                      ayah: last?.ayah,
                      onTap: () => _open(s.number, ayah: last?.ayah),
                    );
                  },
                ),
              ),
            ),
            SliverToBoxAdapter(
              child: Padding(
                padding: const EdgeInsets.fromLTRB(20, 16, 20, 10),
                child: _ReciteButton(
                  onTap: () =>
                      _open(scope.settings.last.value?.surah ?? 1, ayah: scope.settings.last.value?.ayah, recite: true),
                ),
              ),
            ),
            SliverToBoxAdapter(
              child: Padding(
                padding: const EdgeInsets.fromLTRB(20, 0, 20, 18),
                child: _DemoCard(onTap: () => _open(1, demo: DemoRecitation.fatihaSkip)),
              ),
            ),
            SliverToBoxAdapter(
              child: Padding(
                padding: const EdgeInsets.fromLTRB(20, 0, 20, 10),
                child: Column(
                  children: [
                    SegmentedButton<int>(
                      showSelectedIcon: false,
                      segments: const [
                        ButtonSegment(value: 0, label: Text('Surahs'), icon: Icon(Icons.menu_book_rounded)),
                        ButtonSegment(value: 1, label: Text('Juz'), icon: Icon(Icons.grid_view_rounded)),
                      ],
                      selected: {_tab},
                      onSelectionChanged: (v) => setState(() => _tab = v.first),
                    ),
                    const SizedBox(height: 12),
                    if (_tab == 0)
                      TextField(
                        key: const Key('search'),
                        controller: _search,
                        onChanged: (v) => setState(() => _query = v),
                        textInputAction: TextInputAction.search,
                        decoration: InputDecoration(
                          hintText: 'Search name, meaning or number',
                          prefixIcon: const Icon(Icons.search_rounded),
                          suffixIcon: _query.isEmpty
                              ? null
                              : IconButton(
                                  icon: const Icon(Icons.close_rounded),
                                  onPressed: () => setState(() {
                                    _search.clear();
                                    _query = '';
                                  }),
                                ),
                          filled: true,
                          fillColor: theme.colorScheme.onSurface.withValues(alpha: 0.06),
                          contentPadding: const EdgeInsets.symmetric(vertical: 14),
                          border: OutlineInputBorder(
                            borderRadius: BorderRadius.circular(16),
                            borderSide: BorderSide.none,
                          ),
                        ),
                      ),
                  ],
                ),
              ),
            ),
            if (_tab == 0)
              if (results.isEmpty)
                SliverToBoxAdapter(
                  child: Padding(
                    padding: const EdgeInsets.all(40),
                    child: Center(
                      child: Text('No surah matches "$_query"', style: TextStyle(color: wc.ink.withValues(alpha: 0.6))),
                    ),
                  ),
                )
              else
                SliverPadding(
                  padding: const EdgeInsets.fromLTRB(20, 4, 20, 40),
                  sliver: SliverList.builder(
                    itemCount: results.length,
                    itemBuilder: (context, i) {
                      final s = results[i];
                      return StaggerIn(
                        key: ValueKey('${s.number}-$_query'),
                        index: i,
                        child: SurahTile(
                          surah: s,
                          onTap: () => _open(s.number, hero: 'surah-${s.number}'),
                        ),
                      );
                    },
                  ),
                )
            else
              SliverPadding(
                padding: const EdgeInsets.fromLTRB(20, 4, 20, 40),
                sliver: SliverList.builder(
                  itemCount: quran.juz.length,
                  itemBuilder: (context, i) {
                    final j = quran.juz[i];
                    return StaggerIn(
                      index: i,
                      child: _JuzTile(
                        juz: j,
                        surah: quran.surah(j.surah),
                        onTap: () => _open(j.surah, ayah: j.ayah),
                      ),
                    );
                  },
                ),
              ),
          ],
        ),
      ),
    );
  }
}

class _Header extends StatelessWidget {
  const _Header({required this.onSettings, required this.card});
  final VoidCallback onSettings;
  final Widget card;

  @override
  Widget build(BuildContext context) {
    final top = MediaQuery.paddingOf(context).top;
    return Stack(
      children: [
        // The teal backdrop stops short of the bottom so the Continue card straddles its edge.
        Positioned.fill(
          bottom: 52,
          child: Container(
            decoration: const BoxDecoration(
              gradient: Brand.tealGradient,
              borderRadius: BorderRadius.vertical(bottom: Radius.circular(36)),
            ),
            child: ClipRRect(
              borderRadius: const BorderRadius.vertical(bottom: Radius.circular(36)),
              child: Stack(
                children: [
                  Positioned(
                    right: -50,
                    bottom: -30,
                    child: Opacity(
                      opacity: 0.12,
                      child: SizedBox(
                        width: 240,
                        height: 240,
                        child: CustomPaint(
                          painter: StarMedallionPainter(
                            fill: const [Brand.goldLight, Brand.goldDark],
                            line: Brand.goldLight,
                          ),
                        ),
                      ),
                    ),
                  ),
                ],
              ),
            ),
          ),
        ),
        Padding(
          padding: EdgeInsets.fromLTRB(20, top + 12, 8, 0),
          child: Column(
            children: [
              Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Expanded(
                    child: Padding(
                      padding: const EdgeInsets.only(left: 4),
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          ShaderMask(
                            blendMode: BlendMode.srcIn,
                            shaderCallback: (r) => Brand.goldGradient.createShader(r),
                            child: const Text(
                              'السلام عليكم',
                              style: TextStyle(
                                fontFamily: arabicFont,
                                fontSize: 34,
                                fontWeight: FontWeight.w700,
                                color: Colors.white,
                                height: 1.5,
                              ),
                            ),
                          ),
                          Text(
                            'Welcome back to Waiya',
                            style: TextStyle(color: Colors.white.withValues(alpha: 0.78), fontSize: 15),
                          ),
                        ],
                      ),
                    ),
                  ),
                  IconButton(
                    key: const Key('settings'),
                    tooltip: 'Settings',
                    onPressed: onSettings,
                    icon: const Icon(Icons.settings_outlined, color: Colors.white),
                  ),
                ],
              ),
              const SizedBox(height: 22),
              Padding(padding: const EdgeInsets.only(right: 12), child: card),
            ],
          ),
        ),
      ],
    );
  }
}

class _ContinueCard extends StatelessWidget {
  const _ContinueCard({required this.surah, required this.ayah, required this.onTap});
  final Surah surah;
  final int? ayah;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final wc = context.wc;
    final theme = Theme.of(context);
    return Material(
      color: theme.cardTheme.color,
      elevation: 6,
      shadowColor: Colors.black.withValues(alpha: 0.25),
      borderRadius: BorderRadius.circular(24),
      child: InkWell(
        key: const Key('continue'),
        borderRadius: BorderRadius.circular(24),
        onTap: onTap,
        child: Padding(
          padding: const EdgeInsets.all(18),
          child: Row(
            children: [
              StarMedallion(number: '${surah.number}', size: 58),
              const SizedBox(width: 16),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      ayah == null ? 'BEGIN' : 'CONTINUE',
                      style: theme.textTheme.labelSmall?.copyWith(
                        letterSpacing: 1.4,
                        fontWeight: FontWeight.w800,
                        color: wc.gold,
                      ),
                    ),
                    const SizedBox(height: 2),
                    Text(
                      surah.transliteration,
                      style: theme.textTheme.titleLarge?.copyWith(fontWeight: FontWeight.w700),
                    ),
                    Text(
                      ayah == null ? surah.english : 'Ayah $ayah of ${surah.ayahCount}',
                      style: theme.textTheme.bodyMedium?.copyWith(color: wc.ink.withValues(alpha: 0.65)),
                    ),
                  ],
                ),
              ),
              Column(
                crossAxisAlignment: CrossAxisAlignment.end,
                children: [
                  Text(
                    surah.arabic,
                    style: TextStyle(fontFamily: arabicFont, fontSize: 28, fontWeight: FontWeight.w700, color: wc.ink),
                  ),
                  const SizedBox(height: 6),
                  Container(
                    padding: const EdgeInsets.all(6),
                    decoration: BoxDecoration(shape: BoxShape.circle, gradient: Brand.goldGradient),
                    child: const Icon(Icons.arrow_forward_rounded, size: 18, color: Brand.teal900),
                  ),
                ],
              ),
            ],
          ),
        ),
      ),
    );
  }
}

/// Opens the sample recitation: a recording with an ayah left out, played through the engine.
class _DemoCard extends StatelessWidget {
  const _DemoCard({required this.onTap});
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final wc = context.wc;
    return Material(
      color: Colors.transparent,
      borderRadius: BorderRadius.circular(18),
      clipBehavior: Clip.antiAlias,
      child: InkWell(
        key: const Key('demo'),
        onTap: onTap,
        child: Ink(
          decoration: BoxDecoration(
            borderRadius: BorderRadius.circular(18),
            border: Border.all(color: wc.gold.withValues(alpha: 0.55)),
          ),
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 18, vertical: 12),
            child: Row(
              children: [
                Icon(Icons.play_circle_outline_rounded, color: wc.gold, size: 30),
                const SizedBox(width: 14),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text('See Waiya catch a mistake',
                          style: TextStyle(fontSize: 15, fontWeight: FontWeight.w700, color: wc.ink)),
                      Text('A sample recitation with an ayah left out',
                          style: TextStyle(fontSize: 12.5, color: wc.inkMuted)),
                    ],
                  ),
                ),
                Icon(Icons.chevron_right_rounded, color: wc.inkMuted),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

class _ReciteButton extends StatelessWidget {
  const _ReciteButton({required this.onTap});
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    return Material(
      borderRadius: BorderRadius.circular(22),
      clipBehavior: Clip.antiAlias,
      color: Colors.transparent,
      child: Ink(
        decoration: BoxDecoration(
          gradient: Brand.goldGradient,
          borderRadius: BorderRadius.circular(22),
          boxShadow: [
            BoxShadow(color: Brand.goldDark.withValues(alpha: 0.4), blurRadius: 20, offset: const Offset(0, 8)),
          ],
        ),
        child: InkWell(
          key: const Key('recite'),
          onTap: onTap,
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 20, vertical: 16),
            child: Row(
              children: [
                Container(
                  width: 46,
                  height: 46,
                  decoration: const BoxDecoration(shape: BoxShape.circle, color: Brand.teal900),
                  child: const Icon(Icons.mic_rounded, color: Brand.goldLight, size: 26),
                ),
                const SizedBox(width: 16),
                const Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        'Recite',
                        style: TextStyle(fontSize: 20, fontWeight: FontWeight.w800, color: Brand.teal900),
                      ),
                      Text('Start anywhere. Waiya finds you.', style: TextStyle(fontSize: 13, color: Brand.teal900)),
                    ],
                  ),
                ),
                const Icon(Icons.chevron_right_rounded, color: Brand.teal900),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

class SurahTile extends StatelessWidget {
  const SurahTile({super.key, required this.surah, required this.onTap});
  final Surah surah;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final wc = context.wc;
    final theme = Theme.of(context);
    return Padding(
      padding: const EdgeInsets.only(bottom: 10),
      child: Card(
        margin: EdgeInsets.zero,
        clipBehavior: Clip.antiAlias,
        child: InkWell(
          onTap: onTap,
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 12),
            child: Row(
              children: [
                Hero(
                  tag: 'surah-${surah.number}',
                  flightShuttleBuilder: (context, anim, dir, from, to) => CustomPaint(painter: SurahBannerPainter()),
                  child: StarMedallion(number: '${surah.number}', size: 50),
                ),
                const SizedBox(width: 14),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        surah.transliteration,
                        style: theme.textTheme.titleMedium?.copyWith(fontWeight: FontWeight.w700),
                      ),
                      const SizedBox(height: 2),
                      Text(
                        '${surah.english} · ${surah.ayahCount} ayahs',
                        style: theme.textTheme.bodySmall?.copyWith(color: wc.ink.withValues(alpha: 0.62)),
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                      ),
                      const SizedBox(height: 4),
                      _PlaceChip(surah.place),
                    ],
                  ),
                ),
                const SizedBox(width: 8),
                Text(
                  surah.arabic,
                  style: TextStyle(fontFamily: arabicFont, fontSize: 27, fontWeight: FontWeight.w700, color: wc.ink),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

class _PlaceChip extends StatelessWidget {
  const _PlaceChip(this.place);
  final RevelationPlace place;

  @override
  Widget build(BuildContext context) {
    final wc = context.wc;
    final meccan = place == RevelationPlace.meccan;
    final c = meccan ? wc.gold : wc.teal;
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        Icon(meccan ? Icons.landscape_rounded : Icons.mosque_rounded, size: 12, color: c),
        const SizedBox(width: 4),
        Text(
          meccan ? 'Meccan' : 'Medinan',
          style: TextStyle(fontSize: 11, fontWeight: FontWeight.w700, color: c),
        ),
      ],
    );
  }
}

class _JuzTile extends StatelessWidget {
  const _JuzTile({required this.juz, required this.surah, required this.onTap});
  final JuzStart juz;
  final Surah surah;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final wc = context.wc;
    final theme = Theme.of(context);
    return Padding(
      padding: const EdgeInsets.only(bottom: 10),
      child: Card(
        margin: EdgeInsets.zero,
        clipBehavior: Clip.antiAlias,
        child: InkWell(
          onTap: onTap,
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 12),
            child: Row(
              children: [
                StarMedallion(number: '${juz.juz}', size: 50),
                const SizedBox(width: 14),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text('Juz ${juz.juz}', style: theme.textTheme.titleMedium?.copyWith(fontWeight: FontWeight.w700)),
                      Text(
                        'Starts at ${surah.transliteration} ${juz.surah}:${juz.ayah}',
                        style: theme.textTheme.bodySmall?.copyWith(color: wc.ink.withValues(alpha: 0.62)),
                      ),
                    ],
                  ),
                ),
                Text(
                  'الجزء ${arabicDigits(juz.juz)}',
                  style: TextStyle(fontFamily: arabicFont, fontSize: 22, fontWeight: FontWeight.w700, color: wc.ink),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}
