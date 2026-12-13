import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

/// Brand colors from the app icon.
class Brand {
  static const teal700 = Color(0xFF0B4F4A);
  static const teal900 = Color(0xFF06302D);
  static const tealLight = Color(0xFF106E64);
  static const goldLight = Color(0xFFE8C46A);
  static const goldDark = Color(0xFFCD9C46);

  static const tealGradient = LinearGradient(
    begin: Alignment.topLeft,
    end: Alignment.bottomRight,
    colors: [teal700, teal900],
  );
  static const goldGradient = LinearGradient(
    begin: Alignment.topCenter,
    end: Alignment.bottomCenter,
    colors: [goldLight, goldDark],
  );
}

/// Colors the screens use beyond [ColorScheme]: the mushaf paper, ink and mistake marks.
@immutable
class WaiyaColors extends ThemeExtension<WaiyaColors> {
  const WaiyaColors({
    required this.paper,
    required this.paperEdge,
    required this.ink,
    required this.inkMuted,
    required this.gold,
    required this.goldGlow,
    required this.rose,
    required this.amber,
    required this.teal,
    required this.frame,
  });

  final Color paper;
  final Color paperEdge;
  final Color ink;
  final Color inkMuted;
  final Color gold;
  final Color goldGlow;
  final Color rose;
  final Color amber;
  final Color teal;
  final Color frame;

  static const light = WaiyaColors(
    paper: Color(0xFFFBF7EC),
    paperEdge: Color(0xFFF1E9D2),
    ink: Color(0xFF1B2523),
    inkMuted: Color(0x591B2523),
    gold: Color(0xFFB8862F),
    goldGlow: Color(0xFFE8C46A),
    rose: Color(0xFFC8374F),
    amber: Color(0xFFD98A1A),
    teal: Brand.teal700,
    frame: Color(0xFFD9C48D),
  );

  static const dark = WaiyaColors(
    paper: Color(0xFF0C2220),
    paperEdge: Color(0xFF081918),
    ink: Color(0xFFF0E9D6),
    inkMuted: Color(0x66F0E9D6),
    gold: Color(0xFFE8C46A),
    goldGlow: Color(0xFFE8C46A),
    rose: Color(0xFFFF7A8E),
    amber: Color(0xFFF2B44D),
    teal: Color(0xFF4FB3A6),
    frame: Color(0xFF3A5B50),
  );

  @override
  WaiyaColors copyWith() => this;

  @override
  WaiyaColors lerp(WaiyaColors? other, double t) {
    if (other == null) return this;
    Color l(Color a, Color b) => Color.lerp(a, b, t)!;
    return WaiyaColors(
      paper: l(paper, other.paper),
      paperEdge: l(paperEdge, other.paperEdge),
      ink: l(ink, other.ink),
      inkMuted: l(inkMuted, other.inkMuted),
      gold: l(gold, other.gold),
      goldGlow: l(goldGlow, other.goldGlow),
      rose: l(rose, other.rose),
      amber: l(amber, other.amber),
      teal: l(teal, other.teal),
      frame: l(frame, other.frame),
    );
  }
}

extension WaiyaTheme on BuildContext {
  WaiyaColors get wc => Theme.of(this).extension<WaiyaColors>()!;
  bool get reduceMotion => MediaQuery.maybeDisableAnimationsOf(this) ?? false;

  /// A duration that collapses to zero when the user asked for reduced motion.
  Duration motion(Duration d) => reduceMotion ? Duration.zero : d;
}

const quranFont = 'AmiriQuran';
const arabicFont = 'Amiri';

ThemeData buildTheme(Brightness brightness) {
  final dark = brightness == Brightness.dark;
  final wc = dark ? WaiyaColors.dark : WaiyaColors.light;
  final scheme = ColorScheme.fromSeed(seedColor: Brand.teal700, brightness: brightness).copyWith(
    primary: dark ? const Color(0xFF6FD0C2) : Brand.teal700,
    onPrimary: dark ? const Color(0xFF00201D) : Colors.white,
    secondary: dark ? Brand.goldLight : const Color(0xFF9C6F1F),
    surface: dark ? const Color(0xFF0A1C1A) : const Color(0xFFF6F1E3),
    onSurface: dark ? const Color(0xFFEDE6D3) : const Color(0xFF1B2523),
    surfaceContainerHighest: dark ? const Color(0xFF143330) : const Color(0xFFEBE3CC),
    error: wc.rose,
  );
  return ThemeData(
    useMaterial3: true,
    brightness: brightness,
    colorScheme: scheme,
    scaffoldBackgroundColor: scheme.surface,
    extensions: [wc],
    splashFactory: InkSparkle.splashFactory,
    appBarTheme: AppBarTheme(
      backgroundColor: Colors.transparent,
      elevation: 0,
      scrolledUnderElevation: 0,
      foregroundColor: scheme.onSurface,
      // Judged from the bar's own colour, which is transparent, the status bar's icons would be white on paper.
      systemOverlayStyle: dark ? SystemUiOverlayStyle.light : SystemUiOverlayStyle.dark,
    ),
    cardTheme: CardThemeData(
      elevation: 0,
      color: dark ? const Color(0xFF102A27) : Colors.white,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(20),
        side: BorderSide(color: dark ? const Color(0x1FFFFFFF) : const Color(0x14000000)),
      ),
    ),
    bottomSheetTheme: BottomSheetThemeData(
      backgroundColor: dark ? const Color(0xFF0F2A27) : const Color(0xFFFBF7EC),
      showDragHandle: true,
      shape: const RoundedRectangleBorder(borderRadius: BorderRadius.vertical(top: Radius.circular(28))),
    ),
  );
}
