import 'package:material_ui/material_ui.dart';
import 'package:waiya/data/quran.dart';
import 'package:waiya/engine/recitation.dart';
import 'package:waiya/state/app_state.dart';
import 'package:waiya/theme/theme.dart';
import 'package:waiya/ui/home_page.dart';
import 'package:waiya/ui/settings_page.dart';
import 'package:waiya/ui/startup_page.dart';

/// Waiya: the app shell. The engine, the Quran text and the settings are injected once, at the top.
class WaiyaApp extends StatefulWidget {
  const WaiyaApp({
    super.key,
    required this.engine,
    required this.quran,
    required this.settings,
    this.developerBuilder,
    this.skipStartup = false,
  });

  final RecitationEngine engine;
  final QuranData quran;
  final AppSettings settings;

  /// The phase-0 panels, reached from Settings > Developer.
  final DeveloperBuilder? developerBuilder;

  /// Go straight to Home (tests).
  final bool skipStartup;

  @override
  State<WaiyaApp> createState() => _WaiyaAppState();
}

class _WaiyaAppState extends State<WaiyaApp> {
  late bool _ready = widget.skipStartup;

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: widget.settings,
      builder: (context, _) => MaterialApp(
        title: 'Waiya',
        debugShowCheckedModeBanner: false,
        themeMode: widget.settings.themeMode,
        theme: buildTheme(Brightness.light),
        darkTheme: buildTheme(Brightness.dark),
        builder: (context, child) => AppScope(
          engine: widget.engine,
          quran: widget.quran,
          settings: widget.settings,
          child: DeveloperHook(builder: widget.developerBuilder, child: child!),
        ),
        home: AnimatedSwitcher(
          duration: const Duration(milliseconds: 700),
          switchInCurve: Curves.easeOut,
          child: _ready
              ? const HomePage(key: ValueKey('home'))
              : StartupPage(key: const ValueKey('startup'), onReady: () => setState(() => _ready = true)),
        ),
      ),
    );
  }
}
