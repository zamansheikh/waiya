import 'package:flutter/foundation.dart' show kDebugMode;
import 'package:material_ui/material_ui.dart';
import 'package:waiya/data/pronunciation.dart';
import 'package:waiya/data/quran.dart';
import 'package:waiya/engine/ayah_audio.dart';
import 'package:waiya/reader/word_view.dart';
import 'package:waiya/state/app_state.dart';
import 'package:waiya/theme/theme.dart';
import 'package:waiya/ui/about_pages.dart';

/// Builds the phase-0 developer panels (they call the real Rust bridge, so main supplies them).
typedef DeveloperBuilder = Widget Function(BuildContext context);

class DeveloperHook extends InheritedWidget {
  const DeveloperHook({super.key, required this.builder, required super.child});
  final DeveloperBuilder? builder;

  static DeveloperBuilder? of(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<DeveloperHook>()?.builder;

  @override
  bool updateShouldNotify(DeveloperHook old) => old.builder != builder;
}

class SettingsPage extends StatelessWidget {
  const SettingsPage({super.key, this.debugBuild = kDebugMode});

  /// Debug builds always list Developer; release builds only once it is unlocked in About.
  final bool debugBuild;

  @override
  Widget build(BuildContext context) {
    final scope = AppScope.of(context);
    final s = scope.settings;
    final theme = Theme.of(context);
    final dev = DeveloperHook.of(context);
    return Scaffold(
      appBar: AppBar(title: const Text('Settings')),
      body: ListenableBuilder(
        listenable: s,
        builder: (context, _) => ListView(
          padding: const EdgeInsets.fromLTRB(20, 8, 20, 40),
          children: [
            _section(context, 'Appearance'),
            SegmentedButton<ThemeMode>(
              showSelectedIcon: false,
              segments: const [
                ButtonSegment(
                  value: ThemeMode.system,
                  label: Text('System'),
                  icon: Icon(Icons.brightness_auto_rounded),
                ),
                ButtonSegment(value: ThemeMode.light, label: Text('Light'), icon: Icon(Icons.light_mode_rounded)),
                ButtonSegment(value: ThemeMode.dark, label: Text('Dark'), icon: Icon(Icons.dark_mode_rounded)),
              ],
              selected: {s.themeMode},
              onSelectionChanged: (v) => s.setThemeMode(v.first),
            ),
            const SizedBox(height: 24),
            _section(context, 'Quran text size'),
            _TextPreview(size: s.textSize, pronunciation: s.pronunciation),
            Slider(
              min: AppSettings.minTextSize,
              max: AppSettings.maxTextSize,
              divisions: 14,
              value: s.textSize,
              label: s.textSize.round().toString(),
              onChanged: s.setTextSize,
            ),
            const SizedBox(height: 12),
            _section(context, 'Pronunciation'),
            SegmentedButton<Pronunciation>(
              key: const Key('pronunciation'),
              showSelectedIcon: false,
              segments: [for (final p in Pronunciation.values) ButtonSegment(value: p, label: Text(p.label))],
              selected: {s.pronunciation},
              onSelectionChanged: (v) => s.setPronunciation(v.first),
            ),
            _PronunciationKey(s.pronunciation),
            const SizedBox(height: 24),
            _section(context, 'Memorization'),
            SwitchListTile(
              contentPadding: EdgeInsets.zero,
              title: const Text('Hifz mode by default'),
              subtitle: const Text('Hide the words of your range until you recite them'),
              value: s.hifzDefault,
              onChanged: s.setHifzDefault,
            ),
            const SizedBox(height: 12),
            _section(context, 'Reciter'),
            ListTile(
              key: const Key('reciter'),
              contentPadding: EdgeInsets.zero,
              title: Text(_reciterLabel(reciterById(s.reciterId))),
              subtitle: const Text('Plays when you listen to an ayah. Recordings from EveryAyah.com'),
              trailing: const Icon(Icons.chevron_right_rounded),
              onTap: () => _pickReciter(context, s),
            ),
            const SizedBox(height: 12),
            _section(context, 'Listening model'),
            SegmentedButton<ModelTier>(
              showSelectedIcon: false,
              segments: const [
                ButtonSegment(value: ModelTier.lite, label: Text('Lite · 25 MB')),
                ButtonSegment(value: ModelTier.full, label: Text('Full · 68 MB')),
              ],
              selected: {s.modelTier},
              onSelectionChanged: (v) => s.setModelTier(v.first),
            ),
            Padding(
              padding: const EdgeInsets.only(top: 8),
              child: Text(
                'Lite is fast on every phone. Full listens more closely but needs a stronger one. Audio never leaves your phone.',
                style: theme.textTheme.bodySmall?.copyWith(color: theme.colorScheme.onSurface.withValues(alpha: 0.65)),
              ),
            ),
            const SizedBox(height: 24),
            _section(context, 'More'),
            _tile(
              context,
              Icons.favorite_border_rounded,
              'Credits',
              () => Navigator.push(context, MaterialPageRoute<void>(builder: (_) => const CreditsPage())),
            ),
            _tile(
              context,
              Icons.info_outline_rounded,
              'About Waiya',
              () => Navigator.push(context, MaterialPageRoute<void>(builder: (_) => const AboutPage())),
            ),
            if (dev != null && (debugBuild || s.developer))
              _tile(
                context,
                Icons.developer_mode_rounded,
                'Developer',
                () => Navigator.push(context, MaterialPageRoute<void>(builder: (_) => DeveloperPage(builder: dev))),
              ),
          ],
        ),
      ),
    );
  }

