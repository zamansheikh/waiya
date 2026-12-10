import 'package:material_ui/material_ui.dart';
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
  const SettingsPage({super.key});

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
            _TextPreview(size: s.textSize),
            Slider(
              min: AppSettings.minTextSize,
              max: AppSettings.maxTextSize,
              divisions: 14,
              value: s.textSize,
              label: s.textSize.round().toString(),
              onChanged: s.setTextSize,
            ),
            const SizedBox(height: 12),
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
            if (dev != null)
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

/// A live preview of the Quran text at the chosen size.
class _TextPreview extends StatelessWidget {
  const _TextPreview({required this.size});
  final double size;

  @override
  Widget build(BuildContext context) {
    final wc = context.wc;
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
          child: Text(
            'ٱلْحَمْدُ لِلَّهِ رَبِّ ٱلْعَـٰلَمِينَ ۝١',
            textAlign: TextAlign.center,
            style: quranStyle(size, wc.ink).copyWith(height: 1.9),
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
    return Scaffold(
      appBar: AppBar(title: const Text('Developer')),
      body: ListView(
        padding: const EdgeInsets.all(16),
        children: [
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