  static String _reciterLabel(Reciter r) => r.style == null ? r.name : '${r.name} (${r.style})';

  Future<void> _pickReciter(BuildContext context, AppSettings s) => showModalBottomSheet<void>(
    context: context,
    isScrollControlled: true,
    builder: (sheet) => DraggableScrollableSheet(
      expand: false,
      initialChildSize: 0.6,
      maxChildSize: 0.9,
      builder: (context, scroll) => ListView(
        controller: scroll,
        children: [
          Padding(
            padding: const EdgeInsets.fromLTRB(24, 16, 24, 8),
            child: Text(
              'Reciter',
              style: Theme.of(context).textTheme.titleMedium?.copyWith(fontWeight: FontWeight.w700),
            ),
          ),
          for (final r in reciters)
            ListTile(
              title: Text(r.name),
              subtitle: r.style == null ? null : Text(r.style!),
              trailing: r.id == s.reciterId
                  ? Icon(Icons.check_rounded, color: Theme.of(context).colorScheme.primary)
                  : null,
              onTap: () {
                s.setReciter(r.id);
                Navigator.pop(sheet);
              },
            ),
        ],
      ),
    ),
  );

  Widget _section(BuildContext context, String t) => Padding(
    padding: const EdgeInsets.only(bottom: 10, top: 4),
    child: Text(
      t.toUpperCase(),
      style: Theme.of(context).textTheme.labelMedium
          ?.copyWith(letterSpacing: 1.2, fontWeight: FontWeight.w700, color: context.wc.gold),
    ),
  );

  Widget _tile(BuildContext context, IconData icon, String title, VoidCallback onTap) => ListTile(
    contentPadding: EdgeInsets.zero,
    leading: Icon(icon),
    title: Text(title),
    trailing: const Icon(Icons.chevron_right_rounded),
    onTap: onTap,
  );
}

/// What the chosen pronunciation's letters and marks mean.
class _PronunciationKey extends StatelessWidget {
  const _PronunciationKey(this.script);
  final Pronunciation script;

  static const _english = [
    ('ḥ', 'ح'),
    ('ṣ', 'ص'),
    ('ḍ', 'ض'),
    ('ṭ', 'ط'),
    ('ẓ', 'ظ'),
    ('th', 'ث'),
    ('dh', 'ذ'),
    ('‘', 'ع'),
    ('’', 'ء'),
  ];
  static const _bangla = [
    ('ক্ব', 'ق'),
    ('ত্ব', 'ط'),
    ('দ্ব', 'ض'),
    ('ছ', 'ث'),
    ('য', 'ذ'),
    ('য', 'ز'),
    ('য', 'ظ'),
    ('‘', 'ع'),
    ('’', 'ء'),
  ];

  @override
  Widget build(BuildContext context) {
    final wc = context.wc;
    final theme = Theme.of(context);
    final help = switch (script) {
      Pronunciation.off => 'Shows how each word is said, right under it, in English or Bangla letters.',
      Pronunciation.english =>
        'aa, ee and oo are long. It is written for reading on without a pause: when you stop at a word, drop its last '
            'short vowel. At … wait a moment without taking a breath. A help for reading, not a replacement for a '
            'teacher.',
      Pronunciation.bangla =>
        'শব্দে ‘-’ থাকলে টেনে পড়ুন, যেমন লা-। এটা না থেমে পড়ার উচ্চারণ; কোনো শব্দে থামলে শেষের ছোট স্বরটা বাদ দিন। '
            '… থাকলে শ্বাস না নিয়ে একটু থামুন। পড়তে সাহায্যের জন্য দেওয়া, শিক্ষকের বিকল্প নয়।',
    };
    final letters = switch (script) {
      Pronunciation.off => const <(String, String)>[],
      Pronunciation.english => _english,
      Pronunciation.bangla => _bangla,
    };
    return Padding(
      padding: const EdgeInsets.only(top: 10),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          if (letters.isNotEmpty)
            Padding(
              padding: const EdgeInsets.only(bottom: 10),
              child: Wrap(
                spacing: 8,
                runSpacing: 8,
                children: [
                  for (final (said, arabic) in letters)
                    Container(
                      padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 3),
                      decoration: BoxDecoration(
                        color: wc.paper,
                        borderRadius: BorderRadius.circular(10),
                        border: Border.all(color: wc.frame.withValues(alpha: 0.7)),
                      ),
                      // Two texts, or the Arabic letters would reorder the line around them.
                      child: Row(
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          Text(said, style: theme.textTheme.bodyMedium?.copyWith(fontWeight: FontWeight.w600)),
                          const SizedBox(width: 7),
                          Text(
                            arabic,
                            style: TextStyle(fontFamily: arabicFont, fontSize: 18, height: 1.3, color: wc.gold),
                          ),
                        ],
                      ),
                    ),
                ],
              ),
            ),
          Text(
            help,
            style: theme.textTheme.bodySmall?.copyWith(color: theme.colorScheme.onSurface.withValues(alpha: 0.65)),
          ),
        ],
      ),
    );
  }
}

/// A live preview of the Quran text at the chosen size.
class _TextPreview extends StatelessWidget {
  const _TextPreview({required this.size, required this.pronunciation});
  final double size;
  final Pronunciation pronunciation;

  @override
  Widget build(BuildContext context) => FutureBuilder(
    future: PronunciationText.load(pronunciation),
    initialData: PronunciationText.ready(pronunciation),
    // While another script is being read the old one stays; nothing shows once it is off.
    builder: (context, text) => _page(context, pronunciation == Pronunciation.off ? null : text.data),
  );

  Widget _page(BuildContext context, PronunciationText? said) {
    final wc = context.wc;
    final words = AppScope.of(context).quran.ayahWords(1, 2);
    return Container(
      width: double.infinity,
      padding: const EdgeInsets.symmetric(vertical: 18, horizontal: 14),
      decoration: BoxDecoration(
        color: wc.paper,
        borderRadius: BorderRadius.circular(18),
        border: Border.all(color: wc.frame),
      ),
      child: Directionality(
        textDirection: TextDirection.rtl,
        child: AnimatedSize(
          duration: context.motion(const Duration(milliseconds: 150)),
          alignment: Alignment.topCenter,
          child: said == null
              ? Text(
                  '${words.join(' ')} ۝${arabicDigits(2)}',
                  textAlign: TextAlign.center,
                  style: quranStyle(size, wc.ink).copyWith(height: 1.9),
                )
              : Wrap(
                  alignment: WrapAlignment.center,
                  spacing: size * 0.3,
                  runSpacing: size * 0.5,
                  children: [
                    for (final (i, word) in words.indexed)
                      Padding(
                        padding: EdgeInsets.only(top: size * 0.28),
                        child: Column(
                          mainAxisSize: MainAxisSize.min,
                          children: [
                            // As the reader draws it: the theme's text styles would move the letters down.
                            DefaultTextStyle(
                              style: const TextStyle(),
                              child: Text(word, style: quranStyle(size, wc.ink)),
                            ),
                            SizedBox(height: pronunciationGap(size)),
                            Text(
                              said.word(1, 2, i + 1),
                              textDirection: TextDirection.ltr,
                              style: pronunciationStyle(size, wc.ink.withValues(alpha: wc.ink.a * 0.72)),
                            ),
                          ],
                        ),
                      ),
                  ],
                ),
        ),
      ),
    );
  }
}

class DeveloperPage extends StatelessWidget {
  const DeveloperPage({super.key, required this.builder});
  final DeveloperBuilder builder;

  @override
  Widget build(BuildContext context) {
    final settings = AppScope.of(context).settings;
    return Scaffold(
      appBar: AppBar(title: const Text('Developer')),
      body: ListView(
        padding: const EdgeInsets.all(16),
        children: [
          if (settings.developer)
            ListenableBuilder(
              listenable: settings,
              builder: (context, _) => SwitchListTile(
                key: const Key('developer-switch'),
                contentPadding: EdgeInsets.zero,
                title: const Text('Show Developer in Settings'),
                subtitle: const Text('Seven taps on the version in About bring it back'),
                value: settings.developer,
                onChanged: settings.setDeveloper,
              ),
            ),
          Text(
            'Phase 0 panels: the real Rust engine and the microphone, outside the app flow.',
            style: Theme.of(context).textTheme.bodyMedium,
          ),
          builder(context),
        ],
      ),
    );
  }
}
